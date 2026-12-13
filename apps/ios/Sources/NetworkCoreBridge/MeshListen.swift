import Foundation
#if canImport(Darwin)
import Darwin
#endif

/// The default listening port of a desktop full node (docs/architecture/mesh-client.md, 默认监听). The same rule as
/// `crates/client-core/src/backend/mesh.rs` (`default_listen`), which Apple cannot call (the Apple clients do not link
/// `client-core`): the Mac is a full node and listens so that other members reach it directly instead of through a
/// relay; the phones are access nodes, and the kernel refuses a listening port on them.
public enum MeshListen {
    /// The first port tried: the kernel's own default (`MeshNetworkDraft.defaultPort`).
    static let firstPort = MeshNetworkDraft.defaultPort

    /// Whether this build listens by default: the Mac does, an iPhone or iPad does not.
    public static var byDefault: Bool {
        MeshRelay.platform == MeshRelay.desktop
    }

    /// The ports the `listen` entries of `config` name, in order; none when it names none or is not a JSON object.
    public static func ports(in config: String) -> [UInt16] {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any],
              let listen = (object["node"] as? [String: Any])?["listen"] as? [[String: Any]]
        else {
            return []
        }
        return listen.compactMap { ($0["port"] as? Int).flatMap { UInt16(exactly: $0) } }
    }

    /// The ports the saved networks other than `name` listen on: a port two networks both asked for would be refused
    /// at the second one's start. The phone joins one network at a time, but a saved one can be joined again.
    public static func takenPorts(_ networks: [MeshNetwork], except name: String) -> [UInt16] {
        networks.filter { $0.name != name }.flatMap { ports(in: $0.config) }
    }

    /// The first port from `firstPort` up that is not in `taken` and that `free` accepts; nil when there is none.
    public static func choosePort(taken: [UInt16], free: (UInt16) -> Bool) -> UInt16? {
        var port = UInt32(firstPort)
        while port <= UInt32(UInt16.max) {
            if let candidate = UInt16(exactly: port), !taken.contains(candidate), free(candidate) {
                return candidate
            }
            port += 1
        }
        return nil
    }

    /// The `node` entries of a new full node: `role` (written out, so that the kernel's platform default never
    /// decides), `relay: false` (a desktop does not carry other members' traffic unless the user turns it on) and
    /// `listen` (TCP and UDP on the chosen port). No `listen` when no port is free: the network is then a full node
    /// that does not listen, which the page shows as relayed traffic.
    static func fullNode(taken: [UInt16], free: (UInt16) -> Bool) -> [String: Any] {
        var node: [String: Any] = ["role": "full", "relay": false]
        if let port = choosePort(taken: taken, free: free) {
            node["listen"] = [["transport": "tcp", "port": Int(port)], ["transport": "udp", "port": Int(port)]]
        }
        return node
    }

    /// Whether TCP and UDP port `port` can be bound on this device now, as the engine binds a listening entry.
    public static func portIsFree(_ port: UInt16) -> Bool {
        bindable(type: SOCK_STREAM, port: port) && bindable(type: SOCK_DGRAM, port: port)
    }

    private static func bindable(type: Int32, port: UInt16) -> Bool {
        let descriptor = socket(AF_INET, type, 0)
        guard descriptor >= 0 else {
            return false
        }
        defer { close(descriptor) }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = INADDR_ANY
        let result = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(descriptor, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        return result == 0
    }
}
