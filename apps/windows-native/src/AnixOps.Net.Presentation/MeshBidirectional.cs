using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>A grant of the waypoint setting: a verified member's key and the one address or subnet it may reach through this device.</summary>
/// <param name="Key">The member's verified static key, as the kernel writes it.</param>
/// <param name="Name">The member's name, or the sentence for a key whose member is not there.</param>
/// <param name="Kind">`peer` (one member address) or `subnet`.</param>
/// <param name="Target">The address or the subnet.</param>
public sealed record MeshGrant(string Key, string Name, string Kind, string Target);

/// <summary>A member a grant can name: its verified key and its name.</summary>
public sealed record MeshVerifiedMember(string Key, string Name);

/// <summary>The setting 「作为双向途经点」 as it is drawn.</summary>
/// <param name="Enabled">The setting is on.</param>
/// <param name="CanEdit">The engine takes it, and the network is saved here and not device-managed.</param>
/// <param name="CanSwitch">The switch can be pressed: it can be edited, and it is on or may be turned on.</param>
/// <param name="Note">The sentence under the switch: why it is read-only, what it lacks, or what it does.</param>
/// <param name="Grants">The grants.</param>
/// <param name="Members">The members a grant can name (the ones with a verified key).</param>
public sealed record MeshWaypointShown(bool Enabled, bool CanEdit, bool CanSwitch, string Note, IReadOnlyList<MeshGrant> Grants, IReadOnlyList<MeshVerifiedMember> Members);

/// <summary>
/// Bidirectional custom paths and the waypoint setting (<c>view.mesh_bidirectional</c>; docs/mesh-ui.md, 路径 and 本机). The
/// decisions are the shared layer's: which paths are bidirectional and in what state, what the engine can edit, who may be
/// granted. This only puts the catalogue's sentences to the keys it gives. The answer is kept as the shared layer gave it.
/// </summary>
/// <param name="CanEdit">The add and edit dialogs offer 「双向」: the engine takes it.</param>
/// <param name="CanSetWaypoint">The engine takes the waypoint setting.</param>
/// <param name="Rows">One entry per path that is configured bidirectional.</param>
/// <param name="Setting">The waypoint setting of the answer, or null.</param>
public sealed record MeshBidirectional(bool CanEdit, bool CanSetWaypoint, IReadOnlyList<JsonElement> Rows, JsonElement? Setting)
{
    /// <summary>The shared question: the arguments are those of <see cref="Args"/>.</summary>
    public const string Command = "view.mesh_bidirectional";

    /// <summary>The status, the live capability reply (null grants nothing) and, for the editor, the subnet being edited.</summary>
    public static JsonElement Args(JsonElement status, JsonElement? capabilities, string? target = null) =>
        JsonSerializer.SerializeToElement(new { status, capabilities, target });

    /// <summary>Reads the answer.</summary>
    public static MeshBidirectional Read(JsonElement answer) => new(
        MeshJson.Member(answer, "canEdit") is { ValueKind: JsonValueKind.True },
        MeshJson.Member(answer, "canSetWaypoint") is { ValueKind: JsonValueKind.True },
        MeshJson.List(answer, "rows").ToList(),
        MeshJson.Member(answer, "waypoint") is { ValueKind: JsonValueKind.Object } setting ? (JsonElement?)setting : null);

    /// <summary>Whether the answer says the target holds an external network behind a bridge, so that an external host sees the bridge's address.</summary>
    public static bool Bridge(JsonElement answer) => MeshJson.Member(answer, "bridge") is { ValueKind: JsonValueKind.True };

    /// <summary>The explanations of the option for a target: where the peer sees the traffic come from, the bridge's address for an
    /// external host, how the replies return, and the MTU. One line each.</summary>
    public static string Explanation(Strings strings, bool bridge)
    {
        var lines = new List<string> { strings["mesh.path.bidirectional_source"] };
        if (bridge)
        {
            lines.Add(strings["mesh.path.bidirectional_bridge"]);
        }
        lines.Add(strings["mesh.path.bidirectional_reply"]);
        lines.Add(strings["mesh.path.bidirectional_mtu"]);
        return string.Join("\n", lines);
    }

