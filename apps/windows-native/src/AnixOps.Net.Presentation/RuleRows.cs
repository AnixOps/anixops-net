namespace AnixOps.Net.Presentation;

/// <summary>A row of the hit counts under the table: a rule, where it sends, how many connections it decided.</summary>
public sealed record HitRow(string Rule, string Target, string Count);

/// <summary>A row of the rule set table, every column already worded.</summary>
public sealed record RuleSetRow(string Name, string Source, string Entries, string Updated, string Status);

/// <summary>A row of a list with two values and a button that removes it (data lists, device names).</summary>
/// <param name="First">The name, or the address.</param>
/// <param name="Second">The URL, or the name.</param>
/// <param name="Key">What the core removes by.</param>
/// <param name="RemoveName">The remove button's name; it says which row it removes.</param>
public sealed record PairRow(string First, string Second, string Key, string RemoveName);

/// <summary>The rows the rules page's lists show, made from what the core answered.</summary>
public static class RuleRows
{
    /// <summary>The most rows of the hit counts.</summary>
    public const int MostHits = 8;

    /// <summary>The busiest rules, then the one that decides everything that no rule did.</summary>
    public static IReadOnlyList<HitRow> Hits(RuleHits hits)
    {
        var rows = hits.Busiest(MostHits).Select(hit => new HitRow(hit.Rule, hit.Target, RuleCommands.Count(hit.Hits))).ToList();
        if (hits.Final is { } final)
        {
            rows.Add(new HitRow(final.Rule, final.Target, RuleCommands.Count(final.Hits)));
        }
        return rows;
    }

    public static IReadOnlyList<RuleSetRow> Sets(RuleSets sets, Strings strings, ulong nowMs) =>
        sets.Sets
            .Select(set => new RuleSetRow(
                set.Name,
                set.SourceLabel(strings),
                RuleCommands.Count(set.Entries),
                set.UpdatedLabel(strings, nowMs),
                set.Status(strings)))
            .ToList();

    public static IReadOnlyList<PairRow> DataLists(IReadOnlyList<DataList> lists, Strings strings) =>
        lists.Select(list => new PairRow(list.Name, list.Url, list.Name, strings.Format("rules.row.remove", list.Name))).ToList();

    public static IReadOnlyList<PairRow> Devices(IReadOnlyList<DeviceName> devices, Strings strings) =>
        devices.Select(device => new PairRow(device.Address, device.Name, device.Address, strings.Format("rules.row.remove", device.Address))).ToList();
}
