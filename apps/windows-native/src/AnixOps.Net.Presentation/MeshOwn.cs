using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>A region change request as the shared layer reports it (<c>view.mesh_region</c>, <c>request</c>).</summary>
/// <param name="Region">The region asked for (a code).</param>
/// <param name="State">`pending` or `rejected`.</param>
/// <param name="RejectReason">What the administrator wrote when it was refused, or null.</param>
public sealed record MeshRegionChange(string Region, string State, string? RejectReason);

/// <summary>The move the core has found worth asking for (<c>view.mesh_region</c>, <c>suggestion</c>).</summary>
/// <param name="Region">The region that is closer (a code).</param>
public sealed record MeshRegionSuggestion(string Region);

/// <summary>A region a change can be asked for, with the median latency of the link to it where one was measured.</summary>
public sealed record MeshRegionTarget(string Code, long? LatencyMs);

/// <summary>
/// The region of this device (<c>view.mesh_region</c>): the request that is waiting or was refused, the suggestion, the
/// targets, and whether a request can be made or withdrawn. What the answer does not have is not worked out here.
/// The <c>Can…</c> flags after them are true only when the engine lists the command behind them in
/// <c>capabilities.mesh_commands</c>; without the list (kernel 0.4) the paths are read-only and the relay, host mode and
/// advertise controls are left out.
/// </summary>
public sealed record MeshRegion(
    string? Code,
    MeshRegionChange? Request,
    MeshRegionSuggestion? Suggestion,
    IReadOnlyList<MeshRegionTarget> Targets,
    bool CanRequest,
    bool CanWithdraw,
    bool CanEditPaths = false,
    bool CanSetRelay = false,
    bool CanSetHostMode = false,
    bool CanAdvertise = false,
    bool CanSetPolicy = false)
{
    /// <summary>The shared question for a status and its live capability reply.</summary>
    public const string Command = "view.mesh_region";

    /// <summary>The platform this window names: the shared layer offers the relay switch only to a desktop's full node.</summary>
    public const string Platform = "desktop";

    public static JsonElement Args(JsonElement status, JsonElement? capabilities) =>
        JsonSerializer.SerializeToElement(new { status, capabilities, platform = Platform });

    /// <summary>Reads the answer.</summary>
    public static MeshRegion Read(JsonElement answer)
    {
        MeshRegionChange? request = MeshJson.Member(answer, "request") is { ValueKind: JsonValueKind.Object } change
            ? new MeshRegionChange(MeshJson.Text(change, "region") ?? "", MeshJson.Text(change, "state") ?? "", MeshJson.Text(change, "rejectReason"))
            : null;
        MeshRegionSuggestion? suggestion = MeshJson.Member(answer, "suggestion") is { ValueKind: JsonValueKind.Object } found
            ? new MeshRegionSuggestion(MeshJson.Text(found, "region") ?? "")
            : null;
        var targets = MeshJson.List(answer, "targets")
            .Select(target => new MeshRegionTarget(MeshJson.Text(target, "code") ?? "", MeshJson.Int(target, "latencyMs")))
            .Where(target => target.Code.Length > 0)
            .ToList();
        return new MeshRegion(
            MeshJson.Text(answer, "code"),
            request,
            suggestion,
            targets,
            MeshJson.Member(answer, "canRequest") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(answer, "canWithdraw") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(answer, "canEditPaths") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(answer, "canSetRelay") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(answer, "canSetHostMode") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(answer, "canAdvertise") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(answer, "canSetPolicy") is { ValueKind: JsonValueKind.True });
    }
}

/// <summary>A local network found on this device that could be advertised.</summary>
public sealed record MeshSuggestedSubnet(string Cidr, string? Interface, bool Public);

/// <summary>A port this device listens on.</summary>
public sealed record MeshListen(string Transport, long Port);

/// <summary>The links between the borders of the regions, for a device that is a border member.</summary>
public sealed record MeshBackbone(string State, long? LinksUp, long? LinksTotal);

