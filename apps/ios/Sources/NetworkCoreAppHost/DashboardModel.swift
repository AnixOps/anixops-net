import Foundation
import Network
import NetworkCoreBridge
import NetworkExtension
import Observation

/// The live data behind the home screen dashboard: speed and its last minute, the busiest hosts, the policy groups,
/// the device's network, the exit address on request, and a short event log. Polls the engine only while the
/// tunnel is connected and the home screen is showing.
@MainActor
@Observable
final class DashboardModel {
    enum ExitLookup: Equatable {
        case idle
        case loading
        case done(ExitAddress)
        case failed
    }

    /// The device's current path, as the network card shows it.
    struct NetworkState: Equatable {
        enum Interface: Equatable {
            case wifi
            case cellular
            case wired
            case other
            case none
        }

        var interface: Interface = .other
        var isConstrained = false
        var isExpensive = false
        /// Interface switches seen since the app started.
        var switches = 0

        /// The network type as the panel failure report names it.
        var reportName: String {
            switch interface {
            case .wifi:
                return "wifi"
            case .cellular:
                return "cellular"
            case .wired:
                return "ethernet"
            case .other, .none:
                return "other"
            }
        }
    }

    private(set) var traffic: RuntimeControl.Traffic?
    /// Tunnel speed for the throughput chart's three windows (1 minute, 10 minutes, 1 hour).
    private(set) var throughput = ThroughputHistory()
    private(set) var topHosts: [HostTraffic] = []
    /// The active connections by route and their busiest sites.
    private(set) var routes = RouteBreakdown()
    /// The applications with the most traffic among the open and recent connections; empty where the engine reports
    /// no process (the macOS and iOS tunnels).
    private(set) var topApps: [AppTraffic] = []
    /// The latest `path_latency` probe of the gateway and the DNS servers; nil until the engine answers one.
    private(set) var pathProbe: PathLatency?
    /// The rules with the most hits since the rules were loaded; nil until read.
    private(set) var ruleHits: RuleHitSummary?
    /// The hourly statistics of the last seven days, for the traffic ribbon and the destinations; the app's cached
    /// copy until the tunnel answers.
    private(set) var stats: TrafficStats?
    private(set) var groups: [RuntimeControl.Groups.Group] = []
    private(set) var network = NetworkState()
    private(set) var exitLookup = ExitLookup.idle
    private(set) var events: DashboardEventLog
    /// The last connection's totals and busiest hosts, shown while the tunnel is off.
    private(set) var lastSession: LastSessionSummary?
    /// The newest connections, open or closed, for the 最近连接 list (清单 H10).
    private(set) var recent: [RuntimeControl.Connection] = []
    /// The delay of each fixed site through the node in use, by `DelaySite.id` (清单 H8); a site not tested yet has no
    /// entry.
    private(set) var siteDelays: [String: NodeLatency] = [:]
    /// Whether the site delays are being measured, so 重新测试 waits.
    private(set) var testingSites = false
    /// The delay of a site reached around the proxy, for comparison with the proxied ones (清单 H9); nil until measured.
    private(set) var directDelay: NodeLatency?

    /// A site whose delay through the node in use is shown (清单 H8): the ones of the 1.0.4 delay panel, timed over plain
    /// HTTP like the node delay test.
    struct DelaySite: Identifiable, Equatable {
        let id: String
        let url: String
    }

    static let delaySites = [
        DelaySite(id: "gstatic", url: "http://www.gstatic.com/generate_204"),
        DelaySite(id: "Google", url: "http://www.google.com/generate_204"),
        DelaySite(id: "YouTube", url: "http://www.youtube.com/generate_204"),
        DelaySite(id: "Cloudflare", url: "http://cp.cloudflare.com/generate_204"),
    ]

    /// Lines the 最近连接 list keeps.
    static let recentCount = 8

