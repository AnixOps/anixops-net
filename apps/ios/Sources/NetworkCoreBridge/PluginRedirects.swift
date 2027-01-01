import Foundation

/// A plugin's `[Redirect]` rules as the engine config takes them (`plugin_redirects`): only the lines the user was
/// shown and allowed, under the plugin's name.
public struct PluginRedirectEntry: Codable, Equatable {
    /// The engine takes a label of at most this many UTF-8 bytes.
    static let maxLabelBytes = 128

    public var plugin: String
    public var lines: [String]

    public init(plugin: String, lines: [String]) {
        self.plugin = plugin
        self.lines = lines
    }

    /// `name` cut to what the engine accepts.
    static func label(_ name: String) -> String {
        var label = ""
        for character in name {
            guard label.utf8.count + String(character).utf8.count <= maxLabelBytes else {
                break
            }
            label.append(character)
        }
        return label.isEmpty ? "plugin" : label
    }

    /// `entries` cut to what fits beside `used` user lines: the engine takes 256 lines together and refuses the whole
    /// config over it. The user's own lines come first.
    public static func fitting(_ entries: [PluginRedirectEntry], used: Int) -> [PluginRedirectEntry] {
        var room = max(TrafficRedirects.maxEntries - used, 0)
        var fitted: [PluginRedirectEntry] = []
        for entry in entries {
            let lines = Array(entry.lines.prefix(room))
            room -= lines.count
            if !lines.isEmpty {
                fitted.append(PluginRedirectEntry(plugin: entry.plugin, lines: lines))
            }
        }
        return fitted
    }

    /// The tunnel profile value under `TunnelProfileKeys.pluginRedirects`; nil when there is nothing to apply.
    public static func profileValue(_ entries: [PluginRedirectEntry]) -> Data? {
        // Sorted keys: the app compares the value with the saved one to know whether to reconnect.
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return entries.isEmpty ? nil : try? encoder.encode(entries)
    }

    public static func entries(fromProfileValue value: Data?) -> [PluginRedirectEntry] {
        value.flatMap { try? JSONDecoder().decode([PluginRedirectEntry].self, from: $0) } ?? []
    }
}

/// One allowed or waiting rule as the redirects page lists it.
public struct PluginRedirectRow: Equatable, Identifiable {
    public let id: Int
    public let plugin: String
    public let match: String
    public let to: String
    /// Left out because the user's rules and earlier plugins reach the 256-line limit.
    public let overLimit: Bool
}

extension MitmPlugin {
    /// The `[Redirect]` rules the kernel's import found.
    public var redirects: [MitmPluginInspection.Redirect] {
        inspection?.redirects ?? []
    }

    /// Whether the user allowed exactly the rules the plugin has now; a changed list asks again.
    public var redirectsApproved: Bool {
        !redirects.isEmpty && approvedRedirects == redirects.map(\.rule)
    }
}

extension MitmPluginLibrary {
    private var redirectingPlugins: [MitmPlugin] {
        plugins.filter { $0.isEnabled && $0.redirectsApproved }
    }

    /// What the tunnel profile carries: the allowed rules of the enabled plugins, whether HTTPS decryption is on or not.
    public var pluginRedirectEntries: [PluginRedirectEntry] {
        redirectingPlugins.map {
            PluginRedirectEntry(plugin: PluginRedirectEntry.label($0.name), lines: $0.redirects.map(\.rule))
        }
    }

    /// The same rules as rows, after `used` user lines.
    public func pluginRedirectRows(used: Int) -> [PluginRedirectRow] {
        let rules = redirectingPlugins.flatMap { plugin in
            plugin.redirects.map { (name: plugin.name, rule: $0) }
        }
        return rules.enumerated().map { index, item in
            PluginRedirectRow(
                id: index, plugin: item.name, match: item.rule.match, to: item.rule.to,
                overLimit: used + index >= TrafficRedirects.maxEntries
            )
        }
    }
}
