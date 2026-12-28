import Foundation

/// The staged mesh join (networkcore_anixops docs/architecture/mesh-status.md, 暂存加入), used where the mesh runs
/// beside the macOS system proxy: the engine holds back what widens the mesh scope as `candidate` and refuses the
/// flows it sees for those ranges until the host has installed its settings and confirms it.
///
/// A refused candidate is deliberately not aborted (`mesh_abort`): an aborted scope follows the ordinary rules, so
/// its traffic would leave by the ordinary route. It stays pending, stays refused by the engine and is retried
/// until the system takes it or the user leaves the network.
public enum MeshStaging {
    /// The scope the engine asks the host to install before it claims it: the whole of it, not only what is new.
    public struct Candidate: Equatable {
        public let generation: UInt64
        public let tunnel: MeshTunnel

        public init(generation: UInt64, tunnel: MeshTunnel) {
            self.generation = generation
            self.tunnel = tunnel
        }
    }

    /// What the engine answered to the confirmation of an installed candidate.
    public enum Confirmation: Equatable {
        case confirmed
        /// The candidate changed or went away meanwhile: read `mesh_status` again.
        case superseded
        /// Anything else, no answer included.
        case refused
    }

    /// How installing and confirming a candidate ended.
    public enum Outcome: Equatable {
        case confirmed
        case superseded
        /// The system refused the settings.
        case writeFailed
        case confirmRefused
    }

    /// Whether the engine answering `capabilities` takes a staged join: it lists both `mesh_confirm` and
    /// `mesh_abort` in `mesh_commands`. An older engine refuses `staged` as an unknown argument.
    public static func supported(capabilitiesAnswer data: Data?) -> Bool {
        guard let data,
              let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let capabilities = object["capabilities"] as? [String: Any],
              let commands = capabilities["mesh_commands"] as? [String]
        else {
            return false
        }
        return commands.contains("mesh_confirm") && commands.contains("mesh_abort")
    }

    /// `request` with a `mesh_join` turned into a staged one; anything else unchanged.
    public static func stagedJoin(_ request: Data) -> Data {
        guard let object = (try? JSONSerialization.jsonObject(with: request)) as? [String: Any],
              object["cmd"] as? String == "mesh_join", let network = object["network"] as? String
        else {
            return request
        }
        return RuntimeControl.meshJoinStaged(network: network).request
    }

    /// The pending candidate of a `mesh_status` answer; nil without one.
    public static func candidate(status data: Data?) -> Candidate? {
        guard let data,
              let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let candidate = object["candidate"] as? [String: Any],
              let generation = (candidate["generation"] as? NSNumber)?.uint64Value
        else {
            return nil
        }
        let dns = candidate["dns"] as? [String: Any]
        // The interface beside the system proxy keeps the proxy's addresses, as for a confirmed scope
        // (`MeshScope.snapshot`).
        let tunnel = MeshTunnel(
            routes: (candidate["routes"] as? [String] ?? []).filter { !MeshTunnel.tooWide($0) },
            routesVersion: 0,
            dnsServers: dns?["servers"] as? [String] ?? [],
            matchDomains: dns?["matchDomains"] as? [String] ?? []
        )
        return Candidate(generation: generation, tunnel: tunnel)
    }

    public static func confirmation(answer: Data?) -> Confirmation {
        if RuntimeControl.acknowledged(answer) { return .confirmed }
        switch RuntimeControl.Refusal.from(answer)?.code {
        case "stale_candidate", "not_found": return .superseded
        default: return .refused
        }
    }

    /// The scope to keep as applied after `candidate` was confirmed: the engine's confirmed `tunnel` when it is the
    /// installed one (its `routesVersion` then needs no second write), else what was installed.
    public static func applied(_ candidate: Candidate, status data: Data?) -> MeshTunnel {
        guard case let .scoped(tunnel) = MeshScope.snapshot(status: data),
              tunnel.routes == candidate.tunnel.routes, tunnel.dnsServers == candidate.tunnel.dnsServers,
              tunnel.matchDomains == candidate.tunnel.matchDomains
        else {
            return candidate.tunnel
        }
        return tunnel
    }

    /// Writes the candidate's settings and, only once the system took them, confirms its generation.
    /// `write` calls back with the system's error; it does not call back after the tunnel stopped.
    public static func install(
        _ candidate: Candidate,
        write: (@escaping (Error?) -> Void) -> Void,
        control: @escaping (Data) -> Data?,
        completion: @escaping (Outcome) -> Void
    ) {
        write { error in
            guard error == nil else {
                completion(.writeFailed)
                return
            }
            let request = RuntimeControl.meshConfirm(generation: candidate.generation).request
            switch confirmation(answer: control(request)) {
            case .confirmed: completion(.confirmed)
            case .superseded: completion(.superseded)
            case .refused: completion(.confirmRefused)
            }
        }
    }
}
