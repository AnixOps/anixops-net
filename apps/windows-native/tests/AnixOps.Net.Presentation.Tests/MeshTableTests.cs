using System.Text.Json.Nodes;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The members table's own memory and order, without a window: the columns as the user set them (N17), how they are
/// kept, how the header sorts (N16), and when a busy indicator shows (M15).
/// </summary>
public sealed class MeshTableTests
{
    private static List<MeshColumn> Order(MeshColumnLayout layout) => layout.Entries.Select(entry => entry.Column).ToList();

    private static string TemporaryFile() =>
        Path.Combine(Path.GetTempPath(), "anixops-net-mesh-table-" + Guid.NewGuid().ToString("N"), "nested", "mesh-tables.json");

    private static void Remove(string file)
    {
        var folder = Path.GetDirectoryName(Path.GetDirectoryName(file))!;
        if (Directory.Exists(folder))
        {
            Directory.Delete(folder, recursive: true);
        }
    }

    [Fact]
    public void TheStandardLayoutShowsEveryColumnInOrder()
    {
        var layout = MeshColumnLayout.Standard;
        Assert.Equal(MeshColumns.All, Order(layout));
        Assert.Equal(MeshColumns.All, layout.Shown.Select(entry => entry.Column).ToList());
        Assert.True(layout.IsStandard);
        Assert.All(layout.Entries, entry => Assert.Equal(MeshColumnWidth.Normal, entry.Width));
    }

    [Fact]
    public void ColumnsChangePlacesButTheLatencyStaysLast()
    {
        var layout = MeshColumnLayout.Standard.Shift(MeshColumn.Transport, earlier: true);
        Assert.Equal(new[] { MeshColumn.Address, MeshColumn.Transport, MeshColumn.Connection, MeshColumn.Latency }, Order(layout));
        Assert.False(layout.CanShift(MeshColumn.Connection, earlier: false));
        Assert.False(layout.CanShift(MeshColumn.Address, earlier: true));
        Assert.False(layout.CanShift(MeshColumn.Latency, earlier: true));
        Assert.Equal(MeshColumn.Latency, layout.Shift(MeshColumn.Latency, earlier: true).Entries[^1].Column);
        // A move that cannot be made leaves the layout as it is.
        Assert.Equal(layout, layout.Shift(MeshColumn.Connection, earlier: false));
    }

    [Fact]
    public void HidingAndWideningAColumnIsAChangeFromTheStandard()
    {
        var layout = MeshColumnLayout.Standard.WithVisible(MeshColumn.Transport, false).WithWidth(MeshColumn.Address, MeshColumnWidth.Wide);
        Assert.False(layout.IsStandard);
        Assert.Equal(3, layout.Shown.Count);
        Assert.DoesNotContain(layout.Shown, entry => entry.Column == MeshColumn.Transport);
        // A hidden column keeps its place and its width.
        Assert.False(layout.Entry(MeshColumn.Transport).Visible);
        Assert.Equal(MeshColumnWidth.Wide, layout.Entry(MeshColumn.Address).Width);
        Assert.Equal(190d, MeshColumns.Pixels(MeshColumn.Address, MeshColumnWidth.Wide));
        // The way back is the standard layout.
        Assert.True(MeshColumnLayout.Standard.IsStandard);
    }

    [Fact]
    public void TheWidthsGrowFromNarrowToWideForEveryColumn()
    {
        foreach (var column in MeshColumns.All)
        {
            var narrow = MeshColumns.Pixels(column, MeshColumnWidth.Narrow);
            var normal = MeshColumns.Pixels(column, MeshColumnWidth.Normal);
            var wide = MeshColumns.Pixels(column, MeshColumnWidth.Wide);
            Assert.True(narrow < normal && normal < wide, column.ToString());
        }
        // The standard widths are the ones the table had before the columns could be changed.
        Assert.Equal(new[] { 150d, 120d, 64d, 88d }, MeshColumns.All.Select(column => MeshColumns.Pixels(column, MeshColumnWidth.Normal)).ToArray());
    }

    [Fact]
    public void ALayoutSurvivesTheFile()
    {
        var layout = MeshColumnLayout.Standard
            .Shift(MeshColumn.Connection, earlier: true)
            .WithVisible(MeshColumn.Transport, false)
            .WithWidth(MeshColumn.Latency, MeshColumnWidth.Narrow);
        var written = layout.ToJson().ToJsonString();
        Assert.Equal(layout, MeshColumnLayout.FromJson(JsonNode.Parse(written)));
        Assert.Contains("\"id\":\"connection\"", written);
        Assert.Contains("\"width\":\"narrow\"", written);
    }

