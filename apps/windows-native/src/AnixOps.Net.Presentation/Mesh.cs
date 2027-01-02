using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>How the page can reach the core service.</summary>
public enum MeshLink
{
    /// <summary>Still looking for the service.</summary>
    Connecting,

    /// <summary>The service does not answer.</summary>
    Unavailable,

    /// <summary>The service answers.</summary>
    Connected,
}

/// <summary>The colour family of a dot, a mark or a line of text. The window maps each to a brand brush.</summary>
public enum MeshTone
{
    /// <summary>Nothing to say: off, unknown, timed out.</summary>
    Neutral,

    /// <summary>The brand's own colour: roles, kinds.</summary>
    Accent,

    /// <summary>Joined, online, fast.</summary>
    Good,

    /// <summary>Under way.</summary>
    Info,

    /// <summary>Needs a look: partly unreachable, slow, no forward secrecy.</summary>
    Warning,

    /// <summary>Failed, unreachable, unencrypted.</summary>
    Danger,
}

/// <summary>One short label with its colour: a role, a mark, a kind of subnet.</summary>
public sealed record MeshTag(string Text, MeshTone Tone);

/// <summary>The network the status snapshot names.</summary>
/// <param name="Id">The network's id.</param>
/// <param name="Name">What it is called; the id when the snapshot gives no name.</param>
/// <param name="State">`joined`, `joining`, `partial`, `not_joined` or `failed`.</param>
/// <param name="Security">`forward_secrecy`, `standard` or `none`; null when not said.</param>
/// <param name="JoiningStage">While joining: `connecting`, `assigning_address` or `measuring_regions`.</param>
/// <param name="PeersConnected">While joining: the peers connected so far.</param>
/// <param name="EngineRunning">False when the snapshot is the core's placeholder for "no engine runs" (<c>engineRunning: false</c>): the saved network without members, not a live answer. Missing means running.</param>
/// <param name="CanEdit">The core allows editing the saved network configuration.</param>
public sealed record MeshNetwork(string Id, string Name, string State, string? Security, string? JoiningStage, long? PeersConnected, bool EngineRunning = true, bool CanEdit = false);

/// <summary>This device in the snapshot.</summary>
public sealed record MeshSelf(string? Name, string? Domain, string? Address, string? Region, string? RegionState, string? RegionBorder);

/// <summary>
/// The core's answer to <c>mesh_status</c>: whether the core has a mesh at all, the network and this device. The whole
/// snapshot is kept (<see cref="Raw"/>) because the shared <c>view.mesh_*</c> questions take it as their argument; nothing
/// else is worked out here that the shared layer already works out.
/// </summary>
/// <param name="Available">The core has a mesh. This is what decides whether the sidebar shows the entry.</param>
/// <param name="Network">The network, or null when there is none.</param>
/// <param name="Self">This device, when the snapshot has it.</param>
/// <param name="Raw">The snapshot as the core gave it.</param>
public sealed record MeshStatus(bool Available, MeshNetwork? Network, MeshSelf? Self, JsonElement Raw)
{
    /// <summary>The core's command that forwards a request to the mesh engine.</summary>
    public const string Command = "runtime_control";
    /// <summary>Reads status and capabilities together for the full mesh page.</summary>
    public const string WithCapabilitiesCommand = "mesh_status_with_capabilities";

    /// <summary>The arguments of <see cref="Command"/> for the status snapshot.</summary>
    public static JsonElement Args() =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["request"] = new Dictionary<string, string> { ["cmd"] = "mesh_status" } });

    /// <summary>
    /// Reads the answer. A core without a mesh refuses the command, or answers <c>{"ok": false}</c> or
    /// <c>"available": false</c>: all of these read as "not available". A snapshot without the field is available.
    /// </summary>
    public static MeshStatus Read(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object || MeshJson.Member(answer, "ok") is { ValueKind: JsonValueKind.False }
            || MeshJson.Member(answer, "available") is { ValueKind: JsonValueKind.False })
        {
            return new MeshStatus(false, null, null, answer.ValueKind == JsonValueKind.Object ? answer.Clone() : default);
        }
        MeshNetwork? network = null;
        if (MeshJson.Member(answer, "network") is { ValueKind: JsonValueKind.Object } found)
        {
            var id = MeshJson.Text(found, "id") ?? "";
            var joining = MeshJson.Member(found, "joining");
            network = new MeshNetwork(
                id,
                MeshJson.Text(found, "name") ?? id,
                MeshJson.Text(found, "state") ?? "not_joined",
                MeshJson.Text(found, "security"),
                joining is { } stage ? MeshJson.Text(stage, "stage") : null,
                joining is { } peers ? MeshJson.Int(peers, "peersConnected") : null,
                MeshJson.Member(found, "engineRunning") is not { ValueKind: JsonValueKind.False },
                MeshJson.Member(found, "canEdit") is { ValueKind: JsonValueKind.True });
        }
        MeshSelf? self = null;
        if (MeshJson.Member(answer, "self") is { ValueKind: JsonValueKind.Object } own)
        {
            var basis = MeshJson.Member(own, "regionBasis");
            self = new MeshSelf(
                MeshJson.Text(own, "name"),
                MeshJson.Text(own, "domain"),
                MeshJson.Text(own, "address"),
                MeshJson.Text(own, "region"),
                MeshJson.Text(own, "regionState"),
                basis is { } border ? MeshJson.Text(border, "border") : null);
        }
        return new MeshStatus(true, network, self, answer.Clone());
    }

    /// <summary>The error code of a refused command (<c>{"ok": false, "error": {"code": …}}</c>), or null when it was taken.</summary>
    public static string? RefusalCode(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object || MeshJson.Member(answer, "ok") is not { ValueKind: JsonValueKind.False })
        {
            return null;
        }
        return MeshJson.Member(answer, "error") is { } error ? MeshJson.Text(error, "code") ?? "other" : "other";
    }

    /// <summary>The core's command that joins or leaves a saved network (the one the other clients use too).</summary>
    public const string JoinCommand = "set_mesh_joined";

    /// <summary>The arguments of <see cref="JoinCommand"/>.</summary>
    public static JsonElement JoinArgs(string network, bool joined) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["network"] = network, ["joined"] = joined });
}

/// <summary>What the list of members is asked to show: grouping, filter, order and search (S2).</summary>
/// <param name="GroupBy">`region`, `role` or `none`.</param>
/// <param name="Filter">`all`, `online`, `unreachable`, `gateway`, `host`, `border` or `custom_path`.</param>
/// <param name="Sort">`name`, `latency` or `address`.</param>
/// <param name="Search">What was typed into the search box.</param>
public sealed record MeshQuery(string GroupBy = "region", string Filter = "all", string Sort = "name", string Search = "")
{
    /// <summary>The groupings, in the order of their menu.</summary>
    public static IReadOnlyList<string> GroupBys { get; } = ["region", "role", "none"];

    /// <summary>The filters, in the order of their menu.</summary>
    public static IReadOnlyList<string> Filters { get; } = ["all", "online", "unreachable", "gateway", "host", "border", "custom_path"];

    /// <summary>The orders, in the order of their menu.</summary>
    public static IReadOnlyList<string> Sorts { get; } = ["name", "latency", "address"];

    /// <summary>Whether anything narrows the list down.</summary>
    public bool Narrowed => Search.Trim().Length > 0 || Filter != "all";

