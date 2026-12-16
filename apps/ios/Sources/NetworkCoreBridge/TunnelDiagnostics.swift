import Foundation

/// Messages the app sends to the packet tunnel with `sendProviderMessage`.
///
/// An unrecognized payload, including the empty payload older apps send, asks for the runtime status JSON.
public enum TunnelAppMessage: Equatable {
    case runtimeStatus
    case diagnostics
    /// A runtime control request (`RuntimeControl`), answered with the runtime's JSON.
    case control(Data)
    /// The mesh status and capabilities read from one running tunnel engine.
    case meshStatusWithCapabilities
    /// The extension's `TrafficStats`, answered as JSON.
    case trafficStats
    /// Clears the extension's `TrafficStats`; answered with the empty stats.
    case clearTrafficStats
    /// New `NotificationSettings` (`profileValue`) for the running extension; answered with `ok`.
    case notificationSettings(Data)
    /// New local rules (`LocalRules.profileValue()`) for the running tunnel: the extension builds the routing it
    /// would start with and, when only the rule lines changed, swaps them in place. Answered with a
    /// `RuntimeControl.ReloadAnswer`; `restart` asks the app to restart the tunnel instead.
    case reloadLocalRules(Data)
    /// Whether the running tunnel decrypts HTTPS (`HttpsDecryptionState`), answered as JSON. An older extension
    /// answers the runtime status instead, which does not decode as one.
    case httpsDecryption
    /// macOS: the start secrets of the profile saved now (`TunnelStartSecrets.encoded()`), for the copy the System
    /// Extension keeps for starts without options. The extension only rewrites that copy; the running tunnel keeps
    /// what it started with. Answered with `ok` (`TunnelStartSecrets.handOverAccepted(_:)`); an older extension
    /// answers the runtime status instead.
    case startSecrets(Data)
    /// Whether the running tunnel routes by the subscription's and the user's rules (`RoutingState`), answered as
    /// JSON. An older extension answers the runtime status instead, which does not decode as one.
    case routing

    private static let diagnosticsPayload = Data("diagnostics".utf8)
    private static let trafficStatsPayload = Data("traffic-stats".utf8)
    private static let clearTrafficStatsPayload = Data("traffic-stats-clear".utf8)
    private static let httpsDecryptionPayload = Data("https-decryption".utf8)
    private static let routingPayload = Data("routing-state".utf8)
    private static let meshStatusWithCapabilitiesPayload = Data("mesh-status-with-capabilities".utf8)
    private static let controlPrefix = Data("control:".utf8)
    private static let notificationsPrefix = Data("notifications:".utf8)
    private static let reloadLocalRulesPrefix = Data("local-rules:".utf8)
    private static let startSecretsPrefix = Data("start-secrets:".utf8)

    public var encoded: Data {
        switch self {
        case .runtimeStatus:
            return Data()
        case .diagnostics:
            return Self.diagnosticsPayload
        case let .control(request):
            return Self.controlPrefix + request
        case .meshStatusWithCapabilities:
            return Self.meshStatusWithCapabilitiesPayload
        case .trafficStats:
            return Self.trafficStatsPayload
        case .clearTrafficStats:
            return Self.clearTrafficStatsPayload
        case let .notificationSettings(settings):
            return Self.notificationsPrefix + settings
        case let .reloadLocalRules(value):
            return Self.reloadLocalRulesPrefix + value
        case .httpsDecryption:
            return Self.httpsDecryptionPayload
        case let .startSecrets(value):
            return Self.startSecretsPrefix + value
        case .routing:
            return Self.routingPayload
        }
    }

    public static func decode(_ data: Data) -> TunnelAppMessage {
        if data == diagnosticsPayload {
            return .diagnostics
        }
        if data == trafficStatsPayload {
            return .trafficStats
        }
        if data == clearTrafficStatsPayload {
            return .clearTrafficStats
        }
        if data == httpsDecryptionPayload {
            return .httpsDecryption
        }
        if data == routingPayload {
            return .routing
        }
        if data == meshStatusWithCapabilitiesPayload {
            return .meshStatusWithCapabilities
        }
        if data.starts(with: notificationsPrefix) {
            return .notificationSettings(Data(data.dropFirst(notificationsPrefix.count)))
        }
        if data.starts(with: reloadLocalRulesPrefix) {
            return .reloadLocalRules(Data(data.dropFirst(reloadLocalRulesPrefix.count)))
        }
        if data.starts(with: startSecretsPrefix) {
            return .startSecrets(Data(data.dropFirst(startSecretsPrefix.count)))
        }
        if data.starts(with: controlPrefix) {
            return .control(Data(data.dropFirst(controlPrefix.count)))
        }
        return .runtimeStatus
    }
}

