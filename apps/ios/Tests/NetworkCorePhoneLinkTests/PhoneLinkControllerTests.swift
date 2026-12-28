import Foundation
import NetworkCoreBridge
@testable import NetworkCorePhoneLink
import XCTest

/// The gate and the lifecycle of the link, with a library that records what it is told.
@MainActor
final class PhoneLinkControllerTests: XCTestCase {
    private var defaults = UserDefaults.standard
    private let suite = "PhoneLinkControllerTests"
    private var library = FakeLibrary()
    private var host: FakeHost!
    private var controller: PhoneLinkController!

    override func setUp() async throws {
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        library = FakeLibrary()
        host = FakeHost()
        controller = PhoneLinkController(library: library, secrets: FakeSecrets(), defaults: defaults)
        controller.retryDelay = .milliseconds(1)
        controller.confirmations.attach()
    }

    override func tearDown() async throws {
        controller.setPhase(.background)
        await controller.settle()
        defaults.removePersistentDomain(forName: suite)
    }

    /// A paired computer, the switch on, the app in front and connected.
    private func listening(read: Bool = true, act: Bool = true) async throws {
        controller.attach(host: host)
        controller.setPhase(.active)
        _ = try await controller.pair(code: "code", name: "phone")
        try controller.confirmPairing("pc")
        controller.setAccess(AgentAccess(read: read, act: act))
        controller.setEnabled(true)
        await controller.settle()
        XCTAssertNotNil(controller.listeningPort)
    }

    private func request(_ id: UInt64, _ call: String, _ name: String, _ arguments: String = "{}") -> PhoneLinkRequest {
        PhoneLinkRequest(
            id: id, computer: "pc", call: call, name: name, arguments: Data(arguments.utf8), expiresIn: 62
        )
    }