    /// <summary>The arguments of <see cref="MeshMembers.Command"/> for this status.</summary>
    public JsonElement Args(JsonElement status, JsonElement? devices = null, JsonElement? scanned = null) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object>
        {
            ["status"] = status,
            ["groupBy"] = GroupBy,
            ["filter"] = Filter,
            ["sort"] = Sort,
            ["query"] = Search,
            ["devices"] = devices is { } named ? named : Array.Empty<string>(),
            ["scanned"] = scanned is { } found ? found : Array.Empty<string>(),
        });
}

/// <summary>The entry (<c>view.mesh_entry</c>): what the sidebar and the page header count.</summary>
/// <param name="Available">The core has a mesh.</param>
/// <param name="Network">The network's name, or null.</param>
/// <param name="State">The network's state.</param>
/// <param name="Security">The encryption mode, when given.</param>
/// <param name="Online">Other members online.</param>
/// <param name="Total">Other members.</param>
/// <param name="Attention">A notice stands.</param>
public sealed record MeshEntry(bool Available, string? Network, string State, string? Security, long Online, long Total, bool Attention)
{
    /// <summary>The shared question.</summary>
    public const string Command = "view.mesh_entry";

    /// <summary>The arguments of <see cref="Command"/> and of <see cref="MeshNotice.Command"/>.</summary>
    public static JsonElement Args(JsonElement status) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["status"] = status });

    /// <summary>Reads the answer.</summary>
    public static MeshEntry Read(JsonElement answer) => new(
        MeshJson.Member(answer, "available") is { ValueKind: JsonValueKind.True },
        MeshJson.Text(answer, "network"),
        MeshJson.Text(answer, "state") ?? "not_joined",
        MeshJson.Text(answer, "security"),
        MeshJson.Int(answer, "online") ?? 0,
        MeshJson.Int(answer, "total") ?? 0,
        MeshJson.Member(answer, "attention") is { ValueKind: JsonValueKind.True });
}

/// <summary>One banner of the page (<c>view.mesh_notices</c>): an id and the values that fill its sentence.</summary>
/// <param name="Id">Names the sentence (<c>mesh.notice.…</c>); the catalogue has an entry of the same id.</param>
/// <param name="Key">Identifies the notice across answers.</param>
/// <param name="Values">What fills the sentence, in order.</param>
/// <param name="Action">The one button it offers (<c>network_settings</c>, <c>take_over</c>, <c>request_region</c>), or null.</param>
/// <param name="Notify">Whether it asks for one system notification.</param>
public sealed record MeshNotice(string Id, string Key, IReadOnlyList<JsonElement> Values, string? Action, bool Notify)
{
    /// <summary>The shared question; the arguments are those of <see cref="MeshEntry.Args"/>.</summary>
    public const string Command = "view.mesh_notices";

    /// <summary>Reads the answer, a list.</summary>
    public static IReadOnlyList<MeshNotice> Read(JsonElement answer)
    {
        var notices = new List<MeshNotice>();
        if (answer.ValueKind != JsonValueKind.Array)
        {
            return notices;
        }
        foreach (var notice in answer.EnumerateArray())
        {
            notices.Add(new MeshNotice(
                MeshJson.Text(notice, "id") ?? "",
                MeshJson.Text(notice, "key") ?? "",
                MeshJson.List(notice, "values"),
                MeshJson.Text(notice, "action"),
                MeshJson.Member(notice, "notify") is { ValueKind: JsonValueKind.True }));
        }
        return notices;
    }
}

/// <summary>Something a row unfolds into: a virtual machine, a subnet or a named device.</summary>
/// <param name="Kind">`vm`, `subnet` or `device`.</param>
/// <param name="Name">Its name, or the subnet.</param>
/// <param name="Address">Its address, when it has one.</param>
/// <param name="Domain">Its internal domain name, when it has one.</param>
/// <param name="Match">The search found it here.</param>
public sealed record MeshChild(string Kind, string Name, string? Address, string? Domain, bool Match, bool? Online = null, bool Unnamed = false, bool Named = false);

/// <summary>One member of the list.</summary>
public sealed record MeshRow(
    string Id,
    string Name,
    bool Self,
    string? Role,
    string State,
    string? Address,
    string? Domain,
    string Connection,
    long Hops,
    string? Transport,
    long? LatencyMs,
    string? Tone,
    string? ContainsNoun,
    long ContainsCount,
    IReadOnlyList<MeshChild> Children,
    long VisibleChildren,
    bool Open,
    IReadOnlyList<string> Marks);

/// <summary>A summary range of another region.</summary>
public sealed record MeshRange(string Display, string Kind, string State, long? LatencyMs);

/// <summary>Another region as one line (<c>groups[].summary</c>).</summary>
/// <param name="State">`ok`, `detour` or `down`.</param>
/// <param name="ExitBorder">The border member traffic leaves through.</param>
/// <param name="Via">The region a detour goes through (a code).</param>
/// <param name="LatencyMs">The link's latency.</param>
/// <param name="Loss">The link's loss as a ratio, only where the link reports it.</param>
/// <param name="Ranges">The region's summary ranges.</param>
public sealed record MeshRegionSummary(string State, string? ExitBorder, string? Via, long? LatencyMs, double? Loss, IReadOnlyList<MeshRange> Ranges);

/// <summary>The worst thing in a group: `unreachable` members or `fallback` paths, and how many.</summary>
public sealed record MeshWorst(string State, long Count);

/// <summary>The cross-region link to a group's region.</summary>
public sealed record MeshGroupLink(long? LatencyMs, string? Via);

/// <summary>One group of the list.</summary>
/// <param name="Key">A region code or a role; null for the single group of "no grouping".</param>
/// <param name="Count">Members in it.</param>
/// <param name="Open">Whether it opens unfolded.</param>
public sealed record MeshGroup(string? Key, long Count, bool Open, MeshWorst? Worst, MeshGroupLink? Link, MeshRegionSummary? Summary, IReadOnlyList<MeshRow> Rows);

/// <summary>The list of members (<c>view.mesh_members</c>).</summary>
/// <param name="GroupBy">What the answer grouped by.</param>
/// <param name="Groups">The groups.</param>
/// <param name="OwnDomain">This device's domain, when only the list knows it.</param>
/// <param name="Monitors">The monitor instances (监测节点): one group of their own, which no count includes; null when there are none.</param>
public sealed record MeshMembers(string GroupBy, IReadOnlyList<MeshGroup> Groups, string? OwnDomain, MeshGroup? Monitors = null)
{
    /// <summary>The shared question; the arguments are those of <see cref="MeshQuery.Args"/>.</summary>
    public const string Command = "view.mesh_members";