    /// The highest upload and download rate seen since the tunnel came up, from the windows of the speed history:
    /// the one-second readings of the last minute and the averages of the longer windows, whichever is higher
    /// (清单 H6). Nil before the first reading.
    var peakRate: (upload: UInt64, download: UInt64)? {
        let peaks = ThroughputWindow.allCases.map { throughput.peak($0) }
        let upload = peaks.map(\.upload).max() ?? 0
        let download = peaks.map(\.download).max() ?? 0
        return upload == 0 && download == 0 ? nil : (upload, download)
    }

    private static let eventsKey = "dashboard-events"
    private static let lastSessionKey = "dashboard-last-session"
    /// Seconds between two readings of live values (live-data L13: at most once a second, never faster).
    static let throughputRefreshSeconds = 1
    /// How often, in one-second ticks, the poll also refreshes the cached seven-day statistics.
    private static let statsTicks = 15
    /// How often, in one-second ticks, the poll reads the nodes' dial health.
    private static let healthTicks = 30
    /// The gateway and DNS probe runs every fifth second; the engine answers from its cache within two.
    private static let probeTicks = 5
    /// How often, in one-second ticks, the poll reads the rule hit counts.
    private static let ruleHitTicks = 5
    @ObservationIgnored private var monitor: NWPathMonitor?
    /// Views showing this model through `observe(_:)`; the one shared poll runs while there is at least one.
    @ObservationIgnored private var viewers = 0
    @ObservationIgnored private var sampler: Task<Void, Never>?

    init() {
        let saved = UserDefaults.standard.data(forKey: Self.eventsKey)
        events = saved.flatMap { try? JSONDecoder().decode(DashboardEventLog.self, from: $0) } ?? DashboardEventLog()
        let last = UserDefaults.standard.data(forKey: Self.lastSessionKey)
        lastSession = last.flatMap { try? JSONDecoder().decode(LastSessionSummary.self, from: $0) }
        stats = TrafficStatsCache.load()
    }

