using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>An advertiser of a subnet: a member and whether the route goes through it now.</summary>
public sealed record MeshAdvertiser(string Name, bool InUse);

/// <summary>A virtual machine of a host group's range.</summary>
public sealed record MeshVm(string Name, string? Address, string? Domain);

/// <summary>What keeps a subnet on this device: a network of another adapter's address, or a route another adapter carries.</summary>
/// <param name="Kind">`interface_address` or `route`.</param>
/// <param name="Interface">The adapter's name as Windows shows it.</param>
/// <param name="Prefix">The network or the route's destination that the subnet overlaps.</param>
public sealed record MeshOverlapSource(string Kind, string Interface, string Prefix);

/// <summary>One subnet of the shared layer's answer (<c>view.mesh_subnets</c>).</summary>
/// <param name="Cidr">The subnet as the core gives it.</param>
/// <param name="Display">The subnet as it is listed (an external one-address network without its prefix).</param>
/// <param name="Kind">`lan`, `host_group`, `external` or `summary`.</param>
/// <param name="Label">The name the panel gave it, or null.</param>
/// <param name="Gateway">A host group's gateway in use, or null.</param>
/// <param name="HasBackup">A host group has a backup gateway configured.</param>
/// <param name="Bridge">The member an external network is imported through, or null.</param>
/// <param name="Vms">A host group's virtual machines.</param>
/// <param name="Region">The region's code, or null.</param>
/// <param name="Advertiser">The advertiser in use, or null.</param>
/// <param name="Advertisers">Every advertiser.</param>
/// <param name="Path">The members the traffic goes through, by name.</param>
/// <param name="LatencyMs">The latency, or null when it was not measured or timed out.</param>
/// <param name="Tone">The shared layer's tone of the latency: fast, medium, slow, timeout, or null.</param>
/// <param name="State">`ok`, `unreachable` or `refused`.</param>
/// <param name="Route">`mesh` or `local`.</param>
/// <param name="Overlaps">The ranges this one overlaps.</param>
/// <param name="Marks">`multi_source`, `overlap`, `local_overlap`, `foreign_overlap`, `refused`.</param>
/// <param name="OverlapSource">What the subnet is kept local for, or null when the core names none.</param>
public sealed record MeshSubnetRow(
    string Cidr,
    string Display,
    string Kind,
    string? Label,
    string? Gateway,
    bool HasBackup,
    string? Bridge,
    IReadOnlyList<MeshVm> Vms,
    string? Region,
    string? Advertiser,
    IReadOnlyList<MeshAdvertiser> Advertisers,
    IReadOnlyList<string> Path,
    long? LatencyMs,
    string? Tone,
    string State,
    string Route,
    IReadOnlyList<string> Overlaps,
    IReadOnlyList<string> Marks,
    MeshOverlapSource? OverlapSource = null);

/// <summary>The list of subnets (<c>view.mesh_subnets</c>).</summary>
/// <param name="Rows">The subnets; refused ones last.</param>
/// <param name="Refused">How many public ranges were refused.</param>
public sealed record MeshSubnets(IReadOnlyList<MeshSubnetRow> Rows, long Refused)
{
    /// <summary>The shared question.</summary>
    public const string Command = "view.mesh_subnets";

    /// <summary>The arguments of <see cref="Command"/>: the snapshot and what was typed into the search box.</summary>
    public static JsonElement Args(JsonElement status, string query) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["status"] = status, ["query"] = query });

    /// <summary>Reads the answer.</summary>
    public static MeshSubnets Read(JsonElement answer)
    {
        var rows = MeshJson.List(answer, "rows").Select(ReadRow).ToList();
        return new MeshSubnets(rows, MeshJson.Int(answer, "refused") ?? 0);
    }

    private static MeshSubnetRow ReadRow(JsonElement row)
    {
        var group = MeshJson.Member(row, "hostGroup");
        var gateway = group is { } g && MeshJson.Member(g, "gateway") is { } gw ? MeshJson.Text(gw, "name") : null;
        var bridge = MeshJson.Member(row, "bridge") is { } b ? MeshJson.Text(b, "name") : null;
        return new MeshSubnetRow(
            MeshJson.Text(row, "cidr") ?? "",
            MeshJson.Text(row, "display") ?? MeshJson.Text(row, "cidr") ?? "",
            MeshJson.Text(row, "kind") ?? "lan",
            MeshJson.Text(row, "label"),
            gateway,
            group is { } hg && MeshJson.Member(hg, "hasBackup") is { ValueKind: JsonValueKind.True },
            bridge,
            MeshJson.List(row, "vms")
                .Select(vm => new MeshVm(MeshJson.Text(vm, "name") ?? "", MeshJson.Text(vm, "address"), MeshJson.Text(vm, "domain")))
                .ToList(),
            MeshJson.Text(row, "region"),
            MeshJson.Text(row, "advertiser"),
            MeshJson.List(row, "advertisers")
                .Select(advertiser => new MeshAdvertiser(
                    MeshJson.Text(advertiser, "name") ?? "",
                    MeshJson.Member(advertiser, "inUse") is { ValueKind: JsonValueKind.True }))
                .ToList(),
            Texts(row, "path"),
            MeshJson.Int(row, "latencyMs"),
            MeshJson.Text(row, "tone"),
            MeshJson.Text(row, "state") ?? "ok",
            MeshJson.Text(row, "route") ?? "mesh",
            Texts(row, "overlaps"),
            Texts(row, "marks"),
            ReadSource(row));
    }

    private static MeshOverlapSource? ReadSource(JsonElement row) =>
        MeshJson.Member(row, "overlapSource") is { ValueKind: JsonValueKind.Object } source
            && MeshJson.Text(source, "interface") is { Length: > 0 } adapter
            && MeshJson.Text(source, "prefix") is { Length: > 0 } prefix
            ? new MeshOverlapSource(MeshJson.Text(source, "kind") ?? "interface_address", adapter, prefix)
            : null;

    private static List<string> Texts(JsonElement value, string name) =>
        MeshJson.List(value, name).Where(item => item.ValueKind == JsonValueKind.String).Select(item => item.GetString()!).ToList();
}

