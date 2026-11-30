import Foundation

// The data behind the activity and request pages (AnixOps Design `guidelines/live-data.md`, L1-L25). Everything here
// is derived from what the engine already answers (`traffic`, `connections`, `groups`, `rule_hits`) and from the
// tunnel's hourly statistics; values the platform cannot measure stay absent instead of being invented. No text
// reaches the screen from this file: the views write the words.

// MARK: - Throughput (L7)

/// The zoom of the mirrored throughput chart: one minute, ten minutes or one hour, each from its own ring buffer.
public enum ThroughputWindow: String, CaseIterable, Identifiable, Sendable {
    case minute
    case tenMinutes
    case hour

    public var id: String {
        rawValue
    }

    /// Seconds one sample of this window stands for.
    public var bucketSeconds: Int {
        switch self {
        case .minute:
            return 1
        case .tenMinutes:
            return 5
        case .hour:
            return 30
        }
    }

    /// Samples the window keeps.
    public var capacity: Int {
        switch self {
        case .minute:
            return 60
        case .tenMinutes, .hour:
            return 120
        }
    }

    /// The time the whole window spans.
    public var seconds: TimeInterval {
        TimeInterval(bucketSeconds * capacity)
    }
}

/// One point of the throughput chart: bytes per second, averaged over the window's bucket.
public struct ThroughputSample: Equatable, Sendable {
    public let date: Date
    public let upload: UInt64
    public let download: UInt64

    public init(date: Date, upload: UInt64, download: UInt64) {
        self.date = date
        self.upload = upload
        self.download = download
    }
}

/// Tunnel speed for the three chart windows, fed one reading a second. Each window averages the readings of its
/// bucket (1, 5 and 30 seconds), so a longer window shows a smoother curve of the same traffic. Kept in memory only.
public struct ThroughputHistory: Equatable, Sendable {
    private struct Bucket: Equatable, Sendable {
        var upload: UInt64 = 0
        var download: UInt64 = 0
        var count = 0
    }

    private var series: [ThroughputWindow: [ThroughputSample]] = [:]
    private var buckets: [ThroughputWindow: Bucket] = [:]

    public init() {}

    /// Oldest first.
    public func samples(_ window: ThroughputWindow) -> [ThroughputSample] {
        series[window] ?? []
    }

    public mutating func append(upload: UInt64, download: UInt64, at date: Date = Date()) {
        for window in ThroughputWindow.allCases {
            var bucket = buckets[window] ?? Bucket()
            bucket.upload &+= upload
            bucket.download &+= download
            bucket.count += 1
            if bucket.count >= window.bucketSeconds {
                let count = UInt64(bucket.count)
                var list = series[window] ?? []
                list.append(ThroughputSample(date: date, upload: bucket.upload / count, download: bucket.download / count))
                if list.count > window.capacity {
                    list.removeFirst(list.count - window.capacity)
                }
                series[window] = list
                bucket = Bucket()
            }
            buckets[window] = bucket
        }
    }

    public mutating func reset() {
        series.removeAll()
        buckets.removeAll()
    }

    /// The highest upload and download rate of the window.
    public func peak(_ window: ThroughputWindow) -> (upload: UInt64, download: UInt64) {
        let list = samples(window)
        return (list.map(\.upload).max() ?? 0, list.map(\.download).max() ?? 0)
    }

    /// The larger of the two peaks, at least 1, so a chart can divide by it.
    public func scale(_ window: ThroughputWindow) -> UInt64 {
        let peak = peak(window)
        return max(1, peak.upload, peak.download)
    }

    /// The events a chart marks: connects and network changes that happened inside the window ending at `now`.
    /// Drops and errors are not marks on the curve.
    public static func markers(
        _ events: [DashboardEventLog.Event],
        window: ThroughputWindow,
        now: Date = Date()
    ) -> [DashboardEventLog.Event] {
        let start = now.addingTimeInterval(-window.seconds)
        return events.filter { event in
            (event.kind == .connected || event.kind == .network) && event.date >= start && event.date <= now
        }
    }
}

