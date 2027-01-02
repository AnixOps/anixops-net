import Foundation

/// Requests to the running engine (`networkcore_ios_runtime_control`, feature set 2) and its answers: live traffic
/// and the connection list. The app sends a request as `TunnelAppMessage.control`, the extension hands it to the
/// runtime and returns the runtime's JSON unchanged.
public enum RuntimeControl {
    case traffic
    case connections
    case closeConnection(UInt64)
    case closeAll
    case mode
    /// New connections only; open ones keep their route until `closeAll`.
    case setMode(ProxyMode)
    /// Refuses UDP to port 443 for new flows when on, so apps fall back from QUIC to TCP (`{"block_quic": bool}`).
    case setBlockQuic(Bool)
    case groups
    /// Picks the member of a `select` group.
    case select(group: String, member: String)
    case ruleSets
    /// How often each redirect line matched and failed since the engine started (`RedirectCounts`).
    case redirects
    /// One TCP connect to a redirect's destination (`ProbeAnswer`), through DIRECT or, with `direct` false, the way
    /// an app's connection would go.
    case probeTarget(host: String, port: UInt16, direct: Bool)
    /// Downloads every remote rule set now.
    case updateRuleSets
    /// How often each rule decided a connection since the rules were loaded (`RuleHits`).
    case ruleHits
    /// Sets those counts to zero; answers `RuleHits`.
    case clearRuleHits
    /// Which rule decides a connection to `host` and where it goes, without opening or counting one
    /// (`RouteTestAnswer`). `address` is the IP the domain resolves to, for rules that need it; `process` is the name
    /// of the program making the connection, for `PROCESS-NAME` rules.
    case testRoute(host: String, port: UInt16, udp: Bool, address: String?, process: String? = nil)
    /// Plugin scripts that run outside HTTP flows (`cron`, `network-changed`, `generic`).
    case scripts
    /// What scripts posted since the last call; each notification comes once.
    case scriptNotifications
    /// Runs the `network-changed` scripts; the extension sends it when the device's network changes.
    case networkChanged
    /// Drops the sessions the outbounds keep (shared QUIC connections, idle pools) and, with `closeConnections`, the
    /// open connections, after the network under the tunnel changed or the device woke from a long sleep
    /// (`{"reset": count, "closed": count}`).
    case resetNetwork(closeConnections: Bool)
    /// The physical network under the tunnel, for `subnet` policy groups (`{"changed": bool}`); nil fields stay
    /// unknown. The extension sends it with every path, before `resetNetwork`.
    case setNetwork(NetworkFacts?)
    /// Runs one scheduled script now.
    case runScript(tag: String)
    /// Dial health of the nodes that keep it (`OutboundHealth`).
    case outboundHealth
    /// Turns on the details a connection carries (`ConnectionDetails`): the process, and the rules the decision tried.
    /// Both are off in a new engine and only touch connections opened afterwards. An engine without the command
    /// answers `unsupported`.
    case setConnectionDetails(process: Bool, routeTrace: Bool)
    /// One probe of the gateway and the DNS servers (`PathLatency`); the engine caches the answer for two seconds.
    case pathLatency(timeoutMs: Int?)
    /// Lets a node that stopped after repeated rejections dial again (`{"resumed": bool}`).
    case resumeOutbound(node: String)
    /// The engine's metrics in the Prometheus text format (`{"content_type", "text"}`). `anonymous` replaces
    /// policy group, member and rule set names with their positions, for text that leaves the device.
    case metrics(anonymous: Bool)
    /// Swaps the engine's rule lines in place (`reload_rules`): the whole new list ending with `FINAL`, naming only
    /// the running nodes, groups and rule sets. Open connections keep going; `dryRun` only checks the list.
    case reloadRules([String], dryRun: Bool)
    /// Whether capture (抓包) is on and how much of its memory budget it uses (`PacketCapture.Status`).
    case captureStatus
    /// Turns capture on or off for new connections; what was captured stays until `clearCapture`.
    /// Capture on or off; turning it on also says how much of each direction to keep (`CaptureLimit`).
    case setCapture(Bool, maxConnectionBytes: Int? = nil)
    /// Forgets everything captured.
    case clearCapture
    /// The bytes and decrypted HTTP messages kept of one connection (`{"capture": … | null}`).
    case captureConnection(UInt64)
    /// Everything captured, or one connection, as a pcapng, HAR or zip file (`PacketCapture.ExportAnswer`);
    /// `redact` hides cookies, tokens and passwords.
    case exportCapture(PacketCapture.ExportFormat, id: UInt64?, redact: Bool = true)
    /// One captured request (`exchange` of connection `id`) as cURL, code, Postman, Insomnia or HAR; `redact` hides
    /// cookies, tokens and passwords.
    case exportRequest(PacketCapture.RequestExport, id: UInt64, exchange: Int, redact: Bool)
    /// Where saved sessions go and the key that seals them; set by the extension after the engine starts.
    case setCaptureStorage(dir: String, keyBase64: String, retentionDays: Int)
    /// Seals what is captured now into a session file: a new one, or with `run` this tunnel run's own session
    /// (`PacketCapture.Status.runSession`), replaced each time.
    case saveCapture(name: String?, run: Bool = false)
    /// A saved session sealed again under `keyBase64` (the app's key), or without `session` what is captured now as
    /// this run's session named `name` (`PacketCapture.CopyAnswer`), for the app's capture viewer.
    case copyCapture(session: String?, keyBase64: String, name: String?)
    /// The capture viewer keeps a `copyCapture` file as session `session` (`PacketCapture.SavedAnswer`).
    case importCapture(session: String, dataBase64: String)
    case captureSessions
    /// Replaces what is captured with a saved session (and stops live capture).
    case loadCapture(String)
    case deleteCapture(String)
    /// One row per decrypted HTTP exchange matching `filter` (`CaptureFilter`): ended after `sinceSeq`, or, with
    /// `sinceRev`, every exchange that changed after it, including those still under way.
    case captureRequests(sinceSeq: UInt64, sinceRev: UInt64? = nil, limit: Int, filter: String)
    /// Exchange `index` of connection `id` with its event-stream or WebSocket messages from `sinceMessage` on
    /// (`PacketCapture.ExchangeAnswer`).
    case captureExchange(id: UInt64, index: Int, sinceMessage: UInt64)
    /// The HTTP/2 frame headers kept of connection `id`, from frame `since` on (`PacketCapture.H2FramesAnswer`).
    case captureH2Frames(id: UInt64, since: UInt64)
    /// The engine opened to phones on the local network that set this Mac as their Wi-Fi proxy (`LanShare`).
    case lanShare
    /// Starts (or restarts) the LAN share on `port`; `0` picks a free one. With `auth` required, phones must send its
    /// username and password; otherwise the share asks for none.
    case startLanShare(port: UInt16, auth: LanShareAuth)
    case stopLanShare
    /// The `127.0.0.1` listener the tunnel registers as the system proxy (`TrafficTakeover`).
    case systemProxy
    /// Starts it on `port`, or on a free port when that one is taken; the answer says which.
    case startSystemProxy(port: UInt16)
    case stopSystemProxy
    /// What HTTPS decryption did per domain since the tunnel started: decrypted and failed connections and why.
    case mitmHosts
    /// Forgets those results.
    case clearMitmHosts
    /// The mesh (组网) status snapshot (`docs/architecture/mesh-client.md`); `MeshView` reads it.
    case meshStatus
    /// Joins or leaves a saved mesh network, by its id.
    case meshJoin(network: String)
    case meshLeave(network: String)
    /// Joins with the scope held back as a candidate until `meshConfirm` (`MeshStaging`), and confirms one.
    case meshJoinStaged(network: String)
    case meshConfirm(generation: UInt64)
    /// Saves a mesh network: the kernel's `config_version: 1` structure, as JSON text, secret included (read
    /// from the Keychain just before sending; never stored with the rest of the configuration).
    case meshSaveNetwork(configJSON: String)
    case meshRemoveNetwork(network: String)
    /// Asks the tunnel extension to undo a live registration while retaining the network's stored identity.
    case meshRollbackNetwork(network: String)
    /// Internal domain names: resolution on or off, and the suffix.
    case meshSetDns(enabled: Bool, suffix: String)
    /// Whether an advertised subnet that overlaps this device's network goes through the mesh (`mesh`) or stays
    /// on the local network (`local`). Saved on this device only.
    case meshSetSubnetRoute(network: String, cidr: String, route: String)
    /// The default path policy of a network: `latency` or `hops` (kernel 0.5).
    case meshSetPolicy(network: String, policy: String)
    /// A network's custom paths, the whole list, by virtual address (`MeshPaths.routing`, kernel 0.5).
    case meshSetPaths(network: String, paths: [MeshRoutingPath])
    /// Asks the network's administrator to move this device to another region (kernel 0.4); `reason` is optional.
    case meshRequestRegion(network: String, region: String, reason: String?)
    /// Withdraws a pending or rejected region change request.
    case meshWithdrawRegionRequest(network: String)
    /// Relaying for other members on or off (kernel 0.4, full nodes).
    case meshSetRelay(network: String, enabled: Bool)
    /// The owner's setting 「作为双向途经点」 (kernel 0.6, full nodes in secure mode), replaced as a whole.
    case meshSetBidirectionalWaypoint(network: String, setting: MeshWaypointSetting)
    /// Host mode on or off (kernel 0.4, full nodes).
    case meshSetHostMode(network: String, enabled: Bool)
    /// Advertises a local subnet to the network, or stops (kernel 0.4, full nodes).
    case meshAdvertise(network: String, cidr: String)
    case meshWithdraw(network: String, cidr: String)

