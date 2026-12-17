import Foundation

/// Bidirectional custom paths and the waypoint owner's setting, as the Mac and phone windows show them: a Swift copy
/// of `view.mesh_bidirectional` (`crates/client-view/src/mesh/bidirectional.rs`; docs/architecture/mesh-client.md,
/// 双向路径与双向途经点). Apple does not call the shared layer yet, so the rules are written twice and
/// `crates/client-view/fixtures/mesh_bidirectional.json` is run against this file (`MeshBidirectionalTests`).
/// Registered in docs/compat-register.md; removed when Apple reads the shared layer (T9b-2).
///
/// Answers carry catalogue keys (`mesh.path.*`) and member names, not wording: `MeshText.bidirectional` words them.
public enum MeshBidirectional {
    /// The `mesh_features` entry of an engine that takes `routing.paths[].bidirectional` and
    /// `node.bidirectional_waypoint`.
    public static let feature = "mesh_path_bidirectional"

    private static let fallback = "mesh.path.bidirectional_fallback"

    /// The state word's key and tone. A state this client does not know is 「状态未知」 and raises no notice.
    private static func stateWords(_ state: String) -> (key: String, tone: String) {
        switch state {
        case "active": return ("mesh.path.bidirectional_active", "good")
        case "pending": return ("mesh.path.pending", "neutral")
        case "first_hop_only": return ("mesh.mark.first_hop_only", "warning")
        case "fallback": return (fallback, "warning")
        case "scoped": return ("mesh.path.scoped", "neutral")
        case "mixed": return ("mesh.path.mixed", "neutral")
        default: return ("mesh.path.state_unknown", "neutral")
        }
    }

    /// The sentence for a reason, as its key and the member to fill in; nil where it needs a member and there is none.
    private static func reasonKey(_ reason: String?, _ member: String?) -> (key: String, member: String?)? {
        let key: String
        switch reason {
        case "hop_limit": return ("mesh.path.hop_limit", nil)
        case "no_echo": key = "mesh.path.no_echo"
        case "pending_timeout": key = "mesh.path.pending_timeout"
        case "unsupported", "not_relay": key = "mesh.path.no_forward"
        case "bidirectional_unsupported": key = "mesh.path.bidirectional_unsupported"
        case "bidirectional_denied": key = "mesh.path.bidirectional_denied"
        case "bidirectional_unavailable": key = "mesh.path.bidirectional_unavailable"
        case "bidirectional_capacity": key = "mesh.path.bidirectional_capacity"
        default: key = "mesh.path.unreachable"
        }
        return member.map { (key, $0) }
    }

    private static func problem(_ reason: String?, _ member: String?) -> Any {
        guard let line = reasonKey(reason, member) else {
            return NSNull()
        }
        return ["key": line.key, "member": MeshView.orNull(line.member)] as [String: Any]
    }

    /// What becomes of new connections of a fallen-back path: refused for `bidirectional_capacity` (mappings already
    /// made keep working), else sent on the default path.
    private static func consequence(_ reason: String?) -> String {
        reason == "bidirectional_capacity" ? "mesh.path.bidirectional_rejected" : "mesh.path.bidirectional_default"
    }

    private struct Line: Equatable {
        let key: String?
        let member: String?
        let consequence: String
    }

    private struct Group {
        let gateway: String?
        var active = 0
        var fallback = 0
        var problems: [(line: Line, count: Int)] = []
    }