// MARK: - Latency path (L8)

/// Device → gateway → DNS → node → target. The gateway and DNS hops come from the engine's `path_latency` probe, the
/// node hop from the nodes' last measured delay. The last segment, node to target, cannot be measured and the view
/// draws it dashed. A hop the engine could not measure says why.
public struct LatencyPath: Equatable, Sendable {
    public enum HopKind: String, CaseIterable, Sendable {
        case gateway
        case dns
        case node
    }

    public enum Measurement: Equatable, Sendable {
        /// The platform cannot measure the hop, or the probe has no answer for it.
        case unavailable
        /// Measurable, but no delay has been read yet.
        case pending
        case milliseconds(UInt32)
    }

    public struct Hop: Equatable, Identifiable, Sendable {
        public let kind: HopKind
        public let measurement: Measurement
        /// Why a probe gave no delay, when the engine said.
        public let failure: PathLatency.Failure?
        /// What was probed: the router, or every DNS server with its answer.
        public let probes: [PathLatency.Probe]

        public init(
            kind: HopKind,
            measurement: Measurement,
            failure: PathLatency.Failure? = nil,
            probes: [PathLatency.Probe] = []
        ) {
            self.kind = kind
            self.measurement = measurement
            self.failure = failure
            self.probes = probes
        }

        public var id: String {
            kind.rawValue
        }

        public var milliseconds: UInt32? {
            if case let .milliseconds(value) = measurement {
                return value
            }
            return nil
        }

        public var grade: LatencyGrade {
            LatencyGrade(milliseconds: milliseconds)
        }
    }

    public let hops: [Hop]
    /// When the engine took the gateway and DNS probe; nil without one.
    public let measuredAt: Date?

    /// `probe` is the latest `path_latency` answer; without one the gateway and DNS hops are not measurable.
    public init(node: UInt32?, probe: PathLatency? = nil) {
        func measurement(_ value: UInt32?, measurable: Bool) -> Measurement {
            if let value {
                return .milliseconds(value)
            }
            return measurable ? .pending : .unavailable
        }
        let gateway: Hop
        let dns: Hop
        if let probe {
            if let router = probe.gateway {
                gateway = Hop(
                    kind: .gateway,
                    measurement: router.milliseconds.map(Measurement.milliseconds) ?? .unavailable,
                    failure: router.failure,
                    probes: [router]
                )
            } else {
                gateway = Hop(kind: .gateway, measurement: .unavailable)
            }
            if let fastest = probe.fastestDNS {
                dns = Hop(kind: .dns, measurement: .milliseconds(fastest.milliseconds ?? 0), probes: probe.dns)
            } else {
                dns = Hop(kind: .dns, measurement: .unavailable, failure: probe.dns.first?.failure, probes: probe.dns)
            }
        } else {
            gateway = Hop(kind: .gateway, measurement: .unavailable)
            dns = Hop(kind: .dns, measurement: .unavailable)
        }
        hops = [gateway, dns, Hop(kind: .node, measurement: measurement(node, measurable: true))]
        measuredAt = probe?.measuredAt
    }

    /// The sum of the measured hops; nil when none is measured.
    public var total: UInt32? {
        let values = hops.compactMap(\.milliseconds)
        return values.isEmpty ? nil : values.reduce(0, +)
    }

    /// The slowest measured hop and its share of the total, in percent. Only when two or more hops are measured:
    /// a share of a single hop would always be the whole.
    public var slowest: (kind: HopKind, share: Int)? {
        let measured = hops.compactMap { hop in hop.milliseconds.map { (hop.kind, $0) } }
        guard measured.count > 1, let total, total > 0, let top = measured.max(by: { $0.1 < $1.1 }) else {
            return nil
        }
        return (top.0, Int((Double(top.1) / Double(total) * 100).rounded()))
    }

