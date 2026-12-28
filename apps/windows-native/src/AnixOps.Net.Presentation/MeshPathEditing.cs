using System.Net;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>A custom path as the editor holds it: a member (by id) or a subnet, and the waypoints, by member id, in order.</summary>
/// <param name="IsMember">The target is a member, else a subnet.</param>
/// <param name="Target">The member's id or the subnet.</param>
/// <param name="Via">The waypoints.</param>
/// <param name="Bidirectional">The path is also used for the replies (「双向」).</param>
public sealed record MeshPathDraft(bool IsMember, string Target, IReadOnlyList<string> Via, bool Bidirectional = false);

/// <summary>A custom path of the snapshot: its id and its draft.</summary>
public sealed record MeshPathSlot(string Id, MeshPathDraft Draft);

/// <summary>A member a path can go to or through.</summary>
public sealed record MeshPathMember(string Id, string Name);

/// <summary>
/// Custom paths (docs/mesh-ui.md, 路径; kernel 0.5). The snapshot names members by id; <c>mesh_set_paths</c> takes them by
/// virtual address, and the whole list every time. The same as the Apple clients' <c>MeshPaths</c> and the desktop's
/// <c>routingPaths</c>.
/// </summary>
public static class MeshPathEditing
{
    /// <summary>The most waypoints a path may name.</summary>
    public const int MaxWaypoints = 6;

    /// <summary>The paths of the snapshot.</summary>
    public static IReadOnlyList<MeshPathSlot> Current(JsonElement status) =>
        MeshJson.List(status, "paths").Select(path =>
        {
            var target = MeshJson.Member(path, "target");
            var via = MeshJson.List(path, "via").Where(item => item.ValueKind == JsonValueKind.String).Select(item => item.GetString()!).ToList();
            var id = MeshJson.Text(path, "id") ?? "";
            var both = MeshJson.Member(path, "bidirectional") is { ValueKind: JsonValueKind.True };
            if (target is { } found && MeshJson.Text(found, "peer") is { } peer)
            {
                return new MeshPathSlot(id, new MeshPathDraft(true, peer, via, both));
            }
            return new MeshPathSlot(id, new MeshPathDraft(false, target is { } subnet ? MeshJson.Text(subnet, "subnet") ?? "" : "", via, both));
        }).ToList();

    /// <summary>The members other than this device, by id and name.</summary>
    public static IReadOnlyList<MeshPathMember> Members(JsonElement status) =>
        MeshJson.List(status, "members")
            .Where(row => MeshJson.Text(row, "id") is not null)
            .Select(row => new MeshPathMember(MeshJson.Text(row, "id")!, MeshJson.Text(row, "name") ?? MeshJson.Text(row, "id")!))
            .ToList();

    /// <summary>The first thing wrong with a draft, as a wording id (with the number it is filled with), or null.</summary>
    public static string? Problem(MeshPathDraft draft)
    {
        if (draft.Target.Trim().Length == 0)
        {
            return "mesh.path.problem_target";
        }
        if (!draft.IsMember && !Subnet(draft.Target))
        {
            return "mesh.path.problem_subnet";
        }
        if (draft.Via.Count == 0 || draft.Via.Count > MaxWaypoints)
        {
            return "mesh.path.problem_waypoints";
        }
        return null;
    }

    /// <summary>Whether the text is an address with a prefix: `192.168.20.0/24`, `fd00::/8`.</summary>
    public static bool Subnet(string text)
    {
        var parts = text.Trim().Split('/');
        if (parts.Length != 2 || !IPAddress.TryParse(parts[0], out var address) || !int.TryParse(parts[1], System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out var prefix))
        {
            return false;
        }
        var four = address.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork;
        // A bare number reads as an address too ("1" is 0.0.0.1): an IPv4 address is written with its three dots.
        if (four ? parts[0].Count(character => character == '.') != 3 : !parts[0].Contains(':'))
        {
            return false;
        }
        return prefix <= (four ? 32 : 128);
    }

