import Foundation
import Security

/// A 组网 (mesh) network this device saved: the kernel's `config_version: 1` network configuration without its
/// secret (docs/architecture/mesh-client.md; networkcore_anixops docs/architecture/mesh-module.md, 配置). The secret
/// is in the shared Keychain (`MeshNetworkLibrary.secretAccount(_:)`), and goes into the configuration only when
/// the configuration is handed to the engine (`runtimeConfig(secret:privateKey:instanceID:)`). The network's static
/// private key (`node.private_key`) and the device instance id (`node.instance_id`) are made and kept by the network
/// extension alone (`MeshKeyStore`); the app never holds them. Phones are access nodes: no listening port,
/// no relay, no advertised subnets. A Mac is a full node that listens (`MeshListen`).
public struct MeshNetwork: Codable, Equatable, Identifiable {
    /// `network.name`: the network's id in the status snapshot and the mesh outbound's tag.
    public var name: String
    /// The configuration as JSON text, without `network.secret`.
    public var config: String
    /// Joined by this device: the network goes into the tunnel profile.
    public var joined: Bool
    /// 仅记录客户端选择的端口，不向内核传递此标记。
    public internal(set) var automaticPort: UInt16?

    public var id: String { name }

    public init(name: String, config: String, joined: Bool) {
        self.name = name
        self.config = config
        self.joined = joined
    }