    private func connect(_ id: UInt64) -> PhoneLinkRequest {
        request(id, "agent.act", "connect", #"{"action":{"action":"connect"}}"#)
    }

    private func question() async throws -> PhoneLinkQuestion {
        for _ in 0..<500 {
            if let question = controller.confirmations.current {
                return question
            }
            try await Task.sleep(for: .milliseconds(10))
        }
        return try XCTUnwrap(controller.confirmations.current, "no question came")
    }

    /// Serves an action and answers its question.
    private func act(_ id: UInt64, allow: Bool, forKind: Bool = false) async throws {
        let request = connect(id)
        let served = Task { await controller.serve(request, handle: 1) }
        let asked = try await question()
        controller.confirmations.answer(asked.id, allow: allow, forKind: forKind)
        await served.value
    }

    func testEverythingIsOffAtFirstAndNothingListens() async throws {
        controller.attach(host: host)
        controller.setPhase(.active)
        await controller.settle()
        XCTAssertFalse(controller.enabled)
        XCTAssertEqual(controller.access, .off)
        XCTAssertNil(controller.listeningPort)
        XCTAssertTrue(library.listening.isEmpty)
    }

    func testListensOnlyInFrontAndConnected() async throws {
        try await listening()
        let port = controller.listeningPort
        controller.setPhase(.inactive)
        await controller.settle()
        XCTAssertEqual(controller.listeningPort, port)
        controller.setPhase(.background)
        await controller.settle()
        XCTAssertNil(controller.listeningPort)
        XCTAssertTrue(library.listening.isEmpty)
        controller.setPhase(.active)
        await controller.settle()
        XCTAssertEqual(controller.listeningPort, port)
        host.phoneLinkConnected = false
        controller.connectionChanged()
        await controller.settle()
        XCTAssertNil(controller.listeningPort)
    }

    func testPairingIsTriedOnceMoreAndNeedsConfirmation() async throws {
        controller.attach(host: host)
        controller.setPhase(.active)
        library.joinFailures = 1
        let computer = try await controller.pair(code: "code", name: "phone")
        XCTAssertEqual(library.joins, 2)
        XCTAssertEqual(controller.computers, [])
        XCTAssertThrowsError(try controller.confirmPairing("someone else"))
        try controller.confirmPairing(computer.id)
        XCTAssertEqual(controller.computers, [computer])
        library.joinFailures = 2
        do {
            _ = try await controller.pair(code: "code", name: "phone")
            XCTFail("two failures are not retried")
        } catch {
            XCTAssertEqual(library.joins, 4)
        }
    }

    func testNothingIsReadWhileReadingIsOff() async throws {
        try await listening(read: false, act: false)
        await controller.serve(request(1, "agent.status", "status"), handle: 1)
        await controller.serve(request(2, "agent.access", "access"), handle: 1)
        XCTAssertEqual(library.replies[1], .error("access_off"))
        let expected = PhoneLinkReply.answer(Data(#"{"read":false,"act":false}"#.utf8)).normalized
        XCTAssertEqual(library.replies[2], expected)
        XCTAssertEqual(controller.log.entries.map(\.outcome), [.refused])
        XCTAssertEqual(controller.log.entries.first?.computer, "laptop")
        XCTAssertEqual(controller.log.entries.first?.computerID, "pc")
    }

    func testAnUnknownComputerAndADisconnectedClientGetNothing() async throws {
        try await listening()
        let other = PhoneLinkRequest(id: 1, computer: "other", call: "agent.status", name: "status")
        await controller.serve(other, handle: 1)
        host.phoneLinkConnected = false
        await controller.serve(request(2, "agent.status", "status"), handle: 1)
        guard case .error? = library.replies[1] else {
            return XCTFail("answered a computer that is not paired")
        }
        XCTAssertEqual(library.replies[2], .error("not_connected"))
        XCTAssertTrue(controller.log.entries.isEmpty)
    }

    func testAnActionIsTakenOnlyWhenAllowed() async throws {
        try await listening()
        try await act(1, allow: false)
        XCTAssertEqual(library.replies[1], .error("denied"))
        try await act(2, allow: true)
        XCTAssertEqual(library.replies[2], .done)
        XCTAssertEqual(host.taken, [.connect])
        XCTAssertEqual(controller.log.entries.map(\.outcome), [.denied, .allowed])
    }

    func testAGrantCoversItsKindUntilRevoked() async throws {
        try await listening()
        try await act(1, allow: true, forKind: true)
        await controller.serve(connect(2), handle: 1)
        XCTAssertEqual(library.replies[2], .done)
        XCTAssertEqual(controller.log.entries.last?.outcome, .granted)
        controller.setAccess(AgentAccess(read: true, act: false))
        controller.setAccess(AgentAccess(read: true, act: true))
        try await act(3, allow: false)
        XCTAssertEqual(library.replies[3], .error("denied"))
    }

    func testAConfirmationAskedBeforeARevokeGrantsNothing() async throws {
        try await listening()
        let request = connect(1)
        let served = Task { await controller.serve(request, handle: 1) }
        let asked = try await question()
        controller.setAccess(AgentAccess(read: true, act: false))
        controller.setAccess(AgentAccess(read: true, act: true))
        controller.confirmations.answer(asked.id, allow: true, forKind: true)
        await served.value
        // Allowed once, but no grant: the next one is asked about.
        try await act(2, allow: false)
        XCTAssertEqual(library.replies[2], .error("denied"))
    }

    func testTheSwitchesAreCheckedAgainAfterTheConfirmation() async throws {
        try await listening()
        let request = connect(1)
        let served = Task { await controller.serve(request, handle: 1) }
        let asked = try await question()
        controller.setAccess(AgentAccess(read: true, act: false))
        controller.confirmations.answer(asked.id, allow: true)
        await served.value
        XCTAssertEqual(library.replies[1], .error("act_off"))
        XCTAssertTrue(host.taken.isEmpty)
        XCTAssertEqual(controller.log.entries.last?.outcome, .refused)
    }

    func testNoQuestionWhileTheAppIsNotActive() async throws {
        try await listening()
        controller.setPhase(.inactive)
        await controller.serve(connect(1), handle: 1)
        XCTAssertNil(controller.confirmations.current)
        XCTAssertTrue(host.taken.isEmpty)
        XCTAssertEqual(controller.log.entries.last?.outcome, .refused)
    }

    func testADisconnectIsAnsweredBeforeTheListenerStops() async throws {
        try await listening()
        host.onTake = { [host, controller] in
            host?.phoneLinkConnected = false
            controller?.connectionChanged()
            await controller?.settle()
            XCTAssertNotNil(controller?.listeningPort)
        }
        try await act(1, allow: true)
        await controller.settle()
        XCTAssertEqual(library.replies[1], .done)
        XCTAssertNil(controller.listeningPort)
    }

    func testTheLogKeepsTheLastEntries() async throws {
        try await listening(read: false, act: false)
        for id in 1...(AgentAccessLog.limit + 5) {
            await controller.serve(request(UInt64(id), "agent.status", "status"), handle: 1)
        }
        XCTAssertEqual(controller.log.entries.count, AgentAccessLog.limit)
        XCTAssertEqual(AgentAccessLog.load(from: defaults).entries.count, AgentAccessLog.limit)
    }
}

private extension PhoneLinkReply {
    /// The answer as `FakeLibrary` keeps it: keys in order.
    var normalized: PhoneLinkReply {
        guard case let .answer(data) = self,
              let object = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]),
              let sorted = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        else {
            return self
        }
        return .answer(sorted)
    }
}

private final class FakeSecrets: PhoneLinkSecretStore, @unchecked Sendable {
    private let lock = NSLock()
    private var saved: String?

