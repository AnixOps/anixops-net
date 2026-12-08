import Foundation

/// What the tunnel extension did with the joined mesh networks at the start of the running session, for the app's
/// mesh page: the engine's own status cannot say that a network never reached it. Sent with the mesh status reply
/// (`TunnelMeshStatus.meshOutcome`); nil there while every joined network went in.
public struct TunnelMeshOutcome: Codable, Equatable {
    /// The engine's code when it refused the configuration with the joined networks, so the proxy started without
    /// mesh (`PacketTunnelProvider.makeMeshedSession`).
    public var rejectedCode: Int?
    /// The joined networks left out because their key or secret could not be read (`readMeshOutbounds`).
    public var leftOut: [String]

    public init(rejectedCode: Int? = nil, leftOut: [String] = []) {
        self.rejectedCode = rejectedCode
        self.leftOut = leftOut
    }

    /// Whether every joined network went into the engine.
    public var isClear: Bool { rejectedCode == nil && leftOut.isEmpty }

    /// Why the joined `network` does not start, in the failure codes of the kernel's snapshot (`MeshText.failure`):
    /// no address in its configuration, keys or secret unreadable, or the engine refused the configuration. Nil for a
    /// network that is not joined or has no such reason. `stopRejected` is the system's record that the tunnel
    /// stopped because the engine refused the networks (`EmbeddedRuntimeConfig.isMeshRejected`).
    public func failureCode(of network: MeshNetwork, stopRejected: Bool = false) -> String? {
        guard network.joined else {
            return nil
        }
        if network.addressMissing {
            return "address_missing"
        }
        if leftOut.contains(network.name) {
            return "credentials_unavailable"
        }
        return rejectedCode != nil || stopRejected ? "config_rejected" : nil
    }

    /// The status entry of a saved network the engine does not report: joining while it is joined and nothing is
    /// wrong, `failed` with the code when `failure` is given.
    public static func entry(of network: MeshNetwork, failure: String?) -> [String: Any] {
        var entry: [String: Any] = [
            "id": network.name,
            "name": network.name,
            "state": network.joined ? "joining" : "not_joined",
        ]
        if let security = network.security {
            entry["security"] = security
        }
        if let failure {
            entry["state"] = "failed"
            entry["failure"] = ["code": failure, "detail": NSNull()]
        }
        return entry
    }

    /// The live engine `status` with the joined networks that cannot run marked `failed`. The engine reports a network
    /// it never took as absent, or as joining with nothing to join; its own failure and a network it runs
    /// (`joined`, `partial`) are left as they are. A status with no network shows the first failing one.
    public func merged(
        into status: [String: Any], saved: [MeshNetwork], stopRejected: Bool = false
    ) -> [String: Any] {
        let failing = saved.compactMap { network in
            failureCode(of: network, stopRejected: stopRejected).map { (network, $0) }
        }
        guard let first = failing.first else {
            return status
        }
        var merged = status
        guard var network = status["network"] as? [String: Any], !network.isEmpty else {
            var entry = Self.entry(of: first.0, failure: first.1)
            entry["savedHere"] = true
            merged["network"] = entry
            return merged
        }
        guard let found = failing.first(where: { $0.0.name == network["id"] as? String }),
              ["joining", "not_joined"].contains(network["state"] as? String ?? ""),
              network["failure"] == nil || network["failure"] is NSNull
        else {
            return status
        }
        network["state"] = "failed"
        network["failure"] = ["code": found.1, "detail": NSNull()]
        merged["network"] = network
        return merged
    }
}
