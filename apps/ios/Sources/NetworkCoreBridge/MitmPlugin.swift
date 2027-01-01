import Foundation

/// One imported Loon plugin. The text is kept as imported; the packet tunnel's runtime translates and merges
/// the enabled plugins (`mitm_policy::loon_plugin` in Rust). The summary here is only for the list in the app.
public struct MitmPlugin: Codable, Equatable, Identifiable {
    /// Largest plugin text accepted from a file or the clipboard.
    public static let maxBytes = 8 * 1024 * 1024

    public var id: UUID
    public var name: String
    public var text: String
    public var isEnabled: Bool
    /// Where a remote plugin was downloaded from; relative `script-path`s resolve against it.
    public var sourceURL: URL?
    /// The kernel's import of `text`, when the app could run it. Plugins saved before it existed have none until
    /// the app inspects them again.
    public var inspection: MitmPluginInspection?
    /// The `[Redirect]` rules the user was shown and allowed (`redirectsApproved`).
    public var approvedRedirects: [String]?

    public init(
        text: String,
        fallbackName: String = String(localized: "未命名插件"),
        sourceURL: URL? = nil,
        id: UUID = UUID(),
        inspection: MitmPluginInspection? = nil
    ) throws {
        if text.utf8.count > Self.maxBytes {
            throw MitmPluginError.tooLarge
        }
        let summary = Self.summarize(text)
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            throw MitmPluginError.empty
        }
        if let inspection {
            if !inspection.appliesAnything {
                throw MitmPluginError.nothingToApply
            }
        } else if summary.rewriteLines + summary.scriptLines == 0, summary.hostnames.isEmpty {
            throw MitmPluginError.nothingToApply
        }
        self.id = id
        self.inspection = inspection
        name = inspection?.name ?? summary.name ?? fallbackName
        self.text = text
        isEnabled = true
        self.sourceURL = sourceURL
    }

    /// Every `script-path` the plugin runs, in order and without repeats: from the kernel's import when there is
    /// one (it also finds the scripts of Quantumult X rewrites and Surge modules), else from the `[Script]` lines.
    public var scriptReferences: [MitmScriptReference] {
        if let inspection {
            var seen: Set<String> = []
            return inspection.resources
                .filter { $0.kind == MitmPluginInspection.Resource.script && seen.insert($0.url).inserted }
                .map { MitmScriptReference(path: $0.url, tag: nil, base: sourceURL) }
        }
        var references: [MitmScriptReference] = []
        var inScript = false
        for rawLine in text.components(separatedBy: .newlines) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("["), line.hasSuffix("]") {
                inScript = line.dropFirst().dropLast().trimmingCharacters(in: .whitespaces).lowercased() == "script"
                continue
            }
            guard inScript, !line.hasPrefix("#"), let path = Self.attribute("script-path", in: line) else {
                continue
            }
            if !references.contains(where: { $0.path == path }) {
                references.append(
                    MitmScriptReference(path: path, tag: Self.attribute("tag", in: line), base: sourceURL)
                )
            }
        }
        return references
    }

    /// Remote `[Map Local]` bodies the plugin serves, as written in it. Known only from the kernel's import.
    public var dataReferences: [MitmScriptReference] {
        var seen: Set<String> = []
        return (inspection?.resources ?? [])
            .filter { $0.kind == MitmPluginInspection.Resource.mapLocalData && seen.insert($0.url).inserted }
            .map { MitmScriptReference(path: $0.url, tag: nil, base: sourceURL) }
    }

    /// The value of `name=value` (or `name = value`) in a comma-separated script line. The first item also holds
    /// the type and pattern, so the attribute may start at any word of an item.
    static func attribute(_ name: String, in line: String) -> String? {
        for item in line.split(separator: ",") {
            let words = item.split(separator: " ", omittingEmptySubsequences: true).map(String.init)
            for (index, word) in words.enumerated() {
                let candidate = words[index...].joined(separator: " ")
                guard word.lowercased().hasPrefix(name) else {
                    continue
                }
                let rest = candidate.dropFirst(name.count).trimmingCharacters(in: .whitespaces)
                guard rest.hasPrefix("=") else {
                    continue
                }
                let value = rest.dropFirst().trimmingCharacters(in: CharacterSet(charactersIn: " \"'"))
                return value.isEmpty ? nil : value
            }
        }
        return nil
    }

    public var summary: MitmPluginSummary {
        Self.summarize(text)
    }

    /// Hosts the plugin decrypts, lower-cased, without exclusions: from the kernel's import when there is one, which
    /// also reads Quantumult X snippets without section headers, commented headers (`#[mitm]`) and Surge's
    /// `force-http-engine-hosts`, and leaves out a hostname line the engine drops; from the `[MITM]` section of the
    /// text until the plugin is inspected.
    public var decryptedHostnames: [String] {
        guard let inspection else {
            return summary.hostnames
        }
        return Self.unique(inspection.hostnames)
    }

    /// Hosts the plugin never decrypts (`-host` items), lower-cased and without the `-`, from the same source as
    /// `decryptedHostnames`.
    public var excludedHostnames: [String] {
        guard let inspection else {
            return summary.excludedHostnames
        }
        return Self.unique(inspection.excludedHostnames)
    }

    /// What the plugin list says about the plugin, counted as the engine imports it when the kernel inspected it.
    public var counts: MitmPluginCounts {
        guard let inspection else {
            let summary = summary
            return MitmPluginCounts(
                hostnames: summary.hostnames.count,
                scripts: summary.scriptLines,
                source: .sections(rewriteLines: summary.rewriteLines, ruleLines: summary.ruleLines)
            )
        }
        let scripts = Set(inspection.resources.filter { $0.kind == MitmPluginInspection.Resource.script }.map(\.url))
        return MitmPluginCounts(
            hostnames: decryptedHostnames.count,
            scripts: scripts.count,
            source: .kernel(
                appliedLines: inspection.lines.supported + inspection.lines.partial,
                unsupportedLines: inspection.lines.unsupported
            )
        )
    }

    private static func unique(_ hosts: [String]) -> [String] {
        var seen: Set<String> = []
        return hosts
            .map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
            .filter { !$0.isEmpty && seen.insert($0).inserted }
    }

    /// Reads `#!name`, the `[MITM] hostname` list and how many lines each kind of section holds.
    public static func summarize(_ text: String) -> MitmPluginSummary {
        var summary = MitmPluginSummary()
        var section = ""
        for rawLine in text.components(separatedBy: .newlines) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            if line.isEmpty {
                continue
            }
            if line.hasPrefix("#!") {
                let meta = line.dropFirst(2)
                if let equals = meta.firstIndex(of: "="),
                   meta[..<equals].trimmingCharacters(in: .whitespaces).lowercased() == "name"
                {
                    let value = meta[meta.index(after: equals)...].trimmingCharacters(in: .whitespaces)
                    if !value.isEmpty {
                        summary.name = value
                    }
                }
                continue
            }
            if line.hasPrefix("#") || line.hasPrefix(";") || line.hasPrefix("//") {
                continue
            }
            if line.hasPrefix("["), line.hasSuffix("]") {
                section = line.dropFirst().dropLast().trimmingCharacters(in: .whitespaces).lowercased()
                continue
            }
            switch section {
            case "rewrite", "url rewrite", "remote rewrite", "header rewrite", "remote header rewrite",
                 "body rewrite", "remote body rewrite", "map local":
                summary.rewriteLines += 1
            case "script":
                summary.scriptLines += 1
            case "rule":
                summary.ruleLines += 1
            case "mitm":
                guard let equals = line.firstIndex(of: "="),
                      line[..<equals].trimmingCharacters(in: .whitespaces).lowercased() == "hostname"
                else {
                    continue
                }
                for item in line[line.index(after: equals)...].split(separator: ",") {
                    var host = item.trimmingCharacters(in: .whitespaces)
                    for marker in ["%APPEND%", "%INSERT%"] where host.uppercased().hasPrefix(marker) {
                        host = String(host.dropFirst(marker.count)).trimmingCharacters(in: .whitespaces)
                    }
                    if let first = host.first, first == "-" || first == "!" {
                        let excluded = host.dropFirst().trimmingCharacters(in: .whitespaces).lowercased()
                        if !excluded.isEmpty, !summary.excludedHostnames.contains(excluded) {
                            summary.excludedHostnames.append(excluded)
                        }
                    } else if !host.isEmpty, !summary.hostnames.contains(host.lowercased()) {
                        summary.hostnames.append(host.lowercased())
                    }
                }
            case "plugin" where summary.name == nil:
                if let equals = line.firstIndex(of: "="),
                   line[..<equals].trimmingCharacters(in: .whitespaces).lowercased() == "name"
                {
                    let value = line[line.index(after: equals)...].trimmingCharacters(in: .whitespaces)
                    summary.name = value.isEmpty ? nil : value
                }
            default:
                continue
            }
        }
        return summary
    }
}

