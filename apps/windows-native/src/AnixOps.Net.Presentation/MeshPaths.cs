using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One cross-region link (<c>view.mesh_paths</c>, <c>links</c>).</summary>
/// <param name="From">The region the link starts in (a code).</param>
/// <param name="To">The region it ends in (a code).</param>
/// <param name="Via">The region a detour goes through (a code), or null.</param>
/// <param name="Borders">The border members the link runs between, by name.</param>
/// <param name="LatencyMs">The link's latency.</param>
/// <param name="Loss">The link's loss as a ratio, only where the link reports it.</param>
/// <param name="State">`ok`, `detour` or `down`.</param>
public sealed record MeshLinkRow(string From, string To, string? Via, IReadOnlyList<string> Borders, long? LatencyMs, double? Loss, string State);

/// <summary>One custom path (<c>view.mesh_paths</c>, <c>custom</c>).</summary>
/// <param name="Id">The path's id.</param>
/// <param name="TargetKind">`member` or `subnet`.</param>
/// <param name="TargetLabel">The member's name or the subnet.</param>
/// <param name="Advertiser">For a subnet: the member that advertises it, or null.</param>
/// <param name="Via">The waypoints, by name.</param>
/// <param name="State">`pending`, `active`, `first_hop_only` or `fallback`.</param>
/// <param name="Unreachable">The waypoint involved, or null.</param>
/// <param name="Reason">Why the path is not fully in effect (`unreachable`, `unsupported`, `not_relay`, `hop_limit`, `no_echo`, `pending_timeout`), or null.</param>
public sealed record MeshCustomRow(string Id, string TargetKind, string TargetLabel, string? Advertiser, IReadOnlyList<string> Via, string State, string? Unreachable, string? Reason = null);

/// <summary>The path view (<c>view.mesh_paths</c>). <c>Links</c> is null when the core reports none (a single region),
/// <c>Custom</c> is null before custom paths exist: both are shown as an empty section. <c>DeviceManaged</c> is
/// <c>network.deviceManaged</c> (missing is false): the network follows device configuration, so the page shows the
/// policy and the custom paths and changes none of them. <c>NotSaved</c> is <c>notSaved</c> (missing is false): the
/// network runs from the user's own profile and is not saved here, so an edit would not last and the page changes none
/// of it either.</summary>
public sealed record MeshPaths(string Policy, IReadOnlyList<MeshLinkRow>? Links, IReadOnlyList<MeshCustomRow>? Custom, bool DeviceManaged = false, bool NotSaved = false)
{
    /// <summary>The catalogue key of the sentence a read-only page or dialog shows (device configuration first), or null
    /// when the network can be changed.</summary>
    public static string? ReadOnlyNote(bool deviceManaged, bool notSaved) =>
        deviceManaged ? "mesh.paths.managed" : notSaved ? "mesh.paths.not_saved" : null;

    /// <summary>The shared question; the arguments are those of <see cref="MeshEntry.Args"/>.</summary>
    public const string Command = "view.mesh_paths";

    /// <summary>Reads the answer.</summary>
    public static MeshPaths Read(JsonElement answer)
    {
        IReadOnlyList<MeshLinkRow>? links = MeshJson.Member(answer, "links") is { ValueKind: JsonValueKind.Array }
            ? MeshJson.List(answer, "links")
                .Select(link => new MeshLinkRow(
                    MeshJson.Text(link, "from") ?? "",
                    MeshJson.Text(link, "to") ?? "",
                    MeshJson.Text(link, "via"),
                    Texts(link, "borders"),
                    MeshJson.Int(link, "latencyMs"),
                    MeshJson.Double(link, "loss"),
                    MeshJson.Text(link, "state") ?? "ok"))
                .ToList()
            : null;
        IReadOnlyList<MeshCustomRow>? custom = MeshJson.Member(answer, "custom") is { ValueKind: JsonValueKind.Array }
            ? MeshJson.List(answer, "custom")
                .Select(path => new MeshCustomRow(
                    MeshJson.Text(path, "id") ?? "",
                    MeshJson.Text(path, "targetKind") ?? "subnet",
                    MeshJson.Text(path, "targetLabel") ?? MeshJson.Text(path, "target") ?? "",
                    MeshJson.Text(path, "advertiser"),
                    Texts(path, "via"),
                    MeshJson.Text(path, "state") ?? "active",
                    MeshJson.Text(path, "unreachable"),
                    MeshJson.Text(path, "reason")))
                .ToList()
            : null;
        var managed = MeshJson.Member(answer, "deviceManaged") is { ValueKind: JsonValueKind.True };
        var notSaved = MeshJson.Member(answer, "notSaved") is { ValueKind: JsonValueKind.True };
        return new MeshPaths(MeshJson.Text(answer, "policy") ?? "latency", links, custom, managed, notSaved);
    }

    private static List<string> Texts(JsonElement value, string name) =>
        MeshJson.List(value, name).Where(item => item.ValueKind == JsonValueKind.String).Select(item => item.GetString()!).ToList();
}

/// <summary>One cross-region link as drawn: a line of the links section.</summary>
/// <param name="Title">"Europe to Mainland China".</param>
/// <param name="State">Reachable, detoured or down.</param>
/// <param name="StateTone">The dot in front of the state.</param>
/// <param name="Via">"Via Asia Pacific" for a detour, else null.</param>
/// <param name="Borders">The border members, or the unknown mark.</param>
/// <param name="Latency">The number or the unknown mark.</param>
/// <param name="LatencyTone">The latency's dot.</param>
/// <param name="Loss">"1.2%" or the unknown mark.</param>
public sealed record MeshLinkShown(string Title, string State, MeshTone StateTone, string? Via, string Borders, string Latency, MeshTone LatencyTone, string Loss);

