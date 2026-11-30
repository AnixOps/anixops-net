import Foundation

// The connection details and the path latency of the engine (kernel docs/architecture/connection-details.md).
// Every field is optional on the wire: the engine leaves out what it does not know, the desktop local proxy and the
// Linux and Windows tunnels report the process, and the macOS and iOS tunnels do not.

/// The details of one connection beyond the base fields. Everything is nil or empty until the engine has
/// `setConnectionDetails` on, and for connections opened before that.
public struct ConnectionDetails: Decodable, Equatable {
    /// The full path of the process's executable.
    public let processPath: String?
    public let pid: UInt32?
    public let source: Source?
    /// The address the engine knows for the target: an IP target, or one it resolved itself.
    public let remoteIP: String?
    public let remoteGeo: Geo?
    public let routeTrace: RouteTrace?

    enum CodingKeys: String, CodingKey {
        case processPath = "process_path"
        case pid
        case source
        case remoteIP = "remote_ip"
        case remoteGeo = "remote_geo"
        case routeTrace = "route_trace"
    }

    public init(
        processPath: String? = nil,
        pid: UInt32? = nil,
        source: Source? = nil,
        remoteIP: String? = nil,
        remoteGeo: Geo? = nil,
        routeTrace: RouteTrace? = nil
    ) {
        self.processPath = processPath
        self.pid = pid
        self.source = source
        self.remoteIP = remoteIP
        self.remoteGeo = remoteGeo
        self.routeTrace = routeTrace
    }

    /// Where the connection came from: this device, or another device on the shared network.
    public struct Source: Decodable, Equatable {
        public let isLocal: Bool
        public let address: String?
        /// The name the device has in the device list, when it has one.
        public let device: String?

        enum CodingKeys: String, CodingKey {
            case kind
            case address
            case device
        }

        public init(isLocal: Bool, address: String? = nil, device: String? = nil) {
            self.isLocal = isLocal
            self.address = address
            self.device = device
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            isLocal = try container.decode(String.self, forKey: .kind) != "lan"
            address = try container.decodeIfPresent(String.self, forKey: .address)
            device = try container.decodeIfPresent(String.self, forKey: .device)
        }

        /// What names a LAN device: its name, otherwise its address.
        public var deviceLabel: String? {
            guard !isLocal else {
                return nil
            }
            if let device, !device.isEmpty {
                return device
            }
            return address
        }
    }

    /// Which country and autonomous system the loaded rule sets place the address in.
    public struct Geo: Decodable, Equatable {
        public let country: String?
        public let asn: UInt64?

        public init(country: String? = nil, asn: UInt64? = nil) {
            self.country = country
            self.asn = asn
        }

        /// `CN · AS13335`, with whichever part is known; nil when neither is.
        public var label: String? {
            var parts: [String] = []
            if let country, !country.isEmpty {
                parts.append(country.uppercased())
            }
            if let asn {
                parts.append("AS\(asn)")
            }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }
    }

    /// The rules the decision tried, the one that matched, and the policy groups down to the outbound.
    public struct RouteTrace: Decodable, Equatable {
        public enum Result: String, Decodable, Equatable {
            case noMatch = "no_match"
            /// The rule needs an address, is marked `no-resolve`, and the connection had none.
            case skippedNoAddress = "skipped_no_address"
        }

        public struct Checked: Decodable, Equatable, Identifiable {
            public let index: Int
            public let rule: String
            public let result: Result

            public var id: Int {
                index
            }

            public init(index: Int, rule: String, result: Result) {
                self.index = index
                self.rule = rule
                self.result = result
            }

            public init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: CodingKeys.self)
                index = try container.decode(Int.self, forKey: .index)
                rule = try container.decode(String.self, forKey: .rule)
                // A result this client does not know counts as a plain non-match.
                result = (try? container.decode(Result.self, forKey: .result)) ?? .noMatch
            }

