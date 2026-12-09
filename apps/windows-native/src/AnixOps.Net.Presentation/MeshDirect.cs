using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>
/// What the status snapshot says of this device's attempt to reach a member directly (<c>members[].direct</c>, 内核 0.5
/// 之后): the state, why it stands there, the failures in a row and how a direct link was made.
/// </summary>
/// <param name="State"><c>connected</c>, <c>trying</c>, <c>backoff</c>, <c>disabled</c> or <c>not_attempted</c>.</param>
/// <param name="Reason">Why, or null.</param>
/// <param name="Failures">The failures in a row; 0 when the snapshot gives none.</param>
/// <param name="Method"><c>listener</c> or <c>punch</c> once connected, or null.</param>
public sealed record MeshDirect(string State, string? Reason, long Failures, string? Method)
{
    // The reasons that have a sentence. Any other one (all_candidates_failed, rpc_failed, connection_ended) says
    // nothing a person can act on, so the row is left out.
    private static readonly string[] KnownReasons =
        ["peer_disable_p2p", "symmetric_nat", "punch_failed", "no_candidates", "nat_unknown", "on_demand_idle"];

    /// <summary>Reads the <c>direct</c> object of a member; null when the member has none (an older kernel, or a member
    /// not recorded yet) or it has no state.</summary>
    public static MeshDirect? Read(JsonElement member)
    {
        if (MeshJson.Member(member, "direct") is not { ValueKind: JsonValueKind.Object } direct || MeshJson.Text(direct, "state") is not { } state)
        {
            return null;
        }
        return new MeshDirect(state, MeshJson.Text(direct, "reason"), Math.Max(0, MeshJson.Int(direct, "failures") ?? 0), MeshJson.Text(direct, "method"));
    }

    /// <summary>The state in words, or null for a state this version does not know.</summary>
    public static string? StateText(Strings strings, MeshDirect direct) => direct.State switch
    {
        "connected" => direct.Method switch
        {
            "listener" => strings["mesh.direct.connected_listener"],
            "punch" => strings["mesh.direct.connected_punch"],
            _ => strings["mesh.direct.connected"],
        },
        "trying" => strings["mesh.direct.trying"],
        "backoff" => direct.Failures > 0 ? strings.Format("mesh.direct.backoff", direct.Failures) : strings["mesh.direct.backoff_wait"],
        "disabled" => strings["mesh.direct.disabled"],
        "not_attempted" => strings["mesh.direct.not_attempted"],
        _ => null,
    };

    /// <summary>The reason in words, or null when there is none to show: a state that is not waiting or refused, or a
    /// reason without a sentence.</summary>
    public static string? ReasonText(Strings strings, MeshDirect direct) =>
        direct.State is "backoff" or "disabled" or "not_attempted" && direct.Reason is { } reason && Array.IndexOf(KnownReasons, reason) >= 0
            ? strings["mesh.direct.reason." + reason]
            : null;

    /// <summary>The lines of a member's pane: the state, then the reason when there is one. Empty when the snapshot has
    /// no <c>direct</c> for the member, so that an older kernel shows nothing.</summary>
    public static IReadOnlyList<MeshFact> Facts(Strings strings, JsonElement member)
    {
        var facts = new List<MeshFact>();
        if (Read(member) is not { } direct || StateText(strings, direct) is not { } state)
        {
            return facts;
        }
        facts.Add(new MeshFact("direct", strings["mesh.direct"], state));
        if (ReasonText(strings, direct) is { } reason)
        {
            facts.Add(new MeshFact("direct_reason", strings["mesh.direct.reason"], reason));
        }
        return facts;
    }

    /// <summary>This device's NAT type in words (<c>self.nat.type</c>), or null for none or an unknown one.</summary>
    public static string? NatText(Strings strings, string? type) => type switch
    {
        "open" or "cone" or "symmetric" or "unknown" => strings["mesh.nat." + type],
        _ => null,
    };
}
