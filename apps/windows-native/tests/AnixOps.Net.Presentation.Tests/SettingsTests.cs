using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class SettingsTests
{
    private static JsonElement Json(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    [Fact]
    public void EveryTabHasItsOwnIcon()
    {
        Assert.Equal(SettingsTabs.All.Count, SettingsTabs.All.Select(SettingsTabs.Glyph).Distinct().Count());
    }

    [Fact]
    public void TheTabsAreTheSixOfTheMacSettingsAndAllHaveWording()
    {
        Assert.Equal(6, SettingsTabs.All.Count);
        foreach (var language in Strings.Languages)
        {
            Assert.All(SettingsTabs.All, tab => Assert.NotEmpty(Strings.For(language)[SettingsTabs.Wording(tab)]));
        }
        var english = Strings.For(Strings.English);
        Assert.Equal(
            ["General", "Network", "Appearance", "Notifications", "Privacy", "Advanced"],
            SettingsTabs.All.Select(tab => english[SettingsTabs.Wording(tab)]));
    }

    [Fact]
    public void TheSnapshotAndTheHealthAreRead()
    {
        var basics = SettingsBasics.Read(Json("""
            { "startAfterLogin": true, "autoConnect": false, "blockQuic": true,
              "core": { "label": "Running", "detail": "127.0.0.1:7890" }, "proxy": { "label": "Disabled" } }
            """));
        Assert.Equal(new SettingsBasics(true, false, true, "Running", "Disabled"), basics);
        var automatic = SettingsBasics.Read(Json("""
            { "tunModeEnabled": true, "autoSubscriptionRefresh": true, "autoRecoverCore": false, "autoSelectFastestNode": true }
            """));
        Assert.True(automatic.Tun);
        Assert.True(automatic.AutoUpdateSubscriptions);
        Assert.False(automatic.AutoRecover);
        Assert.True(automatic.AutoFastest);
        var arguments = Settings.PreferenceArgs(true, false, true, true, false).GetProperty("preferences");
        Assert.True(arguments.GetProperty("autoRecoverCore").GetBoolean());
        Assert.False(arguments.GetProperty("autoSelectFastestNode").GetBoolean());
        Assert.False(arguments.GetProperty("autoConnect").GetBoolean());
        var health = SettingsHealth.Read(Json("""
            { "crashReports": true, "metricsEnabled": true, "metricsAddress": "127.0.0.1:9090", "integrity": "verified", "coldStartMs": 420 }
            """));
        Assert.True(health.CrashReports);
        Assert.Equal("127.0.0.1:9090", health.MetricsAddress);
        Assert.Equal(420, health.ColdStartMs);
        Assert.Equal("checking", SettingsHealth.Read(Json("{}")).Integrity);
    }

    [Fact]
    public void NotificationsAreOnWhileAnyKindIsOn()
    {
        Assert.True(Settings.NotificationsOn(Json("""{ "scripts": false, "connection": true, "subscriptions": false }""")));
        Assert.False(Settings.NotificationsOn(Json("""{ "scripts": false, "connection": false, "subscriptions": false }""")));
        Assert.True(Settings.NotificationsOn(Json("{}")));
    }

    [Fact]
    public void AChangeOfTheWifiRulesKeepsWhatTheWindowDoesNotShow()
    {
        var rules = OnDemandRules.Read(Json("""
            { "enabled": true, "cellular": "ignore", "otherWifi": "connect", "other": "disconnect",
              "wifi": [ { "ssid": "Home", "action": "ignore" } ] }
            """));
        Assert.True(rules.Enabled);
        Assert.Equal(WifiAction.Disconnect, rules.Other);
        Assert.Equal([new WifiRule("Home", WifiAction.Ignore)], rules.Rules);

        var added = rules.Update(new OnDemandEdit.Add("Office", WifiAction.Connect)).GetProperty("update");
        Assert.Equal("ignore", added.GetProperty("cellular").GetString());
        Assert.Equal(2, added.GetProperty("wifi").GetArrayLength());
        // A name that is there is changed, not added a second time.
        var again = OnDemandRules.Read(added).Update(new OnDemandEdit.Add("Home", WifiAction.Disconnect)).GetProperty("update");
        Assert.Equal(2, again.GetProperty("wifi").GetArrayLength());
        Assert.Equal("disconnect", again.GetProperty("wifi")[0].GetProperty("action").GetString());
        var removed = rules.Update(new OnDemandEdit.Remove("Home")).GetProperty("update");
        Assert.Equal(0, removed.GetProperty("wifi").GetArrayLength());
        Assert.False(OnDemandRules.Read(Json("{}")).Update(new OnDemandEdit.OtherWifi(WifiAction.Ignore)).GetProperty("update").GetProperty("enabled").GetBoolean());
    }

    [Fact]
    public void AWifiNameIsOneToThirtyTwoBytes()
    {
        Assert.True(Settings.SsidValid("Home"));
        Assert.False(Settings.SsidValid("   "));
        Assert.False(Settings.SsidValid(new string('a', 33)));
        Assert.False(Settings.SsidValid(new string('网', 11)));
    }

    [Fact]
    public void TheCoreWordsAreShownInTheWindowsLanguage()
    {
        var english = Strings.For(Strings.English);
        Assert.Equal(english["settings.state.running"], Settings.CoreState(english, "Running"));
        Assert.Equal("Something else", Settings.CoreState(english, "Something else"));
        Assert.Equal(english["settings.state.not_used"], Settings.ProxyState(english, "Not used"));
        Assert.Equal(english["settings.integrity.damaged"], Settings.IntegrityState(english, "damaged"));
        Assert.Equal("–", Settings.ColdStart(english, null));
        Assert.Equal(
            english.Format("settings.validate.result", "3", "4"),
            Settings.ValidateResult(english, Json("""{ "code": "validate.supported", "params": { "supported": "3", "total": 4 } }""")));
        Assert.Equal("As the core said", Settings.ValidateResult(english, Json("""{ "message": "As the core said" }""")));
    }

    [Fact]
    public void TheWindowsOwnSettingsAreSavedAndRead()
    {
        var prefs = new UiPrefs(Appearance.Dark, Strings.TraditionalChinese);
        Assert.Equal(prefs, UiPrefs.Parse(System.Text.Encoding.UTF8.GetBytes(prefs.ToJson())));
        Assert.Equal(UiPrefs.Default, UiPrefs.Parse("not json"u8));
        Assert.Equal(UiPrefs.Default, UiPrefs.Parse("""{ "appearance": "x", "language": "xx" }"""u8));
        var file = Path.Combine(Path.GetTempPath(), "anixops-ui-test-" + Guid.NewGuid().ToString("N") + ".json");
        try
        {
            prefs.Save(file);
            Assert.Equal(prefs, UiPrefs.Load(file));
        }
        finally
        {
            File.Delete(file);
        }
        Assert.Equal(UiPrefs.Default, UiPrefs.Load(file));
    }

    [Fact]
    public void TheAgentAccessIsReadAndTheThreeLevelsAreKnown()
    {
        Assert.Equal(new AgentAccess(true, false, "headers"), AgentAccess.From(Json("""{ "read": true, "act": false, "content": "headers" }""")));
        Assert.Equal(new AgentAccess(true, true, "bodies"), AgentAccess.From(Json("""{ "read": true, "act": true, "content": "bodies" }""")));
        // A core that says nothing, or a level that does not exist, is the narrowest, with everything off.
        Assert.Equal(AgentAccess.Off, AgentAccess.From(Json("{}")));
        Assert.Equal("summary", AgentAccess.From(Json("""{ "read": true, "content": "everything" }""")).Content);
        Assert.Equal(["summary", "headers", "bodies"], AgentAccess.Levels);
        foreach (var language in Strings.Languages)
        {
            var strings = Strings.For(language);
            Assert.All(AgentAccess.Levels, level => Assert.NotEmpty(strings[Settings.AgentContentWording(level)]));
            Assert.All(new[] { "allowed", "granted", "denied", "no_answer", "refused" }, outcome => Assert.NotEmpty(strings[Settings.AgentOutcomeWording(outcome)]));
        }
    }

    [Fact]
    public void ChangingTheAgentAccessSendsReadAndContentAndLeavesTheActionSwitchToTheCore()
    {
        Assert.Equal("""{"read":true,"content":"headers"}""", AgentAccess.Args(true, "headers").GetRawText());
        Assert.Equal("""{"read":true,"content":"summary","act":true}""", AgentAccess.Args(true, "summary", true).GetRawText());
        Assert.Equal("set_agent_access", Settings.SetAgentAccess);
        Assert.Equal("agent_access", Settings.AgentAccessRead);
    }

    [Fact]
    public void TheAccessLogIsListedNewestFirstAndSkipsWhatItCannotRead()
    {
        var entries = AgentLogEntry.ReadAll(Json("""
            [ { "at_ms": 1000, "call": "status", "outcome": "allowed" },
              { "at_ms": 2000, "call": "connect", "outcome": "denied" },
              { "call": "broken" },
              { "at_ms": 3000, "call": "nodes", "outcome": "refused" } ]
            """));
        Assert.Equal(["nodes", "connect", "status"], entries.Select(entry => entry.Call));
        Assert.Equal("denied", entries[1].Outcome);
        Assert.Single(AgentLogEntry.ReadAll(Json("""[ { "at_ms": 1, "call": "a", "outcome": "allowed" }, { "at_ms": 2, "call": "b", "outcome": "allowed" } ]"""), 1));
        Assert.Empty(AgentLogEntry.ReadAll(Json("null")));
        Assert.Equal("01-01 00:00:01", Settings.AgentLogTime(1000, TimeZoneInfo.Utc));
    }

    [Fact]
    public void TheConfigurationNamesTheProgramByItsFullPathEscapedAsJson()
    {
        var plain = Settings.AgentConfiguration(@"C:\Program Files\AnixOps Net\anixops-mcp.exe");
        Assert.Equal(
            "{\n  \"mcpServers\": {\n    \"anixops-net\": {\n      \"command\": \"C:\\\\Program Files\\\\AnixOps Net\\\\anixops-mcp.exe\"\n    }\n  }\n}",
            plain);
        using var parsed = JsonDocument.Parse(plain);
        Assert.Equal(@"C:\Program Files\AnixOps Net\anixops-mcp.exe", parsed.RootElement.GetProperty("mcpServers").GetProperty("anixops-net").GetProperty("command").GetString());
        // A quote or a non-ASCII letter in the path still gives a configuration that reads back as the path.
        var odd = "C:\\Users\\\"Zoë\"\\anixops-mcp.exe";
        using var again = JsonDocument.Parse(Settings.AgentConfiguration(odd));
        Assert.Equal(odd, again.RootElement.GetProperty("mcpServers").GetProperty("anixops-net").GetProperty("command").GetString());
    }

    [Fact]
    public void TheActionSwitchIsSentWithReadAndContent()
    {
        Assert.Equal("""{"read":true,"content":"headers","act":true}""", AgentAccess.Args(true, "headers", true).GetRawText());
    }

    [Fact]
    public void EveryActionTheCoreSendsIsPutInWordsInEveryLanguage()
    {
        string[] actions =
        [
            """{ "action": "connect" }""",
            """{ "action": "disconnect" }""",
            """{ "action": "set_mode", "mode": "rule" }""",
            """{ "action": "set_mode", "mode": "global" }""",
            """{ "action": "set_mode", "mode": "direct" }""",
            """{ "action": "select_node", "node": "HK 01" }""",
            """{ "action": "select_node", "node": "HK 01", "group": "Home" }""",
            """{ "action": "test_node_delays" }""",
            """{ "action": "set_capture", "enabled": true }""",
            """{ "action": "set_capture", "enabled": false }""",
            """{ "action": "clear_capture" }""",
            """{ "action": "close_connection", "id": 42 }""",
        ];
        foreach (var language in Strings.Languages)
        {
            var strings = Strings.For(language);
            foreach (var action in actions)
            {
                var words = AgentActions.Describe(strings, Json(action));
                Assert.False(string.IsNullOrEmpty(words), action);
                Assert.DoesNotContain("{", words);
            }
        }
    }

    [Fact]
    public void TheWordsNameWhatIsAsked()
    {
        Assert.Equal("Switch to Global mode", AgentActions.Describe(Strings.For(Strings.English), Json("""{ "action": "set_mode", "mode": "global" }""")));
        Assert.Equal("切换到“直连”模式", AgentActions.Describe(Strings.For(Strings.Chinese), Json("""{ "action": "set_mode", "mode": "direct" }""")));
        Assert.Equal("切换到订阅“Home”的节点“HK 01”", AgentActions.Describe(Strings.For(Strings.Chinese), Json("""{ "action": "select_node", "node": "HK 01", "group": "Home" }""")));
        Assert.Equal("Close connection #7", AgentActions.Describe(Strings.For(Strings.English), Json("""{ "action": "close_connection", "id": 7 }""")));
    }

    [Fact]
    public void AnActionTheWindowDoesNotKnowIsNotDescribedSoItIsRefused()
    {
        var strings = Strings.For(Strings.English);
        Assert.Null(AgentActions.Describe(strings, Json("""{ "action": "format_disk" }""")));
        Assert.Null(AgentActions.Describe(strings, Json("""{ "action": "set_mode", "mode": "x" }""")));
        Assert.Null(AgentActions.Describe(strings, Json("""{ "action": "set_mode" }""")));
        Assert.Null(AgentActions.Describe(strings, Json("""{ "action": "set_capture" }""")));
        Assert.Null(AgentActions.Describe(strings, Json("null")));
    }

    [Fact]
    public void TheAnswersAreTheOnesTheCoreTakes()
    {
        Assert.Equal("""{"answer":"allowed","for_kind":true}""", AgentActions.Answer(true, true).GetRawText());
        Assert.Equal("""{"answer":"allowed","for_kind":false}""", AgentActions.Answer(true, false).GetRawText());
        // A refusal never carries a 15-minute allowance, whatever the box said.
        Assert.Equal("""{"answer":"denied","for_kind":false}""", AgentActions.Answer(false, true).GetRawText());
        Assert.Equal("""{"answer":"no_answer","for_kind":false}""", AgentActions.NoAnswer.GetRawText());
        Assert.Equal(60, AgentActions.PatienceSeconds);
    }
}