    /// The configuration the engine takes: this one with `network.secret` filled in, and `node.private_key` /
    /// `node.instance_id` when given (the node section is made if the saved text has none). Only the extension
    /// passes the key and the instance id. Nil when the saved text is not a JSON object.
    public func runtimeConfig(secret: String, privateKey: String? = nil, instanceID: String? = nil) -> [String: Any]? {
        guard var object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return nil
        }
        var network = object["network"] as? [String: Any] ?? [:]
        network["secret"] = secret
        object["network"] = network
        if privateKey != nil || instanceID != nil {
            var node = object["node"] as? [String: Any] ?? [:]
            if let privateKey {
                node["private_key"] = privateKey
            }
            if let instanceID {
                node["instance_id"] = instanceID
            }
            object["node"] = node
        }
        return object
    }

    /// `mesh_save_network`'s argument as JSON text. Nil as for `runtimeConfig`.
    public func runtimeConfigJSON(secret: String, privateKey: String? = nil, instanceID: String? = nil) -> String? {
        guard let object = runtimeConfig(secret: secret, privateKey: privateKey, instanceID: instanceID),
              let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes])
        else {
            return nil
        }
        return String(data: data, encoding: .utf8)
    }

    /// Whether the configuration has no `node.address`. The kernel requires it for every network (`address_allocations`
    /// from a panel are display evidence only), so such a network never starts (the engine refuses it, code 6) and the page
    /// says so instead of waiting for it (`address_missing`). Mirrors client-core's `mesh::address_missing`: a blank
    /// address is only missing unless the kernel takes it for this network (`legacy`, `MeshAddressPlan.kernelAcceptsAutoAddress`).
    public var addressMissing: Bool {
        lacksAddress(autoAddress: MeshAddressPlan.kernelAcceptsAutoAddress)
    }

    /// `addressMissing` for a kernel that does (`autoAddress`) or does not take a blank address.
    public func lacksAddress(autoAddress: Bool) -> Bool {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return false
        }
        let node = object["node"] as? [String: Any]
        let fixed = (node?["address"] as? String).map { !$0.trimmingCharacters(in: .whitespaces).isEmpty } ?? false
        if fixed { return false }
        let kind = (object["network"] as? [String: Any])?["kind"] as? String
        return !(kind == "legacy" && autoAddress)
    }

    /// The default path policy a configuration without `routing.policy` runs with.
    public static let defaultPolicy = "latency"

    /// The custom paths and the default policy the saved configuration holds (`routing.paths`, `routing.policy`):
    /// none and `defaultPolicy` when it names none. Nil when the saved text is not a JSON object.
    public var routing: (paths: [MeshRoutingPath], policy: String)? {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return nil
        }
        let routing = object["routing"] as? [String: Any]
        let paths = (routing?["paths"] as? [Any] ?? []).compactMap { MeshRoutingPath(json: $0) }
        let policy = routing?["policy"] as? String ?? Self.defaultPolicy
        return (paths, policy)
    }

    /// This network with `routing.paths` and `routing.policy` set to what is given (the rest of the configuration
    /// as it was), as the kernel's configuration form. Nil when the saved text is not a JSON object.
    public func settingRouting(paths: [MeshRoutingPath]? = nil, policy: String? = nil) -> MeshNetwork? {
        guard var object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return nil
        }
        var routing = object["routing"] as? [String: Any] ?? [:]
        if let paths {
            routing["paths"] = paths.map(\.json)
        }
        if let policy {
            routing["policy"] = policy
        }
        object["routing"] = routing
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8)
        else {
            return nil
        }
        var updated = self
        updated.config = text
        return updated
    }

    /// The encryption mode as the status snapshot words it: `forward_secrecy`, `standard` or `none`; nil when the
    /// saved text is not a JSON object.
    public var security: String? {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any] else {
            return nil
        }
        return Self.encryptedSecurity(object["network"] as? [String: Any])?.rawValue ?? "none"
    }

    private static func encryptedSecurity(_ network: [String: Any]?) -> MeshNetworkDraft.Security? {
        guard network?["cipher"] as? String != "none" else { return nil }
        // The kernel defaults managed networks to secure mode and legacy networks to the standard handshake.
        let secure = MeshView.bool(network, "secure_mode") ?? (network?["kind"] as? String != "legacy")
        return secure ? .forwardSecrecy : .standard
    }

    /// Form values for a saved encrypted network. The replacement secret starts empty.
    public var editDraft: MeshNetworkDraft? { editableConfiguration?.draft }

    fileprivate var editableConfiguration: (object: [String: Any], draft: MeshNetworkDraft)? {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any],
              MeshNetworkDraft.integer(object["config_version"]) == 1,
              let network = object["network"] as? [String: Any],
              network["name"] as? String == name, let security = Self.encryptedSecurity(network),
              object["node"] == nil || object["node"] is NSNull || object["node"] is [String: Any],
              let peers = MeshNetworkDraft.savedPeerLines(object["peers"])
        else { return nil }
        var draft = MeshNetworkDraft()
        draft.name = name
        draft.peers = peers
        draft.address = MeshView.text(object["node"], "address")
        draft.range = MeshView.text(object["node"], "auto_network")
        draft.security = security
        return (object, draft)
    }

    /// The network's key in the profile's `routing.outbounds` (`[A-Za-z0-9._-]` only): `mesh-` and the name, or
    /// `mesh-x` and the name's UTF-8 bytes in hex when the name has other characters, so two names never share a key.
    public var outboundKey: String {
        let allowed = name.unicodeScalars.allSatisfy { scalar in
            scalar.isASCII && (CharacterSet.alphanumerics.contains(scalar) || scalar == "." || scalar == "_" || scalar == "-")
        }
        if allowed, !name.isEmpty {
            return "mesh-\(name)"
        }
        return "mesh-x" + name.utf8.map { String(format: "%02x", $0) }.joined()
    }

    /// The `routing.outbounds` entry: `{"type":"mesh"}` with the configuration, its secret and its private key.
    /// Nil as for `runtimeConfig`.
    public func outboundEntry(secret: String, privateKey: String? = nil, instanceID: String? = nil) -> [String: JSONValue]? {
        guard let text = runtimeConfigJSON(secret: secret, privateKey: privateKey, instanceID: instanceID),
              var entry = try? JSONDecoder().decode([String: JSONValue].self, from: Data(text.utf8))
        else {
            return nil
        }
        entry["type"] = .string("mesh")
        return entry
    }
}

/// The add and edit forms hold the name, secret, peers, virtual address and encryption mode. The
/// region is assigned by the network, and the name other members show is the device name.
public struct MeshNetworkDraft: Equatable {
    public enum Security: String, CaseIterable {
        /// Managed network, secure mode (forward secrecy).
        case forwardSecrecy = "forward_secrecy"
        /// A network in migration that runs the older mode (no forward secrecy), encrypted.
        case standard
    }