/// The numbers the plugin list shows for one plugin.
public struct MitmPluginCounts: Equatable {
    public enum Source: Equatable {
        /// The kernel's import: lines the engine applies (fully or in part) and lines it does not support.
        case kernel(appliedLines: Int, unsupportedLines: Int)
        /// Read from Loon section names, for a plugin not inspected yet.
        case sections(rewriteLines: Int, ruleLines: Int)
    }

    public var hostnames: Int
    public var scripts: Int
    public var source: Source

    public init(hostnames: Int, scripts: Int, source: Source) {
        self.hostnames = hostnames
        self.scripts = scripts
        self.source = source
    }
}

public struct MitmPluginSummary: Equatable {
    public var name: String?
    /// Hosts the plugin decrypts, lower-cased, without exclusions.
    public var hostnames: [String] = []
    /// Hosts the plugin never decrypts (`-host` items), lower-cased, without the `-`.
    public var excludedHostnames: [String] = []
    /// URL, header and body rewrites and Map Local lines.
    public var rewriteLines = 0
    /// `[Script]` lines. A script runs only after the user allows it (`MitmScriptLibrary`).
    public var scriptLines = 0
    /// `[Rule]` lines. Routing rules from plugins are not applied on iOS yet.
    public var ruleLines = 0
}