    /// The policy group that holds `nodeName`, or the first group, with the node's last measured delay.
    public static func currentNode(
        nodeName: String?,
        groups: [RuntimeControl.Groups.Group]
    ) -> (group: String?, node: String?, milliseconds: UInt32?) {
        if let nodeName, let group = groups.first(where: { $0.now == nodeName || $0.members.contains { $0.name == nodeName } }) {
            let latency = group.members.first { $0.name == nodeName }?.latencyMs
            return (group.id, nodeName, latency)
        }
        if let group = groups.first, let now = group.now {
            return (group.id, now, group.members.first { $0.name == now }?.latencyMs)
        }
        return (nil, nodeName, nil)
    }
}

// MARK: - Active connections (L10)

/// The active connections by route and the sites with the most of them.
public struct RouteBreakdown: Equatable {
    public struct Site: Equatable, Identifiable {
        public let host: String
        public let connections: Int
        public let bytes: UInt64

        public var id: String {
            host
        }

        public init(host: String, connections: Int, bytes: UInt64) {
            self.host = host
            self.connections = connections
            self.bytes = bytes
        }
    }

    public var proxy = 0
    public var direct = 0
    /// Rejected connections: any still listed as active and those that ended in the last minute.
    public var rejected = 0
    public var topSites: [Site] = []
    /// The busiest applications, in the same shape as the sites (the name in `host`); empty where the engine
    /// reports no process. The card lists these instead of the sites when there are any (L10).
    public var topApps: [Site] = []

    public init() {}

    /// The open connections, proxied and direct.
    public var active: Int {
        proxy + direct
    }

    public var total: Int {
        proxy + direct + rejected
    }

    public static func make(
        _ list: RuntimeControl.Connections,
        now: Date = Date(),
        rejectedWindow: TimeInterval = 60,
        siteLimit: Int = 3
    ) -> RouteBreakdown {
        var result = RouteBreakdown()
        var sites: [String: (connections: Int, bytes: UInt64)] = [:]
        var apps: [String: (connections: Int, bytes: UInt64)] = [:]
        for connection in list.active {
            switch connection.route {
            case .proxy:
                result.proxy += 1
            case .direct:
                result.direct += 1
            case .reject:
                result.rejected += 1
                continue
            }
            var site = sites[connection.hostName, default: (0, 0)]
            site.connections += 1
            site.bytes &+= connection.upload &+ connection.download
            sites[connection.hostName] = site
            if let app = connection.app {
                var entry = apps[app.name, default: (0, 0)]
                entry.connections += 1
                entry.bytes &+= connection.upload &+ connection.download
                apps[app.name] = entry
            }
        }
        let since = now.addingTimeInterval(-rejectedWindow)
        result.rejected += list.closed.filter { $0.route == .reject && ($0.endedAt ?? .distantPast) >= since }.count
        result.topSites = sites
            .map { Site(host: $0.key, connections: $0.value.connections, bytes: $0.value.bytes) }
            .sorted {
                if $0.connections != $1.connections {
                    return $0.connections > $1.connections
                }
                if $0.bytes != $1.bytes {
                    return $0.bytes > $1.bytes
                }
                return $0.host < $1.host
            }
            .prefix(max(0, siteLimit))
            .map { $0 }
        result.topApps = apps
            .map { Site(host: $0.key, connections: $0.value.connections, bytes: $0.value.bytes) }
            .sorted {
                if $0.connections != $1.connections {
                    return $0.connections > $1.connections
                }
                return $0.bytes != $1.bytes ? $0.bytes > $1.bytes : $0.host < $1.host
            }
            .prefix(max(0, siteLimit))
            .map { $0 }
        return result
    }
}

// MARK: - Today's traffic (L9)

/// Proxied and direct bytes in cells: the 24 hours of today, or the last seven days. The statistics keep seven
/// days, so there is no month.
public struct TrafficRibbon: Equatable {
    public enum Period: String, CaseIterable, Identifiable, Sendable {
        case today
        case week

        public var id: String {
            rawValue
        }
    }

    public struct Cell: Equatable, Identifiable {
        /// The start of the hour or day.
        public let start: Date
        public var proxy: UInt64 = 0
        public var direct: UInt64 = 0

