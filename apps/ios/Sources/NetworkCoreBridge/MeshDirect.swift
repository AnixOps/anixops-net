import Foundation

/// What the status snapshot says of this device's attempt to reach a member directly (`members[].direct`, kernel 0.5
/// and later) and of this device's NAT (`self.nat.type`). The same rules as the Windows and Linux windows
/// (`docs/mesh-ui.md`, 直连与中转); the words are chosen by the app from `Word`, `Reason` and `Nat`.
public struct MeshDirect: Equatable {
    /// The state in words: one case per sentence of the catalogue.
    public enum Word: Equatable {
        case connected, connectedListener, connectedPunch
        case trying
        /// Waiting to retry after `failures` failures in a row (at least 1).
        case backoff(failures: Int)
        case backoffWait
        case disabled
        case notAttempted
    }

    /// The reasons that have a sentence. Any other one (`all_candidates_failed`, `rpc_failed`, `connection_ended`) says
    /// nothing a person can act on, so the row is left out.
    public enum Reason: String, CaseIterable {
        case peerDisableP2p = "peer_disable_p2p"
        case symmetricNat = "symmetric_nat"
        case punchFailed = "punch_failed"
        case noCandidates = "no_candidates"
        case natUnknown = "nat_unknown"
        case onDemandIdle = "on_demand_idle"
    }

    /// `self.nat.type`.
    public enum Nat: String, CaseIterable {
        case open, cone, symmetric, unknown
    }

    public let state: String
    public let reason: String?
    public let failures: Int
    public let method: String?

    public init(state: String, reason: String?, failures: Int, method: String?) {
        self.state = state
        self.reason = reason
        self.failures = failures
        self.method = method
    }

    /// The `direct` object of a member; nil when the member has none (an older kernel, or a member not recorded
    /// yet), it is not an object, or it has no state.
    public static func read(member: Any?) -> MeshDirect? {
        guard let direct = (member as? [String: Any])?["direct"] as? [String: Any],
              let state = direct["state"] as? String, !state.isEmpty
        else {
            return nil
        }
        return MeshDirect(
            state: state,
            reason: (direct["reason"] as? String).flatMap { $0.isEmpty ? nil : $0 },
            failures: MeshView.unsigned(direct["failures"]) ?? 0,
            method: (direct["method"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        )
    }

    /// The state in words; nil for a state this version does not know.
    public var word: Word? {
        switch state {
        case "connected":
            switch method {
            case "listener": return .connectedListener
            case "punch": return .connectedPunch
            default: return .connected
            }
        case "trying": return .trying
        case "backoff": return failures > 0 ? .backoff(failures: failures) : .backoffWait
        case "disabled": return .disabled
        case "not_attempted": return .notAttempted
        default: return nil
        }
    }

    /// The reason, only where one is shown: a state that is waiting or refused, with a reason that has a sentence.
    public var shownReason: Reason? {
        guard ["backoff", "disabled", "not_attempted"].contains(state), let reason else {
            return nil
        }
        return Reason(rawValue: reason)
    }

    /// This device's NAT type from the snapshot's `self`; nil for none or an unknown one.
    public static func nat(own: Any?) -> Nat? {
        guard let nat = (own as? [String: Any])?["nat"] as? [String: Any],
              let type = nat["type"] as? String
        else {
            return nil
        }
        return Nat(rawValue: type)
    }
}