    /// <summary>Reads the answer.</summary>
    public static MeshMembers Read(JsonElement answer)
    {
        var groups = new List<MeshGroup>();
        foreach (var group in MeshJson.List(answer, "groups"))
        {
            MeshWorst? worst = MeshJson.Member(group, "worst") is { ValueKind: JsonValueKind.Object } w
                ? new MeshWorst(MeshJson.Text(w, "state") ?? "", MeshJson.Int(w, "count") ?? 0)
                : null;
            MeshGroupLink? link = MeshJson.Member(group, "link") is { ValueKind: JsonValueKind.Object } l
                ? new MeshGroupLink(MeshJson.Int(l, "latencyMs"), MeshJson.Text(l, "via"))
                : null;
            MeshRegionSummary? summary = null;
            if (MeshJson.Member(group, "summary") is { ValueKind: JsonValueKind.Object } s)
            {
                var ranges = MeshJson.List(s, "subnets")
                    .Select(range => new MeshRange(
                        MeshJson.Text(range, "display") ?? MeshJson.Text(range, "cidr") ?? "",
                        MeshJson.Text(range, "kind") ?? "summary",
                        MeshJson.Text(range, "state") ?? "ok",
                        MeshJson.Int(range, "latencyMs")))
                    .ToList();
                summary = new MeshRegionSummary(
                    MeshJson.Text(s, "state") ?? "ok",
                    MeshJson.Member(s, "exitBorder") is { } border ? MeshJson.Text(border, "name") : null,
                    MeshJson.Text(s, "via"),
                    MeshJson.Int(s, "latencyMs"),
                    MeshJson.Double(s, "loss"),
                    ranges);
            }
            groups.Add(new MeshGroup(
                MeshJson.Text(group, "key"),
                MeshJson.Int(group, "count") ?? 0,
                MeshJson.Member(group, "open") is { ValueKind: JsonValueKind.True },
                worst,
                link,
                summary,
                MeshJson.List(group, "rows").Select(ReadRow).ToList()));
        }
        MeshGroup? monitors = null;
        if (MeshJson.Member(answer, "monitors") is { ValueKind: JsonValueKind.Object } found)
        {
            monitors = new MeshGroup(
                MonitorsKey,
                MeshJson.Int(found, "count") ?? 0,
                MeshJson.Member(found, "open") is { ValueKind: JsonValueKind.True },
                null,
                null,
                null,
                MeshJson.List(found, "rows").Select(ReadRow).ToList());
        }
        return new MeshMembers(MeshJson.Text(answer, "groupBy") ?? "none", groups, MeshJson.Text(answer, "ownDomain"), monitors);
    }

    /// <summary>What the page remembers the monitor group folded or unfolded by (no region code or role has this form).</summary>
    public const string MonitorsKey = "~monitors";

    private static MeshRow ReadRow(JsonElement row)
    {
        var contains = MeshJson.Member(row, "contains");
        return new MeshRow(
            MeshJson.Text(row, "id") ?? "",
            MeshJson.Text(row, "name") ?? "",
            MeshJson.Member(row, "self") is { ValueKind: JsonValueKind.True },
            MeshJson.Text(row, "role"),
            MeshJson.Text(row, "state") ?? "",
            MeshJson.Text(row, "address"),
            MeshJson.Text(row, "domain"),
            MeshJson.Text(row, "connection") ?? "unreachable",
            MeshJson.Int(row, "hops") ?? 0,
            MeshJson.Text(row, "transport"),
            MeshJson.Int(row, "latencyMs"),
            MeshJson.Text(row, "tone"),
            contains is { } c ? MeshJson.Text(c, "noun") : null,
            contains is { } n ? MeshJson.Int(n, "count") ?? 0 : 0,
            MeshJson.List(row, "children")
                .Select(child => new MeshChild(
                    MeshJson.Text(child, "kind") ?? "subnet",
                    MeshJson.Text(child, "name") ?? "",
                    MeshJson.Text(child, "address"),
                    MeshJson.Text(child, "domain"),
                    MeshJson.Member(child, "match") is { ValueKind: JsonValueKind.True },
                    MeshJson.Member(child, "online") is { ValueKind: JsonValueKind.True or JsonValueKind.False } online ? online.ValueKind == JsonValueKind.True : null,
                    MeshJson.Member(child, "unnamed") is { ValueKind: JsonValueKind.True },
                    MeshJson.Member(child, "named") is { ValueKind: JsonValueKind.True }))
                .ToList(),
            MeshJson.Int(row, "visibleChildren") ?? 0,
            MeshJson.Member(row, "open") is { ValueKind: JsonValueKind.True },
            MeshJson.List(row, "marks").Where(mark => mark.ValueKind == JsonValueKind.String).Select(mark => mark.GetString()!).ToList());
    }
}

/// <summary>Everything the page asked the core for in one round.</summary>
/// <param name="Status">The core's status snapshot.</param>
/// <param name="Entry">The entry.</param>
/// <param name="Members">The list of members.</param>
/// <param name="Notices">The banners.</param>
/// <param name="Subnets">The list of subnets, or null when it was not asked for.</param>
/// <param name="Paths">The paths, or null when they were not asked for.</param>
/// <param name="Region">The region of this device, or null when it was not asked for.</param>
/// <param name="Acquiring">Why the device has no virtual address yet (<c>view.address_acquiring</c>), or null while it has one.</param>
/// <param name="Directs">What <c>view.mesh_direct</c> says of each member that has a <c>direct</c> state, by member id; null when it was not asked.</param>
/// <param name="OwnDirect">What <c>view.mesh_direct</c> says of this device (its NAT type), or null when it was not asked.</param>
public sealed record MeshAnswers(
    MeshStatus Status,
    MeshEntry Entry,
    MeshMembers Members,
    IReadOnlyList<MeshNotice> Notices,
    MeshSubnets? Subnets = null,
    MeshPaths? Paths = null,
    MeshRegion? Region = null,
    MeshBidirectional? Bidirectional = null,
    MeshAcquiring? Acquiring = null,
    IReadOnlyDictionary<string, MeshDirect>? Directs = null,
    MeshDirect? OwnDirect = null,
    MeshScan? Scan = null);

// What is drawn, every sentence ready.

/// <summary>A child of an expanded row.</summary>
/// <param name="Kind">`vm`, `subnet` or `device`: picks the picture.</param>
/// <param name="Address">A device's address: what naming it saves under.</param>
/// <param name="Online">Whether a device answered the last scan; null when no scan has seen it.</param>
/// <param name="Unnamed">A device without a name, listed by its address.</param>
/// <param name="Named">The name is one the user gave: what naming starts from.</param>
public sealed record MeshChildShown(string Kind, string Name, string? Detail, bool Match, string? Address = null, bool? Online = null, bool Unnamed = false, bool Named = false);

/// <summary>One member row of the compact table.</summary>
/// <param name="Id">The member's id: what the page remembers an unfolded row by.</param>
/// <param name="Name">The name.</param>
/// <param name="Tooltip">The full text of the name cell: name and internal domain name.</param>
/// <param name="State">The status dot.</param>
/// <param name="Tags">The role, then the marks.</param>
/// <param name="Contains">"2 subnets", "3 VMs", or null.</param>
/// <param name="Address">The virtual address, or the unknown mark.</param>
/// <param name="Connection">Peer-to-peer, relayed with hops, this device…</param>
/// <param name="Transport">TCP or UDP, or the unknown mark.</param>
/// <param name="Latency">The number, the timeout word or the unknown mark: the unit is in the column header.</param>
/// <param name="LatencyTone">The latency's dot.</param>
/// <param name="Open">Whether it unfolds by itself (the search found something inside).</param>
/// <param name="Children">What it unfolds into.</param>
/// <param name="Visible">How many children show before "N more".</param>
/// <param name="Remaining">"N more", or null when all show.</param>
/// <param name="Self">Whether it is this device: its latency is not measured, and the cell says so in words, with no dot.</param>
public sealed record MeshRowShown(
    string Id,
    string Name,
    string Tooltip,
    MeshTone State,
    IReadOnlyList<MeshTag> Tags,
    string? Contains,
    string Address,
    string Connection,
    string Transport,
    string Latency,
    MeshTone LatencyTone,
    bool Open,
    IReadOnlyList<MeshChildShown> Children,
    int Visible,
    string? Remaining,
    bool Self = false);

