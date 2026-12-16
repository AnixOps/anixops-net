using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>
/// What the address and range fields of 添加网络 and 编辑网络 say, as the shared layer judges them (<c>view.address_plan</c>).
/// A blank address is the automatic one (1.4.0); the range belongs to it alone. Nothing about what is valid is decided here.
/// </summary>
/// <param name="Mode">`auto` (the address is blank) or `fixed`.</param>
/// <param name="Address">The address to write as <c>node.address</c>; null when automatic or when there is a problem.</param>
/// <param name="Range">The range to write as <c>node.auto_network</c>; null when there is none or a problem.</param>
/// <param name="Problem">null, `address_missing`, `address`, `range`, `range_with_address` or `auto_needs_standard`.</param>
/// <param name="HintId">The sentence under the address field: the shared layer's, which follows whether the kernel takes a blank address.</param>
/// <param name="AutoAddress">Whether the kernel takes a blank address (the range field has a use only then). Not assumed: a service that does not say takes none.</param>
public sealed record MeshAddressPlan(string Mode, string? Address, string? Range, string? Problem, string HintId = MeshAddressPlan.DefaultHint, bool AutoAddress = false)
{
    /// <summary>The sentence of a service that names none: the required one.</summary>
    public const string DefaultHint = "mesh.add.address_hint_required";

    /// <summary>Reads the answer; one that is not an object means a service that does not know the question.</summary>
    public static MeshAddressPlan Read(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object || MeshJson.Text(answer, "mode") is not { } mode)
        {
            throw new JsonException();
        }
        return new MeshAddressPlan(
            mode,
            MeshJson.Text(answer, "address"),
            MeshJson.Text(answer, "range"),
            MeshJson.Text(answer, "problem"),
            MeshJson.Text(answer, "hintId") ?? DefaultHint,
            answer.TryGetProperty("autoAddress", out var auto) && auto.ValueKind == JsonValueKind.True);
    }

    /// <summary>The form problem a plan's code stands for; an unknown code is an address problem.</summary>
    public MeshFormProblem? FormProblem => Problem switch
    {
        null => null,
        "address_missing" => MeshFormProblem.AddressMissing,
        "range" => MeshFormProblem.Range,
        "range_with_address" => MeshFormProblem.RangeWithAddress,
        "auto_needs_standard" => MeshFormProblem.AutoNeedsStandard,
        _ => MeshFormProblem.Address,
    };
}

/// <summary>
/// 「正在取得虚拟地址」 and why (<c>view.address_acquiring</c>): the title, the sentence of the reason and the button, when the
/// user has to act (the range of the automatic address is missing).
/// </summary>
/// <param name="Id">The title's sentence (<c>mesh.joining.assigning_address</c>).</param>
/// <param name="ReasonId">The reason's sentence (<c>mesh.acquire.…</c>), or null when the reason is missing or unknown.</param>
/// <param name="Action">`network_settings` when the range has to be set, else null.</param>
public sealed record MeshAcquiring(string Id, string? ReasonId, string? Action)
{
    /// <summary>The shared question; the arguments are those of <see cref="MeshEntry.Args"/>.</summary>
    public const string Command = "view.address_acquiring";

    /// <summary>The page's own action name for the button that opens the editor of the network.</summary>
    public const string RangeAction = "range";

    /// <summary>Reads the answer: null while the device has an address (or the snapshot says nothing).</summary>
    public static MeshAcquiring? Read(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Object && MeshJson.Text(answer, "id") is { } id
            ? new MeshAcquiring(id, MeshJson.Text(answer, "reasonId"), MeshJson.Text(answer, "action"))
            : null;

    /// <summary>The banner: the title, the reason under it and, for a missing range, the button 「网络设置」.</summary>
    public MeshNoticeShown Shown(Strings strings) => new(
        "mesh.acquiring",
        ReasonId is { } reason ? strings[Id] + "\n" + strings[reason] : strings[Id],
        null,
        Action == "network_settings" ? RangeAction : null,
        Action == "network_settings" ? strings["mesh.action.network_settings"] : null);
}
