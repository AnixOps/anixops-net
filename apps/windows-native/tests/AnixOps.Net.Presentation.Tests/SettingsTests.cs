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
}