/// An app-extension reply. Both payloads are the original engine answers; a missing capabilities answer leaves
/// the mesh status readable and region actions unavailable.
public struct TunnelMeshStatus: Codable {
    public let status: Data
    public let capabilities: Data?
    /// What the extension did with the joined networks at start; absent from an older extension's reply, and nil
    /// while every joined network went in.
    public let meshOutcome: TunnelMeshOutcome?
    public var automaticPorts: [String: UInt16]?

    public init(status: Data, capabilities: Data? = nil, meshOutcome: TunnelMeshOutcome? = nil) {
        self.status = status
        self.capabilities = capabilities
        self.meshOutcome = meshOutcome
    }

    /// The connected VPN session in which the app sent the message. NetworkExtension can reuse the session object
    /// when reconnecting, so the VPN's connected date also has to match.
    public struct Connection: Equatable {
        private let session: ObjectIdentifier
        private let connectedDate: Date

        public init(session: AnyObject, connectedDate: Date) {
            self.session = ObjectIdentifier(session)
            self.connectedDate = connectedDate
        }
    }

    public static func decoded(from data: Data?, sentIn connection: Connection, current: Connection?) -> Self? {
        guard connection == current else { return nil }
        return RuntimeControl.decode(Self.self, from: data)
    }

    public struct Capabilities: Decodable, Equatable {
        private let mesh: Bool
        private let meshFeatures: [String]
        /// The `mesh_*` commands the engine runs; nil when the field is absent (kernel 0.4: none of them).
        private let meshCommands: [String]?

        private enum CodingKeys: String, CodingKey {
            case mesh
            case meshFeatures = "mesh_features"
            case meshCommands = "mesh_commands"
        }

        /// A missing or malformed list (a non-string element) counts as absent and leaves the other fields alone, the same as
        /// the shared view.
        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            mesh = try container.decode(Bool.self, forKey: .mesh)
            meshFeatures = (try? container.decodeIfPresent([String].self, forKey: .meshFeatures)) ?? []
            meshCommands = try? container.decodeIfPresent([String].self, forKey: .meshCommands)
        }

        private struct Answer: Decodable {
            let ok: Bool?
            let capabilities: Capabilities
        }

        public static func decoded(from data: Data?) -> Self? {
            guard let answer = RuntimeControl.decode(Answer.self, from: data), answer.ok != false else { return nil }
            return answer.capabilities
        }

        /// Whether the engine says it runs `command`: the field is present, the engine runs mesh, and it lists the command.
        func runs(_ command: String) -> Bool { mesh && meshCommands?.contains(command) == true }
        var canEditPaths: Bool { runs("mesh_set_paths") }
        var canSetPolicy: Bool { runs("mesh_set_policy") }
        var canSetRelay: Bool { runs("mesh_set_relay") }
        var canSetHostMode: Bool { runs("mesh_set_host_mode") }
        var canAdvertise: Bool { runs("mesh_advertise") && runs("mesh_withdraw") }
        /// Bidirectional custom paths (`mesh_path_bidirectional` and `mesh_set_paths`) and the waypoint setting (the feature
        /// and `mesh_set_bidirectional_waypoint`): both are required, as in `client-view`'s `mesh::bidirectional::capability`.
        var canBidirectionalPaths: Bool { mesh && meshFeatures.contains(MeshBidirectional.feature) && runs("mesh_set_paths") }
        var canSetBidirectionalWaypoint: Bool {
            mesh && meshFeatures.contains(MeshBidirectional.feature) && runs("mesh_set_bidirectional_waypoint")
        }
        var canRequestRegion: Bool { mesh && meshFeatures.contains("mesh_region_requests") }
        var canWithdrawRegionRequest: Bool { canRequestRegion && meshFeatures.contains("mesh_region_request_state") }
    }
}