    /// Shows this model in one more view until the calling task is cancelled. However many views (the Mac's main
    /// window and its dashboard window) observe it, one poll reads the engine: the first view starts it and the
    /// last one to go stops it. While the tunnel is down the poll waits for it to connect again.
    func observe(_ tunnel: TunnelController) async {
        viewers += 1
        if sampler == nil {
            sampler = Task { [weak self] in
                while !Task.isCancelled {
                    guard let self else {
                        return
                    }
                    await self.poll(tunnel)
                    try? await Task.sleep(for: .seconds(Self.throughputRefreshSeconds))
                }
            }
        }
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(3600))
        }
        viewers -= 1
        if viewers == 0 {
            sampler?.cancel()
            sampler = nil
        }
    }

    /// Polls the engine once a second for speed, every third second for connections and groups, and every
    /// fifteenth for the seven-day statistics, until the task is cancelled or the tunnel leaves the connected
    /// state. When the tunnel goes down the session's totals and busiest hosts stay on as `lastSession`.
    func poll(_ tunnel: TunnelController) async {
        var tick = 0
        var startedAt: Date?
        while !Task.isCancelled, tunnel.connection == .connected {
            startedAt = tunnel.connectedSince ?? startedAt
            if let data = await tunnel.control(.traffic), let next = RuntimeControl.decodeTraffic(data) {
                traffic = next
                throughput.append(upload: next.uploadRate, download: next.downloadRate)
            }
            if tick % 3 == 0 {
                if let list = RuntimeControl.decode(RuntimeControl.Connections.self, from: await tunnel.liveControl(.connections)) {
                    topHosts = HostTraffic.top(list)
                    routes = RouteBreakdown.make(list)
                    topApps = Array(AppTraffic.summarize(list.active + list.closed).filter { $0.bytes > 0 }.prefix(5))
                    recent = Array((list.active + list.closed).sorted { $0.startedAt > $1.startedAt }.prefix(Self.recentCount))
                    tunnel.remember(list)
                }
                if let answer = RuntimeControl.decode(RuntimeControl.Groups.self, from: await tunnel.control(.groups)) {
                    groups = answer.groups
                }
            }
            if tick % Self.probeTicks == 0 {
                pathProbe = RuntimeControl.decode(PathLatency.self, from: await tunnel.control(.pathLatency(timeoutMs: nil)))
                    ?? pathProbe
            }
            if tick % Self.healthTicks == 0 {
                // Nodes that stopped after repeated rejections, and the hourly failure report.
                await tunnel.checkOutboundHealth(network: network.reportName)
            }
            if tick % Self.ruleHitTicks == 0 {
                ruleHits = RuntimeControl.decode(RuntimeControl.RuleHits.self, from: await tunnel.control(.ruleHits))
                    .map { RuleHitSummary.make($0) } ?? ruleHits
            }
            if tick % Self.statsTicks == 0 {
                // Keeps the statistics page's copy fresh, so it has something to show once the tunnel is off.
                if let fresh = await tunnel.trafficStats() {
                    stats = fresh
                }
            }
            tick += 1
            try? await Task.sleep(for: .seconds(Self.throughputRefreshSeconds))
        }
        if tunnel.connection != .connected {
            if let ended = LastSessionSummary.ended(traffic: traffic, topHosts: topHosts, startedAt: startedAt) {
                lastSession = ended
                if let data = try? JSONEncoder().encode(ended) {
                    UserDefaults.standard.set(data, forKey: Self.lastSessionKey)
                }
            }
            traffic = nil
            throughput.reset()
            topHosts = []
            routes = RouteBreakdown()
            topApps = []
            recent = []
            siteDelays = [:]
            pathProbe = nil
            ruleHits = nil
            groups = []
        }
    }

    func startNetworkMonitor() {
        guard monitor == nil else {
            return
        }
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let interface: NetworkState.Interface
            if path.status != .satisfied {
                interface = .none
            } else if path.usesInterfaceType(.wifi) {
                interface = .wifi
            } else if path.usesInterfaceType(.cellular) {
                interface = .cellular
            } else if path.usesInterfaceType(.wiredEthernet) {
                interface = .wired
            } else {
                interface = .other
            }
            let constrained = path.isConstrained
            let expensive = path.isExpensive
            Task { @MainActor in
                self?.updateNetwork(interface, constrained: constrained, expensive: expensive)
            }
        }
        monitor.start(queue: DispatchQueue(label: "net.anixops.dashboard.path"))
        self.monitor = monitor
    }

    private func updateNetwork(_ interface: NetworkState.Interface, constrained: Bool, expensive: Bool) {
        var next = network
        // Our own tunnel shows up as `.other`; it is not a switch of the physical network.
        let physical = interface != .other
        if physical, next.interface != interface, next.interface != .other {
            next.switches += 1
            record(.network, String(localized: "网络切换到\(Self.name(of: interface))"))
        }
        if physical || next.interface == .other {
            next.interface = interface
        }
        next.isConstrained = constrained
        next.isExpensive = expensive
        network = next
    }

    static func name(of interface: NetworkState.Interface) -> String {
        switch interface {
        case .wifi:
            return "Wi-Fi"
        case .cellular:
            return String(localized: "蜂窝网络")
        case .wired:
            return String(localized: "有线网络")
        case .other:
            return String(localized: "已联网")
        case .none:
            return String(localized: "无网络")
        }
    }

    /// Looks up the public address once, on request. The request follows the tunnel's current mode and rules, so
    /// it shows the address sites see for this kind of traffic.
    func lookUpExitAddress() async {
        guard exitLookup != .loading else {
            return
        }
        exitLookup = .loading
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 8
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        let session = URLSession(configuration: configuration)
        defer {
            session.finishTasksAndInvalidate()
        }
        guard let url = URL(string: "https://www.cloudflare.com/cdn-cgi/trace") else {
            exitLookup = .failed
            return
        }
        do {
            let (data, response) = try await session.data(from: url)
            guard (response as? HTTPURLResponse)?.statusCode == 200,
                  let address = ExitAddress.parseTrace(String(decoding: data, as: UTF8.self))
            else {
                exitLookup = .failed
                return
            }
            exitLookup = .done(address)
        } catch {
            exitLookup = .failed
        }
    }

    /// Times each fixed site through the node in use, one after the other, each answer shown as it comes (清单 H8). A
    /// second call while one runs does nothing; without a node in use no site is timed.
    func testSiteDelays(_ tunnel: TunnelController) async {
        guard !testingSites, tunnel.isConnected else {
            return
        }
        testingSites = true
        siteDelays = [:]
        for site in Self.delaySites {
            guard let result = await tunnel.siteDelay(site.url) else {
                break
            }
            siteDelays[site.id] = result
        }
        testingSites = false
    }

    /// Times a site around the proxy, from the app's own engine (清单 H9); the answer stays until the next call.
    /// Only while the tunnel is off: once it is up, the app's own traffic goes through the tunnel (and Fake-IP DNS
    /// answers with the engine), so a value measured here would not be the direct path.
    func probeDirect(tunnelConnected: Bool) async {
        guard !tunnelConnected else {
            return
        }
        guard let site = Self.delaySites.first else {
            return
        }
        directDelay = await NodeDelayFFI.measureOffPool(
            outbound: NodeDelayFFI.directOutbound,
            profileID: NodeSecretStore.tunnelProfileAccount,
            url: site.url
        )
    }

    /// The tunnel's status changed: log connects and drops, and forget the exit address of the old route.
    func tunnelChanged(from previous: NEVPNStatus, to status: NEVPNStatus, node: String?) {
        if status == .connected, previous != .connected {
            let text = node.map { String(localized: "已连接 · \($0)") } ?? String(localized: "已连接")
            record(.connected, text)
            exitLookup = .idle
        } else if status == .disconnected, previous == .connected || previous == .reasserting || previous == .disconnecting {
            record(.disconnected, String(localized: "已断开"))
            exitLookup = .idle
        } else if status == .reasserting {
            record(.network, String(localized: "网络变化，正在恢复隧道"))
        }
    }

    func messageShown(_ message: String?) {
        if let message, !message.isEmpty {
            record(.error, message)
        }
    }

    func clearEvents() {
        events.clear()
        save()
    }

    private func record(_ kind: DashboardEventLog.Kind, _ text: String) {
        // The demo (screenshots, UI tests) runs on its fixed clock: an event stamped with the wall clock would put
        // the minute the picture was taken into it, and no two runs would match.
        #if DEBUG
        events.record(kind, text, at: TunnelController.isDemo ? TunnelController.demoClock : Date())
        #else
        events.record(kind, text)
        #endif
        save()
    }

    private func save() {
        if let data = try? JSONEncoder().encode(events) {
            UserDefaults.standard.set(data, forKey: Self.eventsKey)
        }
    }
}

