using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One rule: <c>KIND,value,POLICY</c> with the option <c>no-resolve</c> after it for rules about addresses.</summary>
public sealed record Rule(string Kind, string Value, string Policy, bool NoResolve = false, bool Enabled = true)
{
    /// <summary>Starts a line holding a switched-off rule: a comment to the core and the engine.</summary>
    public const string DisabledMarker = "#~";

    /// <summary>The switched-off rule of a marked line; null when what follows the marker is not a whole rule, which leaves the
    /// line a comment.</summary>
    public static Rule? ParseDisabled(string line)
    {
        line = line.Trim();
        if (!line.StartsWith(DisabledMarker, StringComparison.Ordinal) || Parse(line[DisabledMarker.Length..]) is not { } rule)
        {
            return null;
        }
        var kind = RuleCommands.Kinds.Contains(rule.Kind) || rule.Kind == "DEST-PORT";
        var policy = RuleCommands.Policies.Contains(rule.Policy) || rule.Policy == "REJECT-IMG";
        return kind && policy && rule.Value.Length > 0 ? rule with { Enabled = false } : null;
    }

    /// <summary>Reads one line; null for a blank line or a comment (<c>#</c>, <c>;</c>, <c>//</c>), as the core skips them.</summary>
    public static Rule? Parse(string line)
    {
        line = line.Trim();
        if (IsSkipped(line))
        {
            return null;
        }
        var parts = line.Split(',').Select(part => part.Trim()).ToList();
        var kind = parts[0].ToUpperInvariant();
        if (parts.Count < 3)
        {
            // Not a rule the core will take; shown as it is so that the user can see and mend it.
            return new Rule(kind, string.Join(",", parts.Skip(1)), "");
        }
        var rest = parts.Skip(1).ToList();
        var noResolve = false;
        while (rest.Count > 0 && string.Equals(rest[^1], "no-resolve", StringComparison.OrdinalIgnoreCase))
        {
            rest.RemoveAt(rest.Count - 1);
            noResolve = true;
        }
        var policy = "";
        if (rest.Count > 0)
        {
            policy = rest[^1].ToUpperInvariant();
            rest.RemoveAt(rest.Count - 1);
        }
        return new Rule(kind, string.Join(",", rest), policy, noResolve);
    }

    /// <summary>The line the rule is saved as.</summary>
    public string Line => (Enabled ? "" : DisabledMarker + " ") + $"{Kind},{Value},{Policy}" + (NoResolve ? ",no-resolve" : "");

    /// <summary>The rule as a sentence names it (a confirmation).</summary>
    public string Label => $"{Kind} {Value}";

    /// <summary>Whether the core skips the line: blank, or a comment.</summary>
    public static bool IsSkipped(string line) =>
        line.Length == 0 || line.StartsWith('#') || line.StartsWith(';') || line.StartsWith("//", StringComparison.Ordinal);
}

/// <summary>
/// The user's rule text as a list of lines. Editing one rule leaves every other line, comments included, as written.
/// The same as the Linux window's apps/linux-native/src/rules.rs.
/// </summary>
public sealed class RuleDocument
{
    // A line is either kept as written (blank or a comment) or a rule with the text it was read from.
    private readonly List<(string Raw, Rule? Rule)> lines = [];

    /// <summary>Reads the saved text.</summary>
    public static RuleDocument Parse(string text)
    {
        var document = new RuleDocument();
        text = text.Replace("\r\n", "\n", StringComparison.Ordinal).Replace('\r', '\n');
        foreach (var raw in text.Split('\n'))
        {
            document.lines.Add((raw, Rule.Parse(raw) ?? Rule.ParseDisabled(raw)));
        }
        // The text ends with a line break: the empty piece after it is not a line.
        if (document.lines.Count > 0 && document.lines[^1].Raw.Length == 0 && text.EndsWith('\n'))
        {
            document.lines.RemoveAt(document.lines.Count - 1);
        }
        if (text.Length == 0)
        {
            document.lines.Clear();
        }
        return document;
    }

    /// <summary>A copy to change without touching this one.</summary>
    public RuleDocument Copy()
    {
        var copy = new RuleDocument();
        copy.lines.AddRange(lines);
        return copy;
    }

