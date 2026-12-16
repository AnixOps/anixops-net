import Foundation
import NetworkCoreBridge
import NetworkExtension
import Observation
#if os(iOS)
import BackgroundTasks
import WidgetKit
#elseif os(macOS)
import AppKit
#endif

#if DEBUG
/// Demo data for screenshots: a debug build launched with `-AnixOpsDemo YES` shows a connected client with a
/// made-up subscription instead of reading the VPN configuration and the Keychain. Nothing is saved and no
/// tunnel starts, so it runs unsigned on a CI machine.
extension TunnelController {
    nonisolated static var isDemo: Bool {
        UserDefaults.standard.bool(forKey: "AnixOpsDemo")
    }

    /// The time of day the demo's requests end at, today: CI compares screenshots pixel by pixel, so what a
    /// picture shows must not depend on when it was taken (.github/scripts/mac-screenshot-compare.sh).
    nonisolated static var demoClock: Date {
        // A fixed day and a fixed local time of day, whatever the time zone of the machine: the picture shows 12:36.
        Calendar.current.date(from: DateComponents(year: 2026, month: 1, day: 15, hour: 12, minute: 36)) ?? Date()
    }

    /// When the demo subscription expires: a fixed day, for the same reason.
    static let demoExpiry = Date(timeIntervalSince1970: 1_796_731_200)

    /// `-AnixOpsDemoVariant unconfigured`: nothing is configured (no subscription, no node, disconnected), so the
    /// overview shows its empty state (screenshot `home-empty-*`, UI test audit "proxy home empty").
    static var demoIsUnconfigured: Bool {
        UserDefaults.standard.string(forKey: "AnixOpsDemoVariant") == "unconfigured"
    }

