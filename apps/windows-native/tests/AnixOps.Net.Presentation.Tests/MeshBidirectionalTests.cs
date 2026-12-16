using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>Bidirectional custom paths and the waypoint setting: what an answer of the shared layer (<c>view.mesh_bidirectional</c>, whose samples
/// are crates/client-view/fixtures/mesh_bidirectional.json) is drawn as, and what the path list and the setting send.</summary>
public sealed class MeshBidirectionalTests
{
    // 10.144.x.x in these tests are mesh virtual addresses (the mesh network's own range), not addresses of a real host.
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);

    private static MeshPathsShown Paths(string state)
    {
        var row = new MeshCustomRow("p-1", "subnet", "192.0.2.0/24", null, ["fra-gw"], state, null);
        return MeshPathsShown.From(English, new MeshPaths("latency", null, [row]));
    }

    private static JsonElement Parse(string json) => JsonDocument.Parse(json).RootElement.Clone();

    private static JsonElement Waypoint(string setting, bool can) =>
        Parse("{\"canEdit\": " + (can ? "true" : "false") + ", \"canSetWaypoint\": " + (can ? "true" : "false") + ", \"rows\": [], \"waypoint\": " + setting + "}");

    [Fact]
    public void AnActiveBidirectionalPathIsMarkedAndSaysItIsInEffect()
    {
        var answer = Parse("""{"canEdit": true, "canSetWaypoint": true, "rows": [{"id": "p-1", "state": "active", "stateKey": "mesh.path.bidirectional_active", "tone": "good", "problem": null, "consequence": null, "destinations": [], "untracked": null, "locked": null}]}""");
        var shown = MeshBidirectional.Read(answer).Apply(English, Paths("active"));
        var path = Assert.Single(shown.Custom);
        Assert.Equal(English["mesh.path.bidirectional_active"], path.State);
        Assert.Equal(MeshTone.Good, path.StateTone);
        Assert.Contains(English["mesh.path.bidirectional"], path.Detail);
    }

    [Fact]
    public void AFallenBackPathNeverReadsAsInEffect()
    {
        var answer = Parse("""{"canEdit": true, "canSetWaypoint": true, "rows": [{"id": "p-1", "state": "fallback", "stateKey": "mesh.path.bidirectional_fallback", "tone": "warning", "problem": {"key": "mesh.path.bidirectional_denied", "member": "ams-gw"}, "consequence": "mesh.path.bidirectional_default", "destinations": [], "untracked": null, "locked": null}]}""");
        var path = Assert.Single(MeshBidirectional.Read(answer).Apply(Chinese, Paths("fallback")).Custom);
        Assert.Equal(Chinese["mesh.path.bidirectional_fallback"], path.State);
        Assert.Equal(MeshTone.Warning, path.StateTone);
        Assert.False(string.IsNullOrEmpty(path.Problem));
        Assert.Contains(Chinese["mesh.path.bidirectional_default"], path.Problem);
    }

    [Fact]
    public void EachDestinationResultSaysUnavailableAndWhatBecomesOfNewConnections()
    {
        var answer = Parse("""{"canEdit": true, "canSetWaypoint": true, "rows": [{"id": "p-1", "state": "mixed", "stateKey": "mesh.path.mixed", "tone": "neutral", "problem": null, "consequence": null, "destinations": [{"gateway": "fra-gw", "active": 0, "fallback": 2, "problems": [{"key": "mesh.path.bidirectional_capacity", "member": "fra-gw", "state": "mesh.path.bidirectional_fallback", "consequence": "mesh.path.bidirectional_rejected", "count": 2}]}, {"gateway": "ams-gw", "active": 0, "fallback": 1, "problems": [{"key": null, "member": null, "state": "mesh.path.bidirectional_fallback", "consequence": "mesh.path.bidirectional_default", "count": 1}]}], "untracked": null, "locked": null}]}""");
        var path = Assert.Single(MeshBidirectional.Read(answer).Apply(Chinese, Paths("active")).Custom);
        Assert.Contains(Chinese["mesh.path.bidirectional_fallback"], path.Problem);
        Assert.Contains(Chinese["mesh.path.bidirectional_rejected"], path.Problem);
        Assert.Contains(Chinese["mesh.path.bidirectional_default"], path.Problem);
    }

    [Fact]
    public void ThePathDetailCarriesTheSourceReplyAndMtuNotes()
    {
        var answer = Parse("""{"canEdit": true, "canSetWaypoint": true, "rows": [{"id": "p-1", "state": "active", "stateKey": "mesh.path.bidirectional_active", "tone": "good", "problem": null, "consequence": null, "destinations": [], "untracked": null, "locked": null, "notes": ["mesh.path.bidirectional_source", "mesh.path.bidirectional_bridge", "mesh.path.bidirectional_reply", "mesh.path.bidirectional_mtu"]}]}""");
        var path = Assert.Single(MeshBidirectional.Read(answer).Apply(Chinese, Paths("active")).Custom);
        foreach (var key in new[] { "source", "bridge", "reply", "mtu" })
        {
            Assert.Contains(Chinese["mesh.path.bidirectional_" + key], path.Note);
        }
        var bare = Parse("""{"canEdit": true, "canSetWaypoint": true, "rows": [{"id": "p-1", "state": "active", "stateKey": "mesh.path.bidirectional_active", "tone": "good", "problem": null, "consequence": null, "destinations": [], "untracked": null, "locked": null}]}""");
        Assert.Null(Assert.Single(MeshBidirectional.Read(bare).Apply(Chinese, Paths("active")).Custom).Note);
    }

    [Fact]
    public void AnEngineWithoutTheFeatureKeepsThePathAndSaysSo()
    {
        var answer = Parse("""{"canEdit": false, "canSetWaypoint": false, "rows": [{"id": "p-1", "state": "active", "stateKey": "mesh.path.bidirectional_active", "tone": "good", "problem": null, "consequence": null, "destinations": [], "untracked": null, "locked": "mesh.path.bidirectional_locked"}]}""");
        var read = MeshBidirectional.Read(answer);
        Assert.False(read.CanEdit);
        var path = Assert.Single(read.Apply(Chinese, Paths("active")).Custom);
        Assert.Contains("当前内核不支持双向路径", path.Problem);
    }

    [Fact]
    public void ThePathListKeepsTheFlagAndWritesItOffForAPathThatHadIt()
    {
        var status = Parse("""
            {"self": {"id": "m-self", "address": "10.144.144.5/24"},
             "members": [{"id": "m-1", "address": "10.144.144.1/24"}, {"id": "m-3", "address": "10.144.144.3/24"}],
             "paths": [
               {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "bidirectional": true},
               {"id": "p-2", "target": {"peer": "m-3"}, "via": ["m-1"]}]}
            """);
        var kept = MeshPathEditing.Routing(status)!;
        Assert.True(kept[0].GetProperty("bidirectional").GetBoolean());
        Assert.False(kept[1].TryGetProperty("bidirectional", out _));
        var off = MeshPathEditing.Routing(status, null, new MeshPathDraft(false, "192.0.2.0/24", ["m-1"], false))!;
        Assert.Equal(2, off.Count);
        var turned = off.First(entry => entry.TryGetProperty("to_subnet", out _));
        Assert.False(turned.GetProperty("bidirectional").GetBoolean());
        var added = MeshPathEditing.Routing(status, null, new MeshPathDraft(false, "198.51.100.0/24", ["m-1"], true))!;
        Assert.True(added[2].GetProperty("bidirectional").GetBoolean());
        Assert.True(MeshPathEditing.Current(status)[0].Draft.Bidirectional);
        Assert.False(MeshPathEditing.Current(status)[1].Draft.Bidirectional);
    }

    [Fact]
    public void AGrantIsAVerifiedMemberAndOneAddressOrSubnet()
    {
        var member = new MeshVerifiedMember("a2V5", "fra-gw");
        var peer = MeshBidirectional.NewGrant(member, " 10.144.144.2 ")!;
        Assert.Equal(("peer", "10.144.144.2"), (peer.Kind, peer.Target));
        var subnet = MeshBidirectional.NewGrant(member, "192.0.2.0/24")!;
        Assert.Equal("subnet", subnet.Kind);
        Assert.Null(MeshBidirectional.NewGrant(null, "192.0.2.0/24"));
        Assert.Null(MeshBidirectional.NewGrant(member, "  "));
        var setting = MeshBidirectional.SettingFor(true, [peer, subnet]);
        Assert.Equal("a2V5", setting.GetProperty("grants")[0].GetProperty("member_key").GetString());
        Assert.Equal("10.144.144.2", setting.GetProperty("grants")[0].GetProperty("to_peer").GetString());
        Assert.Equal("192.0.2.0/24", setting.GetProperty("grants")[1].GetProperty("to_subnet").GetString());
        var request = MeshControl.SetBidirectionalWaypoint("office", setting);
        Assert.Equal("mesh_set_bidirectional_waypoint", request.GetProperty("request").GetProperty("cmd").GetString());
    }

    [Fact]
    public void TheSettingIsOfferedToAFullNodeAndBlockedUntilItsPrerequisitesAreMet()
    {
        var offered = MeshBidirectional.Read(Waypoint("""{"offered": true, "canEdit": true, "note": null, "enabled": false, "blocker": null, "grants": [], "members": [{"id": "m-1", "name": "fra-gw", "key": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=", "address": "10.144.144.1"}], "unverified": 1}""", true));
        var shown = offered.Waypoint(Chinese)!;
        Assert.False(shown.Enabled);
        Assert.True(shown.CanEdit);
        Assert.NotEmpty(shown.Members);
        var blocked = MeshBidirectional.Read(Waypoint("""{"offered": true, "canEdit": true, "note": null, "enabled": false, "blocker": "relay_off", "grants": [], "members": [], "unverified": 0}""", true)).Waypoint(Chinese)!;
        Assert.False(blocked.CanSwitch);
        Assert.Equal(Chinese["mesh.waypoint.blocker_relay_off"], blocked.Note);
        var managed = MeshBidirectional.Read(Waypoint("""{"offered": true, "canEdit": false, "note": "managed", "enabled": false, "blocker": null, "grants": [], "members": [], "unverified": 0}""", true)).Waypoint(Chinese)!;
        Assert.False(managed.CanEdit);
        Assert.Equal(Chinese["mesh.waypoint.managed"], managed.Note);
        Assert.Null(MeshBidirectional.Read(Waypoint("""{"offered": false, "canEdit": false, "note": null, "enabled": false, "blocker": null, "grants": [], "members": [], "unverified": 0}""", true)).Waypoint(Chinese));
    }

    [Fact]
    public void AGrantTakenBackIsPutBackAtItsPlaceAndNeverTwice()
    {
        var first = new MeshGrant("k1", "fra-border", "subnet", "192.0.2.0/24");
        var second = new MeshGrant("k2", "ams-gw", "peer", "198.51.100.7");
        var rest = new List<MeshGrant> { second };
        var back = MeshBidirectional.WithGrantAt(rest, first, 0);
        Assert.Equal([first, second], back);
        // Undone again, or after the grant was added anew: the list stays as it is.
        Assert.Same(back, MeshBidirectional.WithGrantAt(back, first, 0));
        // A place past the end (the list got shorter meanwhile) puts it last.
        Assert.Equal([second, first], MeshBidirectional.WithGrantAt(rest, first, 9));
    }

    [Theory]
    [InlineData(0, false, 0)]
    [InlineData(5, false, 5)]
    [InlineData(6, false, 5)]
    [InlineData(6, true, 6)]
    public void GrantsFoldBeyondFiveRows(int count, bool all, int shown) =>
        Assert.Equal(shown, MeshBidirectional.GrantsVisible(count, all));
}
