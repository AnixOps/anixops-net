import Foundation

/// The mesh virtual addresses the tunnel interface should carry (docs/architecture/mesh-client.md, 隧道网卡上的组网地址):
/// a Swift mirror of client-view's `interface_addresses` (`view.interface_addresses`). The Apple apps do not link the
/// shared layer yet, so the rule is written here and the shared samples
/// (`crates/client-view/fixtures/interface_addresses.json`) run against it (`MeshInterfaceAddressesTests`).
/// Registered in docs/compat-register.md; removed when the apps switch to the shared layer.
///
/// An address is taken only inside the private ranges (10/8, 172.16/12, 192.168/16, 100.64/10, fc00::/7) and not with
/// a prefix wider than its range; loopback, link-local, 198.18/15, the unspecified address and anything else are
/// dropped, and the same IP is one entry (the first source wins).
public enum MeshInterfaceAddresses {
    /// `asGiven` keeps the prefix the engine gave (the system VPN: Apple's tunnel settings); `host` takes /32 and
    /// /128 (desktop adapters). The Apple tunnel uses `asGiven`.
    public enum Mode: String {
        case asGiven = "as_given"
        case host
    }

    /// `view.interface_addresses`' answer.
    public struct Plan: Equatable {
        /// What the interface should carry: sorted, IPv4 first, one entry per IP.
        public var wanted: [String]
        public var add: [String]
        public var remove: [String]
        /// `tunnel.routesVersion` of the snapshot.
        public var version: Int?
        /// False when the snapshot has no `tunnel` section (engine not up, refusal, failed poll): nothing is added
        /// and nothing removed.
        public var ready: Bool
        /// Why entries were dropped (`unreadable`, `not_private`, `prefix_too_wide`), sorted.
        public var ignored: [String]
    }

    /// One address with its prefix length, in a form that sorts as the shared layer sorts (IPv4 first, then by value).
    struct Entry: Equatable, Comparable {
        /// 4 or 16 bytes.
        let bytes: [UInt8]
        let length: Int

        var isIPv6: Bool { bytes.count == 16 }

        static func < (left: Entry, right: Entry) -> Bool {
            if left.bytes.count != right.bytes.count { return left.bytes.count < right.bytes.count }
            if left.bytes != right.bytes { return left.bytes.lexicographicallyPrecedes(right.bytes) }
            return left.length < right.length
        }

        var hostLength: Int { isIPv6 ? 128 : 32 }

        /// `address/length` in the canonical spelling.
        var text: String {
            var buffer = [CChar](repeating: 0, count: 64)
            let family = isIPv6 ? AF_INET6 : AF_INET
            let written = bytes.withUnsafeBytes { raw in
                inet_ntop(family, raw.baseAddress, &buffer, socklen_t(buffer.count)) != nil
            }
            guard written else { return "" }
            return "\(String(cString: buffer))/\(length)"
        }
    }

    private static let unreadable = "unreadable"
    private static let notPrivate = "not_private"
    private static let prefixTooWide = "prefix_too_wide"

    /// The private IPv4 ranges (as client-view's `mesh_address::PRIVATE`): base and the range's own prefix length.
    private static let privateV4: [(base: UInt32, width: Int)] = [
        (0x0A00_0000, 8), (0xAC10_0000, 12), (0xC0A8_0000, 16), (0x6440_0000, 10),
    ]