    func loadDemo() {
        if Self.demoIsUnconfigured {
            connection = .disconnected
            vpnConnection = .disconnected
            let demoMode = UserDefaults.standard.string(forKey: "AnixOpsMode") ?? ""
            appMode = AppMode(rawValue: demoMode) ?? .proxy
            subscriptionsRead = true
            loaded = true
            return
        }
        let credentials = "YWVzLTI1Ni1nY206ZGVtby1wYXNzd29yZA"
        let names = [("hk1", "香港 01"), ("hk2", "香港 02"), ("jp1", "日本 01"), ("sg1", "新加坡 01"), ("us1", "美国 01"), ("de1", "德国 01")]
        let links = names.map { host, name in
            "ss://\(credentials)@\(host).example.com:8388#\(name.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? host)"
        }
        let delays = [38, 45, 72, 86, 164, 213]
        if let data = try? NativeNodeImporterFFI.importNodes(links.joined(separator: "\n")),
           let report = try? NativeImportReport.decoded(from: data) {
            var demoLibrary = NodeLibrary(
                report: report,
                subscriptionURL: "https://example.com/subscription",
                keeping: nil,
                at: Self.demoClock.addingTimeInterval(-2 * 3600)
            )
            // The pages of 代理 › 策略组 and 规则 show a subscription that has rules (`-AnixOpsSubpage`); the other
            // pictures keep the plain node list. The rules are not followed (`followsRules` stays off).
            if Self.demoShowsRules, let routing = Self.demoRouting(nodeIDs: report.nodes.map(\.id)) {
                demoLibrary.routing = routing
                localRules = LocalRules(rules: [
                    .init(kind: "DOMAIN-SUFFIX", value: "intranet.example.com", policy: .direct),
                    .init(kind: "DOMAIN-KEYWORD", value: "tracker", policy: .reject),
                    .init(kind: "IP-CIDR", value: "203.0.113.0/24", policy: .proxy, noResolve: true),
                ], dataSources: [
                    .init(name: "geoip-us", url: "https://example.com/us.txt"),
                ], devices: ["192.168.1.30": "Apple TV"])
            }
            let group = SubscriptionGroup(
                name: "AnixOps",
                library: demoLibrary,
                userInfo: SubscriptionUserInfo(
                    upload: 6_400_000_000,
                    download: 61_800_000_000,
                    total: 200_000_000_000,
                    expire: Self.demoExpiry
                )
            )
            subscriptions = SubscriptionGroups(groups: [group], activeID: group.id)
            library = subscriptions.activeLibrary()
            nodeName = group.library.selected?.name
            for (index, node) in group.library.nodes.enumerated() {
                latencies[Self.latencyKey(group: group.id, node: node.id)] = .millis(delays[index % delays.count])
            }
        }
        // The request inspector remembers its tab, part and body view between launches; the demo starts from the
        // defaults, so a walk or a picture does not depend on what the one before it left.
        for key in ["capture.inspector.tab", "capture.inspector.part", "capture.inspector.body"] {
            UserDefaults.standard.removeObject(forKey: key)
        }
        // The DNS page shows made-up servers and hosts, so its lists are not empty in the screenshot.
        if UserDefaults.standard.string(forKey: "AnixOpsSubpage") == "dns" {
            dns = DnsSettings(
                servers: [
                    DnsSettings.Server(name: "cloudflare", url: "https://1.1.1.1/dns-query", serverName: "cloudflare-dns.com"),
                    DnsSettings.Server(name: "alidns", url: "https://223.5.5.5/dns-query", serverName: "dns.alidns.com", via: .direct),
                    DnsSettings.Server(name: "system", url: DnsSettings.systemURL, via: .direct),
                ],
                defaultServers: ["cloudflare"],
                fallbackServer: "system",
                hosts: ["nas.lan": ["192.168.1.20"], "*.example.lan": ["192.168.1.30"]]
            )
        }
        // The made-up subscription has no rules (except for the pages that show them), so the mode switch offers
        // global and direct.
        mode = Self.demoShowsRules ? .rule : .global
        // `-AnixOpsDemoSession last-session`: the tunnel is off and the activity page shows the saved last session
        // (DashboardModel.loadDemoLastSession); the kept connection list stays, so the host rows are enabled.
        let variant = UserDefaults.standard.string(forKey: "AnixOpsDemoVariant")
        let connected = !Self.demoLastSession && variant != "mesh-sync-failed"
        connection = connected ? .connected : .disconnected
        vpnConnection = connected ? .connected : .disconnected
        connectedSince = connected ? Self.demoClock.addingTimeInterval(-4521) : nil
        lastConnections = Self.demoConnections()
        runtimeStatus = connected ? Self.demoRuntimeStatus : nil
        diagnostics = connected ? Self.demoDiagnostics() : diagnostics
        // Screenshots of debug mode pass `-AnixOpsMode debug`; `choose` shows the first-launch mode choice.
        let demoMode = UserDefaults.standard.string(forKey: "AnixOpsMode") ?? ""
        appMode = demoMode == "choose" ? nil : AppMode(rawValue: demoMode) ?? .proxy
        // The UI tests pass `-AnixOpsNotice <text>` to check that a failure shows on every page.
        if let text = UserDefaults.standard.string(forKey: "AnixOpsNotice"), !text.isEmpty {
            message = text
        } else if variant == "mesh-sync-failed" || variant == "mesh-write-failed" {
            notice = .meshSyncFailure(beforeStart: !connected)
        }
        // Made-up Map Local and Map Remote entries for the extensions page (ASCII, so the pictures do not depend on
        // the language).
        var demoMappings = DebugMappings()
        demoMappings.entries = [
            .init(
                id: UUID(uuidString: "00000000-0000-0000-0000-0000000000A1") ?? UUID(), name: "Mock profile",
                kind: .local, match: .url, pattern: "https://api.example.com/v1/profile", status: 200,
                headers: [.init(name: "Content-Type", value: "application/json")], body: Data("{\"ok\":true}".utf8)
            ),
            .init(
                id: UUID(uuidString: "00000000-0000-0000-0000-0000000000A2") ?? UUID(), name: "Staging API",
                kind: .remote, match: .prefix, pattern: "https://api.example.com/v2/", target: "https://staging.example.com/v2/"
            ),
            .init(
                id: UUID(uuidString: "00000000-0000-0000-0000-0000000000A3") ?? UUID(), name: "Old CDN", enabled: false,
                kind: .remote, match: .regex, pattern: "^https://cdn\\.example\\.com/(.*)$", target: "https://cdn2.example.com/$1"
            ),
        ]
        debugMappings = demoMappings
        // The made-up groups stand for the saved ones: the demo's changes are stored as before.
        subscriptionsRead = true
        loaded = true
    }

