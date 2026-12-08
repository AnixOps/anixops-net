using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>
/// Settings, Network, Gateway mode: what the page says, decided here and tested without a window. The core answers
/// <c>gateway_status</c> and takes <c>set_gateway</c>; the gateway is never saved, so it is read every time the window
/// asks and is off after a disconnect. The same as the Linux window's apps/linux-native/src/settings_gateway.rs.
/// </summary>
public sealed record SettingsGateway(
    bool On,
    bool Available,
    string? Reason,
    string? Ended,
    IReadOnlyList<string> LanAddresses,
    string Dns,
    bool ForwardingOn,
    bool FirewallBlocks,
    string? FirewallHint)
{
    public const string Status = "gateway_status";
    public const string Set = "set_gateway";

    /// <summary>What the page shows before the core has answered, or when it has no gateway.</summary>
    public static SettingsGateway Off { get; } = new(false, false, null, null, [], "", false, false, null);

    /// <summary>The arguments of <c>set_gateway</c>.</summary>
    public static JsonElement SetArgs(bool on) => new JsonObject { ["enabled"] = on }.Deserialize<JsonElement>();

    /// <summary>Reads the answer; what is missing is read as off and unavailable.</summary>
    public static SettingsGateway Read(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object)
        {
            return Off;
        }
        bool Flag(string name) => answer.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.True;
        string? Line(string name) => answer.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() : null;
        var addresses = new List<string>();
        if (answer.TryGetProperty("lanAddresses", out var list) && list.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in list.EnumerateArray())
            {
                if (item.ValueKind == JsonValueKind.String && item.GetString() is { } address)
                {
                    addresses.Add(address);
                }
            }
        }
        var hint = Line("firewallHint");
        return new SettingsGateway(
            Flag("on"),
            Flag("available"),
            Line("reason"),
            Line("ended"),
            addresses,
            Line("dns") ?? "",
            Line("forwarding") == "on",
            Line("firewall") == "may_block",
            string.IsNullOrEmpty(hint) ? null : hint);
    }

    /// <summary>The page as it is drawn.</summary>
    public GatewayShown Show(Strings strings)
    {
        var reason = Reason switch
        {
            "not_connected" => strings["gateway.reason.not_connected"],
            "needs_tun" => strings["gateway.reason.needs_tun"],
            "no_privilege" => strings["gateway.reason.no_privilege"],
            _ => "",
        };
        var ended = Ended switch
        {
            "settings_changed" => strings["gateway.ended.settings_changed"],
            _ => "",
        };
        var or = strings.Language == Strings.English ? " or " : "或";
        var router = LanAddresses.Count == 0 ? strings["gateway.router.none"] : string.Join(or, LanAddresses);
        var blocks = On && FirewallBlocks;
        return new GatewayShown(
            On,
            Available || On,
            On ? "" : reason,
            On ? "" : ended,
            On,
            router,
            Dns,
            strings[ForwardingOn ? "gateway.forwarding.on" : "gateway.forwarding.off"],
            blocks ? strings["gateway.firewall"] : "",
            blocks ? FirewallHint ?? "" : "");
    }

    /// <summary>
    /// The words for a refusal of the gateway: a coded one the window knows shows its own words with the core's English
    /// below; any other is shown as the core wrote it.
    /// </summary>
    public static string FailureText(Strings strings, string refusal)
    {
        var at = refusal.IndexOf(": ", StringComparison.Ordinal);
        if (at < 0)
        {
            return refusal;
        }
        var id = refusal[..at] switch
        {
            "error.gateway_not_authorized" => "gateway.failure.not_authorized",
            "error.gateway_failed" => "gateway.failure.failed",
            "error.gateway_no_lan" => "gateway.failure.no_lan",
            "error.gateway_not_connected" => "gateway.reason.not_connected",
            "error.gateway_needs_tun" => "gateway.reason.needs_tun",
            "error.gateway_no_privilege" => "gateway.reason.no_privilege",
            _ => null,
        };
        return id is null ? refusal : strings[id] + "\n" + refusal[(at + 2)..];
    }
}

/// <summary>The gateway group as it is drawn.</summary>
/// <param name="On">The switch is on.</param>
/// <param name="Sensitive">The switch can be used: the gateway can be turned on, or it is on and can be turned off.</param>
/// <param name="Reason">Why it cannot be turned on, or empty.</param>
/// <param name="Ended">Why the core turned the gateway off by itself, or empty; shown only while the switch is off.</param>
/// <param name="Details">The three rows below the switch show while the gateway is on.</param>
/// <param name="Router">What a device enters as its router.</param>
/// <param name="Dns">What a device enters as its DNS server.</param>
/// <param name="Forwarding">Whether IP forwarding is on, in words.</param>
/// <param name="Firewall">The firewall warning, or empty.</param>
/// <param name="Hint">The command that lets the packets through, or empty.</param>
public sealed record GatewayShown(
    bool On,
    bool Sensitive,
    string Reason,
    string Ended,
    bool Details,
    string Router,
    string Dns,
    string Forwarding,
    string Firewall,
    string Hint);