    public enum Problem: Equatable {
        case name
        case secret
        case peers
        case peer(String)
        /// The address is empty and the kernel does not take a blank one (`MeshAddressPlan.kernelAcceptsAutoAddress`).
        case addressMissing
        case address
        /// The range of an automatic address is not a private IPv4 network.
        case range
        /// A fixed address and a range are both given.
        case rangeWithAddress
        /// A forward-secrecy network needs a fixed address: the automatic one is for the standard mode.
        case autoNeedsStandard
        /// No encryption mode is chosen: the form starts without one and never picks one for the user.
        case encryptionMissing
    }

    /// The default listening port of mesh members.
    public static let defaultPort: UInt16 = 11010

    public var name = ""
    public var secret = ""
    /// One peer per line: `host:port`, `[v6]:port` or `host`, optionally with `tcp://` or `udp://` in front.
    public var peers = ""
    /// The IPv4 virtual address with its prefix, such as `192.0.2.5/24`. Blank is the automatic address, once the
    /// kernel takes it (`autoAddress`); until then it is required.
    public var address = ""
    /// The range of an automatic address (`node.auto_network`), such as `10.88.0.0/24`; only with a blank address.
    public var range = ""
    /// 内网域名: whether the network resolves internal domain names (`dns.enabled`). On for a network the user adds.
    public var internalDomains = true
    /// Whether the kernel takes a blank address. The form shows the range field only then.
    public var autoAddress = MeshAddressPlan.kernelAcceptsAutoAddress
    /// Nil until the user chooses: nothing is preselected, detected or assumed.
    public var security: Security?

    public init() {}

    /// The first thing wrong with the form, or nil when it can be saved.
    public var problem: Problem? {
        let name = name.trimmingCharacters(in: .whitespaces)
        // An embedded NUL would truncate the name at the C interface.
        if name.isEmpty || name.count > 64 || name.utf8.contains(0)
            || name.contains(where: { $0.isNewline || $0 == "/" })
        {
            return .name
        }
        if secret.isEmpty {
            return .secret
        }
        return editProblem
    }

    /// An edit keeps the name and treats an empty replacement secret as keeping the saved secret.
    public var editProblem: Problem? {
        let parsed = parsedPeers
        if let invalid = parsed.invalid { return .peer(invalid) }
        if parsed.values.isEmpty { return .peers }
        if let addressProblem {
            return addressProblem
        }
        return security == nil ? .encryptionMissing : nil
    }

    /// What is wrong with the virtual address and the range, as `MeshAddressPlan` reads them; nil when they are fine.
    public var addressProblem: Problem? {
        guard case let .failure(problem) = plan else { return nil }
        switch problem {
        case .addressMissing: return .addressMissing
        case .address: return .address
        case .range: return .range
        case .rangeWithAddress: return .rangeWithAddress
        case .autoNeedsStandard: return .autoNeedsStandard
        }
    }

    private var plan: Result<MeshAddressPlan.Plan, MeshAddressPlan.Problem> {
        MeshAddressPlan.plan(
            address: address, range: range, standard: security.map { $0 == .standard }, autoAddress: autoAddress
        )
    }

    enum Field: String {
        case peers, address, range, standard, listen, secret
    }

    struct Peer: Equatable {
        let server: String
        let port: UInt16
        let transport: String

        var json: [String: Any] { ["server": server, "port": Int(port), "transport": transport] }
    }

    typealias Review = (fields: [Field], changed: Bool, listen: UInt16?, peers: [Peer], invalidPeer: String?)

    private var parsedPeers: (values: [Peer], invalid: String?) {
        var values: [Peer] = []
        for entry in peers.components(separatedBy: CharacterSet(charactersIn: "\r\n")) {
            let line = Self.trim(entry)
            if line.isEmpty { continue }
            guard let peer = Self.peer(line) else { return ([], line) }
            values.append(Peer(server: peer.server, port: peer.port, transport: peer.transport))
        }
        return (values, nil)
    }

