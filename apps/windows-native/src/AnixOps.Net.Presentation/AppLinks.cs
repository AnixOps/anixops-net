using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>What an <c>anixops://</c> link came to.</summary>
/// <param name="Kind">Done, an import that waits for the user, or a failure.</param>
/// <param name="Detail">The address to import, or what failed: the reason of the refused link, the node that was not found, or the core's words.</param>
public sealed record LinkOutcome(LinkOutcomeKind Kind, string? Detail = null);

public enum LinkOutcomeKind
{
    /// <summary>Carried out.</summary>
    Done,

    /// <summary>The subscription or node link to import, once the user agrees.</summary>
    Import,

    /// <summary>The link is not one of the actions (or lacks what the action needs).</summary>
    Invalid,

    /// <summary>The node or the policy member the link names is not there.</summary>
    Missing,

    /// <summary>The core refused.</summary>
    Refused,
}

/// <summary>
/// <c>anixops://</c> links: what the system hands the window and what the window then asks of the core. The actions are the ones
/// every client has (crates/client-view/src/app_link.rs): <c>connect</c>, <c>disconnect</c>, <c>toggle</c>,
/// <c>mode?set=rule|global|direct</c>, <c>select?node=&lt;name&gt;[&amp;group=&lt;subscription&gt;]</c>,
/// <c>select?policy=&lt;group&gt;&amp;node=&lt;member&gt;</c> and <c>import?url=&lt;link&gt;</c>. The core reads the link
/// (<c>view.parse_app_link</c>), finds the node or the policy member (<c>view.find_link_node</c>, <c>view.find_link_member</c>) and
/// does the rest through the commands the pages use, so a link does exactly what the button of the same name does. An import is
/// never saved by the link: the window asks the user first. The same as apps/linux-native/src/app_links.rs.
/// </summary>
public static class AppLinks
{
    /// <summary>The core's command that takes the links the interface has not read.</summary>
    public const string Take = "take_app_links";

    /// <summary>The core's command that keeps links for the window.</summary>
    public const string Receive = "receive_app_links";

    /// <summary>The links among the arguments of the program (what the system hands it: <c>AnixOpsNet.exe "anixops://connect"</c>).</summary>
    public static IReadOnlyList<string> Of(IEnumerable<string> arguments) =>
        arguments.Where(argument => argument.StartsWith("anixops:", StringComparison.OrdinalIgnoreCase)).ToList();

    /// <summary>The links in the core's answer to <see cref="Take"/>.</summary>
    public static IReadOnlyList<string> Read(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.Array
            ? answer.EnumerateArray().Where(link => link.ValueKind == JsonValueKind.String).Select(link => link.GetString()!).ToList()
            : [];

    /// <summary>The arguments of <see cref="Receive"/>.</summary>
    public static JsonElement ReceiveArgs(IReadOnlyList<string> links) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, IReadOnlyList<string>> { ["urls"] = links });

    private static JsonElement Args(JsonObject? value = null) => JsonSerializer.SerializeToElement(value ?? new JsonObject());

    private static string Field(JsonElement parsed, string name) =>
        parsed.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() ?? "" : "";

    /// <summary>
    /// Does what <paramref name="url"/> asks, by <paramref name="ask"/> (the core's commands, one at a time). A refusal of the core is
    /// the caller's to catch: it says it as <see cref="LinkOutcomeKind.Refused"/>.
    /// </summary>
    public static async Task<LinkOutcome> ExecuteAsync(Func<string, JsonElement, Task<JsonElement>> ask, string url)
    {
        {
            var parsed = await ask("view.parse_app_link", Args(new JsonObject { ["link"] = url })).ConfigureAwait(false);
            if (parsed.ValueKind == JsonValueKind.Object && parsed.TryGetProperty("error", out var error) && error.ValueKind == JsonValueKind.String)
            {
                var detail = Field(parsed, "detail");
                return new LinkOutcome(LinkOutcomeKind.Invalid, detail.Length == 0 ? error.GetString() : $"{error.GetString()}: {detail}");
            }
            var done = new LinkOutcome(LinkOutcomeKind.Done);
            switch (Field(parsed, "action"))
            {
                case "connect":
                    await ask("connect", Args()).ConfigureAwait(false);
                    return done;
                case "disconnect":
                    await ask("disconnect", Args()).ConfigureAwait(false);
                    return done;
                case "toggle":
                {
                    var snapshot = await ask("runtime_snapshot", Args()).ConfigureAwait(false);
                    var connected = Field(snapshot, "connection") == "Connected";
                    await ask(connected ? "disconnect" : "connect", Args()).ConfigureAwait(false);
                    return done;
                }
                case "mode":
                    await ask("set_routing_mode", Args(new JsonObject { ["mode"] = Field(parsed, "mode") })).ConfigureAwait(false);
                    return done;
                case "select":
                {
                    var nodes = await ask("list_nodes", Args()).ConfigureAwait(false);
                    var question = new JsonObject { ["nodes"] = JsonNode.Parse(nodes.GetRawText()), ["name"] = Field(parsed, "node") };
                    if (parsed.TryGetProperty("group", out var group) && group.ValueKind == JsonValueKind.String)
                    {
                        question["group"] = group.GetString();
                    }
                    var found = await ask("view.find_link_node", Args(question)).ConfigureAwait(false);
                    if (found.ValueKind != JsonValueKind.Object || Field(found, "id") is not { Length: > 0 } id)
                    {
                        return new LinkOutcome(LinkOutcomeKind.Missing, Field(parsed, "node"));
                    }
                    await ask("switch_node", Args(new JsonObject { ["nodeId"] = id })).ConfigureAwait(false);
                    return done;
                }
                case "select_member":
                {
                    var groups = await ask("list_native_groups", Args()).ConfigureAwait(false);
                    var question = new JsonObject
                    {
                        ["groups"] = JsonNode.Parse(groups.GetRawText()),
                        ["policy"] = Field(parsed, "policy"),
                        ["member"] = Field(parsed, "member"),
                    };
                    var found = await ask("view.find_link_member", Args(question)).ConfigureAwait(false);
                    if (found.ValueKind != JsonValueKind.Object || Field(found, "tag") is not { Length: > 0 } tag || Field(found, "outbound") is not { Length: > 0 } outbound)
                    {
                        return new LinkOutcome(LinkOutcomeKind.Missing, Field(parsed, "member"));
                    }
                    await ask("select_native_group_outbound", Args(new JsonObject { ["groupTag"] = tag, ["outboundTag"] = outbound })).ConfigureAwait(false);
                    return done;
                }
                case "import":
                    return new LinkOutcome(LinkOutcomeKind.Import, Field(parsed, "url"));
                default:
                    return new LinkOutcome(LinkOutcomeKind.Invalid, "unknown_action");
            }
        }
    }
}