    /// <summary>The text to save: one line each, and a line break at the end when there is anything.</summary>
    public string Text => string.Concat(lines.Select(line => line.Raw + "\n"));

    /// <summary>The rules in the order of the text, switched-off ones included.</summary>
    public IReadOnlyList<Rule> Rules => lines.Where(line => line.Rule is not null).Select(line => line.Rule!).ToList();

    public int Count => lines.Count(line => line.Rule is not null);

    /// <summary>The rules the core matches, in its order.</summary>
    public IReadOnlyList<Rule> EnabledRules => Rules.Where(rule => rule.Enabled).ToList();

    /// <summary>The place in <c>rule_hits</c> of the rule number <paramref name="index"/>; null for a switched-off one.</summary>
    public int? HitPlace(int index)
    {
        var rules = Rules;
        return index >= 0 && index < rules.Count && rules[index].Enabled ? rules.Take(index).Count(rule => rule.Enabled) : null;
    }

    /// <summary>Switches the rule number <paramref name="index"/> on or off; false when there is none or it is so already.</summary>
    public bool SetEnabled(int index, bool enabled)
    {
        var rules = Rules;
        return index >= 0 && index < rules.Count && rules[index].Enabled != enabled
            && Replace(index, rules[index] with { Enabled = enabled });
    }

    private int Place(int index)
    {
        var seen = -1;
        for (var place = 0; place < lines.Count; place++)
        {
            if (lines[place].Rule is not null && ++seen == index)
            {
                return place;
            }
        }
        return -1;
    }

    /// <summary>Puts <paramref name="rule"/> in the place of the rule number <paramref name="index"/>; false when there is none.</summary>
    public bool Replace(int index, Rule rule)
    {
        var place = Place(index);
        if (place < 0)
        {
            return false;
        }
        lines[place] = (rule.Line, rule);
        return true;
    }

    /// <summary>Removes the rule number <paramref name="index"/>.</summary>
    public bool Remove(int index)
    {
        var place = Place(index);
        if (place < 0)
        {
            return false;
        }
        lines.RemoveAt(place);
        return true;
    }

    /// <summary>Adds a rule after the rule number <paramref name="after"/>, or at the end.</summary>
    public void Insert(int? after, Rule rule)
    {
        var place = after is { } index ? Place(index) : -1;
        if (place < 0)
        {
            lines.Add((rule.Line, rule));
        }
        else
        {
            lines.Insert(place + 1, (rule.Line, rule));
        }
    }
}

/// <summary>What a rule's row shows. <paramref name="Index"/> is the rule's place among all the rules.</summary>
/// <param name="Index">The number of the rule in the document.</param>
/// <param name="Kind">The rule type.</param>
/// <param name="Value">What it matches.</param>
/// <param name="Policy">Where it sends traffic.</param>
/// <param name="Hits">The hit count as the table writes it; a dash while the core does not count for this list.</param>
public sealed record RuleRow(
    int Index, string Kind, string Value, string Policy, string Hits, bool Enabled = true, string SwitchName = "");

/// <summary>One rule's count of the connections it decided.</summary>
public sealed record RuleHit(string Rule, string Target, ulong Hits, ulong? LastMs);

/// <summary>The <c>rule_hits</c> and <c>clear_rule_hits</c> answer: every rule in order, then <c>FINAL</c>.</summary>
public sealed record RuleHits(IReadOnlyList<RuleHit> Rules, RuleHit? Final)
{
    public static RuleHits Empty { get; } = new([], null);

    /// <summary>The engine's request for the counts, as the arguments of <c>runtime_control</c>.</summary>
    public static JsonElement Request => RuleCommands.Control("rule_hits");

    public static JsonElement ClearRequest => RuleCommands.Control("clear_rule_hits");

    private static RuleHit? ReadHit(JsonElement value)
    {
        if (value.ValueKind != JsonValueKind.Object || !value.TryGetProperty("rule", out var rule) || rule.ValueKind != JsonValueKind.String)
        {
            return null;
        }
        return new RuleHit(
            rule.GetString() ?? "",
            value.TryGetProperty("target", out var target) && target.ValueKind == JsonValueKind.String ? target.GetString() ?? "" : "",
            value.TryGetProperty("hits", out var hits) && hits.TryGetUInt64(out var count) ? count : 0,
            value.TryGetProperty("last_hit_at_ms", out var last) && last.TryGetUInt64(out var ms) ? ms : null);
    }

