import Foundation
import NetworkCoreBridge
import Observation

/// One question for the user: a paired computer asks for an action. `id` tells a tap which question it answers.
public struct PhoneLinkQuestion: Equatable, Identifiable, Sendable {
    public let id: UInt64
    public let computerID: String
    public let computerName: String
    public let action: AgentAction
}

/// What the user chose.
public enum PhoneLinkAnswer: Equatable, Sendable {
    /// `forKind`: also allow actions of this kind from this computer for 15 minutes.
    case allowed(forKind: Bool)
    case denied
    /// The question ran out of time or was withdrawn.
    case noAnswer
}

/// The confirmations of paired computers' actions, as Android's `ComputerConfirmations`. The interface shows
/// `current` as an in-app dialog and calls `answer`; it says with `attach` and `detach` that it can show one.
///
/// A question is taken only while the app is active and a dialog can be shown, and refused otherwise. Questions are
/// shown one at a time in the order they came, at most `maximum` wait, and each one's time runs while it waits its
/// turn. Only a tap on "allow" allows.
@MainActor
@Observable
public final class PhoneLinkConfirmations {
    public enum CannotAsk: Error, Equatable {
        case notActive
        case tooMany

        /// Read by the AI tool on the computer.
        public var sentence: String {
            switch self {
            case .notActive:
                return "AnixOps Net is not open on the phone; the user has to open it there before asking again"
            case .tooMany:
                return "too many actions are waiting on the phone"
            }
        }
    }

    /// More than the computers that can be connected at once (four).
    public static let maximum = 8

    /// The question to show now, or none.
    public private(set) var current: PhoneLinkQuestion?

    /// Set by the controller from the app's scene phase.
    @ObservationIgnored var isActive = false
    @ObservationIgnored private var presenters = 0
    @ObservationIgnored private var waiting: [Waiting] = []
    @ObservationIgnored private var lastID: UInt64 = 0

    private struct Waiting {
        let question: PhoneLinkQuestion
        let continuation: CheckedContinuation<PhoneLinkAnswer, Never>
    }

    public init() {}

    /// A view that shows the dialog appeared.
    public func attach() {
        presenters += 1
    }

    /// Such a view went away.
    public func detach() {
        presenters = max(0, presenters - 1)
    }

    /// The user's choice for the question `id`; ignored unless it is the one shown and the app is active.
    public func answer(_ id: UInt64, allow: Bool, forKind: Bool = false) {
        guard isActive, current?.id == id else {
            return
        }
        finish(id, allow ? .allowed(forKind: forKind) : .denied)
    }

    /// Waits at most `timeout` seconds for the user.
    func ask(
        computerID: String,
        computerName: String,
        action: AgentAction,
        timeout: TimeInterval
    ) async throws -> PhoneLinkAnswer {
        guard isActive, presenters > 0 else {
            throw CannotAsk.notActive
        }
        guard waiting.count < Self.maximum else {
            throw CannotAsk.tooMany
        }
        guard timeout > 0 else {
            return .noAnswer
        }
        lastID += 1
        let question = PhoneLinkQuestion(
            id: lastID, computerID: computerID, computerName: computerName, action: action
        )
        return await withCheckedContinuation { continuation in
            waiting.append(Waiting(question: question, continuation: continuation))
            current = waiting.first?.question
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(timeout))
                self?.finish(question.id, .noAnswer)
            }
        }
    }

    /// Ends every question as unanswered: the app stopped listening.
    func withdrawAll() {
        for entry in waiting {
            finish(entry.question.id, .noAnswer)
        }
    }

    private func finish(_ id: UInt64, _ answer: PhoneLinkAnswer) {
        guard let index = waiting.firstIndex(where: { $0.question.id == id }) else {
            return
        }
        let entry = waiting.remove(at: index)
        current = waiting.first?.question
        entry.continuation.resume(returning: answer)
    }
}

#if DEBUG
extension PhoneLinkConfirmations {
    /// Screenshots and UI tests: a question no computer asked; its answer goes nowhere. Waits until a dialog can be
    /// shown.
    public func askForDemo(computerName: String, action: AgentAction) async {
        while !Task.isCancelled {
            do {
                _ = try await ask(computerID: "demo", computerName: computerName, action: action, timeout: 600)
                return
            } catch {
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }
}
#endif