        public var id: Date {
            start
        }

        public var total: UInt64 {
            proxy &+ direct
        }
    }

    public let period: Period
    public private(set) var cells: [Cell]

    public var proxyTotal: UInt64 {
        cells.reduce(0) { $0 &+ $1.proxy }
    }

    public var directTotal: UInt64 {
        cells.reduce(0) { $0 &+ $1.direct }
    }

    public var total: UInt64 {
        proxyTotal &+ directTotal
    }

    /// The largest single cell value, at least 1.
    public var peak: UInt64 {
        max(1, cells.map { max($0.proxy, $0.direct) }.max() ?? 1)
    }

    /// The share of `bytes` against the busiest cell, from 0 to 1: the cell's opacity.
    public func intensity(_ bytes: UInt64) -> Double {
        bytes == 0 ? 0 : min(1, Double(bytes) / Double(peak))
    }

    /// The direct share of the total, in percent; nil when nothing moved.
    public var directPercent: Int? {
        guard total > 0 else {
            return nil
        }
        return Int((Double(directTotal) / Double(total) * 100).rounded())
    }

    public static func make(
        _ stats: TrafficStats?,
        period: Period,
        now: Date = Date(),
        calendar: Calendar = .current
    ) -> TrafficRibbon {
        let today = calendar.startOfDay(for: now)
        var cells: [Cell]
        switch period {
        case .today:
            cells = (0..<24).map { Cell(start: calendar.date(byAdding: .hour, value: $0, to: today) ?? today) }
        case .week:
            cells = (0..<7).reversed().map { Cell(start: calendar.date(byAdding: .day, value: -$0, to: today) ?? today) }
        }
        for hour in stats?.hours ?? [] {
            let index: Int?
            switch period {
            case .today:
                index = calendar.isDate(hour.start, inSameDayAs: now) ? calendar.component(.hour, from: hour.start) : nil
            case .week:
                let day = calendar.startOfDay(for: hour.start)
                let ago = calendar.dateComponents([.day], from: day, to: today).day ?? -1
                index = (0..<7).contains(ago) ? 6 - ago : nil
            }
            guard let index, cells.indices.contains(index) else {
                continue
            }
            let direct = min(hour.total, hour.directBytes)
            cells[index].direct &+= direct
            cells[index].proxy &+= hour.total - direct
        }
        return TrafficRibbon(period: period, cells: cells)
    }

    private init(period: Period, cells: [Cell]) {
        self.period = period
        self.cells = cells
    }
}

// MARK: - Rule hits (L11)

/// The rules with the most hits and the share that fell through to the final rule. The engine counts hits since
/// the rules were loaded, so this is not a last-hour figure.
public struct RuleHitSummary: Equatable {
    public struct Row: Equatable, Identifiable {
        public let index: Int
        public let rule: String
        public let target: String
        public let hits: UInt64
        public let route: RuntimeControl.Connection.Route

        public var id: Int {
            index
        }
    }

    public let rows: [Row]
    public let finalHits: UInt64
    public let totalHits: UInt64

    /// The final rule's share of all hits, in percent; nil before any hit.
    public var finalPercent: Int? {
        guard totalHits > 0 else {
            return nil
        }
        return Int((Double(finalHits) / Double(totalHits) * 100).rounded())
    }

    public static func make(_ hits: RuntimeControl.RuleHits, limit: Int = 5) -> RuleHitSummary {
        let rows = hits.busiest(limit: limit).map { entry in
            Row(
                index: entry.index,
                rule: entry.hit.rule,
                target: entry.hit.target,
                hits: entry.hit.hits,
                route: route(ofTarget: entry.hit.target)
            )
        }
        let decided = hits.rules.reduce(UInt64(0)) { $0 &+ $1.hits }
        return RuleHitSummary(rows: rows, finalHits: hits.finalRule.hits, totalHits: decided &+ hits.finalRule.hits)
    }

