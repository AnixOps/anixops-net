using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>The test environments without a window.</summary>
public sealed class EnvironmentsTests
{
    private static JsonElement Json(string json) => JsonDocument.Parse(json).RootElement.Clone();

    [Fact]
    public void EnvironmentsAreReadWithTheOneInUse()
    {
        var read = Environments.Read(Json("""
            { "active": "e1", "environments": [ { "id": "e1", "name": "test", "entries": [
                { "id": "r1", "match": "IP-CIDR,203.0.113.10/32", "target": "10.0.0.5:7001", "enabled": true,
                  "draft": { "source": "203.0.113.10", "ports": "", "network": "any", "target": "10.0.0.5:7001" },
                  "udp": false, "probe": { "host": "10.0.0.5", "port": 7001 } } ] } ] }
            """));
        var active = read.ActiveEnvironment!;
        Assert.True(active.Direct);
        Assert.Equal("10.0.0.5", active.Entries[0].ProbeHost);
        Assert.Equal(7001, active.Entries[0].ProbePort);
        var saved = Environments.SaveEntries("e1", active.Entries);
        Assert.Equal("e1", saved.GetProperty("id").GetString());
        Assert.Equal("10.0.0.5:7001", saved.GetProperty("entries")[0].GetProperty("target").GetString());
    }

    [Fact]
    public void AStatusSaysTheLatestResultAndATestWithoutSupportSaysNothing()
    {
        var strings = Strings.For(Strings.English);
        var status = Environments.ReadStatus(Json("""
            { "supported": true, "entries": [ { "id": "r1", "hits": 3, "failures": 1, "lastError": "timed out", "lastAtMs": 5 } ] }
            """));
        Assert.Equal("Hits: 3, failures: 1 · Last connection failed: timed out", Environments.StatusSentence(strings, status.Entries[0]));
        Assert.Null(Environments.ProbeSentence(strings, Json("""{ "supported": false }""")));
        Assert.Equal("Connection test succeeded (12 ms)", Environments.ProbeSentence(strings, Json("""{ "supported": true, "ok": true, "elapsedMs": 12 }""")));
    }

    [Fact]
    public async Task ARefusedEntryRemovesTheEnvironmentMadeForIt()
    {
        var asked = new List<string>();
        Task<JsonElement> Ask(string command, JsonElement args)
        {
            asked.Add(command);
            return command == Environments.AddEntryCommand
                ? throw new InvalidOperationException("refused")
                : Task.FromResult(Json("""{ "params": { "id": "e9" } }"""));
        }
        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            Environments.RedirectConnectionAsync(Ask, null, "test", null, new EnvMatching("a.example", "443", "tcp"), "bad target"));
        Assert.Equal(new[] { Environments.CreateCommand, Environments.AddEntryCommand, Environments.DeleteCommand }, asked);
    }
}
