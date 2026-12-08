using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>
/// The tabs of the settings window, in order, as the macOS Settings has them. The ids are what
/// <c>--settings-tab</c> takes. The same as the Linux window's apps/linux-native/src/settings.rs.
/// </summary>
public static class SettingsTabs
{
    public const string General = "general";
    public const string Network = "network";
    public const string Appearance = "appearance";
    public const string Notifications = "notifications";
    public const string Privacy = "privacy";
    public const string Advanced = "advanced";

    public static readonly IReadOnlyList<string> All = [General, Network, Appearance, Notifications, Privacy, Advanced];

    /// <summary>The wording id of a tab's name.</summary>
    public static string Wording(string tab) => "settings.tab." + (All.Contains(tab) ? tab : General);

    /// <summary>The Segoe Fluent Icons glyph of a tab.</summary>
    public static string Glyph(string tab) => tab switch
    {
        Network => "",
        Appearance => "",
        Notifications => "",
        Privacy => "",
        Advanced => "\uEC7A",
        _ => "\uE713",
    };
}

/// <summary>What to do on a kind of network.</summary>
public enum WifiAction
{
    Connect,
    Disconnect,
    Ignore,
}

/// <summary>One Wi-Fi network by name and what to do on it.</summary>
public sealed record WifiRule(string Ssid, WifiAction Action);

/// <summary>What the user changed in the Wi-Fi rules.</summary>
public abstract record OnDemandEdit
{
    public sealed record Enabled(bool On) : OnDemandEdit;
    public sealed record OtherWifi(WifiAction Action) : OnDemandEdit;
    public sealed record Other(WifiAction Action) : OnDemandEdit;
    public sealed record Add(string Ssid, WifiAction Action) : OnDemandEdit;
    public sealed record Set(string Ssid, WifiAction Action) : OnDemandEdit;
    public sealed record Remove(string Ssid) : OnDemandEdit;
}

/// <summary>
/// The settings the core holds, read from its answers, and the commands that change them. The login entry, connecting on
/// launch and blocking QUIC (<c>runtime_snapshot</c>, changed by <c>save_preferences</c> and <c>set_block_quic</c>), the
/// notification switches (<c>notification_settings</c>), the Wi-Fi rules (<c>on_demand_settings</c>), crash reports, the
/// metrics endpoint and the install check (<c>health_status</c>, <c>set_crash_reports</c>, <c>set_metrics</c>). The colour
/// scheme and the language are the window's own (<see cref="UiPrefs"/>).
/// </summary>
public static class Settings
{
    public const string Snapshot = "runtime_snapshot";
    public const string Health = "health_status";
    public const string Notifications = "notification_settings";
    public const string OnDemand = "on_demand_settings";
    public const string SavePreferences = "save_preferences";
    public const string SetBlockQuic = "set_block_quic";
    public const string SetCrashReports = "set_crash_reports";
    public const string SetMetrics = "set_metrics";
    public const string Validate = "validate_configuration";
    public const string Restart = "restart_service";
    public const string Restore = "restore_network_settings";
    public const string AgentAccessRead = "agent_access";
    public const string SetAgentAccess = "set_agent_access";
    public const string AgentAccessLog = "agent_access_log";
    public const string ClearAgentAccessLog = "clear_agent_access_log";

    /// <summary>The full text of the terms and of the privacy policy, in the public repository.</summary>
    public const string TermsUrl = "https://github.com/AnixOps/anixops-net/blob/main/TERMS.md";
    public const string PrivacyUrl = "https://github.com/AnixOps/anixops-net/blob/main/PRIVACY.md";

    /// <summary>The actions in the order the pop-up offers them.</summary>
    public static readonly IReadOnlyList<WifiAction> Actions = [WifiAction.Connect, WifiAction.Disconnect, WifiAction.Ignore];

    public static string ActionName(WifiAction action) => action switch
    {
        WifiAction.Disconnect => "disconnect",
        WifiAction.Ignore => "ignore",
        _ => "connect",
    };

    public static WifiAction ParseAction(string? name) => name switch
    {
        "disconnect" => WifiAction.Disconnect,
        "ignore" => WifiAction.Ignore,
        _ => WifiAction.Connect,
    };

    public static string ActionWording(WifiAction action) => action switch
    {
        WifiAction.Disconnect => "overview.disconnect",
        WifiAction.Ignore => "settings.on_demand.keep",
        _ => "overview.connect",
    };

