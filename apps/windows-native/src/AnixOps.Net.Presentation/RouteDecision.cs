using System.Globalization;
using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>A rule that was tried and did not match.</summary>
/// <param name="Skipped">It needs an address and there was none to try it on.</param>
public sealed record CheckedRule(long Position, string Rule, bool Skipped);

/// <summary>A policy group on the way and the member it picked, by name.</summary>
public sealed record GroupStep(string Group, string Picked, string? Reason);

/// <summary>How the core says a connection was decided (<c>trace</c> of a <c>connections</c> row).</summary>
public sealed record RouteTrace(
    string Mode,
    string? Rule,
    long? Position,
    bool Final,
    string? RuleSet,
    IReadOnlyList<CheckedRule> Checked,
    long Omitted,
    long SkippedByIndex,
    IReadOnlyList<GroupStep> Groups,
    string? Outbound)
{
    public bool Equals(RouteTrace? other) =>
        other is not null
        && Mode == other.Mode
        && Rule == other.Rule
        && Position == other.Position
        && Final == other.Final
        && RuleSet == other.RuleSet
        && Omitted == other.Omitted
        && SkippedByIndex == other.SkippedByIndex
        && Outbound == other.Outbound
        && Checked.SequenceEqual(other.Checked)
        && Groups.SequenceEqual(other.Groups);

    public override int GetHashCode() => HashCode.Combine(Mode, Rule, Position, Outbound, Checked.Count, Groups.Count);
}

/// <summary>Where a connection comes from and goes (<c>detail</c> of a <c>connections</c> row).</summary>
public sealed record ConnectionDetail(string? ProcessPath, long? Pid, string? Device, string? RemoteIp, string? RemoteGeo);

/// <summary>What one line of the decision view is.</summary>
public enum DecisionKind
{
    /// <summary>A heading, a count or a sentence.</summary>
    Note,
    /// <summary>A rule tried without a match.</summary>
    Checked,
    Matched,
    /// <summary>A policy group, or the exit.</summary>
    Step,
    /// <summary>A fact with its label.</summary>
    Detail,
}

/// <summary>One line of the decision view.</summary>
/// <param name="Label">What the value is; empty for all but the detail lines.</param>
/// <param name="Says">The line for a screen reader.</param>
public sealed record DecisionLine(DecisionKind Kind, string Label, string Text, string Says)
{
    /// <summary>Whether the cross stands before the line.</summary>
    public bool IsChecked => Kind == DecisionKind.Checked;

    public bool HasLabel => Label.Length > 0;

    /// <summary>The matched rule, drawn in the title type step.</summary>
    public bool IsMatched => Kind == DecisionKind.Matched;

    /// <summary>A line in the caption type step that is not a rule tried without a match.</summary>
    public bool IsPlain => !IsMatched && !IsChecked;
}

/// <summary>What opening a connection's row shows.</summary>
public sealed record DecisionView(IReadOnlyList<DecisionLine> Lines)
{
    public bool Equals(DecisionView? other) => other is not null && Lines.SequenceEqual(other.Lines);

    public override int GetHashCode() => Lines.Count;
}

/// <summary>Reads and words the route decision of a connection.</summary>
public static class RouteDecision
{
    /// <summary>The <c>trace</c> of a row, or null for a connection opened before recording began.</summary>
    public static RouteTrace? ReadTrace(JsonElement row)
    {
        if (J.Member(row, "trace") is not { ValueKind: JsonValueKind.Object } trace)
        {
            return null;
        }
        var tried = J.Items(trace, "checked")
            .Select(rule => new CheckedRule(J.Number(rule, "position"), J.Text(rule, "rule"), J.Flag(rule, "skipped")))
            .ToList();
        var groups = J.Items(trace, "groups")
            .Select(step => new GroupStep(J.Text(step, "group"), J.Text(step, "picked"), Said(step, "reason")))
            .ToList();
        return new RouteTrace(
            J.Text(trace, "mode", "rule"),
            Said(trace, "rule"),
            J.MaybeNumber(trace, "position"),
            J.Flag(trace, "final"),
            Said(trace, "ruleSet"),
            tried,
            J.Number(trace, "omitted"),
            J.Number(trace, "skippedByIndex"),
            groups,
            Said(trace, "outbound"));
    }

