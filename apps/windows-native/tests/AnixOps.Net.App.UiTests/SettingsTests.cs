using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>
/// The settings window: it is a window of its own, opened from the app menu, with a tab for each group of settings; each
/// control is named for assistive technology and reaches the core.
/// </summary>
public sealed class SettingsTests
{
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(30);

    public static IEnumerable<object[]> Languages() => Strings.Languages.Select(language => new object[] { language });

    public static IEnumerable<object[]> Looks() =>
        from language in Strings.Languages
        from theme in new[] { "light", "dark" }
        select new object[] { language, theme };

    /// <summary>The controls of each tab: automation id and the wording of its name.</summary>
    private static readonly Dictionary<string, (string Id, string Name)[]> Controls = new()
    {
        [SettingsTabs.General] =
        [
            ("Settings.StartAfterLogin", "settings.start_after_login"),
            ("Settings.AutoConnect", "settings.auto_connect"),
            ("Settings.Mode", "settings.mode"),
            ("Settings.Tun", "settings.tun"),
            ("Settings.AutoUpdateSubscriptions", "settings.auto_update_subscriptions"),
            ("Settings.AutoRecover", "settings.auto_recover"),
            ("Settings.AutoFastest", "settings.auto_fastest"),
            ("Settings.UpdateCheck", "settings.update_check"),
            ("Settings.Terms", "settings.terms"),
            ("Settings.PrivacyPolicy", "settings.privacy_policy"),
        ],
        [SettingsTabs.Network] =
        [
            ("Settings.BlockQuic", "settings.block_quic"),
            ("Settings.Gateway", "settings.gateway"),
            ("Settings.OnDemand.Enabled", "settings.on_demand.enabled"),
            ("Settings.OnDemand.OtherWifi", "settings.on_demand.other_wifi"),
            ("Settings.OnDemand.Other", "settings.on_demand.other"),
            ("Settings.OnDemandAdd", "settings.on_demand_add"),
            ("Settings.RestoreNetwork", "settings.restore_network"),
        ],
        [SettingsTabs.Appearance] =
        [
            ("Settings.Appearance", "settings.appearance"),
            ("Settings.Language", "settings.language"),
        ],
        [SettingsTabs.Notifications] = [("Settings.Notifications", "settings.notifications")],
        [SettingsTabs.Privacy] = [("Settings.CrashReports", "settings.crash_reports")],
        [SettingsTabs.Advanced] =
        [
            ("Settings.Validate", "settings.validate"),
            ("Settings.RestartCore", "settings.restart_core"),
            ("Settings.Metrics", "settings.metrics"),
            ("Settings.AgentAccess", "settings.agent_access"),
            ("Settings.AgentAct", "settings.agent_act"),
            ("Settings.AgentContent", "settings.agent_content"),
            ("Settings.AgentConfigCopy", "settings.agent_config"),
            ("Settings.AgentLogClear", "settings.agent_log.clear"),
            ("Settings.CliCopy", "settings.cli_copy"),
        ],
    };