    /// <summary>The language's own name, for the language picker.</summary>
    public static string LanguageName(string language) => language switch
    {
        Strings.Chinese => "简体中文",
        Strings.TraditionalChinese => "繁體中文",
        _ => "English",
    };

    /// <summary>A Wi-Fi name the core takes: 1 to 32 bytes, not only space.</summary>
    public static bool SsidValid(string ssid) =>
        !string.IsNullOrWhiteSpace(ssid) && System.Text.Encoding.UTF8.GetByteCount(ssid) <= 32;

    private static bool Flag(JsonElement answer, string name) =>
        answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.True;

    private static string? Line(JsonElement answer, string name) =>
        answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty(name, out var value)
            && value.ValueKind == JsonValueKind.String && value.GetString() is { Length: > 0 } text
                ? text
                : null;

    /// <summary>The sentence for the core's own words for its state; words it does not know are shown as they are.</summary>
    public static string CoreState(Strings strings, string label) => label switch
    {
        "Running" => strings["settings.state.running"],
        "Stopped" => strings["settings.state.stopped"],
        _ => label,
    };

    /// <summary>The sentence for the system proxy's state.</summary>
    public static string ProxyState(Strings strings, string label) => label switch
    {
        "Enabled" => strings["settings.state.enabled"],
        "Disabled" => strings["settings.state.disabled"],
        "Not used" => strings["settings.state.not_used"],
        "Unavailable" => strings["settings.state.unavailable"],
        _ => label,
    };

    /// <summary>The sentence for the install check.</summary>
    public static string IntegrityState(Strings strings, string state) => state switch
    {
        "verified" => strings["settings.integrity.verified"],
        "unverified" => strings["settings.integrity.unverified"],
        "damaged" => strings["settings.integrity.damaged"],
        "invalid" => strings["settings.integrity.invalid"],
        _ => strings["settings.integrity.checking"],
    };

    /// <summary>The startup time as a sentence, or a dash while the core has not measured it.</summary>
    public static string ColdStart(Strings strings, long? milliseconds) =>
        milliseconds is { } value ? strings.Format("settings.cold_start.value", value.ToString(CultureInfo.InvariantCulture)) : "–";

    /// <summary>What the core said to a check of the configuration, in the window's language.</summary>
    public static string ValidateResult(Strings strings, JsonElement answer)
    {
        string? Count(string name) =>
            answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("params", out var parameters)
                && parameters.ValueKind == JsonValueKind.Object && parameters.TryGetProperty(name, out var value)
                    ? value.ValueKind switch
                    {
                        JsonValueKind.String => value.GetString(),
                        JsonValueKind.Number => value.GetRawText(),
                        _ => null,
                    }
                    : null;
        if (Line(answer, "code") == "validate.supported" && Count("supported") is { } supported && Count("total") is { } total)
        {
            return strings.Format("settings.validate.result", supported, total);
        }
        return Line(answer, "message") ?? "";
    }

    /// <summary>The arguments that turn every kind of notification on or off, in the window's language.</summary>
    public static JsonElement NotificationArgs(string language, bool on) => JsonSerializer.SerializeToElement(new
    {
        update = new { scripts = on, connection = on, subscriptions = on, language },
        language,
    });

    /// <summary>The question that reads the switches without changing them.</summary>
    public static JsonElement NotificationAsk(string language) => JsonSerializer.SerializeToElement(new { language });

    /// <summary>On while any of the kinds is on; a kind the core does not name is on, as it is for the core.</summary>
    public static bool NotificationsOn(JsonElement answer) =>
        new[] { "scripts", "connection", "subscriptions" }.Any(key =>
            !(answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty(key, out var value) && value.ValueKind == JsonValueKind.False));

    private static JsonElement Enable(bool on) => new JsonObject { ["enabled"] = on }.Deserialize<JsonElement>();

    /// <summary>The arguments of <c>save_preferences</c>: both of the core's preferences, as the window shows them.</summary>
    public static JsonElement PreferenceArgs(
        bool startAfterLogin,
        bool autoConnect,
        bool autoUpdateSubscriptions,
        bool autoRecover,
        bool autoFastest) => new JsonObject
        {
            ["preferences"] = new JsonObject
            {
                ["startAfterLogin"] = startAfterLogin,
                ["autoConnect"] = autoConnect,
                ["autoSubscriptionRefresh"] = autoUpdateSubscriptions,
                ["autoRecoverCore"] = autoRecover,
                ["autoSelectFastestNode"] = autoFastest,
            },
        }.Deserialize<JsonElement>();