/// <summary>A summary range under another region's line.</summary>
public sealed record MeshRangeShown(string Text, MeshTag? Kind, MeshTone State, string Latency, MeshTone LatencyTone);

/// <summary>Another region as one line.</summary>
/// <param name="State">The word: reachable, detoured, down.</param>
/// <param name="StateTone">Its colour.</param>
/// <param name="Via">"Via Asia Pacific" while detoured, else null.</param>
/// <param name="Latency">The number or the unknown mark.</param>
/// <param name="Detail">"Exit border x · Loss 1.2%", or null.</param>
public sealed record MeshSummaryShown(string State, MeshTone StateTone, string? Via, string Latency, MeshTone LatencyTone, string? Detail, IReadOnlyList<MeshRangeShown> Ranges);

/// <summary>One group of the list.</summary>
/// <param name="Key">What the page remembers it unfolded or folded by.</param>
/// <param name="Title">The region or role; null when the list is not grouped.</param>
/// <param name="Count">"4 members".</param>
/// <param name="Detail">Cross-region link, latency and the worst thing in it, or null.</param>
/// <param name="Open">Unfolded by default.</param>
/// <param name="Summary">Present for another region: its one line replaces the header.</param>
public sealed record MeshGroupShown(string Key, string? Title, string? Count, string? Detail, bool Open, MeshSummaryShown? Summary, IReadOnlyList<MeshRowShown> Rows);

/// <summary>The list of members as drawn.</summary>
/// <param name="Groups">The groups.</param>
/// <param name="Empty">Why there is nothing to list, or null.</param>
/// <param name="Loading">The network is still being joined and nothing is listed yet: the list is loading, not empty (F5).</param>
/// <param name="Monitors">The group 「监测节点」, drawn after the others and counted nowhere; null when there is none.</param>
public sealed record MeshMembersShown(IReadOnlyList<MeshGroupShown> Groups, string? Empty, bool Loading = false, MeshGroupShown? Monitors = null);

/// <summary>A banner.</summary>
/// <param name="Key">Identifies it across rounds.</param>
/// <param name="Text">The sentence.</param>
/// <param name="Detail">The raw detail of a failure (a port, a network), or null.</param>
/// <param name="Action">The one button it offers that this window has a place for (`network_settings`), or null.</param>
/// <param name="ActionText">The button's name, or null.</param>
public sealed record MeshNoticeShown(string Key, string Text, string? Detail, string? Action = null, string? ActionText = null);

/// <summary>The header block of the page.</summary>
/// <param name="Name">The network's name.</param>
/// <param name="Status">"Joined · 3/4 online".</param>
/// <param name="StatusTone">The dot in front of it.</param>
/// <param name="Security">The encryption mode's word.</param>
/// <param name="SecurityTone">Danger for unencrypted, warning for no forward secrecy.</param>
/// <param name="Domain">This device's internal domain name, or null.</param>
/// <param name="Address">This device's virtual address, or null.</param>
/// <param name="Region">"Europe · Lowest latency to fra-border", or null.</param>
/// <param name="Joined">Whether the join switch is on.</param>
public sealed record MeshHeaderShown(
    string Name,
    string Status,
    MeshTone StatusTone,
    string? Security,
    MeshTone SecurityTone,
    string? Domain,
    string? Address,
    string? Region,
    bool Joined);

/// <summary>What stands in place of the page.</summary>
public enum MeshPageKind
{
    /// <summary>Waiting for the service or for its first answer.</summary>
    Waiting,

    /// <summary>The service does not answer, or the core has no mesh.</summary>
    Message,

    /// <summary>The core has a mesh and no network is saved.</summary>
    NoNetwork,

    /// <summary>A network: header, notices and members.</summary>
    Network,
}