public enum MitmPluginError: Error, Equatable {
    case empty
    case tooLarge
    case nothingToApply
    /// The enabled plugins together would exceed what the tunnel accepts.
    case libraryFull
}

/// The plugins the user imported and the master switch, saved as JSON in the app's Application Support folder.
/// Only the containing app reads this file; the tunnel gets the enabled texts through the tunnel profile.
public struct MitmPluginLibrary: Codable, Equatable {
    /// Matches `MAX_POLICY_BYTES` in the kernel's engine-embedded mitm module (`EngineBudget`), shared with the debug
    /// mappings' generated plugin.
    public static let maxActiveBytes = EngineBudget.maxDecryptionBytes

    public var isEnabled = false
    public private(set) var plugins: [MitmPlugin] = []

    public init() {}

    /// Texts handed to the tunnel: nothing while the master switch is off.
    public var activeTexts: [String] {
        isEnabled ? plugins.filter(\.isEnabled).map(\.text) : []
    }

    /// Adds `plugin`, enabled; `reserving` is what the debug mappings' plugin takes of the same budget
    /// (`DebugMappings.pluginBytes`).
    public mutating func add(_ plugin: MitmPlugin, reserving: Int = 0) throws {
        var next = self
        next.plugins.append(plugin)
        try next.checkBudget(reserving: reserving)
        self = next
    }

    /// Turns a plugin on or off. Only turning one on is checked against the budget: turning off always works, even
    /// for plugins an earlier version left over it.
    public mutating func setEnabled(_ enabled: Bool, for id: UUID, reserving: Int = 0) throws {
        guard let index = plugins.firstIndex(where: { $0.id == id }) else {
            return
        }
        var next = self
        next.plugins[index].isEnabled = enabled
        if enabled, !plugins[index].isEnabled {
            try next.checkBudget(reserving: reserving)
        }
        self = next
    }