    private static func trimmed(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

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

    /// `ip` or `ip/length` (the range is not checked); no length is the host length.
    static func parse(_ text: String) -> Entry? {
        let text = trimmed(text)
        guard let slash = text.firstIndex(of: "/") else {
            return bytes(of: text).map { Entry(bytes: $0, length: $0.count * 8) }
        }
        guard let address = bytes(of: trimmed(String(text[..<slash]))) else { return nil }
        let digits = trimmed(String(text[text.index(after: slash)...]))
        guard !digits.isEmpty, digits.utf8.allSatisfy({ (48...57).contains($0) }),
              let length = UInt8(digits), Int(length) <= address.count * 8
        else { return nil }
        return Entry(bytes: address, length: Int(length))
    }

    /// The width of the private range holding `bytes`; nil outside every one.
    private static func privateWidth(_ bytes: [UInt8]) -> Int? {
        if bytes.count == 4 {
            let value = bytes.reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
            return privateV4.first { value & mask($0.width) == $0.base }?.width
        }
        return bytes[0] >> 1 == 0x7E ? 7 : nil
    }

    private static func mask(_ width: Int) -> UInt32 {
        width == 0 ? 0 : UInt32.max << UInt32(32 - width)
    }

    /// One entry's check: the entry in the form `mode` asks for, or the reason it is dropped.
    private static func accept(_ text: String, mode: Mode) -> Result<Entry, DropReason> {
        guard let entry = parse(text) else { return .failure(DropReason(unreadable)) }
        guard let width = privateWidth(entry.bytes) else { return .failure(DropReason(notPrivate)) }
        guard entry.length >= width else { return .failure(DropReason(prefixTooWide)) }
        return .success(mode == .host ? Entry(bytes: entry.bytes, length: entry.hostLength) : entry)
    }

    private struct DropReason: Error {
        let id: String
        init(_ id: String) { self.id = id }
    }

    /// The set from `sources` in priority order: one entry per IP (the first wins, so `tunnel.addresses` with its
    /// prefix beats a bare `self.address`), sorted, and the reasons for what was dropped (sorted, once each).
    static func wanted(of sources: [String], mode: Mode) -> (entries: [Entry], ignored: [String]) {
        var found: [Entry] = []
        var ignored: Set<String> = []
        for source in sources {
            switch accept(source, mode: mode) {
            case let .success(entry):
                if !found.contains(where: { $0.bytes == entry.bytes }) { found.append(entry) }
            case let .failure(reason):
                ignored.insert(reason.id)
            }
        }
        return (found.sorted(), ignored.sorted())
    }

    private static func strings(_ value: Any?) -> [String] {
        (value as? [Any])?.compactMap { $0 as? String } ?? []
    }

    /// `tunnel.addresses` of a `mesh_status` answer: the addresses the engine chose itself.
    static func tunnelSources(_ status: [String: Any]) -> [String] {
        strings((status["tunnel"] as? [String: Any])?["addresses"])
    }

    /// The device's own addresses in one answer (`self.address`, `self.addressV6`); none while the network is not
    /// joined (`joined`, `joining`, `partial`).
    static func ownSources(_ status: [String: Any]) -> [String] {
        let state = (status["network"] as? [String: Any])?["state"] as? String
        guard let state, ["joined", "joining", "partial"].contains(state) else { return [] }
        let own = status["self"] as? [String: Any]
        return ["address", "addressV6"].compactMap { own?[$0] as? String }
    }

    /// The addresses the engine chose, valid and as given: what `MeshTunnel.addresses` holds. Fixed addresses are
    /// not in it: the Apple tunnel applies the automatic ones only.
    static func automatic(status: [String: Any]) -> [String] {
        wanted(of: tunnelSources(status), mode: .asGiven).entries.map(\.text)
    }

    /// `view.interface_addresses` with its arguments as a decoded JSON object: `status`, `networks` (the other
    /// networks' answers), `fixed`, `applied` and `mode`.
    public static func plan(args: [String: Any]) -> Plan {
        let status = args["status"] as? [String: Any] ?? [:]
        let mode = (args["mode"] as? String) == Mode.host.rawValue ? Mode.host : Mode.asGiven
        guard let tunnel = status["tunnel"] as? [String: Any] else {
            return Plan(wanted: [], add: [], remove: [], version: nil, ready: false, ignored: [])
        }
        var sources = tunnelSources(status) + strings(args["fixed"])
        for other in [status] + ((args["networks"] as? [Any])?.compactMap { $0 as? [String: Any] } ?? []) {
            sources += ownSources(other)
        }
        let (entries, ignored) = wanted(of: sources, mode: mode)
        // What the interface carries is compared in the same spelling; an entry that does not read cannot be removed.
        var applied: [Entry] = []
        for entry in strings(args["applied"]).compactMap(parse).sorted() where applied.last != entry {
            applied.append(entry)
        }
        var version: Int?
        // As the shared layer reads it (`Value::as_u64`): a whole, non-negative JSON integer. A fractional number
        // (2.5, and also 2.0) is no version.
        if let number = tunnel["routesVersion"] as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID(),
           !CFNumberIsFloatType(number), number.int64Value >= 0 {
            version = number.intValue
        }
        return Plan(
            wanted: entries.map(\.text),
            add: entries.filter { !applied.contains($0) }.map(\.text),
            remove: applied.filter { !entries.contains($0) }.map(\.text),
            version: version,
            ready: true,
            ignored: ignored
        )
    }
}