    [Fact]
    public void WhatTheFileGetsWrongIsReadAsTheStandard()
    {
        Assert.Equal(MeshColumnLayout.Standard, MeshColumnLayout.FromJson(null));
        Assert.Equal(MeshColumnLayout.Standard, MeshColumnLayout.FromJson(JsonNode.Parse("[1, 2]")));
        Assert.Equal(MeshColumnLayout.Standard, MeshColumnLayout.FromJson(JsonNode.Parse("""{"columns": 3}""")));

        var odd = MeshColumnLayout.FromJson(JsonNode.Parse("""
            {"columns": [
              {"id": "latency", "visible": false, "width": "huge"},
              {"id": "nonsense"},
              {"id": "transport"},
              {"id": "transport", "visible": false}
            ]}
            """));
        // The named columns first, the others after them in the standard order, and the latency last whatever the file says.
        Assert.Equal(new[] { MeshColumn.Transport, MeshColumn.Address, MeshColumn.Connection, MeshColumn.Latency }, Order(odd));
        Assert.False(odd.Entry(MeshColumn.Latency).Visible);
        Assert.Equal(MeshColumnWidth.Normal, odd.Entry(MeshColumn.Latency).Width);
        // A column named twice counts once, the first time.
        Assert.True(odd.Entry(MeshColumn.Transport).Visible);
    }

    [Fact]
    public void TheFileKeepsOtherTablesAndForgetsTheStandard()
    {
        var file = TemporaryFile();
        try
        {
            Assert.Equal(MeshColumnLayout.Standard, MeshTableStore.Load(file, "members"));

            var layout = MeshColumnLayout.Standard.WithVisible(MeshColumn.Address, false);
            Assert.True(MeshTableStore.Save(file, "members", layout));
            var subnets = MeshColumnLayout.StandardSubnets.WithVisible(MeshColumn.Region, false);
            Assert.True(MeshTableStore.Save(file, "subnets", subnets));
            Assert.Equal(layout, MeshTableStore.Load(file, "members"));

            // "Restore defaults" leaves no trace of the table, and none of the other one.
            Assert.True(MeshTableStore.Save(file, "members", MeshColumnLayout.Standard));
            Assert.Equal(MeshColumnLayout.Standard, MeshTableStore.Load(file, "members"));
            Assert.Equal(subnets, MeshTableStore.Load(file, "subnets"));
            var root = JsonNode.Parse(File.ReadAllText(file))!.AsObject();
            Assert.False(root.ContainsKey("members"));
        }
        finally
        {
            Remove(file);
        }
    }

