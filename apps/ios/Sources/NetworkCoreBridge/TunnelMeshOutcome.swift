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
    /// The networks the running engine refused to join or save after the start (a live `mesh_join` or
    /// `mesh_save_network` from the app), by name, with the failure code the page shows. The engine reports such a
    /// network as absent or still joining, so the extension keeps the refusal here until the cause goes away
    /// (`record`, `settle`) and every reply carries it: the page shows it on every poll and after the app relaunches
    /// while the same tunnel runs.
    public var refused: [String: String]
    /// A later join supersedes the startup failure while the network is present in the engine.
    private var rejoined: Set<String> = []

    public init(rejectedCode: Int? = nil, leftOut: [String] = [], refused: [String: String] = [:]) {
        self.rejectedCode = rejectedCode
        self.leftOut = leftOut
        self.refused = refused
    }

    private enum CodingKeys: String, CodingKey {
        case rejectedCode, leftOut, refused, rejoined
    }

    /// An older extension's reply has no `refused`.
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        rejectedCode = try values.decodeIfPresent(Int.self, forKey: .rejectedCode)
        leftOut = try values.decodeIfPresent([String].self, forKey: .leftOut) ?? []
        refused = try values.decodeIfPresent([String: String].self, forKey: .refused) ?? [:]
        rejoined = try values.decodeIfPresent(Set<String>.self, forKey: .rejoined) ?? []
    }

    /// Whether every joined network went into the engine.
    public var isClear: Bool { rejectedCode == nil && leftOut.isEmpty && refused.isEmpty }

    /// The codes of the kernel's snapshot that an engine refusal may already name and the page words itself.
    private static let knownFailures: Set<String> = [
        "address_missing", "config_rejected", "security_mismatch", "secret_mismatch", "handshake_refused",
        "port_in_use", "tun_in_use", "address_in_use", "managed_owner_conflict",
    ]

    /// The failure code for a refusal of a join or save: a code the page words itself stays; any other refusal is
    /// `config_rejected`. Nil for `unsupported` (no mesh command in this engine, which says nothing about the
    /// network) and for an answer that is not a refusal.
    public static func refusalCode(of answer: Data?) -> String? {
        guard let refusal = RuntimeControl.Refusal.from(answer), refusal.code != "unsupported" else {
            return nil
        }
        return knownFailures.contains(refusal.code) ? refusal.code : "config_rejected"
    }

    /// Takes the engine's `answer` to the app's control `request`: a refused `mesh_join` or `mesh_save_network` is
    /// kept for that network; a join or save the engine took, a leave, a removal, and an edit of the network's paths
    /// or policy that it took end the refusal. No answer (the engine was not reached) changes nothing.
    public mutating func record(request: Data, answer: Data?) {
        guard answer != nil,
              let object = (try? JSONSerialization.jsonObject(with: request)) as? [String: Any],
              let command = object["cmd"] as? String
        else {
            return
        }
        let name: String?
        switch command {
        case "mesh_save_network":
            name = ((object["config"] as? [String: Any])?["network"] as? [String: Any])?["name"] as? String
        case "mesh_join", "mesh_leave", "mesh_remove_network", "mesh_rollback_network", "mesh_set_paths", "mesh_set_policy":
            name = object["network"] as? String
        default:
            name = nil
        }
        guard let name else {
            return
        }
        let refusal = Self.refusalCode(of: answer)
        switch command {
        case "mesh_join":
            if RuntimeControl.acknowledged(answer), rejectedCode != nil || leftOut.contains(name) {
                rejoined.insert(name)
            }
            refused[name] = refusal
        case "mesh_save_network":
            refused[name] = refusal
        case "mesh_rollback_network":
            if RuntimeControl.acknowledged(answer) || RuntimeControl.Refusal.from(answer)?.code == "not_found" {
                rejoined.remove(name)
            }
        default:
            // A leave or an edit the engine refused changes nothing about the network's failure.
            if RuntimeControl.Refusal.from(answer) == nil {
                refused.removeValue(forKey: name)
            }
        }
    }

    /// Drops the refusal of a network the engine now runs (`joined`, `partial` in its `status`).
    public mutating func settle(status: Data?) {
        guard !refused.isEmpty, let status,
              let object = (try? JSONSerialization.jsonObject(with: status)) as? [String: Any],
              let network = object["network"] as? [String: Any],
              let id = network["id"] as? String,
              ["joined", "partial"].contains(network["state"] as? String ?? ""),
              refused[id] != "managed_owner_conflict" || network["deviceManaged"] as? Bool == false
        else {
            return
        }
        refused.removeValue(forKey: id)
    }

    /// Why the joined `network` does not start, in the failure codes of the kernel's snapshot (`MeshText.failure`):
    /// no address in its configuration, keys or secret unreadable, or the engine refused the configuration. Nil for a
    /// network that is not joined or has no such reason. `stopRejected` is the system's record that the tunnel
    /// stopped because the engine refused the networks (`EmbeddedRuntimeConfig.isMeshRejected`).
    public func failureCode(of network: MeshNetwork, stopRejected: Bool = false) -> String? {
        let refusal = refused[network.name]
        guard network.joined || refusal != nil else {
            return nil
        }
        if refusal == "managed_owner_conflict" {
            return refusal
        }
        if network.addressMissing {
            return "address_missing"
        }
        if let refusal {
            return refusal
        }
        guard network.joined else {
            return nil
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
            if failure == "managed_owner_conflict" { entry["deviceManaged"] = true }
        }
        return entry
    }

    /// The live engine `status` with the joined networks that cannot run marked `failed`. The engine reports a network
    /// it never took as absent, or as joining with nothing to join; its own failure and a network it runs
    /// (`joined`, `partial`) are left as they are. A status with no network shows the first failing one.
    public func merged(
        into status: [String: Any], saved: [MeshNetwork], stopRejected: Bool = false
    ) -> [String: Any] {
        let liveID = (status["network"] as? [String: Any])?["id"] as? String
        let failing = saved.compactMap { network -> (MeshNetwork, String)? in
            guard let code = failureCode(of: network, stopRejected: stopRejected) else { return nil }
            if liveID == network.name, rejoined.contains(network.name),
               refused[network.name] == nil, code != "address_missing" {
                return nil
            }
            return (network, code)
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
        guard let found = failing.first(where: { $0.0.name == network["id"] as? String }) else { return status }
        if found.1 == "managed_owner_conflict" {
            network["deviceManaged"] = true
            merged["network"] = network
        }
        guard ["joining", "not_joined"].contains(network["state"] as? String ?? ""),
              network["failure"] == nil || network["failure"] is NSNull
        else {
            return merged
        }
        network["state"] = "failed"
        network["failure"] = ["code": found.1, "detail": NSNull()]
        merged["network"] = network
        return merged
    }
}
