import Foundation

/// The fixed reasons the host reports when the mesh cannot be carried beside the system proxy
/// (docs/architecture/mesh-client.md「桌面代理与组网共存」). The same codes as client-core's adapter faults; the app and
/// the shared view word them (`mesh.failure.<code>`), the extension never sends free text.
public enum MeshAdapterFault: String, CaseIterable, Equatable, Sendable {
    case permissionDenied = "permission_denied"
    case adapterUnavailable = "adapter_unavailable"
    case firewallFailed = "firewall_failed"
    case routeFailed = "route_failed"
    case dnsFailed = "dns_failed"
    case policyOverride = "policy_override"

    /// The fault of a settings write the system refused: DNS when the candidate only changed the resolver part,
    /// routes otherwise. The system gives one error for the whole object, so this is the nearest fixed reason.
    public static func settingsRefused(candidate: MeshTunnel, confirmed: MeshTunnel?) -> MeshAdapterFault {
        guard let confirmed else { return .routeFailed }
        let sameRoutes = Set(candidate.routes) == Set(confirmed.routes)
        let dnsChanged = candidate.dnsServers != confirmed.dnsServers || candidate.matchDomains != confirmed.matchDomains
        return sameRoutes && dnsChanged ? .dnsFailed : .routeFailed
    }
}

/// What the extension has confirmed of the mesh settings it keeps beside the system proxy: the last whole settings
/// object the system accepted, the candidate being applied, and the state the app reads
/// (`meshAdapter.state`: `idle`, `starting`, `ready`, `failed`). Lives on the extension's main queue.
public struct MeshAdapterLedger: Equatable {
    public enum State: Equatable {
        case idle
        case starting
        case ready
        case failed(MeshAdapterFault)

        var name: String {
            switch self {
            case .idle: "idle"
            case .starting: "starting"
            case .ready: "ready"
            case .failed: "failed"
            }
        }
    }

    /// What to put back after a refused write.
    public enum Rollback: Equatable {
        /// Nothing of the mesh was ever confirmed: the proxy-only settings.
        case proxyOnly
        /// The last confirmed settings, which still carry the confirmed scope.
        case confirmed
    }

    public private(set) var state = State.idle
    public private(set) var confirmed: MeshTunnel?
    public private(set) var candidate: MeshTunnel?
    /// The fault of the last refused candidate while the confirmed scope stays up; the host reports it, the
    /// adapter stays `ready`.
    public private(set) var candidateFault: MeshAdapterFault?
    public private(set) var failures = 0

    public init() {}

    /// Seconds to wait after the nth refusal in a row before the candidate is tried again.
    public static let retryDelays: [TimeInterval] = [5, 10, 20, 40, 60]

    public var retryDelay: TimeInterval {
        Self.retryDelays[min(max(failures, 1), Self.retryDelays.count) - 1]
    }

    /// The fault the app shows: the adapter's own, else the refused candidate's.
    public var reportedFault: MeshAdapterFault? {
        if case let .failed(fault) = state { return fault }
        return candidateFault
    }

    /// A candidate is about to be written. Before the first confirmation the adapter is `starting`.
    public mutating func begin(_ tunnel: MeshTunnel) {
        candidate = tunnel
        if confirmed == nil {
            state = .starting
        }
    }

    /// The adapter could not be set up at all, before any candidate (for instance the inbound guard).
    public mutating func failedToStart(_ fault: MeshAdapterFault) {
        candidate = nil
        confirmed = nil
        state = .failed(fault)
    }

    /// The system accepted the candidate and the inbound guard stands: its scope is confirmed.
    public mutating func applied(_ tunnel: MeshTunnel) {
        guard candidate == tunnel else { return }
        confirmed = tunnel
        candidate = nil
        candidateFault = nil
        failures = 0
        state = .ready
    }

    /// The candidate was refused. The first one fails the adapter; a later one leaves the confirmed scope up.
    public mutating func refused(_ fault: MeshAdapterFault) -> Rollback {
        failures += 1
        candidate = nil
        if confirmed == nil {
            state = .failed(fault)
            return .proxyOnly
        }
        candidateFault = fault
        state = .ready
        return .confirmed
    }

    /// The last network left: the mesh settings are gone and the adapter has nothing to report (`idle`).
    public mutating func cleared() {
        self = MeshAdapterLedger()
    }

    /// Putting the confirmed settings back failed too: nothing safe is left, so the adapter fails.
    public mutating func rollbackFailed(_ fault: MeshAdapterFault) {
        confirmed = nil
        candidate = nil
        candidateFault = nil
        state = .failed(fault)
    }
}