    /// The tracked destinations by gateway, in the order the kernel lists them; see `destinations` in the Rust copy.
    private static func destinations(_ members: [[String: Any]], _ path: Any?) -> [[String: Any]] {
        var groups: [Group] = []
        for item in MeshView.list(path, "destinationStates") {
            let gateway = MeshView.optText(item, "gateway").map { MeshView.memberName(members, $0) }
            let count = MeshView.unsigned((item as? [String: Any])?["count"]) ?? 1
            var slot = groups.firstIndex { $0.gateway == gateway }
            if slot == nil {
                groups.append(Group(gateway: gateway))
                slot = groups.count - 1
            }
            guard let slot else {
                continue
            }
            switch MeshView.text(item, "state") {
            case "active":
                groups[slot].active += count
            case "fallback":
                groups[slot].fallback += count
                let member = MeshView.optText(item, "unreachable").map { MeshView.memberName(members, $0) }
                let reason = MeshView.optText(item, "reason")
                // No sentence for the reason (it needs a member and there is none), but the destination is still
                // unavailable and its new connections still have a consequence.
                let reasoned = reasonKey(reason, member)
                let line = Line(key: reasoned?.key, member: reasoned?.member, consequence: consequence(reason))
                if let known = groups[slot].problems.firstIndex(where: { $0.line == line }) {
                    groups[slot].problems[known].count += count
                } else {
                    groups[slot].problems.append((line, count))
                }
            default:
                break
            }
        }
        return groups.map { group in
            [
                "gateway": MeshView.orNull(group.gateway),
                "active": group.active,
                "fallback": group.fallback,
                "problems": group.problems.map { entry -> [String: Any] in
                    [
                        "key": MeshView.orNull(entry.line.key),
                        "member": MeshView.orNull(entry.line.member),
                        "state": fallback,
                        "consequence": entry.line.consequence,
                        "count": entry.count,
                    ]
                },
            ]
        }
    }

    private static func row(_ status: Any?, _ members: [[String: Any]], _ path: Any?, canEdit: Bool) -> [String: Any] {
        // A path without a state is not known to be in effect: 「状态未知」, never 「双向已生效」.
        let state = MeshView.optText(path, "state") ?? "unknown"
        let words = stateWords(state)
        let reason = MeshView.optText(path, "reason")
        let member = MeshView.optText(path, "unreachable").map { MeshView.memberName(members, $0) }
        let top = state == "fallback" || state == "first_hop_only"
        let tracked = destinations(members, path)
        let untracked = (state == "scoped" || state == "mixed") && tracked.isEmpty
        return [
            "id": MeshView.text(path, "id"),
            "state": state,
            "stateKey": words.key,
            "tone": words.tone,
            "problem": top ? problem(reason, member) : NSNull(),
            "consequence": state == "fallback" ? consequence(reason) : NSNull(),
            "destinations": tracked,
            "untracked": untracked ? "mesh.path.untracked" : NSNull(),
            "locked": canEdit ? NSNull() : "mesh.path.bidirectional_locked",
            "notes": notes(bridge: behindBridge(status, of: path)),
        ]
    }

    /// The keys of the explanations of a bidirectional path, in the order they are shown.
    private static func notes(bridge: Bool) -> [String] {
        ["mesh.path.bidirectional_source"]
            + (bridge ? ["mesh.path.bidirectional_bridge"] : [])
            + ["mesh.path.bidirectional_reply", "mesh.path.bidirectional_mtu"]
    }

    private static func behindBridge(_ status: Any?, of path: Any?) -> Bool {
        let target = (path as? [String: Any])?["target"]
        return MeshView.optText(target, "subnet").map { behindBridge(status, target: $0) } ?? false
    }

    /// Whether `target` holds or lies inside a network reached through an external bridge, so that the external host sees
    /// the bridge's address (`kind: external` in the snapshot's subnets).
    private static func behindBridge(_ status: Any?, target: String) -> Bool {
        guard let target = MeshView.Cidr(target) else {
            return false
        }
        return MeshView.list(status, "subnets")
            .filter { MeshView.subnetKind($0) == "external" }
            .compactMap { MeshView.Cidr(MeshView.text($0, "cidr")) }
            .contains { target.contains($0.address) || $0.contains(target.address) }
    }

    /// Whether `target` (the subnet being edited) is behind an external bridge: the 「外部主机看到桥接出口地址」 note applies.
    public static func isBehindBridge(status: Any?, target: String) -> Bool {
        behindBridge(status, target: target)
    }