/// <summary>The page as it is drawn.</summary>
/// <param name="Kind">What stands in the page's place.</param>
/// <param name="Message">The sentence for <see cref="MeshPageKind.Message"/> and <see cref="MeshPageKind.Waiting"/>.</param>
/// <param name="Demo">The line that says the data is made up, or null.</param>
/// <param name="Header">The header block.</param>
/// <param name="Notices">The banners, in order.</param>
/// <param name="Refusal">Why the last press of the join switch did not work, or null.</param>
/// <param name="Members">The list.</param>
/// <param name="Subnets">The subnets view, when the answers have it.</param>
/// <param name="Paths">The paths view, when the answers have it.</param>
/// <param name="Own">The page of this device, when the snapshot has the device.</param>
public sealed record MeshShown(
    MeshPageKind Kind,
    string Message,
    string? Demo,
    MeshHeaderShown? Header,
    IReadOnlyList<MeshNoticeShown> Notices,
    string? Refusal,
    MeshMembersShown? Members,
    MeshSubnetsShown? Subnets = null,
    MeshPathsShown? Paths = null,
    MeshOwnShown? Own = null)
{
    /// <summary>How many children of a row show before "N more" (docs/mesh-ui.md, N30, N31).</summary>
    public const int FoldedChildren = 5;

    /// <summary>What stands where a number is not known.</summary>
    public const string Unknown = Overview.Unknown;

    /// <summary>The notices that belong to the region row, not to the banners of the page (they come with the region row).</summary>
    private static readonly string[] RegionNotices = ["mesh.notice.region_rejected", "mesh.notice.region_suggestion"];

    /// <summary>Works out what the page draws.</summary>
    /// <param name="strings">The interface language's wording.</param>
    /// <param name="link">Whether the service answers.</param>
    /// <param name="demo">The demo network is shown.</param>
    /// <param name="answers">The last round of answers, or null.</param>
    /// <param name="unavailable">The core said it has no mesh.</param>
    /// <param name="query">What the list is narrowed by.</param>
    /// <param name="refusal">The error code of the last refused press, or null.</param>
    /// <param name="pressing">The state a press of the join switch asked for while the core is still working on it (true: join, false: leave), or null.</param>
    public static MeshShown Show(Strings strings, MeshLink link, bool demo, MeshAnswers? answers, bool unavailable, MeshQuery query, string? refusal, bool? pressing = null)
    {
        var note = demo ? strings["mesh.demo"] : null;
        if (link != MeshLink.Connected)
        {
            return Plain(MeshPageKind.Message, strings[link == MeshLink.Unavailable ? "core.unavailable" : "core.connecting"], note);
        }
        if (answers is null)
        {
            return unavailable
                ? Plain(MeshPageKind.Message, strings["mesh.failure.unsupported"], note)
                : Plain(MeshPageKind.Waiting, "", note);
        }
        var status = answers.Status;
        if (!status.Available)
        {
            return Plain(MeshPageKind.Message, strings["mesh.failure.unsupported"], note);
        }
        if (status.Network is not { } network)
        {
            return Plain(MeshPageKind.NoNetwork, strings["mesh.empty"], note);
        }

        var offline = !network.EngineRunning;
        var notices = answers.Notices
            .Where(notice => !RegionNotices.Contains(notice.Id))
            .Select(notice => new MeshNoticeShown(
                notice.Key,
                MeshText.Notice(strings, notice),
                MeshText.NoticeDetail(notice),
                // The network settings are the one button this window has a place for; take-over is not offered here.
                notice.Action == "network_settings" ? notice.Action : null,
                notice.Action == "network_settings" ? strings["mesh.action.network_settings"] : null))
            .ToList();
        // A device with no virtual address yet says why, and where the range is set when that is what is missing.
        if (!offline && answers.Acquiring is { } acquiring)
        {
            notices.Add(acquiring.Shown(strings));
        }
        if (MeshJson.Member(status.Raw, "network") is { } raw && MeshJson.Text(raw, "editRefusal") is { } reason)
        {
            notices.Add(new MeshNoticeShown(reason, MeshText.Failure(strings, reason), null));
        }
        // A paused local proxy run has its own notice; the generic offline one would repeat it.
        if (offline && !answers.Notices.Any(notice => notice.Id == "mesh.notice.paused_local_proxy"))
        {
            // No engine is behind this snapshot: say so, first, instead of letting "joining" and an empty list pass for progress.
            notices.Insert(0, new MeshNoticeShown("mesh.offline", strings["mesh.offline"], null));
        }
        return new MeshShown(
            MeshPageKind.Network,
            "",
            note,
            HeaderFor(strings, network, status.Self, answers.Entry, answers.Members.OwnDomain, pressing),
            notices,
            refusal is null ? null : MeshText.Failure(strings, refusal),
            MembersFor(strings, answers.Members, query, network.State == "joining" && !offline, offline),
            answers.Subnets is { } subnets ? MeshSubnetsShown.From(strings, subnets, query) : null,
            // 添加自定义路径, 编辑 and 移除 are drawn only while the engine runs mesh_set_paths (capabilities.mesh_commands).
            // The paths that are bidirectional are drawn with the shared layer's words (docs/mesh-ui.md, 路径).
            PathsFor(strings, answers),
            MeshOwnShown.From(strings, MeshOwn.Read(status.Raw), answers.Region, answers.Members.OwnDomain, answers.OwnDirect) is { } own
                ? own with { Waypoint = answers.Bidirectional?.Waypoint(strings) }
                : null);
    }

    private static MeshPathsShown? PathsFor(Strings strings, MeshAnswers answers)
    {
        if (answers.Paths is not { } paths)
        {
            return null;
        }
        var shown = MeshPathsShown.From(strings, paths) with { CanEdit = answers.Region is { CanEditPaths: true } };
        return answers.Bidirectional?.Apply(strings, shown) ?? shown;
    }

    private static MeshShown Plain(MeshPageKind kind, string message, string? demo) =>
        new(kind, message, demo, null, [], null, null);

    private static MeshHeaderShown HeaderFor(Strings strings, MeshNetwork network, MeshSelf? self, MeshEntry entry, string? ownDomain, bool? pressing = null)
    {
        var state = network.State;
        var word = MeshText.State(strings, state);
        string line;
        if (!network.EngineRunning)
        {
            line = strings["mesh.state.offline"];
        }
        else if (state == "joining" && network.JoiningStage == "connecting" && network.PeersConnected is { } peers)
        {
            line = strings.Format("mesh.joining.peers", peers);
        }
        else if (state == "joining" && MeshText.JoiningStage(strings, network.JoiningStage) is { } stage)
        {
            line = stage;
        }
        else if (state is "joined" or "partial")
        {
            line = strings.Format("mesh.status.online", word, entry.Online, entry.Total);
        }
        else
        {
            line = word;
        }
        var region = self is { Region: { } code } ? MeshText.RegionLine(strings, code, self.RegionState, self.RegionBorder) : null;
        var tone = network.EngineRunning ? MeshText.StateTone(state) : MeshTone.Neutral;
        if (pressing is { } wanted)
        {
            // The press is still being carried out: the switch shows the state asked for, and the line says what is under way.
            line = strings[wanted ? "mesh.state.joining" : "mesh.state.leaving"];
            tone = MeshTone.Info;
        }
        return new MeshHeaderShown(
            network.Name,
            line,
            tone,
            MeshText.Security(strings, network.Security),
            MeshText.SecurityTone(network.Security),
            self?.Domain ?? ownDomain,
            self?.Address,
            region,
            pressing ?? state is "joined" or "joining" or "partial");
    }

    private static MeshMembersShown MembersFor(Strings strings, MeshMembers members, MeshQuery query, bool joining, bool offline)
    {
        var groups = new List<MeshGroupShown>();
        foreach (var group in members.Groups)
        {
            groups.Add(Group(strings, members.GroupBy, group));
        }
        // The monitor instances stand in a group of their own after the others (collapsed unless a search or filter found one).
        MeshGroupShown? monitors = members.Monitors is { } found
            ? new MeshGroupShown(
                MeshMembers.MonitorsKey,
                strings["mesh.monitors"],
                strings.Format("mesh.count", found.Count),
                null,
                found.Open,
                null,
                found.Rows.Select(row => Row(strings, row)).ToList())
            : null;
        // While the network is being joined and nothing is listed yet, the list is loading and not empty.
        var loading = joining && groups.Count == 0 && monitors is null && !query.Narrowed;
        var empty = groups.Count == 0 && monitors is null && !loading
            ? strings[offline ? "mesh.members.offline" : query.Narrowed ? "mesh.members.no_match" : "mesh.members.empty"]
            : null;
        return new MeshMembersShown(groups, empty, loading, monitors);
    }

    private static MeshGroupShown Group(Strings strings, string groupBy, MeshGroup group)
    {
        var key = group.Key ?? "";
        var rows = group.Rows.Select(row => Row(strings, row)).ToList();
        if (groupBy == "none")
        {
            return new MeshGroupShown(key, null, null, null, true, null, rows);
        }
        var title = groupBy == "role" ? MeshText.Role(strings, key) ?? key : MeshText.Region(strings, key);
        if (group.Summary is { } summary)
        {
            return new MeshGroupShown(key, title, null, null, group.Open, Summary(strings, summary), rows);
        }
        var detail = new List<string>();
        if (group.Link is { } link)
        {
            if (link.Via is { } via)
            {
                detail.Add(strings.Format("mesh.link.via", MeshText.Region(strings, via)));
            }
            if (link.LatencyMs is { } ms)
            {
                detail.Add(strings.Format("proxies.delay.ms", ms));
            }
        }
        if (group.Worst is { } worst)
        {
            detail.Add(strings.Format(worst.State == "unreachable" ? "mesh.worst.unreachable" : "mesh.worst.fallback", worst.Count));
        }
        return new MeshGroupShown(
            key,
            title,
            strings.Format("mesh.count", group.Count),
            detail.Count == 0 ? null : string.Join(" · ", detail),
            group.Open,
            null,
            rows);
    }

    /// <summary>Another region's line: its name's state, the way out, the latency and, where the link reports it, the loss.</summary>
    public static MeshSummaryShown Summary(Strings strings, MeshRegionSummary summary)
    {
        var detail = new List<string>();
        if (summary.ExitBorder is { } border)
        {
            detail.Add(strings.Format("mesh.link.exit", border));
        }
        if (summary.Loss is { } loss)
        {
            detail.Add(strings.Format("mesh.link.loss", MeshText.Loss(loss)));
        }
        return new MeshSummaryShown(
            MeshText.LinkState(strings, summary.State),
            MeshText.LinkTone(summary.State),
            summary.State == "detour" && summary.Via is { } via ? strings.Format("mesh.link.via", MeshText.Region(strings, via)) : null,
            summary.LatencyMs is { } ms ? ms.ToString(CultureInfo.InvariantCulture) : Unknown,
            MeshText.LatencyTone(summary.LatencyMs, summary.State == "down"),
            detail.Count == 0 ? null : string.Join(" · ", detail),
            summary.Ranges.Select(range => new MeshRangeShown(
                range.Display,
                MeshText.Kind(strings, range.Kind) is { } kind ? new MeshTag(kind, MeshTone.Accent) : null,
                range.State == "ok" ? MeshTone.Good : MeshTone.Danger,
                range.LatencyMs is { } latency ? latency.ToString(CultureInfo.InvariantCulture) : Unknown,
                MeshText.LatencyTone(range.LatencyMs, range.State == "unreachable"))).ToList());
    }

    /// <summary>One member row.</summary>
    public static MeshRowShown Row(Strings strings, MeshRow row)
    {
        var tags = new List<MeshTag>();
        if (MeshText.Role(strings, row.Role) is { } role)
        {
            tags.Add(new MeshTag(role, MeshTone.Accent));
        }
        foreach (var mark in row.Marks)
        {
            if (MeshText.Mark(strings, mark) is { } text)
            {
                tags.Add(new MeshTag(text, MeshTone.Warning));
            }
        }
        var children = row.Children
            .Select(child => new MeshChildShown(child.Kind, child.Name, child.Unnamed ? null : child.Domain ?? child.Address, child.Match, child.Address, child.Online, child.Unnamed, child.Named))
            .ToList();
        var visible = (int)Math.Clamp(row.VisibleChildren, 0, children.Count);
        string? contains = row.ContainsNoun is null
            ? null
            : strings.Format(row.ContainsNoun == "vms" ? "mesh.contains.vms" : "mesh.contains.subnets", row.ContainsCount);
        return new MeshRowShown(
            row.Id,
            row.Name,
            row.Domain is { } domain ? row.Name + "\n" + domain : row.Name,
            MeshText.StateTone(row.State),
            tags,
            contains,
            row.Address ?? Unknown,
            // This device is named in the connection column; it has no latency to itself.
            MeshText.Connection(strings, row.Connection, row.Hops),
            row.Transport?.ToUpperInvariant() ?? Unknown,
            row.Self ? Unknown : MeshText.Latency(strings, row.LatencyMs, MeshText.Unreachable(row)),
            row.Self ? MeshTone.Neutral : MeshText.ToneOf(row.Tone),
            row.Open,
            children,
            visible,
            visible < children.Count ? strings.Format("mesh.more", children.Count - visible) : null,
            row.Self);
    }
}

