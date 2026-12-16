using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>The group 「监测节点」 of the member list: read from the shared layer's <c>monitors</c>, drawn after the other
/// groups, folded unless a search found one, and counted nowhere.</summary>
public sealed class MeshMonitorsTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);

    private const string Row = """{"id":"m-9","name":"HealthCheckNode","state":"online","connection":"relay","hops":1,"transport":"udp","latencyMs":58}""";

    private static MeshMembers Members(string json) => MeshMembers.Read(JsonDocument.Parse(json).RootElement);

    private static MeshAnswers Answers(MeshMembers members) => new(
        MeshStatus.Read(JsonDocument.Parse("""{"available": true, "network": {"id": "office", "name": "office", "state": "joined", "engineRunning": true}}""").RootElement),
        MeshEntry.Read(JsonDocument.Parse("""{"available": true}""").RootElement),
        members,
        []);

    private static MeshMembersShown Shown(Strings strings, MeshMembers members, MeshQuery? query = null) =>
        MeshShown.Show(strings, MeshLink.Connected, false, Answers(members), false, query ?? new MeshQuery(), null).Members!;

    [Fact]
    public void TheMonitorsAreReadAsAGroupOfTheirOwn()
    {
        var members = Members($$$"""{"groupBy":"none","groups":[],"monitors":{"count":2,"matched":1,"open":false,"rows":[{{{Row}}}]}}""");
        var monitors = Assert.IsType<MeshGroup>(members.Monitors);
        Assert.Equal(2, monitors.Count);
        Assert.False(monitors.Open);
        Assert.Equal("m-9", Assert.Single(monitors.Rows).Id);
        Assert.Null(Members("""{"groupBy":"none","groups":[]}""").Monitors);
    }

    [Fact]
    public void TheGroupIsFoldedHasATitleAndACountAndStaysOutOfTheOtherGroups()
    {
        var members = Members($$$"""
            {"groupBy":"none","groups":[{"key":null,"count":1,"rows":[{"id":"m-1","name":"fra-border","state":"online","connection":"direct","address":"192.0.2.1/24"}]}],
             "monitors":{"count":1,"matched":1,"open":false,"rows":[{{{Row}}}]}}
            """);
        var shown = Shown(Chinese, members);
        Assert.Equal("fra-border", Assert.Single(Assert.Single(shown.Groups).Rows).Name);
        var monitors = Assert.IsType<MeshGroupShown>(shown.Monitors);
        Assert.Equal("监测节点", monitors.Title);
        Assert.Equal("1 台", monitors.Count);
        Assert.False(monitors.Open);
        Assert.Equal("HealthCheckNode", Assert.Single(monitors.Rows).Name);
        Assert.Equal("Monitor nodes", Shown(English, members).Monitors!.Title);
    }

    [Fact]
    public void ASearchThatFoundAMonitorOpensTheGroup()
    {
        var members = Members($$$"""{"groupBy":"none","groups":[],"monitors":{"count":1,"matched":1,"open":true,"rows":[{{{Row}}}]}}""");
        var shown = Shown(English, members, new MeshQuery { Search = "health" });
        Assert.True(shown.Monitors!.Open);
        Assert.Null(shown.Empty);
    }

    [Fact]
    public void AListOfOnlyMonitorsIsNotEmptyAndNoGroupIsMadeWithoutThem()
    {
        var only = Shown(English, Members($$$"""{"groupBy":"none","groups":[],"monitors":{"count":1,"matched":1,"open":false,"rows":[{{{Row}}}]}}"""));
        Assert.Null(only.Empty);
        Assert.Empty(only.Groups);
        var none = Shown(English, Members("""{"groupBy":"none","groups":[]}"""));
        Assert.Null(none.Monitors);
        Assert.Equal(English["mesh.members.empty"], none.Empty);
    }

    [Fact]
    public void TheDemoVariantAddsOneMonitorAndTheOthersDoNot()
    {
        Assert.Contains("monitors", MeshDemo.Variants);
        Assert.Equal("monitors", Launch.Parse(["--demo-mesh", "--mesh-variant", "monitors"]).MeshVariant);
        var demo = MeshDemo.Status(English, "monitors").GetProperty("members");
        var plain = MeshDemo.Status(English, null).GetProperty("members");
        Assert.Equal(plain.GetArrayLength() + 1, demo.GetArrayLength());
        var monitor = demo.EnumerateArray().Last();
        Assert.Equal("HealthCheckNode", monitor.GetProperty("name").GetString());
        Assert.False(monitor.TryGetProperty("address", out _));
        Assert.Equal("relay", monitor.GetProperty("connection").GetString());
        Assert.DoesNotContain(plain.EnumerateArray(), member => member.GetProperty("name").GetString() == "HealthCheckNode");
    }
}
