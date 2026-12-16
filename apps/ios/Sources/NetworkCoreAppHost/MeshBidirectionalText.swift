import Foundation

/// The words of `view.mesh_bidirectional`'s catalogue keys (`crates/client-strings/catalogue.json`, `mesh.path.*`): the
/// answer of `MeshBidirectional` names a state, a reason or a note by key and the member to fill in, and every window
/// words them alike. The wording is the catalogue's; Apple has no catalogue reader yet (T9b-2).
extension MeshText {
    /// The sentence of a catalogue key, with `member` where the sentence names one. An unknown key reads as 「状态未知」.
    static func bidirectional(_ key: String?, member: String? = nil) -> String {
        let name = member ?? ""
        switch key {
        case "mesh.path.bidirectional_active": return String(localized: "双向已生效")
        case "mesh.path.bidirectional_fallback": return String(localized: "双向不可用")
        case "mesh.path.pending": return String(localized: "待确认")
        case "mesh.mark.first_hop_only": return String(localized: "仅保证第一跳")
        case "mesh.path.scoped": return String(localized: "按目的确认")
        case "mesh.path.mixed": return String(localized: "不同目的状态不一")
        case "mesh.path.state_unknown": return String(localized: "状态未知")
        case "mesh.path.bidirectional_default": return String(localized: "新连接改用默认路径。")
        case "mesh.path.bidirectional_rejected": return String(localized: "新连接被拒，已有映射继续使用。")
        case "mesh.path.untracked": return String(localized: "尚未确认目的")
        case "mesh.path.bidirectional_locked": return String(localized: "当前内核不支持双向路径")
        case "mesh.path.bidirectional_source": return String(localized: "对端看到的来源是最后一个途经点的组网虚拟地址。对端的日志和按地址设置的访问规则都以该地址为准，单凭对端日志无法区分使用同一途经点的成员。")
        case "mesh.path.bidirectional_bridge": return String(localized: "目的经外部桥接时，外部主机看到的是桥接出口地址。")
        case "mesh.path.bidirectional_reply": return String(localized: "回包从该途经点按默认组网选路送回本机。")
        case "mesh.path.bidirectional_mtu": return String(localized: "超过路径 MTU 的包会被丢弃，IPv4 即使允许分片也一样。请按提示的 MTU 减小报文。")
        case "mesh.path.hop_limit": return String(localized: "跳数超出上限")
        case "mesh.path.gateway_unknown": return String(localized: "未知网关")
        case "mesh.path.no_echo": return String(localized: "\(name) 探测无响应")
        case "mesh.path.pending_timeout": return String(localized: "\(name) 确认超时")
        case "mesh.path.no_forward": return String(localized: "\(name) 不支持按此路径转发")
        case "mesh.path.unreachable": return String(localized: "\(name) 不可达")
        case "mesh.path.bidirectional_unsupported": return String(localized: "\(name) 不支持双向路径")
        case "mesh.path.bidirectional_denied": return String(localized: "\(name) 未授权双向转换")
        case "mesh.path.bidirectional_unavailable": return String(localized: "\(name) 暂时无法完成双向转换")
        case "mesh.path.bidirectional_capacity": return String(localized: "\(name) 的转换容量不足")
        default: return String(localized: "状态未知")
        }
    }

    /// 「某网关：N 个目的生效，M 个已回落」.
    static func bidirectionalSummary(gateway: String?, active: Int, fallback: Int) -> String {
        let name = gateway ?? String(localized: "未知网关")
        return String(localized: "\(name)：\(active) 个目的生效，\(fallback) 个已回落")
    }

    /// 「原因（N 个目的）」.
    static func bidirectionalProblem(_ reason: String, count: Int) -> String {
        String(localized: "\(reason)（\(count) 个目的）")
    }
}

/// A bidirectional path row of `MeshBidirectional.view` as lines of text: the state word, the reason and what becomes of
/// new connections, the results per gateway, and the hint (source, bridge, reply, MTU). The path rows of the Mac's table
/// and of the phone's list draw the same lines.
struct MeshBidirectionalLines {
    let row: MeshObject