    /// <summary>The arguments of <c>set_metrics</c>.</summary>
    public static JsonElement MetricsArgs(bool on) => Enable(on);

    /// <summary>The arguments of <c>set_crash_reports</c>.</summary>
    public static JsonElement CrashReportArgs(bool on) => Enable(on);

    /// <summary>The arguments of <c>set_block_quic</c>.</summary>
    public static JsonElement BlockQuicArgs(bool on) => Enable(on);

    /// <summary>The wording id of a level of request content, or the narrowest for one that is not known.</summary>
    public static string AgentContentWording(string level) => level switch
    {
        "headers" => "settings.agent_content.headers",
        "bodies" => "settings.agent_content.bodies",
        _ => "settings.agent_content.summary",
    };

    /// <summary>The wording id of what came of one request of an AI tool.</summary>
    public static string AgentOutcomeWording(string outcome) => outcome switch
    {
        "allowed" => "settings.agent_log.outcome.allowed",
        "granted" => "settings.agent_log.outcome.granted",
        "denied" => "settings.agent_log.outcome.denied",
        "no_answer" => "settings.agent_log.outcome.no_answer",
        _ => "settings.agent_log.outcome.refused",
    };

    /// <summary>
    /// The configuration to give an AI tool: the program that serves it, by its full path (docs/mcp-desktop.md). It is made
    /// from the window's own path alone, and the path is written as JSON text, so a backslash or a quote in it is escaped.
    /// </summary>
    public static string AgentConfiguration(string toolPath)
    {
        var command = JsonSerializer.Serialize(toolPath, new JsonSerializerOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping });
        return "{\n  \"mcpServers\": {\n    \"anixops-net\": {\n      \"command\": " + command + "\n    }\n  }\n}";
    }

    /// <summary>When a request was made, as the access log shows it: month, day and time, in the zone given (the user's, by default).</summary>
    public static string AgentLogTime(long atMs, TimeZoneInfo? zone = null) =>
        TimeZoneInfo.ConvertTime(DateTimeOffset.FromUnixTimeMilliseconds(atMs), zone ?? TimeZoneInfo.Local)
            .ToString("MM-dd HH:mm:ss", CultureInfo.InvariantCulture);

    internal static bool ReadFlag(JsonElement answer, string name) => Flag(answer, name);

    internal static string? ReadLine(JsonElement answer, string name) => Line(answer, name);
}

/// <summary>
/// What the user lets AI tools do, as the core holds it (<c>agent_access</c>; changed by <c>set_agent_access</c>). Off by
/// default. The core keeps one for the whole machine.
/// </summary>
/// <param name="Read">AI tools may read the client's state.</param>
/// <param name="Act">AI tools may ask for actions, each confirmed by the user.</param>
/// <param name="Content">How much of a captured request they see: <c>summary</c>, <c>headers</c> or <c>bodies</c>.</param>
public sealed record AgentAccess(bool Read, bool Act, string Content)
{
    /// <summary>The levels in the order the pop-up offers them.</summary>
    public static readonly IReadOnlyList<string> Levels = ["summary", "headers", "bodies"];

    /// <summary>Everything off, as the core starts.</summary>
    public static readonly AgentAccess Off = new(false, false, "summary");

    public static AgentAccess From(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object)
        {
            return Off;
        }
        var content = Settings.ReadLine(answer, "content");
        return new AgentAccess(
            Settings.ReadFlag(answer, "read"),
            Settings.ReadFlag(answer, "act"),
            content is not null && Levels.Contains(content) ? content : "summary");
    }

    /// <summary>
    /// The arguments of <c>set_agent_access</c>. The action switch is left out (the core keeps what it holds) unless it is
    /// given.
    /// </summary>
    public static JsonElement Args(bool read, string content, bool? act = null)
    {
        var args = new JsonObject { ["read"] = read, ["content"] = content };
        if (act is { } allowed)
        {
            args["act"] = allowed;
        }
        return args.Deserialize<JsonElement>();
    }
}

