using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One line of a list on the overview page: a name and what stands against it.</summary>
public sealed record UsageRow(string Name, string Value);

/// <summary>The speed the page has seen, one sample a second while connected: for the chart and the peak.</summary>
public sealed class TrafficHistory
{
    /// <summary>How many seconds the chart holds.</summary>
    public const int Capacity = 120;

    private readonly Queue<(ulong Upload, ulong Download)> samples = new();

    /// <summary>The highest upload speed seen since the history was cleared, in bytes per second.</summary>
    public ulong PeakUpload { get; private set; }

    /// <summary>The highest download speed seen since the history was cleared, in bytes per second.</summary>
    public ulong PeakDownload { get; private set; }

    public int Count => samples.Count;

    /// <summary>The samples, oldest first.</summary>
    public IReadOnlyList<(ulong Upload, ulong Download)> Samples => samples.ToArray();

    public void Add(ulong upload, ulong download)
    {
        samples.Enqueue((upload, download));
        while (samples.Count > Capacity)
        {
            samples.Dequeue();
        }
        PeakUpload = Math.Max(PeakUpload, upload);
        PeakDownload = Math.Max(PeakDownload, download);
    }

    public void Clear()
    {
        samples.Clear();
        PeakUpload = 0;
        PeakDownload = 0;
    }
}

/// <summary>The subscription in use as the core lists it (<c>subscriptions</c>).</summary>
public sealed record SubscriptionInfo(
    string Name,
    bool Pasted,
    bool Refreshable,
    string? Updated,
    string? Error,
    ulong? Used,
    ulong? Total,
    string? ExpireDate,
    bool Expired);

/// <summary>The subscription card as it is drawn.</summary>
/// <param name="Title">The subscription's name, or the sentence that says there is none.</param>
/// <param name="Details">Use, expiry and the last update in one line; empty when there is none.</param>
/// <param name="Error">Why the last update did not work.</param>
/// <param name="UpdateLabel">What the update button says.</param>
/// <param name="CanUpdate">Whether the button can be pressed now.</param>
public sealed record SubscriptionShown(string Title, string Details, string? Error, string UpdateLabel, bool CanUpdate);

/// <summary>A site whose delay the overview measures through the node in use.</summary>
public sealed record DelaySite(string Name, string Url);

/// <summary>What <c>network_probe</c> found: the address the sites see, and the delay of a site reached around the proxy.</summary>
public sealed record NetworkProbe(string? ExitIp, string? ExitLocation, ulong? DirectMs);

/// <summary>The four lists of the overview page that come from the open connections.</summary>
public sealed record UsageShown(
    IReadOnlyList<UsageRow> TopTraffic,
    IReadOnlyList<UsageRow> TopApps,
    IReadOnlyList<UsageRow> EgressSplit,
    IReadOnlyList<UsageRow> Recent);

/// <summary>
/// What the overview page shows besides the state and the counters: the speed chart and its peak, the
/// subscription in use, the delay of fixed sites, the exit address, and the lists made from the open connections
/// (top hosts, top apps, the split by exit, the newest connections). The core answers the questions
/// (<c>subscriptions</c>, <c>test_node_delays</c>, <c>network_probe</c>, <c>connections</c>); this reads the answers
/// and words them, the same way the Linux window does (apps/linux-native/src/overview_panels.rs).
/// </summary>
public static class OverviewPanels
{
    /// <summary>How many lines a list holds.</summary>
    public const int ListLength = 5;

    /// <summary>The core's command that answers with the subscriptions.</summary>
    public const string SubscriptionsCommand = Subscriptions.Command;

    /// <summary>The core's command that updates the subscription in use. It takes no arguments.</summary>
    public const string UpdateCommand = "update_subscription";

    /// <summary>The core's command that measures nodes' delay to a url.</summary>
    public const string DelayCommand = "test_node_delays";

    /// <summary>The core's command that finds the exit address and the direct delay.</summary>
    public const string ProbeCommand = "network_probe";

    /// <summary>The sites whose delay through the node in use is shown, in this order.</summary>
    public static readonly IReadOnlyList<DelaySite> Sites =
    [
        new("gstatic", "https://www.gstatic.com/generate_204"),
        new("Google", "https://www.google.com/generate_204"),
        new("YouTube", "https://www.youtube.com/generate_204"),
        new("Cloudflare", "https://cp.cloudflare.com/generate_204"),
    ];

