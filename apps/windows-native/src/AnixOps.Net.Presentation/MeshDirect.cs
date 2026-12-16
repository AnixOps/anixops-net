using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>
/// How this device reaches a member, as the shared layer judges it (<c>view.mesh_direct</c>, docs/mesh-ui.md
/// 「共用层判定」). The window reads <c>members[].direct</c> and <c>self.nat</c> of the snapshot in no way of its own: it
/// sends them to the core and picks the sentence named by the answer.
/// </summary>
/// <param name="State">The state's name, which is the sentence's key (<c>mesh.direct.&lt;State&gt;</c>), or null when the
/// pane shows no direct line.</param>
/// <param name="Failures">The failures in a row; only given for <c>backoff</c>.</param>
/// <param name="Reason">The reason's name (<c>mesh.direct.reason.&lt;Reason&gt;</c>), or null.</param>
/// <param name="Nat">The NAT type's name (<c>mesh.nat.&lt;Nat&gt;</c>), or null.</param>
public sealed record MeshDirect(string? State, long? Failures, string? Reason, string? Nat)
{
    /// <summary>The shared question.</summary>
    public const string Command = "view.mesh_direct";

    /// <summary>The arguments of <see cref="Command"/>: a member of the snapshot, the snapshot, or both.</summary>
    public static JsonElement Args(JsonElement? member, JsonElement? status)
    {
        var args = new Dictionary<string, JsonElement>();
        if (member is { } one)
        {
            args["member"] = one;
        }
        if (status is { } whole)
        {
            args["status"] = whole;
        }
        return JsonSerializer.SerializeToElement(args);
    }

    /// <summary>The members of a snapshot worth asking about: those the kernel gives a <c>direct</c> for, by id. An older
    /// kernel gives none, so nothing is asked.</summary>
    public static IReadOnlyList<(string Id, JsonElement Member)> Askable(JsonElement status) =>
        MeshJson.List(status, "members")
            .Where(member => MeshJson.Member(member, "direct") is not null && MeshJson.Text(member, "id") is not null)
            .Select(member => (MeshJson.Text(member, "id")!, member))
            .ToList();

    /// <summary>Reads the answer.</summary>
    public static MeshDirect Read(JsonElement answer)
    {
        var direct = MeshJson.Member(answer, "direct");
        return new MeshDirect(
            direct is { } found ? MeshJson.Text(found, "state") : null,
            direct is { } counted ? MeshJson.Int(counted, "failures") : null,
            direct is { } why ? MeshJson.Text(why, "reason") : null,
            MeshJson.Text(answer, "nat"));
    }

    /// <summary>The state in words, or null when the answer has none or this version has no sentence for it.</summary>
    public string? StateText(Strings strings)
    {
        if (State is not { } state || strings.Find("mesh.direct." + state) is null)
        {
            return null;
        }
        return State == "backoff" && Failures is { } failures ? strings.Format("mesh.direct.backoff", failures) : strings["mesh.direct." + state];
    }

    /// <summary>The reason in words, or null when the answer has none or this version has no sentence for it.</summary>
    public string? ReasonText(Strings strings) =>
        Reason is { } reason && strings.Find("mesh.direct.reason." + reason) is { } text ? text : null;

    /// <summary>The NAT type in words, or null when the answer has none or this version has no sentence for it.</summary>
    public string? NatText(Strings strings) => Nat is { } nat ? strings.Find("mesh.nat." + nat) : null;

    /// <summary>The lines of a member's pane: the state, then the reason when there is one. Empty when the answer says
    /// nothing, so that an older kernel shows nothing.</summary>
    public IReadOnlyList<MeshFact> Facts(Strings strings)
    {
        var facts = new List<MeshFact>();
        if (StateText(strings) is not { } state)
        {
            return facts;
        }
        facts.Add(new MeshFact("direct", strings["mesh.direct"], state));
        if (ReasonText(strings) is { } reason)
        {
            facts.Add(new MeshFact("direct_reason", strings["mesh.direct.reason"], reason));
        }
        return facts;
    }
}
