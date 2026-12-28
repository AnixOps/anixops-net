import Foundation

/// One entry of the kernel's `routing.paths` (networkcore_anixops docs/architecture/mesh-module.md): a member by
/// virtual address or a subnet, and the members to pass, by virtual address, in order.
public struct MeshRoutingPath: Equatable {
    public enum Target: Equatable {
        case peer(String)
        case subnet(String)
    }

    public let target: Target
    public let via: [String]
    /// The replies come back along the path (kernel 0.6, `routing.paths[].bidirectional`). Written only when true: a
    /// path without the field is one-way, and an engine without the feature does not know the field.
    public let bidirectional: Bool

    public init(target: Target, via: [String], bidirectional: Bool = false) {
        self.target = target
        self.via = via
        self.bidirectional = bidirectional
    }

    /// The entry from the saved configuration's `routing.paths` (the form `json` makes); nil for any other shape.
    public init?(json: Any) {
        guard let entry = json as? [String: Any], let via = entry["via"] as? [String] else {
            return nil
        }
        let both = entry["bidirectional"] as? Bool == true
        if let address = entry["to_peer"] as? String {
            self.init(target: .peer(address), via: via, bidirectional: both)
        } else if let cidr = entry["to_subnet"] as? String {
            self.init(target: .subnet(cidr), via: via, bidirectional: both)
        } else {
            return nil
        }
    }

    /// The entry as `mesh_set_paths` takes it.
    public var json: [String: Any] {
        var entry: [String: Any]
        switch target {
        case let .peer(address):
            entry = ["to_peer": address, "via": via]
        case let .subnet(cidr):
            entry = ["to_subnet": cidr, "via": via]
        }
        if bidirectional {
            entry["bidirectional"] = true
        }
        return entry
    }
}

/// Custom paths (docs/mesh-ui.md, 路径; kernel 0.5). The snapshot names members by id; `mesh_set_paths` takes them by
/// virtual address, and the whole list each time. The same as the desktop's `routingPaths` (mesh.ts).
public enum MeshPaths {
    /// The most waypoints a path may name.
    public static let maxWaypoints = 6

    /// A path as the editor holds it: a member id (`isMember`) or a subnet, and the waypoints by member id.
    public struct Draft: Equatable {
        public var isMember: Bool
        public var target: String
        public var via: [String]
        /// The 「双向」 option (kernel 0.6); a path the snapshot does not mark is one-way.
        public var bidirectional: Bool

        public init(isMember: Bool, target: String, via: [String], bidirectional: Bool = false) {
            self.isMember = isMember
            self.target = target
            self.via = via
            self.bidirectional = bidirectional
        }
    }

    /// The snapshot's paths: id and draft.
    public static func current(status: [String: Any]?) -> [(id: String, draft: Draft)] {
        let paths = status?["paths"] as? [[String: Any]] ?? []
        return paths.map { path in
            let target = path["target"] as? [String: Any] ?? [:]
            let via = (path["via"] as? [Any] ?? []).compactMap { $0 as? String }
            let id = path["id"] as? String ?? ""
            let both = path["bidirectional"] as? Bool == true
            if let peer = target["peer"] as? String {
                return (id, Draft(isMember: true, target: peer, via: via, bidirectional: both))
            }
            return (id, Draft(isMember: false, target: target["subnet"] as? String ?? "", via: via, bidirectional: both))
        }
    }

    /// The list for `mesh_set_paths` after removing the path `remove` (an id) and adding `add`, which replaces a path
    /// to the same target. Nil when a member has no virtual address in the snapshot, or `add` names no waypoint or
    /// too many.
    public static func routing(status: [String: Any]?, remove: String? = nil, add: Draft? = nil) -> [MeshRoutingPath]? {
        let known = addresses(status)
        var drafts = current(status: status).filter { $0.id != remove }.map(\.draft)
        if let add {
            if add.target.isEmpty || add.via.isEmpty || add.via.count > maxWaypoints {
                return nil
            }
            drafts.removeAll { $0.isMember == add.isMember && $0.target == add.target }
            drafts.append(add)
        }
        var result: [MeshRoutingPath] = []
        for draft in drafts {
            let via = draft.via.compactMap { address(of: $0, in: known) }
            guard via.count == draft.via.count else {
                return nil
            }
            if draft.isMember {
                guard let address = address(of: draft.target, in: known) else {
                    return nil
                }
                result.append(MeshRoutingPath(target: .peer(address), via: via, bidirectional: draft.bidirectional))
            } else {
                result.append(MeshRoutingPath(target: .subnet(draft.target), via: via, bidirectional: draft.bidirectional))
            }
        }
        return result
    }

    /// Whether a list asks for a bidirectional path: an engine without the feature is not sent it
    /// (`bidirectional_unsupported`, as `client-core` refuses it).
    public static func involvesBidirectional(_ paths: [MeshRoutingPath]) -> Bool {
        paths.contains { $0.bidirectional }
    }

    /// The virtual address of a member id. The snapshot names a node that is not a member now by the address itself,
    /// which is sent back as it is: otherwise one such path would keep every path from being removed or changed.
    private static func address(of id: String, in known: [String: String]) -> String? {
        if let address = known[id] {
            return address
        }
        var four = in_addr()
        var six = in6_addr()
        return inet_pton(AF_INET, id, &four) == 1 || inet_pton(AF_INET6, id, &six) == 1 ? id : nil
    }

    /// Member id to virtual address without its prefix, this device included.
    private static func addresses(_ status: [String: Any]?) -> [String: String] {
        var known: [String: String] = [:]
        let rows = [status?["self"] as? [String: Any]].compactMap { $0 } + (status?["members"] as? [[String: Any]] ?? [])
        for row in rows {
            if let id = row["id"] as? String,
               let address = (row["address"] as? String)?.split(separator: "/").first, !address.isEmpty
            {
                known[id] = String(address)
            }
        }
        return known
    }
}
