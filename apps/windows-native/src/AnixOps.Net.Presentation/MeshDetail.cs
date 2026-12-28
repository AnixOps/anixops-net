using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One line of the detail pane: a label and its value, or a single text.</summary>
/// <param name="Key">Names the line (`domain`, `address`, …): what the page builds its automation id from.</param>
/// <param name="Label">The label, or the single text when <paramref name="Value"/> is null.</param>
/// <param name="Value">The value, or null for a line of one text.</param>
/// <param name="CopyLabel">The name of the button that copies the value, or null when it cannot be copied.</param>
/// <param name="Dot">The dot in front of the value, or null.</param>
/// <param name="Mono">The text is an address and is drawn in the address font.</param>
public sealed record MeshFact(string Key, string Label, string? Value, string? CopyLabel = null, MeshTone? Dot = null, bool Mono = false);

/// <summary>A group of lines of the detail pane, under a heading.</summary>
public sealed record MeshDetailSection(string Key, string? Title, IReadOnlyList<MeshFact> Facts);

/// <summary>The detail pane of a member or a subnet.</summary>
/// <param name="Id">What the pane shows: the member's id or the subnet.</param>
/// <param name="Heading">"Member details".</param>
/// <param name="Title">The member's name or the subnet.</param>
/// <param name="Sections">The groups of lines.</param>
public sealed record MeshDetailShown(string Id, string Heading, string Title, IReadOnlyList<MeshDetailSection> Sections)
{
    /// <summary>The pane of a member. The row gives what the list shows; the snapshot gives the region, the hops and the
    /// state of the path, which the list does not carry.</summary>
    public static MeshDetailShown ForMember(Strings strings, MeshRow row, MeshStatus status, MeshDirect? direct = null)
    {
        var members = MeshJson.List(status.Raw, "members");
        var element = row.Self
            ? MeshJson.Member(status.Raw, "self")
            : members.Where(candidate => MeshJson.Text(candidate, "id") == row.Id).Select(candidate => (JsonElement?)candidate).FirstOrDefault();

        var identity = new List<MeshFact>();
        var tone = row.Self ? MeshTone.Good : MeshText.StateTone(row.State);
        identity.Add(new MeshFact("state", strings["mesh.detail.state"], strings[tone == MeshTone.Danger ? "mesh.member.offline" : "mesh.member.online"], null, tone));
        if (row.Domain is { } domain)
        {
            identity.Add(new MeshFact("domain", strings["mesh.domain"], domain, strings["mesh.domain.copy"]));
        }
        if (row.Address is { } address)
        {
            identity.Add(new MeshFact("address", strings["mesh.address"], address, strings["mesh.address.copy"], null, true));
        }
        if (MeshText.Role(strings, row.Role) is { } role)
        {
            identity.Add(new MeshFact("role", strings["mesh.detail.role"], role));
        }
        var code = element is { } found ? MeshJson.Text(found, "region") : null;
        if (code is not null)
        {
            // Only this device knows why it is in its region.
            var region = row.Self && status.Self is { Region: not null } own
                ? MeshText.RegionLine(strings, own.Region!, own.RegionState, own.RegionBorder)
                : MeshText.Region(strings, code);
            identity.Add(new MeshFact("region", strings["mesh.region"], region));
        }
        foreach (var mark in row.Marks)
        {
            if (MeshText.Mark(strings, mark) is { } text)
            {
                identity.Add(new MeshFact("mark", text, null));
            }
        }
        var sections = new List<MeshDetailSection> { new("identity", null, identity) };

        if (!row.Self)
        {
            var path = new List<MeshFact> { new("connection", strings["mesh.column.connection"], MeshText.Connection(strings, row.Connection, row.Hops)) };
            if (element is { } member)
            {
                path.Add(new MeshFact("path_state", strings["mesh.detail.path_state"], PathState(strings, MeshJson.Text(member, "pathState"))));
            }
            if (direct is not null)
            {
                // Why the traffic goes direct or through a relay (the shared layer's answer): nothing is added for a kernel that does not say.
                path.AddRange(direct.Facts(strings));
            }
            path.Add(new MeshFact("latency", strings["mesh.column.latency"], MeshText.Latency(strings, row.LatencyMs, MeshText.Unreachable(row)), null, MeshText.ToneOf(row.Tone)));
            sections.Add(new MeshDetailSection("path", strings["mesh.detail.path"], path));
            var hops = Hops(strings, status.Raw, element);
            if (hops.Count > 0)
            {
                sections.Add(new MeshDetailSection("hops", strings["mesh.detail.hops"], hops));
            }
        }

        var subnets = row.Children.Where(child => child.Kind == "subnet").Select(child => new MeshFact("subnet", child.Name, null, null, null, true)).ToList();
        if (subnets.Count > 0)
        {
            sections.Add(new MeshDetailSection("subnets", strings["mesh.detail.subnets"], subnets));
        }
        var vms = row.Children.Where(child => child.Kind == "vm").Select(child => new MeshFact("vm", child.Name, child.Domain ?? child.Address)).ToList();
        if (vms.Count > 0)
        {
            sections.Add(new MeshDetailSection("vms", strings["mesh.detail.vms"], vms));
        }
        var devices = row.Children.Where(child => child.Kind == "device").Select(child => new MeshFact("device", child.Name, DeviceValue(strings, child))).ToList();
        if (devices.Count > 0)
        {
            sections.Add(new MeshDetailSection("devices", strings["mesh.detail.devices"], devices));
        }
        return new MeshDetailShown(row.Id, strings["mesh.detail.member"], row.Name, sections);
    }