    public static RuleHits Read(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object)
        {
            return Empty;
        }
        var rules = answer.TryGetProperty("rules", out var list) && list.ValueKind == JsonValueKind.Array
            ? list.EnumerateArray().Select(ReadHit).OfType<RuleHit>().ToList()
            : [];
        var final = answer.TryGetProperty("final", out var last) ? ReadHit(last) : null;
        return new RuleHits(rules, final);
    }

    /// <summary>The rules that decided at least one connection, most first, at most <paramref name="limit"/>.</summary>
    public IReadOnlyList<RuleHit> Busiest(int limit) =>
        Rules.Select((hit, place) => (hit, place))
            .Where(pair => pair.hit.Hits > 0)
            .OrderByDescending(pair => pair.hit.Hits)
            .ThenBy(pair => pair.place)
            .Take(limit)
            .Select(pair => pair.hit)
            .ToList();

    /// <summary>How many rules decided nothing yet.</summary>
    public int Unused => Rules.Count(hit => hit.Hits == 0);

    /// <summary>
    /// Whether the core's list is the one the page shows: the same rules in the same order. A list made for other rules (the
    /// user saved since) has counts that do not belong to the rows.
    /// </summary>
    public bool Fits(RuleDocument document)
    {
        var rules = document.EnabledRules;
        return Rules.Count == rules.Count
            && Rules.Zip(rules).All(pair => pair.First.Rule.StartsWith($"{pair.Second.Kind},{pair.Second.Value}", StringComparison.OrdinalIgnoreCase));
    }
}

/// <summary>One rule set the engine holds.</summary>
public sealed record RuleSetInfo(string Name, string Source, ulong Entries, ulong? UpdatedMs, string? LastError, IReadOnlyDictionary<string, ulong> Skipped)
{
    /// <summary>The lines the engine left out, <c>IP-ASN ×12, SCRIPT ×1</c>, most first.</summary>
    public string SkippedSummary => string.Join(
        ", ",
        Skipped.OrderByDescending(pair => pair.Value).ThenBy(pair => pair.Key, StringComparer.Ordinal).Select(pair => $"{pair.Key} \u00d7{pair.Value}"));

    /// <summary>What the status column says: the last error, how many lines were left out, or that all is well.</summary>
    public string Status(Strings strings)
    {
        if (LastError is not null)
        {
            return LastError;
        }
        var leftOut = Skipped.Values.Aggregate(0UL, (sum, number) => sum + number);
        return leftOut > 0
            ? strings.Format("rules.sets.skipped", leftOut, SkippedSummary)
            : strings["rules.sets.ok"];
    }

    /// <summary>The source as the page names it; one the page has no word for is shown as the core wrote it.</summary>
    public string SourceLabel(Strings strings) => Source switch
    {
        "remote" => strings["rules.source.remote"],
        "local" => strings["rules.source.local"],
        "builtin" => strings["rules.source.builtin"],
        _ => Source,
    };

    public string UpdatedLabel(Strings strings, ulong nowMs) =>
        UpdatedMs is { } then ? RuleCommands.Ago(strings, nowMs, then) : strings["rules.sets.never"];
}

/// <summary>The <c>rule_sets</c> answer: the sets, and the data lists the running rules use that nobody provides.</summary>
public sealed record RuleSets(IReadOnlyList<RuleSetInfo> Sets, IReadOnlyList<string> Missing)
{
    public static RuleSets Empty { get; } = new([], []);

    public static JsonElement Request => RuleCommands.Control("rule_sets");

    public static JsonElement UpdateRequest => RuleCommands.Control("update_rule_sets");