    /// Whether the demo is disconnected with a saved last session (`-AnixOpsDemoSession last-session`).
    nonisolated static var demoLastSession: Bool {
        UserDefaults.standard.string(forKey: "AnixOpsDemoSession") == "last-session"
    }

    /// Whether the demo's subscription has rules and policy groups: the pages that show them are opened with
    /// `-AnixOpsSubpage groups|mine|sets|dns|tools`.
    static var demoShowsRules: Bool {
        ["groups", "mine", "sets", "dns", "tools"].contains(UserDefaults.standard.string(forKey: "AnixOpsSubpage") ?? "")
    }

    /// Made-up rules and policy groups over the demo's nodes, as the importer would write them.
    static func demoRouting(nodeIDs: [String]) -> NativeImportReport.Routing? {
        func list(_ items: [String]) -> String {
            "[" + items.map { "\"\($0)\"" }.joined(separator: ",") + "]"
        }
        let first = nodeIDs.first ?? "DIRECT"
        let json = """
        {"rules":["DOMAIN-SUFFIX,video.example.com,Streaming","DOMAIN-SUFFIX,github.com,Proxy",\
        "RULE-SET,ads,REJECT","GEOIP,CN,DIRECT","FINAL,Proxy"],\
        "groups":[\
        {"id":"Proxy","type":"select","members":\(list(["Auto", "Streaming"] + nodeIDs + ["DIRECT"])),"default":"Auto"},\
        {"id":"Auto","type":"url-test","members":\(list(nodeIDs)),"url":"http://www.gstatic.com/generate_204","interval_secs":300,"tolerance_ms":50},\
        {"id":"Streaming","type":"select","members":\(list(Array(nodeIDs.prefix(3)))),"default":"\(first)"},\
        {"id":"Failover","type":"fallback","members":\(list(Array(nodeIDs.suffix(3)))),"url":"http://www.gstatic.com/generate_204","interval_secs":600}\
        ],\
        "rule_sets":{"ads":{"url":"https://example.com/ads.list"}}}
        """
        return try? JSONDecoder().decode(NativeImportReport.Routing.self, from: Data(json.utf8))
    }

    /// A running engine's sanitized status (`engine-embedded` `RuntimeStatus`), so the demo's diagnostics agree with
    /// its "connected" state.
    static let demoRuntimeStatus = #"{"abi_version":1,"schema_version":1,"profile_id":"demo","outbound":"shadowsocks","state":"running","last_error":null,"stats":{"packets_in":48210,"packets_in_dropped":0,"packets_out":51377,"tcp_active":14,"tcp_total":1286,"tcp_rejected":0,"tcp_connect_failed":3,"udp_dropped":0,"udp_flows":212,"udp_failed":0,"dns_queries":904,"dns_failed":2}}"#

    /// The extension's diagnostics for the demo: the status above, memory and a few log lines.
    static func demoDiagnostics() -> TunnelDiagnostics {
        let now = demoClock
        let lines = [
            (4521.0, "startTunnel"),
            (4520.0, "mode global"),
            (4519.0, "startTunnel succeeded"),
            (1803.0, "bound interface en0 (code 0)"),
        ]
        return TunnelDiagnostics(
            runtimeStatus: demoRuntimeStatus,
            memoryFootprintBytes: 18_400_000,
            peakMemoryFootprintBytes: 23_100_000,
            memoryAvailableBytes: 31_600_000,
            uptimeSeconds: 4521,
            handshake: .current,
            events: lines.map { TunnelDiagnosticEvent(time: now.addingTimeInterval(-$0.0), message: $0.1) }
        )
    }