    /// Allows the rules `id` has now (`rules`, the ones the user was shown), or withdraws the permission with an
    /// empty list. Rules that are no longer the plugin's leave it as it was.
    public mutating func approveRedirects(_ rules: [String], for id: UUID) {
        guard let index = plugins.firstIndex(where: { $0.id == id }) else {
            return
        }
        if rules.isEmpty {
            plugins[index].approvedRedirects = nil
        } else if rules == plugins[index].redirects.map(\.rule) {
            plugins[index].approvedRedirects = rules
        }
    }

    public mutating func remove(_ id: UUID) {
        plugins.removeAll { $0.id == id }
    }

    /// Fills in the kernel's import for plugins saved without one. Returns whether any changed.
    public mutating func inspectMissing(_ inspect: (String) -> MitmPluginInspection?) -> Bool {
        var changed = false
        // Also plugins inspected before the kernel listed `[Redirect]` rules.
        for index in plugins.indices where plugins[index].inspection?.redirects == nil {
            if var inspection = inspect(plugins[index].text) {
                // Listed once means looked at: this does not inspect it again.
                inspection.redirects = inspection.redirects ?? []
                plugins[index].inspection = inspection
                changed = true
            }
        }
        return changed
    }

    /// Remote `[Map Local]` bodies of the plugins handed to the tunnel, without repeats.
    public var activeDataReferences: [MitmScriptReference] {
        guard isEnabled else {
            return []
        }
        var seen: Set<String> = []
        return plugins.filter(\.isEnabled).flatMap(\.dataReferences).filter { seen.insert($0.path).inserted }
    }

    /// Remote `[Map Local]` bodies any imported plugin names.
    public var allDataPaths: Set<String> {
        Set(plugins.flatMap(\.dataReferences).map(\.path))
    }

    /// The enabled plugins' bytes, whatever the master switch says, as the engine counts them.
    public var enabledBytes: Int {
        EngineBudget.decryptionBytes(plugins.filter(\.isEnabled).map(\.text))
    }

    /// Throws `libraryFull` when the enabled plugins and `reserving` (the debug mappings' plugin) are over the
    /// engine's decryption budget.
    public func checkBudget(reserving: Int = 0) throws {
        if enabledBytes + reserving > Self.maxActiveBytes {
            throw MitmPluginError.libraryFull
        }
    }

    public static var defaultURL: URL {
        get throws {
            try FileManager.default
                .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
                .appendingPathComponent("mitm-plugins.json")
        }
    }

    public static func load(from url: URL) throws -> MitmPluginLibrary {
        guard FileManager.default.fileExists(atPath: url.path) else {
            return MitmPluginLibrary()
        }
        return try JSONDecoder().decode(MitmPluginLibrary.self, from: Data(contentsOf: url))
    }

    public func save(to url: URL) throws {
        try JSONEncoder().encode(self).write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    /// The tunnel profile value under `TunnelProfileKeys.mitmPlugins`.
    public static func profileValue(_ texts: [String]) throws -> Data {
        try ProfileCompression.pack(JSONEncoder().encode(texts))
    }

    public static func texts(fromProfileValue value: Data?) -> [String] {
        value.flatMap(ProfileCompression.unpack).flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
    }
}

/// A `script-path` in a plugin. `path` is the text as written, which is how the runtime looks the script up;
/// `url` is where the app downloads it from, `nil` when it is not an `https` URL (or a path relative to a
/// remote plugin's address).
public struct MitmScriptReference: Equatable, Hashable {
    public var path: String
    public var tag: String?
    public var url: URL?

    public init(path: String, tag: String?, base: URL?) {
        self.path = path
        self.tag = tag
        let resolved = URL(string: path, relativeTo: base)?.absoluteURL
        url = resolved?.scheme?.lowercased() == "https" ? resolved : nil
    }
}
