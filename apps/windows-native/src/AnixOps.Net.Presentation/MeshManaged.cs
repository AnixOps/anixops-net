using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One managed network with its native protocol switch, read from <c>view.mesh_managed</c>.</summary>
/// <param name="Confirm">The question asked before turning it off: title, message and the word of the button.</param>
public sealed record MeshManagedNetwork(
    string Id,
    bool Checked,
    bool Available,
    (string Title, string Message, string Accept)? Confirm,
    IReadOnlyList<string> Lines,
    IReadOnlyList<(string Address, string Path)> Peers);

/// <summary>
/// 受管接入 (docs/mesh-ui.md): what the dialog says. The shared layer decides; this only finds the sentences of its keys.
/// </summary>
public sealed record MeshManaged(
    string Status,
    IReadOnlyList<string> Notes,
    string? Control,
    bool CanJoin,
    bool CanLeave,
    bool CanReset,
    IReadOnlyList<MeshManagedNetwork> Networks)
{
    public const string DeviceCommand = "mesh_device";
    public const string NativeCommand = "mesh_native";
    public const string ViewCommand = "view.mesh_managed";
    public const string EnrollCommand = "mesh_device_enroll";
    public const string LeaveCommand = "mesh_device_leave";
    public const string ResetCommand = "mesh_device_reset";
    public const string SwitchCommand = "set_mesh_native";

    public static JsonElement ViewArgs(JsonElement device, JsonElement? native) =>
        JsonSerializer.SerializeToElement(new { device, native });

    /// <summary>The credential is only sent, never kept.</summary>
    public static JsonElement EnrollArgs(string control, string credential) =>
        JsonSerializer.SerializeToElement(new { control = control.Trim(), credential = credential.Trim() });

    public static JsonElement SwitchArgs(string network, bool on) =>
        JsonSerializer.SerializeToElement(new { network, on });

    /// <summary>Null where the entry is not shown.</summary>
    public static MeshManaged? Read(Strings strings, JsonElement view)
    {
        if (view.ValueKind != JsonValueKind.Object || !Flag(view, "visible") || Text(view, "status") is not { } status)
        {
            return null;
        }
        string? Sentence(string? key) => key is null ? null : strings.Find(key);
        var notes = new[] { Text(view, "failure") }
            .Concat(Items(view, "notices").Select(item => item.GetString()))
            .Select(Sentence)
            .OfType<string>()
            .ToList();
        var networks = Items(view, "networks")
            .Select(network => new MeshManagedNetwork(
                Text(network, "id") ?? "",
                Flag(network, "checked"),
                Flag(network, "available"),
                Text(network, "confirm") is { } confirm
                    ? (strings.Format($"mesh.native.confirm.{confirm}.title", Text(network, "id") ?? ""),
                        strings[$"mesh.native.confirm.{confirm}.message"],
                        strings[$"mesh.native.confirm.{confirm}.accept"])
                    : null,
                Items(network, "lines").Select(line => Sentence(line.GetString())).OfType<string>().ToList(),
                Items(network, "peers")
                    .Select(peer => (Text(peer, "address") ?? "", Sentence(Text(peer, "path")) ?? ""))
                    .ToList()))
            .ToList();
        return new MeshManaged(strings[status], notes, Text(view, "control"), Flag(view, "canJoin"), Flag(view, "canLeave"),
            Flag(view, "canReset"), networks);
    }

    /// <summary>The sentence for a refused <c>mesh_device_*</c> or <c>set_mesh_native</c> command.</summary>
    public static string Refusal(Strings strings, string code) =>
        strings.Find("mesh.managed.error." + code) ?? strings["mesh.managed.error.other"];

    private static bool Flag(JsonElement value, string name) =>
        value.TryGetProperty(name, out var member) && member.ValueKind == JsonValueKind.True;

    private static string? Text(JsonElement value, string name) =>
        value.TryGetProperty(name, out var member) && member.ValueKind == JsonValueKind.String ? member.GetString() : null;

    private static IEnumerable<JsonElement> Items(JsonElement value, string name) =>
        value.TryGetProperty(name, out var member) && member.ValueKind == JsonValueKind.Array ? member.EnumerateArray() : [];
}

/// <summary>
/// 受管接入 in the demo mode (<c>--mesh-variant managed-*</c>): what <c>view.mesh_managed</c> answers, taken from the shared
/// samples that are built in. Nothing is asked or sent.
/// </summary>
public static class MeshManagedDemo
{
    // The state a variant shows, as the line of its network; null is the device that has not joined.
    private static readonly Dictionary<string, string?> States = new()
    {
        ["managed-join"] = null,
        ["managed-off"] = "mesh.native.state.not_joined",
        ["managed-pending"] = "mesh.native.state.preparing",
        ["managed-active"] = "mesh.native.state.active",
        ["managed-failed"] = "mesh.native.state.failed",
    };

    private static readonly Lazy<IReadOnlyList<JsonElement>> Samples = new(Load);

    public static IReadOnlyList<string> Variants { get; } = [.. States.Keys];

    /// <summary>Null for any other variant.</summary>
    public static JsonElement? Answer(string? variant)
    {
        if (variant is null || !States.TryGetValue(variant, out var state))
        {
            return null;
        }
        return Samples.Value.First(answer => state is null
            ? answer.GetProperty("phase").ValueEquals("idle")
            : answer.GetProperty("networks").EnumerateArray().Take(1)
                .Any(network => network.GetProperty("lines").EnumerateArray().Any(line => line.ValueEquals(state))));
    }

    private static IReadOnlyList<JsonElement> Load()
    {
        using var stream = typeof(MeshManagedDemo).Assembly.GetManifestResourceStream("mesh_managed.json")
            ?? throw new InvalidDataException("the samples of managed access are not built into this library");
        using var document = JsonDocument.Parse(stream);
        return document.RootElement.EnumerateArray().Select(sample => sample.GetProperty("answer").Clone()).ToList();
    }
}