    /// Made-up capture answers for the debug-mode screenshots: capture on, a dozen decrypted requests, each the only
    /// request of its connection. Other commands get no answer.
    static func demoControl(_ command: RuntimeControl) -> Data? {
        guard let request = try? JSONSerialization.jsonObject(with: command.request) as? [String: Any],
              let cmd = request["cmd"] as? String
        else {
            return nil
        }
        if cmd == "mesh_status" {
            return Data(MeshDemo.status.utf8)
        }
        let requests = demoRequests()
        let answer: [String: Any]
        switch cmd {
        case "capture", "set_capture", "clear_capture":
            // Capture is on, and the switch turns it off and on again; clearing empties nothing the demo shows.
            if cmd == "set_capture" {
                demoCaptureOn = (request["enabled"] as? Bool) ?? !demoCaptureOn
            }
            answer = ["enabled": demoCaptureOn, "max_total_bytes": 2_097_152, "used_bytes": 812_000, "connections": requests.count]
        case "capture_requests":
            let since = (request["since_seq"] as? NSNumber)?.intValue ?? 0
            answer = [
                "requests": since == 0 ? requests.map { $0.row } : [],
                "last_seq": requests.count,
                "dropped_before_seq": 0,
            ]
        case "capture_connection":
            let id = (request["id"] as? NSNumber)?.intValue ?? 0
            guard let found = requests.first(where: { ($0.row["connection_id"] as? Int) == id }) else {
                return try? JSONSerialization.data(withJSONObject: ["capture": NSNull()])
            }
            let totals: [String: Any] = ["seen": 2_400, "captured": 2_400, "truncated": false]
            answer = ["capture": [
                "id": id,
                "network": "tcp",
                "decrypted": true,
                "upload": totals,
                "download": totals,
                // One record that looks like a TLS handshake, so the raw data and the 解密此域名 button have a row; and
                // the HTTP/2 frame headers the connection kept.
                "chunks": [[
                    "dir": "up",
                    "at_ms": Int(demoClock.timeIntervalSince1970 * 1000) - 30_000,
                    "data_base64": Data([0x16, 0x03, 0x01, 0x00, 0x05, 0x01, 0x00, 0x00, 0x01, 0x00]).base64EncodedString(),
                ] as [String: Any]],
                "h2_frames": ["seen": 3, "dropped": 0],
                "http": [found.exchange],
            ]]
        case "capture_h2_frames":
            let at = Int(demoClock.timeIntervalSince1970 * 1000) - 30_000
            func frame(_ index: Int, _ link: String, _ dir: String, _ type: String, stream: Int, length: Int) -> [String: Any] {
                ["index": index, "at_ms": at + index * 20, "link": link, "dir": dir, "type": type, "flag_names": [String](), "stream": stream, "length": length]
            }
            answer = ["h2_frames": [
                "seen": 3, "dropped": 0,
                "frames": [
                    frame(0, "app", "up", "SETTINGS", stream: 0, length: 18),
                    frame(1, "app", "up", "HEADERS", stream: 1, length: 64),
                    frame(2, "origin", "down", "DATA", stream: 1, length: 1_840),
                ],
            ] as [String: Any]]
        case "capture_exchange":
            let id = (request["id"] as? NSNumber)?.intValue ?? 0
            if let found = requests.first(where: { ($0.row["connection_id"] as? Int) == id }) {
                answer = ["exchange": found.exchange]
            } else {
                answer = ["exchange": NSNull()]
            }
        case "rule_hits", "clear_rule_hits":
            // Fixed counts, so the rules page settles: without an answer the "规则命中" section shows its spinner
            // for good, and the page never stops changing.
            let cleared = cmd == "clear_rule_hits"
            func hit(_ rule: String, _ target: String, _ hits: Int) -> [String: Any] {
                var item: [String: Any] = ["rule": rule, "target": target, "hits": cleared ? 0 : hits]
                if !cleared, hits > 0 {
                    item["last_hit_at_ms"] = Int(demoClock.timeIntervalSince1970 * 1000) - 4_000
                }
                return item
            }
            answer = [
                "generation": 1,
                "rules": [
                    hit("DOMAIN-SUFFIX,example.com", "Proxy", 128),
                    hit("GEOIP,CN", "DIRECT", 64),
                    hit("DOMAIN-KEYWORD,ads", "REJECT", 0),
                ],
                "final": hit("FINAL", "Proxy", 36),
            ]
        case "test_route":
            // The rule test: a made-up match, so the result row shows (the real engine answers from the loaded rules).
            answer = [
                "mode": "rule",
                "test": [
                    "rule_index": 0,
                    "rule": "DOMAIN-SUFFIX,example.com",
                    "chain": ["Proxy"],
                    "outbound": "香港 01",
                    "needs_address": false,
                ] as [String: Any],
            ]
        case "mitm_hosts", "clear_mitm_hosts":
            // One domain that refused the engine's certificate, as an app that pins its certificate does, so the
            // list of failed decryptions has a row; clearing empties it.
            if cmd == "clear_mitm_hosts" {
                demoMitmCleared = true
            }
            let at = Int(demoClock.timeIntervalSince1970 * 1000) - 5_000
            let failing: [String: Any] = [
                "host": "pinned.example.com", "decrypted": 0, "failed": 3,
                "last_failure": "client_rejected_certificate", "last_failure_at_ms": at,
                "failures": ["client_rejected_certificate": 3],
            ]
            let hosts: [[String: Any]] = demoMitmCleared ? [] : [failing]
            answer = ["enabled": true, "hosts": hosts]
        case "lan_share", "start_lan_share", "stop_lan_share":
            // The phone-capture share, started and stopped as the engine does, so its switch has something to answer.
            if cmd == "start_lan_share" {
                demoLanShare = (running: true, port: (request["port"] as? NSNumber)?.intValue ?? 8899, credentials: request["username"] != nil)
            } else if cmd == "stop_lan_share" {
                demoLanShare.running = false
            }
            var share: [String: Any] = [
                "running": demoLanShare.running,
                "addresses": ["192.168.1.20"],
                "page_host": "anx.setup",
                "https_decryption": false,
                "certificate": false,
                "credentials": demoLanShare.credentials,
                "active": 0,
                "pages": 0,
            ]
            if demoLanShare.running {
                share["port"] = demoLanShare.port
                share["url"] = "http://192.168.1.20:\(demoLanShare.port)/"
            }
            answer = share
        default:
            return nil
        }
        return try? JSONSerialization.data(withJSONObject: answer)
    }

