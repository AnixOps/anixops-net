import Foundation

/// A named set of destination rewrites (`TrafficRedirects`). With `direct`, its connections leave past the node and
/// the rules (the engine's `,direct` suffix).
public struct TestEnvironment: Codable, Equatable, Identifiable {
    public var id: UUID
    public var name: String
    public var direct: Bool
    public var entries: [TrafficRedirects.Entry]

    public init(id: UUID = UUID(), name: String, direct: Bool = true, entries: [TrafficRedirects.Entry] = []) {
        self.id = id
        self.name = name
        self.direct = direct
        self.entries = entries
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(UUID.self, forKey: .id)
        name = try container.decode(String.self, forKey: .name)
        direct = try container.decodeIfPresent(Bool.self, forKey: .direct) ?? true
        entries = try container.decodeIfPresent([TrafficRedirects.Entry].self, forKey: .entries) ?? []
    }

    /// The lines the engine gets while this environment is active: the enabled entries it takes, in order.
    public var lines: [String] {
        let lines = TrafficRedirects(entries: entries).lines
        return direct ? lines.map { "\($0),direct" } : lines
    }
}

/// The test environments, at most one of them active, as the desktop clients keep them
/// (`desktop_dns::environments`). The app keeps them in `redirect-environments.json`, apart from `redirects.json`.
/// The tunnel profile carries the active environment's lines before the user's own redirects
/// (`TunnelProfileKeys.redirects`), so the extension needs nothing else.
public struct TestEnvironments: Codable, Equatable {
    /// Longest environment name, in characters.
    public static let maxNameLength = 64

    public var environments: [TestEnvironment]
    /// The id of the environment in use.
    public var active: UUID?

    public init(environments: [TestEnvironment] = [], active: UUID? = nil) {
        self.environments = environments
        self.active = active
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        environments = try container.decodeIfPresent([TestEnvironment].self, forKey: .environments) ?? []
        active = try container.decodeIfPresent(UUID.self, forKey: .active)
    }

    public var activeEnvironment: TestEnvironment? {
        environments.first { $0.id == active }
    }

    // MARK: - Lines

    /// The engine's `redirects`: the active environment's lines, then those of `standalone`.
    public func lines(standalone: TrafficRedirects) -> [String] {
        Array(((activeEnvironment?.lines ?? []) + standalone.lines).prefix(TrafficRedirects.maxEntries))
    }

    /// Refuses a state that would give the engine more than `TrafficRedirects.maxEntries` lines.
    public func checkRoom(standalone: TrafficRedirects) throws {
        guard (activeEnvironment?.lines.count ?? 0) + standalone.lines.count <= TrafficRedirects.maxEntries else {
            throw TrafficRedirectsError.tooMany
        }
    }

    /// The tunnel profile value under `TunnelProfileKeys.redirects`; nil when no line is on.
    public func profileValue(standalone: TrafficRedirects) throws -> Data? {
        let lines = lines(standalone: standalone)
        return lines.isEmpty ? nil : try JSONEncoder().encode(lines)
    }

    /// What the active environment's entries did, by entry id. `counted` is the engine's `redirects` answer: the
    /// user's lines (those without a plugin) come first and in the order given, so they are matched by position.
    /// Empty when the engine does not run the saved lines.
    public func status(
        standalone: TrafficRedirects, counted: [RuntimeControl.RedirectCounts.Line]
    ) -> [UUID: RuntimeControl.RedirectCounts.Line] {
        guard let environment = activeEnvironment else {
            return [:]
        }
        let rows = counted.filter { $0.plugin == nil }
        guard rows.count == lines(standalone: standalone).count else {
            return [:]
        }
        let entries = environment.entries.filter { $0.enabled && $0.isValid }
        return Dictionary(zip(entries.map(\.id), rows), uniquingKeysWith: { first, _ in first })
    }

    // MARK: - Editing

    /// With a new, empty environment; also its id.
    public func creating(name: String, direct: Bool = true) throws -> (environments: TestEnvironments, id: UUID) {
        let environment = TestEnvironment(name: try Self.checkedName(name), direct: direct)
        var copy = self
        copy.environments.append(environment)
        return (copy, environment.id)
    }

