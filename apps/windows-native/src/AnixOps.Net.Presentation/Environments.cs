using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>One entry of a test environment: the redirect, and what a connection test of it would use.</summary>
/// <param name="Udp">The entry takes UDP only, which cannot be tested.</param>
/// <param name="ProbeHost">Null when the entry cannot be tested.</param>
public sealed record EnvEntry(ExtRedirect Redirect, bool Udp, string? ProbeHost, int ProbePort);

/// <summary>A named set of redirects.</summary>
public sealed record EnvEnvironment(string Id, string Name, bool Direct, IReadOnlyList<EnvEntry> Entries);

/// <summary>The saved environments and the id of the one in use.</summary>
public sealed record EnvList(IReadOnlyList<EnvEnvironment> List, string? Active)
{
    public static EnvList Nothing { get; } = new([], null);

    public EnvEnvironment? ActiveEnvironment => List.FirstOrDefault(one => one.Id == Active);
}

/// <summary>What one entry did since the engine started.</summary>
public sealed record EnvEntryStatus(string Id, long Hits, long Failures, string? LastError, long? LastAtMs);

/// <summary><paramref name="Supported"/> is false without a running engine and with one that does not count or test.</summary>
public sealed record EnvStatus(bool Supported, IReadOnlyList<EnvEntryStatus> Entries)
{
    public static EnvStatus Nothing { get; } = new(false, []);
}

/// <summary>The core's matching fields of a connection, with the target still to be given.</summary>
public sealed record EnvMatching(string Source, string Ports, string Network)
{
    /// <summary>The fields in one line, as the form shows them.</summary>
    public string Text => Source + (Ports.Length > 0 ? ":" + Ports : "") + (Network is "tcp" or "udp" ? " " + Network.ToUpperInvariant() : "");
}

/// <summary>
/// The test environments without WinUI: how the core's answers are read, the arguments of its commands and the sentences.
/// What an environment does is the core's.
/// </summary>
public static class Environments
{
    public const string ListCommand = "redirect_environments";
    public const string CreateCommand = "create_redirect_environment";
    public const string RenameCommand = "rename_redirect_environment";
    public const string DeleteCommand = "delete_redirect_environment";
    public const string SetDirectCommand = "set_redirect_environment_direct";
    public const string AddEntryCommand = "add_redirect_environment_entry";
    public const string SaveEntriesCommand = "save_redirect_environment_entries";
    public const string ActivateCommand = "activate_redirect_environment";
    public const string DraftCommand = "redirect_draft_from_connection";
    public const string StatusCommand = "redirect_environment_status";
    public const string ProbeCommand = "probe_redirect_target";

    /// <summary>How long a connection test waits for the target.</summary>
    private const int ProbeTimeoutMs = 5000;

    private static JsonElement? Member(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var member) ? member : null;

    private static string Text(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.String } text ? text.GetString() ?? "" : "";

    private static bool Flag(JsonElement value, string name) => Member(value, name) is { ValueKind: JsonValueKind.True };