    /// Mirrors client-view's mesh_form review. Port comparison is exercised by the shared fixtures.
    func review(from initial: Self?, listen: String = "", initialListen: String = "") -> Review {
        let entered = parsedPeers
        guard let initial else {
            return ([], true, nil, entered.values, entered.invalid)
        }
        let rawPort = Self.trim(listen)
        let next = Self.peerPort(rawPort[...])
        let previous = Self.peerPort(Self.trim(initialListen)[...])
        let portChanged = !rawPort.isEmpty && (next == nil || next != previous)
        var fields: [Field] = []
        if entered != initial.parsedPeers { fields.append(.peers) }
        if Self.trim(address) != Self.trim(initial.address) { fields.append(.address) }
        if Self.trim(range) != Self.trim(initial.range) { fields.append(.range) }
        if security != initial.security { fields.append(.standard) }
        if portChanged { fields.append(.listen) }
        if !secret.isEmpty { fields.append(.secret) }
        return (fields, !fields.isEmpty, portChanged ? next : nil, entered.values, entered.invalid)
    }

    public func hasChanges(from initial: Self) -> Bool {
        review(from: initial).changed
    }

    /// Whether saving would switch a network that is a bidirectional waypoint to the standard (legacy) mode: the kernel
    /// rejects such a configuration as a whole, so the edit is refused first (`edit_waypoint_standard`, as client-core).
    public func switchesWaypointToStandard(of original: MeshNetwork, from initial: Self? = nil) -> Bool {
        guard security == .standard, original.waypointSetting.enabled, let saved = original.editableConfiguration else {
            return false
        }
        return saved.draft.security != .standard && review(from: initial ?? saved.draft).fields.contains(.standard)
    }