    public static RuleSets Read(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object)
        {
            return Empty;
        }
        var sets = new List<RuleSetInfo>();
        if (answer.TryGetProperty("rule_sets", out var list) && list.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in list.EnumerateArray())
            {
                if (item.ValueKind != JsonValueKind.Object || !item.TryGetProperty("name", out var name) || name.ValueKind != JsonValueKind.String)
                {
                    continue;
                }
                var skipped = new Dictionary<string, ulong>(StringComparer.Ordinal);
                if (item.TryGetProperty("skipped", out var map) && map.ValueKind == JsonValueKind.Object)
                {
                    foreach (var pair in map.EnumerateObject())
                    {
                        if (pair.Value.TryGetUInt64(out var number))
                        {
                            skipped[pair.Name] = number;
                        }
                    }
                }
                sets.Add(new RuleSetInfo(
                    name.GetString() ?? "",
                    item.TryGetProperty("source", out var source) && source.ValueKind == JsonValueKind.String ? source.GetString() ?? "" : "",
                    item.TryGetProperty("entries", out var entries) && entries.TryGetUInt64(out var count) ? count : 0,
                    item.TryGetProperty("updated_at_ms", out var updated) && updated.TryGetUInt64(out var ms) ? ms : null,
                    item.TryGetProperty("last_error", out var error) && error.ValueKind == JsonValueKind.String ? error.GetString() : null,
                    skipped));
            }
        }
        var missing = answer.TryGetProperty("missing", out var gone) && gone.ValueKind == JsonValueKind.Array
            ? gone.EnumerateArray().Where(item => item.ValueKind == JsonValueKind.String).Select(item => item.GetString() ?? "").ToList()
            : [];
        return new RuleSets(sets, missing);
    }
}

/// <summary>The question the rule tester asks.</summary>
/// <param name="Host">A domain or an IP address.</param>
/// <param name="Port">The port as typed; empty is 443.</param>
/// <param name="Udp">Whether the connection is UDP, not TCP.</param>
/// <param name="Process">The program's name, or empty.</param>
public sealed record RuleTest(string Host, string Port, bool Udp, string Process)
{
    /// <summary>The wording id of why the question cannot be asked, or null.</summary>
    public string? Problem
    {
        get
        {
            if (Host.Trim().Length == 0)
            {
                return "rules.value.empty";
            }
            var port = Port.Trim();
            if (port.Length == 0)
            {
                return null;
            }
            return int.TryParse(port, NumberStyles.None, CultureInfo.InvariantCulture, out var number) && number is >= 1 and <= 65535
                ? null
                : "rules.test.port_invalid";
        }
    }

    /// <summary>The arguments of <c>runtime_control</c>. Call only when <see cref="Problem"/> is null.</summary>
    public JsonElement Request
    {
        get
        {
            var request = new Dictionary<string, object>
            {
                ["cmd"] = "test_route",
                ["host"] = Host.Trim(),
                ["port"] = Port.Trim().Length == 0 ? 443 : int.Parse(Port.Trim(), NumberStyles.None, CultureInfo.InvariantCulture),
                ["network"] = Udp ? "udp" : "tcp",
            };
            if (Process.Trim().Length > 0)
            {
                request["process"] = Process.Trim();
            }
            return JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["request"] = request });
        }
    }

    /// <summary>What <c>test_route</c> answered, in the page's sentences: one per line.</summary>
    public static IReadOnlyList<string> Read(JsonElement answer, Strings strings)
    {
        var lines = new List<string>();
        var test = answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("test", out var found) ? found : default;
        string? Text(JsonElement parent, string name) =>
            parent.ValueKind == JsonValueKind.Object && parent.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String
                ? value.GetString()
                : null;
        lines.Add(strings.Format("rules.test.matched", Text(test, "rule") ?? "FINAL"));
        var path = new List<string>();
        if (test.ValueKind == JsonValueKind.Object && test.TryGetProperty("chain", out var chain) && chain.ValueKind == JsonValueKind.Array)
        {
            path.AddRange(chain.EnumerateArray().Where(step => step.ValueKind == JsonValueKind.String).Select(step => step.GetString() ?? ""));
        }
        if (Text(test, "outbound") is { } outbound)
        {
            path.Add(outbound);
        }
        lines.Add(strings.Format("rules.test.route", string.Join(" \u2192 ", path.Distinct())));
        if (test.ValueKind == JsonValueKind.Object && test.TryGetProperty("needs_address", out var needs) && needs.ValueKind == JsonValueKind.True)
        {
            lines.Add(strings["rules.test.needs_address"]);
        }
        switch (Text(answer, "mode"))
        {
            case "global":
                lines.Add(strings["rules.test.mode_global"]);
                break;
            case "direct":
                lines.Add(strings["rules.test.mode_direct"]);
                break;
        }
        return lines;
    }
}

