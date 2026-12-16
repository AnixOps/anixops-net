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

    private static JsonElement Parse(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    // The samples of the shared layer's own file (crates/client-view/fixtures/mesh_direct.json), not a copy.
    private static List<JsonElement> Samples(string command)
    {
        var file = Path.Combine(AppContext.BaseDirectory, "fixtures", "view", "mesh_direct.json");
        using var document = JsonDocument.Parse(File.ReadAllText(file));
        return document.RootElement.EnumerateArray()
            .Where(sample => sample.GetProperty("command").GetString() == command)
            .Select(sample => sample.Clone())
            .ToList();
    }

    [Fact]
    public void EverySampleOfTheSharedLayerIsDrawnAsTheAnswerSays()
    {
        var samples = Samples(MeshDirect.Command);
        Assert.NotEmpty(samples);
        var states = new HashSet<string>();
        var reasons = new HashSet<string>();
        var natTypes = new HashSet<string>();
        foreach (var sample in samples)
        {
            var answer = sample.GetProperty("answer");
            var read = MeshDirect.Read(answer);
            foreach (var strings in Languages)
            {
                var facts = read.Facts(strings);
                if (answer.GetProperty("direct").ValueKind == JsonValueKind.Null)
                {
                    // No line at all for a member the shared layer says nothing of.
                    Assert.Empty(facts);
                    Assert.Null(read.StateText(strings));
                    Assert.Null(read.ReasonText(strings));
                }
                else
                {
                    var direct = answer.GetProperty("direct");
                    var state = direct.GetProperty("state").GetString()!;
                    states.Add(state);
                    // The state's sentence is the one named by the answer; only a backoff carries its count.
                    var expected = state == "backoff"
                        ? strings.Format("mesh.direct.backoff", direct.GetProperty("failures").GetInt64())
                        : strings["mesh.direct." + state];
                    Assert.Equal(expected, facts[0].Value);
                    Assert.Equal("direct", facts[0].Key);
                    Assert.Equal(strings["mesh.direct"], facts[0].Label);
                    if (direct.GetProperty("reason").ValueKind == JsonValueKind.Null)
                    {
                        Assert.Single(facts);
                    }
                    else
                    {
                        var reason = direct.GetProperty("reason").GetString()!;
                        reasons.Add(reason);
                        Assert.Equal(2, facts.Count);
                        Assert.Equal("direct_reason", facts[1].Key);
                        Assert.Equal(strings["mesh.direct.reason"], facts[1].Label);
                        Assert.Equal(strings["mesh.direct.reason." + reason], facts[1].Value);
                    }
                }
                if (answer.GetProperty("nat").ValueKind == JsonValueKind.Null)
                {
                    Assert.Null(read.NatText(strings));
                }
                else
                {
                    var nat = answer.GetProperty("nat").GetString()!;
                    natTypes.Add(nat);
                    Assert.Equal(strings["mesh.nat." + nat], read.NatText(strings));
                }
            }
        }
        // The samples cover every state, every reason with a sentence and every NAT type there is.
        Assert.Equal(
            new[] { "backoff", "backoff_wait", "connected", "connected_listener", "connected_punch", "disabled", "not_attempted", "trying" },
            states.Order().ToArray());
        Assert.Equal(
            new[] { "no_candidates", "nat_unknown", "on_demand_idle", "peer_disable_p2p", "punch_failed", "symmetric_nat" }.Order().ToArray(),
            reasons.Order().ToArray());
        Assert.Equal(new[] { "cone", "open", "symmetric", "unknown" }, natTypes.Order().ToArray());
    }

    [Fact]
    public void TheQuestionIsAskedWithExactlyTheArgumentsOfTheSamples()
    {
        foreach (var sample in Samples(MeshDirect.Command))
        {
            var args = sample.GetProperty("args");
            JsonElement? member = args.TryGetProperty("member", out var one) ? one : null;
            JsonElement? status = args.TryGetProperty("status", out var whole) ? whole : null;
            Assert.True(JsonElement.DeepEquals(args, MeshDirect.Args(member, status)), args.GetRawText());
        }
    }

    [Fact]
    public void AnAnswerWithoutADirectStateOrWithOneThisVersionHasNoSentenceForShowsNothing()
    {
        foreach (var answer in new[] { "{}", "null", "3", """{"direct": null, "nat": null}""", """{"direct": {"state": "paused", "reason": null}}""" })
        {
            var read = MeshDirect.Read(Parse(answer));
            Assert.Empty(read.Facts(English));
        }
        // A reason or a NAT type of a later version is left out, and the line of the state stays.
        var later = MeshDirect.Read(Parse("""{"direct": {"state": "trying", "reason": "later_reason"}, "nat": "double"}"""));
        Assert.Equal(["direct"], later.Facts(English).Select(fact => fact.Key));
        Assert.Null(later.NatText(English));
    }

    [Fact]
    public void TheSentencesReadWellInEveryLanguage()
    {
        var waiting = MeshDirect.Read(Parse("""{"direct": {"state": "backoff", "failures": 3, "reason": "punch_failed"}, "nat": "cone"}"""));
        Assert.Equal("Waiting to retry (failure 3)", waiting.StateText(English));
        Assert.Equal("等待重试（第 3 次失败）", waiting.StateText(Chinese));
        Assert.Equal("等待重試（第 3 次失敗）", waiting.StateText(Traditional));
        Assert.Equal("Hole punching failed", waiting.ReasonText(English));
        Assert.Equal("打洞失败", waiting.ReasonText(Chinese));
        Assert.Equal("Public", MeshDirect.Read(Parse("""{"direct": null, "nat": "open"}""")).NatText(English));
        Assert.Equal("锥形", waiting.NatText(Chinese));
        Assert.Equal("已直连（打洞）", MeshDirect.Read(Parse("""{"direct": {"state": "connected_punch", "reason": null}}""")).StateText(Chinese));
    }

    [Fact]
    public void OnlyMembersTheKernelGivesADirectStateForAreAsked()
    {
        var status = Parse("""{"members": [{"id": "m-1", "direct": {"state": "trying"}}, {"id": "m-2"}, {"id": "m-3", "direct": null}, {"direct": {"state": "trying"}}]}""");
        Assert.Equal(["m-1"], MeshDirect.Askable(status).Select(item => item.Id));
        Assert.Empty(MeshDirect.Askable(Parse("{}")));
    }

    [Fact]
    public void AMemberPaneCarriesTheLineBetweenTheRouteSelectionAndTheLatency()
    {
        var status = MeshStatus.Read(MeshDemo.Status(English, null));
        var rows = MeshMembers.Read(DemoRows(status)).Groups.SelectMany(group => group.Rows).ToList();
        var relayed = rows.First(row => row.Name == "ams-gw");
        var direct = MeshDirect.Read(Parse("""{"direct": {"state": "backoff", "failures": 2, "reason": "punch_failed"}, "nat": null}"""));
        var detail = MeshDetailShown.ForMember(English, relayed, status, direct);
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
    public void ThePageOfThisDeviceShowsTheNatTypeAfterTheListeningPortsAndNothingWithoutIt()
    {
        var cone = MeshDirect.Read(Parse("""{"direct": null, "nat": "cone"}"""));
        foreach (var strings in Languages)
        {
            var own = MeshOwnShown.From(strings, MeshOwn.Read(MeshDemo.Status(strings, null)), null, null, cone)!;
            var nat = own.Running.Single(line => line.Key == "nat");
            Assert.Equal(strings["mesh.nat"], nat.Label);
            Assert.Equal(strings["mesh.nat.cone"], nat.Value);
            Assert.Equal(["listen", "nat"], own.Running.Take(2).Select(line => line.Key));
        }
        var older = Parse("""{"self": {"name": "a", "listen": [{"transport": "tcp", "port": 11010}]}}""");
        // The kernel gives no type, the shared layer was not asked, or it names a type of a later version: no line.
        foreach (var direct in new MeshDirect?[] { null, MeshDirect.Read(Parse("""{"direct": null, "nat": null}""")), MeshDirect.Read(Parse("""{"nat": "double"}""")) })
        {
            Assert.DoesNotContain(MeshOwnShown.From(English, MeshOwn.Read(older), null, null, direct)!.Running, line => line.Key == "nat");
        }
    }
}
