using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>The path latency without a window, on the core's shared samples.</summary>
public sealed class PathLatencyTests
{
    private static readonly Strings English = Strings.For(Strings.English);

    private static List<JsonElement> Cases()
    {
        var file = Path.Combine(AppContext.BaseDirectory, "fixtures", "view", "cases.json");
        using var document = JsonDocument.Parse(File.ReadAllText(file));
        return document.RootElement.EnumerateArray()
            .Where(sample => sample.GetProperty("command").GetString() == "view.path_latency")
            .Select(sample => sample.Clone())
            .ToList();
    }

    private static PathShown Sample(int index) =>
        PathLatency.Show(English, PathLatency.Read(Cases()[index].GetProperty("answer")));

    [Fact]
    public void EverySampleAnswerIsRead()
    {
        var cases = Cases();
        Assert.True(cases.Count >= 6, "the path latency samples are missing");
        foreach (var sample in cases)
        {
            var answer = sample.GetProperty("answer");
            var path = PathLatency.Read(answer);
            Assert.Equal(answer.GetProperty("running").GetBoolean(), path.Running);
            Assert.Equal(
                answer.GetProperty("hops").EnumerateArray().Select(hop => hop.GetProperty("kind").GetString()).ToArray(),
                path.Hops.Select(hop => hop.Kind).ToArray());
        }
    }

    [Fact]
    public void TheHopsSayTheirDelaysAddressesAndTheSlowest()
    {
        var shown = Sample(0);
        Assert.Null(shown.Notice);
        Assert.Equal(
            new[] { ("This device", ""), ("Gateway", "2 ms"), ("DNS", "14 ms"), ("Current node", "83 ms"), ("Target", "Not measured") },
            shown.Rows.Select(row => (row.Name, row.Value)).ToArray());
        var device = shown.Rows[0];
        Assert.Equal("Activity.PathLatency.Hop.Device", device.AutomationId);
        Assert.Equal("This device", device.Says);
        Assert.Equal(DelayTone.Plain, device.Tone);
        Assert.False(device.HasValue || device.HasProbes);
        Assert.Equal("192.168.1.1: 2 ms", shown.Rows[1].Probes);
        Assert.Equal("223.5.5.5: 14 ms\nhttps://dns.example/dns-query: Timed out", shown.Rows[2].Probes);
        Assert.Equal("Activity.PathLatency.Hop.Dns", shown.Rows[2].AutomationId);
        Assert.Equal(DelayTone.Fast, shown.Rows[3].Tone);
        Assert.Equal($"Total 99 ms · Slowest: Current node, 84% · Measured at {J.Clock(1764380000000)}", shown.Summary);
    }

    [Fact]
    public void AHopWithoutADelaySaysWhyWhereKnown()
    {
        var shown = Sample(1);
        Assert.Equal("Not measured: The network gave no gateway address", shown.Rows[1].Value);
        Assert.Equal("Not measured yet", shown.Rows[3].Value);
        Assert.DoesNotContain("Slowest", shown.Summary);
        var refused = Sample(2);
        Assert.Equal("Not measured: The system does not allow unprivileged probes", refused.Rows[2].Value);
        Assert.Equal(DelayTone.Failed, refused.Rows[2].Tone);
    }

    [Fact]
    public void WithoutAConnectionThereIsOneSentence()
    {
        var shown = Sample(3);
        Assert.Empty(shown.Rows);
        Assert.Null(shown.Summary);
        Assert.Equal("Path latency appears once connected.", shown.Notice);
        Assert.Equal(shown, PathLatency.Show(English, LatencyPath.Nothing));
    }
}
