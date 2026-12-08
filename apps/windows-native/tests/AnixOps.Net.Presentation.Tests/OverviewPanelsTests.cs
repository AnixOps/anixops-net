using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class OverviewPanelsTests
{
    private static readonly Strings English = Strings.For(Strings.English);

    private static JsonElement Json(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    [Fact]
    public void ThePeakIsTheHighestSpeedSeenAndTheChartIsScaledToIt()
    {
        var history = new TrafficHistory();
        Assert.Equal(Overview.Unknown, OverviewPanels.Peak(English, history));
        Assert.Empty(OverviewPanels.Chart(history).Download);

        history.Add(100, 1024);
        history.Add(2048, 512);
        history.Add(0, 0);
        Assert.Equal("↑ 2.0 KB/s ↓ 1.0 KB/s", OverviewPanels.Peak(English, history));
        var (download, upload) = OverviewPanels.Chart(history);
        Assert.Equal(new[] { 0.5, 0.25, 0.0 }, download);
        Assert.Equal(new[] { 100.0 / 2048, 1.0, 0.0 }, upload);

        history.Clear();
        Assert.Equal(Overview.Unknown, OverviewPanels.Peak(English, history));
    }

    [Fact]
    public void TheHistoryHoldsTwoMinutesButKeepsThePeak()
    {
        var history = new TrafficHistory();
        history.Add(0, 5000);
        for (var second = 0; second < TrafficHistory.Capacity + 10; second++)
        {
            history.Add(1, 1);
        }
        Assert.Equal(TrafficHistory.Capacity, history.Count);
        Assert.Equal(5000UL, history.PeakDownload);
    }

    [Fact]
    public void TheSubscriptionInUseIsTheSelectedOne()
    {
        var answer = Json("""
            { "subscriptions": [
              { "id": "a", "name": "First", "selected": false },
              { "id": "b", "name": "Second", "selected": true, "refreshable": true, "updated": "2026-11-15 12:00",
                "used": 1000, "total": 5000, "expireDate": "2033-05-18", "expired": false }
            ] }
            """);
        var card = OverviewPanels.ShowSubscription(English, OverviewPanels.ReadSubscription(answer), updating: false);
        Assert.Equal("Second", card.Title);
        Assert.Equal("1000 B of 4.9 KB used · Expires 2033-05-18 · Updated 2026-11-15 12:00", card.Details);
        Assert.True(card.CanUpdate);
        Assert.Equal("Update subscription", card.UpdateLabel);

        var busy = OverviewPanels.ShowSubscription(English, OverviewPanels.ReadSubscription(answer), updating: true);
        Assert.False(busy.CanUpdate);
        Assert.Equal("Updating", busy.UpdateLabel);
    }

    [Fact]
    public void WithoutASubscriptionTheCardSaysSoAndCannotUpdate()
    {
        var card = OverviewPanels.ShowSubscription(English, OverviewPanels.ReadSubscription(Json("""{ "subscriptions": [] }""")), false);
        Assert.Equal("No subscription is in use.", card.Title);
        Assert.False(card.CanUpdate);
        Assert.Null(OverviewPanels.ReadSubscription(Json("null")));
    }

    [Fact]
    public void DelaysAreShownPerSiteWithTheirOutcome()
    {
        Assert.Equal(38UL, OverviewPanels.ReadDelay(Json("""[{ "nodeId": "n", "delayMs": 38 }]""")));
        Assert.Null(OverviewPanels.ReadDelay(Json("""[{ "nodeId": "n", "error": "timeout" }]""")));
        Assert.Null(OverviewPanels.ReadDelay(Json("[]")));

        var rows = OverviewPanels.DelayRows(English, new Dictionary<string, ulong?> { ["gstatic"] = 38, ["Google"] = null });
        Assert.Equal(OverviewPanels.Sites.Count, rows.Count);
        Assert.Equal(new UsageRow("gstatic", "38 ms"), rows[0]);
        Assert.Equal(new UsageRow("Google", "No answer"), rows[1]);
        Assert.Equal(new UsageRow("YouTube", Overview.Unknown), rows[2]);
    }

    [Fact]
    public void TheProbeGivesTheExitAddressAndTheDirectDelay()
    {
        var probe = OverviewPanels.ReadProbe(Json("""{ "exitIp": "203.0.113.10", "exitLocation": "JP", "directMs": 31 }"""));
        Assert.Equal("203.0.113.10 · JP", OverviewPanels.ExitIp(probe));
        Assert.Equal("31 ms", OverviewPanels.DirectDelay(English, probe));
        var none = OverviewPanels.ReadProbe(Json("{}"));
        Assert.Equal(Overview.Unknown, OverviewPanels.ExitIp(none));
        Assert.Equal("No answer", OverviewPanels.DirectDelay(English, none));
        Assert.Equal(Overview.Unknown, OverviewPanels.ExitIp(null));
        Assert.Equal(Overview.Unknown, OverviewPanels.DirectDelay(English, null));
    }

    [Theory]
    [InlineData("www.google.com:443", "www.google.com")]
    [InlineData("[2001:db8::1]:53", "2001:db8::1")]
    [InlineData("2001:db8::1", "2001:db8::1")]
    [InlineData("example.org", "example.org")]
    public void AHostIsATargetWithoutItsPort(string target, string host) =>
        Assert.Equal(host, OverviewPanels.HostOf(target));

    [Fact]
    public void TheListsAreMadeFromTheOpenConnections()
    {
        var list = new ConnectionList(true, 4,
        [
            new Connection(4, "a.example:443", "tcp", "FINAL", ["Proxy", "Tokyo"], 100, 900, "browser.exe"),
            new Connection(3, "b.example:443", "tcp", "FINAL", ["DIRECT"], 10, 20, "player.exe"),
            new Connection(2, "a.example:80", "tcp", "FINAL", ["Proxy", "Tokyo"], 1000, 0, "browser.exe"),
            new Connection(1, "c.example:53", "udp", "FINAL", [], 0, 0),
        ]);
        var usage = OverviewPanels.Usage(English, list);
        Assert.Equal(
            new[] { new UsageRow("a.example", "2.0 KB"), new UsageRow("b.example", "30 B"), new UsageRow("c.example", "0 B") },
            usage.TopTraffic);
        Assert.Equal(new[] { new UsageRow("browser.exe", "2.0 KB"), new UsageRow("player.exe", "30 B") }, usage.TopApps);
        // The connection without an exit is not in the split; the others are by share of the connections.
        Assert.Equal(new[] { new UsageRow("Tokyo", "67% · 2.0 KB"), new UsageRow("Direct", "33% · 30 B") }, usage.EgressSplit);
        Assert.Equal(
            new[] { new UsageRow("a.example:443", "Tokyo"), new UsageRow("b.example:443", "Direct"), new UsageRow("a.example:80", "Tokyo"), new UsageRow("c.example:53", "") },
            usage.Recent);
    }

    [Fact]
    public void ListsHoldFiveLinesAtMost()
    {
        var open = Enumerable.Range(1, 9)
            .Select(index => new Connection((ulong)index, $"h{index}.example:443", "tcp", "", ["Tokyo"], (ulong)index, 0))
            .ToArray();
        var usage = OverviewPanels.Usage(English, new ConnectionList(true, 9, open));
        Assert.Equal(OverviewPanels.ListLength, usage.TopTraffic.Count);
        Assert.Equal("h9.example", usage.TopTraffic[0].Name);
        Assert.Equal(OverviewPanels.ListLength, usage.Recent.Count);
        Assert.Empty(usage.TopApps);
    }
}