#if DEBUG
/// Demo data for screenshots (`TunnelController.loadDemo()`): a minute of traffic, the busiest hosts and three
/// policy groups, as the engine would answer.
extension DashboardModel {
    /// The last session of the "disconnected with a saved last session" demo (`-AnixOpsDemoSession last-session`):
    /// fixed totals and hosts, ending at the demo's fixed clock after 4521 s (the connected demo's duration), kept
    /// in memory only. The live values stay empty, as after a real disconnect.
    func loadDemoLastSession() {
        let end = TunnelController.demoClock
        lastSession = LastSessionSummary(
            upload: 86_400_000,
            download: 1_932_000_000,
            startedAt: end.addingTimeInterval(-Double(ConnectElapsed.demoSeconds)),
            endedAt: end,
            topHosts: [
                HostTraffic(host: "youtube.com", bytes: 1_240_000_000, connections: 9, outbound: "香港 01"),
                HostTraffic(host: "github.com", bytes: 312_000_000, connections: 6, outbound: "日本 01"),
                HostTraffic(host: "icloud.com", bytes: 148_000_000, connections: 4, outbound: "DIRECT"),
                HostTraffic(host: "openai.com", bytes: 96_000_000, connections: 5, outbound: "美国 01"),
                HostTraffic(host: "telegram.org", bytes: 41_000_000, connections: 3, outbound: "新加坡 01"),
            ]
        )
    }