    [Fact]
    public void AFileThatCannotBeReadIsTheStandardAndIsWrittenOver()
    {
        var file = TemporaryFile();
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(file)!);
            File.WriteAllText(file, "this is not json");
            Assert.Equal(MeshColumnLayout.Standard, MeshTableStore.Load(file, "members"));
            var layout = MeshColumnLayout.Standard.WithWidth(MeshColumn.Address, MeshColumnWidth.Narrow);
            Assert.True(MeshTableStore.Save(file, "members", layout));
            Assert.Equal(layout, MeshTableStore.Load(file, "members"));
            // Nothing to keep it in is not an error.
            Assert.False(MeshTableStore.Save(null, "members", layout));
            Assert.Equal(MeshColumnLayout.Standard, MeshTableStore.Load(null, "members"));
        }
        finally
        {
            Remove(file);
        }
    }

    [Fact]
    public void TheDefaultFileIsInTheUsersLocalApplicationData()
    {
        var file = MeshTableStore.DefaultFile();
        if (file is null)
        {
            return;
        }
        Assert.EndsWith("mesh-tables.json", file);
        Assert.StartsWith(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), file);
    }

    [Fact]
    public void EveryColumnHasNamesInTheCatalogue()
    {
        foreach (var strings in new[] { Strings.For(Strings.English), Strings.For(Strings.Chinese), Strings.For(Strings.TraditionalChinese) })
        {
            foreach (var column in MeshColumns.All.Concat(MeshColumns.Subnets))
            {
                Assert.NotEmpty(strings[MeshColumns.TitleKey(column)]);
            }
            foreach (var width in MeshColumns.Widths)
            {
                Assert.NotEmpty(strings[MeshColumns.TitleKey(width)]);
            }
            foreach (var key in new[] { "mesh.columns", "mesh.columns.visible", "mesh.columns.earlier", "mesh.columns.later", "mesh.columns.restore", "mesh.filter.clear", "mesh.sort.ascending", "mesh.sort.descending", "node.copied" })
            {
                Assert.NotEmpty(strings[key]);
            }
        }
    }

    [Fact]
    public void OnlyTheColumnsTheCoreCanSortBySortTheTable()
    {
        Assert.Equal("address", MeshColumns.Sort(MeshColumn.Address));
        Assert.Equal("latency", MeshColumns.Sort(MeshColumn.Latency));
        Assert.Null(MeshColumns.Sort(MeshColumn.Connection));
        Assert.Null(MeshColumns.Sort(MeshColumn.Transport));
        foreach (var column in MeshColumns.All)
        {
            if (MeshColumns.Sort(column) is { } id)
            {
                Assert.Contains(id, MeshQuery.Sorts);
            }
        }
        Assert.True(MeshColumns.Right(MeshColumn.Latency));
        Assert.False(MeshColumns.Movable(MeshColumn.Latency));
    }

    [Fact]
    public void TheSubnetsTableHasItsOwnColumnsAndStandard()
    {
        var layout = MeshColumnLayout.StandardSubnets;
        Assert.Equal(MeshColumns.Subnets, Order(layout));
        Assert.True(layout.IsStandard);
        Assert.NotEqual(MeshColumnLayout.Standard, layout);
        Assert.Equal(MeshColumnLayout.StandardSubnets, MeshColumnLayout.StandardFor("subnets"));
        Assert.Equal(MeshColumnLayout.Standard, MeshColumnLayout.StandardFor("members"));

        // They move among themselves, the latency stays last, and a change makes a layout that is not the standard.
        var moved = layout.Shift(MeshColumn.Region, earlier: true);
        Assert.Equal(new[] { MeshColumn.Type, MeshColumn.Region, MeshColumn.Advertiser, MeshColumn.Latency }, Order(moved));
        Assert.False(moved.IsStandard);
        Assert.False(layout.CanShift(MeshColumn.Latency, earlier: true));
        Assert.False(layout.CanShift(MeshColumn.Region, earlier: false));
        Assert.False(layout.WithWidth(MeshColumn.Type, MeshColumnWidth.Wide).IsStandard);

        // They give way in the order region, type, advertiser; the latency never.
        Assert.Equal(new[] { MeshColumn.Region, MeshColumn.Type, MeshColumn.Advertiser }, layout.DropOrder.ToArray());
        Assert.DoesNotContain(MeshColumn.Latency, layout.DropOrder);
        Assert.Equal(new[] { 130d, 150d, 110d, 88d }, MeshColumns.Subnets.Select(column => MeshColumns.Pixels(column, MeshColumnWidth.Normal)).ToArray());
        foreach (var column in MeshColumns.Subnets)
        {
            Assert.True(MeshColumns.Pixels(column, MeshColumnWidth.Narrow) < MeshColumns.Pixels(column, MeshColumnWidth.Normal));
            Assert.True(MeshColumns.Pixels(column, MeshColumnWidth.Normal) < MeshColumns.Pixels(column, MeshColumnWidth.Wide));
        }
    }

    [Fact]
    public void TheSubnetsLayoutIsKeptUnderTheSubnetsKeyAndNotTakenForTheMembers()
    {
        var file = TemporaryFile();
        try
        {
            Assert.Equal(MeshColumnLayout.StandardSubnets, MeshTableStore.Load(file, MeshTableStore.Subnets));
            var layout = MeshColumnLayout.StandardSubnets
                .Shift(MeshColumn.Advertiser, earlier: true)
                .WithVisible(MeshColumn.Region, false)
                .WithWidth(MeshColumn.Latency, MeshColumnWidth.Wide);
            Assert.True(MeshTableStore.Save(file, MeshTableStore.Subnets, layout));
            var root = JsonNode.Parse(File.ReadAllText(file))!.AsObject();
            Assert.True(root.ContainsKey("subnets"));
            Assert.False(root.ContainsKey("members"));
            Assert.Equal(layout, MeshTableStore.Load(file, MeshTableStore.Subnets));
            Assert.Equal(MeshColumnLayout.Standard, MeshTableStore.Load(file, MeshTableStore.Members));

            // The members' key does not disturb it, and restoring the defaults removes only the subnets' key.
            Assert.True(MeshTableStore.Save(file, MeshTableStore.Members, MeshColumnLayout.Standard.WithVisible(MeshColumn.Transport, false)));
            Assert.Equal(layout, MeshTableStore.Load(file, MeshTableStore.Subnets));
            Assert.True(MeshTableStore.Save(file, MeshTableStore.Subnets, MeshColumnLayout.StandardSubnets));
            root = JsonNode.Parse(File.ReadAllText(file))!.AsObject();
            Assert.False(root.ContainsKey("subnets"));
            Assert.True(root.ContainsKey("members"));
        }
        finally
        {
            Remove(file);
        }
    }

    [Fact]
    public void AColumnOfTheOtherTableInTheFileIsSkipped()
    {
        // The members' columns under the subnets' key (and the other way round) are not columns of that table.
        var odd = MeshColumnLayout.FromJson(JsonNode.Parse("""{"columns": [{"id": "address", "visible": false}, {"id": "region", "width": "wide"}]}"""), subnets: true);
        Assert.Equal(new[] { MeshColumn.Region, MeshColumn.Type, MeshColumn.Advertiser, MeshColumn.Latency }, Order(odd));
        Assert.Equal(MeshColumnWidth.Wide, odd.Entry(MeshColumn.Region).Width);
        var members = MeshColumnLayout.FromJson(JsonNode.Parse("""{"columns": [{"id": "region"}, {"id": "transport"}]}"""));
        Assert.Equal(new[] { MeshColumn.Transport, MeshColumn.Address, MeshColumn.Connection, MeshColumn.Latency }, Order(members));
        Assert.Equal(MeshColumnLayout.StandardSubnets, MeshColumnLayout.FromJson(null, subnets: true));
    }

    private static MeshSubnetRow Subnet(string cidr, string kind = "lan", string? advertiser = null, string? region = null, long? latency = null, string state = "ok") =>
        new(cidr, cidr, kind, null, null, false, null, [], region, advertiser, [], [], latency, null, state, "mesh", [], []);

    private static List<string> Names(IEnumerable<MeshSubnetRow> rows) => rows.Select(row => row.Cidr).ToList();

    [Fact]
    public void ASubnetPressSortsAndASecondPressReverses()
    {
        var sorting = new MeshSubnetSorting();
        Assert.Null(sorting.Id);
        var first = sorting.Press("latency");
        Assert.Equal(new MeshSubnetSorting("latency", false), first);
        Assert.Equal(new MeshSubnetSorting("latency", true), first.Press("latency"));
        Assert.Equal(new MeshSubnetSorting("latency", false), first.Press("latency").Press("latency"));
        Assert.Equal(new MeshSubnetSorting("type", false), first.Press("latency").Press("type"));
        // Every column of the table sorts.
        Assert.All(MeshColumns.Subnets, column => Assert.False(string.IsNullOrEmpty(MeshColumns.SubnetSort(column))));
    }

    [Fact]
    public void SubnetsSortNumericallyByAddressThenPrefix()
    {
        var english = Strings.For(Strings.English);
        var rows = new[]
        {
            Subnet("10.0.10.0/24"), Subnet("10.0.2.0/24"), Subnet("192.168.1.0/24"), Subnet("10.0.2.0/16"),
            Subnet("fd00::/8"), Subnet("9.255.0.0/16"), Subnet("2001:db8::/32"),
        };
        var up = new MeshSubnetSorting(MeshSubnetSorting.Subnet).Order(rows, english);
        Assert.Equal(new[] { "9.255.0.0/16", "10.0.2.0/16", "10.0.2.0/24", "10.0.10.0/24", "192.168.1.0/24", "2001:db8::/32", "fd00::/8" }, Names(up));
        var down = new MeshSubnetSorting(MeshSubnetSorting.Subnet, true).Order(rows, english);
        Assert.Equal(Names(up).AsEnumerable().Reverse().ToList(), Names(down));
        // No sorting keeps the core's order.
        Assert.Equal(Names(rows), Names(new MeshSubnetSorting().Order(rows, english)));
    }

    [Fact]
    public void SubnetsSortByLatencyAdvertiserAndTypeWithMissingValuesAndRefusedLast()
    {
        var english = Strings.For(Strings.English);
        var rows = new[]
        {
            Subnet("10.1.0.0/24", "external", advertiser: "node-b", latency: 40),
            Subnet("10.2.0.0/24", "lan"),
            Subnet("10.3.0.0/24", "summary", advertiser: "node-a", latency: 12),
            Subnet("203.0.113.0/24", "external", advertiser: "node-c", state: "refused"),
            Subnet("10.4.0.0/24", "external", advertiser: "node-a", latency: 90),
        };
        var latency = new MeshSubnetSorting("latency").Order(rows, english);
        Assert.Equal(new[] { "10.3.0.0/24", "10.1.0.0/24", "10.4.0.0/24", "10.2.0.0/24", "203.0.113.0/24" }, Names(latency));
        // Turned round: the missing value and the refused range stay at the end.
        var slowest = new MeshSubnetSorting("latency", true).Order(rows, english);
        Assert.Equal(new[] { "10.4.0.0/24", "10.1.0.0/24", "10.3.0.0/24", "10.2.0.0/24", "203.0.113.0/24" }, Names(slowest));

        var advertiser = new MeshSubnetSorting("advertiser").Order(rows, english);
        Assert.Equal(new[] { "10.3.0.0/24", "10.4.0.0/24", "10.1.0.0/24", "10.2.0.0/24", "203.0.113.0/24" }, Names(advertiser));

        // A LAN subnet has no type: it is at the end whichever way the types go; equal types keep the core's order.
        var type = new MeshSubnetSorting("type").Order(rows, english);
        Assert.Equal("10.2.0.0/24", Names(type)[3]);
        Assert.Equal(new[] { "10.1.0.0/24", "10.4.0.0/24" }, Names(type).Where(name => name is "10.1.0.0/24" or "10.4.0.0/24"));
        var typeBack = new MeshSubnetSorting("type", true).Order(rows, english);
        Assert.Equal("10.2.0.0/24", Names(typeBack)[3]);
        Assert.Equal("203.0.113.0/24", Names(typeBack)[4]);
        Assert.Equal(rows.Length, typeBack.Count);
    }

    [Fact]
    public void APressSortsAndASecondPressReverses()
    {
        var sorting = new MeshSorting();
        Assert.Equal(new MeshSorting("name", false), sorting);
        var again = sorting.Press("name");
        Assert.Equal(new MeshSorting("name", true), again);
        // A third press goes back to ascending.
        Assert.Equal(new MeshSorting("name", false), again.Press("name"));
        // Another column starts ascending, whatever the order was.
        Assert.Equal(new MeshSorting("latency", false), again.Press("latency"));
        // A choice in the sort menu is that order, ascending.
        Assert.Equal(new MeshSorting("address", false), MeshSorting.Choose("address"));
    }

    [Fact]
    public void ReversingKeepsTheRowsAndTurnsTheirOrderRound()
    {
        var rows = new[] { "a", "b", "c" };
        Assert.Equal(rows, new MeshSorting().Order(rows));
        Assert.Equal(new[] { "c", "b", "a" }, new MeshSorting("name", true).Order(rows));
        Assert.Empty(new MeshSorting("name", true).Order(Array.Empty<string>()));
    }

    [Fact]
    public void ABusyIndicatorAppearsAfter300MsAndStaysAtLeast400Ms()
    {
        var gate = new BusyGate();
        var start = new DateTime(2026, 1, 1, 12, 0, 0, DateTimeKind.Utc);
        Assert.False(gate.Pending);
        // Quick work shows nothing at all.
        Assert.False(gate.Update(true, start));
        Assert.True(gate.Pending);
        Assert.False(gate.Update(true, start.AddMilliseconds(299)));
        Assert.False(gate.Update(false, start.AddMilliseconds(299)));
        Assert.False(gate.Pending);

        // Work that takes longer shows it after 300 ms ...
        Assert.False(gate.Update(true, start));
        Assert.True(gate.Update(true, start.AddMilliseconds(300)));
        // ... and, once shown, it stays 400 ms from then even when the work ends.
        Assert.True(gate.Update(false, start.AddMilliseconds(350)));
        Assert.True(gate.Update(false, start.AddMilliseconds(699)));
        Assert.True(gate.Pending);
        Assert.False(gate.Update(false, start.AddMilliseconds(700)));
        Assert.False(gate.Pending);
    }

    [Fact]
    public void ANetworkThatIsStillJoiningWithNoMembersIsLoadingNotEmpty()
    {
        var snapshot = MeshDemo.Status(Strings.For(Strings.English), "joining");
        Assert.Contains("joining", MeshDemo.Variants);
        Assert.Equal("joining", snapshot.GetProperty("network").GetProperty("state").GetString());
        Assert.False(snapshot.TryGetProperty("members", out _));
        Assert.False(snapshot.TryGetProperty("self", out _));
        Assert.Equal("joining", Launch.Parse(["--demo-mesh", "--mesh-variant", "joining"]).MeshVariant);
    }
}