    // A sentence of the shared layer: { key, member }, with the member's name filled in when there is one.
    private static string? Sentence(Strings strings, JsonElement? line)
    {
        if (line is not { ValueKind: JsonValueKind.Object } found || MeshJson.Text(found, "key") is not { } key)
        {
            return null;
        }
        return MeshJson.Text(found, "member") is { } member ? strings.Format(key, member) : strings[key];
    }

    private static string Count(JsonElement value, string name) =>
        (MeshJson.Int(value, name) ?? 0).ToString(System.Globalization.CultureInfo.InvariantCulture);

    /// <summary>Draws the bidirectional paths over the rows <see cref="MeshPathsShown.From"/> made: the state word and its dot, the mark
    /// 「双向」 after the target's detail, and the reason, what becomes of new connections, the results by gateway and the note that the
    /// engine cannot change the path, in one line.</summary>
    public MeshPathsShown Apply(Strings strings, MeshPathsShown shown)
    {
        var separator = strings.Language == Strings.English ? "; " : "；";
        var custom = shown.Custom.ToList();
        foreach (var row in Rows)
        {
            var at = custom.FindIndex(path => path.Id == MeshJson.Text(row, "id"));
            if (at < 0)
            {
                continue;
            }
            var path = custom[at];
            var mark = strings["mesh.path.bidirectional"];
            var parts = new List<string>();
            if (Sentence(strings, MeshJson.Member(row, "problem")) is { } problem)
            {
                parts.Add(problem);
            }
            if (MeshJson.Text(row, "consequence") is { } consequence)
            {
                parts.Add(strings[consequence]);
            }
            foreach (var gateway in MeshJson.List(row, "destinations"))
            {
                var name = MeshJson.Text(gateway, "gateway") ?? strings["mesh.path.gateway_unknown"];
                parts.Add(strings.Format("mesh.path.destination_summary", name, Count(gateway, "active"), Count(gateway, "fallback")));
                var problems = MeshJson.List(gateway, "problems").ToList();
                // 「双向不可用」 once for the gateway, then each result's reason and what becomes of its new connections.
                if (problems.Count > 0 && MeshJson.Text(problems[0], "state") is { } unavailable)
                {
                    parts.Add(strings[unavailable]);
                }
                foreach (var item in problems)
                {
                    if (Sentence(strings, item) is { } reason)
                    {
                        parts.Add(strings.Format("mesh.path.destination_problem", reason, Count(item, "count")));
                    }
                    if (MeshJson.Text(item, "consequence") is { } result)
                    {
                        parts.Add(strings[result]);
                    }
                }
            }
            foreach (var field in new[] { "untracked", "locked" })
            {
                if (MeshJson.Text(row, field) is { } key)
                {
                    parts.Add(strings[key]);
                }
            }
            var notes = MeshJson.List(row, "notes").Where(note => note.ValueKind == JsonValueKind.String).Select(note => strings[note.GetString()!]).ToList();
            custom[at] = path with
            {
                State = strings[MeshJson.Text(row, "stateKey") ?? "mesh.path.active"],
                StateTone = MeshJson.Text(row, "tone") switch
                {
                    "good" => MeshTone.Good,
                    "warning" => MeshTone.Warning,
                    _ => MeshTone.Neutral,
                },
                Detail = path.Detail is { } detail ? detail + " · " + mark : mark,
                Problem = parts.Count == 0 ? null : string.Join(separator, parts),
                Note = notes.Count == 0 ? null : string.Join("\n", notes),
            };
        }
        return shown with { Custom = custom };
    }