    /// A rule's target as a route: `DIRECT`, any `REJECT…`, otherwise a proxy or policy group.
    public static func route(ofTarget target: String) -> RuntimeControl.Connection.Route {
        if target == "DIRECT" {
            return .direct
        }
        return target.hasPrefix("REJECT") ? .reject : .proxy
    }
}

// MARK: - Request list (L15-L20)

/// The segmented control beside the filter field: all, active, ended, failed.
public enum RequestStateFilter: String, CaseIterable, Identifiable, Sendable {
    case all
    case active
    case ended
    case failed

    public var id: String {
        rawValue
    }

    /// Failed also covers rejected connections; ended is the rest of the closed ones.
    public func matches(_ connection: RuntimeControl.Connection) -> Bool {
        switch self {
        case .all:
            return true
        case .active:
            return connection.status == .active
        case .ended:
            return connection.status == .done
        case .failed:
            return connection.status == .failed || connection.status == .rejected
        }
    }
}

/// One removable filter in the search field.
public struct RequestToken: Hashable, Identifiable, Sendable {
    public enum Kind: String, CaseIterable, Sendable {
        case site
        case policy
        /// Where the connection went: `proxy`, `direct` or `reject`.
        case route
        case rule
        case status
        /// The application the process belongs to (the engine reports it on desktop only).
        case app
        /// A device on the shared network.
        case device
    }

    public let kind: Kind
    public let value: String

    public init(_ kind: Kind, _ value: String) {
        self.kind = kind
        self.value = value
    }

    public var id: String {
        kind.rawValue + "\u{1F}" + value
    }

    public func matches(_ connection: RuntimeControl.Connection) -> Bool {
        switch kind {
        case .site:
            return connection.hostName.caseInsensitiveCompare(value) == .orderedSame
        case .policy:
            return Self.policyKey(connection) == value || connection.outbound == value
        case .route:
            return Self.routeKey(connection.route) == value
        case .rule:
            return connection.rule == value
        case .status:
            return Self.statusKey(connection.status) == value
        case .app:
            return connection.app?.name == value
        case .device:
            return connection.lanDevice == value
        }
    }

    public static func routeKey(_ route: RuntimeControl.Connection.Route) -> String {
        switch route {
        case .proxy:
            return "proxy"
        case .direct:
            return "direct"
        case .reject:
            return "reject"
        }
    }

    /// The policy a connection is counted under: its first policy group, or the outbound.
    public static func policyKey(_ connection: RuntimeControl.Connection) -> String {
        connection.chain.first ?? connection.outbound
    }

    public static func statusKey(_ status: RuntimeControl.Connection.Status) -> String {
        switch status {
        case .active:
            return "active"
        case .done:
            return "done"
        case .failed:
            return "failed"
        case .rejected:
            return "rejected"
        }
    }
}

/// The tokens, the free text and the state filter of the request list. Tokens of one kind are alternatives; tokens of
/// different kinds all apply. The free text searches host, rule and node.
public struct RequestQuery: Hashable {
    public var tokens: [RequestToken] = []
    public var text = ""
    public var state = RequestStateFilter.all

    public init() {}

    public var isEmpty: Bool {
        tokens.isEmpty && text.trimmingCharacters(in: .whitespaces).isEmpty && state == .all
    }

    public func matches(_ connection: RuntimeControl.Connection) -> Bool {
        guard state.matches(connection) else {
            return false
        }
        for kind in RequestToken.Kind.allCases {
            let same = tokens.filter { $0.kind == kind }
            if !same.isEmpty, !same.contains(where: { $0.matches(connection) }) {
                return false
            }
        }
        return connection.matches(text)
    }

    public mutating func add(_ token: RequestToken) {
        if !tokens.contains(token) {
            tokens.append(token)
        }
    }

    public mutating func remove(_ token: RequestToken) {
        tokens.removeAll { $0 == token }
    }

    /// Turns typed `kind:value` (a colon or a full-width colon) into a token. `aliases` adds the words a language
    /// writes for each kind. Returns whether the text was a token; the text is cleared then.
    @discardableResult
    public mutating func commitText(aliases: [RequestToken.Kind: [String]] = [:]) -> Bool {
        guard let token = Self.token(from: text, aliases: aliases) else {
            return false
        }
        add(token)
        text = ""
        return true
    }