            enum CodingKeys: String, CodingKey {
                case index, rule, result
            }
        }

        public struct Matched: Decodable, Equatable {
            /// The rule's place in the rule list; nil for the final rule.
            public let index: Int?
            public let rule: String

            public init(index: Int?, rule: String) {
                self.index = index
                self.rule = rule
            }
        }

        public enum Reason: String, Decodable, Equatable {
            case selected
            case fastest
            case firstHealthy = "first_healthy"
            case balanced
            case subnet
            case unavailable
        }

        public struct Group: Decodable, Equatable, Identifiable {
            public let group: String
            public let kind: String
            public let picked: String
            /// Nil for a reason this client does not know.
            public let reason: Reason?

            public var id: String {
                group
            }

            public init(group: String, kind: String, picked: String, reason: Reason?) {
                self.group = group
                self.kind = kind
                self.picked = picked
                self.reason = reason
            }

            enum CodingKeys: String, CodingKey {
                case group, kind, picked, reason
            }

            public init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: CodingKeys.self)
                group = try container.decode(String.self, forKey: .group)
                kind = try container.decodeIfPresent(String.self, forKey: .kind) ?? ""
                picked = try container.decode(String.self, forKey: .picked)
                reason = try? container.decode(Reason.self, forKey: .reason)
            }
        }

        /// `rule`, `global` or `direct`.
        public let mode: String
        /// The last rules tried without a match, in order; the engine keeps at most sixteen.
        public let checked: [Checked]
        /// How many rules were tried in all.
        public let checkedTotal: Int
        /// Rules a domain index passed over without trying them.
        public let skippedByIndex: Int
        public let matched: Matched?
        public let groups: [Group]
        public let outbound: String?

        enum CodingKeys: String, CodingKey {
            case mode, checked, matched, groups, outbound
            case checkedTotal = "checked_total"
            case skippedByIndex = "skipped_by_index"
        }

        public init(
            mode: String = "rule",
            checked: [Checked] = [],
            checkedTotal: Int = 0,
            skippedByIndex: Int = 0,
            matched: Matched? = nil,
            groups: [Group] = [],
            outbound: String? = nil
        ) {
            self.mode = mode
            self.checked = checked
            self.checkedTotal = checkedTotal
            self.skippedByIndex = skippedByIndex
            self.matched = matched
            self.groups = groups
            self.outbound = outbound
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            mode = try container.decodeIfPresent(String.self, forKey: .mode) ?? "rule"
            checked = try container.decodeIfPresent([Checked].self, forKey: .checked) ?? []
            checkedTotal = try container.decodeIfPresent(Int.self, forKey: .checkedTotal) ?? checked.count
            skippedByIndex = try container.decodeIfPresent(Int.self, forKey: .skippedByIndex) ?? 0
            matched = try container.decodeIfPresent(Matched.self, forKey: .matched)
            groups = try container.decodeIfPresent([Group].self, forKey: .groups) ?? []
            outbound = try container.decodeIfPresent(String.self, forKey: .outbound)
        }

        /// Rules tried and not shown because the engine keeps only the last ones.
        public var omitted: Int {
            max(0, checkedTotal - checked.count)
        }
    }
}

public extension RuntimeControl.Connection {
    var processPath: String? {
        details.processPath
    }

    var pid: UInt32? {
        details.pid
    }

    /// The application the connection belongs to; nil when the engine reports no process.
    var app: AppIdentity? {
        processPath.flatMap(AppIdentity.init(processPath:))
    }

    /// The name of the LAN device the connection came from; nil for connections from this device.
    var lanDevice: String? {
        details.source?.deviceLabel
    }

    var routeTrace: ConnectionDetails.RouteTrace? {
        details.routeTrace
    }
}

/// The application of a process path: the `.app` bundle on macOS, otherwise the executable without `.exe`.
public struct AppIdentity: Hashable, Sendable {
    /// What the sources list shows, for example `Safari`.
    public let name: String
    /// The bundle or executable, which the icon is read from.
    public let path: String

    public init?(processPath: String) {
        let parts = processPath.split(whereSeparator: { $0 == "/" || $0 == "\\" }).map(String.init)
        guard let last = parts.last else {
            return nil
        }
        if let bundle = parts.firstIndex(where: { $0.lowercased().hasSuffix(".app") }) {
            name = String(parts[bundle].dropLast(4))
            path = (processPath.hasPrefix("/") ? "/" : "") + parts[...bundle].joined(separator: "/")
            return
        }
        name = last.lowercased().hasSuffix(".exe") ? String(last.dropLast(4)) : last
        path = processPath
    }
}

/// The answer of `path_latency`: the gateway and every upstream DNS server, probed once.
public struct PathLatency: Decodable, Equatable, Sendable {
    public enum Failure: String, Decodable, Equatable, Sendable {
        case timeout
        case unreachable
        case notPermitted = "not_permitted"
        case unsupported
    }

    /// One probe: a delay, or the reason there is none.
    public struct Probe: Decodable, Equatable, Sendable {
        public let address: String
        public let milliseconds: UInt32?
        public let failure: Failure?

        enum CodingKeys: String, CodingKey {
            case address
            case server
            case ms
            case error
        }

        public init(address: String, milliseconds: UInt32? = nil, failure: Failure? = nil) {
            self.address = address
            self.milliseconds = milliseconds
            self.failure = failure
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            // The gateway names its `address`, a DNS server its `server`.
            address = try container.decodeIfPresent(String.self, forKey: .address)
                ?? container.decodeIfPresent(String.self, forKey: .server)
                ?? ""
            milliseconds = try container.decodeIfPresent(UInt32.self, forKey: .ms)
            if milliseconds == nil {
                // An error this client does not know still means no delay.
                failure = (try? container.decode(Failure.self, forKey: .error)) ?? .unreachable
            } else {
                failure = nil
            }
        }
    }

    public let measuredAt: Date?
    /// Nil when the network gave no router.
    public let gateway: Probe?
    public let dns: [Probe]

    enum CodingKeys: String, CodingKey {
        case measuredAt = "measured_at_ms"
        case gateway
        case dns
    }

    public init(measuredAt: Date? = nil, gateway: Probe? = nil, dns: [Probe] = []) {
        self.measuredAt = measuredAt
        self.gateway = gateway
        self.dns = dns
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        measuredAt = try container.decodeIfPresent(UInt64.self, forKey: .measuredAt)
            .map { Date(timeIntervalSince1970: Double($0) / 1000) }
        gateway = try container.decodeIfPresent(Probe.self, forKey: .gateway)
        dns = try container.decodeIfPresent([Probe].self, forKey: .dns) ?? []
    }

    /// The fastest DNS server that answered.
    public var fastestDNS: Probe? {
        dns.filter { $0.milliseconds != nil }.min { ($0.milliseconds ?? 0) < ($1.milliseconds ?? 0) }
    }
}