    public func renaming(_ id: UUID, to name: String) throws -> TestEnvironments {
        let name = try Self.checkedName(name)
        return try changing(id) { $0.name = name }
    }

    /// Without the environment `id`; deleting the active one leaves none active.
    public func deleting(_ id: UUID) throws -> TestEnvironments {
        try find(id)
        var copy = self
        copy.environments.removeAll { $0.id == id }
        if copy.active == id {
            copy.active = nil
        }
        return copy
    }

    public func settingDirect(_ id: UUID, _ direct: Bool) throws -> TestEnvironments {
        try changing(id) { $0.direct = direct }
    }

    /// Adds an entry from the editor's fields, or replaces the entry `replacing`, as `TrafficRedirects.adding` does.
    public func adding(
        to id: UUID,
        source: String,
        ports: String,
        network: TrafficRedirects.Network,
        target: String,
        replacing: UUID? = nil
    ) throws -> TestEnvironments {
        try changing(id) { environment in
            environment.entries = try TrafficRedirects(entries: environment.entries).adding(
                source: source, ports: ports, network: network, target: target, replacing: replacing
            ).entries
        }
    }

    /// With the entry `entryID` switched on or off.
    public func setting(_ entryID: UUID, enabled: Bool, in id: UUID) throws -> TestEnvironments {
        try changing(id) { environment in
            if let index = environment.entries.firstIndex(where: { $0.id == entryID }) {
                environment.entries[index].enabled = enabled
            }
        }
    }

    public func removing(_ entryID: UUID, from id: UUID) throws -> TestEnvironments {
        try changing(id) { environment in
            environment.entries.removeAll { $0.id == entryID }
        }
    }

    /// With a removed `entry` back at `index`, for undo.
    public func restoring(_ entry: TrafficRedirects.Entry, at index: Int, in id: UUID) throws -> TestEnvironments {
        try changing(id) { environment in
            if !environment.entries.contains(where: { $0.id == entry.id }) {
                environment.entries.insert(entry, at: min(max(index, 0), environment.entries.count))
            }
        }
    }

    /// With `id` in use, or none.
    public func activating(_ id: UUID?) throws -> TestEnvironments {
        if let id {
            try find(id)
        }
        var copy = self
        copy.active = id
        return copy
    }

    /// With the redirect added to the environment `id`, or to a new one called `name` when `id` is nil, and that
    /// environment in use. One value to save, so that a refusal leaves nothing half done.
    public func redirecting(
        into id: UUID?,
        name: String,
        source: String,
        ports: String,
        network: TrafficRedirects.Network,
        target: String
    ) throws -> TestEnvironments {
        var next = self
        let environment: UUID
        if let id {
            environment = id
        } else {
            let made = try creating(name: name)
            next = made.environments
            environment = made.id
        }
        return try next
            .adding(to: environment, source: source, ports: ports, network: network, target: target)
            .activating(environment)
    }

    private func find(_ id: UUID) throws {
        guard environments.contains(where: { $0.id == id }) else {
            throw TestEnvironmentsError.missing
        }
    }

    private func changing(
        _ id: UUID, _ change: (inout TestEnvironment) throws -> Void
    ) throws -> TestEnvironments {
        guard let index = environments.firstIndex(where: { $0.id == id }) else {
            throw TestEnvironmentsError.missing
        }
        var copy = self
        try change(&copy.environments[index])
        return copy
    }

    static func checkedName(_ name: String) throws -> String {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name.unicodeScalars.count <= maxNameLength,
              !name.unicodeScalars.contains(where: { $0.properties.generalCategory == .control })
        else {
            throw TestEnvironmentsError.invalidName
        }
        return name
    }

    // MARK: - Storage

    public static var defaultURL: URL {
        get throws {
            try FileManager.default
                .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
                .appendingPathComponent("redirect-environments.json")
        }
    }

    /// None when nothing was saved; throws when the file cannot be read or understood. A change starts from this, so
    /// that such a file is never taken for an empty one and overwritten.
    public static func load(from url: URL) throws -> TestEnvironments {
        guard FileManager.default.fileExists(atPath: url.path) else {
            return TestEnvironments()
        }
        return try JSONDecoder().decode(TestEnvironments.self, from: Data(contentsOf: url))
    }