/// The extension's answers about the mesh beside the system proxy (`mesh_status_with_capabilities`): the same
/// fields the Linux daemon and the Windows service give, so one reading serves every platform.
public enum MeshProxyCoexistence {
    public static let feature = "mesh_local_proxy"

    /// `capabilities` (the engine's answer to `capabilities`) as this host reports it. While the adapter is `idle`
    /// (no mesh snapshot seen yet) the answer is the engine's own. Afterwards it carries `mesh_local_proxy` and
    /// `mesh_adapter`; the mesh is on only when the adapter is `ready`, and a failed adapter has no commands and
    /// no features, with the fixed `error_code`.
    public static func capabilities(_ data: Data?, ledger: MeshAdapterLedger) -> Data? {
        guard ledger.state != .idle, let data,
              var object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              var capabilities = object["capabilities"] as? [String: Any],
              capabilities["mesh"] as? Bool == true
        else {
            return data
        }
        var adapter: [String: Any] = ["state": ledger.state.name]
        if case let .failed(fault) = ledger.state {
            adapter["error_code"] = fault.rawValue
        }
        let ready = ledger.state == .ready
        if ready {
            var features = capabilities["mesh_features"] as? [String] ?? []
            if !features.contains(feature) {
                features.append(feature)
            }
            capabilities["mesh_features"] = features
        } else {
            capabilities["mesh"] = false
            capabilities["mesh_features"] = [String]()
            capabilities["mesh_commands"] = [String]()
        }
        capabilities[feature] = true
        capabilities["mesh_local_proxy_features"] = capabilities["mesh_local_proxy_features"] as? [String] ?? []
        capabilities["mesh_adapter"] = adapter
        object["capabilities"] = capabilities
        return try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
    }

    /// `status` (the engine's `mesh_status`) with `meshAdapter` once there is an adapter state to show. The code is
    /// only given for a failure.
    public static func status(_ data: Data, ledger: MeshAdapterLedger) -> Data {
        guard ledger.state != .idle,
              var object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        else {
            return data
        }
        var adapter: [String: Any] = ["state": ledger.state.name]
        if case let .failed(fault) = ledger.state {
            adapter["errorCode"] = fault.rawValue
        }
        object["meshAdapter"] = adapter
        return (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? data
    }
}

/// The inbound guard for the tunnel interface while the mesh is carried beside the system proxy: packets the engine
/// writes back to the interface are let through only when they answer something this Mac started. New inbound
/// connections, echo requests and anything addressed to another host (forwarding) are dropped, and the proxy's
/// own port is never reachable from the mesh. Without an address of the interface or a port to protect there is
/// nothing to confirm, and `init` returns nil so the host reports `firewall_failed`.
public final class MeshInboundGuard {
    private struct Flow: Hashable {
        let remote: [UInt8]
        let remotePort: UInt16
        let localPort: UInt16
    }

    /// How long a reply may follow the packet that asked for it, and how many conversations are remembered.
    static let flowLifetime: TimeInterval = 120
    static let flowLimit = 4096

    /// ICMP the mesh may send in: echo replies and the errors an answer or a path needs (destination unreachable
    /// with fragmentation needed, time exceeded, parameter problem; IPv6 packet too big). Echo requests, redirects
    /// and neighbour or router discovery are never let in; the interface has no on-link neighbours.
    static let icmpv4Allowed: Set<UInt8> = [0, 3, 11, 12]
    static let icmpv6Allowed: Set<UInt8> = [1, 2, 3, 4, 129]

    private let lock = NSLock()
    private var sealed: [SealedRange] = []
    private let local: Set<[UInt8]>
    private var protected: Set<UInt16>
    private var flows: [Flow: TimeInterval] = [:]
    private let now: () -> TimeInterval

    public init?(
        localAddresses: [String],
        protectedPorts: Set<UInt16>,
        now: @escaping () -> TimeInterval = { Date().timeIntervalSince1970 }
    ) {
        let bytes = localAddresses.compactMap { CIDR.parse($0).flatMap { Self.bytes(of: $0.address) } }
        guard !localAddresses.isEmpty, bytes.count == localAddresses.count, !protectedPorts.isEmpty else {
            return nil
        }
        local = Set(bytes)
        protected = protectedPorts
        self.now = now
    }

    /// Ranges that failed to be put in place: nothing is let out to them or in from them until they are applied
    /// (`MeshScope`). An empty list lifts the seal.
    public func seal(_ ranges: [String]) {
        let parsed = ranges.compactMap(SealedRange.init)
        lock.withLock { sealed = parsed }
    }

    public var sealedRanges: Int {
        lock.withLock { sealed.count }
    }