    /// Applies only the fields changed since opening the form to the latest saved configuration.
    public func applying(to original: MeshNetwork, from initial: Self? = nil) -> MeshNetwork? {
        guard name == original.name, initial == nil || initial?.name == name,
              editProblem == nil, let saved = original.editableConfiguration
        else { return nil }
        let changes = review(from: initial ?? saved.draft)
        let current = review(from: saved.draft)
        let fields = changes.fields.filter { $0 != .secret && current.fields.contains($0) }
        guard !fields.isEmpty else { return original }
        var object = saved.object
        if fields.contains(.peers) { object["peers"] = changes.peers.map(\.json) }
        if fields.contains(.standard), var network = object["network"] as? [String: Any] {
            network["kind"] = security == .standard ? "legacy" : "managed"
            network["secure_mode"] = security == .forwardSecrecy
            object["network"] = network
        }
        if fields.contains(.address) || fields.contains(.range) {
            // The two fields go together: a fixed address drops the range, a blank one writes none.
            guard case let .success(written) = self.plan else { return nil }
            var node = object["node"] as? [String: Any] ?? [:]
            node["address"] = written.address.map { $0 as Any }
            node["auto_network"] = written.range.map { $0 as Any }
            object["node"] = node
        }
        if Self.blankAddress(object), fields.contains(where: { [.address, .range, .standard].contains($0) }),
           !Self.autoEligible(object) {
            return nil
        }
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return nil }
        return MeshNetwork(name: original.name, config: String(decoding: data, as: UTF8.self), joined: original.joined)
    }

    private static func blankAddress(_ object: [String: Any]) -> Bool {
        MeshView.text(object["node"], "address").trimmingCharacters(in: .whitespaces).isEmpty
    }

    /// Whether the kernel can give this configuration an automatic address: the standard mode and none of the sections
    /// its check refuses beside a blank address (advertised subnets, the waypoint role, the external bridge, region
    /// information, host groups). Mirrors client-core's `auto_eligible`.
    private static func autoEligible(_ object: [String: Any]) -> Bool {
        func filled(_ value: Any?) -> Bool {
            switch value {
            case nil, is NSNull: return false
            case let list as [Any]: return !list.isEmpty
            case let map as [String: Any]: return !map.isEmpty
            default: return true
            }
        }
        let network = object["network"] as? [String: Any]
        let standard = !(MeshView.bool(network, "secure_mode") ?? (network?["kind"] as? String != "legacy"))
        return standard
            && !filled((object["subnets"] as? [String: Any])?["advertise"])
            && MeshView.bool(object["node"], "waypoint_relay") != true
            && !filled(object["external_bridge"]) && !filled(object["region_info"]) && !filled(object["host_groups"])
    }

    static func savedPeerLines(_ value: Any?) -> String? {
        guard let rows = value as? [[String: Any]] else { return nil }
        var lines: [String] = []
        for row in rows {
            guard let server = row["server"] as? String else { return nil }
            let transport = row["transport"] == nil ? "tcp" : MeshView.text(row, "transport").lowercased()
            let port = row["port"] == nil ? Int(defaultPort) : integer(row["port"])
            guard ["tcp", "udp"].contains(transport), let port else { return nil }
            let host = server.contains(":") ? "[\(server)]" : server
            let line = "\(transport)://\(host):\(port)"
            guard peer(line)?.server == server else { return nil }
            lines.append(line)
        }
        return lines.joined(separator: "\n")
    }

    fileprivate static func integer(_ value: Any?) -> Int? {
        guard let number = value as? NSNumber,
              !["d", "f"].contains(String(cString: number.objCType))
        else { return nil }
        return MeshView.unsigned(number)
    }

    private static func trim(_ text: String) -> String {
        let scalars = text.unicodeScalars
        guard let start = scalars.firstIndex(where: { !$0.properties.isWhitespace }),
              let end = scalars.lastIndex(where: { !$0.properties.isWhitespace })
        else { return "" }
        return String(scalars[start...end])
    }

    /// The saved network (configuration without the secret); nil while `problem` is not nil.
    public func network() -> MeshNetwork? {
        network(desktop: MeshListen.desktop)
    }

    func network(desktop: Bool) -> MeshNetwork? {
        guard problem == nil, let security else {
            return nil
        }
        var network: [String: Any] = ["name": name.trimmingCharacters(in: .whitespaces)]
        switch security {
        case .forwardSecrecy:
            network["kind"] = "managed"
            network["secure_mode"] = true
        case .standard:
            network["kind"] = "legacy"
            network["secure_mode"] = false
        }
        var node: [String: Any] = [:]
        if case let .success(written) = self.plan {
            if let address = written.address { node["address"] = address }
            if let range = written.range { node["auto_network"] = range }
        }
        if !desktop { node["role"] = "access" }
        let peers = parsedPeers.values.map(\.json)
        // A network the user adds resolves internal domain names unless the form turned that off.
        let config: [String: Any] = [
            "config_version": 1, "network": network, "node": node, "peers": peers,
            "dns": ["enabled": internalDomains],
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: config, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8)
        else {
            return nil
        }
        let added = MeshNetwork(name: network["name"] as? String ?? "", config: text, joined: true)
        return MeshListen.defaults([added], enabled: desktop).first
    }

    /// 对端格式为 `[tcp://|udp://]host[:port]`，IPv6 地址须用方括号括起，可附加数字作用域。
    public static func peer(_ line: String) -> (server: String, port: UInt16, transport: String)? {
        var rest = trim(line)
        var transport = "tcp"
        if let scheme = ["tcp", "udp"].first(where: { rest.lowercased().hasPrefix("\($0)://") }) {
            transport = scheme
            rest = String(rest.dropFirst(scheme.count + 3))
        }
        let host: String
        var port = defaultPort
        if rest.hasPrefix("[") {
            guard let close = rest.firstIndex(of: "]") else {
                return nil
            }
            host = String(rest[rest.index(after: rest.startIndex)..<close])
            let after = rest[rest.index(after: close)...]
            if !after.isEmpty {
                guard after.hasPrefix(":"), let value = peerPort(after.dropFirst()) else {
                    return nil
                }
                port = value
            }
            guard validPeerIPv6(host) else {
                return nil
            }
        } else {
            let parts = rest.split(separator: ":", omittingEmptySubsequences: false)
            guard parts.count <= 2, let first = parts.first, !first.isEmpty else {
                return nil
            }
            host = String(first)
            if parts.count == 2 {
                guard let value = peerPort(parts[1]) else {
                    return nil
                }
                port = value
            }
            guard host.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-") }) else {
                return nil
            }
        }
        return (host, port, transport)
    }

    private static func peerPort(_ text: Substring) -> UInt16? {
        guard text.utf8.allSatisfy({ (48...57).contains($0) }),
              let port = UInt16(text), port > 0 else { return nil }
        return port
    }

    private static func validPeerIPv6(_ host: String) -> Bool {
        let parts = host.split(separator: "%", maxSplits: 1, omittingEmptySubsequences: false)
        guard let address = parts.first, !address.contains("\0"), IPAddressText.isIPv6(String(address)) else {
            return false
        }
        guard parts.count == 2 else { return true }
        let scope = parts[1]
        return scope.utf8.allSatisfy({ (48...57).contains($0) }) && UInt32(scope) != nil
    }

    /// An IPv4 address with a prefix of /8 to /30 (mesh-module.md, `node.address`).
    static func validAddress(_ text: String) -> Bool {
        let parts = text.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].contains("\0"), IPAddressText.isIPv4(String(parts[0])),
              parts[1].utf8.allSatisfy({ (48...57).contains($0) }),
              let prefix = UInt8(parts[1]), (8...30).contains(prefix)
        else {
            return false
        }
        return true
    }
}

