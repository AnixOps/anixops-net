using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>A column of the members table after the member's own (the name column is always first and cannot be hidden).</summary>
public enum MeshColumn
{
    /// <summary>The virtual address.</summary>
    Address,

    /// <summary>How the member is reached.</summary>
    Connection,

    /// <summary>TCP or UDP.</summary>
    Transport,

    /// <summary>The latency; always last.</summary>
    Latency,
}

/// <summary>How wide a column is (N17): the user's choice among three widths.</summary>
public enum MeshColumnWidth
{
    /// <summary>Narrower than the standard.</summary>
    Narrow,

    /// <summary>The standard width.</summary>
    Normal,

    /// <summary>Wider than the standard.</summary>
    Wide,
}

/// <summary>What is fixed about each column: its name in the settings file and the catalogue, its widths, whether it sorts.</summary>
public static class MeshColumns
{
    /// <summary>Every column, in the standard order.</summary>
    public static IReadOnlyList<MeshColumn> All { get; } = [MeshColumn.Address, MeshColumn.Connection, MeshColumn.Transport, MeshColumn.Latency];

    /// <summary>The widths, narrowest first.</summary>
    public static IReadOnlyList<MeshColumnWidth> Widths { get; } = [MeshColumnWidth.Narrow, MeshColumnWidth.Normal, MeshColumnWidth.Wide];

    /// <summary>The order in which columns give way when the card is too narrow for all of them (the first goes first).
    /// The latency never goes.</summary>
    public static IReadOnlyList<MeshColumn> DropOrder { get; } = [MeshColumn.Transport, MeshColumn.Address, MeshColumn.Connection];

    /// <summary>The name in the settings file.</summary>
    public static string Id(MeshColumn column) => column switch
    {
        MeshColumn.Address => "address",
        MeshColumn.Connection => "connection",
        MeshColumn.Transport => "transport",
        _ => "latency",
    };

    /// <summary>The column with this name in the settings file, or null.</summary>
    public static MeshColumn? FromId(string? id) =>
        All.Cast<MeshColumn?>().FirstOrDefault(column => Id(column!.Value) == id);

    /// <summary>The catalogue key of the column's name.</summary>
    public static string TitleKey(MeshColumn column) => column switch
    {
        MeshColumn.Address => "mesh.address",
        MeshColumn.Connection => "mesh.column.connection",
        MeshColumn.Transport => "mesh.column.transport",
        _ => "mesh.column.latency",
    };

    /// <summary>What the list is sorted by (a <see cref="MeshQuery.Sorts"/> value) when the column's name is pressed, or
    /// null for a column the core cannot sort by.</summary>
    public static string? Sort(MeshColumn column) => column switch
    {
        MeshColumn.Address => "address",
        MeshColumn.Latency => "latency",
        _ => null,
    };

    /// <summary>Numbers stand against the right edge.</summary>
    public static bool Right(MeshColumn column) => column == MeshColumn.Latency;

    /// <summary>Whether the column can change places with its neighbours (the latency stays last).</summary>
    public static bool Movable(MeshColumn column) => column != MeshColumn.Latency;

    /// <summary>The name of a width in the settings file.</summary>
    public static string Id(MeshColumnWidth width) => width switch
    {
        MeshColumnWidth.Narrow => "narrow",
        MeshColumnWidth.Wide => "wide",
        _ => "normal",
    };

    /// <summary>The width with this name, or null.</summary>
    public static MeshColumnWidth? WidthFromId(string? id) =>
        Widths.Cast<MeshColumnWidth?>().FirstOrDefault(width => Id(width!.Value) == id);

    /// <summary>The catalogue key of a width's name.</summary>
    public static string TitleKey(MeshColumnWidth width) => width switch
    {
        MeshColumnWidth.Narrow => "mesh.columns.narrow",
        MeshColumnWidth.Wide => "mesh.columns.wide",
        _ => "mesh.columns.normal",
    };

    /// <summary>The width of the column in device-independent pixels.</summary>
    public static double Pixels(MeshColumn column, MeshColumnWidth width)
    {
        var (narrow, normal, wide) = column switch
        {
            MeshColumn.Address => (120d, 150d, 190d),
            MeshColumn.Connection => (96d, 120d, 160d),
            MeshColumn.Transport => (52d, 64d, 88d),
            _ => (72d, 88d, 112d),
        };
        return width switch
        {
            MeshColumnWidth.Narrow => narrow,
            MeshColumnWidth.Wide => wide,
            _ => normal,
        };
    }
}

/// <summary>One column as the user set it.</summary>
/// <param name="Column">Which column.</param>
/// <param name="Visible">Whether it is shown.</param>
/// <param name="Width">How wide.</param>
public sealed record MeshColumnEntry(MeshColumn Column, bool Visible, MeshColumnWidth Width);