/// <summary>
/// What the status snapshot says of this device beyond the name, address and region (<c>self</c>): the roles, the
/// subnets it advertises and the ones it could, and how it runs. A field the snapshot does not have is null and its part
/// of the page is not drawn.
/// </summary>
public sealed record MeshOwn(
    string? Name,
    string? Domain,
    string? Address,
    string? Region,
    string? RegionState,
    string? RegionBorder,
    bool? Relay,
    bool? HostMode,
    IReadOnlyList<string>? Advertised,
    IReadOnlyList<MeshSuggestedSubnet>? Suggested,
    IReadOnlyList<MeshListen> Listen,
    string? IpForwarding,
    MeshBackbone? Backbone)
{
    /// <summary>Reads <c>self</c> of a snapshot, or null when it has none.</summary>
    public static MeshOwn? Read(JsonElement status)
    {
        if (MeshJson.Member(status, "self") is not { ValueKind: JsonValueKind.Object } own)
        {
            return null;
        }
        // The kernel may give an advertised entry as a string or as { cidr }.
        IReadOnlyList<string>? advertised = MeshJson.Member(own, "advertised") is { ValueKind: JsonValueKind.Array } list
            ? list.EnumerateArray()
                .Select(entry => entry.ValueKind == JsonValueKind.String ? entry.GetString() : MeshJson.Text(entry, "cidr"))
                .Where(cidr => !string.IsNullOrEmpty(cidr))
                .Select(cidr => cidr!)
                .ToList()
            : null;
        IReadOnlyList<MeshSuggestedSubnet>? suggested = MeshJson.Member(own, "suggestedSubnets") is { ValueKind: JsonValueKind.Array }
            ? MeshJson.List(own, "suggestedSubnets")
                .Where(entry => MeshJson.Text(entry, "cidr") is not null)
                .Select(entry => new MeshSuggestedSubnet(
                    MeshJson.Text(entry, "cidr")!,
                    MeshJson.Text(entry, "interface"),
                    MeshJson.Member(entry, "public") is { ValueKind: JsonValueKind.True }))
                .ToList()
            : null;
        var listen = MeshJson.List(own, "listen")
            .Where(entry => MeshJson.Text(entry, "transport") is not null && MeshJson.Int(entry, "port") is not null)
            .Select(entry => new MeshListen(MeshJson.Text(entry, "transport")!, MeshJson.Int(entry, "port")!.Value))
            .ToList();
        MeshBackbone? backbone = MeshJson.Member(own, "backbone") is { ValueKind: JsonValueKind.Object } found
            ? new MeshBackbone(MeshJson.Text(found, "state") ?? "", MeshJson.Int(found, "linksUp"), MeshJson.Int(found, "linksTotal"))
            : null;
        var basis = MeshJson.Member(own, "regionBasis");
        return new MeshOwn(
            MeshJson.Text(own, "name"),
            MeshJson.Text(own, "domain"),
            MeshJson.Text(own, "address"),
            MeshJson.Text(own, "region"),
            MeshJson.Text(own, "regionState"),
            basis is { } border ? MeshJson.Text(border, "border") : null,
            MeshJson.Member(own, "relay") is { ValueKind: JsonValueKind.True or JsonValueKind.False } relay ? relay.ValueKind == JsonValueKind.True : null,
            MeshJson.Member(own, "hostMode") is { ValueKind: JsonValueKind.True or JsonValueKind.False } host ? host.ValueKind == JsonValueKind.True : null,
            advertised,
            suggested,
            listen,
            MeshJson.Text(own, "ipForwarding"),
            backbone);
    }
}

/// <summary>A line of a key and a value in the page of this device.</summary>
/// <param name="Key">Names the line for the page (`name`, `domain`, `address`, `listen`, `nat`, `forwarding`, `backbone`).</param>
/// <param name="Label">What it is.</param>
/// <param name="Value">What it says.</param>
/// <param name="Mono">The value is an address or a domain: the address font.</param>
/// <param name="Copy">The name of the copy button, or null when the value is not copied.</param>
public sealed record MeshOwnLine(string Key, string Label, string Value, bool Mono, string? Copy);