    /// <summary>
    /// The list for <c>mesh_set_paths</c> after removing the path <paramref name="remove"/> (an id) and adding
    /// <paramref name="add"/>, which replaces a path to the same target. Null when a member has no virtual address in the
    /// snapshot, or <paramref name="add"/> names no waypoint or too many.
    /// </summary>
    public static IReadOnlyList<JsonElement>? Routing(JsonElement status, string? remove = null, MeshPathDraft? add = null)
    {
        var known = Addresses(status);
        var saved = Current(status);
        var drafts = saved.Where(slot => slot.Id != remove).Select(slot => slot.Draft).ToList();
        if (add is not null)
        {
            if (add.Target.Length == 0 || add.Via.Count == 0 || add.Via.Count > MaxWaypoints)
            {
                return null;
            }
            drafts.RemoveAll(draft => draft.IsMember == add.IsMember && draft.Target == add.Target);
            drafts.Add(add);
        }
        var result = new List<JsonElement>();
        foreach (var draft in drafts)
        {
            var via = new List<string>();
            foreach (var id in draft.Via)
            {
                if (AddressOf(known, id) is not { } address)
                {
                    return null;
                }
                via.Add(address);
            }
            var entry = new Dictionary<string, object>();
            if (draft.IsMember)
            {
                if (AddressOf(known, draft.Target) is not { } peer)
                {
                    return null;
                }
                entry["to_peer"] = peer;
            }
            else
            {
                entry["to_subnet"] = draft.Target;
            }
            entry["via"] = via;
            // The flag is written when it is on, and written off for a path that had it: a list never drops it by saying nothing.
            if (draft.Bidirectional || saved.Any(slot => slot.Draft.Bidirectional && slot.Draft.IsMember == draft.IsMember && slot.Draft.Target == draft.Target))
            {
                entry["bidirectional"] = draft.Bidirectional;
            }
            result.Add(JsonSerializer.SerializeToElement(entry));
        }
        return result;
    }

    /// <summary>
    /// The virtual address of a member id. The snapshot names a node that is not a member now by the address itself, which
    /// is sent back as it is: otherwise one such path would keep every path from being removed or changed.
    /// </summary>
    private static string? AddressOf(Dictionary<string, string> known, string id)
    {
        if (known.TryGetValue(id, out var address))
        {
            return address;
        }
        // IPAddress reads a bare number as IPv4 too: an IPv4 address has its three dots.
        return IPAddress.TryParse(id, out _) && (id.Contains(':') || id.Count(character => character == '.') == 3) ? id : null;
    }

    /// <summary>Member id to virtual address without its prefix, this device included.</summary>
    private static Dictionary<string, string> Addresses(JsonElement status)
    {
        var known = new Dictionary<string, string>();
        var rows = new List<JsonElement>();
        if (MeshJson.Member(status, "self") is { } own)
        {
            rows.Add(own);
        }
        rows.AddRange(MeshJson.List(status, "members"));
        foreach (var row in rows)
        {
            if (MeshJson.Text(row, "id") is { } id && MeshJson.Text(row, "address") is { } address)
            {
                var bare = address.Split('/')[0];
                if (bare.Length > 0)
                {
                    known[id] = bare;
                }
            }
        }
        return known;
    }

    /// <summary>The path as one line: this device, the waypoints and the target, joined by arrows.</summary>
    public static string Preview(Strings strings, MeshPathDraft draft, IReadOnlyList<MeshPathMember> members)
    {
        string Name(string id) => members.FirstOrDefault(member => member.Id == id)?.Name ?? id;
        var end = draft.IsMember ? (draft.Target.Length == 0 ? "" : Name(draft.Target)) : draft.Target;
        var steps = new List<string> { strings["mesh.connection.self"] };
        steps.AddRange(draft.Via.Select(Name));
        if (end.Length > 0)
        {
            steps.Add(end);
        }
        return string.Join(MeshPathsShown.Arrow, steps);
    }
}