    private static func key(_ member: [String: Any]) -> String? {
        MeshView.optText(member, "authenticatedStaticKey")
    }

    /// The waypoint owner's setting (`network.waypoint`, which the app adds from the saved network):
    /// `{ offered, canEdit, note, enabled, blocker, grants, members, unverified }`, see the Rust copy.
    private static func waypoint(_ status: Any?, _ members: [[String: Any]], canSet: Bool) -> [String: Any] {
        let object = status as? [String: Any]
        let network = object?["network"]
        let own = object?["self"]
        let setting = (network as? [String: Any])?["waypoint"] as? [String: Any]
        let running = ["joined", "partial"].contains(MeshView.text(network, "state"))
        let full = MeshView.optText(own, "role").map { $0 != "client" } ?? false
        let managed = MeshView.bool(network, "deviceManaged") == true
        let note: Any
        if managed {
            note = "managed"
        } else if setting == nil {
            note = "not_saved"
        } else {
            note = NSNull()
        }
        func flag(_ name: String) -> Bool { MeshView.bool(setting, name) == true }
        let blocker: Any
        if !flag("fullNode") {
            blocker = "not_full"
        } else if !flag("secure") {
            blocker = "not_secure"
        } else if !flag("relay") {
            blocker = "relay_off"
        } else if !flag("waypointRelay") {
            blocker = "forward_off"
        } else {
            blocker = NSNull()
        }
        let others = members.filter { $0["self"] == nil }
        let verified = others.filter { key($0) != nil }
        let grants = MeshView.list(setting, "grants").map { grant -> [String: Any] in
            let memberKey = MeshView.text(grant, "memberKey")
            let holder = verified.first { key($0) == memberKey }
            return [
                "memberKey": memberKey,
                "kind": MeshView.text(grant, "kind"),
                "target": MeshView.text(grant, "target"),
                "name": MeshView.orNull(holder.map { MeshView.memberName(members, MeshView.text($0, "id")) }),
            ]
        }
        let offered = running && full
        return [
            "offered": offered,
            "canEdit": offered && canSet && note is NSNull,
            "note": note,
            "enabled": flag("enabled"),
            "blocker": blocker,
            "grants": grants,
            "members": verified.map { member -> [String: Any] in
                let id = MeshView.text(member, "id")
                return [
                    "id": id,
                    "name": MeshView.memberName(members, id),
                    "key": MeshView.orNull(key(member)),
                    "address": MeshView.orNull(MeshView.optText(member, "address").map { MeshView.bareAddress($0) }),
                ]
            },
            "unverified": others.count - verified.count,
        ]
    }

    /// `{ canEdit, canSetWaypoint, rows, bridge, notes, waypoint }`: the bidirectional part of the path page and the
    /// waypoint setting. `target` is the subnet being edited. See `view` in the Rust copy.
    public static func view(
        status: Any?,
        capabilities: TunnelMeshStatus.Capabilities?,
        target: String? = nil
    ) -> [String: Any] {
        let canEdit = capabilities?.canBidirectionalPaths == true
        let canSet = capabilities?.canSetBidirectionalWaypoint == true
        let members = MeshView.allMembers(status)
        let rows = MeshView.list(status, "paths")
            .filter { MeshView.bool($0, "bidirectional") == true }
            .map { row(status, members, $0, canEdit: canEdit) }
        return [
            "canEdit": canEdit,
            "canSetWaypoint": canSet,
            "rows": rows,
            "bridge": target.map { behindBridge(status, target: $0) } ?? false,
            "notes": [
                "source": "mesh.path.bidirectional_source",
                "bridge": "mesh.path.bidirectional_bridge",
                "reply": "mesh.path.bidirectional_reply",
                "mtu": "mesh.path.bidirectional_mtu",
            ],
            "waypoint": waypoint(status, members, canSet: canSet),
        ]
    }
}