    /// <summary>The <c>detail</c> of a row, or null where the core says nothing of either end.</summary>
    public static ConnectionDetail? ReadDetail(JsonElement row) =>
        J.Member(row, "detail") is { ValueKind: JsonValueKind.Object } detail
            ? new ConnectionDetail(
                Said(detail, "processPath"),
                J.MaybeNumber(detail, "pid"),
                Said(detail, "device"),
                Said(detail, "remoteIp"),
                Said(detail, "remoteGeo"))
            : null;

    /// <summary>The lines of the decision view. Only what is there is said.</summary>
    public static DecisionView Show(Strings strings, RouteTrace? trace, ConnectionDetail? detail)
    {
        var lines = new List<DecisionLine> { Plain(DecisionKind.Note, strings["connections.trace.title"]) };
        if (trace is null)
        {
            lines.Add(Plain(DecisionKind.Note, strings["connections.trace.none"]));
        }
        else
        {
            AddRules(lines, strings, trace);
            AddSteps(lines, strings, trace);
        }
        if (detail is not null)
        {
            AddDetail(lines, strings, detail);
        }
        return new DecisionView(lines);
    }

    private static string? Said(JsonElement value, string name) =>
        J.Text(value, name) is { Length: > 0 } text ? text : null;

    private static DecisionLine Plain(DecisionKind kind, string text) => new(kind, "", text, text);

    private static string Whole(long number) => number.ToString(CultureInfo.InvariantCulture);

    private static void AddRules(List<DecisionLine> lines, Strings strings, RouteTrace trace)
    {
        if (trace.Mode != "rule" && strings.Find("connections.trace.mode." + trace.Mode) is { } mode)
        {
            lines.Add(Plain(DecisionKind.Note, mode));
        }
        if (trace.Omitted > 0)
        {
            lines.Add(Plain(DecisionKind.Note, strings.Format("connections.trace.omitted", Whole(trace.Omitted))));
        }
        var unmatched = strings["connections.trace.unmatched"];
        foreach (var rule in trace.Checked)
        {
            var text = rule.Skipped ? $"{rule.Rule} · {strings["connections.trace.no_address"]}" : rule.Rule;
            lines.Add(new DecisionLine(DecisionKind.Checked, "", text, $"{unmatched} {text}"));
        }
        if (trace.SkippedByIndex > 0)
        {
            lines.Add(Plain(DecisionKind.Note, strings.Format("connections.trace.by_index", Whole(trace.SkippedByIndex))));
        }
        if (trace.Rule is not { } matched)
        {
            return;
        }
        var parts = new List<string> { strings["connections.trace.matched"], matched };
        if (trace.Final)
        {
            parts.Add(strings["connections.trace.final"]);
        }
        else
        {
            if (trace.RuleSet is { } set)
            {
                parts.Add(strings.Format("connections.trace.rule_set", set));
            }
            if (trace.Position is { } position)
            {
                parts.Add(strings.Format("connections.trace.position", Whole(position)));
            }
        }
        lines.Add(Plain(DecisionKind.Matched, string.Join(" · ", parts)));
    }

    private static void AddSteps(List<DecisionLine> lines, Strings strings, RouteTrace trace)
    {
        foreach (var step in trace.Groups)
        {
            var text = $"{step.Group} › {step.Picked}";
            if (step.Reason is { } reason && strings.Find("connections.trace.reason." + reason) is { } why)
            {
                text = $"{text} · {why}";
            }
            lines.Add(Plain(DecisionKind.Step, text));
        }
        if (trace.Outbound is { } outbound)
        {
            lines.Add(Plain(DecisionKind.Step, $"→ {outbound}"));
        }
    }

    private static void AddDetail(List<DecisionLine> lines, Strings strings, ConnectionDetail detail)
    {
        foreach (var (key, value) in new[]
        {
            ("connections.detail.process", detail.ProcessPath),
            ("connections.detail.pid", detail.Pid is { } pid ? Whole(pid) : null),
            ("connections.detail.device", detail.Device),
            ("connections.detail.remote", detail.RemoteIp),
            ("connections.detail.region", detail.RemoteGeo),
        })
        {
            if (value is not null)
            {
                lines.Add(new DecisionLine(DecisionKind.Detail, strings[key], value, $"{strings[key]} {value}"));
            }
        }
    }
}