/// <summary>A data list the user added for <c>GEOIP</c> and <c>IP-ASN</c> rules.</summary>
public sealed record DataList(string Name, string Url);

/// <summary>The name given to a device on the local network for <c>DEVICE-NAME</c> rules.</summary>
public sealed record DeviceName(string Address, string Name);

/// <summary>The DNS choices, in the order the page offers them.</summary>
public enum DnsPreset
{
    System,
    Encrypted,
    Custom,
}

/// <summary>The custom DNS text and the Fake-IP switch as the core saved them.</summary>
public sealed record CustomDns(string Servers, string Rules, string Hosts, bool FakeIp)
{
    public static CustomDns Empty { get; } = new("", "", "", false);

    /// <summary>The arguments of <c>save_custom_dns</c>.</summary>
    public JsonElement Args => JsonSerializer.SerializeToElement(new Dictionary<string, object>
    {
        ["text"] = new Dictionary<string, object> { ["servers"] = Servers, ["rules"] = Rules, ["hosts"] = Hosts, ["fake_ip"] = FakeIp },
    });

    public static CustomDns Read(JsonElement answer)
    {
        string Text(string name) =>
            answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String
                ? value.GetString() ?? ""
                : "";
        return new CustomDns(
            Text("servers"),
            Text("rules"),
            Text("hosts"),
            answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("fake_ip", out var fake) && fake.ValueKind == JsonValueKind.True);
    }
}

/// <summary>The rules page's tabs, in order.</summary>
public enum RulesTab
{
    Mine,
    Sets,
    Data,
    Dns,
}

/// <summary>
/// What the rules page shows of the core's answers, and the commands that change them. The core holds everything and decides what
/// it accepts (<c>my_rules</c>, <c>save_my_rules</c>, <c>rule_hits</c>, <c>test_route</c>, <c>rule_sets</c>, <c>data_sources</c>,
/// <c>devices</c>, <c>set_dns_preset</c>, <c>custom_dns</c>); this only names the commands, reads the answers and words the page's
/// sentences. The same as the Linux window's apps/linux-native/src/rules.rs.
/// </summary>
public static class RuleCommands
{
    /// <summary>The rule types a line can use, as the core takes them.</summary>
    public static readonly IReadOnlyList<string> Kinds =
    [
        "DOMAIN-SUFFIX", "DOMAIN", "DOMAIN-KEYWORD", "DOMAIN-WILDCARD", "IP-CIDR", "IP-CIDR6", "DST-PORT", "PROCESS-NAME",
        "SRC-IP", "SRC-IP-CIDR", "IN-PORT", "SRC-PORT", "HOSTNAME-TYPE", "SUBNET", "DEVICE-NAME", "CELLULAR-RADIO", "USER-AGENT",
        "URL-REGEX", "PROTOCOL", "RULE-SET", "GEOSITE", "GEOIP", "IP-ASN",
    ];

    /// <summary>Where a line sends traffic.</summary>
    public static readonly IReadOnlyList<string> Policies = ["PROXY", "DIRECT", "REJECT", "REJECT-NO-DROP", "REJECT-DROP", "REJECT-TINYGIF"];

    public const string MyRules = "my_rules";
    public const string SaveMyRules = "save_my_rules";
    public const string RoutingWarnings = "routing_warnings";
    public const string DataSources = "data_sources";
    public const string SaveDataSource = "save_data_source";
    public const string RemoveDataSource = "remove_data_source";
    public const string Devices = "devices";
    public const string SaveDevice = "save_device";
    public const string RemoveDevice = "remove_device";
    public const string Snapshot = "runtime_snapshot";
    public const string SetDnsPreset = "set_dns_preset";
    public const string CustomDnsCommand = "custom_dns";
    public const string SaveCustomDns = "save_custom_dns";
    public const string RuntimeControl = "runtime_control";