    // A device's address, and whether it answered the last scan; an unnamed one is listed by its address already.
    private static string? DeviceValue(Strings strings, MeshChild child)
    {
        var address = child.Unnamed ? null : child.Domain ?? child.Address;
        var state = child.Online is { } online ? strings[online ? "mesh.device.online" : "mesh.device.offline"] : null;
        return address is null ? state : state is null ? address : address + " · " + state;
    }

    /// <summary>The pane of a subnet.</summary>
    public static MeshDetailShown ForSubnet(Strings strings, MeshSubnetRow row)
    {
        var identity = new List<MeshFact> { new("subnet", strings["mesh.column.subnet"], row.Display, null, null, true) };
        if (row.Label is { } label)
        {
            identity.Add(new MeshFact("label", strings["mesh.sort.name"], label));
        }
        if (MeshSubnetsShown.TypeText(strings, row) is { } type)
        {
            identity.Add(new MeshFact("type", strings["mesh.column.type"], type));
        }
        identity.Add(new MeshFact("advertiser", strings["mesh.column.advertiser"], row.Advertiser ?? MeshShown.Unknown));
        if (row.Region is { } region)
        {
            identity.Add(new MeshFact("region", strings["mesh.region"], MeshText.Region(strings, region)));
        }
        if (row.Gateway is { } gateway)
        {
            identity.Add(new MeshFact("gateway", strings["mesh.role.gateway"], gateway));
            if (row.HasBackup)
            {
                identity.Add(new MeshFact("backup", strings["mesh.host_group.backup"], null));
            }
        }
        if (row.Bridge is { } bridge)
        {
            identity.Add(new MeshFact("bridge", strings["mesh.mark.external_bridge"], bridge));
        }
        identity.Add(new MeshFact(
            "latency",
            strings["mesh.column.latency"],
            MeshSubnetsShown.LatencyText(strings, row),
            null,
            row.State == "refused" ? MeshTone.Neutral : MeshText.ToneOf(row.Tone)));
        foreach (var mark in MeshSubnetsShown.MarkTexts(strings, row))
        {
            identity.Add(new MeshFact("mark", mark, null));
        }
        var sections = new List<MeshDetailSection> { new("identity", null, identity) };
        if (row.Path.Count > 0)
        {
            sections.Add(new MeshDetailSection("hops", strings["mesh.detail.hops"], row.Path.Select(name => new MeshFact("hop", name, null)).ToList()));
        }
        if (row.Advertisers.Count > 1)
        {
            sections.Add(new MeshDetailSection(
                "advertisers",
                strings["mesh.column.advertiser"],
                row.Advertisers.Select(advertiser => new MeshFact("advertiser", advertiser.Name, strings[advertiser.InUse ? "mesh.advertiser.in_use" : "mesh.advertiser.standby"])).ToList()));
        }
        if (row.Vms.Count > 0)
        {
            sections.Add(new MeshDetailSection(
                "vms",
                strings["mesh.detail.vms"],
                row.Vms.Select(vm => new MeshFact("vm", vm.Name, vm.Domain ?? vm.Address)).ToList()));
        }
        if (row.Overlaps.Count > 0)
        {
            sections.Add(new MeshDetailSection(
                "overlaps",
                strings["mesh.detail.overlaps"],
                row.Overlaps.Select(overlap => new MeshFact("overlap", overlap, null, null, null, true)).ToList()));
        }
        return new MeshDetailShown(row.Cidr, strings["mesh.detail.subnet"], row.Display, sections);
    }

    /// <summary>How the path to a member was chosen: automatically, by a custom path, or fallen back to the default.</summary>
    public static string PathState(Strings strings, string? state) => state switch
    {
        "custom" or "active" => strings["mesh.path_state.custom"],
        "fallback" => strings["mesh.mark.fallback"],
        "first_hop_only" => strings["mesh.mark.first_hop_only"],
        _ => strings["mesh.path_state.auto"],
    };

    // The members the traffic goes through, in order, each with its region; a hop into another region is the cross-region link.
    private static List<MeshFact> Hops(Strings strings, JsonElement status, JsonElement? member)
    {
        var hops = new List<MeshFact>();
        if (member is not { } element)
        {
            return hops;
        }
        var known = MeshJson.List(status, "members");
        string? before = null;
        foreach (var id in MeshJson.List(element, "path").Where(item => item.ValueKind == JsonValueKind.String).Select(item => item.GetString()!))
        {
            var hop = known.FirstOrDefault(candidate => MeshJson.Text(candidate, "id") == id);
            var name = hop.ValueKind == JsonValueKind.Object ? MeshJson.Text(hop, "name") ?? id : id;
            var code = hop.ValueKind == JsonValueKind.Object ? MeshJson.Text(hop, "region") : null;
            string? note = null;
            if (code is not null)
            {
                var region = MeshText.Region(strings, code);
                note = before is not null && before != code ? strings.Format("mesh.detail.cross_region", region) : region;
                before = code;
            }
            hops.Add(new MeshFact("hop", strings["mesh.detail.via"], note is null ? name : name + " · " + note));
        }
        return hops;
    }
}