/// Whether the running tunnel decrypts HTTPS, as the extension set it up at start (`makeRuntimeSession`). The app
/// checks its own side (root trusted, domains listed); only the extension knows whether the engine took them.
public struct HttpsDecryptionState: Codable, Equatable {
    public enum Status: String, Codable {
        /// The engine decrypts the plugins' and the debug list's domains.
        case on
        /// Domains are listed, but the tunnel started without decryption (`reason`).
        case off
        /// Nothing asks for decryption: no plugin and no decrypted domain.
        case unused
    }

    /// Why decryption is off. Fixed codes, never key or profile content.
    public enum Reason: String, Codable {
        /// No root certificate in the Keychain.
        case noRoot = "no_root"
        /// The extension could not read the root from the Keychain.
        case rootUnavailable = "root_unavailable"
        /// The engine refused the plugins.
        case refused
        case setupFailed = "setup_failed"
        /// The plugins, the debug mappings' included, are over what the engine takes (`EngineBudget`): the tunnel
        /// did not hand them over.
        case tooLarge = "too_large"
    }

    public var status: Status
    public var reason: Reason?
    /// Plugins handed to the engine, the debug list's own included.
    public var plugins: Int
    /// With `tooLarge`, the bytes measured against `EngineBudget`.
    public var bytes: Int?
    /// The SHA-256 fingerprint (`MitmCertificateAuthority.sha256Fingerprint`) of the root the engine issues
    /// certificates from while `on`, so the app can tell when the root changed after the tunnel started. Nil from
    /// an older extension.
    public var rootFingerprint: String?

    enum CodingKeys: String, CodingKey {
        case status, reason, plugins, bytes, rootFingerprint
    }

    public init(
        status: Status, reason: Reason? = nil, plugins: Int = 0, bytes: Int? = nil, rootFingerprint: String? = nil
    ) {
        self.status = status
        self.reason = reason
        self.plugins = plugins
        self.bytes = bytes
        self.rootFingerprint = rootFingerprint
    }

    /// Whether the running engine issues certificates from another root than `current` (the one in the Keychain
    /// now): the root was generated or replaced after the tunnel started. False when either is unknown.
    public func usesOtherRoot(than current: String?) -> Bool {
        guard status == .on, let rootFingerprint, let current else {
            return false
        }
        return rootFingerprint != current
    }

    /// A reason this app does not know (from a newer extension) reads as none, rather than losing the whole state.
    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        status = try container.decode(Status.self, forKey: .status)
        reason = (try? container.decodeIfPresent(String.self, forKey: .reason)).flatMap { Reason(rawValue: $0) }
        plugins = try container.decodeIfPresent(Int.self, forKey: .plugins) ?? 0
        bytes = try? container.decodeIfPresent(Int.self, forKey: .bytes)
        rootFingerprint = try? container.decodeIfPresent(String.self, forKey: .rootFingerprint)
    }

    public func encoded() -> Data? {
        try? JSONEncoder().encode(self)
    }

    public static func decoded(from data: Data?) -> HttpsDecryptionState? {
        data.flatMap { try? JSONDecoder().decode(HttpsDecryptionState.self, from: $0) }
    }
}

/// Whether the running tunnel routes by the subscription's and the user's rules, as the extension set it up at start
/// (`makeSession`). When the engine cannot take the routing section the tunnel runs the selected node alone, and the
/// app says so instead of showing a rule mode that is not in force.
public struct RoutingState: Codable, Equatable {
    public enum Status: String, Codable {
        /// The engine routes by the rules.
        case on
        /// There were rules, but the tunnel runs the selected node alone (`reason`).
        case off
        /// No rules to route by: no node list.
        case unused
    }

    /// Why routing is off. Fixed codes, never profile content.
    public enum Reason: String, Codable {
        /// The config with the routing section is over the engine's `EngineBudget.maxConfigBytes`.
        case tooLarge = "too_large"
        /// The engine refused the routing section.
        case refused
    }

    public var status: Status
    public var reason: Reason?
    /// With `tooLarge`, the bytes of the config the engine could not take.
    public var bytes: Int?
    /// Rule sets left out to stay within the engine's `NodeLibrary.maxRuleSets`; the rules naming them do not apply.
    public var droppedRuleSets: [String]

