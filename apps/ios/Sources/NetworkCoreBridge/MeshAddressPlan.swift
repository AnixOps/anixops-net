import Foundation

/// The virtual address and the range of an automatic address in 添加网络 and 编辑网络 (1.4.0), and the wait for an
/// address (「正在取得虚拟地址」) with its reason. A Swift mirror of client-view's `mesh_address` (`view.address_plan`,
/// `view.address_acquiring`): the Apple apps do not link the shared layer yet, so the rule is written here and the
/// shared samples (`crates/client-view/fixtures/cases.json`, `address_plan.json`) run against it
/// (`MeshAddressPlanTests`). Registered in docs/compat-register.md; removed when the apps switch to the shared layer.
public enum MeshAddressPlan {
    /// Whether the engine this build links takes a `legacy` network with no `node.address`: it lists `mesh_auto_address`
    /// in `capabilities.mesh_features`. The runtime library is built with the kernel's `profile-auto-address` feature
    /// (`.github/scripts/build-ios-runtime-xcframework.sh`), so this is `true`; a blank address is the automatic one.
    /// Change it only together with that build flag, never by hand: it is the Swift side of client-core's
    /// `auto_address_accepted`.
    public static let kernelAcceptsAutoAddress = true

    /// What is wrong with the address and range fields, as the shared layer's problem codes.
    public enum Problem: String, Error, Equatable {
        /// The address is blank and the kernel does not take a blank one (`address_missing`).
        case addressMissing = "address_missing"
        case address
        case range
        /// A fixed address and a range are both given (`range_with_address`).
        case rangeWithAddress = "range_with_address"
        /// A forward-secrecy network needs a fixed address (`auto_needs_standard`).
        case autoNeedsStandard = "auto_needs_standard"
    }

    /// What to write into `node`: `address` for a fixed address, `range` (`node.auto_network`) only for an automatic one.
    public struct Plan: Equatable {
        public let address: String?
        public let range: String?
    }

    /// The catalogue id of the sentence under the address field: the blank-allowed one or the required one.
    public static func hintID(autoAddress: Bool) -> String {
        autoAddress ? "mesh.add.address_hint" : "mesh.add.address_hint_required"
    }

    /// Reads the two fields. A blank address is the automatic one, but only while `autoAddress` (the kernel takes it);
    /// otherwise it is missing. `standard` is the chosen encryption mode (`nil`: none chosen yet, not judged here).
    public static func plan(
        address: String, range: String, standard: Bool?, autoAddress: Bool
    ) -> Result<Plan, Problem> {
        let address = trim(address)
        let range = trim(range)
        if address.isEmpty {
            guard autoAddress else { return .failure(.addressMissing) }
            if standard == false { return .failure(.autoNeedsStandard) }
            if range.isEmpty { return .success(Plan(address: nil, range: nil)) }
            guard let checked = self.range(range) else { return .failure(.range) }
            return .success(Plan(address: nil, range: checked))
        }
        guard MeshNetworkDraft.validAddress(address) else { return .failure(.address) }
        guard range.isEmpty else { return .failure(.rangeWithAddress) }
        return .success(Plan(address: address, range: nil))
    }

    /// The private ranges an automatic address may use: 10/8, 172.16/12, 192.168/16, 100.64/10.
    private static let privateRanges: [(base: UInt32, prefix: UInt8)] = [
        (0x0A00_0000, 8), (0xAC10_0000, 12), (0xC0A8_0000, 16), (0x6440_0000, 10),
    ]

    private static func mask(_ prefix: UInt8) -> UInt32 {
        prefix == 0 ? 0 : UInt32.max << UInt32(32 - prefix)
    }

    /// The range of an automatic address: a canonical IPv4 network (host bits zero, prefix /8 to /30) inside the
    /// private ranges; the trimmed text, or nil.
    public static func range(_ text: String) -> String? {
        let text = trim(text)
        let parts = text.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2, let address = ipv4(parts[0]) else { return nil }
        let digits = parts[1]
        // Only the canonical spelling: digits, no leading zero (`/08` is refused).
        guard !digits.isEmpty, digits.utf8.allSatisfy({ (48...57).contains($0) }),
              digits.count == 1 || !digits.hasPrefix("0"),
              let prefix = UInt8(digits), (8...30).contains(prefix),
              address & ~mask(prefix) == 0
        else { return nil }
        let inside = privateRanges.contains { prefix >= $0.prefix && address & mask($0.prefix) == $0.base }
        return inside ? text : nil
    }

    /// Four decimal octets without a leading zero, as the kernel reads an address.
    private static func ipv4(_ text: Substring) -> UInt32? {
        let octets = text.split(separator: ".", omittingEmptySubsequences: false)
        guard octets.count == 4 else { return nil }
        var value: UInt32 = 0
        for octet in octets {
            guard !octet.isEmpty, octet.count <= 3, octet.utf8.allSatisfy({ (48...57).contains($0) }),
                  octet.count == 1 || !octet.hasPrefix("0"), let number = UInt32(octet), number <= 255
            else { return nil }
            value = value << 8 | number
        }
        return value
    }

    private static func trim(_ text: String) -> String {
        let scalars = text.unicodeScalars
        guard let start = scalars.firstIndex(where: { !$0.properties.isWhitespace }),
              let end = scalars.lastIndex(where: { !$0.properties.isWhitespace })
        else { return "" }
        return String(scalars[start...end])
    }

    // MARK: Waiting for an address

    /// `self.addressAcquisition` of the snapshot while it says `acquiring`: the reason's catalogue id (nil when the
    /// reason is missing or unknown: only the title shows) and `action`, `network_settings` when the user has to
    /// set the range.
    public struct Acquiring: Equatable {
        public let reasonID: String?
        public let action: String?
    }

    /// Mirrors `view.address_acquiring`: nil while the device has an address or the snapshot says nothing.
    public static func acquiring(status: Any?) -> Acquiring? {
        guard let own = (status as? [String: Any])?["self"] as? [String: Any],
              let acquisition = own["addressAcquisition"] as? [String: Any],
              acquisition["state"] as? String == "acquiring"
        else { return nil }
        switch acquisition["reason"] as? String {
        case "need_range": return Acquiring(reasonID: "mesh.acquire.need_range", action: "network_settings")
        case "ambiguous_range": return Acquiring(reasonID: "mesh.acquire.ambiguous_range", action: "network_settings")
        case "exhausted": return Acquiring(reasonID: "mesh.acquire.exhausted", action: "network_settings")
        case "initial_sync": return Acquiring(reasonID: "mesh.acquire.initial_sync", action: nil)
        case "conflict": return Acquiring(reasonID: "mesh.acquire.conflict", action: nil)
        case "save_failed": return Acquiring(reasonID: "mesh.acquire.save_failed", action: nil)
        case "unavailable": return Acquiring(reasonID: "mesh.acquire.unavailable", action: nil)
        default: return Acquiring(reasonID: nil, action: nil)
        }
    }
}