/// <summary>One request of an AI tool and what came of it, from <c>agent_access_log</c>.</summary>
/// <param name="AtMs">Unix time in milliseconds.</param>
/// <param name="Call">The request: <c>status</c>, <c>nodes</c>, <c>logs</c>, an engine command, or an action's kind.</param>
/// <param name="Outcome"><c>allowed</c>, <c>granted</c>, <c>denied</c>, <c>no_answer</c> or <c>refused</c>.</param>
public sealed record AgentLogEntry(long AtMs, string Call, string Outcome)
{
    /// <summary>The entries, newest first, at most <paramref name="most"/> of them.</summary>
    public static IReadOnlyList<AgentLogEntry> ReadAll(JsonElement answer, int most = 50)
    {
        if (answer.ValueKind != JsonValueKind.Array)
        {
            return [];
        }
        var entries = new List<AgentLogEntry>();
        foreach (var item in answer.EnumerateArray())
        {
            if (item.ValueKind == JsonValueKind.Object
                && item.TryGetProperty("at_ms", out var at) && at.ValueKind == JsonValueKind.Number && at.TryGetInt64(out var ms)
                && Settings.ReadLine(item, "call") is { } call)
            {
                entries.Add(new AgentLogEntry(ms, call, Settings.ReadLine(item, "outcome") ?? "refused"));
            }
        }
        entries.Reverse();
        return entries.Take(most).ToList();
    }
}

/// <summary>What the core says about itself and the preferences in its <c>runtime_snapshot</c>.</summary>
public sealed record SettingsBasics(
    bool StartAfterLogin,
    bool AutoConnect,
    bool BlockQuic,
    string CoreLabel,
    string ProxyLabel,
    bool Tun = false,
    bool AutoUpdateSubscriptions = false,
    bool AutoRecover = false,
    bool AutoFastest = false)
{
    public static SettingsBasics Read(JsonElement answer)
    {
        string Fact(string name) =>
            answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty(name, out var fact)
                && fact.ValueKind == JsonValueKind.Object && Settings.ReadLine(fact, "label") is { } label
                    ? label
                    : "";
        return new SettingsBasics(
            Settings.ReadFlag(answer, "startAfterLogin"),
            Settings.ReadFlag(answer, "autoConnect"),
            Settings.ReadFlag(answer, "blockQuic"),
            Fact("core"),
            Fact("proxy"),
            Settings.ReadFlag(answer, "tunModeEnabled"),
            Settings.ReadFlag(answer, "autoSubscriptionRefresh"),
            Settings.ReadFlag(answer, "autoRecoverCore"),
            Settings.ReadFlag(answer, "autoSelectFastestNode"));
    }
}

/// <summary>What the core says in its <c>health_status</c>.</summary>
public sealed record SettingsHealth(
    bool CrashReports,
    bool MetricsEnabled,
    string? MetricsAddress,
    string? MetricsError,
    string Integrity,
    long? ColdStartMs)
{
    public static SettingsHealth Read(JsonElement answer) => new(
        Settings.ReadFlag(answer, "crashReports"),
        Settings.ReadFlag(answer, "metricsEnabled"),
        Settings.ReadLine(answer, "metricsAddress"),
        Settings.ReadLine(answer, "metricsError"),
        Settings.ReadLine(answer, "integrity") ?? "checking",
        answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("coldStartMs", out var cold) && cold.ValueKind == JsonValueKind.Number
            ? cold.GetInt64()
            : null);
}

/// <summary>
/// The core's Wi-Fi rules. The answer is kept whole, so that a change keeps what the window does not show (the cellular
/// choice) and sends the whole thing back, as the core takes it.
/// </summary>
public sealed class OnDemandRules
{
    private readonly JsonObject raw;

    private OnDemandRules(JsonObject raw) => this.raw = raw;

    public static OnDemandRules Read(JsonElement answer) =>
        new(answer.ValueKind == JsonValueKind.Object ? (JsonNode.Parse(answer.GetRawText()) as JsonObject ?? new JsonObject()) : new JsonObject());

    public bool Enabled => raw["enabled"] is JsonValue value && value.TryGetValue<bool>(out var on) && on;

    public WifiAction OtherWifi => Choice("otherWifi");

    /// <summary>Ethernet and the networks that are not Wi-Fi.</summary>
    public WifiAction Other => Choice("other");

    private WifiAction Choice(string key) =>
        Settings.ParseAction(raw[key] is JsonValue value && value.TryGetValue<string>(out var name) ? name : null);

    public IReadOnlyList<WifiRule> Rules =>
        raw["wifi"] is JsonArray rules
            ? rules.OfType<JsonObject>()
                .Where(rule => rule["ssid"] is JsonValue ssid && ssid.TryGetValue<string>(out _))
                .Select(rule => new WifiRule(
                    rule["ssid"]!.GetValue<string>(),
                    Settings.ParseAction(rule["action"] is JsonValue action && action.TryGetValue<string>(out var name) ? name : null)))
                .ToList()
            : [];

