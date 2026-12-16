import Foundation

/// One grant of the waypoint setting: a member (by its verified static key, 32 bytes in standard base64) and the one
/// member address or the one subnet it may reach through this device (`node.bidirectional_waypoint.grants`).
public struct MeshWaypointGrant: Equatable {
    public let memberKey: String
    /// `true` for a subnet (`to_subnet`), `false` for one member address (`to_peer`).
    public let isSubnet: Bool
    public let target: String

    public init(memberKey: String, isSubnet: Bool, target: String) {
        self.memberKey = memberKey
        self.isSubnet = isSubnet
        self.target = target
    }

    public var json: [String: Any] {
        ["member_key": memberKey, isSubnet ? "to_subnet" : "to_peer": target]
    }
}

/// The owner's setting 「作为双向途经点」, as `mesh_set_bidirectional_waypoint` takes it: replaced as a whole.
public struct MeshWaypointSetting: Equatable {
    public var enabled: Bool
    public var grants: [MeshWaypointGrant]

    public init(enabled: Bool, grants: [MeshWaypointGrant]) {
        self.enabled = enabled
        self.grants = grants
    }

    public var json: [String: Any] {
        ["enabled": enabled, "grants": grants.map(\.json)]
    }

    /// The setting from the waypoint part of `MeshBidirectional.view` (`enabled`, `grants[{ memberKey, kind, target }]`).
    public init(view: [String: Any]?) {
        enabled = view?["enabled"] as? Bool == true
        grants = (view?["grants"] as? [[String: Any]] ?? []).compactMap { grant in
            guard let key = grant["memberKey"] as? String, let target = grant["target"] as? String else {
                return nil
            }
            return MeshWaypointGrant(memberKey: key, isSubnet: grant["kind"] as? String == "subnet", target: target)
        }
    }

    /// A grant a person typed: a subnet when it has a prefix length, one member address otherwise. Nil for an empty
    /// target; whether it is valid is `MeshWaypoint.checked`'s to say.
    public static func grant(key: String, target: String) -> MeshWaypointGrant? {
        let text = target.trimmingCharacters(in: .whitespaces)
        return text.isEmpty ? nil : MeshWaypointGrant(memberKey: key, isSubnet: text.contains("/"), target: text)
    }

    /// The grants with `grant` put back at `place` (undoing a removal); unchanged when the same member and target are
    /// already there, so that undoing twice or after a re-add does not duplicate it.
    public func putting(_ grant: MeshWaypointGrant, at place: Int) -> MeshWaypointSetting {
        guard !grants.contains(where: { $0.memberKey == grant.memberKey && $0.target == grant.target }) else {
            return self
        }
        var list = grants
        list.insert(grant, at: min(max(place, 0), list.count))
        return MeshWaypointSetting(enabled: enabled, grants: list)
    }
}

/// The checks `client-core` makes before it saves the setting (`backend/mesh/bidirectional.rs`, `checked`), and the
/// merge of the saved setting into the snapshot (`network.waypoint`). Apple does not call the shared layer yet
/// (docs/compat-register.md, `MeshBidirectional.swift`); the kernel checks the address ranges again.
public enum MeshWaypoint {
    /// The grants shown before 显示全部（N） (density N26).
    public static let folded = 5
    private static let keyBytes = 32

    /// `mesh.failure.<code>` of a setting that is refused before anything is sent.
    public enum Refusal: String, Error {
        case invalid = "waypoint_invalid"
        case notFull = "waypoint_not_full"
        case notSecure = "waypoint_not_secure"
        case relayOff = "waypoint_relay_off"
        case forwardOff = "waypoint_forward_off"
        case unsupported = "waypoint_unsupported"
    }

    /// `setting` as it would be saved in `network`: grants checked and without duplicates; turning it on needs a full
    /// node in secure mode with relaying and waypoint relaying on.
    public static func checked(_ setting: MeshWaypointSetting, in network: MeshNetwork) -> Result<MeshWaypointSetting, Refusal> {
        let own = network.ownAddress
        var grants: [MeshWaypointGrant] = []
        for grant in setting.grants {
            guard let data = Data(base64Encoded: grant.memberKey), data.count == keyBytes else {
                return .failure(.invalid)
            }
            var target = grant.target.trimmingCharacters(in: .whitespaces)
            // Saved in the canonical form (`address` or `address/length`, as `client-core` writes it), so that
            // `2001:DB8::1` and `2001:db8:0::1` are one grant.
            if grant.isSubnet {
                guard let range = MeshView.Cidr(target), target.contains("/"), !hasHostBits(range),
                      let text = canonical(range.address)
                else {
                    return .failure(.invalid)
                }
                if let own, overlaps(own, range) {
                    return .failure(.invalid)
                }
                target = "\(text)/\(range.prefix)"
            } else {
                guard !target.contains("/"), let address = MeshView.Address(target), let text = canonical(address) else {
                    return .failure(.invalid)
                }
                if let own, own.address == address {
                    return .failure(.invalid)
                }
                target = text
            }
            let next = MeshWaypointGrant(memberKey: grant.memberKey, isSubnet: grant.isSubnet, target: target)
            if !grants.contains(next) {
                grants.append(next)
            }
        }
        if setting.enabled {
            if !network.isFullNode { return .failure(.notFull) }
            if !network.isSecure { return .failure(.notSecure) }
            if !network.relay { return .failure(.relayOff) }
            if !network.waypointRelay { return .failure(.forwardOff) }
        }
        return .success(MeshWaypointSetting(enabled: setting.enabled, grants: grants))
    }

