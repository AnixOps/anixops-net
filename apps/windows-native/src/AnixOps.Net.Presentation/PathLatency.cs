using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>One probed address: the gateway's, or a DNS server's.</summary>
/// <param name="Milliseconds">How long it took, or null where the probe gave none.</param>
/// <param name="Error">Why it gave none, as the core names it.</param>
public sealed record PathProbe(string Address, long? Milliseconds, string? Error);

/// <summary>One hop of the path as the core describes it.</summary>
/// <param name="Kind"><c>gateway</c>, <c>dns</c>, <c>node</c> or <c>target</c>.</param>
/// <param name="State"><c>measured</c>, <c>pending</c> or <c>unavailable</c>.</param>
/// <param name="Tone">How the delay is coloured, as the core's <c>delay_tone</c> says.</param>
public sealed record PathHop(string Kind, string State, long? Milliseconds, string? Error, DelayTone Tone, IReadOnlyList<PathProbe> Probes);

/// <summary>The hop that takes longest, with its share of the total in whole percent.</summary>
public sealed record PathSlowest(string Kind, long Share);

/// <summary>The core's answer about the path.</summary>
/// <param name="Running">Whether there is an engine that measures.</param>
public sealed record LatencyPath(bool Running, long? MeasuredAtMs, IReadOnlyList<PathHop> Hops, long? TotalMs, PathSlowest? Slowest)
{
    /// <summary>What is known without a connection.</summary>
    public static LatencyPath Nothing { get; } = new(false, null, [], null, null);
}

/// <summary>One hop as it is drawn.</summary>
/// <param name="Value">The delay, or why there is none.</param>
/// <param name="Probes">The probed addresses with what each said, one a line; empty where nothing is listed.</param>
public sealed record PathRow(string Kind, string Name, string Value, DelayTone Tone, string Probes)
{
    /// <summary><c>Activity.PathLatency.Hop.Device</c>, <c>.Gateway</c>, <c>.Dns</c>, <c>.Node</c> or <c>.Target</c>.</summary>
    public string AutomationId =>
        "Activity.PathLatency.Hop." + (Kind.Length == 0 ? "" : char.ToUpperInvariant(Kind[0]) + Kind[1..]);

    /// <summary>The row said in one breath, for a screen reader.</summary>
    public string Says => string.Join(" ", new[] { Name, Value, Probes }.Where(part => part.Length > 0));

    public bool HasValue => Value.Length > 0;

    public bool HasProbes => Probes.Length > 0;

    public bool ShowFastDot => Tone == DelayTone.Fast;

    public bool ShowSlowDot => Tone == DelayTone.Slow;

    public bool ShowFailedDot => Tone == DelayTone.Failed;
}

/// <summary>The path as it is drawn.</summary>
/// <param name="Summary">The total, the slowest hop and when it was measured; null when there is none of them.</param>
/// <param name="Notice">What stands in place of the rows without a connection.</param>
public sealed record PathShown(IReadOnlyList<PathRow> Rows, string? Summary, string? Notice)
{
    public bool Equals(PathShown? other) =>
        other is not null && Summary == other.Summary && Notice == other.Notice && Rows.SequenceEqual(other.Rows);

    public override int GetHashCode() => HashCode.Combine(Summary, Notice, Rows.Count);
}

/// <summary>
/// The delays along the way of the activity page: gateway, DNS, the node in use and the target. What is measured is
/// decided by the core, in its <c>path_latency</c> command; this reads the answer and words it.
/// </summary>
public static class PathLatency
{
    /// <summary>The core's command that answers with the path. It takes no arguments.</summary>
    public const string Command = "path_latency";

    /// <summary>Reads the core's answer. What is missing reads as "no engine".</summary>
    public static LatencyPath Read(JsonElement answer)
    {
        var hops = new List<PathHop>();
        foreach (var hop in J.Items(answer, "hops"))
        {
            var probes = J.Items(hop, "probes")
                .Select(probe => new PathProbe(J.Text(probe, "address"), J.MaybeNumber(probe, "ms"), Name(probe, "error")))
                .ToList();
            hops.Add(new PathHop(J.Text(hop, "kind"), J.Text(hop, "state"), J.MaybeNumber(hop, "ms"), Name(hop, "error"), Tone(J.Text(hop, "tone")), probes));
        }
        PathSlowest? slowest = null;
        if (J.Member(answer, "slowest") is { ValueKind: JsonValueKind.Object } said)
        {
            slowest = new PathSlowest(J.Text(said, "kind"), J.Number(said, "share"));
        }
        return new LatencyPath(J.Flag(answer, "running"), J.MaybeNumber(answer, "measuredAtMs"), hops, J.MaybeNumber(answer, "totalMs"), slowest);
    }

    /// <summary>The rows and the line under them for what is known now.</summary>
    public static PathShown Show(Strings strings, LatencyPath path)
    {
        if (!path.Running)
        {
            return new PathShown(new List<PathRow>(), null, strings["path.not_connected"]);
        }
        // The path starts at this device, which is not measured: the core's hops begin at the gateway.
        var rows = path.Hops
            .Select(hop => new PathRow(hop.Kind, HopName(strings, hop.Kind), Value(strings, hop), hop.Tone, Probes(strings, hop)))
            .Prepend(new PathRow("device", HopName(strings, "device"), "", DelayTone.Plain, ""))
            .ToList();
        var summary = new List<string>();
        if (path.TotalMs is { } total)
        {
            summary.Add(strings.Format("path.total", total));
        }
        if (path.Slowest is { } slowest)
        {
            summary.Add(strings.Format("path.slowest", HopName(strings, slowest.Kind), slowest.Share));
        }
        if (path.MeasuredAtMs is { } measured)
        {
            summary.Add(strings.Format("path.measured_at", J.Clock(measured)));
        }
        return new PathShown(rows, summary.Count == 0 ? null : string.Join(" · ", summary), null);
    }

    private static string? Name(JsonElement value, string name) =>
        J.Text(value, name) is { Length: > 0 } text ? text : null;

    private static DelayTone Tone(string tone) => tone switch
    {
        "fast" => DelayTone.Fast,
        "slow" => DelayTone.Slow,
        "failed" => DelayTone.Failed,
        _ => DelayTone.Plain,
    };

    private static string HopName(Strings strings, string kind) => strings.Find("path.hop." + kind) ?? kind;

    private static string Delay(Strings strings, long milliseconds) =>
        strings.Format("proxies.delay.ms", milliseconds.ToString(CultureInfo.InvariantCulture));

    private static string Value(Strings strings, PathHop hop)
    {
        if (hop is { State: "measured", Milliseconds: { } ms })
        {
            return Delay(strings, ms);
        }
        if (hop.State == "pending")
        {
            return strings["path.pending"];
        }
        var reason = hop.Error is { } error
            ? strings.Find("path.error." + error)
            : hop.Kind == "gateway" && hop.Probes.Count == 0 ? strings["path.no_gateway"] : null;
        return reason is null ? strings["path.unavailable"] : strings.Format("path.probe", strings["path.unavailable"], reason);
    }

    // Only the gateway and the DNS servers are probed at addresses; every server is listed.
    private static string Probes(Strings strings, PathHop hop) =>
        hop.Kind is "gateway" or "dns"
            ? string.Join("\n", hop.Probes.Select(probe =>
            {
                var said = probe.Milliseconds is { } ms
                    ? Delay(strings, ms)
                    : strings.Find("path.error." + probe.Error) ?? strings["path.unavailable"];
                return probe.Address.Length == 0 ? said : strings.Format("path.probe", probe.Address, said);
            }))
            : "";
}