/// <summary>What stands under the region row: the pending request, the refused one, or the suggested move.</summary>
/// <param name="Tone">The dot in front: information while waiting, a warning when refused.</param>
/// <param name="Text">The sentence.</param>
/// <param name="Reason">"Reason: …" on a line of its own, or null.</param>
public sealed record MeshRegionStatus(MeshTone Tone, string Text, string? Reason);

/// <summary>The region part of the page of this device.</summary>
/// <param name="Current">"Europe · Lowest latency to fra-border".</param>
/// <param name="Status">The request or the suggestion, or null.</param>
/// <param name="CanRequest">The button that asks for a change shows.</param>
/// <param name="CanWithdraw">The button that withdraws the request shows.</param>
/// <param name="Preselected">The region the request panel opens on (the suggested one, else the one asked for before), or null.</param>
public sealed record MeshRegionShown(string Current, MeshRegionStatus? Status, bool CanRequest, bool CanWithdraw, string? Preselected);

/// <summary>A subnet this device advertises, or one it could.</summary>
/// <param name="Cidr">The range.</param>
/// <param name="Hint">"Suggested · en0" or the note that a public range cannot be advertised; null for one that is advertised.</param>
/// <param name="Action">`withdraw` for an advertised range, `advertise` for a suggestion that can be, null for one that cannot.</param>
public sealed record MeshAdvertisedShown(string Cidr, string? Hint, string? Action);

/// <summary>The roles part: a switch for each role the snapshot has.</summary>
public sealed record MeshRolesShown(bool? Relay, bool? HostMode);

