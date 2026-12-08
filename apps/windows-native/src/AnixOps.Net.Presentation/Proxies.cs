using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>What a node's last delay test said.</summary>
/// <param name="Tested">Whether the node was tested while this core ran.</param>
/// <param name="Milliseconds">The delay, or null when the test got no answer.</param>
/// <param name="Fast">Whether the core counts that delay as fast.</param>
public readonly record struct NodeDelay(bool Tested, ulong? Milliseconds, bool Fast)
{
    /// <summary>Never tested while this core ran.</summary>
    public static NodeDelay Untested => default;

    /// <summary>The test got no answer.</summary>
    public static NodeDelay Failed => new(true, null, false);

    /// <summary>The test was answered after this long.</summary>
    public static NodeDelay Answered(ulong milliseconds, bool fast) => new(true, milliseconds, fast);
}

/// <summary>One node of the list.</summary>
/// <param name="Selected">The node in use.</param>
public sealed record ProxyNode(string Id, string Label, string Protocol, bool Selected, NodeDelay Delay);

/// <summary>The nodes of one subscription, or (<paramref name="Group"/> null) those that belong to none.</summary>
/// <param name="Pasted">
/// Share links pasted into the client: the heading is this window's wording, not <paramref name="Group"/>,
/// which is the core's own name for them.
/// </param>
public sealed record ProxySection(string? Group, IReadOnlyList<ProxyNode> Nodes, bool Pasted = false);

/// <summary>What the user asked for on the proxies page.</summary>
public enum ProxyActionKind
{
    /// <summary>Import the subscription or share links at a location.</summary>
    Import,

    /// <summary>Test the delay of the nodes a search leaves.</summary>
    Test,

    /// <summary>Use the node with an id.</summary>
    Switch,

    /// <summary>Test the delay of the one node with an id.</summary>
    TestOne,

    /// <summary>Test every node and use the fastest.</summary>
    Fastest,

    /// <summary>Check whether the engine can run the profile.</summary>
    Check,
}

/// <summary>Something the proxies page asks of the core.</summary>
/// <param name="Kind">What is asked.</param>
/// <param name="Value">The location, the search or the node's id.</param>
public sealed record ProxyAction(ProxyActionKind Kind, string Value)
{
    /// <summary>The core's command.</summary>
    public string Command => Kind switch
    {
        ProxyActionKind.Import => "import_subscription",
        ProxyActionKind.Test => "test_proxies",
        ProxyActionKind.TestOne => "test_node_delay",
        ProxyActionKind.Fastest => "select_fastest_node",
        ProxyActionKind.Check => "check_profile_runtime",
        _ => "switch_node",
    };

    /// <summary>The command's arguments.</summary>
    public JsonElement Args() => Kind switch
    {
        ProxyActionKind.Import => JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["location"] = Value }),
        ProxyActionKind.Test => Proxies.Args(Value),
        ProxyActionKind.TestOne => JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["nodeId"] = Value }),
        ProxyActionKind.Fastest or ProxyActionKind.Check => JsonSerializer.SerializeToElement(new Dictionary<string, string>()),
        _ => JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["nodeId"] = Value }),
    };
}

/// <summary>
/// A subscription file to import, read by the window as the signed-in user. The core runs as LocalSystem and
/// opens no path a window names, so the window reads the file and sends its content
/// (<c>import_subscription_text</c>), the same as the Linux window (apps/linux-native/src/proxies.rs).
/// </summary>
public static class SubscriptionFile
{
    /// <summary>The largest file read, as the core allows.</summary>
    public const long MaxBytes = 16 * 1024 * 1024;

    /// <summary>The core's command for a file's content.</summary>
    public const string Command = "import_subscription_text";

    /// <summary>Whether an import location is a file path: neither a link nor share links, which all carry "://".</summary>
    public static bool IsPath(string location)
    {
        var trimmed = location.Trim();
        return trimmed.Length > 0 && !trimmed.Contains("://", StringComparison.Ordinal);
    }

