#if os(macOS)
import Foundation

/// 只过滤写回本隧道虚拟接口的流量。物理接口上的连接直接到达内核监听套接字。
public final class MeshIngress {
    private let lock = NSLock()
    private var protected: Set<UInt16> = []

    private var guardStorage: MeshInboundGuard?

    public init() {}

    /// Set while the mesh is carried beside the system proxy (`MeshProxyCoexistence`): the writer then also keeps
    /// out new inbound connections and forwarding.
    public var inboundGuard: MeshInboundGuard? {
        get { lock.withLock { guardStorage } }
        set { lock.withLock { guardStorage = newValue } }
    }

    /// 运行时可异步切换网络，旧监听关闭前仍须保护，端口集合随会话释放。
    public func protect(_ config: [String: JSONValue]) {
        let ports = MeshListen.ports(config)
        lock.withLock { protected.formUnion(ports) }
    }

    public func protectSave(_ request: Data) {
        struct Save: Decodable {
            let config: [String: JSONValue]
        }
        if let save = try? JSONDecoder().decode(Save.self, from: request) {
            protect(save.config)
        }
    }

    public var ports: Set<UInt16> {
        lock.withLock { protected }
    }

    /// 分片的目的端口由首片决定。首片必须包含目的端口，后续片段不能独立交付。
    public static func blocks(_ packet: UnsafeBufferPointer<UInt8>, ports: Set<UInt16>) -> Bool {
        guard !ports.isEmpty, let first = packet.first else { return false }
        func word(_ offset: Int) -> UInt16 {
            (UInt16(packet[offset]) << 8) | UInt16(packet[offset + 1])
        }
        var offset: Int
        var next: UInt8
        switch first >> 4 {
        case 4:
            offset = Int(first & 15) * 4
            guard offset >= 20, packet.count >= offset else { return true }
            if word(6) & 0x1FFF != 0 { return false }
            next = packet[9]
        case 6:
            guard packet.count >= 40 else { return true }
            offset = 40
            next = packet[6]
            while next == 0 || next == 43 || next == 44 || next == 51 || next == 60 {
                guard offset + 8 <= packet.count else { return true }
                let length: Int
                switch next {
                case 44:
                    if word(offset + 2) & 0xFFF8 != 0 { return false }
                    length = 8
                case 51:
                    length = (Int(packet[offset + 1]) + 2) * 4
                default:
                    length = (Int(packet[offset + 1]) + 1) * 8
                }
                next = packet[offset]
                offset += length
            }
        default:
            return true
        }
        guard next == 6 || next == 17 else { return false }
        return offset + 4 > packet.count || ports.contains(word(offset + 2))
    }
}
#endif