/// <summary>
/// The page of this device as it is drawn: identity, region, roles, advertised subnets and how it runs. A part the
/// snapshot has no field for is null.
/// </summary>
/// <param name="Identity">Name, internal domain name and virtual address, in that order, each only when there is one.</param>
/// <param name="Region">The region, or null without one.</param>
/// <param name="Roles">The roles, or null when the snapshot has neither.</param>
/// <param name="Advertising">The advertised ranges, then the suggestions; null when the snapshot has neither field.</param>
/// <param name="AdvertisingEmpty">"No advertised subnets" while the list is empty, else null.</param>
/// <param name="Running">The listening ports, the NAT type, the system's IP forwarding and the backbone.</param>
/// <param name="Waypoint">The setting 「作为双向途经点」, or null where it is not offered.</param>
public sealed record MeshOwnShown(
    IReadOnlyList<MeshOwnLine> Identity,
    MeshRegionShown? Region,
    MeshRolesShown? Roles,
    IReadOnlyList<MeshAdvertisedShown>? Advertising,
    string? AdvertisingEmpty,
    IReadOnlyList<MeshOwnLine> Running,
    MeshWaypointShown? Waypoint = null)
{
    /// <summary>The request a region change is asked in: how long the reason may be.</summary>
    public const int MaxReason = MeshControl.MaxReason;

    /// <summary>Works out the page of this device; null while the snapshot has no <c>self</c>.</summary>
    /// <param name="strings">The interface language's wording.</param>
    /// <param name="own">This device in the snapshot.</param>
    /// <param name="region">The shared layer's answer about its region, or null when it was not asked.</param>
    /// <param name="ownDomain">The domain the member list knows when the snapshot does not say it.</param>
    /// <param name="direct">The shared layer's answer for this device (<c>view.mesh_direct</c>): its NAT type; null when it was not asked.</param>
    public static MeshOwnShown? From(Strings strings, MeshOwn? own, MeshRegion? region, string? ownDomain, MeshDirect? direct = null)
    {
        if (own is null)
        {
            return null;
        }
        var identity = new List<MeshOwnLine>();
        if (own.Name is { } name)
        {
            identity.Add(new MeshOwnLine("name", strings["mesh.name"], name, false, null));
        }
        if ((own.Domain ?? ownDomain) is { } domain)
        {
            identity.Add(new MeshOwnLine("domain", strings["mesh.domain"], domain, true, strings["mesh.domain.copy"]));
        }
        if (own.Address is { } address)
        {
            identity.Add(new MeshOwnLine("address", strings["mesh.address"], address, true, strings["mesh.address.copy"]));
        }

        MeshRegionShown? regionShown = null;
        if (own.Region is { } code)
        {
            var request = region?.Request;
            MeshRegionStatus? status = null;
            if (request is { State: "pending" })
            {
                status = new MeshRegionStatus(MeshTone.Info, strings.Format("mesh.region.pending_request", MeshText.Region(strings, request.Region)), null);
            }
            else if (request is { State: "rejected" })
            {
                status = new MeshRegionStatus(
                    MeshTone.Warning,
                    strings["mesh.notice.region_rejected"],
                    request.RejectReason is { } reason ? strings.Format("mesh.region.reason", reason) : null);
            }
            else if (region?.Suggestion is { } suggestion)
            {
                status = new MeshRegionStatus(MeshTone.Info, strings.Format("mesh.notice.region_suggestion", MeshText.Region(strings, suggestion.Region)), null);
            }
            regionShown = new MeshRegionShown(
                MeshText.RegionLine(strings, code, own.RegionState, own.RegionBorder),
                status,
                region is { CanRequest: true } && request is not { State: "pending" },
                region is { CanWithdraw: true } && request is { State: "pending" },
                region?.Suggestion?.Region ?? request?.Region);
        }

        // A switch is drawn only when the engine runs its command.
        var relaySwitch = region is { CanSetRelay: true } ? own.Relay : null;
        var hostSwitch = region is { CanSetHostMode: true } ? own.HostMode : null;
        MeshRolesShown? roles = relaySwitch is not null || hostSwitch is not null ? new MeshRolesShown(relaySwitch, hostSwitch) : null;
        var canAdvertise = region is { CanAdvertise: true };

        IReadOnlyList<MeshAdvertisedShown>? advertising = null;
        string? empty = null;
        if (own.Advertised is not null || own.Suggested is not null)
        {
            var advertised = own.Advertised ?? new List<string>();
            var rows = advertised.Select(cidr => new MeshAdvertisedShown(cidr, null, canAdvertise ? "withdraw" : null)).ToList();
            // Suggestions are there to be advertised: without the command they are left out.
            foreach (var found in (own.Suggested ?? new List<MeshSuggestedSubnet>()).Where(item => canAdvertise && !advertised.Contains(item.Cidr)))
            {
                var hint = found.Public
                    ? strings["mesh.advertise.public"]
                    : found.Interface is { } name2 ? strings.Format("mesh.advertise.suggested", name2) : strings["mesh.advertise.suggested_plain"];
                // A public range cannot be advertised: it has a note and no button.
                rows.Add(new MeshAdvertisedShown(found.Cidr, hint, found.Public ? null : "advertise"));
            }
            advertising = rows;
            empty = rows.Count == 0 ? strings["mesh.advertise.none"] : null;
        }

        var running = new List<MeshOwnLine>();
        if (own.Listen.Count > 0)
        {
            var ports = string.Join(" · ", own.Listen.Select(listen => listen.Transport.ToUpperInvariant() + " " + listen.Port.ToString(CultureInfo.InvariantCulture)));
            running.Add(new MeshOwnLine("listen", strings["mesh.running.listen"], ports, true, null));
        }
        if (direct?.NatText(strings) is { } nat)
        {
            running.Add(new MeshOwnLine("nat", strings["mesh.nat"], nat, false, null));
        }
        if (MeshText.IpForwarding(strings, own.IpForwarding) is { } forwarding)
        {
            running.Add(new MeshOwnLine("forwarding", strings["mesh.running.forwarding"], forwarding, false, null));
        }
        if (own.Backbone is { } backbone)
        {
            running.Add(new MeshOwnLine("backbone", strings["mesh.running.backbone"], MeshText.Backbone(strings, backbone), false, null));
        }
        return new MeshOwnShown(identity, regionShown, roles, advertising, empty, running);
    }
}