/// The saved mesh networks: the list in the app's settings, each secret in the shared Keychain.
public enum MeshNetworkLibrary {
    static let defaultsKey = "networkcore.mesh-networks"
    public static let joinedNetworksDidClear = Notification.Name("MeshNetworkLibrary.joinedNetworksDidClear")

    /// The Keychain account of a network's secret.
    public static func secretAccount(_ name: String) -> String {
        "mesh-network.\(name)"
    }

    /// The account of a network's static private key (`node.private_key`, secure mode) in `MeshKeyStore`, and the
    /// name of the leftover copy earlier versions kept in the shared Keychain. The prefix differs from
    /// `secretAccount(_:)`'s, so no network name can make the two accounts meet.
    public static func privateKeyAccount(_ name: String) -> String {
        "mesh-network-key.\(name)"
    }

    /// Whether `key` is a static private key the kernel takes: standard base64 with padding of exactly 32 bytes.
    public static func isValidPrivateKey(_ key: String) -> Bool {
        guard let data = Data(base64Encoded: key) else {
            return false
        }
        return data.count == 32 && data.base64EncodedString() == key
    }

    /// Whether `id` is a device instance id the kernel takes: `^[0-9A-Za-z][0-9A-Za-z-]{0,63}$`.
    public static func isValidInstanceID(_ id: String) -> Bool {
        let bytes = Array(id.utf8)
        guard (1...64).contains(bytes.count), let first = bytes.first, isAlphanumeric(first) else {
            return false
        }
        return bytes.allSatisfy { isAlphanumeric($0) || $0 == 0x2D }
    }

    private static func isAlphanumeric(_ byte: UInt8) -> Bool {
        (0x30...0x39).contains(byte) || (0x41...0x5A).contains(byte) || (0x61...0x7A).contains(byte)
    }