/// <summary>
/// The columns of the members table after the member's, as the user set them (N17): which are shown, in what order and
/// how wide. The page draws what this says; the menu of the columns changes it; "Restore defaults" is
/// <see cref="Standard"/>. A layout never changes: every change makes a new one.
/// </summary>
public sealed class MeshColumnLayout : IEquatable<MeshColumnLayout>
{
    private readonly MeshColumnEntry[] entries;

    private MeshColumnLayout(IEnumerable<MeshColumnEntry> entries) => this.entries = entries.ToArray();

    /// <summary>The columns as they are before the user changes anything.</summary>
    public static MeshColumnLayout Standard { get; } =
        new(MeshColumns.All.Select(column => new MeshColumnEntry(column, true, MeshColumnWidth.Normal)));

    /// <summary>Every column, shown or not, in order.</summary>
    public IReadOnlyList<MeshColumnEntry> Entries => entries;

    /// <summary>The columns that are shown, in order.</summary>
    public IReadOnlyList<MeshColumnEntry> Shown => entries.Where(entry => entry.Visible).ToList();

    /// <summary>Whether this is <see cref="Standard"/>.</summary>
    public bool IsStandard => Equals(Standard);

    /// <summary>The setting of a column.</summary>
    public MeshColumnEntry Entry(MeshColumn column) =>
        entries.FirstOrDefault(entry => entry.Column == column) ?? new MeshColumnEntry(column, true, MeshColumnWidth.Normal);

    /// <summary>The layout with the column shown or hidden.</summary>
    public MeshColumnLayout WithVisible(MeshColumn column, bool visible) =>
        new(entries.Select(entry => entry.Column == column ? entry with { Visible = visible } : entry));

    /// <summary>The layout with the column's width changed.</summary>
    public MeshColumnLayout WithWidth(MeshColumn column, MeshColumnWidth width) =>
        new(entries.Select(entry => entry.Column == column ? entry with { Width = width } : entry));

    /// <summary>Whether the column has a neighbour to change places with on that side.</summary>
    public bool CanShift(MeshColumn column, bool earlier)
    {
        var place = Array.FindIndex(entries, entry => entry.Column == column);
        if (place < 0 || !MeshColumns.Movable(column))
        {
            return false;
        }
        return earlier ? place > 0 : place + 1 < entries.Length && MeshColumns.Movable(entries[place + 1].Column);
    }

    /// <summary>The layout with the column one place earlier or later; the same layout where it cannot go.</summary>
    public MeshColumnLayout Shift(MeshColumn column, bool earlier)
    {
        if (!CanShift(column, earlier))
        {
            return this;
        }
        var place = Array.FindIndex(entries, entry => entry.Column == column);
        var other = earlier ? place - 1 : place + 1;
        var moved = (MeshColumnEntry[])entries.Clone();
        (moved[place], moved[other]) = (moved[other], moved[place]);
        return new MeshColumnLayout(moved);
    }

    /// <summary>The settings as they are written to the file.</summary>
    public JsonNode ToJson()
    {
        var list = new JsonArray();
        foreach (var entry in entries)
        {
            list.Add(new JsonObject
            {
                ["id"] = MeshColumns.Id(entry.Column),
                ["visible"] = entry.Visible,
                ["width"] = MeshColumns.Id(entry.Width),
            });
        }
        return new JsonObject { ["columns"] = list };
    }

    /// <summary>
    /// Reads the settings. What is not understood is left as it is in <see cref="Standard"/>: a column that is not named
    /// keeps its place after the named ones, an unknown name or width is skipped, a column named twice counts once, and
    /// the latency is put back at the end.
    /// </summary>
    public static MeshColumnLayout FromJson(JsonNode? value)
    {
        if (value is not JsonObject root || root["columns"] is not JsonArray list)
        {
            return Standard;
        }
        var read = new List<MeshColumnEntry>();
        foreach (var item in list)
        {
            if (item is not JsonObject entry
                || Text(entry["id"]) is not { } name
                || MeshColumns.FromId(name) is not { } column
                || read.Any(known => known.Column == column))
            {
                continue;
            }
            var visible = entry["visible"] is JsonValue shown && shown.TryGetValue<bool>(out var flag) ? flag : true;
            var width = MeshColumns.WidthFromId(Text(entry["width"])) ?? MeshColumnWidth.Normal;
            read.Add(new MeshColumnEntry(column, visible, width));
        }
        foreach (var entry in Standard.entries)
        {
            if (read.All(known => known.Column != entry.Column))
            {
                read.Add(entry);
            }
        }
        // The latency stays last whatever the file says.
        var latency = read.FindIndex(entry => entry.Column == MeshColumn.Latency);
        if (latency >= 0)
        {
            var last = read[latency];
            read.RemoveAt(latency);
            read.Add(last);
        }
        return new MeshColumnLayout(read);
    }

    private static string? Text(JsonNode? node) =>
        node is JsonValue value && value.TryGetValue<string>(out var text) ? text : null;

    /// <inheritdoc />
    public bool Equals(MeshColumnLayout? other) => other is not null && entries.SequenceEqual(other.entries);

    /// <inheritdoc />
    public override bool Equals(object? obj) => Equals(obj as MeshColumnLayout);