    func identity() throws -> String? {
        lock.withLock { saved }
    }

    func saveIdentity(_ identity: String) throws {
        lock.withLock { saved = identity }
    }
}

/// Keeps what it is told; hands out no requests (the tests serve them).
private final class FakeLibrary: PhoneLinkLibrary, @unchecked Sendable {
    private let lock = NSLock()
    private var state = State()

    private struct State {
        var listening: Set<UInt64> = []
        var replies: [UInt64: PhoneLinkReply] = [:]
        var joins = 0
        var joinFailures = 0
        var handle: UInt64 = 0
    }

    var listening: Set<UInt64> { lock.withLock { state.listening } }
    var replies: [UInt64: PhoneLinkReply] { lock.withLock { state.replies } }
    var joins: Int { lock.withLock { state.joins } }
    var joinFailures: Int {
        get { lock.withLock { state.joinFailures } }
        set { lock.withLock { state.joinFailures = newValue } }
    }

    func generateIdentity() throws -> String {
        "identity"
    }

    func join(identity: String, code: String, name: String, port: UInt16) throws -> PhoneLinkComputer {
        try lock.withLock {
            state.joins += 1
            if state.joinFailures > 0 {
                state.joinFailures -= 1
                throw PhoneLinkError.library("no route")
            }
            return PhoneLinkComputer(id: "pc", name: "laptop")
        }
    }

    func start(identity: String, port: UInt16, paired: [String]) throws -> PhoneLinkListener {
        lock.withLock {
            state.handle += 1
            state.listening.insert(state.handle)
            return PhoneLinkListener(handle: state.handle, port: port == 0 ? 4242 : port)
        }
    }

    func nextRequest(_ handle: UInt64, timeoutMillis: UInt32) throws -> PhoneLinkRequest? {
        Thread.sleep(forTimeInterval: 0.01)
        guard listening.contains(handle) else {
            throw PhoneLinkError.library("stopped")
        }
        return nil
    }

    func beginAction(_ handle: UInt64, request: UInt64) -> Bool {
        true
    }

    func reply(_ handle: UInt64, request: UInt64, with reply: PhoneLinkReply) throws {
        lock.withLock { state.replies[request] = reply.normalized }
    }

    func setContent(_ handle: UInt64, level: String) throws {}
    func setPaired(_ handle: UInt64, paired: [String]) throws {}
    func disconnect(_ handle: UInt64, computer: String) throws {}

    func stop(_ handle: UInt64) {
        lock.withLock { _ = state.listening.remove(handle) }
    }
}

@MainActor
private final class FakeHost: PhoneLinkHost {
    var phoneLinkConnected = true
    var taken: [AgentAction] = []
    var onTake: (@MainActor () async -> Void)?

    func phoneLinkStatus() -> PhoneLinkStatus {
        PhoneLinkStatus(connection: .connected)
    }

    func phoneLinkNodes() -> [PhoneLinkNodeGroup] {
        []
    }

    func phoneLinkLogs() async -> [AgentLogLine]? {
        []
    }

    func phoneLinkEngine(_ request: Data) async -> Data? {
        Data("{}".utf8)
    }

    func phoneLinkCheck(_ action: AgentAction) -> String? {
        nil
    }

    func phoneLinkTake(_ action: AgentAction) async -> String? {
        taken.append(action)
        await onTake?()
        return nil
    }
}