    /// <summary>
    /// The command's arguments for the file at <paramref name="location"/>: its name and content. Only a regular
    /// file of at most <see cref="MaxBytes"/> is read; why it could not be is an <see cref="IOException"/>
    /// worded in <paramref name="strings"/>.
    /// </summary>
    public static JsonElement Args(string location, Strings strings)
    {
        var path = location.Trim();
        string? problem = null;
        var content = "";
        try
        {
            var info = new FileInfo(path);
            if (Directory.Exists(path) || (info.Exists && (info.Attributes & (FileAttributes.Directory | FileAttributes.Device)) != 0))
            {
                problem = strings.Format("proxies.import.not_file", path);
            }
            else
            {
                using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
                using var memory = new MemoryStream();
                var chunk = new byte[81920];
                int count;
                // At most one chunk past the limit is read, whatever the file says its length is.
                while (memory.Length <= MaxBytes && (count = stream.Read(chunk, 0, chunk.Length)) > 0)
                {
                    memory.Write(chunk, 0, count);
                }
                if (memory.Length > MaxBytes)
                {
                    problem = strings.Format("proxies.import.too_large", path);
                }
                else
                {
                    content = new System.Text.UTF8Encoding(false, true)
                        .GetString(memory.GetBuffer(), 0, (int)memory.Length)
                        .TrimStart('\uFEFF');
                }
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException or System.Security.SecurityException or System.Text.DecoderFallbackException)
        {
            problem = strings.Format("proxies.import.unreadable", path, error.Message);
        }
        if (problem is not null)
        {
            throw new IOException(problem);
        }
        return JsonSerializer.SerializeToElement(new Dictionary<string, string>
        {
            ["name"] = Path.GetFileName(path),
            ["content"] = content,
        });
    }
}

/// <summary>
/// What the core has not finished yet. The three do not wait for each other: a node can be chosen while a
/// long list is still being tested.
/// </summary>
public readonly record struct ProxiesBusy(bool Importing, bool Testing, bool Switching, bool Checking = false)
{
    /// <summary>This, with <paramref name="kind"/> sent (true) or answered (false).</summary>
    public ProxiesBusy With(ProxyActionKind kind, bool busy) => kind switch
    {
        ProxyActionKind.Import => this with { Importing = busy },
        ProxyActionKind.Test or ProxyActionKind.TestOne => this with { Testing = busy },
        ProxyActionKind.Check => this with { Checking = busy },
        _ => this with { Switching = busy },
    };
}

/// <summary>How a delay is coloured.</summary>
public enum DelayTone
{
    /// <summary>Nothing to colour.</summary>
    Plain,
    Fast,
    Slow,
    Failed,
}

/// <summary>One node of the list as it is drawn.</summary>
/// <param name="Section">Which run of nodes the row belongs to, counted from 0.</param>
/// <param name="Heading">The heading over that run: the subscription's name.</param>
/// <param name="Delay">The delay for people; empty for a node that was never tested.</param>
/// <param name="Selected">The node in use.</param>
/// <param name="Address">The node's server and port as one text (<see cref="Node.Address"/>); empty until the page has it from the core.</param>
public sealed record ProxyRow(int Section, string Heading, string Id, string Label, string Protocol, string Delay, DelayTone Tone, bool Selected, string Address = "")
{
    /// <summary>How visible the hairline under the row is: none under the chosen row, which is a pill of its own.</summary>
    public double SeparatorOpacity => Selected ? 0 : 1;

    /// <summary>Whether there is a protocol to show under the name.</summary>
    public bool HasProtocol => Protocol.Length > 0;

    /// <summary>How visible the mark for "in use" is. Hidden, not removed: the names stay in one column.</summary>
    public double MarkOpacity => Selected ? 1 : 0;

    // One flag per tone: the list draws the delay once per tone and shows the one that applies, so that
    // each keeps its theme colour.
    public bool IsPlain => Tone == DelayTone.Plain;

    public bool IsFast => Tone == DelayTone.Fast;

    public bool IsSlow => Tone == DelayTone.Slow;

    public bool IsFailed => Tone == DelayTone.Failed;

    // The status dot beside the delay, once per tone (the table draws the dot, not a coloured number). The row that is in use
    // is the chosen one, drawn on the accent: its dot is white there, so the tone dots show on the other rows only.
    public bool ShowFastDot => Selected is false && Tone == DelayTone.Fast;

    public bool ShowSlowDot => Selected is false && Tone == DelayTone.Slow;

    public bool ShowFailedDot => Selected is false && Tone == DelayTone.Failed;

    public bool ShowChosenDot => Selected && Delay.Length > 0;