    /// <summary>Between a coded refusal's English and the values its words are filled with.</summary>
    private const char ParamSeparator = '\u001f';

    /// <summary>
    /// The words for a refusal of saving the DNS settings. A coded refusal the window knows
    /// (<c>error.dns_fake_ip_hostname: English</c> with the line and the server after it) is shown in the interface
    /// language with those values filled in; any other refusal is shown as the core wrote it.
    /// </summary>
    public static string DnsFailureText(Strings strings, string refusal)
    {
        var at = refusal.IndexOf(": ", StringComparison.Ordinal);
        if (at < 0 || refusal[..at] != "error.dns_fake_ip_hostname")
        {
            return refusal;
        }
        var values = refusal[(at + 2)..].Split(ParamSeparator);
        return values.Length == 3
            ? strings.Format("dns.custom.error.fake_ip_hostname", values[1], values[2])
            : refusal;
    }

    /// <summary>The longest wait for the core's answer to a question about the page.</summary>
    public static readonly TimeSpan Patience = TimeSpan.FromSeconds(10);

    /// <summary>A command for the engine, which the core forwards (<c>runtime_control</c>).</summary>
    public static JsonElement Control(string cmd) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["request"] = new Dictionary<string, string> { ["cmd"] = cmd } });

    public static JsonElement Args(params (string Name, object Value)[] members) =>
        JsonSerializer.SerializeToElement(members.ToDictionary(member => member.Name, member => member.Value));

    public static JsonElement NoArgs => JsonSerializer.SerializeToElement(new Dictionary<string, string>());

    /// <summary>The arguments of <c>save_my_rules</c>. <paramref name="version"/> is the one of the text the change was made on;
    /// the core refuses the save when the saved text has another one by then.</summary>
    public static JsonElement SaveArgs(string text, string? version = null) =>
        version is null ? Args(("text", text)) : Args(("text", text), ("version", version));

    /// <summary>The version of the saved text in the <c>my_rules</c> answer; null when it has none.</summary>
    public static string? ReadVersion(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("version", out var version) && version.ValueKind == JsonValueKind.String
            ? version.GetString()
            : null;

    /// <summary>The version of the text <c>save_my_rules</c> saved.</summary>
    public static string? ReadSavedVersion(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("params", out var members) ? ReadVersion(members) : null;

    /// <summary>The words for a refusal of saving the rules, as <see cref="DnsFailureText"/> words one of the DNS settings.</summary>
    public static string SaveFailureText(Strings strings, string refusal)
    {
        var at = refusal.IndexOf(": ", StringComparison.Ordinal);
        var values = at < 0 ? [] : refusal[(at + 2)..].Split(ParamSeparator);
        return (at < 0 ? "" : refusal[..at]) switch
        {
            "error.rules_changed" => strings["rules.save.changed"],
            "error.rules_line_unread" when values.Length == 2 => strings.Format("rules.save.line_unread", values[1]),
            _ => refusal,
        };
    }

    /// <summary>The saved rule text of the <c>my_rules</c> answer.</summary>
    public static string ReadText(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("text", out var text) && text.ValueKind == JsonValueKind.String
            ? text.GetString() ?? ""
            : "";

    /// <summary>The sentences the core wrote about what importing left out, shown as they are.</summary>
    public static IReadOnlyList<string> ReadWarnings(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Array
            ? answer.EnumerateArray().Where(item => item.ValueKind == JsonValueKind.String).Select(item => item.GetString() ?? "").ToList()
            : [];

    public static IReadOnlyList<DataList> ReadDataLists(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Array
            ? answer.EnumerateArray()
                .Where(item => item.ValueKind == JsonValueKind.Object
                    && item.TryGetProperty("name", out var name) && name.ValueKind == JsonValueKind.String
                    && item.TryGetProperty("url", out var url) && url.ValueKind == JsonValueKind.String)
                .Select(item => new DataList(item.GetProperty("name").GetString() ?? "", item.GetProperty("url").GetString() ?? ""))
                .ToList()
            : [];

    public static IReadOnlyList<DeviceName> ReadDevices(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Array
            ? answer.EnumerateArray()
                .Where(item => item.ValueKind == JsonValueKind.Object
                    && item.TryGetProperty("address", out var address) && address.ValueKind == JsonValueKind.String
                    && item.TryGetProperty("name", out var name) && name.ValueKind == JsonValueKind.String)
                .Select(item => new DeviceName(item.GetProperty("address").GetString() ?? "", item.GetProperty("name").GetString() ?? ""))
                .ToList()
            : [];

    /// <summary>The name the core uses for a DNS choice.</summary>
    public static string Name(DnsPreset preset) => preset switch
    {
        DnsPreset.Encrypted => "encrypted",
        DnsPreset.Custom => "custom",
        _ => "system",
    };

    public static string Wording(DnsPreset preset) => "rules.dns." + Name(preset);

    public static string NoteWording(DnsPreset preset) => "rules.dns." + Name(preset) + ".note";

    public static JsonElement PresetArgs(DnsPreset preset) => Args(("preset", Name(preset)));

    /// <summary>Reads the core's snapshot; a choice it does not name is the system one, as it is for the core.</summary>
    public static DnsPreset ReadPreset(JsonElement snapshot) =>
        snapshot.ValueKind == JsonValueKind.Object && snapshot.TryGetProperty("dnsPreset", out var name) && name.ValueKind == JsonValueKind.String
            ? name.GetString() switch
            {
                "encrypted" => DnsPreset.Encrypted,
                "custom" => DnsPreset.Custom,
                _ => DnsPreset.System,
            }
            : DnsPreset.System;

    public static string TabId(RulesTab tab) => tab switch
    {
        RulesTab.Sets => "sets",
        RulesTab.Data => "data",
        RulesTab.Dns => "dns",
        _ => "mine",
    };

    public static string TabWording(RulesTab tab) => "rules.tab." + TabId(tab);

    /// <summary>The tab with this id, or null.</summary>
    public static RulesTab? TabFromId(string? id) =>
        Enum.GetValues<RulesTab>().Cast<RulesTab?>().FirstOrDefault(tab => TabId(tab!.Value) == id);

    /// <summary>The rows of the table for the rules that match <paramref name="filter"/> (case-insensitive, in any of the three columns).
    /// <paramref name="hits"/> is the core's count for these rules, or null when it does not count for this list.</summary>
    public static IReadOnlyList<RuleRow> Rows(RuleDocument document, RuleHits? hits, string filter, Strings? strings = null)
    {
        var needle = filter.Trim();
        var fits = hits is not null && hits.Fits(document);
        return document.Rules
            .Select((rule, index) => (rule, index))
            .Where(pair => needle.Length == 0
                || pair.rule.Kind.Contains(needle, StringComparison.OrdinalIgnoreCase)
                || pair.rule.Value.Contains(needle, StringComparison.OrdinalIgnoreCase)
                || pair.rule.Policy.Contains(needle, StringComparison.OrdinalIgnoreCase))
            .Select(pair => new RuleRow(
                pair.index,
                pair.rule.Kind,
                pair.rule.Value,
                pair.rule.Policy,
                Count(fits && document.HitPlace(pair.index) is { } place ? hits!.Rules[place].Hits : null),
                pair.rule.Enabled,
                strings?.Format("rules.row.enable", pair.rule.Value) ?? ""))
            .ToList();
    }

    /// <summary>The count as the table writes it: grouped by thousands, or a dash while the core does not count.</summary>
    public static string Count(ulong? hits) =>
        hits is { } number ? number.ToString("N0", CultureInfo.InvariantCulture) : "\u2014";

    /// <summary>How long ago <paramref name="thenMs"/> was, in the nearest unit.</summary>
    public static string Ago(Strings strings, ulong nowMs, ulong thenMs)
    {
        var seconds = nowMs > thenMs ? (nowMs - thenMs) / 1000 : 0;
        return seconds switch
        {
            < 60 => strings.Format("rules.ago.seconds", seconds),
            < 3600 => strings.Format("rules.ago.minutes", seconds / 60),
            < 86_400 => strings.Format("rules.ago.hours", seconds / 3600),
            _ => strings.Format("rules.ago.days", seconds / 86_400),
        };
    }

    /// <summary>The made-up answers of <c>--demo-rules</c>: the page as it looks with rules, hits and rule sets, without a core. The
    /// commands that change something answer as if they had worked and keep nothing.</summary>
    public static class Demo
    {
        public const string Text =
            "DOMAIN-SUFFIX,intranet.example.com,DIRECT\n"
            + "DOMAIN-KEYWORD,tracker,REJECT\n"
            + "IP-CIDR,203.0.113.0/24,PROXY,no-resolve\n"
            + "DOMAIN-SUFFIX,video.example.com,PROXY\n"
            + "DOMAIN-SUFFIX,files.example.com,PROXY\n"
            + "GEOIP,CN,DIRECT\n"
            + "DOMAIN,api.example.com,REJECT\n";

        private const string Hits = """
            {"generation":1,"rules":[
            {"rule":"DOMAIN-SUFFIX,intranet.example.com","target":"DIRECT","hits":1204,"last_hit_at_ms":1},
            {"rule":"DOMAIN-KEYWORD,tracker","target":"REJECT","hits":318,"last_hit_at_ms":1},
            {"rule":"IP-CIDR,203.0.113.0/24","target":"PROXY","hits":96,"last_hit_at_ms":1},
            {"rule":"DOMAIN-SUFFIX,video.example.com","target":"PROXY","hits":742,"last_hit_at_ms":1},
            {"rule":"DOMAIN-SUFFIX,files.example.com","target":"PROXY","hits":2630,"last_hit_at_ms":1},
            {"rule":"GEOIP,CN","target":"DIRECT","hits":5402,"last_hit_at_ms":1},
            {"rule":"DOMAIN,api.example.com","target":"REJECT","hits":0}],
            "final":{"rule":"FINAL","target":"PROXY","hits":87,"last_hit_at_ms":1}}
            """;

        private const string Sets = """
            {"rule_sets":[
            {"name":"geoip-cn","source":"remote","entries":8115,"updated_at_ms":1},
            {"name":"lan-names","source":"local","entries":12,"updated_at_ms":1}],"missing":[]}
            """;

        private const string Test = """
            {"mode":"rule","test":{"rule_index":4,"rule":"DOMAIN-SUFFIX,files.example.com","chain":["Proxy"],"outbound":"Node 1","needs_address":false}}
            """;

        /// <summary>The answer to a command, as a core with these rules would give it.</summary>
        public static JsonElement Answer(string command, JsonElement args)
        {
            string json;
            switch (command)
            {
                case MyRules:
                    json = JsonSerializer.Serialize(new { text = Text, count = 7 });
                    break;
                case RoutingWarnings:
                    json = "[\"SCRIPT \\u00d71\",\"IP-ASN \\u00d72\"]";
                    break;
                case Snapshot:
                    json = "{\"dnsPreset\":\"system\",\"routingMode\":\"rule\"}";
                    break;
                case DataSources:
                    json = "[{\"name\":\"geoip-cn\",\"url\":\"https://lists.example.com/geoip-cn.txt\"},{\"name\":\"asn-64500\",\"url\":\"https://lists.example.com/asn-64500.txt\"}]";
                    break;
                case Devices:
                    json = "[{\"address\":\"192.168.1.20\",\"name\":\"Printer\"},{\"address\":\"192.168.1.31\",\"name\":\"Television\"}]";
                    break;
                case CustomDnsCommand:
                    json = JsonSerializer.Serialize(new { servers = "local = 192.0.2.53\n", rules = "DOMAIN-SUFFIX,example.com,local\n", hosts = "", fake_ip = false });
                    break;
                case RuntimeControl:
                    var cmd = args.ValueKind == JsonValueKind.Object
                        && args.TryGetProperty("request", out var request)
                        && request.TryGetProperty("cmd", out var name)
                        ? name.GetString()
                        : null;
                    json = cmd switch
                    {
                        "rule_hits" => Hits,
                        "rule_sets" or "update_rule_sets" => Sets,
                        "test_route" => Test,
                        _ => "null",
                    };
                    break;
                default:
                    json = "null";
                    break;
            }
            using var document = JsonDocument.Parse(json);
            return document.RootElement.Clone();
        }
    }
}
