import Foundation
import NetworkExtension

/// Error returned to the system when the tunnel refuses to start. It carries only a fixed reason string.
///
/// The reason sits in `errorUserInfo` so it survives the trip to the app, which reads it with
/// `fetchLastDisconnectError`.
struct PacketTunnelFailure: LocalizedError, CustomNSError {
    static let errorDomain = "networkcore.packet-tunnel"

    let reason: String
    /// No retry can fix it (an engine this build cannot run, a profile the engine refuses): the tunnel stops
    /// reconnecting by itself at once (`AutoReconnect`).
    var fatal = false

    init(reason: String, fatal: Bool = false) {
        self.reason = reason
        self.fatal = fatal
    }

    var errorDescription: String? {
        reason
    }

    var errorCode: Int {
        1
    }

    var errorUserInfo: [String: Any] {
        [NSLocalizedDescriptionKey: reason]
    }
}

/// A value behind a lock.
final class Locked<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Value

    init(_ value: Value) {
        self.value = value
    }

    func get() -> Value {
        lock.lock()
        defer { lock.unlock() }
        return value
    }

    func set(_ next: Value) {
        lock.lock()
        value = next
        lock.unlock()
    }

    func exchange(_ next: Value) -> Value {
        lock.lock()
        defer { lock.unlock() }
        let previous = value
        value = next
        return previous
    }
}

/// Calls a completion once, whichever answer comes first.
final class Once<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var completion: ((Value) -> Void)?

    init(_ completion: @escaping (Value) -> Void) {
        self.completion = completion
    }

    func call(_ value: Value) {
        lock.lock()
        let pending = completion
        completion = nil
        lock.unlock()
        pending?(value)
    }
}