    enum CodingKeys: String, CodingKey {
        case status, reason, bytes
        case droppedRuleSets = "dropped_rule_sets"
    }

    public init(status: Status, reason: Reason? = nil, bytes: Int? = nil, droppedRuleSets: [String] = []) {
        self.status = status
        self.reason = reason
        self.bytes = bytes
        self.droppedRuleSets = droppedRuleSets
    }

    /// Unknown reasons (from a newer extension) read as none.
    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        status = try container.decode(Status.self, forKey: .status)
        reason = (try? container.decodeIfPresent(String.self, forKey: .reason)).flatMap { Reason(rawValue: $0) }
        bytes = try? container.decodeIfPresent(Int.self, forKey: .bytes)
        droppedRuleSets = (try? container.decodeIfPresent([String].self, forKey: .droppedRuleSets)) ?? []
    }

    /// What the rules page says about it, nil when the rules are fully in force.
    public var notice: String? {
        switch (status, reason) {
        case (.off, .tooLarge):
            return String(localized: "规则未生效：节点、规则和已启用的插件合计超出隧道配置上限，隧道仅使用所选节点。请减少规则或停用部分插件后重新连接。")
        case (.off, _):
            return String(localized: "规则没有生效：内核没有接受分流设置，隧道只用选中的节点。开发者诊断的扩展事件里有原因。")
        case (.on, _) where !droppedRuleSets.isEmpty:
            let names = droppedRuleSets.joined(separator: ", ")
            return String(localized: "规则集超过 \(NodeLibrary.maxRuleSets) 个，以下规则集和用到它们的规则没有生效：\(names)")
        default:
            return nil
        }
    }

    public func encoded() -> Data? {
        try? JSONEncoder().encode(self)
    }

    public static func decoded(from data: Data?) -> RoutingState? {
        data.flatMap { try? JSONDecoder().decode(RoutingState.self, from: $0) }
    }
}

/// One line of the extension's event log. Messages are fixed strings and codes, never profile content.
///
/// Each line has a level and a module (`DiagnosticLevel`, `DiagnosticModule`) for filtering. The extension may set
/// them; otherwise they follow from the message (`DiagnosticModule.classify`), which also covers lines from
/// extensions that predate them.
public struct TunnelDiagnosticEvent: Codable, Equatable {
    public let time: Date
    public let message: String
    public let level: DiagnosticLevel
    public let module: DiagnosticModule

    public init(time: Date, message: String, level: DiagnosticLevel? = nil, module: DiagnosticModule? = nil) {
        let classified = DiagnosticModule.classify(message)
        self.time = time
        self.message = message
        self.level = level ?? classified.level
        self.module = module ?? classified.module
    }

    enum CodingKeys: String, CodingKey {
        case time, message, level, module
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let time = try container.decode(Date.self, forKey: .time)
        let message = try container.decode(String.self, forKey: .message)
        // Unknown names from a newer extension fall back to the classification too.
        let level = (try? container.decodeIfPresent(String.self, forKey: .level)).flatMap { $0 }.flatMap(DiagnosticLevel.init(rawValue:))
        let module = (try? container.decodeIfPresent(String.self, forKey: .module)).flatMap { $0 }.flatMap(DiagnosticModule.init(rawValue:))
        self.init(time: time, message: message, level: level, module: module)
    }
}

/// In-memory ring of the extension's most recent events, for developer mode.
public final class TunnelDiagnosticLog: @unchecked Sendable {
    public static let defaultCapacity = 200

    private let lock = NSLock()
    private let capacity: Int
    private var events: [TunnelDiagnosticEvent] = []

    public init(capacity: Int = TunnelDiagnosticLog.defaultCapacity) {
        self.capacity = max(1, capacity)
    }

    public func record(
        _ message: String,
        level: DiagnosticLevel? = nil,
        module: DiagnosticModule? = nil,
        at time: Date = Date()
    ) {
        lock.lock()
        defer { lock.unlock() }
        events.append(TunnelDiagnosticEvent(time: time, message: message, level: level, module: module))
        if events.count > capacity {
            events.removeFirst(events.count - capacity)
        }
    }

    public func snapshot() -> [TunnelDiagnosticEvent] {
        lock.lock()
        defer { lock.unlock() }
        return events
    }
}