    private static void Press(AppSession app, string automationId)
    {
        var element = app.Find(automationId);
        Assert.True(element.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke), $"'{automationId}' cannot be pressed");
        ((InvokePattern)invoke).Invoke();
    }

    private static void Wait(Func<bool> done, Func<string> failure)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (!done())
        {
            Assert.True(DateTime.UtcNow < deadline, failure());
            Thread.Sleep(100);
        }
    }

    private static ToggleState StateOf(AppSession app, string automationId) =>
        ((TogglePattern)app.Find(automationId).GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState;

    [Theory]
    [MemberData(nameof(Languages))]
    public void TheSettingsOpenFromTheAppMenuAsAWindowOfTheirOwn(string language)
    {
        var strings = Strings.For(language);
        using var app = AppSession.Start("--language", language, "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        // Not a page of the sidebar.
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Nav." + Sections.Settings);
        Assert.Null(app.SettingsWindow());
        Assert.Equal(strings["menu.main"], app.Find("Menu.Main").Current.Name);
        Press(app, "Menu.Main");
        Assert.Equal(strings["nav.settings"], app.Find("Menu.Settings").Current.Name);
        Press(app, "Menu.Settings");
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        foreach (var tab in SettingsTabs.All)
        {
            Assert.Equal(strings[SettingsTabs.Wording(tab)], app.Find("Settings.Tab." + tab).Current.Name);
        }
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void WithoutTheCoreEveryControlIsNamedAndTurnedOff(string language)
    {
        var strings = Strings.For(language);
        using var app = AppSession.Start(
            "--language", language, "--page", Sections.Settings, "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        foreach (var (tab, controls) in Controls)
        {
            Press(app, "Settings.Tab." + tab);
            foreach (var (id, name) in controls)
            {
                var element = app.Find(id);
                Assert.Equal(strings[name], element.Current.Name);
                // Copying the configuration needs no core: the text is made from the window's own path.
                // The appearance, language and mode are the window's own preferences (app.json): they need no core either.
                if (id is not ("Settings.Terms" or "Settings.PrivacyPolicy" or "Settings.Appearance" or "Settings.Language" or "Settings.Mode" or "Settings.AgentConfigCopy" or "Settings.CliCopy"))
                {
                    Assert.False(element.Current.IsEnabled, $"'{id}' is on without a core");
                }
            }
        }
        Assert.Equal(strings["settings.unreachable"], app.Find("Settings.Notice").Current.Name);
    }

    /// <summary>
    /// The command-line tool's group (docs/desktop-cli.md) needs no core: the tool's place is shown, and pressing the
    /// button copies the command and says so on the button, while its name for assistive technology stays.
    /// </summary>
    [Theory]
    [MemberData(nameof(Languages))]
    public void TheCommandLineButtonCopiesTheCommandWithoutTheCore(string language)
    {
        var strings = Strings.For(language);
        using var app = AppSession.Start(
            "--language", language, "--page", Sections.Settings,
            "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        Press(app, "Settings.Tab." + SettingsTabs.Advanced);
        var button = app.Find("Settings.CliCopy");
        Assert.True(button.Current.IsEnabled, "the copy button waits for a core it does not need");
        Assert.Contains(app.Elements(), element => element.Current.Name == strings["settings.cli_copy"] && element.Current.AutomationId != "Settings.CliCopy");
        Assert.EndsWith("anixops.exe", app.Find("Settings.CliLocation").Current.Name);
        Press(app, "Settings.CliCopy");
        app.WaitForName("Settings.CliCopy", strings["settings.cli_copied"]);
        app.WaitForName("Settings.CliCopy", strings["settings.cli_copy"]);
    }

    [Fact]
    public async Task TheSwitchesReachTheCore()
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        // What a switch may set off writes the second window's settings, not the machine's real ones.
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        using var app = AppSession.Start("--language", "en", "--page", Sections.Settings, "--pipe", service.PipeName);
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        Wait(() => app.Find("Settings.AutoConnect").Current.IsEnabled, () => "the settings did not turn on with the core");

        ((TogglePattern)app.Find("Settings.AutoConnect").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "autoConnect", true);
        ((TogglePattern)app.Find("Settings.AutoConnect").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "autoConnect", false);

        // The startup entry is kept by the core: it reads the same with the newest window being the other one (which has a
        // registry of its own), and it comes back after the window is asked again.
        foreach (var (id, key) in new[]
        {
            ("Settings.StartAfterLogin", "startAfterLogin"),
            ("Settings.Tun", "tunModeEnabled"),
            ("Settings.AutoUpdateSubscriptions", "autoSubscriptionRefresh"),
            ("Settings.AutoRecover", "autoRecoverCore"),
            ("Settings.AutoFastest", "autoSelectFastestNode"),
        })
        {
            var before = StateOf(app, id) == ToggleState.On;
            ((TogglePattern)app.Find(id).GetCurrentPattern(TogglePattern.Pattern)).Toggle();
            await WaitForCore(second, key, !before);
            Wait(() => StateOf(app, id) == (before ? ToggleState.Off : ToggleState.On), () => $"'{id}' did not keep what was set");
            ((TogglePattern)app.Find(id).GetCurrentPattern(TogglePattern.Pattern)).Toggle();
            await WaitForCore(second, key, before);
        }

        Press(app, "Settings.Tab." + SettingsTabs.Network);
        ((TogglePattern)app.Find("Settings.BlockQuic").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "blockQuic", true);
        ((TogglePattern)app.Find("Settings.BlockQuic").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "blockQuic", false);

        // A change another window makes shows here without a press.
        await second.AskAsync("set_block_quic", """{ "enabled": true }""");
        Wait(() => StateOf(app, "Settings.BlockQuic") == ToggleState.On, () => "the window did not follow the core");
        await second.AskAsync("set_block_quic", """{ "enabled": false }""");
    }

    [Fact]
    public async Task TheGatewaySwitchWaitsForAConnectionAndSaysWhy()
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        var strings = Strings.For("en");
        using var app = AppSession.Start("--language", "en", "--page", Sections.Settings, "--pipe", service.PipeName);
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        Wait(() => app.Find("Settings.AutoConnect").Current.IsEnabled, () => "the settings did not turn on with the core");
        Press(app, "Settings.Tab." + SettingsTabs.Network);
        var gateway = app.Find("Settings.Gateway");
        Assert.Equal(strings["settings.gateway"], gateway.Current.Name);
        Assert.True(gateway.TryGetCurrentPattern(TogglePattern.Pattern, out _), "the gateway switch is a toggle");
        Wait(() => app.Find("Settings.GatewayReason").Current.Name == strings["gateway.reason.not_connected"], () => "the reason was not shown");
        Assert.False(app.Find("Settings.Gateway").Current.IsEnabled, "the gateway can be turned on while nothing is connected");
        var status = await second.AskAsync("gateway_status");
        Assert.False(status.GetProperty("on").GetBoolean());
        Assert.False(status.GetProperty("available").GetBoolean());
        Assert.Equal("not_connected", status.GetProperty("reason").GetString());
        Assert.Equal("198.18.0.2", status.GetProperty("dns").GetString());
    }

    [Fact]
    public async Task TheAgentAccessSwitchReachesTheCoreAndTheLogIsListed()
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        using var app = AppSession.Start("--language", "en", "--page", Sections.Settings, "--pipe", service.PipeName);
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        Wait(() => app.Find("Settings.AutoConnect").Current.IsEnabled, () => "the settings did not turn on with the core");
        Press(app, "Settings.Tab." + SettingsTabs.Advanced);

        // Off until the user turns it on, and the content level waits for it.
        Wait(() => app.Find("Settings.AgentAccess").Current.IsEnabled, () => "the agent switch did not turn on with the core");
        Assert.Equal(ToggleState.Off, StateOf(app, "Settings.AgentAccess"));
        Assert.False(app.Find("Settings.AgentContent").Current.IsEnabled, "the content level is offered while reading is off");
        Assert.False(app.Find("Settings.AgentAct").Current.IsEnabled, "the action switch is offered while reading is off");
        Assert.Equal(ToggleState.Off, StateOf(app, "Settings.AgentAct"));
        var configuration = app.Find("Settings.AgentConfig").Current.Name;
        Assert.Contains("mcpServers", configuration);
        Assert.Contains("anixops-mcp.exe", configuration);
        Press(app, "Settings.AgentConfigCopy");

        ((TogglePattern)app.Find("Settings.AgentAccess").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "read", true, "agent_access");
        Wait(() => app.Find("Settings.AgentContent").Current.IsEnabled, () => "the content level was not offered with reading on");
        // The switch keeps the content level the core holds; the action switch stays off.
        var access = await second.AskAsync("agent_access");
        Assert.Equal("summary", access.GetProperty("content").GetString());
        Assert.False(access.GetProperty("act").GetBoolean());

        // Actions: off until turned on, and each one is then confirmed by the user in a dialog (default off, on the core).
        Wait(() => app.Find("Settings.AgentAct").Current.IsEnabled, () => "the action switch was not offered with reading on");
        ((TogglePattern)app.Find("Settings.AgentAct").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "act", true, "agent_access");
        Assert.Equal("summary", (await second.AskAsync("agent_access")).GetProperty("content").GetString());

        // The core's access log shows in the list; clearing it empties the core's.
        Assert.Equal(JsonValueKind.Array, (await second.AskAsync("agent_access_log")).ValueKind);
        Press(app, "Settings.AgentLogClear");

        ((TogglePattern)app.Find("Settings.AgentAccess").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        await WaitForCore(second, "read", false, "agent_access");
        // Turning reading off turns actions off with it.
        await WaitForCore(second, "act", false, "agent_access");
        Wait(() => !app.Find("Settings.AgentContent").Current.IsEnabled, () => "the content level stayed on with reading off");
        Wait(() => !app.Find("Settings.AgentAct").Current.IsEnabled && StateOf(app, "Settings.AgentAct") == ToggleState.Off, () => "the action switch stayed on with reading off");
    }

    /// <summary>
    /// The check for a newer version (docs/network-behavior.md): after the button is pressed the
    /// group shows one of the three results (up to date, a newer version with the download link, or why it failed), whether
    /// or not the machine reaches the download page.
    /// </summary>
    [Fact]
    public void TheUpdateButtonAnswersWithAResultAndChecksNothingByItself()
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        var strings = Strings.For(Strings.English);
        using var app = AppSession.Start("--language", "en", "--page", Sections.Settings, "--pipe", service.PipeName);
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        Wait(() => app.Find("Settings.UpdateCheck").Current.IsEnabled, () => "the update button did not turn on with the core");
        Press(app, "Settings.UpdateCheck");
        string[] results =
        [
            strings["settings.update.current"].Split("{0}")[0],
            strings["settings.update.available"].Split("{0}")[0],
            strings["settings.update.failed"].Split("{0}")[0],
        ];
        Wait(
            () => app.Elements().FirstOrDefault(element => element.Current.AutomationId == "Settings.UpdateStatus") is { } status
                && results.Any(result => status.Current.Name.StartsWith(result, StringComparison.Ordinal)),
            () => "the check showed no result");
        if (app.Find("Settings.UpdateStatus").Current.Name.StartsWith(results[1], StringComparison.Ordinal))
        {
            Assert.Equal(strings["settings.update.open"], app.Find("Settings.UpdateOpen").Current.Name);
        }
    }

    private static async Task WaitForCore(SecondWindow second, string name, bool expected, string command = "runtime_snapshot")
    {
        var deadline = DateTime.UtcNow + Patience;
        while (true)
        {
            var answer = await second.AskAsync(command);
            if (answer.TryGetProperty(name, out var value) && value.ValueKind == (expected ? JsonValueKind.True : JsonValueKind.False))
            {
                return;
            }
            Assert.True(DateTime.UtcNow < deadline, $"the core never said {name} = {expected}");
            await Task.Delay(200);
        }
    }

    [Theory]
    [MemberData(nameof(Looks))]
    public async Task EveryTabLooksTheSameAsTheOthersOfTheApp(string language, string theme)
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        using var app = AppSession.Start("--language", language, "--theme", theme, "--page", Sections.Settings, "--pipe", service.PipeName);
        Wait(() => app.SettingsWindow() is not null, () => "the settings window did not open");
        Wait(() => app.Find("Settings.AutoConnect").Current.IsEnabled, () => "the settings did not turn on with the core");
        foreach (var tab in SettingsTabs.All)
        {
            Press(app, "Settings.Tab." + tab);
            Thread.Sleep(400);
            app.Screenshot($"settings-{tab}-{language}-{theme}", settings: true);
        }
    }
}