    /// A new static private key: 32 bytes from the system random source, as standard base64 with padding. Throws
    /// when the random source fails, so no network is saved with a weak or empty key.
    static func newPrivateKey() throws -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
        return Data(bytes).base64EncodedString()
    }

    /// A new device instance id: a lowercase UUID v4.
    static func newInstanceID() -> String {
        UUID().uuidString.lowercased()
    }

    public static func load(_ defaults: UserDefaults = .standard) -> [MeshNetwork] {
        guard let data = defaults.data(forKey: defaultsKey) else {
            return []
        }
        let saved = (try? JSONDecoder().decode([MeshNetwork].self, from: data)) ?? []
        let migrated = MeshListen.defaults(saved)
        if migrated != saved, let data = try? JSONEncoder().encode(migrated) {
            defaults.set(data, forKey: defaultsKey)
        }
        return migrated
    }

    public static func store(_ networks: [MeshNetwork], _ defaults: UserDefaults = .standard) {
        defaults.set(try? JSONEncoder().encode(MeshListen.defaults(networks)), forKey: defaultsKey)
    }

    /// Saves `network` with its secret, in place of a saved network of the same name. Only one network is joined
    /// at a time on a phone (docs/mesh-ui.md, 入口与导航): joining this one marks the others not joined.
    public static func save(_ network: MeshNetwork, secret: String, _ defaults: UserDefaults = .standard) throws {
        _ = try NodeSecretStore.save(secret, account: secretAccount(network.name))
        var networks = load(defaults).filter { $0.name != network.name }
        if network.joined {
            for index in networks.indices { networks[index].joined = false }
        }
        networks.append(network)
        store(networks, defaults)
    }

    public static func remove(_ name: String, _ defaults: UserDefaults = .standard) {
        try? NodeSecretStore.delete(account: secretAccount(name))
        // Only a copy earlier versions left in the shared Keychain: the extension's own key lives in the extension-only
        // store and is deleted there (`MeshKeyStore.prune`, `mesh_remove_network`).
        try? NodeSecretStore.delete(account: privateKeyAccount(name))
        store(load(defaults).filter { $0.name != name }, defaults)
    }

    /// Writes `paths` and/or `policy` into the saved configuration of `name`, which every tunnel start hands the
    /// engine; the engine itself keeps an edit only until it stops. False, with nothing changed, when no network of
    /// that name is saved or its configuration cannot be rewritten.
    @discardableResult
    public static func setRouting(
        _ name: String,
        paths: [MeshRoutingPath]? = nil,
        policy: String? = nil,
        _ defaults: UserDefaults = .standard
    ) -> Bool {
        var networks = load(defaults)
        guard let index = networks.firstIndex(where: { $0.name == name }),
              let next = networks[index].settingRouting(paths: paths, policy: policy)
        else {
            return false
        }
        networks[index] = next
        store(networks, defaults)
        return true
    }

    /// Marks `name` joined (and the others not) or not joined.
    public static func setJoined(_ name: String, _ joined: Bool, _ defaults: UserDefaults = .standard) {
        let networks = load(defaults).map { network in
            var updated = network
            updated.joined = network.name == name ? joined : (!joined && network.joined)
            return updated
        }
        store(networks, defaults)
    }

    /// Clears the intent to join while keeping every saved network and its credentials.
    public static func clearJoinedNetworks(_ defaults: UserDefaults = .standard) {
        var networks = load(defaults)
        if networks.contains(where: \.joined) {
            for index in networks.indices {
                networks[index].joined = false
            }
            store(networks, defaults)
        }
        NotificationCenter.default.post(name: joinedNetworksDidClear, object: defaults)
    }

    public static func secret(_ name: String) -> String? {
        try? NodeSecretStore.value(account: secretAccount(name))
    }

    /// 仅同步组网字段。自动重连后以扩展选定的端口更新同一网络，保留其他设置。
    public static func syncProfile(
        _ configuration: inout [String: Any], ports: [String: UInt16] = [:], defaults: UserDefaults = .standard
    ) -> Bool {
        let saved = load(defaults)
        let networks = MeshListen.defaults(saved, choices: ports.filter { $0.value >= MeshNetworkDraft.defaultPort })
        if networks != saved { store(networks, defaults) }
        let value = gatedProfileValue(networks)
        let names = MeshSupport.enabled ? savedNamesValue(networks) : nil
        guard configuration[TunnelProfileKeys.meshNetworks] as? Data != value
            || configuration[TunnelProfileKeys.meshSavedNames] as? Data != names else { return false }
        configuration[TunnelProfileKeys.meshNetworks] = value
        configuration[TunnelProfileKeys.meshSavedNames] = names
        return true
    }

    /// `TunnelProfileKeys.meshNetworks`: the joined networks, without their secrets. Nil when none is joined.
    public static func profileValue(_ networks: [MeshNetwork]) -> Data? {
        let joined = networks.filter(\.joined)
        guard !joined.isEmpty else {
            return nil
        }
        // Sorted keys: the app compares this value bytewise with the one saved in the VPN profile.
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return try? encoder.encode(joined)
    }

    /// `TunnelProfileKeys.meshSavedNames`: the names of all saved networks (an empty list when there are none).
    public static func savedNamesValue(_ networks: [MeshNetwork]) -> Data? {
        try? JSONEncoder().encode(networks.map(\.name))
    }

    /// The names a `savedNamesValue(_:)` holds; nil when the value is absent or malformed.
    public static func savedNames(fromProfileValue value: Data?) -> Set<String>? {
        guard let value, let names = try? JSONDecoder().decode([String].self, from: value) else {
            return nil
        }
        return Set(names)
    }

    /// `profileValue(_:)` behind the release gate (`MeshSupport.enabled`): nil while it is closed, so no joined network
    /// reaches a tunnel profile in a release build.
    public static func gatedProfileValue(_ networks: [MeshNetwork], enabled: Bool = MeshSupport.enabled) -> Data? {
        enabled ? profileValue(networks) : nil
    }

    /// `fromProfileValue(_:)` behind the release gate: none while it is closed, whatever an older profile names, so
    /// the extension of a release build never joins a network.
    public static func gatedNetworks(fromProfileValue value: Data?, enabled: Bool = MeshSupport.enabled) -> [MeshNetwork] {
        enabled ? fromProfileValue(value) : []
    }

    /// The `mesh_join` commands to send after each runtime start, one per network the start config carries as joined
    /// (`networks` with a `routing.outbounds` entry in `outbounds`: those left out for a missing secret or key are
    /// not joined), in name order. The engine's registry outlives a runtime in the same process and remembers a
    /// network left earlier, so a network joined again while no engine ran would show `not_joined`; a network
    /// already running ignores the command.
    public static func rejoinCommands(
        _ networks: [MeshNetwork],
        outbounds: [String: [String: JSONValue]],
        staged: Bool = false
    ) -> [RuntimeControl] {
        networks
            .filter { $0.joined && outbounds[$0.outboundKey] != nil }
            .map(\.name)
            .sorted()
            .map { staged ? RuntimeControl.meshJoinStaged(network: $0) : .meshJoin(network: $0) }
    }

    /// Whether the engine took a `mesh_join` answer: only `{"ok":false,...}` or no answer is a refusal.
    public static func rejoinRefused(answer: Data?) -> Bool {
        guard let answer, let object = (try? JSONSerialization.jsonObject(with: answer)) as? [String: Any] else {
            return true
        }
        return object["ok"] as? Bool == false
    }

    /// The joined networks a profile names; empty when it names none or the value is malformed.
    public static func fromProfileValue(_ value: Data?) -> [MeshNetwork] {
        guard let value, let networks = try? JSONDecoder().decode([MeshNetwork].self, from: value) else {
            return []
        }
        return MeshListen.starting(networks.filter(\.joined), defaults: .standard)
    }

    /// The `routing.outbounds` entries of `networks`, each with the secret `secret` gives for its name and the
    /// private key and instance id `keys` gives (none: neither is set), and the names left out: no secret, or a
    /// configuration that is not a JSON object.
    public static func outbounds(
        _ networks: [MeshNetwork],
        secret: (String) -> String?,
        keys: (String) -> (privateKey: String, instanceID: String)? = { _ in nil }
    ) -> (outbounds: [String: [String: JSONValue]], missing: [String]) {
        var outbounds: [String: [String: JSONValue]] = [:]
        var missing: [String] = []
        for network in networks {
            let pair = keys(network.name)
            guard let value = secret(network.name),
                  let entry = network.outboundEntry(secret: value, privateKey: pair?.privateKey, instanceID: pair?.instanceID)
            else {
                missing.append(network.name)
                continue
            }
            outbounds[network.outboundKey] = entry
        }
        return (outbounds, missing)
    }

    /// The secrets of the joined networks by name, for `TunnelStartSecrets.meshSecrets`; nil when there are none.
    public static func joinedSecrets(_ defaults: UserDefaults = .standard) -> [String: String]? {
        guard MeshSupport.enabled else {
            return nil
        }
        var secrets: [String: String] = [:]
        for network in load(defaults) where network.joined {
            secrets[network.name] = secret(network.name)
        }
        return secrets.isEmpty ? nil : secrets
    }
}