/// The extension's answer to `TunnelAppMessage.diagnostics`.
public struct TunnelDiagnostics: Codable, Equatable {
    /// The runtime's sanitized status JSON as text, nil while no runtime session exists.
    public var runtimeStatus: String?
    public var memoryFootprintBytes: UInt64?
    /// Highest footprint since the extension started.
    public var peakMemoryFootprintBytes: UInt64?
    /// Remaining headroom before the system memory limit, nil where the system does not report it.
    public var memoryAvailableBytes: UInt64?
    public var uptimeSeconds: Double?
    public var runtimeABIVersion: UInt32
    public var runtimeSchemaVersion: UInt32
    public var runtimeFeatureSetVersion: UInt32
    public var events: [TunnelDiagnosticEvent]
    /// The engine's metrics with anonymous labels (Prometheus text), nil before a runtime starts or from an older
    /// extension.
    public var engineMetrics: String?

    enum CodingKeys: String, CodingKey {
        case runtimeStatus = "runtime_status"
        case memoryFootprintBytes = "memory_footprint_bytes"
        case peakMemoryFootprintBytes = "peak_memory_footprint_bytes"
        case memoryAvailableBytes = "memory_available_bytes"
        case uptimeSeconds = "uptime_seconds"
        case runtimeABIVersion = "runtime_abi_version"
        case runtimeSchemaVersion = "runtime_schema_version"
        case runtimeFeatureSetVersion = "runtime_feature_set_version"
        case events
        case engineMetrics = "engine_metrics"
    }

    public init(
        runtimeStatus: String?,
        memoryFootprintBytes: UInt64?,
        peakMemoryFootprintBytes: UInt64? = nil,
        memoryAvailableBytes: UInt64? = nil,
        uptimeSeconds: Double?,
        handshake: NetworkCoreRuntimeFFI.Handshake,
        events: [TunnelDiagnosticEvent],
        engineMetrics: String? = nil
    ) {
        self.runtimeStatus = runtimeStatus
        self.memoryFootprintBytes = memoryFootprintBytes
        self.peakMemoryFootprintBytes = peakMemoryFootprintBytes
        self.memoryAvailableBytes = memoryAvailableBytes
        self.uptimeSeconds = uptimeSeconds
        runtimeABIVersion = handshake.abiVersion
        runtimeSchemaVersion = handshake.dtoSchemaVersion
        runtimeFeatureSetVersion = handshake.featureSetVersion
        self.events = events
        self.engineMetrics = engineMetrics
    }

    /// The extension's gauges and the engine's metrics in the Prometheus text format, for the diagnostics export.
    public var prometheusText: String {
        var lines: [String] = []
        func gauge(_ name: String, _ help: String, _ value: String?) {
            guard let value = value else {
                return
            }
            lines.append("# HELP \(name) \(help)")
            lines.append("# TYPE \(name) gauge")
            lines.append("\(name) \(value)")
        }
        gauge("anixops_extension_memory_bytes", "Memory footprint of the packet tunnel extension.", memoryFootprintBytes.map(String.init))
        gauge("anixops_extension_memory_peak_bytes", "Highest memory footprint since the extension started.", peakMemoryFootprintBytes.map(String.init))
        gauge("anixops_extension_memory_available_bytes", "Headroom before the system memory limit.", memoryAvailableBytes.map(String.init))
        gauge("anixops_extension_uptime_seconds", "Seconds since the extension started.", uptimeSeconds.map { String(format: "%.3f", $0) })
        var text = lines.joined(separator: "\n") + "\n"
        if let engineMetrics = engineMetrics, !engineMetrics.isEmpty {
            text += engineMetrics.hasSuffix("\n") ? engineMetrics : engineMetrics + "\n"
        }
        return text
    }

    public func encoded() throws -> Data {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .millisecondsSince1970
        return try encoder.encode(self)
    }

    public static func decoded(from data: Data) throws -> TunnelDiagnostics {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        return try decoder.decode(TunnelDiagnostics.self, from: data)
    }
}

extension EmbeddedRuntimeConfig {
    /// The outbound protocol name, safe to show and copy: it carries no address or key.
    public var outboundKind: String {
        switch outbound {
        case let .shadowsocks(_, _, method, _):
            return "shadowsocks (\(method))"
        case .wireguard:
            return "wireguard"
        case let .vless(vless):
            return vless.flow.isEmpty ? "vless+reality" : "vless+reality (\(vless.flow))"
        case let .native(native):
            return native.type
        }
    }
}

