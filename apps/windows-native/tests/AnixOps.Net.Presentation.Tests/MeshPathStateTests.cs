using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>The state of a custom path as the paths view draws it: pending, active, first hop only, fallen back.</summary>
public sealed class MeshPathStateTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);

    private static MeshCustomShown Shown(Strings strings, string state, string? reason)
    {
        var reasonJson = reason is null ? "null" : $"\"{reason}\"";
        var answer = JsonDocument.Parse($$"""
            {"policy": "latency", "links": null, "custom": [{"id": "p-1", "targetKind": "subnet", "target": "192.168.20.0/24",
              "targetLabel": "192.168.20.0/24", "via": ["sha-host"], "state": "{{state}}", "reason": {{reasonJson}}, "unreachable": "sha-host"}]}
            """).RootElement;
        return Assert.Single(MeshPathsShown.From(strings, MeshPaths.Read(answer)).Custom);
    }

    [Fact]
    public void AFirstHopOnlyPathSaysWhichWaypointDoesNotForward()
    {
        var path = Shown(Chinese, "first_hop_only", "unsupported");
        Assert.Equal("仅保证第一跳", path.State);
        Assert.Equal(MeshTone.Warning, path.StateTone);
        Assert.Equal("sha-host 不支持按此路径转发", path.Problem);
        var relay = Shown(English, "first_hop_only", "not_relay");
        Assert.Equal("First hop only guaranteed", relay.State);
        Assert.Equal("sha-host does not forward on this path", relay.Problem);
    }

    [Fact]
    public void APendingPathIsNotCalledActive()
    {
        var path = Shown(Chinese, "pending", null);
        Assert.Equal("待确认", path.State);
        Assert.Equal(MeshTone.Neutral, path.StateTone);
        Assert.Null(path.Problem);
    }

    [Fact]
    public void AFallenBackPathSaysWhy()
    {
        var plain = Shown(English, "fallback", null);
        Assert.Equal("Fallen back", plain.State);
        Assert.Equal(MeshTone.Warning, plain.StateTone);
        Assert.Equal("sha-host unreachable", plain.Problem);
        Assert.Equal("Hop limit exceeded", Shown(English, "fallback", "hop_limit").Problem);
        Assert.Equal("No probe response from sha-host", Shown(English, "fallback", "no_echo").Problem);
        Assert.Equal("Confirmation with sha-host timed out", Shown(English, "fallback", "pending_timeout").Problem);
        Assert.Equal("sha-host unreachable", Shown(English, "fallback", "unreachable").Problem);
    }

    [Fact]
    public void AnActivePathIsActiveWithoutAProblem()
    {
        var path = Shown(Chinese, "active", null);
        Assert.Equal("生效", path.State);
        Assert.Equal(MeshTone.Good, path.StateTone);
        Assert.Null(path.Problem);
    }
}
