using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>
/// What the window asks the user when an AI tool wants to act (docs/mcp-desktop.md section 6): the action in words, and the
/// answers the core takes. The core sends <c>session.confirm_action</c> with <c>{ "action": { "action": "select_node", … } }</c>
/// (a <c>client_mcp::Action</c>) and takes <c>{ "answer": "allowed" | "denied" | "no_answer", "for_kind": bool }</c> back.
/// The same as the Linux window's apps/linux-native/src/agent_confirm.rs.
/// </summary>
public static class AgentActions
{
    /// <summary>How long the question waits for the user before it counts as no answer, in seconds.</summary>
    public const int PatienceSeconds = 60;

    private static string? Field(JsonElement action, string name) =>
        action.ValueKind == JsonValueKind.Object && action.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String
            ? value.GetString()
            : null;

    /// <summary>The action in the confirmation's words, or null for one this window does not know: that is refused, never allowed unseen.</summary>
    public static string? Describe(Strings strings, JsonElement action)
    {
        switch (Field(action, "action"))
        {
            case "connect":
                return strings["agent_confirm.action.connect"];
            case "disconnect":
                return strings["agent_confirm.action.disconnect"];
            case "set_mode":
            {
                var mode = Field(action, "mode") switch
                {
                    "rule" => "network.routing.rule",
                    "global" => "network.routing.global",
                    "direct" => "network.routing.direct",
                    _ => null,
                };
                return mode is null ? null : strings.Format("agent_confirm.action.set_mode", strings[mode]);
            }
            case "select_node":
            {
                if (Field(action, "node") is not { } node)
                {
                    return null;
                }
                return Field(action, "group") is { } group
                    ? strings.Format("agent_confirm.action.select_node_group", group, node)
                    : strings.Format("agent_confirm.action.select_node", node);
            }
            case "test_node_delays":
                return strings["agent_confirm.action.test_node_delays"];
            case "set_capture":
                return action.TryGetProperty("enabled", out var enabled) && enabled.ValueKind is JsonValueKind.True or JsonValueKind.False
                    ? strings[enabled.GetBoolean() ? "agent_confirm.action.capture_start" : "agent_confirm.action.capture_stop"]
                    : null;
            case "clear_capture":
                return strings["agent_confirm.action.clear_capture"];
            case "close_connection":
                return action.TryGetProperty("id", out var id) && id.ValueKind == JsonValueKind.Number && id.TryGetUInt64(out var number)
                    ? strings.Format("agent_confirm.action.close_connection", number.ToString(System.Globalization.CultureInfo.InvariantCulture))
                    : null;
            default:
                return null;
        }
    }

    /// <summary>What the user chose, as the core takes it. <paramref name="forKind"/> counts only with an allowance.</summary>
    public static JsonElement Answer(bool allowed, bool forKind) =>
        JsonSerializer.SerializeToElement(new { answer = allowed ? "allowed" : "denied", for_kind = allowed && forKind });

    /// <summary>No choice within <see cref="PatienceSeconds"/>.</summary>
    public static JsonElement NoAnswer { get; } = JsonSerializer.SerializeToElement(new { answer = "no_answer", for_kind = false });
}