    /// Whether a packet the Mac wrote to the interface may go to the engine: not when it is for a sealed range.
    public func allowsOutbound(_ packet: Data) -> Bool {
        packet.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            let ranges = lock.withLock { sealed }
            guard !ranges.isEmpty else { return true }
            guard let header = Header(bytes) else { return false }
            return !ranges.contains { $0.contains(header.destination) }
        }
    }

    public func protect(_ port: UInt16) {
        lock.withLock { _ = protected.insert(port) }
    }

    /// Remembers a UDP conversation the Mac started, from a packet read from the interface.
    public func noteOutbound(_ packet: Data) {
        packet.withUnsafeBytes { raw in
            noteOutbound(raw.bindMemory(to: UInt8.self))
        }
    }

    func noteOutbound(_ packet: UnsafeBufferPointer<UInt8>) {
        guard let header = Header(packet), header.proto == 17, header.firstFragment,
              header.l4 + 4 <= packet.count
        else {
            return
        }
        let flow = Flow(remote: header.destination, remotePort: Self.port(packet, header.l4 + 2), localPort: Self.port(packet, header.l4))
        let time = now()
        lock.withLock {
            if flows.count >= Self.flowLimit {
                flows = flows.filter { time - $0.value < Self.flowLifetime }
                if flows.count >= Self.flowLimit {
                    flows.removeAll()
                }
            }
            flows[flow] = time
        }
    }

    /// Whether a packet the engine wrote for the interface may reach the Mac.
    public func allowsInbound(_ packet: UnsafeBufferPointer<UInt8>) -> Bool {
        guard let header = Header(packet), local.contains(header.destination) else { return false }
        if lock.withLock({ sealed.contains { $0.contains(header.source) } }) { return false }
        // A later fragment has no ports and is let through on purpose: the system cannot reassemble the packet without
        // the first fragment, which is judged on its own (a drop there leaves the rest with nothing to join).
        guard header.firstFragment else { return true }
        let l4 = header.l4
        switch header.proto {
        case 6:
            guard l4 + 14 <= packet.count else { return false }
            let destination = Self.port(packet, l4 + 2)
            let flags = packet[l4 + 13]
            let opens = flags & 0x02 != 0 && flags & 0x10 == 0
            return !opens && !lock.withLock { protected.contains(destination) }
        case 17:
            guard l4 + 4 <= packet.count else { return false }
            let source = Self.port(packet, l4)
            let destination = Self.port(packet, l4 + 2)
            let flow = Flow(remote: header.source, remotePort: source, localPort: destination)
            return lock.withLock {
                guard !protected.contains(destination), let seen = flows[flow] else { return false }
                return now() - seen < Self.flowLifetime
            }
        case 1:
            return l4 < packet.count && Self.icmpv4Allowed.contains(packet[l4])
        case 58:
            return l4 < packet.count && Self.icmpv6Allowed.contains(packet[l4])
        default:
            return false
        }
    }

    private static func port(_ packet: UnsafeBufferPointer<UInt8>, _ offset: Int) -> UInt16 {
        (UInt16(packet[offset]) << 8) | UInt16(packet[offset + 1])
    }

    static func addressBytes(_ address: String) -> [UInt8]? { bytes(of: address) }

    private static func bytes(of address: String) -> [UInt8]? {
        var v4 = in_addr()
        if inet_pton(AF_INET, address, &v4) == 1 {
            return withUnsafeBytes(of: &v4) { Array($0) }
        }
        var v6 = in6_addr()
        if inet_pton(AF_INET6, address, &v6) == 1 {
            return withUnsafeBytes(of: &v6) { Array($0) }
        }
        return nil
    }

    /// The parts of an IP header the guard decides on. A header that is cut short or malformed does not parse,
    /// and the guard drops what it cannot read.
    private struct Header {
        let proto: UInt8
        let source: [UInt8]
        let destination: [UInt8]
        /// Where the transport header starts.
        let l4: Int
        let firstFragment: Bool