/// <summary>One custom path as drawn.</summary>
/// <param name="Id">The path's id.</param>
/// <param name="Target">The member or the subnet.</param>
/// <param name="Mono">The target is an address, drawn in the address font.</param>
/// <param name="Detail">"Advertised by ams-gw" for a subnet, else null.</param>
/// <param name="Via">The waypoints, joined by arrows, or the unknown mark.</param>
/// <param name="State">Pending, active, first hop only or fallen back.</param>
/// <param name="StateTone">The dot in front of the state.</param>
/// <param name="Problem">Why it is not fully in effect ("sha-host unreachable"), else null.</param>
/// <param name="Note">The explanations of a bidirectional path (source, bridge, reply, MTU), one per line, shown in the row's tooltip; else null.</param>
public sealed record MeshCustomShown(string Id, string Target, bool Mono, string? Detail, string Via, string State, MeshTone StateTone, string? Problem, string? Note = null);

/// <summary>The paths view as it is drawn: three sections, read only.</summary>
/// <param name="Policy">The default routing in words.</param>
/// <param name="Links">The cross-region links.</param>
/// <param name="LinksEmpty">Why there are none, or null.</param>
/// <param name="Custom">The custom paths.</param>
/// <param name="CustomEmpty">Why there are none, or null.</param>
/// <param name="ReadOnly">The network follows device configuration or is not saved here: nothing here is added, edited or removed.</param>
/// <param name="ManagedNote">The one sentence that says why, on a read-only page; else null.</param>
public sealed record MeshPathsShown(
    string Policy,
    IReadOnlyList<MeshLinkShown> Links,
    string? LinksEmpty,
    IReadOnlyList<MeshCustomShown> Custom,
    string? CustomEmpty,
    bool ReadOnly = false,
    string? ManagedNote = null,
    bool CanEdit = false)
{
    /// <summary>The arrow between waypoints.</summary>
    public const string Arrow = " → ";

    /// <summary>The routing policy in words: lowest latency (the default) or fewest hops.</summary>
    public static string PolicyText(Strings strings, string? policy) =>
        strings[policy == "hops" ? "mesh.policy.hops" : "mesh.policy.latency"];

    /// <summary>The catalogue key of a custom path's state word.</summary>
    public static string CustomStateKey(string state) => state switch
    {
        "fallback" => "mesh.mark.fallback",
        "first_hop_only" => "mesh.mark.first_hop_only",
        "pending" => "mesh.path.pending",
        _ => "mesh.path.active",
    };

    /// <summary>Why a fallen-back or first-hop-only path is not fully in effect, or null.</summary>
    public static string? CustomProblem(Strings strings, MeshCustomRow path)
    {
        if (path.State is not ("fallback" or "first_hop_only"))
        {
            return null;
        }
        string? Member(string key) => path.Unreachable is { } member ? strings.Format(key, member) : null;
        return path.Reason switch
        {
            null => path.State == "fallback" ? Member("mesh.path.unreachable") : null,
            "unsupported" or "not_relay" => Member("mesh.path.no_forward"),
            "hop_limit" => strings["mesh.path.hop_limit"],
            "no_echo" => Member("mesh.path.no_echo"),
            "pending_timeout" => Member("mesh.path.pending_timeout"),
            _ => Member("mesh.path.unreachable"),
        };
    }

    /// <summary>Works out what the view draws.</summary>
    public static MeshPathsShown From(Strings strings, MeshPaths paths)
    {
        var separator = strings.Language == Strings.English ? ", " : "、";
        var links = (paths.Links ?? new List<MeshLinkRow>()).Select(link => new MeshLinkShown(
            strings.Format("mesh.paths.pair", MeshText.Region(strings, link.From), MeshText.Region(strings, link.To)),
            MeshText.LinkState(strings, link.State),
            MeshText.LinkTone(link.State),
            link.State == "detour" && link.Via is { } via ? strings.Format("mesh.link.via", MeshText.Region(strings, via)) : null,
            link.Borders.Count == 0 ? MeshShown.Unknown : string.Join(separator, link.Borders),
            link.LatencyMs is { } ms ? ms.ToString(System.Globalization.CultureInfo.InvariantCulture) : MeshShown.Unknown,
            MeshText.LatencyTone(link.LatencyMs, link.State == "down"),
            link.Loss is { } loss ? MeshText.Loss(loss) : MeshShown.Unknown)).ToList();
        var custom = (paths.Custom ?? new List<MeshCustomRow>()).Select(path =>
        {
            return new MeshCustomShown(
                path.Id,
                path.TargetLabel,
                path.TargetKind == "subnet",
                path.Advertiser is { } advertiser ? strings.Format("mesh.path.advertiser", advertiser) : null,
                path.Via.Count == 0 ? MeshShown.Unknown : string.Join(Arrow, path.Via),
                strings[CustomStateKey(path.State)],
                path.State is "fallback" or "first_hop_only" ? MeshTone.Warning : path.State == "pending" ? MeshTone.Neutral : MeshTone.Good,
                CustomProblem(strings, path));
        }).ToList();
        var noteKey = MeshPaths.ReadOnlyNote(paths.DeviceManaged, paths.NotSaved);
        return new MeshPathsShown(
            PolicyText(strings, paths.Policy),
            links,
            links.Count == 0 ? strings["mesh.paths.links_none"] : null,
            custom,
            custom.Count == 0 ? strings["mesh.paths.custom_none"] : null,
            noteKey is not null,
            noteKey is { } key ? strings[key] : null);
    }
}