    public func save(to url: URL) throws {
        try JSONEncoder().encode(self).write(to: url, options: [.atomic])
    }
}

/// Why a change to the environments was refused.
public enum TestEnvironmentsError: Error, Equatable {
    case invalidName
    case missing
    /// The tunnel profile could not be saved with the change, which was undone.
    case notApplied

    public var message: String {
        switch self {
        case .invalidName:
            return String(localized: "环境名称应为 1–64 个字符")
        case .missing:
            return String(localized: "该环境已不存在")
        case .notApplied:
            return String(localized: "无法保存测试环境")
        }
    }
}

/// What a connection matches when it is sent to a test server: the editor's fields without a new target.
public struct ConnectionRedirectMatch: Equatable {
    public let source: String
    public let ports: String
    public let network: TrafficRedirects.Network

    /// From a connection's target (`host`, `host:port`, `[v6]:port` or a bare IPv6 address) and its network; nil
    /// when the target cannot be matched.
    public init?(target: String, network: String) {
        let (address, port) = TrafficRedirects.splitPort(target.trimmingCharacters(in: .whitespaces))
        // A comma or a slash would be read as a typed rule or a network.
        guard !address.isEmpty, !address.contains(","), !address.contains("/") else {
            return nil
        }
        var source = address
        if !DnsSettings.isAddress(address) {
            source = TrafficRedirects.normalizedRuleDomain(address)
        }
        let ports = port.map { String($0) } ?? ""
        let network = TrafficRedirects.Network(rawValue: network.lowercased()) ?? .any
        guard (try? TrafficRedirects.match(source: source, ports: ports, network: network)) != nil else {
            return nil
        }
        self.source = source
        self.ports = ports
        self.network = network
    }

    /// The fields as a line of text, such as `game.example.com:7000 UDP`.
    public var summary: String {
        var text = source
        if !ports.isEmpty {
            text = source.contains(":") ? "[\(source)]:\(ports)" : "\(source):\(ports)"
        }
        return network == .any ? text : "\(text) \(network.rawValue.uppercased())"
    }
}

/// The TCP destination a connection test of an entry uses.
public struct RedirectProbeTarget: Equatable {
    public let host: String
    public let port: UInt16

    public init(host: String, port: UInt16) {
        self.host = host
        self.port = port
    }
}

extension TrafficRedirects {
    /// `host`, `host:port`, `[v6]`, `[v6]:port` or a bare IPv6 address, taken apart.
    static func splitPort(_ text: String) -> (host: String, port: UInt16?) {
        if text.hasPrefix("["), let close = text.firstIndex(of: "]") {
            let after = text[text.index(after: close)...]
            let port = after.hasPrefix(":") ? UInt16(after.dropFirst()) : nil
            return (String(text[text.index(after: text.startIndex)..<close]), port)
        }
        let pieces = text.split(separator: ":", omittingEmptySubsequences: false)
        guard pieces.count == 2 else {
            return (text, nil)
        }
        return (String(pieces[0]), UInt16(pieces[1]))
    }
}

extension TrafficRedirects.Entry {
    /// The entry takes UDP only, which cannot be tested.
    public var isUDPOnly: Bool {
        if let fields = TrafficRedirects.fields(of: self) {
            return fields.network == .udp
        }
        return match.contains("PROTOCOL,UDP")
    }

    /// The target's host and port; what it leaves open is taken from the matched address and single port. Nil for
    /// UDP only, or when no host and port can be told.
    public var probeTarget: RedirectProbeTarget? {
        let split = TrafficRedirects.splitPort(target)
        let fields = TrafficRedirects.fields(of: self)
        var host: String? = split.host.isEmpty ? nil : split.host
        if host == nil, let source = fields?.source, !source.isEmpty, !source.contains(","), !source.contains("/") {
            host = source
        }
        let port = split.port ?? fields.flatMap { UInt16($0.ports) }
        guard !isUDPOnly, let host, let port, port > 0 else {
            return nil
        }
        return RedirectProbeTarget(host: host, port: port)
    }
}
