using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One subscription as the core describes it.</summary>
/// <param name="Pasted">
/// Share links pasted into the client: the row is named in this window's wording, not by
/// <paramref name="Name"/>, which is the core's own name for them.
/// </param>
/// <param name="Refreshable">Whether it is a link that can be downloaded again.</param>
/// <param name="Updated">When it was last downloaded, in the core's words.</param>
/// <param name="Error">Why the last update did not work, in the core's words.</param>
/// <param name="Used">Bytes used.</param>
/// <param name="Total">Bytes allowed.</param>
/// <param name="ExpireDate">The day it expires.</param>
/// <param name="Expired">Whether that day has passed.</param>
/// <param name="Selected">Whether it is the subscription in use.</param>
/// <param name="IntervalHours">Hours between automatic updates; 0 for by hand; null when the core did not say.</param>
/// <param name="NeedsReimport">Whether an earlier version imported its nodes, which a new update or import replaces.</param>
public sealed record Subscription(
    string Id,
    string Name,
    bool Pasted = false,
    bool Refreshable = false,
    ulong? Nodes = null,
    string? Updated = null,
    string? Error = null,
    ulong? Used = null,
    ulong? Total = null,
    string? ExpireDate = null,
    bool Expired = false,
    bool Selected = false,
    uint? IntervalHours = null,
    bool NeedsReimport = false);

/// <summary>What the user asked for on one subscription.</summary>
public enum SubscriptionChangeKind
{
    /// <summary>Download it again.</summary>
    Update,

    /// <summary>Call it by another name.</summary>
    Rename,

    /// <summary>Remove it and its nodes.</summary>
    Remove,

    /// <summary>Use it: its nodes are the ones the proxies page works with.</summary>
    Use,

    /// <summary>Update it by itself every so many hours (0: by hand).</summary>
    Interval,
}

/// <summary>Something the list of subscriptions asks of the core.</summary>
/// <param name="Id">The subscription it is about.</param>
/// <param name="Name">The new name, for a rename.</param>
/// <param name="Hours">The hours between automatic updates, for an interval.</param>
public sealed record SubscriptionChange(SubscriptionChangeKind Kind, string Id, string? Name = null, uint Hours = 0)
{
    /// <summary>The core's command.</summary>
    public string Command => Kind switch
    {
        SubscriptionChangeKind.Update => "update_subscription_source",
        SubscriptionChangeKind.Rename => "rename_subscription",
        SubscriptionChangeKind.Use => "select_subscription",
        SubscriptionChangeKind.Interval => "set_subscription_interval",
        _ => "remove_subscription",
    };

    /// <summary>The command's arguments.</summary>
    public JsonElement Args()
    {
        if (Kind == SubscriptionChangeKind.Interval)
        {
            return JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["id"] = Id, ["hours"] = Hours });
        }
        var args = new Dictionary<string, string> { ["id"] = Id };
        if (Kind == SubscriptionChangeKind.Rename)
        {
            args["name"] = Name ?? "";
        }
        return JsonSerializer.SerializeToElement(args);
    }
}

/// <summary>One subscription of the list as it is drawn.</summary>
/// <param name="Title">The name over the row.</param>
/// <param name="Details">What is known about it, in one line: nodes, last update, use, expiry.</param>
/// <param name="Error">Why the last update did not work.</param>
/// <param name="Update">What the update button says; null for a subscription that cannot be downloaded again.</param>
/// <param name="Enabled">Whether anything can be asked of this subscription now.</param>
/// <param name="Name">
/// What the box for a new name starts with: the name as it is, empty for pasted links, which have none of
/// their own.
/// </param>
/// <param name="Selected">Whether it is the subscription in use.</param>
/// <param name="IntervalHours">Hours between automatic updates; 0 for by hand; null when the core did not say.</param>
/// <param name="CanSetInterval">Whether the subscription is a link, which is the only kind that can update by itself.</param>
/// <param name="NeedsReimport">
/// The notice that an earlier version imported it and what to do (update, or import again), or null when it did not.
/// </param>
public sealed record SubscriptionRow(
    string Id,
    string Title,
    string Details,
    string? Error,
    string? Update,
    bool Enabled,
    string Name,
    bool Selected = false,
    uint? IntervalHours = null,
    bool CanSetInterval = false,
    string? NeedsReimport = null);

/// <summary>
/// The list of subscriptions of the proxies page. What a subscription's row says (how much was used, when it
/// expires and whether that has passed) is decided by the core, in its <c>subscriptions</c> command: every
/// window gets the same answer. This reads that answer (<see cref="Read"/>) and turns it into the list's rows
/// (<see cref="Show"/>), the same way the Linux window does (apps/linux-native/src/subscriptions.rs).
/// </summary>
public static class Subscriptions
{
    /// <summary>
    /// A time the core wrote as <c>2026-12-07 20:36 UTC</c> as people say it: how long ago, in the nearest unit ("2 h ago").
    /// A time that does not read that way is shown as it is.
    /// </summary>
    public static string UpdatedAgo(Strings strings, string written, DateTime nowUtc)
    {
        var text = written.Trim();
        if (text.EndsWith("UTC", StringComparison.Ordinal) &&
            DateTime.TryParseExact(
                text[..^3].TrimEnd(),
                "yyyy-MM-dd HH:mm",
                System.Globalization.CultureInfo.InvariantCulture,
                System.Globalization.DateTimeStyles.AssumeUniversal | System.Globalization.DateTimeStyles.AdjustToUniversal,
                out var then))
        {
            var thenMs = (ulong)new DateTimeOffset(then, TimeSpan.Zero).ToUnixTimeMilliseconds();
            var nowMs = (ulong)new DateTimeOffset(DateTime.SpecifyKind(nowUtc, DateTimeKind.Utc)).ToUnixTimeMilliseconds();
            return RuleCommands.Ago(strings, nowMs, thenMs);
        }
        return written;
    }