    // ---- the speed chart and its peak

    /// <summary>The peak speeds: upload and download, or the unknown mark before there is a sample.</summary>
    public static string Peak(Strings strings, TrafficHistory history) =>
        history.Count == 0
            ? Overview.Unknown
            : strings.Format("connections.traffic", Overview.Rate(history.PeakUpload), Overview.Rate(history.PeakDownload));

    /// <summary>
    /// The chart's two lines as heights between 0 and 1, oldest first, both on the scale of the highest speed
    /// in the history. Empty before there is a sample.
    /// </summary>
    public static (IReadOnlyList<double> Download, IReadOnlyList<double> Upload) Chart(TrafficHistory history)
    {
        var samples = history.Samples;
        var top = samples.Count == 0 ? 0UL : samples.Max(sample => Math.Max(sample.Upload, sample.Download));
        double Scale(ulong value) => top == 0 ? 0 : (double)value / top;
        return (samples.Select(sample => Scale(sample.Download)).ToArray(), samples.Select(sample => Scale(sample.Upload)).ToArray());
    }

    // ---- the subscription

    /// <summary>Reads the subscription in use out of the core's answer: the selected one, else the first.</summary>
    public static SubscriptionInfo? ReadSubscription(JsonElement answer)
    {
        if (Member(answer, "subscriptions") is not { ValueKind: JsonValueKind.Array } listed)
        {
            return null;
        }
        JsonElement? chosen = null;
        foreach (var row in listed.EnumerateArray())
        {
            chosen ??= row;
            if (Flag(row, "selected"))
            {
                chosen = row;
                break;
            }
        }
        if (chosen is not { } found)
        {
            return null;
        }
        return new SubscriptionInfo(
            Text(found, "name") ?? "",
            Flag(found, "pasted"),
            Flag(found, "refreshable"),
            Text(found, "updated"),
            Text(found, "error"),
            Number(found, "used"),
            Number(found, "total"),
            Text(found, "expireDate"),
            Flag(found, "expired"));
    }

    /// <summary>The card for what is known now; <paramref name="updating"/> while an update is out.</summary>
    public static SubscriptionShown ShowSubscription(Strings strings, SubscriptionInfo? subscription, bool updating)
    {
        var label = strings[updating ? "subscriptions.updating" : "overview.subscription_update"];
        if (subscription is null)
        {
            return new SubscriptionShown(strings["overview.subscription.none"], "", null, label, false);
        }
        var details = new List<string>();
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
        if (subscription.Updated is { } updated)
        {
            details.Add(strings.Format("subscriptions.updated", updated));
        }
        return new SubscriptionShown(
            subscription.Pasted ? strings["proxies.group.pasted"] : subscription.Name,
            string.Join(" · ", details),
            subscription.Error is { } error ? strings.Format("subscriptions.error", error) : null,
            label,
            subscription.Refreshable && !updating);
    }

    // ---- the delay of the sites and the exit address