        init?(_ packet: UnsafeBufferPointer<UInt8>) {
            guard let first = packet.first else { return nil }
            func word(_ offset: Int) -> Int { (Int(packet[offset]) << 8) | Int(packet[offset + 1]) }
            switch first >> 4 {
            case 4:
                let length = Int(first & 15) * 4
                guard length >= 20, packet.count >= length else { return nil }
                proto = packet[9]
                source = Array(packet[12 ..< 16])
                destination = Array(packet[16 ..< 20])
                l4 = length
                firstFragment = word(6) & 0x1FFF == 0
            case 6:
                guard packet.count >= 40 else { return nil }
                source = Array(packet[8 ..< 24])
                destination = Array(packet[24 ..< 40])
                var next = packet[6]
                var offset = 40
                var isFirst = true
                var hops = 0
                while next == 0 || next == 43 || next == 44 || next == 51 || next == 60 {
                    hops += 1
                    guard hops <= 8, offset + 8 <= packet.count else { return nil }
                    let length: Int
                    switch next {
                    case 44:
                        isFirst = word(offset + 2) & 0xFFF8 == 0
                        length = 8
                    case 51:
                        length = (Int(packet[offset + 1]) + 2) * 4
                    default:
                        length = (Int(packet[offset + 1]) + 1) * 8
                    }
                    next = packet[offset]
                    offset += length
                }
                guard offset <= packet.count else { return nil }
                proto = next
                l4 = offset
                firstFragment = isFirst
            default:
                return nil
            }
        }
    }
}


/// A CIDR range as bytes, for the guard's seal.
struct SealedRange: Equatable {
    let network: [UInt8]
    let prefix: Int

    init?(_ text: String) {
        guard let cidr = CIDR.parse(text), let bytes = MeshInboundGuard.addressBytes(cidr.address) else { return nil }
        network = bytes
        prefix = cidr.prefixLength
    }

    func contains(_ address: [UInt8]) -> Bool {
        guard address.count == network.count else { return false }
        let whole = prefix / 8
        guard address[..<whole] == network[..<whole] else { return false }
        let rest = prefix % 8
        guard rest > 0 else { return true }
        let mask = UInt8(truncatingIfNeeded: 0xFF << (8 - rest))
        return address[whole] & mask == network[whole] & mask
    }
}

/// What to do with the settings of the mesh beside the system proxy for each `mesh_status` answer. The scope is
/// decided on every answer, not once at the start: networks joined or left while the tunnel runs install or remove
/// the mesh's routes, DNS and guard without restarting the tunnel (the proxy is never touched, R23).
public enum MeshScope {
    public enum Snapshot: Equatable {
        /// No usable answer (a refusal, no answer, or one that does not parse): nothing is decided from it.
        case unknown
        /// A status without mesh routes: no network is joined.
        case empty
        case scoped(MeshTunnel)
        /// A staged candidate waits to be installed and confirmed (`MeshStaging`), whatever is confirmed already.
        case candidate(MeshStaging.Candidate)
    }

    public enum Step: Equatable {
        case none
        case apply(MeshTunnel)
        case install(MeshStaging.Candidate)
        /// Put the proxy-only settings back and forget the mesh.
        case remove
    }

    public static func snapshot(status data: Data?) -> Snapshot {
        guard let data,
              let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              object["ok"] as? Bool != false, object["error"] == nil
        else {
            return .unknown
        }
        if let candidate = MeshStaging.candidate(status: data) {
            return .candidate(candidate)
        }
        if var tunnel = MeshTunnel(status: data), !tunnel.routes.isEmpty {
            // Beside the system proxy the interface keeps the proxy's addresses (only the mesh-only tunnel carries
            // the engine's own), so an address change alone is no change here.
            tunnel.addresses = []
            return .scoped(tunnel)
        }
        return .empty
    }

    /// `applied` is the snapshot the system accepted, `rejected` one that cannot be written at all, and `holds`
    /// whether anything of the mesh is installed or reported (an applied scope, an adapter state, a seal).
    public static func step(_ snapshot: Snapshot, applied: MeshTunnel?, rejected: MeshTunnel?, holds: Bool) -> Step {
        switch snapshot {
        case .unknown:
            .none
        case let .scoped(tunnel):
            tunnel == applied || tunnel == rejected ? .none : .apply(tunnel)
        // Installed even when the settings already hold it: the engine still waits for the confirmation.
        case let .candidate(candidate):
            candidate.tunnel == rejected ? .none : .install(candidate)
        case .empty:
            holds ? .remove : .none
        }
    }

    /// The routes of a refused candidate that nothing carries yet: they would go out by the ordinary route, so
    /// the guard seals them until they are applied.
    public static func unprotected(candidate: MeshTunnel, confirmed: MeshTunnel?) -> [String] {
        let held = Set(confirmed?.routes ?? [])
        return candidate.routes.filter { !held.contains($0) }
    }

    /// The interface that carries only `routes` (no DNS), used to hold sealed ranges in the tunnel.
    public static func sealing(routes: [String], base: TunnelInterface) -> TunnelInterface {
        TunnelInterface(addresses: base.addresses, dnsServers: [], includedRoutes: routes, mtu: base.mtu)
    }
}
