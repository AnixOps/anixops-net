import Foundation

/// The switch 「为其他成员转发」 (docs/architecture/mesh-client.md, 为其他成员转发): who is offered it, how its choice is
/// kept, and the words for the engine's refusals. The rules are those of `crates/client-view/src/mesh_relay.rs` and
/// `crates/client-core/src/backend/mesh/relay.rs`; `crates/client-view/fixtures/cases.json` is run against `offered`.
public enum MeshRelay {
    /// The `platform` of a desktop window: the only one offered the switch.
    public static let desktop = "desktop"

    /// The platform of this build: the Mac is a desktop, an iPhone or iPad is not.
    public static var platform: String {
        #if os(macOS)
        return desktop
        #else
        return "mobile"
        #endif
    }

    /// `self.role` the kernel gives an access node (an endpoint); every other role is a full node.
    private static let accessRole = "client"

    /// Whether the switch is offered for `status` on `platform`: a desktop, a joined (or partly joined) network and a
    /// full node. A snapshot that does not say what role the device has is not offered it.
    public static func offered(status: Any?, platform: String) -> Bool {
        let object = status as? [String: Any]
        let state = (object?["network"] as? [String: Any])?["state"] as? String
        let role = (object?["self"] as? [String: Any])?["role"] as? String
        return platform == desktop && ["joined", "partial"].contains(state ?? "") && role.map { $0 != accessRole } == true
    }

    /// `canSetRelay` of the region panel: the engine lists the command, and when the window names its platform, the
    /// device is offered the switch as well. Without a platform the capability alone decides.
    public static func canSet(listed: Bool, status: Any?, platform: String?) -> Bool {
        guard let platform else {
            return listed
        }
        return listed && offered(status: status, platform: platform)
    }

    /// The code of an engine refusal of `mesh_set_relay` as the page words it: `invalid_argument` carries its reason in
    /// `detail`, so the two reasons the user can act on get codes of their own. Any other code stays as it is.
    public static func refusalCode(_ code: String, detail: String?) -> String {
        guard code == "invalid_argument" else {
            return code
        }
        if detail?.contains("waypoint_relay") == true {
            return "relay_waypoint_on"
        }
        if detail?.contains("do not relay") == true {
            return "relay_not_full"
        }
        return code
    }
}

extension MeshNetwork {
    private var nodeObject: (root: [String: Any], node: [String: Any])? {
        guard let root = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return nil
        }
        return (root, root["node"] as? [String: Any] ?? [:])
    }

    /// What the saved configuration says about relaying for other members: `node.relay`, off when it says nothing.
    public var relay: Bool {
        nodeObject?.node["relay"] as? Bool ?? false
    }

    /// Whether the configuration turns `node.waypoint_relay` on: the kernel then keeps relaying on.
    public var waypointRelay: Bool {
        nodeObject?.node["waypoint_relay"] as? Bool ?? false
    }

    /// This network with `node.relay` set (the rest of the configuration as it was). Nil when the saved text is not a
    /// JSON object.
    public func settingRelay(_ enabled: Bool) -> MeshNetwork? {
        guard var parts = nodeObject else {
            return nil
        }
        parts.node["relay"] = enabled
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
    /// Keeps the choice of the switch in the saved network (`node.relay`), which every start hands to the engine; the
    /// engine itself keeps it only until it stops. False, with nothing changed, when no network of that name is saved
    /// or its configuration cannot be rewritten.
    @discardableResult
    public static func setRelay(_ name: String, _ enabled: Bool, _ defaults: UserDefaults = .standard) -> Bool {
        var networks = load(defaults)
        guard let index = networks.firstIndex(where: { $0.name == name }),
              let next = networks[index].settingRelay(enabled)
        else {
            return false
        }
        networks[index] = next
        store(networks, defaults)
        return true
    }
}