    private static long Number(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetInt64(out var read) ? read : 0;

    private static IReadOnlyList<JsonElement> Items(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Array } array ? array.EnumerateArray().ToList() : [];

    public static EnvList Read(JsonElement answer) => new(
        Items(answer, "environments").Select(ReadEnvironment).ToList(),
        Member(answer, "active") is { ValueKind: JsonValueKind.String } active ? active.GetString() : null);

    private static EnvEnvironment ReadEnvironment(JsonElement value)
    {
        var raw = Items(value, "entries");
        var redirects = Extensions.ReadRedirects(JsonSerializer.SerializeToElement(raw));
        var entries = raw.Select((entry, index) =>
        {
            var probe = Member(entry, "probe") is { ValueKind: JsonValueKind.Object } found ? found : (JsonElement?)null;
            return new EnvEntry(
                redirects[index], Flag(entry, "udp"),
                probe is { } p ? Text(p, "host") : null,
                probe is { } q ? (int)Number(q, "port") : 0);
        }).ToList();
        return new EnvEnvironment(Text(value, "id"), Text(value, "name"), Member(value, "direct") is not { ValueKind: JsonValueKind.False }, entries);
    }

    public static EnvStatus ReadStatus(JsonElement answer) => new(
        Flag(answer, "supported"),
        Items(answer, "entries").Select(item => new EnvEntryStatus(
            Text(item, "id"), Number(item, "hits"), Number(item, "failures"),
            Member(item, "lastError") is { ValueKind: JsonValueKind.String } error ? error.GetString() : null,
            Member(item, "lastAtMs") is { ValueKind: JsonValueKind.Number } at ? at.GetInt64() : null)).ToList());

    public static EnvMatching ReadMatching(JsonElement answer) => new(Text(answer, "source"), Text(answer, "ports"), Text(answer, "network"));

    /// <summary>The hits of an entry and how its latest connection went.</summary>
    public static string StatusSentence(Strings strings, EnvEntryStatus status)
    {
        var counted = strings.Format("environment.stats", status.Hits, status.Failures);
        var last = status.LastAtMs is null
            ? strings["environment.no_traffic"]
            : status.LastError is { } error
                ? strings.Format("environment.last_failed", error)
                : strings["environment.last_ok"];
        return counted + " · " + last;
    }

    /// <summary>What a test of a target answered, or null when the engine cannot test.</summary>
    public static string? ProbeSentence(Strings strings, JsonElement answer) =>
        !Flag(answer, "supported")
            ? null
            : Flag(answer, "ok")
                ? strings.Format("environment.probe_ok", Number(answer, "elapsedMs"))
                : strings.Format("environment.probe_failed", Text(answer, "error"));

    // ---- arguments

    private static JsonElement Element(JsonObject value) => JsonSerializer.SerializeToElement(value);

    public static JsonElement Create(string name) => Element(new JsonObject { ["name"] = name, ["direct"] = true });

    public static JsonElement Rename(string id, string name) => Element(new JsonObject { ["id"] = id, ["name"] = name });

    public static JsonElement SetDirect(string id, bool direct) => Element(new JsonObject { ["id"] = id, ["direct"] = direct });

    public static JsonElement Activate(string? id) => Element(new JsonObject { ["id"] = id });

    /// <summary>The arguments of <c>add_redirect_environment_entry</c>: those of a redirect, for the environment <paramref name="id"/>.</summary>
    public static JsonElement AddEntry(string id, string source, string ports, string network, string target, string? replacing)
    {
        var args = JsonObject.Create(Extensions.AddRedirect(source, ports, network, target, replacing))!;
        args["id"] = id;
        return Element(args);
    }

    public static JsonElement SaveEntries(string id, IEnumerable<EnvEntry> entries)
    {
        var args = JsonObject.Create(Extensions.SaveRedirects(entries.Select(entry => entry.Redirect)))!;
        args["id"] = id;
        return Element(args);
    }

    public static JsonElement Draft(string target, string network) => Element(new JsonObject { ["host"] = target, ["network"] = network });

    public static JsonElement Probe(string host, int port, bool direct) =>
        Element(new JsonObject { ["host"] = host, ["port"] = port, ["direct"] = direct, ["timeoutMs"] = ProbeTimeoutMs });

    // ---- several commands in one

    /// <summary>The id a <c>create_redirect_environment</c> answer names.</summary>
    public static string CreatedId(JsonElement answer) =>
        Member(answer, "params") is { } parameters && Text(parameters, "id") is { Length: > 0 } id
            ? id
            : throw new FormatException("the new environment has no id");

    /// <summary>Creates an environment and puts it in use.</summary>
    public static async Task CreateInUseAsync(Func<string, JsonElement, Task<JsonElement>> ask, string name)
    {
        var id = CreatedId(await ask(CreateCommand, Create(name)));
        await ask(ActivateCommand, Activate(id));
    }

    /// <summary>
    /// Adds <paramref name="matching"/> with <paramref name="target"/> to the environment <paramref name="id"/>, or to a new one
    /// called <paramref name="name"/> when it is null, and puts that environment in use. A new environment whose entry is
    /// refused is removed again.
    /// </summary>
    public static async Task RedirectConnectionAsync(
        Func<string, JsonElement, Task<JsonElement>> ask, string? id, string name, string? active, EnvMatching matching, string target)
    {
        var made = id is null;
        var into = id ?? CreatedId(await ask(CreateCommand, Create(name)));
        try
        {
            await ask(AddEntryCommand, AddEntry(into, matching.Source, matching.Ports, matching.Network, target, null));
        }
        catch when (made)
        {
            await ask(DeleteCommand, Extensions.Id(into));
            throw;
        }
        if (active != into)
        {
            await ask(ActivateCommand, Activate(into));
        }
    }
}