/// <summary>The words for the mesh's ids and values. The shared layer gives ids; the wording is the catalogue's.</summary>
public static class MeshText
{
    /// <summary>The name of a region as shown: the core sends the code, and the four default regions are named in the
    /// language of the window. Another code is shown as it is.</summary>
    public static string Region(Strings strings, string? code) => code switch
    {
        "cn" or "ap" or "eu" or "na" => strings["mesh.region." + code],
        _ => code ?? "",
    };

    /// <summary>The network's state in words.</summary>
    public static string State(Strings strings, string? state) =>
        strings["mesh.state." + (state is "joined" or "joining" or "partial" or "failed" ? state : "not_joined")];

    /// <summary>The colour of the dot in front of a state (a network's or a member's).</summary>
    public static MeshTone StateTone(string? state) => state switch
    {
        "joined" or "online" => MeshTone.Good,
        "joining" => MeshTone.Info,
        "partial" => MeshTone.Warning,
        "failed" or "unreachable" => MeshTone.Danger,
        _ => MeshTone.Neutral,
    };

    /// <summary>The encryption mode in words, or null when the snapshot does not say.</summary>
    public static string? Security(Strings strings, string? security) => security switch
    {
        "forward_secrecy" or "standard" or "none" => strings["mesh.security." + security],
        _ => null,
    };

    /// <summary>Unencrypted is marked dangerous, no forward secrecy a warning.</summary>
    public static MeshTone SecurityTone(string? security) => security switch
    {
        "none" => MeshTone.Danger,
        "standard" => MeshTone.Warning,
        _ => MeshTone.Accent,
    };

    /// <summary>A role in words, or null for none or an unknown one.</summary>
    public static string? Role(Strings strings, string? role) => role switch
    {
        "border" or "gateway" or "host" or "server" or "client" => strings["mesh.role." + role],
        _ => null,
    };

    /// <summary>How a member is reached.</summary>
    public static string Connection(Strings strings, string? connection, long hops) => connection switch
    {
        "self" => strings["mesh.connection.self"],
        "direct" => strings["mesh.connection.direct"],
        "relay" => strings.Format("mesh.connection.relay", hops),
        "cross_region" => strings.Format("mesh.connection.cross_region", hops),
        "via_host" => strings["mesh.connection.via_host"],
        "via_gateway" => strings["mesh.connection.via_gateway"],
        _ => strings["mesh.connection.unreachable"],
    };

    /// <summary>Whether a member cannot be reached: its state or its connection says so. A relayed member is reachable; the
    /// kernel just does not measure its latency.</summary>
    public static bool Unreachable(MeshRow row) => row.State == "unreachable" || row.Connection == "unreachable";

    /// <summary>The latency in milliseconds without its unit (the column header has it). Without a value: the word for no
    /// answer when the member, route or link is unreachable, otherwise 「—」 (not measured, as for a relayed member, N13).</summary>
    public static string Latency(Strings strings, long? milliseconds, bool unreachable) =>
        milliseconds is { } ms
            ? ms.ToString(CultureInfo.InvariantCulture)
            : unreachable ? strings["mesh.latency.timeout"] : MeshShown.Unknown;

    /// <summary>The tone of a latency: fast under 120 ms, medium under 250 ms, slow from there. Without a value it is
    /// <c>timeout</c> when unreachable and <c>none</c> when not measured. The thresholds are the node list's and the shared
    /// layer's (<c>view.mesh_latency_tone</c>).</summary>
    public static string ToneName(long? milliseconds, bool unreachable = false) => milliseconds switch
    {
        null => unreachable ? "timeout" : "none",
        < 120 => "fast",
        < 250 => "medium",
        _ => "slow",
    };

    /// <summary>The colour of a latency.</summary>
    public static MeshTone LatencyTone(long? milliseconds, bool unreachable = false) => ToneOf(ToneName(milliseconds, unreachable));

    /// <summary>The colour of a tone the shared layer named.</summary>
    public static MeshTone ToneOf(string? tone) => tone switch
    {
        "fast" => MeshTone.Good,
        "medium" => MeshTone.Warning,
        "slow" => MeshTone.Danger,
        _ => MeshTone.Neutral,
    };

    /// <summary>A mark on a member row, or null for one this version does not know.</summary>
    public static string? Mark(Strings strings, string mark) => mark switch
    {
        "duplicate" or "unmanaged" or "fallback" or "first_hop_only" or "external_bridge" => strings["mesh.mark." + mark],
        _ => null,
    };

    /// <summary>The tag of a subnet kind; a LAN subnet has none.</summary>
    public static string? Kind(Strings strings, string? kind) => kind switch
    {
        "host_group" or "external" or "summary" => strings["mesh.kind." + kind],
        _ => null,
    };