/// Plain-text report developer mode copies to the clipboard.
///
/// It carries only what the app and extension already sanitize: versions, states, fixed failure reasons,
/// counters and event lines. Node names, addresses and keys stay out.
public struct DeveloperReport: Equatable {
    public var appVersion: String
    public var appBuild: String
    public var systemVersion: String
    public var connection: String
    public var outboundKind: String?
    public var lastDisconnectError: String?
    public var diagnostics: TunnelDiagnostics?
    public var generatedAt: Date
    /// The client health section: install integrity and the redacted crash reports (`ClientHealth`).
    public var health: String?

    public init(
        appVersion: String,
        appBuild: String,
        systemVersion: String,
        connection: String,
        outboundKind: String?,
        lastDisconnectError: String?,
        diagnostics: TunnelDiagnostics?,
        generatedAt: Date,
        health: String? = nil
    ) {
        self.appVersion = appVersion
        self.appBuild = appBuild
        self.systemVersion = systemVersion
        self.connection = connection
        self.outboundKind = outboundKind
        self.lastDisconnectError = lastDisconnectError
        self.diagnostics = diagnostics
        self.generatedAt = generatedAt
        self.health = health
    }

    public var text: String {
        var lines = [
            "NetworkCore diagnostics",
            "generated: \(Self.timestamp(generatedAt))",
            "app: \(appVersion) (\(appBuild))",
            "system: \(systemVersion)",
            "connection: \(connection)",
            "outbound: \(outboundKind ?? "none")",
        ]
        if let lastDisconnectError = lastDisconnectError {
            lines.append("last disconnect error:")
            lines.append(lastDisconnectError)
        }
        if let health = health, !health.isEmpty {
            lines.append(health.hasSuffix("\n") ? String(health.dropLast()) : health)
        }
        guard let diagnostics = diagnostics else {
            lines.append("extension: not reachable")
            return lines.joined(separator: "\n")
        }
        lines.append(
            "runtime abi/schema/features: \(diagnostics.runtimeABIVersion)/\(diagnostics.runtimeSchemaVersion)/\(diagnostics.runtimeFeatureSetVersion)"
        )
        lines.append("extension memory: \(diagnostics.memoryFootprintBytes.map(Self.megabytes) ?? "unknown")")
        lines.append("extension memory peak: \(diagnostics.peakMemoryFootprintBytes.map(Self.megabytes) ?? "unknown")")
        lines.append("extension memory headroom: \(diagnostics.memoryAvailableBytes.map(Self.megabytes) ?? "unknown")")
        lines.append("extension uptime: \(diagnostics.uptimeSeconds.map(Self.duration) ?? "unknown")")
        lines.append("runtime status:")
        lines.append(diagnostics.runtimeStatus.map(Self.prettyJSON) ?? "none")
        lines.append("events:")
        if diagnostics.events.isEmpty {
            lines.append("none")
        }
        for event in diagnostics.events {
            lines.append("\(Self.timestamp(event.time)) \(event.message) [\(event.level.rawValue) \(event.module.rawValue)]")
        }
        lines.append("metrics:")
        lines.append(diagnostics.prometheusText.trimmingCharacters(in: .newlines))
        return lines.joined(separator: "\n")
    }

    /// Re-indents a JSON object with sorted keys; text that is not JSON comes back unchanged.
    public static func prettyJSON(_ text: String) -> String {
        guard let data = text.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data),
              let pretty = try? JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys]),
              let result = String(data: pretty, encoding: .utf8)
        else {
            return text
        }
        return result
    }

    public static func megabytes(_ bytes: UInt64) -> String {
        String(format: "%.1f MB", Double(bytes) / 1_048_576)
    }

    public static func duration(_ seconds: Double) -> String {
        let total = Int(seconds.rounded(.down))
        let hours = total / 3600
        let minutes = (total % 3600) / 60
        let secs = total % 60
        return hours > 0 ? "\(hours)h \(minutes)m \(secs)s" : minutes > 0 ? "\(minutes)m \(secs)s" : "\(secs)s"
    }

    public static func timestamp(_ date: Date) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter.string(from: date)
    }
}