    /// Whether the demo's failed decryptions were cleared.
    private static var demoMitmCleared = false

    /// Whether the demo's capture is on (`set_capture`).
    private static var demoCaptureOn = true

    /// The demo's phone-capture share (`lan_share` and its start and stop commands).
    private static var demoLanShare = (running: false, port: 8899, credentials: true)

    private static func demoRequests() -> [(row: [String: Any], exchange: [String: Any])] {
        let items: [(method: String, url: String, status: Int?, type: String, size: Int, took: Int)] = [
            ("GET", "https://api.example.com/v2/users/me", 200, "application/json", 1_840, 86),
            ("POST", "https://api.example.com/v2/orders", 201, "application/json", 412, 214),
            ("GET", "https://api.example.com/v2/orders?page=2&limit=20", 200, "application/json", 18_320, 142),
            ("GET", "https://cdn.example.com/img/banner@3x.png", 200, "image/png", 284_000, 391),
            ("GET", "https://api.example.com/v2/feature-flags", 304, "", 0, 41),
            ("PUT", "https://api.example.com/v2/users/me/avatar", 413, "application/json", 96, 77),
            ("GET", "https://api.example.com/v2/notifications", 500, "application/json", 128, 1_204),
            ("POST", "https://events.example.com/v1/batch", 204, "", 0, 63),
            ("GET", "https://api.example.com/v2/search?q=coffee", 200, "application/json", 42_600, 288),
            ("OPTIONS", "https://api.example.com/v2/orders", 204, "", 0, 38),
            ("GET", "https://ws.example.com/socket", 101, "", 0, 1_100),
            ("GET", "https://api.example.com/v2/config", 200, "application/json", 3_120, 95),
        ]
        let now = Int(demoClock.timeIntervalSince1970 * 1000)
        return items.enumerated().map { index, item in
            let seq = index + 1
            let started = now - (items.count - index) * 1_700
            let host = URL(string: item.url)?.host ?? ""
            let body = "{\"id\":\"usr_29\",\"name\":\"Demo\",\"plan\":\"pro\"}"
            var row: [String: Any] = [
                "seq": seq,
                "connection_id": seq,
                "index": 0,
                "method": item.method,
                "url": item.url,
                "host": host,
                "http_version": index % 3 == 0 ? "HTTP/1.1" : "HTTP/2",
                "started_at_ms": started,
                "request_size": item.method == "GET" ? 0 : 240,
                "response_size": item.size,
            ]
            var exchange: [String: Any] = [
                "seq": seq,
                "started_at_ms": started,
                "method": item.method,
                "url": item.url,
                "request": [
                    "headers": [[":authority", host], ["user-agent", "DemoApp/4.2 (iPhone; iOS 18.1)"], ["accept", "application/json"], ["authorization", "Bearer eyJhbGciOi…"]],
                    "body": ["size": 0, "truncated": false, "data_base64": ""],
                ],
                "response": [
                    "headers": item.type.isEmpty ? [[String]]() : [["content-type", item.type], ["cache-control", "no-store"]],
                    "body": [
                        "size": item.type == "application/json" ? body.utf8.count : 0,
                        "truncated": false,
                        "data_base64": item.type == "application/json" ? Data(body.utf8).base64EncodedString() : "",
                    ],
                ],
            ]
            if let status = item.status {
                row["status"] = status
                row["ended_at_ms"] = started + item.took
                exchange["status"] = status
                exchange["ended_at_ms"] = started + item.took
            }
            if item.status == 101 {
                // A WebSocket: two messages went by, so the request has its message list.
                let hello = "{\"op\":\"subscribe\",\"topic\":\"orders\"}"
                let reply = "{\"op\":\"subscribed\",\"topic\":\"orders\"}"
                exchange["messages"] = [
                    "seen": 2, "dropped": 0,
                    "kept": [
                        ["index": 0, "at_ms": started + 200, "dir": "up", "kind": "text", "size": hello.utf8.count, "truncated": false, "text": hello],
                        ["index": 1, "at_ms": started + 260, "dir": "down", "kind": "text", "size": reply.utf8.count, "truncated": false, "text": reply],
                    ] as [[String: Any]],
                ] as [String: Any]
            }
            if !item.type.isEmpty {
                row["response_content_type"] = item.type
            }
            return (row, exchange)
        }
    }

