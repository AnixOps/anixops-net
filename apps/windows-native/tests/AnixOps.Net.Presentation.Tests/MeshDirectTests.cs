using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// Why a member is reached directly or through a relay (<c>members[].direct</c>) and this device's NAT type
/// (<c>self.nat</c>): what is read from the snapshot and the sentences made of it, in Chinese, Traditional Chinese and
/// English. A kernel that does not give them shows nothing.
/// </summary>
public sealed class MeshDirectTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);
    private static readonly Strings Traditional = Strings.For(Strings.TraditionalChinese);
    private static readonly Strings[] Languages = [Chinese, Traditional, English];

    private static JsonElement Member(string direct)
    {
        using var document = JsonDocument.Parse("""{"id": "m-1", "name": "a", "direct": """ + direct + "}");
        return document.RootElement.Clone();
    }

    private static MeshDirect Read(string direct) => MeshDirect.Read(Member(direct))!;

    [Fact]
    public void ADirectObjectIsReadWithItsStateReasonFailuresAndMethod()
    {
        var waiting = Read("""{"state": "backoff", "reason": "punch_failed", "failures": 3, "method": null}""");
        Assert.Equal(new MeshDirect("backoff", "punch_failed", 3, null), waiting);
        var connected = Read("""{"state": "connected", "reason": null, "failures": 0, "method": "punch"}""");
        Assert.Equal(new MeshDirect("connected", null, 0, "punch"), connected);
        // A failure count that is missing or below zero reads as none.
        Assert.Equal(0, Read("""{"state": "trying"}""").Failures);
        Assert.Equal(0, Read("""{"state": "backoff", "failures": -4}""").Failures);
    }

    [Fact]
    public void NothingIsShownWhenTheKernelDoesNotSayOrSaysSomethingUnknown()
    {
        using var older = JsonDocument.Parse("""{"id": "m-1", "name": "a", "connection": "relay"}""");
        Assert.Null(MeshDirect.Read(older.RootElement));
        Assert.Empty(MeshDirect.Facts(English, older.RootElement));
        // Not an object, no state, or a state of a later version: no line, and no error.
        foreach (var direct in new[] { "null", "3", "\"x\"", "{}", """{"state": ""}""", """{"state": "paused"}""" })
        {
            Assert.Empty(MeshDirect.Facts(English, Member(direct)));
        }
        Assert.Null(MeshDirect.StateText(English, new MeshDirect("paused", null, 0, null)));
    }

    [Fact]
    public void EveryStateHasASentenceInEveryLanguage()
    {
        foreach (var strings in Languages)
        {
            Assert.Equal(strings["mesh.direct.connected"], MeshDirect.StateText(strings, new MeshDirect("connected", null, 0, null)));
            Assert.Equal(strings["mesh.direct.connected"], MeshDirect.StateText(strings, new MeshDirect("connected", null, 0, "other")));
            Assert.Equal(strings["mesh.direct.connected_listener"], MeshDirect.StateText(strings, new MeshDirect("connected", null, 0, "listener")));
            Assert.Equal(strings["mesh.direct.connected_punch"], MeshDirect.StateText(strings, new MeshDirect("connected", null, 0, "punch")));
            Assert.Equal(strings["mesh.direct.trying"], MeshDirect.StateText(strings, new MeshDirect("trying", null, 0, null)));
            Assert.Equal(strings["mesh.direct.disabled"], MeshDirect.StateText(strings, new MeshDirect("disabled", "peer_disable_p2p", 0, null)));
            Assert.Equal(strings["mesh.direct.not_attempted"], MeshDirect.StateText(strings, new MeshDirect("not_attempted", "on_demand_idle", 0, null)));
            Assert.Equal(strings["mesh.direct.backoff_wait"], MeshDirect.StateText(strings, new MeshDirect("backoff", null, 0, null)));
            Assert.Equal(strings.Format("mesh.direct.backoff", 3L), MeshDirect.StateText(strings, new MeshDirect("backoff", null, 3, null)));
        }
        Assert.Equal("Waiting to retry (failure 3)", MeshDirect.StateText(English, new MeshDirect("backoff", null, 3, null)));
        Assert.Equal("等待重试（第 3 次失败）", MeshDirect.StateText(Chinese, new MeshDirect("backoff", null, 3, null)));
        Assert.Equal("等待重試（第 3 次失敗）", MeshDirect.StateText(Traditional, new MeshDirect("backoff", null, 3, null)));
        Assert.Equal("已直连（打洞）", MeshDirect.StateText(Chinese, new MeshDirect("connected", null, 0, "punch")));
    }

    [Fact]
    public void TheReasonsAreSaidOnlyWhereTheyExplainWhyThereIsNoDirectLink()
    {
        foreach (var strings in Languages)
        {
            foreach (var (state, reason) in new[]
            {
                ("disabled", "peer_disable_p2p"),
                ("disabled", "symmetric_nat"),
                ("backoff", "punch_failed"),
                ("backoff", "no_candidates"),
                ("backoff", "nat_unknown"),
                ("not_attempted", "on_demand_idle"),
            })
            {
                Assert.Equal(strings["mesh.direct.reason." + reason], MeshDirect.ReasonText(strings, new MeshDirect(state, reason, 1, null)));
            }
        }
        Assert.Equal("The member does not accept direct connections", MeshDirect.ReasonText(English, new MeshDirect("disabled", "peer_disable_p2p", 0, null)));
        Assert.Equal("双方都在对称 NAT 后", MeshDirect.ReasonText(Chinese, new MeshDirect("disabled", "symmetric_nat", 0, null)));
        Assert.Equal("打洞失败", MeshDirect.ReasonText(Chinese, new MeshDirect("backoff", "punch_failed", 1, null)));
        // A reason without a sentence, and a reason on a state that has nothing to explain, are left out.
        Assert.Null(MeshDirect.ReasonText(English, new MeshDirect("backoff", "all_candidates_failed", 2, null)));
        Assert.Null(MeshDirect.ReasonText(English, new MeshDirect("backoff", null, 2, null)));
        Assert.Null(MeshDirect.ReasonText(English, new MeshDirect("connected", "punch_failed", 0, null)));
        Assert.Null(MeshDirect.ReasonText(English, new MeshDirect("trying", "no_candidates", 0, null)));
    }

    [Fact]
    public void ThePaneOfAMemberGetsTheDirectLineAndItsReason()
    {
        var waiting = MeshDirect.Facts(English, Member("""{"state": "backoff", "reason": "punch_failed", "failures": 2, "method": null}"""));
        Assert.Equal(["direct", "direct_reason"], waiting.Select(fact => fact.Key));
        Assert.Equal("Direct connection", waiting[0].Label);
        Assert.Equal("Waiting to retry (failure 2)", waiting[0].Value);
        Assert.Equal("Reason", waiting[1].Label);
        Assert.Equal("Hole punching failed", waiting[1].Value);
        var connected = Assert.Single(MeshDirect.Facts(English, Member("""{"state": "connected", "method": "listener"}""")));
        Assert.Equal("Connected directly (listening port)", connected.Value);
    }

    [Fact]
    public void TheDemoShowsEveryKindOfConnectedAndOneWaitingMember()
    {
        var status = MeshDemo.Status(English, null);
        var members = status.GetProperty("members").EnumerateArray().ToList();
        var lines = members.ToDictionary(
            member => member.GetProperty("name").GetString()!,
            member => string.Join(" / ", MeshDirect.Facts(English, member).Select(fact => fact.Value)));
        Assert.Equal("Connected directly (listening port)", lines["fra-border"]);
        Assert.Equal("Waiting to retry (failure 2) / Hole punching failed", lines["ams-gw"]);
        Assert.Equal("Connected directly (hole punching)", lines["lon-host"]);
    }

    [Fact]
    public void AMemberPaneCarriesTheLineBetweenTheRouteSelectionAndTheLatency()
    {
        var status = MeshStatus.Read(MeshDemo.Status(English, null));
        var rows = MeshMembers.Read(DemoRows(status)).Groups.SelectMany(group => group.Rows).ToList();
        var relayed = rows.First(row => row.Name == "ams-gw");
        var detail = MeshDetailShown.ForMember(English, relayed, status);
        var path = detail.Sections.Single(section => section.Key == "path");
        Assert.Equal(["connection", "path_state", "direct", "direct_reason", "latency"], path.Facts.Select(fact => fact.Key));
    }

    private static JsonElement DemoRows(MeshStatus status)
    {
        // The rows the shared layer would make of the demo members: only what the pane reads.
        var rows = status.Raw.GetProperty("members").EnumerateArray()
            .Select(member => new
            {
                id = member.GetProperty("id").GetString(),
                name = member.GetProperty("name").GetString(),
                state = member.GetProperty("state").GetString(),
                connection = member.GetProperty("connection").GetString(),
                hops = member.GetProperty("hops").GetInt32(),
                latencyMs = member.GetProperty("latencyMs").GetInt32(),
            })
            .ToList();
        return JsonSerializer.SerializeToElement(new { groupBy = "none", groups = new[] { new { key = (string?)null, count = rows.Count, open = true, rows } } });
    }

    [Fact]
    public void TheNatTypeIsNamedAndAnUnknownOneIsLeftOut()
    {
        foreach (var strings in Languages)
        {
            foreach (var type in new[] { "open", "cone", "symmetric", "unknown" })
            {
                Assert.Equal(strings["mesh.nat." + type], MeshDirect.NatText(strings, type));
            }
        }
        Assert.Equal("Public", MeshDirect.NatText(English, "open"));
        Assert.Equal("锥形", MeshDirect.NatText(Chinese, "cone"));
        Assert.Equal("對稱", MeshDirect.NatText(Traditional, "symmetric"));
        Assert.Null(MeshDirect.NatText(English, "double"));
        Assert.Null(MeshDirect.NatText(English, null));
    }

    [Fact]
    public void ThePageOfThisDeviceShowsTheNatTypeAfterTheListeningPortsAndNothingWithoutIt()
    {
        foreach (var strings in Languages)
        {
            var own = MeshOwnShown.From(strings, MeshOwn.Read(MeshDemo.Status(strings, null)), null, null)!;
            var nat = own.Running.Single(line => line.Key == "nat");
            Assert.Equal(strings["mesh.nat"], nat.Label);
            Assert.Equal(strings["mesh.nat.cone"], nat.Value);
            Assert.Equal(["listen", "nat"], own.Running.Take(2).Select(line => line.Key));
        }
        using var older = JsonDocument.Parse("""{"self": {"name": "a", "listen": [{"transport": "tcp", "port": 11010}]}}""");
        Assert.DoesNotContain(MeshOwnShown.From(English, MeshOwn.Read(older.RootElement), null, null)!.Running, line => line.Key == "nat");
        // A type of a later version is not shown either.
        using var later = JsonDocument.Parse("""{"self": {"name": "a", "nat": {"type": "double"}}}""");
        Assert.DoesNotContain(MeshOwnShown.From(English, MeshOwn.Read(later.RootElement), null, null)!.Running, line => line.Key == "nat");
    }
}