    /// <inheritdoc />
    public override int GetHashCode() => entries.Aggregate(0, (hash, entry) => HashCode.Combine(hash, entry));
}

/// <summary>
/// Where the tables' layouts are kept: one settings file (<c>mesh-tables.json</c> under the user's local application data,
/// beside the app's other per-user files) with one entry per table. The standard layout is written as an absence, so that
/// "Restore defaults" leaves no trace. A folder that cannot be written is not worth a message: the table keeps working and
/// the setting is not kept.
/// </summary>
public static class MeshTableStore
{
    /// <summary>The name of the members table in the file.</summary>
    public const string Members = "members";

    /// <summary>The settings file, or null when the user has no local application data folder.</summary>
    public static string? DefaultFile()
    {
        var folder = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return string.IsNullOrEmpty(folder) ? null : Path.Combine(folder, "AnixOps Net", "mesh-tables.json");
    }

    /// <summary>The layout of a table kept in <paramref name="file"/>; the standard one when there is none or it cannot be read.</summary>
    public static MeshColumnLayout Load(string? file, string table)
    {
        if (file is null)
        {
            return MeshColumnLayout.Standard;
        }
        try
        {
            return Root(file)[table] is { } node ? MeshColumnLayout.FromJson(node) : MeshColumnLayout.Standard;
        }
        catch (Exception problem) when (problem is IOException or UnauthorizedAccessException or JsonException)
        {
            return MeshColumnLayout.Standard;
        }
    }

    /// <summary>Writes the layout of a table into <paramref name="file"/>, leaving the other tables in it as they are.</summary>
    /// <returns>Whether it was written.</returns>
    public static bool Save(string? file, string table, MeshColumnLayout layout)
    {
        if (file is null)
        {
            return false;
        }
        try
        {
            var root = Root(file);
            if (layout.IsStandard)
            {
                root.Remove(table);
            }
            else
            {
                root[table] = layout.ToJson();
            }
            if (Path.GetDirectoryName(file) is { Length: > 0 } folder)
            {
                Directory.CreateDirectory(folder);
            }
            File.WriteAllText(file, root.ToJsonString(new JsonSerializerOptions { WriteIndented = true }));
            return true;
        }
        catch (Exception problem) when (problem is IOException or UnauthorizedAccessException or JsonException)
        {
            return false;
        }
    }

    // The file's object, or an empty one when there is no file or it holds something else.
    private static JsonObject Root(string file)
    {
        if (!File.Exists(file))
        {
            return new JsonObject();
        }
        try
        {
            return JsonNode.Parse(File.ReadAllText(file)) as JsonObject ?? new JsonObject();
        }
        catch (JsonException)
        {
            return new JsonObject();
        }
    }
}

/// <summary>
/// The order of the members list as the table's header sets it (N16): pressing a column's name sorts by it, pressing it
/// again reverses the order. The core sorts ascending; the reversal is the page's, within each group.
/// </summary>
/// <param name="Id">What the core is asked to sort by (a <see cref="MeshQuery.Sorts"/> value).</param>
/// <param name="Descending">Whether the order is turned round.</param>
public sealed record MeshSorting(string Id = "name", bool Descending = false)
{
    /// <summary>What a press of the name of the column that sorts by <paramref name="id"/> does: sort by it, or turn the
    /// order round when the table already is sorted by it.</summary>
    public MeshSorting Press(string id) => new(id, Id == id && !Descending);

    /// <summary>What a choice in the sort menu does: that order, ascending.</summary>
    public static MeshSorting Choose(string id) => new(id);

    /// <summary>The rows in the order the header shows.</summary>
    public IReadOnlyList<T> Order<T>(IReadOnlyList<T> rows) => Descending ? rows.Reverse().ToList() : rows;
}

/// <summary>
/// Decides when a busy indicator is shown (M15): only once the work has taken 300 ms, and once shown, for at least 400 ms,
/// so quick work does not flicker.
/// </summary>
public sealed class BusyGate
{
    /// <summary>How long the work takes before the indicator appears.</summary>
    public static readonly TimeSpan Delay = TimeSpan.FromMilliseconds(300);

    /// <summary>How long the indicator stays once it has appeared.</summary>
    public static readonly TimeSpan Hold = TimeSpan.FromMilliseconds(400);

    private DateTime? since;
    private DateTime? shownAt;

    /// <summary>Whether the gate still has something to decide: the work is waited for, or the indicator is held.</summary>
    public bool Pending => since is not null || shownAt is not null;

    /// <summary>Tells the gate whether the work is going on at <paramref name="now"/>; returns whether the indicator shows.</summary>
    public bool Update(bool busy, DateTime now)
    {
        if (busy)
        {
            since ??= now;
            if (shownAt is null && now - since >= Delay)
            {
                shownAt = now;
            }
            return shownAt is not null;
        }
        since = null;
        if (shownAt is { } at && now - at < Hold)
        {
            return true;
        }
        shownAt = null;
        return false;
    }
}