    /// <summary>The row said in one breath, for a screen reader: the protocol, the delay, and whether it is in use.</summary>
    public string Description(Strings strings)
    {
        var parts = new List<string>();
        if (Protocol.Length > 0)
        {
            parts.Add(Protocol);
        }
        if (Delay.Length > 0)
        {
            parts.Add(Delay);
        }
        if (Selected)
        {
            parts.Add(strings["proxies.selected"]);
        }
        return string.Join(", ", parts);
    }
}

/// <summary>The page as it is drawn.</summary>
/// <param name="Rows">The nodes, run by run.</param>
/// <param name="Count">How many nodes there are, or how many of them the search leaves.</param>
/// <param name="Notice">What stands in place of the list when it has no rows.</param>
/// <param name="Error">Why the last thing the user asked for did not work, in the core's words.</param>
/// <param name="Import">What the import button says.</param>
/// <param name="Test">What the test button says.</param>
/// <param name="CanSwitch">Whether a node can be chosen now.</param>
/// <param name="CanFastest">Whether the fastest node can be looked for and used now.</param>
/// <param name="CanCheck">Whether the profile can be checked now.</param>
public sealed record ProxiesShown(
    IReadOnlyList<ProxyRow> Rows,
    string Count,
    string? Notice,
    string? Error,
    string Import,
    bool CanImport,
    string Test,
    bool CanTest,
    bool CanSwitch,
    bool CanFastest = false,
    bool CanCheck = false)
{
    /// <summary>The node in use among the rows, or null.</summary>
    public ProxyRow? Selected => Rows.FirstOrDefault(row => row.Selected);
}

/// <summary>
/// The node list as the proxies page needs it. Which nodes a search leaves, how they are split by
/// subscription and what each node's last delay test said is decided by the core, in its <c>proxies</c>
/// command: every window gets the same answer. This reads that answer (<see cref="Read"/>) and turns it into
/// the page's rows and sentences (<see cref="Show"/>), the same way the Linux window does
/// (apps/linux-native/src/proxies.rs).
/// </summary>
/// <param name="Total">How many nodes there are.</param>
/// <param name="Shown">How many of them the search leaves.</param>
public sealed record Proxies(ulong Total, ulong Shown, IReadOnlyList<ProxySection> Sections)
{
    /// <summary>The core's command that answers with the node list.</summary>
    public const string Command = "proxies";