    public static func token(from text: String, aliases: [RequestToken.Kind: [String]] = [:]) -> RequestToken? {
        guard let colon = text.firstIndex(where: { $0 == ":" || $0.unicodeScalars.first?.value == 0xFF1A }) else {
            return nil
        }
        let key = text[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
        let value = text[text.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        guard !key.isEmpty, !value.isEmpty else {
            return nil
        }
        for kind in RequestToken.Kind.allCases {
            let names = [kind.rawValue] + (aliases[kind] ?? []).map { $0.lowercased() }
            if names.contains(key) {
                return RequestToken(kind, value)
            }
        }
        return nil
    }
}

/// What the footer states (L20): rows shown of all, the active ones and the totals of the shown rows.
public struct RequestTotals: Equatable {
    public let shown: Int
    public let total: Int
    public let active: Int
    public let upload: UInt64
    public let download: UInt64

    public init(shown rows: [RuntimeControl.Connection], of total: Int) {
        shown = rows.count
        self.total = total
        active = rows.filter(\.isActive).count
        upload = rows.reduce(0) { $0 &+ $1.upload }
        download = rows.reduce(0) { $0 &+ $1.download }
    }
}

/// The time range of the visible rows and each connection's bar on it (L18): the earliest start to the latest end,
/// an active connection reaching the right edge.
public struct RequestTimeline: Equatable {
    public let start: Date
    public let end: Date

    public init(rows: [RuntimeControl.Connection], now: Date = Date()) {
        let first = rows.map(\.startedAt).min() ?? now
        var last = rows.map { $0.endedAt ?? now }.max() ?? now
        if rows.contains(where: \.isActive) {
            last = max(last, now)
        }
        start = first
        end = last > first ? last : first.addingTimeInterval(1)
    }

    /// The bar as fractions of the range, `0...1`; a connection shorter than a pixel still gets a sliver.
    public func bar(for connection: RuntimeControl.Connection, now: Date = Date()) -> (lower: Double, upper: Double) {
        let span = end.timeIntervalSince(start)
        let from = connection.startedAt.timeIntervalSince(start) / span
        let to = (connection.endedAt ?? max(now, end)).timeIntervalSince(start) / span
        let lower = min(max(0, from), 1)
        let upper = min(max(lower, to), 1)
        return (lower, max(upper, min(1, lower + 0.01)))
    }
}

// MARK: - Inspector (L22-L25)

/// Why a connection took the route it did: the rule that matched and the policy groups down to the node. The engine
/// does not report the rules that did not match, so there are no lines for them.
public struct RouteDecision: Equatable {
    public enum Reason: Equatable {
        /// A `url-test` group picked the node; carries the node's last measured delay.
        case byLatency(UInt32?)
        /// A `select` group: the node was chosen by hand.
        case selected
        /// A `fallback` group: the first node that is reachable.
        case fallback
    }

    public let rule: String
    /// The rule's place in the rule list, counted from 1; nil for the final rule and for modes.
    public let position: Int?
    public let isFinal: Bool
    /// The name of the rule set the rule reads, for `RULE-SET` rules.
    public let ruleSet: String?
    /// The policy groups passed through, outermost first.
    public let groups: [String]
    public let outbound: String
    public let reason: Reason?
    /// The engine's own account of the decision, when `route_trace` was on as the connection opened: the rules tried
    /// without a match, the group choices with their reasons.
    public let trace: ConnectionDetails.RouteTrace?

    public init(
        for connection: RuntimeControl.Connection,
        hits: RuntimeControl.RuleHits? = nil,
        groups: [RuntimeControl.Groups.Group] = []
    ) {
        rule = connection.rule
        isFinal = connection.rule == "FINAL"
        trace = connection.routeTrace
        if !isFinal, let index = connection.routeTrace?.matched?.index {
            position = index + 1
        } else if !isFinal, let index = hits?.rules.firstIndex(where: { $0.rule == connection.rule }) {
            position = index + 1
        } else {
            position = nil
        }
        let parts = connection.rule.split(separator: ",", maxSplits: 1).map(String.init)
        ruleSet = parts.count == 2 && parts[0] == "RULE-SET"
            ? parts[1].split(separator: ",").first.map(String.init)
            : nil
        outbound = connection.outbound
        let passed = connection.chain.last == connection.outbound ? Array(connection.chain.dropLast()) : connection.chain
        self.groups = passed
        if let last = passed.last, let group = groups.first(where: { $0.id == last }) {
            switch group.type {
            case "url-test":
                reason = .byLatency(group.members.first { $0.name == connection.outbound }?.latencyMs)
            case "select":
                reason = .selected
            case "fallback":
                reason = .fallback
            default:
                reason = nil
            }
        } else {
            reason = nil
        }
    }
}

/// A rule line for a connection (E2 copy as rule): the host, or the address of a connection that has no name, sent
/// where the connection went.
public enum RuleSuggestion {
    public static func line(for connection: RuntimeControl.Connection) -> String {
        let policy: String
        switch connection.route {
        case .proxy:
            policy = LocalRules.Policy.proxy.rawValue
        case .direct:
            policy = LocalRules.Policy.direct.rawValue
        case .reject:
            policy = LocalRules.Policy.reject.rawValue
        }
        let host = connection.hostName
        if host.contains(":") {
            return "IP-CIDR6,\(host)/128,\(policy),no-resolve"
        }
        let octets = host.split(separator: ".", omittingEmptySubsequences: false)
        if octets.count == 4, octets.allSatisfy({ UInt8($0) != nil }) {
            return "IP-CIDR,\(host)/32,\(policy),no-resolve"
        }
        return "DOMAIN,\(host),\(policy)"
    }

    /// One line per connection, in order, a rule written once however many connections share it.
    public static func lines(for connections: [RuntimeControl.Connection]) -> String {
        var seen = Set<String>()
        return connections.map(line(for:)).filter { seen.insert($0).inserted }.joined(separator: "\n")
    }
}

/// The applications of the connections, busiest first. Connections without a process do not count; the engine reports
/// none on the macOS and iOS tunnels.
public struct AppTraffic: Equatable, Identifiable, Sendable {
    public let app: AppIdentity
    public let bytes: UInt64
    public let connections: Int

    public init(app: AppIdentity, bytes: UInt64, connections: Int) {
        self.app = app
        self.bytes = bytes
        self.connections = connections
    }

    public var id: String {
        app.name
    }

    public static func summarize(_ connections: [RuntimeControl.Connection]) -> [AppTraffic] {
        var table: [String: (app: AppIdentity, bytes: UInt64, count: Int)] = [:]
        for connection in connections {
            guard let app = connection.app else {
                continue
            }
            let entry = table[app.name] ?? (app, 0, 0)
            table[app.name] = (entry.app, entry.bytes &+ connection.upload &+ connection.download, entry.count + 1)
        }
        return table.values
            .map { AppTraffic(app: $0.app, bytes: $0.bytes, connections: $0.count) }
            .sorted { $0.bytes == $1.bytes ? $0.app.name < $1.app.name : $0.bytes > $1.bytes }
    }
}

/// The devices of the shared network that have connections, with the count of each.
public struct DeviceTraffic: Equatable, Identifiable, Sendable {
    public let name: String
    public let connections: Int

    public init(name: String, connections: Int) {
        self.name = name
        self.connections = connections
    }

    public var id: String {
        name
    }

    public static func summarize(_ connections: [RuntimeControl.Connection]) -> [DeviceTraffic] {
        var counts: [String: Int] = [:]
        for connection in connections {
            if let name = connection.lanDevice {
                counts[name, default: 0] += 1
            }
        }
        return counts
            .map { DeviceTraffic(name: $0.key, connections: $0.value) }
            .sorted { $0.connections == $1.connections ? $0.name < $1.name : $0.connections > $1.connections }
    }
}