    /// The address as `std::net::IpAddr` writes it: dotted decimal, or lower-case compressed IPv6.
    private static func canonical(_ address: MeshView.Address) -> String? {
        var buffer = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
        let written = address.bytes.withUnsafeBytes {
            inet_ntop(address.v6 ? AF_INET6 : AF_INET, $0.baseAddress, &buffer, socklen_t(buffer.count))
        }
        return written == nil ? nil : String(cString: buffer)
    }

    private static func hasHostBits(_ range: MeshView.Cidr) -> Bool {
        var remaining = range.prefix
        for byte in range.address.bytes {
            let bits = min(max(remaining, 0), 8)
            let mask = UInt8(truncatingIfNeeded: 0xFF << (8 - bits))
            if byte & ~mask != 0 {
                return true
            }
            remaining -= 8
        }
        return false
    }

    /// Two networks overlap when the shorter prefix holds the other's address (the same family only).
    private static func overlaps(_ a: MeshView.Cidr, _ b: MeshView.Cidr) -> Bool {
        let (short, long) = a.prefix <= b.prefix ? (a, b) : (b, a)
        return short.contains(long.address)
    }

    /// `status` with `network.waypoint` set from the saved network it names (`mark_saved` in `client-core`): the kernel's
    /// snapshot does not give the grants back. A network that is not saved here has none, which reads as read-only.
    public static func marking(_ status: [String: Any], saved: [MeshNetwork]) -> [String: Any] {
        guard var network = status["network"] as? [String: Any], let id = network["id"] as? String,
              let known = saved.first(where: { $0.name == id })
        else {
            return status
        }
        network["waypoint"] = known.waypointSummary
        var marked = status
        marked["network"] = network
        return marked
    }
}

extension MeshNetwork {
    private var parts: (root: [String: Any], node: [String: Any], network: [String: Any])? {
        guard let root = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return nil
        }
        return (root, root["node"] as? [String: Any] ?? [:], root["network"] as? [String: Any] ?? [:])
    }

    /// `node.role` is `full` or missing for a full node (a Mac); the access node is a different role.
    var isFullNode: Bool {
        (parts?.node["role"] as? String).map { $0 == "full" } ?? true
    }

    /// Secure mode: `network.secure_mode`, or a network that is not `legacy`, and a cipher other than none.
    var isSecure: Bool {
        let network = parts?.network
        let mode = network?["secure_mode"] as? Bool ?? (network?["kind"] as? String != "legacy")
        return mode && network?["cipher"] as? String != "none"
    }

    /// This device's own virtual address (`node.address`, with or without a prefix length).
    var ownAddress: MeshView.Cidr? {
        (parts?.node["address"] as? String).flatMap { MeshView.Cidr($0) }
    }

    /// The saved setting: off and without grants when the configuration says nothing.
    public var waypointSetting: MeshWaypointSetting {
        let saved = parts?.node["bidirectional_waypoint"] as? [String: Any]
        let grants = (saved?["grants"] as? [[String: Any]] ?? []).compactMap { grant -> MeshWaypointGrant? in
            guard let key = grant["member_key"] as? String else {
                return nil
            }
            if let peer = grant["to_peer"] as? String {
                return MeshWaypointGrant(memberKey: key, isSubnet: false, target: peer)
            }
            return (grant["to_subnet"] as? String).map { MeshWaypointGrant(memberKey: key, isSubnet: true, target: $0) }
        }
        return MeshWaypointSetting(enabled: saved?["enabled"] as? Bool == true, grants: grants)
    }

    /// `network.waypoint` of the snapshot: the setting and what turning it on needs.
    var waypointSummary: [String: Any] {
        let setting = waypointSetting
        return [
            "enabled": setting.enabled,
            "grants": setting.grants.map { ["memberKey": $0.memberKey, "kind": $0.isSubnet ? "subnet" : "peer", "target": $0.target] },
            "secure": isSecure,
            "fullNode": isFullNode,
            "relay": relay,
            "waypointRelay": waypointRelay,
        ]
    }

    /// This network with `node.bidirectional_waypoint` set, the rest of the configuration as it was.
    public func settingWaypoint(_ setting: MeshWaypointSetting) -> MeshNetwork? {
        guard var parts else {
            return nil
        }
        parts.node["bidirectional_waypoint"] = setting.json
        parts.root["node"] = parts.node
        guard let data = try? JSONSerialization.data(withJSONObject: parts.root, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8)
        else {
            return nil
        }
        return MeshNetwork(name: name, config: text, joined: joined)
    }
}

extension MeshNetworkLibrary {
    /// Keeps the setting in the saved network, which every start hands to the engine. False, with nothing changed,
    /// when no network of that name is saved or its configuration cannot be rewritten.
    @discardableResult
    public static func setWaypoint(_ name: String, _ setting: MeshWaypointSetting, _ defaults: UserDefaults = .standard) -> Bool {
        var networks = load(defaults)
        guard let index = networks.firstIndex(where: { $0.name == name }),
              let next = networks[index].settingWaypoint(setting)
        else {
            return false
        }
        networks[index] = next
        store(networks, defaults)
        return true
    }
}
