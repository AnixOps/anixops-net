using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>
/// The commands that change the mesh, as the core takes them: the engine's commands go inside <c>runtime_control</c>
/// (<c>{ "request": { "cmd": … } }</c>, the way <c>mesh_status</c> goes), and saving and removing a network are the core's own
/// commands, since the core holds the secret. Only the arguments are made here; the page sends them (and sends nothing in demo
/// mode).
/// </summary>
public static class MeshControl
{
    /// <summary>The most characters the reason of a region change request has.</summary>
    public const int MaxReason = 500;

    /// <summary>The core's command that saves a network with its secret and joins it.</summary>
    public const string SaveCommand = "save_mesh_network";

    public const string FormCommand = "mesh_network_form";
    public const string EditCommand = "edit_mesh_network";

    public const string ReviewCommand = "view.mesh_form";

    /// <summary>The shared question about the address and range fields (<c>view.address_plan</c>).</summary>
    public const string PlanCommand = "view.address_plan";

    public static JsonElement Review(MeshNetworkForm? initial, MeshNetworkForm form)
    {
        // A missing range reads as a blank one, so only a written range is sent.
        static Dictionary<string, object?>? Fields(MeshNetworkForm? value)
        {
            if (value is null)
            {
                return null;
            }
            var fields = new Dictionary<string, object?>
            {
                ["peers"] = value.Peers, ["address"] = value.Address, ["standard"] = value.Standard, ["listen"] = value.Listen,
            };
            if (value.Range.Trim().Length != 0)
            {
                fields["range"] = value.Range;
            }
            return fields;
        }
        return JsonSerializer.SerializeToElement(new
        {
            initial = Fields(initial), current = Fields(form), secretEntered = form.Secret.Length != 0,
        });
    }

    /// <summary>The arguments of <see cref="PlanCommand"/>: the two fields, and the encryption mode once it is chosen.</summary>
    public static JsonElement Plan(MeshNetworkForm form)
    {
        var args = new JsonObject { ["address"] = form.Address.Trim(), ["range"] = form.Range.Trim() };
        if (form.Standard is { } standard)
        {
            args["standard"] = standard;
        }
        return Element(args);
    }

    public static JsonElement Edit(string network, MeshNetworkForm form)
    {
        var args = new JsonObject { ["network"] = network };
        if (form.Review is { } review)
        {
            foreach (var field in review.Fields.EnumerateArray())
            {
                var key = field.GetString()!;
                args[key] = key switch
                {
                    "peers" => form.Peers,
                    "address" => form.Address,
                    "range" => form.Range,
                    "standard" => form.Standard,
                    "listen" => review.Listen,
                    "secret" => form.Secret,
                    _ => throw new JsonException(),
                };
            }
        }
        // The address and the range are one plan: the service reads the one that is not sent from the saved file, which may still
        // hold the old range of an address that is fixed now.
        if (args.ContainsKey("address") || args.ContainsKey("range"))
        {
            args["address"] = form.Address;
            args["range"] = form.Range;
        }
        return Element(args);
    }

    /// <summary>The core's command that removes a saved network and its secret.</summary>
    public const string RemoveCommand = "remove_mesh_network";

    /// <summary>The core's command that lists the saved networks (without secrets).</summary>
    public const string NetworksCommand = "mesh_networks";

    /// <summary>The reason typed with a request: trimmed, at most <see cref="MaxReason"/> characters, none when empty.</summary>
    public static string? Reason(string text)
    {
        var trimmed = text.Trim();
        if (trimmed.Length == 0)
        {
            return null;
        }
        if (trimmed.Length <= MaxReason)
        {
            return trimmed;
        }
        // Not through the middle of a surrogate pair.
        var end = char.IsHighSurrogate(trimmed[MaxReason - 1]) ? MaxReason - 1 : MaxReason;
        return trimmed[..end];
    }

    private static JsonElement Engine(string command, params (string Name, object? Value)[] arguments)
    {
        var request = new Dictionary<string, object?> { ["cmd"] = command };
        foreach (var (name, value) in arguments)
        {
            if (value is not null)
            {
                request[name] = value;
            }
        }
        return JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["request"] = request });
    }

    /// <summary>Asks for a move to another region; the administrator decides.</summary>
    public static JsonElement RequestRegion(string network, string region, string? reason) =>
        Engine("mesh_request_region", ("network", network), ("region", region), ("reason", reason));

    /// <summary>Withdraws a pending or refused request.</summary>
    public static JsonElement WithdrawRegionRequest(string network) =>
        Engine("mesh_withdraw_region_request", ("network", network));

    /// <summary>Relaying for other members on or off.</summary>
    public static JsonElement SetRelay(string network, bool enabled) =>
        Engine("mesh_set_relay", ("network", network), ("enabled", enabled));

    /// <summary>The setting 「作为双向途经点」, the whole of it (<see cref="MeshBidirectional.SettingFor"/>).</summary>
    public static JsonElement SetBidirectionalWaypoint(string network, JsonElement setting) =>
        Engine("mesh_set_bidirectional_waypoint", ("network", network), ("bidirectional_waypoint", setting));

    /// <summary>Host mode on or off.</summary>
    public static JsonElement SetHostMode(string network, bool enabled) =>
        Engine("mesh_set_host_mode", ("network", network), ("enabled", enabled));

    /// <summary>Advertises a local range to the network.</summary>
    public static JsonElement Advertise(string network, string cidr) =>
        Engine("mesh_advertise", ("network", network), ("cidr", cidr));

    /// <summary>Stops advertising a range.</summary>
    public static JsonElement Withdraw(string network, string cidr) =>
        Engine("mesh_withdraw", ("network", network), ("cidr", cidr));

    /// <summary>Internal domain names of one network: whether they resolve, and the suffix. Naming the network makes the core keep the choice in that network's saved configuration.</summary>
    public static JsonElement SetDns(string network, bool enabled, string suffix) =>
        Engine("mesh_set_dns", ("network", network), ("enabled", enabled), ("suffix", suffix));

    /// <summary>The default routing: `latency` or `hops`.</summary>
    public static JsonElement SetPolicy(string network, string policy) =>
        Engine("mesh_set_policy", ("network", network), ("policy", policy));

    /// <summary>The custom paths, the whole list (<see cref="MeshPathEditing.Routing"/>).</summary>
    public static JsonElement SetPaths(string network, IReadOnlyList<JsonElement> paths) =>
        Engine("mesh_set_paths", ("network", network), ("paths", paths));

    /// <summary>The arguments of <see cref="SaveCommand"/>.</summary>
    public static JsonElement Save(JsonElement config) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["config"] = config });

    /// <summary>The arguments of <see cref="RemoveCommand"/>.</summary>
    public static JsonElement Remove(string network) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["network"] = network });

    /// <summary>The names of the saved networks in the answer of <see cref="NetworksCommand"/>.</summary>
    public static IReadOnlyList<string> SavedNames(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Array
            ? answer.EnumerateArray().Select(entry => MeshJson.Text(entry, "name")).Where(name => name is not null).Select(name => name!).ToList()
            : new List<string>();

    /// <summary>A node of JSON as an element, for arguments that are built by hand.</summary>
    public static JsonElement Element(JsonNode node) => JsonSerializer.SerializeToElement(node);
}
