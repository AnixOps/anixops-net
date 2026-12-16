import CryptoKit
import Darwin
import Foundation

/// 与共享层 mesh::default_listen 共用配置样例。只处理用户自行添加的网络。
enum MeshListen {
    #if os(macOS)
    static let desktop = true
    #else
    static let desktop = false
    #endif

    typealias Config = [String: JSONValue]

    static func applying(
        to config: Config, enabled: Bool, taken: Set<UInt16>, preferred: UInt16? = nil, free: (UInt16) -> Bool
    ) -> Config {
        guard enabled else { return config }
        var result = config
        guard case var .object(node) = config["node"] ?? .object([:]) else { return config }
        if node["role"] == .string("access"), node["listen"] == nil {
            node.removeValue(forKey: "role")
        }
        guard node["role"] == nil || node["role"] == .string("full") else { return config }
        node["role"] = .string("full")  // 写明角色，不让内核的平台缺省值决定。
        if node["relay"] == nil { node["relay"] = .bool(false) }
        if node["listen"] == nil,
           let port = preferred ?? (MeshNetworkDraft.defaultPort...UInt16.max).first(where: { !taken.contains($0) && free($0) })
        {
            node["listen"] = .array(["tcp", "udp"].map {
                .object(["transport": .string($0), "port": .int(Int64(port))])
            })
        }
        result["node"] = .object(node)
        return result
    }

    static func ports(_ config: Config) -> Set<UInt16> {
        guard case let .object(node)? = config["node"], case let .array(entries)? = node["listen"] else {
            return []
        }
        return Set(entries.compactMap { entry -> UInt16? in
            guard case let .object(fields) = entry else { return nil }
            switch fields["port"] {
            case nil, .null?: return MeshNetworkDraft.defaultPort
            case let .int(value)? where value > 0: return UInt16(exactly: value)
            default: return nil
            }
        })
    }

    static func defaults(
        _ networks: [MeshNetwork], enabled: Bool = desktop, choices: [String: UInt16] = [:],
        free: (UInt16) -> Bool = portIsFree
    ) -> [MeshNetwork] {
        guard enabled else { return networks }
        let configs = networks.map { try? JSONDecoder().decode(Config.self, from: Data($0.config.utf8)) }
        var taken = Set<UInt16>()
        for index in networks.indices where networks[index].joined {
            if let config = configs[index], choices[networks[index].name] == nil || networks[index].automaticPort == nil {
                taken.formUnion(ports(config))
            }
        }
        taken.formUnion(choices.values)
        var result = networks
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        for index in networks.indices where networks[index].joined {
            guard var config = configs[index], case let .object(network)? = config["network"],
                  network["kind"] == .string("legacy") || network["kind"] == .string("managed")
            else { continue }
            let choice = choices[networks[index].name]
            if let choice, choice == networks[index].automaticPort { continue }
            if choice != nil, let previous = networks[index].automaticPort,
               ports(config) == [previous], case var .object(node)? = config["node"]
            {
                node.removeValue(forKey: "listen")
                config["node"] = .object(node)
            }
            let updated = applying(to: config, enabled: enabled, taken: taken, preferred: choice == 0 ? nil : choice, free: free)
            if choice == 0, ports(updated).isEmpty { continue }
            guard updated != config, let data = try? encoder.encode(updated) else { continue }
            if ports(config).isEmpty { result[index].automaticPort = ports(updated).first }
            taken.formUnion(ports(updated))
            result[index].config = String(decoding: data, as: UTF8.self)
        }
        return result
    }

    /// 系统扩展的偏好设置与应用隔离。只缓存当前配置的摘要和端口，供系统自动重连使用。
    static func starting(
        _ networks: [MeshNetwork], defaults storage: UserDefaults, free: (UInt16) -> Bool = portIsFree
    ) -> [MeshNetwork] {
        guard desktop, !networks.isEmpty else { return networks }
        let key = "mesh.automaticPorts"
        let cached = storage.dictionary(forKey: key) ?? [:]
        func stamp(_ network: MeshNetwork) -> String {
            Data(SHA256.hash(data: Data("\(network.automaticPort ?? 0):\(network.config)".utf8))).base64EncodedString()
        }
        var choices: [String: UInt16] = [:]
        var taken = Set<UInt16>()
        for network in networks where network.automaticPort == nil {
            if let config = try? JSONDecoder().decode(Config.self, from: Data(network.config.utf8)) {
                taken.formUnion(ports(config))
            }
        }
        for network in networks {
            let remembered = (cached[stamp(network)] as? Int).flatMap { UInt16(exactly: $0) }
            guard let port = remembered ?? network.automaticPort, port >= MeshNetworkDraft.defaultPort else { continue }
            if !taken.contains(port), free(port) {
                choices[network.name] = port
                taken.insert(port)
            } else {
                choices[network.name] = 0  // 原端口不可用，按默认顺序重新选择。
            }
        }
        let selected = defaults(networks, choices: choices, free: free)
        var saved: [String: Int] = [:]
        for (source, result) in zip(networks, selected) {
            saved[stamp(source)] = result.automaticPort.map(Int.init)
        }
        storage.set(saved, forKey: key)
        return selected
    }

    /// 与共享层一致，分别试绑 IPv4 和 IPv6 通配地址（TCP、UDP）。探测结束即关闭套接字。
    /// 设备没有 IPv6（EAFNOSUPPORT、EADDRNOTAVAIL）时忽略 IPv6 的失败。
    private static func portIsFree(_ port: UInt16) -> Bool {
        func available(_ family: Int32, _ type: Int32) -> Bool {
            let fd = socket(family, type, 0)
            guard fd >= 0 else { return family == AF_INET6 && (errno == EAFNOSUPPORT || errno == EADDRNOTAVAIL) }
            defer { close(fd) }
            let bound: Int32
            if family == AF_INET6 {
                var address = sockaddr_in6()
                address.sin6_len = UInt8(MemoryLayout<sockaddr_in6>.size)
                address.sin6_family = sa_family_t(AF_INET6)
                address.sin6_port = port.bigEndian
                bound = withUnsafePointer(to: &address) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                        Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in6>.size))
                    }
                }
                if bound != 0 { return errno == EAFNOSUPPORT || errno == EADDRNOTAVAIL }
            } else {
                var address = sockaddr_in()
                address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
                address.sin_family = sa_family_t(AF_INET)
                address.sin_port = port.bigEndian
                bound = withUnsafePointer(to: &address) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                        Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                    }
                }
                if bound != 0 { return false }
            }
            return type != SOCK_STREAM || Darwin.listen(fd, 1) == 0
        }
        return [AF_INET, AF_INET6].allSatisfy { family in
            available(family, SOCK_STREAM) && available(family, SOCK_DGRAM)
        }
    }
}