    /// <summary>Whether another region can be reached: reachable, detoured, down.</summary>
    public static string LinkState(Strings strings, string? state) =>
        strings["mesh.link." + (state is "detour" or "down" ? state : "ok")];

    /// <summary>The colour of another region's state.</summary>
    public static MeshTone LinkTone(string? state) => state switch
    {
        "down" => MeshTone.Danger,
        "detour" => MeshTone.Warning,
        _ => MeshTone.Good,
    };

    /// <summary>A loss ratio (0.012) as a percentage with at most one decimal: 1.2%.</summary>
    public static string Loss(double ratio) =>
        (Math.Round(ratio * 1000, MidpointRounding.AwayFromZero) / 10).ToString("0.#", CultureInfo.InvariantCulture) + "%";

    /// <summary>What a join stage says, or null for an unknown one.</summary>
    public static string? JoiningStage(Strings strings, string? stage) => stage switch
    {
        "connecting" or "assigning_address" or "measuring_regions" => strings["mesh.joining." + stage],
        _ => null,
    };

    /// <summary>`self.ipForwarding` in words: on, off or not needed; null when the core does not say.</summary>
    public static string? IpForwarding(Strings strings, string? state) => state switch
    {
        "on" or "off" or "not_needed" => strings["mesh.forwarding." + state],
        _ => null,
    };

    /// <summary>The backbone of a border member: "1/2 links up · Partly down", the state alone when the core gives no counts.</summary>
    public static string Backbone(Strings strings, MeshBackbone backbone)
    {
        var state = strings["mesh.backbone." + (backbone.State is "ok" or "partial" or "down" ? backbone.State : "unavailable")];
        return backbone.LinksUp is { } up && backbone.LinksTotal is { } total
            ? strings.Format("mesh.backbone.links", up, total) + " · " + state
            : state;
    }

    /// <summary>The region of this device with why it is there: "Europe · Lowest latency to fra-border".</summary>
    public static string RegionLine(Strings strings, string code, string? state, string? border)
    {
        var name = Region(strings, code);
        return state switch
        {
            "pending" => strings.Format("mesh.region.pending", name),
            "pinned" => strings.Format("mesh.region.pinned", name),
            _ => border is null ? name : strings.Format("mesh.region.basis", name, border),
        };
    }

    /// <summary>A failure reason (a network's failure code, or the code of a refused command) in one sentence.</summary>
    public static string Failure(Strings strings, string? code)
    {
        var id = "mesh.failure." + code;
        return code is not null && strings.Keys.Contains(id) ? strings[id] : strings["mesh.failure.other"];
    }

    /// <summary>The text of a notice (<c>view.mesh_notices</c>).</summary>
    public static string Notice(Strings strings, MeshNotice notice)
    {
        string Text(int index) => index < notice.Values.Count
            ? notice.Values[index].ValueKind == JsonValueKind.String ? notice.Values[index].GetString() ?? "" : notice.Values[index].ToString()
            : "";
        string RegionAt(int index) => Region(strings, Text(index));
        switch (notice.Id)
        {
            case "mesh.notice.path_fallback" or "mesh.notice.path_unsupported" or "mesh.notice.path_pending_timeout" or "mesh.notice.path_no_echo":
                return strings.Format(notice.Id, Text(0), Text(1));
            case "mesh.notice.path_hop_limit":
                return strings.Format(notice.Id, Text(0));
            case "mesh.notice.detour_loss":
                return strings.Format(notice.Id, RegionAt(0), RegionAt(1), RegionAt(2), Text(3));
            case "mesh.notice.detour_latency":
                return notice.Values.Count > 3 && notice.Values[3].ValueKind == JsonValueKind.Number
                    ? strings.Format(notice.Id, RegionAt(0), RegionAt(1), RegionAt(2), Text(3))
                    : strings.Format("mesh.notice.detour_latency_high", RegionAt(0), RegionAt(1), RegionAt(2));
            case "mesh.notice.partial":
            {
                var names = new List<string>();
                if (notice.Values.Count > 1 && notice.Values[1].ValueKind == JsonValueKind.Array)
                {
                    names.AddRange(notice.Values[1].EnumerateArray().Select(name => name.ToString()));
                }
                var separator = strings.Language == Strings.English ? ", " : "、";
                return strings.Format(notice.Id, names.Count, string.Join(separator, names));
            }
            case "mesh.notice.region_rejected":
                return notice.Values.Count > 1
                    ? strings.Format("mesh.notice.region_rejected_reason", Text(1))
                    : strings["mesh.notice.region_rejected"];
            case "mesh.notice.region_suggestion" or "mesh.notice.link_down":
                return strings.Format(notice.Id, RegionAt(0));
            case "mesh.notice.address_unmanaged":
                return strings.Format(notice.Id, Text(0));
            case "mesh.notice.host_group_unreachable":
                return notice.Values.Count > 1 && notice.Values[1].ValueKind == JsonValueKind.String
                    ? strings.Format(notice.Id, Text(0), Text(1))
                    : strings.Format("mesh.notice.host_group_unreachable_plain", Text(0));
            default:
                // `failure:<code>`, or `failure:<code>:<peer>` for a refused peer.
                return Failure(strings, FailureCode(notice.Key));
        }
    }

    /// <summary>The raw detail of a failure notice (the port, the overlapping network), for people who need to copy it.</summary>
    public static string? NoticeDetail(MeshNotice notice)
    {
        if (!notice.Key.StartsWith("failure:", StringComparison.Ordinal) || notice.Values.Count == 0)
        {
            return null;
        }
        var value = notice.Values[0];
        return value.ValueKind == JsonValueKind.String ? value.GetString() : value.ToString();
    }

    private static string? FailureCode(string key)
    {
        const string prefix = "failure:";
        if (!key.StartsWith(prefix, StringComparison.Ordinal))
        {
            return null;
        }
        return key[prefix.Length..].Split(':', 2)[0];
    }
}

/// <summary>
/// The made-up network of the demo mode (<c>--demo-mesh</c>): the snapshot of the Apple clients' demo, built in, and the
/// variants in which the region change request is waiting or was refused, and one with links and custom paths. It replaces the core's answer to
/// <c>mesh_status</c> and its capabilities; the shared <c>view.mesh_*</c> questions are still answered by the service.
/// </summary>
public static class MeshDemo
{
    /// <summary>The variants <c>--mesh-variant</c> takes.</summary>
    public static IReadOnlyList<string> Variants { get; } = ["pending", "rejected", "paths", "bidirectional", "bidirectional-empty", "joining", "offline", "edit", "edit-no-listen", "acquiring", "monitors", .. MeshManagedDemo.Variants];

    public static JsonElement EditForm { get; } = Parse(
        """{"name":"office","fieldEdits":true,"peers":"udp://192.0.2.10:11010","address":"192.0.2.5/24","listen":"11010","standard":false}""");

    public static JsonElement EditFormFor(string? variant) => variant == "edit-no-listen" ? EditFormWithoutListen : EditForm;

    private static JsonElement EditFormWithoutListen { get; } = Parse(
        """{"name":"office","fieldEdits":true,"peers":"udp://192.0.2.10:11010","address":"192.0.2.5/24","standard":true}""");

    private static readonly Lazy<string> Base = new(Load);