    /// <summary>The arguments of <see cref="Command"/> and of a delay test for a search.</summary>
    public static JsonElement Args(string query) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["query"] = query });

    /// <summary>The core's command that sets whether all traffic leaves directly, without a node (debug mode's egress).</summary>
    public const string SetDirectEgress = "set_direct_egress";

    /// <summary>The core's command that answers with the runtime state, which says whether the egress is direct.</summary>
    public const string Snapshot = "runtime_snapshot";

    /// <summary>The arguments of <see cref="SetDirectEgress"/>.</summary>
    public static JsonElement DirectEgressArgs(bool on) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, bool> { ["enabled"] = on });

    /// <summary>Whether the runtime state says that all traffic leaves directly.</summary>
    public static bool ReadDirectEgress(JsonElement snapshot) =>
        snapshot.ValueKind == JsonValueKind.Object && snapshot.TryGetProperty("directEgress", out var on) && on.ValueKind == JsonValueKind.True;

    /// <summary>The protocols the rows have, each once, in the order they first appear.</summary>
    public static IReadOnlyList<string> Protocols(IEnumerable<ProxyRow> rows) =>
        rows.Select(row => row.Protocol).Where(protocol => protocol.Length > 0).Distinct(StringComparer.Ordinal).ToList();

    /// <summary>The rows of one protocol; every row for a null or empty protocol.</summary>
    public static IReadOnlyList<ProxyRow> OfProtocol(IReadOnlyList<ProxyRow> rows, string? protocol) =>
        string.IsNullOrEmpty(protocol) ? rows : rows.Where(row => row.Protocol == protocol).ToList();

    /// <summary>What the core said to the choice of the fastest node, in the window's language; the core's own words for an answer this does not know.</summary>
    public static string FastestResult(Strings strings, JsonElement answer)
    {
        string? Param(string name) =>
            answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("params", out var parameters)
                && parameters.ValueKind == JsonValueKind.Object && parameters.TryGetProperty(name, out var value)
                && value.ValueKind == JsonValueKind.String
                    ? value.GetString()
                    : null;
        var code = answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("code", out var found) && found.ValueKind == JsonValueKind.String
            ? found.GetString()
            : null;
        if (code == "fastest.selected_delay" && Param("node") is { } node && Param("delay") is { } delay)
        {
            return strings.Format("proxies.fastest.result", node, delay);
        }
        return answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("message", out var message) && message.ValueKind == JsonValueKind.String
            ? message.GetString() ?? ""
            : "";
    }

    /// <summary>"12 nodes", and "1 node" where the language tells one from many.</summary>
    public static string Count(Strings strings, ulong nodes) =>
        nodes == 1 ? strings["proxies.count.one"] : strings.Format("proxies.count", nodes);

    /// <summary>Reads the core's answer. What is missing reads as "no nodes".</summary>
    public static Proxies Read(JsonElement answer)
    {
        var sections = new List<ProxySection>();
        if (Member(answer, "sections") is { ValueKind: JsonValueKind.Array } listed)
        {
            foreach (var section in listed.EnumerateArray())
            {
                var nodes = new List<ProxyNode>();
                if (Member(section, "nodes") is { ValueKind: JsonValueKind.Array } members)
                {
                    foreach (var node in members.EnumerateArray())
                    {
                        nodes.Add(new ProxyNode(
                            Text(node, "id") ?? "",
                            Text(node, "label") ?? "",
                            Text(node, "protocol") ?? "",
                            Member(node, "selected") is { ValueKind: JsonValueKind.True },
                            ReadDelay(Member(node, "delay"))));
                    }
                }
                sections.Add(new ProxySection(
                    Text(section, "group"),
                    nodes,
                    Member(section, "pasted") is { ValueKind: JsonValueKind.True }));
            }
        }
        return new Proxies(Number(answer, "total") ?? 0, Number(answer, "shown") ?? 0, sections);
    }

    /// <summary>The page for what is known now. <paramref name="proxies"/> is null while the core does not answer.</summary>
    public static ProxiesShown Show(Strings strings, bool coreAnswers, Proxies? proxies, ProxiesBusy busy, string? failure)
    {
        var rows = new List<ProxyRow>();
        var number = 0;
        // A subscription without nodes has no heading either.
        foreach (var section in (proxies?.Sections ?? Array.Empty<ProxySection>()).Where(section => section.Nodes.Count > 0))
        {
            var heading = section.Pasted ? strings["proxies.group.pasted"] : section.Group ?? strings["proxies.group.none"];
            foreach (var node in section.Nodes)
            {
                var (delay, tone) = node.Delay switch
                {
                    { Tested: false } => ("", DelayTone.Plain),
                    { Milliseconds: null } => (strings["proxies.delay.failed"], DelayTone.Failed),
                    { Milliseconds: { } ms, Fast: var fast } => (strings.Format("proxies.delay.ms", ms), fast ? DelayTone.Fast : DelayTone.Slow),
                };
                rows.Add(new ProxyRow(number, heading, node.Id, node.Label, node.Protocol, delay, tone, node.Selected));
            }
            number++;
        }
        var count = "";
        if (proxies is not null)
        {
            count = proxies.Shown == proxies.Total
                ? Count(strings, proxies.Total)
                : strings.Format("proxies.count.shown", proxies.Shown, proxies.Total);
        }
        string? notice = null;
        if (!coreAnswers)
        {
            notice = strings["overview.no_core"];
        }
        else if (proxies is { Total: 0 })
        {
            notice = strings["proxies.empty"];
        }
        else if (proxies is not null && rows.Count == 0)
        {
            notice = strings["proxies.no_match"];
        }
        return new ProxiesShown(
            rows,
            count,
            notice,
            Error: failure,
            Import: strings[busy.Importing ? "proxies.importing" : "proxies.import"],
            CanImport: coreAnswers && !busy.Importing,
            Test: strings[busy.Testing ? "proxies.testing" : "proxies.test"],
            CanTest: coreAnswers && !busy.Testing && rows.Count > 0,
            CanSwitch: coreAnswers && !busy.Switching,
            CanFastest: coreAnswers && !busy.Switching && !busy.Testing && rows.Count > 0,
            CanCheck: coreAnswers && !busy.Checking && proxies is { Total: > 0 });
    }

    private static NodeDelay ReadDelay(JsonElement? delay)
    {
        if (delay is not { ValueKind: JsonValueKind.Object } said)
        {
            return NodeDelay.Untested;
        }
        return Number(said, "ms") is { } ms
            ? NodeDelay.Answered(ms, Text(said, "tone") == "fast")
            : NodeDelay.Failed;
    }

    private static JsonElement? Member(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var member) ? member : null;

    private static string? Text(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.String } text ? text.GetString() : null;

    private static ulong? Number(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetUInt64(out var whole) ? whole : null;
}