    /// A request list as the engine would answer it: some connections still open, some ended, one rejected.
    private static func demoConnections() -> RuntimeControl.Connections? {
        let rows: [(host: String, port: Int, network: String, rule: String, outbound: String, bytes: Int, ended: Bool)] = [
            ("www.youtube.com", 443, "udp", "DOMAIN-SUFFIX,youtube.com", "香港 01", 412_000_000, false),
            ("rr3---sn.googlevideo.com", 443, "udp", "DOMAIN-SUFFIX,googlevideo.com", "香港 01", 828_000_000, false),
            ("github.com", 443, "tcp", "DOMAIN-SUFFIX,github.com", "日本 01", 96_000_000, false),
            ("objects.githubusercontent.com", 443, "tcp", "DOMAIN-SUFFIX,githubusercontent.com", "日本 01", 216_000_000, false),
            ("gateway.icloud.com", 443, "tcp", "DOMAIN-SUFFIX,icloud.com", "DIRECT", 148_000_000, false),
            ("api.openai.com", 443, "tcp", "DOMAIN-SUFFIX,openai.com", "美国 01", 96_000_000, false),
            ("web.telegram.org", 443, "tcp", "DOMAIN-KEYWORD,telegram", "新加坡 01", 41_000_000, false),
            ("www.apple.com", 443, "tcp", "DOMAIN-SUFFIX,apple.com", "DIRECT", 3_200_000, false),
            ("ads.example.net", 443, "tcp", "DOMAIN-SUFFIX,example.net", "REJECT", 0, true),
            ("www.google.com", 443, "tcp", "DOMAIN-SUFFIX,google.com", "香港 01", 1_800_000, true),
            ("api.github.com", 443, "tcp", "DOMAIN-SUFFIX,github.com", "日本 01", 640_000, true),
            ("time.apple.com", 123, "udp", "FINAL", "DIRECT", 96, true),
        ]
        let now = Int(demoClock.timeIntervalSince1970 * 1000)
        let list = rows.enumerated().map { index, row -> [String: Any] in
            var entry: [String: Any] = [
                "id": index + 1,
                "network": row.network,
                "host": row.host,
                "destination": "\(row.host):\(row.port)",
                "rule": row.rule,
                "chain": row.outbound == "DIRECT" || row.outbound == "REJECT" ? [row.outbound] : ["节点选择", row.outbound],
                "outbound": row.outbound,
                "started_at_ms": now - (index + 1) * 47_000,
                "upload": row.bytes / 24,
                "download": row.bytes,
            ]
            if row.ended {
                entry["ended_at_ms"] = now - (index + 1) * 9_000
            }
            if row.outbound == "REJECT" {
                entry["error"] = "rejected"
            }
            // Capture is on in the demo: the first connections have their data kept, so their page offers it.
            if index < 4 {
                entry["captured"] = true
            }
            // The details a desktop engine reports once they are on (kernel connection-details.md).
            let apps = ["Browser", "Player", "Editor"]
            let app = apps[index % apps.count]
            entry["process_path"] = "/Applications/\(app).app/Contents/MacOS/\(app)"
            entry["pid"] = 4_100 + index % apps.count * 37
            entry["source"] = index == 4 ? ["kind": "lan", "address": "192.168.1.23", "device": "living-room-tv"] : ["kind": "local"]
            if index != 6 {
                entry["remote_ip"] = "203.0.113.\(index + 10)"
                entry["remote_geo"] = index.isMultiple(of: 2) ? ["country": "HK", "asn": 64_500] : ["country": "JP"]
            }
            if index == 0 {
                entry["route_trace"] = [
                    "mode": "rule",
                    "checked": [
                        ["index": 0, "rule": "DOMAIN-SUFFIX,ads.example", "result": "no_match"],
                        ["index": 1, "rule": "RULE-SET,ads", "result": "no_match"],
                        ["index": 2, "rule": "IP-CIDR,10.0.0.0/8,no-resolve", "result": "skipped_no_address"],
                    ],
                    "checked_total": 22,
                    "skipped_by_index": 140,
                    "matched": ["index": 3, "rule": row.rule],
                    "groups": [
                        ["group": "节点选择", "kind": "select", "picked": row.outbound, "reason": "selected"],
                    ],
                    "outbound": row.outbound,
                ] as [String: Any]
            }
            return entry
        }
        let answer: [String: Any] = [
            "traffic": ["upload_total": 86_400_000, "download_total": 1_932_000_000, "upload_rate": 184_000, "download_rate": 3_870_000, "active": 8],
            "active": list.filter { $0["ended_at_ms"] == nil },
            "closed": list.filter { $0["ended_at_ms"] != nil },
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: answer) else {
            return nil
        }
        return RuntimeControl.decodeConnections(data)
    }
}
#endif