    /// <summary>The automatic update intervals offered, in hours; 0 is by hand.</summary>
    public static readonly uint[] IntervalPresets = [0, 1, 3, 6, 12, 24, 48, 72, 168];

    /// <summary>The presets, and the interval the subscription has now when it is none of them, in order.</summary>
    public static IReadOnlyList<uint> IntervalChoices(uint? current) =>
        current is { } hours && !IntervalPresets.Contains(hours)
            ? IntervalPresets.Append(hours).Order().ToList()
            : IntervalPresets;

    /// <summary>What an interval is called: by hand, every so many hours or days, weekly.</summary>
    public static string IntervalLabel(Strings strings, uint hours) => hours switch
    {
        0 => strings["subscriptions.interval.manual"],
        1 => strings["subscriptions.interval.hour"],
        24 => strings["subscriptions.interval.day"],
        168 => strings["subscriptions.interval.week"],
        _ when hours % 24 == 0 => strings.Format("subscriptions.interval.days", hours / 24),
        _ => strings.Format("subscriptions.interval.hours", hours),
    };

    /// <summary>The core's command that answers with the subscriptions. It takes no arguments.</summary>
    public const string Command = "subscriptions";

    /// <summary>Reads the core's answer. What is missing reads as "no subscriptions".</summary>
    public static IReadOnlyList<Subscription> Read(JsonElement answer)
    {
        var read = new List<Subscription>();
        if (Member(answer, "subscriptions") is { ValueKind: JsonValueKind.Array } listed)
        {
            foreach (var row in listed.EnumerateArray())
            {
                read.Add(new Subscription(
                    Text(row, "id") ?? "",
                    Text(row, "name") ?? "",
                    Flag(row, "pasted"),
                    Flag(row, "refreshable"),
                    Number(row, "nodes"),
                    Text(row, "updated"),
                    Text(row, "error"),
                    Number(row, "used"),
                    Number(row, "total"),
                    Text(row, "expireDate"),
                    Flag(row, "expired"),
                    Flag(row, "selected"),
                    Number(row, "intervalHours") is { } hours ? (uint)Math.Min(hours, uint.MaxValue) : null,
                    Flag(row, "needsReimport")));
            }
        }
        return read;
    }

    /// <summary>
    /// The list for what is known now. <paramref name="busy"/> holds the ids of the subscriptions the core is still working on;
    /// <paramref name="nowUtc"/> is the time that "updated" is counted back from ("2 h ago").
    /// </summary>
    public static IReadOnlyList<SubscriptionRow> Show(Strings strings, IReadOnlyList<Subscription> subscriptions, IReadOnlyCollection<string> busy, DateTime nowUtc)
    {
        var rows = new List<SubscriptionRow>();
        foreach (var subscription in subscriptions)
        {
            var working = busy.Contains(subscription.Id);
            var details = new List<string>();
            if (subscription.Nodes is { } nodes)
            {
                details.Add(Proxies.Count(strings, nodes));
            }
            if (subscription.Updated is { } updated)
            {
                details.Add(strings.Format("subscriptions.updated", UpdatedAgo(strings, updated, nowUtc)));
            }
            if (subscription.Used is { } used)
            {
                details.Add(subscription.Total is { } total
                    ? strings.Format("subscriptions.usage", Overview.Size(used), Overview.Size(total))
                    : strings.Format("subscriptions.usage.used", Overview.Size(used)));
            }
            if (subscription.Expired)
            {
                details.Add(strings["subscriptions.expired"]);
            }
            else if (subscription.ExpireDate is { } day)
            {
                details.Add(strings.Format("subscriptions.expire", day));
            }
            rows.Add(new SubscriptionRow(
                subscription.Id,
                Title: subscription.Pasted ? strings["proxies.group.pasted"] : subscription.Name,
                Details: string.Join(" · ", details),
                Error: subscription.Error is { } error ? strings.Format("subscriptions.error", error) : null,
                Update: subscription.Refreshable ? strings[working ? "subscriptions.updating" : "subscriptions.update"] : null,
                Enabled: !working,
                Name: subscription.Pasted ? "" : subscription.Name,
                Selected: subscription.Selected,
                IntervalHours: subscription.IntervalHours,
                CanSetInterval: subscription.Refreshable,
                NeedsReimport: subscription.NeedsReimport
                    ? strings[subscription.Refreshable ? "subscriptions.needs_reimport.update" : "subscriptions.needs_reimport.import"]
                    : null));
        }
        return rows;
    }

    private static JsonElement? Member(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var member) ? member : null;

    private static string? Text(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.String } text ? text.GetString() : null;

    private static bool Flag(JsonElement value, string name) => Member(value, name) is { ValueKind: JsonValueKind.True };

    private static ulong? Number(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetUInt64(out var whole) ? whole : null;
}