/// <summary>One subnet row of the compact table, every sentence ready.</summary>
/// <param name="Id">The subnet as the core gives it: what the page remembers a row by.</param>
/// <param name="Display">The subnet as listed.</param>
/// <param name="Label">The name the panel gave it, or null.</param>
/// <param name="Type">"Host group · 2", "External network", "Summary"; null for a LAN subnet, which has none.</param>
/// <param name="Marks">Multiple sources, overlap, overlaps this device's network, refused: said as text.</param>
/// <param name="Advertiser">The advertiser in use, or the unknown mark.</param>
/// <param name="Region">The region's name, or the unknown mark.</param>
/// <param name="Latency">The number, the timeout word or the unknown mark: the unit is in the column header.</param>
/// <param name="LatencyTone">The latency's dot.</param>
/// <param name="Children">What the row unfolds into: virtual machines, then other advertisers, then overlaps.</param>
/// <param name="Visible">How many children show before "N more".</param>
/// <param name="Remaining">"N more", or null when all show.</param>
public sealed record MeshSubnetShown(
    string Id,
    string Display,
    string? Label,
    string? Type,
    IReadOnlyList<string> Marks,
    string Advertiser,
    string Region,
    string Latency,
    MeshTone LatencyTone,
    IReadOnlyList<MeshChildShown> Children,
    int Visible,
    string? Remaining);

/// <summary>The subnets view as it is drawn.</summary>
/// <param name="Rows">The rows.</param>
/// <param name="Empty">Why there is nothing to list, or null.</param>
/// <param name="Refused">"3 public ranges refused", or null.</param>
public sealed record MeshSubnetsShown(IReadOnlyList<MeshSubnetShown> Rows, string? Empty, string? Refused)
{
    /// <summary>Works out what the view draws.</summary>
    public static MeshSubnetsShown From(Strings strings, MeshSubnets subnets, MeshQuery query) =>
        new(
            subnets.Rows.Select(row => Row(strings, row)).ToList(),
            subnets.Rows.Count == 0 ? strings[query.Search.Trim().Length > 0 ? "mesh.subnets.no_match" : "mesh.subnets.empty"] : null,
            subnets.Refused > 0 ? strings.Format("mesh.subnets.refused", subnets.Refused) : null);

    /// <summary>The type of a subnet in words: a host group says how many virtual machines it holds; a LAN subnet has none.</summary>
    public static string? TypeText(Strings strings, MeshSubnetRow row) => row.Kind switch
    {
        "host_group" => row.Vms.Count > 0 ? strings.Format("mesh.kind.host_group_count", row.Vms.Count) : strings["mesh.kind.host_group"],
        _ => MeshText.Kind(strings, row.Kind),
    };

    /// <summary>The marks of a subnet row, in words; one this version does not know is left out.</summary>
    public static IReadOnlyList<string> MarkTexts(Strings strings, MeshSubnetRow row) =>
        row.Marks.Select(mark => mark switch
        {
            "multi_source" or "overlap" or "local_overlap" or "foreign_overlap" or "refused" => strings["mesh.mark." + mark],
            _ => null,
        }).Where(text => text is not null).Select(text => text!).ToList();

    /// <summary>Why a subnet stays on this device: the adapter and the network or route it overlaps.</summary>
    public static string OverlapSourceText(Strings strings, MeshOverlapSource source) =>
        strings.Format(source.Kind == "route" ? "mesh.subnet.overlap_route" : "mesh.subnet.overlap_address", source.Interface, source.Prefix);

    /// <summary>The latency of a row: refused ranges have none to measure.</summary>
    public static string LatencyText(Strings strings, MeshSubnetRow row) =>
        row.State == "refused" ? MeshShown.Unknown : MeshText.Latency(strings, row.LatencyMs, row.State == "unreachable");

    /// <summary>One row.</summary>
    public static MeshSubnetShown Row(Strings strings, MeshSubnetRow row)
    {
        var children = new List<MeshChildShown>();
        foreach (var vm in row.Vms)
        {
            children.Add(new MeshChildShown("vm", vm.Name, vm.Domain ?? vm.Address, false));
        }
        if (row.Advertisers.Count > 1)
        {
            foreach (var advertiser in row.Advertisers)
            {
                children.Add(new MeshChildShown("member", advertiser.Name, strings[advertiser.InUse ? "mesh.advertiser.in_use" : "mesh.advertiser.standby"], false));
            }
        }
        foreach (var overlap in row.Overlaps)
        {
            children.Add(new MeshChildShown("subnet", strings.Format("mesh.subnet.overlap", overlap), null, false));
        }
        if (row.OverlapSource is { } source)
        {
            children.Add(new MeshChildShown("subnet", OverlapSourceText(strings, source), null, false));
        }
        var visible = Math.Min(children.Count, MeshShown.FoldedChildren);
        return new MeshSubnetShown(
            row.Cidr,
            row.Display,
            row.Label,
            TypeText(strings, row),
            MarkTexts(strings, row),
            row.Advertiser ?? MeshShown.Unknown,
            row.Region is { } region ? MeshText.Region(strings, region) : MeshShown.Unknown,
            LatencyText(strings, row),
            row.State == "refused" ? MeshTone.Neutral : MeshText.ToneOf(row.Tone),
            children,
            visible,
            visible < children.Count ? strings.Format("mesh.more", children.Count - visible) : null);
    }
}