    /// <summary>The setting as it is drawn, or null where it is not offered: not a full node, the network does not run, or the engine
    /// lacks the command and nothing makes it read-only.</summary>
    public MeshWaypointShown? Waypoint(Strings strings)
    {
        if (Setting is not { } setting)
        {
            return null;
        }
        var note = MeshJson.Text(setting, "note");
        var offered = MeshJson.Member(setting, "offered") is { ValueKind: JsonValueKind.True };
        if (!offered || (!CanSetWaypoint && note is null))
        {
            return null;
        }
        var enabled = MeshJson.Member(setting, "enabled") is { ValueKind: JsonValueKind.True };
        var canEdit = MeshJson.Member(setting, "canEdit") is { ValueKind: JsonValueKind.True };
        var blocker = MeshJson.Text(setting, "blocker");
        var sentence = (note, blocker) switch
        {
            (not null, _) => strings["mesh.waypoint." + note],
            (null, not null) when !enabled => strings["mesh.waypoint.blocker_" + blocker],
            _ => strings["mesh.waypoint.note"],
        };
        var unknown = strings["mesh.waypoint.key_unknown"];
        var grants = MeshJson.List(setting, "grants")
            .Select(grant => new MeshGrant(
                MeshJson.Text(grant, "memberKey") ?? "",
                MeshJson.Text(grant, "name") ?? unknown,
                MeshJson.Text(grant, "kind") ?? "subnet",
                MeshJson.Text(grant, "target") ?? ""))
            .ToList();
        var members = MeshJson.List(setting, "members")
            .Select(member => new MeshVerifiedMember(MeshJson.Text(member, "key") ?? "", MeshJson.Text(member, "name") ?? ""))
            .Where(member => member.Key.Length > 0)
            .ToList();
        return new MeshWaypointShown(enabled, canEdit, canEdit && (enabled || blocker is null), sentence, grants, members);
    }

    /// <summary>The whole setting <c>mesh_set_bidirectional_waypoint</c> replaces: <c>{ enabled, grants: [{ member_key, to_peer | to_subnet }] }</c>.</summary>
    public static JsonElement SettingFor(bool enabled, IReadOnlyList<MeshGrant> grants) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object>
        {
            ["enabled"] = enabled,
            ["grants"] = grants
                .Select(grant => new Dictionary<string, string> { ["member_key"] = grant.Key, [grant.Kind == "peer" ? "to_peer" : "to_subnet"] = grant.Target })
                .ToList(),
        });

    /// <summary>A grant of the dialog: the chosen member and the typed target, which is a subnet when it has a prefix length and one member
    /// address otherwise. Null for no member or an empty target; the core checks the rest and says why not.</summary>
    public static MeshGrant? NewGrant(MeshVerifiedMember? member, string target)
    {
        var text = target.Trim();
        return member is null || text.Length == 0
            ? null
            : new MeshGrant(member.Key, member.Name, text.Contains('/', StringComparison.Ordinal) ? "subnet" : "peer", text);
    }

    /// <summary>The grants show five rows until the person asks for all of them (N26), as the custom paths do.</summary>
    public const int GrantsFolded = 5;

    /// <summary>How many grant rows are drawn: all of them, or the first five.</summary>
    public static int GrantsVisible(int count, bool all) => all ? count : Math.Min(count, GrantsFolded);

    /// <summary>The grants with one put back at its place (undoing a removal); the list as it is when the same member and range are already
    /// in it, so that undoing twice or after a re-add does not duplicate the grant.</summary>
    public static IReadOnlyList<MeshGrant> WithGrantAt(IReadOnlyList<MeshGrant> grants, MeshGrant grant, int place)
    {
        if (grants.Any(item => item.Key == grant.Key && item.Target == grant.Target))
        {
            return grants;
        }
        var list = new List<MeshGrant>(grants);
        list.Insert(Math.Clamp(place, 0, list.Count), grant);
        return list;
    }
}