    /// How long a connection test waits for the target.
    static let probeTimeoutMs = 5000

    /// The port the system proxy listener asks for first.
    public static let systemProxyPort: UInt16 = 8890

    public var request: Data {
        var object: [String: Any]
        switch self {
        case .traffic:
            object = ["cmd": "traffic"]
        case .connections:
            object = ["cmd": "connections"]
        case let .closeConnection(id):
            object = ["cmd": "close_connection", "id": id]
        case .closeAll:
            object = ["cmd": "close_all"]
        case .mode:
            object = ["cmd": "mode"]
        case let .setMode(mode):
            object = ["cmd": "set_mode", "mode": mode.rawValue]
        case let .setBlockQuic(on):
            object = ["cmd": "set_block_quic", "enabled": on]
        case .groups:
            object = ["cmd": "groups"]
        case let .select(group, member):
            object = ["cmd": "select", "group": group, "member": member]
        case .ruleSets:
            object = ["cmd": "rule_sets"]
        case .redirects:
            object = ["cmd": "redirects"]
        case let .probeTarget(host, port, direct):
            object = [
                "cmd": "probe_target", "host": host, "port": Int(port), "direct": direct,
                "timeout_ms": Self.probeTimeoutMs,
            ]
        case .updateRuleSets:
            object = ["cmd": "update_rule_sets"]
        case .ruleHits:
            object = ["cmd": "rule_hits"]
        case .clearRuleHits:
            object = ["cmd": "clear_rule_hits"]
        case let .testRoute(host, port, udp, address, process):
            var request: [String: Any] = [
                "cmd": "test_route", "host": host, "port": Int(port), "network": udp ? "udp" : "tcp",
            ]
            if let address = address?.trimmingCharacters(in: .whitespaces), !address.isEmpty {
                request["address"] = address
            }
            if let process = process?.trimmingCharacters(in: .whitespaces), !process.isEmpty {
                request["process"] = process
            }
            object = request
        case .scripts:
            object = ["cmd": "scripts"]
        case .scriptNotifications:
            object = ["cmd": "script_notifications"]
        case .networkChanged:
            object = ["cmd": "network_changed"]
        case let .resetNetwork(closeConnections):
            object = ["cmd": "reset_network", "close_connections": closeConnections]
        case let .setNetwork(facts):
            var request = facts?.fields ?? [:]
            request["cmd"] = "set_network"
            object = request
        case let .runScript(tag):
            object = ["cmd": "run_script", "tag": tag]
        case let .setConnectionDetails(process, routeTrace):
            object = ["cmd": "set_connection_details", "process": process, "route_trace": routeTrace]
        case let .pathLatency(timeoutMs):
            var request: [String: Any] = ["cmd": "path_latency"]
            if let timeoutMs {
                request["timeout_ms"] = timeoutMs
            }
            object = request
        case .outboundHealth:
            object = ["cmd": "outbound_health"]
        case let .resumeOutbound(node):
            object = ["cmd": "resume_outbound", "node": node]
        case let .metrics(anonymous):
            object = ["cmd": "metrics", "anonymous": anonymous]
        case let .reloadRules(rules, dryRun):
            object = ["cmd": "reload_rules", "rules": rules, "dry_run": dryRun]
        case .captureStatus:
            object = ["cmd": "capture"]
        case let .setCapture(on, maxConnectionBytes):
            object = ["cmd": "set_capture", "enabled": on]
            if on, let maxConnectionBytes {
                object["max_connection_bytes"] = maxConnectionBytes
            }
        case .clearCapture:
            object = ["cmd": "clear_capture"]
        case let .captureConnection(id):
            object = ["cmd": "capture_connection", "id": id]
        case let .exportCapture(format, id, redact):
            var request: [String: Any] = ["cmd": "export_capture", "format": format.rawValue]
            if !redact {
                // The engine masks by default.
                request["redact"] = false
            }
            if let id {
                request["id"] = id
            }
            object = request
        case let .exportRequest(export, id, exchange, redact):
            var request: [String: Any] = [
                "cmd": "export_capture", "format": export.format, "id": id, "exchange": exchange, "redact": redact,
            ]
            if let language = export.language {
                request["language"] = language.rawValue
            }
            object = request
        case let .setCaptureStorage(dir, keyBase64, retentionDays):
            object = ["cmd": "set_capture_storage", "dir": dir, "key_base64": keyBase64, "retention_days": retentionDays]
        case let .saveCapture(name, run):
            var request: [String: Any] = ["cmd": "save_capture"]
            if let name, !name.isEmpty {
                request["name"] = name
            }
            if run {
                request["run"] = true
            }
            object = request
        case let .copyCapture(session, keyBase64, name):
            var request: [String: Any] = ["cmd": "copy_capture", "key_base64": keyBase64]
            if let session {
                request["session"] = session
            }
            if let name, !name.isEmpty {
                request["name"] = name
            }
            object = request
        case let .importCapture(session, dataBase64):
            object = ["cmd": "import_capture", "session": session, "data_base64": dataBase64]
        case .captureSessions:
            object = ["cmd": "capture_sessions"]
        case let .loadCapture(session):
            object = ["cmd": "load_capture", "session": session]
        case let .deleteCapture(session):
            object = ["cmd": "delete_capture", "session": session]
        case let .captureRequests(sinceSeq, sinceRev, limit, filter):
            var request: [String: Any] = ["cmd": "capture_requests", "since_seq": sinceSeq, "limit": limit]
            if let sinceRev {
                request["since_rev"] = sinceRev
            }
            if !filter.isEmpty {
                request["filter"] = filter
            }
            object = request
        case let .captureExchange(id, index, sinceMessage):
            object = ["cmd": "capture_exchange", "id": id, "index": index, "since_message": sinceMessage]
        case let .captureH2Frames(id, since):
            object = ["cmd": "capture_h2_frames", "id": id, "since": since]
        case .lanShare:
            object = ["cmd": "lan_share"]
        case let .startLanShare(port, auth):
            var request: [String: Any] = ["cmd": "start_lan_share", "port": Int(port)]
            if auth.required {
                request["username"] = auth.username
                request["password"] = auth.password
            }
            object = request
        case .stopLanShare:
            object = ["cmd": "stop_lan_share"]
        case .systemProxy:
            object = ["cmd": "system_proxy"]
        case let .startSystemProxy(port):
            object = ["cmd": "start_system_proxy", "port": Int(port)]
        case .stopSystemProxy:
            object = ["cmd": "stop_system_proxy"]
        case .mitmHosts:
            object = ["cmd": "mitm_hosts"]
        case .clearMitmHosts:
            object = ["cmd": "clear_mitm_hosts"]
        case .meshStatus:
            object = ["cmd": "mesh_status"]
        case let .meshJoin(network):
            object = ["cmd": "mesh_join", "network": network]
        case let .meshJoinStaged(network):
            object = ["cmd": "mesh_join", "network": network, "staged": true]
        case let .meshConfirm(generation):
            object = ["cmd": "mesh_confirm", "generation": generation]
        case let .meshLeave(network):
            object = ["cmd": "mesh_leave", "network": network]
        case let .meshSaveNetwork(configJSON):
            let config = configJSON.data(using: .utf8).flatMap { try? JSONSerialization.jsonObject(with: $0) }
            return (try? JSONSerialization.data(
                withJSONObject: ["cmd": "mesh_save_network", "config": config ?? NSNull()],
                options: [.sortedKeys, .withoutEscapingSlashes]
            )) ?? Data()
        case let .meshRemoveNetwork(network):
            object = ["cmd": "mesh_remove_network", "network": network]
        case let .meshRollbackNetwork(network):
            object = ["cmd": "mesh_rollback_network", "network": network]
        case let .meshSetDns(enabled, suffix):
            object = ["cmd": "mesh_set_dns", "enabled": enabled, "suffix": suffix]
        case let .meshSetSubnetRoute(network, cidr, route):
            object = ["cmd": "mesh_set_subnet_route", "network": network, "cidr": cidr, "route": route]
        case let .meshSetPolicy(network, policy):
            object = ["cmd": "mesh_set_policy", "network": network, "policy": policy]
        case let .meshSetPaths(network, paths):
            object = ["cmd": "mesh_set_paths", "network": network, "paths": paths.map(\.json)]
        case let .meshRequestRegion(network, region, reason):
            var request: [String: Any] = ["cmd": "mesh_request_region", "network": network, "region": region]
            if let reason {
                request["reason"] = reason
            }
            object = request
        case let .meshWithdrawRegionRequest(network):
            object = ["cmd": "mesh_withdraw_region_request", "network": network]
        case let .meshSetRelay(network, enabled):
            object = ["cmd": "mesh_set_relay", "network": network, "enabled": enabled]
        case let .meshSetBidirectionalWaypoint(network, setting):
            object = ["cmd": "mesh_set_bidirectional_waypoint", "network": network, "bidirectional_waypoint": setting.json]
        case let .meshSetHostMode(network, enabled):
            object = ["cmd": "mesh_set_host_mode", "network": network, "enabled": enabled]
        case let .meshAdvertise(network, cidr):
            object = ["cmd": "mesh_advertise", "network": network, "cidr": cidr]
        case let .meshWithdraw(network, cidr):
            object = ["cmd": "mesh_withdraw", "network": network, "cidr": cidr]
        }
        return (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
    }

    /// The answer to the LAN share commands: whether it runs, on which port, the Mac's private IPv4 addresses (the
    /// likeliest first) and whether the phone setup page offers the HTTPS decryption root.
    public struct LanShare: Decodable, Equatable {
        public let running: Bool
        public let port: UInt16?
        public let addresses: [String]
        public let url: String?
        public let pageHost: String
        public let httpsDecryption: Bool
        public let certificate: Bool
        /// Whether the share asks phones for the proxy username and password; nil from an engine that does not say.
        public let credentials: Bool?
        public let active: UInt64
        public let pages: UInt64

        enum CodingKeys: String, CodingKey {
            case running, port, addresses, url, certificate, credentials, active, pages
            case pageHost = "page_host"
            case httpsDecryption = "https_decryption"
        }

        /// The setup page address on `address`, what the QR code holds.
        public func setupURL(address: String) -> String? {
            guard running, let port else {
                return nil
            }
            return "http://\(address):\(port)/"
        }
    }

    /// The answer to the system proxy commands: whether the listener runs and where.
    public struct SystemProxy: Decodable, Equatable {
        public let running: Bool
        public let host: String?
        public let port: UInt16?
        public let httpsDecryption: Bool
        public let accepted: UInt64
        public let active: UInt64

        enum CodingKeys: String, CodingKey {
            case running, host, port, accepted, active
            case httpsDecryption = "https_decryption"
        }
    }

    /// The `metrics` answer.
    public struct Metrics: Decodable, Equatable {
        public let contentType: String
        public let text: String

        enum CodingKeys: String, CodingKey {
            case contentType = "content_type"
            case text
        }
    }

    /// The `set_network` answer: whether the network the `subnet` groups match changed.
    public struct NetworkSet: Decodable, Equatable {
        public let changed: Bool

        public init(changed: Bool) {
            self.changed = changed
        }
    }

    /// The `reset_network` answer.
    public struct NetworkReset: Decodable, Equatable {
        public let reset: Int
        public let closed: Int

        public init(reset: Int, closed: Int) {
            self.reset = reset
            self.closed = closed
        }
    }

    /// The `redirects` answer: one row per line in the order they are tried.
    public struct RedirectCounts: Decodable, Equatable {
        public struct Line: Decodable, Equatable {
            /// The plugin the line came from; nil for one of the user's.
            public let plugin: String?
            public let hits: UInt64
            public let failures: UInt64
            /// Nil when the latest result was a success.
            public let lastError: String?
            /// Nil before any result.
            public let lastAtMs: UInt64?

            enum CodingKeys: String, CodingKey {
                case plugin, hits, failures
                case lastError = "last_error"
                case lastAtMs = "last_at_ms"
            }
        }

        public let redirects: [Line]
    }

    /// The `probe_target` answer.
    public struct ProbeAnswer: Decodable, Equatable {
        public let ok: Bool
        public let elapsedMs: UInt64?
        public let error: String?

        enum CodingKeys: String, CodingKey {
            case ok, error
            case elapsedMs = "elapsed_ms"
        }
    }

    /// The `traffic` answer: totals since the tunnel started and the current rates in bytes per second.
    public struct Traffic: Decodable, Equatable {
        public let uploadTotal: UInt64
        public let downloadTotal: UInt64
        public let uploadRate: UInt64
        public let downloadRate: UInt64
        public let active: Int

        enum CodingKeys: String, CodingKey {
            case uploadTotal = "upload_total"
            case downloadTotal = "download_total"
            case uploadRate = "upload_rate"
            case downloadRate = "download_rate"
            case active
        }

        public init(uploadTotal: UInt64 = 0, downloadTotal: UInt64 = 0, uploadRate: UInt64 = 0, downloadRate: UInt64 = 0, active: Int = 0) {
            self.uploadTotal = uploadTotal
            self.downloadTotal = downloadTotal
            self.uploadRate = uploadRate
            self.downloadRate = downloadRate
            self.active = active
        }
    }

    /// One connection of the `connections` answer.
    public struct Connection: Decodable, Equatable, Identifiable {
        public let id: UInt64
        /// `tcp` or `udp`.
        public let network: String
        /// The requested domain, or the TLS SNI / HTTP Host sniffed from an address.
        public let host: String?
        /// `address:port` or `domain:port` as requested.
        public let destination: String
        /// The rule that matched, for example `DOMAIN-SUFFIX,google.com`, `FINAL` or `MODE,global`.
        public let rule: String
        /// The policy groups passed through, ending with the outbound.
        public let chain: [String]
        /// A node id, `DIRECT` or `REJECT`.
        public let outbound: String
        public let startedAt: Date
        public let endedAt: Date?
        public let upload: UInt64
        public let download: UInt64
        /// `rejected` or `connect_failed`.
        public let error: String?
        /// Where a redirect sent the connection instead (`TrafficRedirects`), and the line that matched.
        public let redirect: Redirect?
        /// Capture was on as the connection opened, so `captureConnection` may have its bytes.
        public let captured: Bool
        /// The details the engine adds once `setConnectionDetails` is on; each is absent when the engine or the
        /// platform does not know it.
        public let details: ConnectionDetails

        public struct Redirect: Decodable, Equatable {
            public let destination: String
            public let rule: String
            /// The plugin whose rule matched; nil for one of the user's.
            public let plugin: String?
        }

        enum CodingKeys: String, CodingKey {
            case id
            case network
            case host
            case destination
            case rule
            case chain
            case outbound
            case startedAtMs = "started_at_ms"
            case endedAtMs = "ended_at_ms"
            case upload
            case download
            case error
            case redirect
            case captured
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            id = try container.decode(UInt64.self, forKey: .id)
            network = try container.decode(String.self, forKey: .network)
            host = try container.decodeIfPresent(String.self, forKey: .host)
            destination = try container.decode(String.self, forKey: .destination)
            rule = try container.decode(String.self, forKey: .rule)
            chain = try container.decodeIfPresent([String].self, forKey: .chain) ?? []
            outbound = try container.decode(String.self, forKey: .outbound)
            startedAt = Self.date(try container.decode(UInt64.self, forKey: .startedAtMs))
            endedAt = try container.decodeIfPresent(UInt64.self, forKey: .endedAtMs).map(Self.date)
            upload = try container.decode(UInt64.self, forKey: .upload)
            download = try container.decode(UInt64.self, forKey: .download)
            error = try container.decodeIfPresent(String.self, forKey: .error)
            redirect = try container.decodeIfPresent(Redirect.self, forKey: .redirect)
            captured = try container.decodeIfPresent(Bool.self, forKey: .captured) ?? false
            details = try ConnectionDetails(from: decoder)
        }

        private static func date(_ millis: UInt64) -> Date {
            Date(timeIntervalSince1970: Double(millis) / 1000)
        }

        /// What the list shows as the target: the host name with the destination's port, otherwise the destination.
        public var target: String {
            guard let host, !host.isEmpty, !destination.hasPrefix(host) else {
                return destination
            }
            guard let colon = destination.lastIndex(of: ":") else {
                return host
            }
            return host + destination[colon...]
        }

        public var isActive: Bool {
            endedAt == nil
        }

        /// The search box of the connection list: every word must appear in the target, rule, chain or outbound.
        public func matches(_ query: String) -> Bool {
            let words = query.split(whereSeparator: \.isWhitespace)
            guard !words.isEmpty else {
                return true
            }
            let fields = [target, destination, rule, outbound, network] + chain + [redirect?.destination, app?.name, lanDevice].compactMap { $0 }
            return words.allSatisfy { word in
                fields.contains { $0.localizedCaseInsensitiveContains(word) }
            }
        }
    }

    /// The `connections` answer: active connections oldest first, then up to 128 closed ones newest first.
    public struct Connections: Decodable, Equatable {
        public let traffic: Traffic
        public let active: [Connection]
        public let closed: [Connection]

        public init(traffic: Traffic = Traffic(), active: [Connection] = [], closed: [Connection] = []) {
            self.traffic = traffic
            self.active = active
            self.closed = closed
        }
    }

    /// The `mode` and `set_mode` answers.
    public struct ModeAnswer: Decodable, Equatable {
        public let mode: ProxyMode
    }

    /// The `set_block_quic` answer; an engine without the command answers nothing.
    public struct BlockQuicAnswer: Decodable, Equatable {
        public let blockQuic: Bool

        enum CodingKeys: String, CodingKey {
            case blockQuic = "block_quic"
        }
    }

    /// The `reload_rules` answer. `reloaded` is true once the new rules are in force; a refused list carries the
    /// 0-based index of its first bad line and a code (`syntax`, `unknown_target`, `unknown_rule_set`,
    /// `final_not_last`, `final_missing`, `too_many_rules`, `line_too_long`, `invalid`) and leaves the running rules.
    public struct ReloadAnswer: Codable, Equatable {
        public struct Rejection: Codable, Equatable {
            public let line: Int?
            public let code: String

            public init(line: Int?, code: String) {
                self.line = line
                self.code = code
            }
        }

        public let reloaded: Bool
        public let rules: Int?
        public let generation: UInt64?
        public let error: Rejection?
        /// Set by the extension, never by the engine: the change needs a restart (nodes, groups or rule sets
        /// differ, or the running engine has no rules to swap).
        public let restart: Bool?

        public init(reloaded: Bool, rules: Int? = nil, generation: UInt64? = nil, error: Rejection? = nil, restart: Bool? = nil) {
            self.reloaded = reloaded
            self.rules = rules
            self.generation = generation
            self.error = error
            self.restart = restart
        }
    }

    /// The `select` answer: the member the group uses now.
    public struct SelectAnswer: Decodable, Equatable {
        public let now: String
    }

    /// The `groups` answer: every policy group with the member it uses now and the members' last measured delay.
    public struct Groups: Decodable, Equatable {
        public struct Group: Decodable, Equatable, Identifiable {
            public struct Member: Decodable, Equatable {
                public let name: String
                public let latencyMs: UInt32?

                enum CodingKeys: String, CodingKey {
                    case name
                    case latencyMs = "latency_ms"
                }
            }

            public let id: String
            /// `select`, `url-test` or `fallback`.
            public let type: String
            public let now: String?
            public let members: [Member]
        }

        public let groups: [Group]
    }

    /// The `rule_sets` answer.
    public struct RuleSets: Decodable, Equatable {
        public struct Status: Decodable, Equatable, Identifiable {
            public let name: String
            /// `inline` or `remote`.
            public let source: String
            public let entries: Int
            public let updatedAt: Date?
            public let lastError: String?
            /// Lines of the last download the set could not hold, by rule type (`IP-ASN`, `SCRIPT`, `INVALID` for
            /// malformed lines, `OTHER` past sixteen types); empty when none were or the kernel predates the field.
            public let skipped: [String: Int]

            public var id: String {
                name
            }

            /// How many lines `skipped` counts in all.
            public var skippedCount: Int {
                skipped.values.reduce(0, +)
            }

            /// `skipped` as `IP-ASN ×12, SCRIPT ×1`, most first.
            public var skippedSummary: String {
                skipped
                    .sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }
                    .map { "\($0.key) ×\($0.value)" }
                    .joined(separator: ", ")
            }

            enum CodingKeys: String, CodingKey {
                case name
                case source
                case entries
                case updatedAtMs = "updated_at_ms"
                case lastError = "last_error"
                case skipped
            }

            public init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: CodingKeys.self)
                name = try container.decode(String.self, forKey: .name)
                source = try container.decode(String.self, forKey: .source)
                entries = try container.decode(Int.self, forKey: .entries)
                updatedAt = try container.decodeIfPresent(UInt64.self, forKey: .updatedAtMs)
                    .map { Date(timeIntervalSince1970: Double($0) / 1000) }
                lastError = try container.decodeIfPresent(String.self, forKey: .lastError)
                skipped = try container.decodeIfPresent([String: Int].self, forKey: .skipped) ?? [:]
            }
        }

        public let ruleSets: [Status]
        /// The `geoip-<cc>` and `asn-<number>` lists the running `GEOIP` and `IP-ASN` rules use that nobody
        /// provides: those rules match nothing until the user adds a list. Empty when the kernel predates the field.
        public let missing: [String]

        enum CodingKeys: String, CodingKey {
            case ruleSets = "rule_sets"
            case missing
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            ruleSets = try container.decode([Status].self, forKey: .ruleSets)
            missing = try container.decodeIfPresent([String].self, forKey: .missing) ?? []
        }
    }

    /// The `rule_hits` and `clear_rule_hits` answer: every rule in order, then `FINAL`.
    public struct RuleHits: Decodable, Equatable {
        public struct Hit: Decodable, Equatable {
            public let rule: String
            public let target: String
            public let hits: UInt64
            public let lastHitAtMs: UInt64?

            enum CodingKeys: String, CodingKey {
                case rule
                case target
                case hits
                case lastHitAtMs = "last_hit_at_ms"
            }
        }

        public let generation: UInt64
        public let rules: [Hit]
        public let finalRule: Hit

        enum CodingKeys: String, CodingKey {
            case generation
            case rules
            case finalRule = "final"
        }

        /// The rules that decided at least one connection, most first, at most `limit`, with their positions.
        public func busiest(limit: Int = 50) -> [(index: Int, hit: Hit)] {
            Array(
                rules.enumerated()
                    .filter { $0.element.hits > 0 }
                    .sorted { $0.element.hits > $1.element.hits }
                    .prefix(limit)
                    .map { (index: $0.offset, hit: $0.element) }
            )
        }

        /// How many rules decided nothing yet.
        public var unused: Int {
            rules.filter { $0.hits == 0 }.count
        }
    }

    /// The `test_route` answer.
    public struct RouteTestAnswer: Decodable, Equatable {
        public struct Test: Decodable, Equatable {
            /// Position in `RuleHits.rules`; nil for `FINAL`.
            public let ruleIndex: Int?
            public let rule: String
            public let chain: [String]
            public let outbound: String
            /// The rule needs the destination's IP address, which the test was not given; a failed lookup rejects.
            public let needsAddress: Bool

            /// The groups and the outbound, each once: `Proxy → n1`.
            public var path: String {
                var seen: [String] = []
                for step in chain + [outbound] where !seen.contains(step) {
                    seen.append(step)
                }
                return seen.joined(separator: " → ")
            }

            enum CodingKeys: String, CodingKey {
                case ruleIndex = "rule_index"
                case rule
                case chain
                case outbound
                case needsAddress = "needs_address"
            }

            public init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: CodingKeys.self)
                ruleIndex = try container.decodeIfPresent(Int.self, forKey: .ruleIndex)
                rule = try container.decode(String.self, forKey: .rule)
                chain = try container.decodeIfPresent([String].self, forKey: .chain) ?? []
                outbound = try container.decode(String.self, forKey: .outbound)
                needsAddress = try container.decodeIfPresent(Bool.self, forKey: .needsAddress) ?? false
            }
        }

        /// `rule`, `global` or `direct`; outside `rule` the rules do not decide connections.
        public let mode: String
        public let test: Test
    }

    /// The `scripts` answer.
    public struct ScheduledScripts: Decodable, Equatable {
        public struct Script: Decodable, Equatable, Identifiable {
            public let tag: String
            /// `cron`, `network-changed` or `generic`.
            public let trigger: String
            public let cron: String?
            /// Local time of the next cron run, RFC 9557.
            public let nextRun: String?
            /// `done`, `finished_without_done` or a failure code, since the tunnel started.
            public let lastStatus: String?

            public var id: String {
                tag
            }

            enum CodingKeys: String, CodingKey {
                case tag, trigger, cron
                case nextRun = "next_run"
                case lastStatus = "last_status"
            }
        }

        public let scripts: [Script]
    }

    /// The `mitm_hosts` answer: per domain, how many connections HTTPS decryption decrypted and how many failed, the
    /// most recently seen first. `enabled` is false when the tunnel runs without decryption. Only names, counts,
    /// times and reason codes; the engine keeps at most 256 domains until the tunnel stops.
    public struct MitmHosts: Decodable, Equatable {
        public struct Host: Decodable, Equatable, Identifiable {
            public let host: String
            public let decrypted: UInt64
            public let failed: UInt64
            /// A `Failure` raw value; kept as text so a newer engine's reason still decodes.
            public let lastFailure: String?
            public let lastFailureAtMs: UInt64?
            public let lastDecryptedAtMs: UInt64?
            /// Failures by reason code.
            public let failures: [String: UInt64]

            public var id: String {
                host
            }

            public var failure: Failure? {
                lastFailure.map { Failure(rawValue: $0) ?? .other }
            }

            /// The last connection failed: no decryption since the last failure.
            public var failing: Bool {
                guard failed > 0, let failedAt = lastFailureAtMs else {
                    return false
                }
                return lastDecryptedAtMs.map { $0 <= failedAt } ?? true
            }

            /// The app on the device refused the engine's certificate, as certificate pinning does: excluding the
            /// domain is the only way its connections work while it is decrypted.
            public var looksPinned: Bool {
                failing && (failure == .clientRejectedCertificate || failure == .clientClosed)
            }

            public init(
                host: String,
                decrypted: UInt64 = 0,
                failed: UInt64 = 0,
                lastFailure: String? = nil,
                lastFailureAtMs: UInt64? = nil,
                lastDecryptedAtMs: UInt64? = nil,
                failures: [String: UInt64] = [:]
            ) {
                self.host = host
                self.decrypted = decrypted
                self.failed = failed
                self.lastFailure = lastFailure
                self.lastFailureAtMs = lastFailureAtMs
                self.lastDecryptedAtMs = lastDecryptedAtMs
                self.failures = failures
            }

            enum CodingKeys: String, CodingKey {
                case host, decrypted, failed, failures
                case lastFailure = "last_failure"
                case lastFailureAtMs = "last_failure_at_ms"
                case lastDecryptedAtMs = "last_decrypted_at_ms"
            }

            public init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: CodingKeys.self)
                host = try container.decode(String.self, forKey: .host)
                decrypted = try container.decodeIfPresent(UInt64.self, forKey: .decrypted) ?? 0
                failed = try container.decodeIfPresent(UInt64.self, forKey: .failed) ?? 0
                lastFailure = try container.decodeIfPresent(String.self, forKey: .lastFailure)
                lastFailureAtMs = try container.decodeIfPresent(UInt64.self, forKey: .lastFailureAtMs)
                lastDecryptedAtMs = try container.decodeIfPresent(UInt64.self, forKey: .lastDecryptedAtMs)
                failures = try container.decodeIfPresent([String: UInt64].self, forKey: .failures) ?? [:]
            }
        }

        /// Why a decrypted connection failed, as the engine reports it.
        public enum Failure: String, Equatable, Sendable {
            /// The app refused the certificate with an alert: it does not trust the root, or it pins its certificate.
            case clientRejectedCertificate = "client_rejected_certificate"
            /// The app closed the connection during the handshake, which certificate pinning often looks like.
            case clientClosed = "client_closed"
            case clientHandshakeFailed = "client_handshake_failed"
            case clientTimeout = "client_timeout"
            /// The origin's own TLS failed, such as a certificate not valid for the name.
            case originTls = "origin_tls"
            case originUnreachable = "origin_unreachable"
            /// A reason this build does not know.
            case other
        }

        public let enabled: Bool
        public let hosts: [Host]

        public init(enabled: Bool, hosts: [Host]) {
            self.enabled = enabled
            self.hosts = hosts
        }

        /// The domains whose last connection failed, the most recently seen first.
        public var failing: [Host] {
            hosts.filter(\.failing)
        }
    }

    /// The `script_notifications` answer.
    public struct ScriptNotifications: Decodable, Equatable {
        public struct Notification: Decodable, Equatable {
            public let title: String
            public let subtitle: String
            public let content: String
            public let openURL: String?

            enum CodingKeys: String, CodingKey {
                case title, subtitle, content
                case openURL = "open_url"
            }
        }

        public let notifications: [Notification]
    }

    /// A refused command's reason: `{"ok":false,"error":{"code","detail"}}`. `unsupported` means the engine was
    /// built without the feature.
    public struct Refusal: Decodable, Equatable {
        public let code: String
        public let detail: String?

        public init(code: String, detail: String?) {
            self.code = code
            self.detail = detail
        }

        /// The reason `data` gives, when it is a refusal.
        public static func from(_ data: Data?) -> Refusal? {
            struct Envelope: Decodable {
                let ok: Bool?
                let error: Refusal?
            }
            guard let envelope = RuntimeControl.decode(Envelope.self, from: data), envelope.ok == false else {
                return nil
            }
            return envelope.error ?? Refusal(code: "other", detail: nil)
        }
    }

    public static func decode<Answer: Decodable>(_ type: Answer.Type, from data: Data?) -> Answer? {
        data.flatMap { try? JSONDecoder().decode(type, from: $0) }
    }

    static func acknowledged(_ answer: Data?) -> Bool {
        struct Answer: Decodable { let ok: Bool }
        return decode(Answer.self, from: answer)?.ok == true
    }

    /// Unwraps an app-to-extension rollback for the engine. Ordinary removals keep their existing key cleanup.
    public static func unwrappedMeshRollback(_ request: [String: Any]) -> Data? {
        guard request["cmd"] as? String == "mesh_rollback_network",
              let name = request["network"] as? String, !name.isEmpty
        else { return nil }
        return RuntimeControl.meshRemoveNetwork(network: name).request
    }

    /// Whether the engine answers `request` only after waiting for the network (`path_latency` and `probe_target`:
    /// seconds when a server stays silent). The extension holds neither the packets' lock nor its lifecycle queue for such a request.
    public static func waitsForNetwork(_ request: Data) -> Bool {
        let object = (try? JSONSerialization.jsonObject(with: request)) as? [String: Any]
        let command = object?["cmd"] as? String
        return command == "path_latency" || command == "probe_target"
    }

    public static func decodeTraffic(_ data: Data) -> Traffic? {
        try? JSONDecoder().decode(Traffic.self, from: data)
    }

    public static func decodeConnections(_ data: Data) -> Connections? {
        try? JSONDecoder().decode(Connections.self, from: data)
    }
}
