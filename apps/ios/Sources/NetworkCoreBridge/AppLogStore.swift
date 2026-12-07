import Foundation

/// The app's own event log (清单 A17), next to the packet tunnel's (`TunnelDiagnosticLog`): what the app did and what
/// went wrong in it, such as connecting, subscription updates, settings that failed to save. The log view shows both
/// in one list, newest first.
///
/// In memory only, and no addresses, links or keys: a line names what happened, not whom it went to.
public struct AppLogStore: Equatable {
    public static let capacity = 500

    /// The app's own lines, oldest first.
    public private(set) var events: [TunnelDiagnosticEvent] = []
    /// When the user last cleared the log: older lines of the tunnel are hidden too, though the extension keeps them.
    public private(set) var clearedAt: Date?

    public init() {}

    public mutating func record(
        _ message: String,
        level: DiagnosticLevel = .info,
        module: DiagnosticModule = .app,
        at time: Date = Date()
    ) {
        events.append(TunnelDiagnosticEvent(time: time, message: message, level: level, module: module))
        if events.count > Self.capacity {
            events.removeFirst(events.count - Self.capacity)
        }
    }

    /// Empties the app's lines and hides what the tunnel has logged until now.
    public mutating func clear(at time: Date = Date()) {
        events.removeAll()
        clearedAt = time
    }

    /// The app's lines and the tunnel's together, newest first, without what was cleared, at `minimum` level or above,
    /// of the given modules (all when empty) and containing `search`, ignoring case and diacritics (all when blank).
    public func merged(
        with tunnel: [TunnelDiagnosticEvent],
        minimum: DiagnosticLevel = .debug,
        modules: Set<DiagnosticModule> = [],
        search: String = ""
    ) -> [TunnelDiagnosticEvent] {
        let word = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let all = (events + tunnel).enumerated().filter { _, event in
            if let clearedAt, event.time <= clearedAt {
                return false
            }
            return true
        }
        // Newest first; equal times keep the later arrival first.
        let sorted = all.sorted { left, right in
            left.element.time == right.element.time ? left.offset > right.offset : left.element.time > right.element.time
        }
        .map(\.element)
        return sorted.filtered(minimum: minimum, modules: modules).filter { event in
            word.isEmpty
                || event.message.localizedStandardContains(word)
                || event.module.rawValue.localizedStandardContains(word)
        }
    }

    /// `events` as lines of text, oldest first, for copying: `2026-12-07T10:00:00Z info tunnel message`.
    public static func text(of events: [TunnelDiagnosticEvent]) -> String {
        let formatter = ISO8601DateFormatter()
        return events.sorted { $0.time < $1.time }.map { event in
            "\(formatter.string(from: event.time)) \(event.level.rawValue) \(event.module.rawValue) \(event.message)"
        }.joined(separator: "\n")
    }
}