    /// <summary>The arguments of <c>on_demand_settings</c> that save these rules after a change.</summary>
    public JsonElement Update(OnDemandEdit change)
    {
        var next = (JsonObject)raw.DeepClone();
        var rules = Rules.ToList();
        switch (change)
        {
            case OnDemandEdit.Enabled enabled:
                next["enabled"] = enabled.On;
                break;
            case OnDemandEdit.OtherWifi other:
                next["otherWifi"] = Settings.ActionName(other.Action);
                break;
            case OnDemandEdit.Other other:
                next["other"] = Settings.ActionName(other.Action);
                break;
            case OnDemandEdit.Add add:
                // A name that is already there is changed, not added a second time.
                var at = rules.FindIndex(rule => rule.Ssid == add.Ssid);
                if (at >= 0)
                {
                    rules[at] = rules[at] with { Action = add.Action };
                }
                else
                {
                    rules.Add(new WifiRule(add.Ssid, add.Action));
                }
                break;
            case OnDemandEdit.Set set:
                var found = rules.FindIndex(rule => rule.Ssid == set.Ssid);
                if (found >= 0)
                {
                    rules[found] = rules[found] with { Action = set.Action };
                }
                break;
            case OnDemandEdit.Remove remove:
                rules.RemoveAll(rule => rule.Ssid == remove.Ssid);
                break;
        }
        var wifi = new JsonArray();
        foreach (var rule in rules)
        {
            wifi.Add(new JsonObject { ["ssid"] = rule.Ssid, ["action"] = Settings.ActionName(rule.Action) });
        }
        next["wifi"] = wifi;
        next["enabled"] ??= false;
        return new JsonObject { ["update"] = next }.Deserialize<JsonElement>();
    }
}

/// <summary>
/// The window's own settings: the colour scheme and the language, which no core holds. They are kept in the user's
/// local application data, so that the window opens as it was left. What the command line names (<c>--theme</c>,
/// <c>--language</c>) wins over them.
/// </summary>
/// <param name="Appearance">The colour scheme.</param>
/// <param name="Language">The language, or null to follow Windows.</param>
public sealed record UiPrefs(Appearance Appearance, string? Language)
{
    public static readonly UiPrefs Default = new(Appearance.System, null);

    /// <summary>The variable that names another file for these settings (tests, so that they leave the user's alone).</summary>
    public const string PathVariable = "ANIXOPS_NET_UI_PREFS";

    /// <summary>%LOCALAPPDATA%\AnixOpsNet\ui.json, or the file the variable names.</summary>
    public static string? DefaultPath()
    {
        if (Environment.GetEnvironmentVariable(PathVariable) is { Length: > 0 } named)
        {
            return named;
        }
        var folder = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return string.IsNullOrEmpty(folder) ? null : Path.Combine(folder, "AnixOpsNet", "ui.json");
    }

    /// <summary>What was saved; the defaults when nothing was or the file does not read.</summary>
    public static UiPrefs Load(string? path)
    {
        try
        {
            return path is not null && File.Exists(path) ? Parse(File.ReadAllBytes(path)) : Default;
        }
        catch (IOException)
        {
            return Default;
        }
        catch (UnauthorizedAccessException)
        {
            return Default;
        }
    }

    public static UiPrefs Parse(ReadOnlySpan<byte> bytes)
    {
        try
        {
            using var document = JsonDocument.Parse(bytes.ToArray());
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
            {
                return Default;
            }
            var appearance = root.TryGetProperty("appearance", out var a) && a.ValueKind == JsonValueKind.String
                ? a.GetString() switch
                {
                    "light" => Appearance.Light,
                    "dark" => Appearance.Dark,
                    _ => Appearance.System,
                }
                : Appearance.System;
            var language = root.TryGetProperty("language", out var l) && l.ValueKind == JsonValueKind.String
                && l.GetString() is { } id && Strings.Languages.Contains(id)
                    ? id
                    : null;
            return new UiPrefs(appearance, language);
        }
        catch (JsonException)
        {
            return Default;
        }
    }

    public string ToJson() => new JsonObject
    {
        ["appearance"] = Appearance switch
        {
            Appearance.Light => "light",
            Appearance.Dark => "dark",
            _ => "system",
        },
        ["language"] = Language,
    }.ToJsonString();

    public void Save(string? path)
    {
        if (path is null)
        {
            return;
        }
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        File.WriteAllText(path, ToJson());
    }
}
