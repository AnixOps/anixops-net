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
        to config: Config, enabled: Bool, taken: Set<UInt16>, free: (UInt16) -> Bool
    ) -> Config {
        guard enabled else { return config }
        var result = config
        guard case var .object(node) = config["node"] ?? .object([:]) else { return config }
        if node["role"] == .string("access"), node["listen"] == nil {
            node.removeValue(forKey: "role")
        }
        guard node["role"] == nil || node["role"] == .string("full") else { return config }
        if node["relay"] == nil { node["relay"] = .bool(false) }
        if node["listen"] == nil,
           let port = (MeshNetworkDraft.defaultPort...UInt16.max).first(where: { !taken.contains($0) && free($0) })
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
        _ networks: [MeshNetwork], enabled: Bool = desktop, free: (UInt16) -> Bool = portIsFree
    ) -> [MeshNetwork] {
        guard enabled else { return networks }
        let configs = networks.map { try? JSONDecoder().decode(Config.self, from: Data($0.config.utf8)) }
        var taken = Set<UInt16>()
        for index in networks.indices where networks[index].joined {
            if let config = configs[index] { taken.formUnion(ports(config)) }
        }
        var result = networks
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        for index in networks.indices where networks[index].joined {
            guard let config = configs[index], case let .object(network)? = config["network"],
                  network["kind"] == .string("legacy") || network["kind"] == .string("managed")
            else { continue }
            let updated = applying(to: config, enabled: enabled, taken: taken, free: free)
            guard updated != config, let data = try? encoder.encode(updated) else { continue }
            taken.formUnion(ports(updated))
            result[index].config = String(decoding: data, as: UTF8.self)
        }
        return result
    }

    /// 与共享层一致，分别试绑 IPv4 通配地址。探测结束即关闭套接字。
    private static func portIsFree(_ port: UInt16) -> Bool {
        func available(_ type: Int32) -> Bool {
            let fd = socket(AF_INET, type, 0)
            guard fd >= 0 else { return false }
            defer { close(fd) }
            var address = sockaddr_in()
            address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
            address.sin_family = sa_family_t(AF_INET)
            address.sin_port = port.bigEndian
            let bound = withUnsafePointer(to: &address) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
            return bound == 0 && (type != SOCK_STREAM || Darwin.listen(fd, 1) == 0)
        }
        return available(SOCK_STREAM) && available(SOCK_DGRAM)
    }
}
