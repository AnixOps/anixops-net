using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>The extensions page without a window. The same checks as the Linux window's (apps/linux-native/src/extensions.rs).</summary>
public sealed class ExtensionsTests
{
    private static JsonElement Json(string json) => JsonDocument.Parse(json).RootElement.Clone();

    [Fact]
    public void PluginRedirectsAreReadAndApprovedAsShown()
    {
        var details = Extensions.ReadPluginDetails(Json("""{ "redirects": [{ "rule": "DST-PORT,1,:2", "match": "DST-PORT,1", "to": ":2" }] }"""));
        Assert.Equal("DST-PORT,1,:2", details.Redirects[0].Rule);
        Assert.False(details.RedirectsApproved);
        var sent = Extensions.PluginApproved("a", true, details.Redirects.Select(line => line.Rule));
        Assert.Equal("DST-PORT,1,:2", sent.GetProperty("approvedRedirects")[0].GetString());
        var listed = Extensions.ReadPluginRedirects(Json("""[{ "plugin": "Mapping", "match": "DST-PORT,1", "to": ":2", "overLimit": true }]"""));
        Assert.True(listed[0].OverLimit);
    }

    [Fact]
    public void TheCaptureLimitAndCutConnectionsAreRead()
    {
        var limit = CaptureLimit.Read(Json("""{ "bytes": 262144, "options": [65536, 262144] }"""));
        Assert.Equal(262144, limit.Bytes);
        Assert.Equal("256 KiB", CaptureLimit.Label(limit.Bytes));
        Assert.Equal("4 MiB", CaptureLimit.Label(4 * 1024 * 1024));
        var cut = CaptureRead.ReadConnection(Json("""{ "capture": { "upload": { "seen": 9, "truncated": true } } }"""));
        var decrypted = CaptureRead.ReadConnection(Json("""{ "capture": { "decrypted": true, "upload": { "seen": 9, "truncated": true } } }"""));
        Assert.True(cut!.Truncated);
        Assert.False(decrypted!.Truncated);
    }

    [Fact]
    public void TheSnapshotSaysWhetherDecryptionIsOn()
    {
        Assert.True(Extensions.Decrypting(Json("""{ "httpsDecryptionEnabled": true }""")));
        Assert.False(Extensions.Decrypting(Json("{}")));
        Assert.True(Extensions.Connected(Json("""{ "connection": "Connected" }""")));
        Assert.False(Extensions.Connected(Json("""{ "connection": "Connection failed" }""")));
    }

    [Fact]
    public void TheStepsAreReadFromTheCoreView()
    {
        Assert.Equal(new[] { "connect", "capture" }, Extensions.ReadSteps(Json("""{ "steps": ["connect", "capture"] }""")));
        Assert.Empty(Extensions.ReadSteps(Json("{}")));
        Assert.Equal(JsonValueKind.Null, Extensions.SetupArgs(true, null, true, 2, false).GetProperty("trusted").ValueKind);
    }

    [Fact]
    public void DomainsAreReadWithTheirDefaults()
    {
        var read = Extensions.ReadDomains(Json("""[{ "pattern": "*.example.com" }, { "pattern": "pay.example.net", "exclude": true, "enabled": false }]"""));
        Assert.True(read[0].Enabled);
        Assert.False(read[0].Exclude);
        Assert.False(read[1].Enabled);
        Assert.True(read[1].Exclude);
        Assert.Equal(1, Extensions.DecryptedDomains(read));
    }

    [Fact]
    public void AMappingIsSentBackAsItWasRead()
    {
        var read = Extensions.ReadMappings(Json("""
            { "entries": [{ "id": "m1", "name": "", "enabled": true, "kind": "local", "match": "prefix",
              "pattern": "https://a.example/", "status": 404, "headers": [{ "name": "X-A", "value": "1" }], "body": "aGk=", "target": "" }] }
            """));
        Assert.Equal("hi", read[0].BodyText);
        var sent = Extensions.SaveMapping(read[0]).GetProperty("entry");
        Assert.Equal("aGk=", sent.GetProperty("body").GetString());
        Assert.Equal("prefix", sent.GetProperty("match").GetString());
        Assert.Equal(404, sent.GetProperty("status").GetInt32());
    }

    [Fact]
    public void ARedirectWithoutFieldsIsKeptWhenTheListIsSaved()
    {
        var read = Extensions.ReadRedirects(Json("""
            [{ "id": "1", "match": "IP-CIDR,203.0.113.10/32", "target": "127.0.0.1:8080", "enabled": true,
               "draft": { "source": "203.0.113.10", "ports": "", "network": "any", "target": "127.0.0.1:8080" } },
             { "id": "2", "match": "AND,((A),(B))", "target": ":1", "enabled": false, "draft": null }]
            """));
        Assert.True(read[0].HasDraft);
        Assert.False(read[1].HasDraft);
        var sent = Extensions.SaveRedirects(read).GetProperty("entries");
        Assert.False(sent[1].GetProperty("enabled").GetBoolean());
        Assert.Equal("AND,((A),(B))", sent[1].GetProperty("match").GetString());
    }

    [Fact]
    public void TheCredentialsAreRequiredUnlessTheCoreSaysOtherwise()
    {
        var auth = Extensions.ReadAuth(Json("""{ "username": "anx-abc", "password": "pw" }"""));
        Assert.True(auth.Required);
        Assert.Equal("anx-abc:pw", Extensions.AuthLine(auth));
        Assert.False(Extensions.ReadAuth(Json("""{ "required": false }""")).Required);
    }
}