    /// The row of path `id`, if that path is bidirectional.
    static func find(_ id: String?, in rows: [MeshObject]) -> MeshBidirectionalLines? {
        rows.first { $0.string("id") == id }.map { MeshBidirectionalLines(row: $0) }
    }

    var state: String {
        MeshText.bidirectional(row.string("stateKey"))
    }

    /// Whether the state needs a look (`tone` is `warning`); in effect and neutral states do not.
    var warns: Bool {
        row.string("tone") == "warning"
    }

    /// The reason a fallen-back or first-hop-only path gives, nil when it has none to word.
    var reason: String? {
        guard let problem = row.object("problem"), let key = problem.string("key") else {
            return nil
        }
        return MeshText.bidirectional(key, member: problem.string("member"))
    }

    /// What becomes of new connections (fallback only).
    var consequence: String? {
        row.string("consequence").map { MeshText.bidirectional($0) }
    }

    /// The notes of a row that has no state of its own to give: no destination confirmed yet, or an engine that cannot edit it.
    var remarks: [String] {
        [row.string("untracked"), row.string("locked")].compactMap { $0 }.map { MeshText.bidirectional($0) }
    }

    /// The one line of the path's state: the word, then the reason and the consequence, then the remarks.
    var summary: [String] {
        [state] + [reason, consequence].compactMap { $0 } + remarks
    }

    /// One line per gateway of a path confirmed per destination, then one per problem under it: 「双向不可用」, the
    /// reason, what becomes of new connections, and how many destinations.
    var destinations: [String] {
        row.objects("destinations").flatMap { group -> [String] in
            let head = MeshText.bidirectionalSummary(
                gateway: group.string("gateway"),
                active: group.int("active") ?? 0,
                fallback: group.int("fallback") ?? 0
            )
            let problems = group.objects("problems").map { problem -> String in
                let reasoned = problem.string("key").map { MeshText.bidirectional($0, member: problem.string("member")) }
                let words = [problem.string("state").map { MeshText.bidirectional($0) }, reasoned,
                             problem.string("consequence").map { MeshText.bidirectional($0) }].compactMap { $0 }
                return MeshText.bidirectionalProblem(words.joined(separator: " · "), count: problem.int("count") ?? 0)
            }
            return [head] + problems
        }
    }

    /// The hint of the row: source, bridge (when the target is behind one), reply and MTU, in the order the answer lists.
    var hint: String {
        row.strings("notes").map { MeshText.bidirectional($0) }.joined(separator: " ")
    }
}

#if os(macOS)
extension MeshText {
    /// The sentence under 「作为双向途经点」: why the setting is read-only (`managed`, `not_saved`), what turning it on
    /// needs (`blocker`: `not_full`, `not_secure`, `relay_off`, `forward_off`), or what the setting does. Catalogue
    /// `mesh.waypoint.*`.
    static func waypointSentence(note: String?, blocker: String?, enabled: Bool) -> String {
        switch (note, blocker) {
        case ("managed", _): return String(localized: "此网络由设备配置管理，双向途经点设置只能在管理端修改。")
        case ("not_saved", _): return String(localized: "此网络来自配置文件，双向途经点设置需在配置文件中修改。")
        case (nil, "not_full") where !enabled: return String(localized: "仅完整节点可作为双向途经点。")
        case (nil, "not_secure") where !enabled: return String(localized: "需要网络处于安全模式。")
        case (nil, "relay_off") where !enabled: return String(localized: "需先开启「为其他成员转发」。")
        case (nil, "forward_off") where !enabled: return String(localized: "需先在网络配置中开启途经点中转。")
        default: return String(localized: "允许获授权的成员经本机访问对端并接收回包。只转换本网络内已验证身份的成员在授权范围内的流量。")
        }
    }
}
#endif