    func loadDemo() {
        traffic = RuntimeControl.Traffic(
            uploadTotal: 86_400_000,
            downloadTotal: 1_932_000_000,
            uploadRate: 184_000,
            downloadRate: 3_870_000,
            active: 27
        )
        throughput.reset()
        // An hour of one-second readings, ending at the demo's fixed clock.
        let end = TunnelController.demoClock
        for step in 0..<3_600 {
            let wave = sin(Double(step) / 5) + sin(Double(step) / 2.3) * 0.5
            let download = 2_600_000 + wave * 1_300_000
            let upload = 150_000 + sin(Double(step) / 3.1) * 90_000
            throughput.append(
                upload: UInt64(max(20_000, upload)),
                download: UInt64(max(200_000, download)),
                at: end.addingTimeInterval(Double(step - 3_599))
            )
        }
        topHosts = [
            HostTraffic(host: "youtube.com", bytes: 1_240_000_000, connections: 9, outbound: "香港 01"),
            HostTraffic(host: "github.com", bytes: 312_000_000, connections: 6, outbound: "日本 01"),
            HostTraffic(host: "icloud.com", bytes: 148_000_000, connections: 4, outbound: "DIRECT"),
            HostTraffic(host: "openai.com", bytes: 96_000_000, connections: 5, outbound: "美国 01"),
            HostTraffic(host: "telegram.org", bytes: 41_000_000, connections: 3, outbound: "新加坡 01"),
        ]
        pathProbe = RuntimeControl.decode(PathLatency.self, from: Data("""
        {"measured_at_ms":1,"gateway":{"address":"192.168.1.1","ms":2},
        "dns":[{"server":"223.5.5.5","ms":14},{"server":"https://dns.example/dns-query","error":"timeout"}]}
        """.utf8))
        siteDelays = [
            "gstatic": .millis(42),
            "Google": .millis(48),
            "YouTube": .millis(61),
            "Cloudflare": .millis(39),
        ]
        directDelay = .millis(12)
        let nowMs = Int(TunnelController.demoClock.timeIntervalSince1970 * 1000)
        let demoConnections = """
        [{"id":1,"network":"tcp","host":"youtube.com","destination":"142.250.0.1:443","rule":"DOMAIN-SUFFIX,youtube.com","chain":["Proxy","香港 01"],"outbound":"香港 01","started_at_ms":\(nowMs - 4_000),"upload":1200,"download":820000},
        {"id":2,"network":"tcp","host":"github.com","destination":"140.82.0.1:443","rule":"DOMAIN-SUFFIX,github.com","chain":["Proxy","日本 01"],"outbound":"日本 01","started_at_ms":\(nowMs - 9_000),"upload":5400,"download":93000},
        {"id":3,"network":"tcp","host":"icloud.com","destination":"17.0.0.1:443","rule":"DOMAIN-SUFFIX,icloud.com","chain":["DIRECT"],"outbound":"DIRECT","started_at_ms":\(nowMs - 15_000),"ended_at_ms":\(nowMs - 6_000),"upload":900,"download":14000}]
        """
        recent = (try? JSONDecoder().decode([RuntimeControl.Connection].self, from: Data(demoConnections.utf8))) ?? []
        // Only the Mac attributes connections to apps (through the system proxy); the iOS tunnel never can
        // (X-ios-no-app-attribution), so the demo shows no apps there either.
        #if os(macOS)
        topApps = [
            AppTraffic(app: AppIdentity(processPath: "/Applications/Browser.app/Contents/MacOS/Browser")!, bytes: 1_240_000_000, connections: 9),
            AppTraffic(app: AppIdentity(processPath: "/Applications/Player.app/Contents/MacOS/Player")!, bytes: 412_000_000, connections: 3),
            AppTraffic(app: AppIdentity(processPath: "/Applications/Editor.app/Contents/MacOS/Editor")!, bytes: 96_000_000, connections: 4),
        ]
        #endif
        let answer = """
        {"groups":[
        {"id":"节点选择","type":"select","now":"香港 01","members":[{"name":"香港 01","latency_ms":38},{"name":"日本 01","latency_ms":72},{"name":"新加坡 01","latency_ms":86}]},
        {"id":"自动选择","type":"url-test","now":"香港 02","members":[{"name":"香港 02","latency_ms":45},{"name":"香港 01","latency_ms":38}]},
        {"id":"流媒体","type":"select","now":"美国 01","members":[{"name":"美国 01","latency_ms":164},{"name":"德国 01","latency_ms":213}]}
        ]}
        """
        groups = RuntimeControl.decode(RuntimeControl.Groups.self, from: Data(answer.utf8))?.groups ?? []
        var demoRoutes = RouteBreakdown()
        demoRoutes.proxy = 17
        demoRoutes.direct = 8
        demoRoutes.rejected = 2
        #if os(macOS)
        demoRoutes.topApps = [
            RouteBreakdown.Site(host: "Browser", connections: 9, bytes: 1_240_000_000),
            RouteBreakdown.Site(host: "Player", connections: 6, bytes: 412_000_000),
            RouteBreakdown.Site(host: "Editor", connections: 4, bytes: 96_000_000),
        ]
        #endif
        demoRoutes.topSites = [
            RouteBreakdown.Site(host: "youtube.com", connections: 9, bytes: 1_240_000_000),
            RouteBreakdown.Site(host: "github.com", connections: 6, bytes: 312_000_000),
            RouteBreakdown.Site(host: "icloud.com", connections: 4, bytes: 148_000_000),
        ]
        routes = demoRoutes
        let hits = """
        {"generation":1,"rules":[
        {"rule":"DOMAIN-SUFFIX,youtube.com","target":"Proxy","hits":412,"last_hit_at_ms":1},
        {"rule":"RULE-SET,streaming","target":"Proxy","hits":268,"last_hit_at_ms":1},
        {"rule":"DOMAIN-SUFFIX,github.com","target":"Proxy","hits":171,"last_hit_at_ms":1},
        {"rule":"GEOIP,CN","target":"DIRECT","hits":155,"last_hit_at_ms":1},
        {"rule":"DOMAIN-SUFFIX,icloud.com","target":"DIRECT","hits":94,"last_hit_at_ms":1},
        {"rule":"RULE-SET,ads","target":"REJECT","hits":31,"last_hit_at_ms":1}],
        "final":{"rule":"FINAL","target":"Proxy","hits":209,"last_hit_at_ms":1}}
        """
        ruleHits = RuntimeControl.decode(RuntimeControl.RuleHits.self, from: Data(hits.utf8)).map { RuleHitSummary.make($0) }
        var demoStats = TrafficStats()
        let clock = TunnelController.demoClock
        let midnight = Calendar.current.startOfDay(for: clock)
        for day in 0..<7 {
            for hour in 0..<24 {
                let offset = hour + (day - 6) * 24
                guard let at = Calendar.current.date(byAdding: .hour, value: offset, to: midnight), at <= clock else {
                    continue
                }
                let load = 40_000_000 + Double((hour * 37 + day * 11) % 24) * 22_000_000
                let direct = hour % 5 == 0
                demoStats.add(
                    host: "demo.example",
                    policy: direct ? "DIRECT" : "Proxy",
                    upload: UInt64(load / 20),
                    download: UInt64(load),
                    direct: direct,
                    at: at
                )
            }
        }
        stats = demoStats
        if events.events.isEmpty {
            events.record(.connected, String(localized: "已连接"), at: clock.addingTimeInterval(-3_000))
            events.record(.network, String(localized: "网络变化，正在恢复隧道"), at: clock.addingTimeInterval(-1_200))
        }
    }
}
#endif
