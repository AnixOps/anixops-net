using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>How the core sends traffic: by the rules, all through the node, or directly.</summary>
public enum RoutingMode
{
    Rule,
    Global,
    Direct,
}

/// <summary>One of the routing modes as the page offers it.</summary>
/// <param name="Mode">The mode the choice stands for.</param>
/// <param name="Name">Its name in the interface language.</param>
public sealed record RoutingChoice(RoutingMode Mode, string Name);

/// <summary>The page's network section as it is drawn: the routing mode and the TUN switch.</summary>
/// <param name="RoutingTitle">The name of the routing choice.</param>
/// <param name="Choices">The three modes, in the order they are offered.</param>
/// <param name="Routing">The mode the core uses, or null while it has not said.</param>
/// <param name="RoutingEnabled">Whether the mode can be changed now.</param>
/// <param name="TunTitle">The name of the TUN switch.</param>
/// <param name="TunOn">Whether TUN mode is on.</param>
/// <param name="TunEnabled">Whether the switch can be turned now.</param>
/// <param name="TunNote">The sentence that says what TUN mode does.</param>
/// <param name="Error">Why the user's last change did not work, in the core's words.</param>
public sealed record NetworkShown(
    string RoutingTitle,
    IReadOnlyList<RoutingChoice> Choices,
    RoutingMode? Routing,
    bool RoutingEnabled,
    string TunTitle,
    bool TunOn,
    bool TunEnabled,
    string TunNote,
    string? Error);

/// <summary>
/// The routing mode and TUN mode as the core holds them (its <c>runtime_snapshot</c>: <c>routingMode</c> and
/// <c>tunModeEnabled</c>), and what the overview page shows of them. The same as the Linux window's
/// apps/linux-native/src/network.rs. What the core accepts is decided by the core: a TUN change while
/// connected reconnects and goes back when the device cannot be made; the refusal comes back, which the page shows.
/// </summary>
/// <param name="Routing">The mode the core uses.</param>
/// <param name="Tun">Whether every application is carried through the TUN adapter (the next connection, or the running one).</param>
public sealed record NetworkMode(RoutingMode Routing, bool Tun)
{
    /// <summary>The core's command that answers with its state. It takes no arguments.</summary>
    public const string Command = "runtime_snapshot";

    /// <summary>The core's command that sets the routing mode: <c>{ "mode": "rule" | "global" | "direct" }</c>.</summary>
    public const string SetRoutingCommand = "set_routing_mode";

    /// <summary>The core's command that turns TUN mode on or off: <c>{ "enabled": true | false }</c>.</summary>
    public const string SetTunCommand = "set_tun_mode";

    /// <summary>The modes in the order they are offered.</summary>
    public static readonly IReadOnlyList<RoutingMode> Modes = [RoutingMode.Rule, RoutingMode.Global, RoutingMode.Direct];

    /// <summary>The name the core uses for a mode.</summary>
    public static string Name(RoutingMode mode) => mode switch
    {
        RoutingMode.Global => "global",
        RoutingMode.Direct => "direct",
        _ => "rule",
    };

    /// <summary>The wording id of a mode's name.</summary>
    public static string WordingId(RoutingMode mode) => "network.routing." + Name(mode);

    /// <summary>The arguments of <see cref="SetRoutingCommand"/>.</summary>
    public static JsonElement RoutingArgs(RoutingMode mode) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["mode"] = Name(mode) });

    /// <summary>The arguments of <see cref="SetTunCommand"/>.</summary>
    public static JsonElement TunArgs(bool enabled) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, bool> { ["enabled"] = enabled });

    /// <summary>Reads the core's answer. A mode it does not name is the rule mode, as it is for the core.</summary>
    public static NetworkMode Read(JsonElement answer)
    {
        var mode = answer.ValueKind == JsonValueKind.Object
            && answer.TryGetProperty("routingMode", out var name)
            && name.ValueKind == JsonValueKind.String
                ? name.GetString()
                : null;
        var tun = answer.ValueKind == JsonValueKind.Object
            && answer.TryGetProperty("tunModeEnabled", out var on)
            && on.ValueKind == JsonValueKind.True;
        return new NetworkMode(
            mode switch
            {
                "global" => RoutingMode.Global,
                "direct" => RoutingMode.Direct,
                _ => RoutingMode.Rule,
            },
            tun);
    }

    /// <summary>
    /// The section for what is known now. <paramref name="network"/> is null while the core does not say.
    /// <paramref name="busy"/> is whether a change of this section or the connect button is still out.
    /// </summary>
    public static NetworkShown Show(Strings strings, bool coreAnswers, NetworkMode? network, bool busy, string? failure)
    {
        var ready = coreAnswers && network is not null && !busy;
        return new NetworkShown(
            strings["network.routing"],
            Modes.Select(mode => new RoutingChoice(mode, strings[WordingId(mode)])).ToList(),
            network?.Routing,
            ready,
            strings["network.tun"],
            network?.Tun ?? false,
            ready,
            strings["network.tun.note"],
            failure is null ? null : FailureText(strings, failure));
    }

    /// <summary>
    /// The words for a refusal of a network change. A coded refusal the window knows (<c>error.tun_on_failed: English</c>)
    /// shows its own words with the core's English below as detail; any other refusal is shown as the core wrote it.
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
            "error.tun_on_failed" => "network.failure.tun_on_failed",
            "error.tun_off_failed" => "network.failure.tun_off_failed",
            "error.tun_switch_lost" => "network.failure.tun_switch_lost",
            _ => null,
        };
        return id is null ? refusal : strings[id] + "\n" + refusal[(at + 2)..];
    }
}