    /// <summary>The arguments of <see cref="DelayCommand"/>: the node, and the address to time.</summary>
    public static JsonElement DelayArgs(string nodeId, string url) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["nodeIds"] = new[] { nodeId }, ["url"] = url });

    /// <summary>The delay in milliseconds the core measured for the one node asked about, or null when it got no answer.</summary>
    public static ulong? ReadDelay(JsonElement answer)
    {
        return answer.ValueKind == JsonValueKind.Array && answer.GetArrayLength() > 0 ? Number(answer[0], "delayMs") : null;
    }

    /// <summary>The arguments of <see cref="ProbeCommand"/>.</summary>
    public static JsonElement ProbeArgs(bool connected) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, bool> { ["connected"] = connected });

    /// <summary>Reads the core's answer to <see cref="ProbeCommand"/>.</summary>
    public static NetworkProbe ReadProbe(JsonElement answer) =>
        new(Text(answer, "exitIp"), Text(answer, "exitLocation"), Number(answer, "directMs"));

    /// <summary>
    /// The delay list: one line per site, with its delay, "no answer" for a test that got none, and the unknown mark
    /// for a site not tested yet. <paramref name="results"/> maps a site's name to what was measured.
    /// </summary>
    public static IReadOnlyList<UsageRow> DelayRows(Strings strings, IReadOnlyDictionary<string, ulong?> results) =>
        Sites.Select(site => new UsageRow(
            site.Name,
            !results.TryGetValue(site.Name, out var delay)
                ? Overview.Unknown
                : delay is { } ms ? strings.Format("proxies.delay.ms", ms.ToString(CultureInfo.InvariantCulture)) : strings["proxies.delay.failed"])).ToArray();

    /// <summary>The exit address with its country, or the unknown mark.</summary>
    public static string ExitIp(NetworkProbe? probe) =>
        probe?.ExitIp is { } address
            ? probe.ExitLocation is { } place ? $"{address} · {place}" : address
            : Overview.Unknown;

    /// <summary>The delay of the site reached around the proxy, or the unknown mark; "no answer" when the probe ran and got none.</summary>
    public static string DirectDelay(Strings strings, NetworkProbe? probe) =>
        probe is null
            ? Overview.Unknown
            : probe.DirectMs is { } ms ? strings.Format("proxies.delay.ms", ms.ToString(CultureInfo.InvariantCulture)) : strings["proxies.delay.failed"];

    // ---- what the open connections say

    /// <summary>The host of a target (<c>host:443</c>, <c>[::1]:53</c>): the target without its port.</summary>
    public static string HostOf(string target)
    {
        var cut = target.LastIndexOf(':');
        if (cut <= 0 || !ushort.TryParse(target.AsSpan(cut + 1), out _))
        {
            return target;
        }
        var head = target[..cut];
        // A bare IPv6 address has colons of its own: only a bracketed one carries a port.
        return head.Contains(':') && !head.EndsWith(']') ? target : head.TrimStart('[').TrimEnd(']');
    }

    /// <summary>The lists for the open connections, newest first as the core lists them.</summary>
    public static UsageShown Usage(Strings strings, ConnectionList list)
    {
        static ulong Bytes(Connection connection) => connection.Upload + connection.Download;
        string Exit(Connection connection) =>
            connection.Route.Count == 0
                ? ""
                : string.Equals(connection.Route[^1], "DIRECT", StringComparison.OrdinalIgnoreCase)
                    ? strings["overview.exit.direct"]
                    : connection.Route[^1];

        IReadOnlyList<UsageRow> Ranked(IEnumerable<(string Name, ulong Bytes)> pairs) =>
            pairs
                .GroupBy(pair => pair.Name, StringComparer.Ordinal)
                .Select(group => (Name: group.Key, Bytes: group.Aggregate(0UL, (sum, pair) => sum + pair.Bytes)))
                .OrderByDescending(pair => pair.Bytes)
                .ThenBy(pair => pair.Name, StringComparer.Ordinal)
                .Take(ListLength)
                .Select(pair => new UsageRow(pair.Name, Overview.Size(pair.Bytes)))
                .ToArray();

        var topTraffic = Ranked(list.Open.Select(connection => (HostOf(connection.Target), Bytes(connection))));
        var topApps = Ranked(list.Open.Where(connection => !string.IsNullOrEmpty(connection.Process)).Select(connection => (connection.Process!, Bytes(connection))));

        var exits = list.Open
            .Select(connection => (Exit: Exit(connection), Bytes: Bytes(connection)))
            .Where(pair => pair.Exit.Length > 0)
            .GroupBy(pair => pair.Exit, StringComparer.Ordinal)
            .Select(group => (Name: group.Key, Count: group.Count(), Bytes: group.Aggregate(0UL, (sum, pair) => sum + pair.Bytes)))
            .OrderByDescending(pair => pair.Count)
            .ThenBy(pair => pair.Name, StringComparer.Ordinal)
            .ToArray();
        var counted = exits.Sum(pair => pair.Count);
        var split = exits
            .Take(ListLength)
            .Select(pair => new UsageRow(
                pair.Name,
                $"{(pair.Count * 100 + counted / 2) / counted}% · {Overview.Size(pair.Bytes)}"))
            .ToArray();

        var recent = list.Open
            .Take(ListLength)
            .Select(connection => new UsageRow(connection.Target, Exit(connection)))
            .ToArray();
        return new UsageShown(topTraffic, topApps, split, recent);
    }

    private static JsonElement? Member(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var member) ? member : null;

    private static string? Text(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.String } text && text.GetString() is { Length: > 0 } read ? read : null;

    private static bool Flag(JsonElement value, string name) => Member(value, name) is { ValueKind: JsonValueKind.True };

    private static ulong? Number(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetUInt64(out var whole) ? whole : null;
}