    /// <summary>Simulates both region actions for the demo. No commands are sent to the engine.</summary>
    public static JsonElement Capabilities { get; } = Parse(
        """{"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests","mesh_region_request_state","mesh_path_bidirectional"],"mesh_commands":["mesh_set_paths","mesh_set_policy","mesh_set_relay","mesh_set_host_mode","mesh_advertise","mesh_withdraw","mesh_set_bidirectional_waypoint"]}}""");

    /// <summary>The snapshot, or for a variant the one whose region change request is pending or was refused with the
    /// administrator's reason (the same changes as the Apple clients make).</summary>
    public static JsonElement Status(Strings strings, string? variant)
    {
        if (variant is null || !Variants.Contains(variant))
        {
            return Parse(Base.Value);
        }
        if (MeshManagedDemo.Answer(variant) is not null)
        {
            // The network is the plain one; only 受管接入 differs.
            return Parse(Base.Value);
        }
        var root = JsonNode.Parse(Base.Value)!.AsObject();
        if (variant is "edit" or "edit-no-listen")
        {
            var network = root["network"]!.AsObject();
            network["canEdit"] = true;
            if (variant == "edit-no-listen")
            {
                network["security"] = "standard";
            }
            return Parse(root.ToJsonString());
        }
        if (variant is "joining" or "offline" or "acquiring")
        {
            // A network that is being joined and has no members yet (the page's loading state): before the first member
            // list the device has no address, no region and no members, so the page shows the dash and skeleton rows.
            var network = root["network"]!.AsObject();
            network["state"] = "joining";
            network["joining"] = JsonNode.Parse("""{"stage": "assigning_address"}""");
            if (variant == "offline")
            {
                // The core's placeholder while no engine runs: the same bare network, marked as having no engine behind it.
                network.Remove("joining");
                network["engineRunning"] = false;
            }
            foreach (var key in new[] { "self", "members", "regions", "subnets", "links" })
            {
                root.Remove(key);
            }
            if (variant == "acquiring")
            {
                // A network of one's own with a blank address and no member to read the range from: the banner says why and
                // offers 「网络设置」 (mesh-acquiring-*).
                network["canEdit"] = true;
                root["self"] = JsonNode.Parse("""{"addressAcquisition": {"state": "acquiring", "reason": "need_range"}}""");
            }
            return Parse(root.ToJsonString());
        }
        if (variant == "monitors")
        {
            // One monitor instance beside the members: no virtual address, reachable only through a relay. The shared
            // demo file has none, so that the Apple clients' pictures stay as they are.
            root["members"]!.AsArray().Add(JsonNode.Parse(
                """{"id":"m-9","name":"HealthCheckNode","hostname":"HealthCheckNode","role":"member","region":"eu","state":"online","connection":"relay","hops":1,"transport":"udp","latencyMs":58,"path":["m-1","m-9"],"pathState":"auto","subnets":[],"vms":[],"duplicateOf":[]}"""));
            return Parse(root.ToJsonString());
        }
        if (variant == "paths")
        {
            AddLinks(root);
            // Show all four path states and both problem lines in the screenshots.
            AddPaths(root, """
                [
                  {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-3"], "state": "pending"},
                  {"id": "p-2", "target": {"peer": "m-5"}, "via": ["m-1", "m-3"], "state": "first_hop_only", "reason": "unsupported", "unreachable": "m-1"},
                  {"id": "p-3", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-1", "m-3"], "state": "fallback", "reason": "hop_limit"},
                  {"id": "p-4", "target": {"subnet": "203.0.113.0/24"}, "via": ["m-3"], "state": "active"}
                ]
                """);
            return Parse(root.ToJsonString());
        }
        if (variant is "bidirectional" or "bidirectional-empty")
        {
            // One bidirectional path in effect and one that fell back (双向不可用), and the waypoint setting turned on with
            // two grants (none in the variant `bidirectional-empty`, the empty list); the keys are made-up bytes.
            AddLinks(root);
            AddPaths(root, """
                [
                  {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "state": "active", "bidirectional": true},
                  {"id": "p-2", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-1"], "state": "fallback", "bidirectional": true, "reason": "bidirectional_unavailable", "unreachable": "m-1"}
                ]
                """);
            const string key1 = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
            const string key2 = "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=";
            root["members"]![0]!["authenticatedStaticKey"] = key1;
            root["members"]![1]!["authenticatedStaticKey"] = key2;
            var grants = variant == "bidirectional"
                ? $$"""
                    [
                      {"memberKey": "{{key1}}", "kind": "subnet", "target": "192.0.2.0/24"},
                      {"memberKey": "{{key2}}", "kind": "peer", "target": "10.144.144.12"}
                    ]
                    """
                : "[]";
            root["network"]!["waypoint"] = JsonNode.Parse($$"""
                {"enabled": true, "secure": true, "fullNode": true, "relay": true, "waypointRelay": true, "grants": {{grants}}}
                """);
            return Parse(root.ToJsonString());
        }
        var self = root["self"]!.AsObject();
        self.Remove("regionSuggestion");
        var request = new JsonObject { ["id"] = "req-1", ["region"] = "ap", ["state"] = variant };
        if (variant == "pending")
        {
            self["regionState"] = "pending";
        }
        else
        {
            request["rejectReason"] = strings["mesh.demo.reject_reason"];
        }
        self["regionRequest"] = request;
        return Parse(root.ToJsonString());
    }

    // The two cross-region links every platform's demo shows: eu to ap reachable, eu to cn down.
    private static void AddLinks(JsonObject root) => root["links"] = JsonNode.Parse("""
        [
          {"from": "eu", "to": "ap", "borders": ["m-1"], "latencyMs": 231, "loss": 0.012, "state": "ok"},
          {"from": "eu", "to": "cn", "borders": ["m-1"], "latencyMs": null, "state": "down"}
        ]
        """);

    // Sets the custom paths and keeps their sample subnets selectable in the path editor.
    private static void AddPaths(JsonObject root, string paths)
    {
        root["paths"] = JsonNode.Parse(paths);
        var subnets = root["subnets"]!.AsArray();
        foreach (var path in root["paths"]!.AsArray())
        {
            if (path?["target"]?["subnet"]?.GetValue<string>() is not { } cidr)
            {
                continue;
            }
            var subnet = subnets[0]!.DeepClone();
            subnet["cidr"] = cidr;
            subnets.Add(subnet);
            root["members"]![1]!["subnets"]!.AsArray().Add(cidr);
        }
    }

    private static JsonElement Parse(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    private static string Load()
    {
        using var stream = typeof(MeshDemo).Assembly.GetManifestResourceStream("mesh-demo.json")
            ?? throw new InvalidDataException("the demo mesh is not built into this library");
        using var reader = new StreamReader(stream);
        return reader.ReadToEnd();
    }
}

/// <summary>Reading JSON by hand: a missing or null member reads as absent.</summary>
internal static class MeshJson
{
    public static JsonElement? Member(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var found) && found.ValueKind != JsonValueKind.Null ? found : null;

    /// <summary>A string member; an empty one reads as absent.</summary>
    public static string? Text(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.String } text && text.GetString() is { Length: > 0 } content ? content : null;

    public static long? Int(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetInt64(out var whole) ? whole : null;

    public static double? Double(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetDouble(out var real) ? real : null;

    public static IReadOnlyList<JsonElement> List(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Array } list ? list.EnumerateArray().ToList() : new List<JsonElement>();
}
