using System;
using System.Net.NetworkInformation;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Text.Json;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The overview page: it says what the core says, and its button connects and disconnects.</summary>
public sealed class OverviewTests
{
    private const string State = "Overview.State";
    private const string Detail = "Overview.Detail";
    private const string Connect = "Overview.Connect";
    private const string Node = "Overview.Node";
    private const string DownloadRate = "Overview.DownloadRate";
    private const string UploadRate = "Overview.UploadRate";
    private const string DownloadTotal = "Overview.DownloadTotal";
    private const string UploadTotal = "Overview.UploadTotal";
    private const string Connections = "Overview.Connections";

    // Starting the engine on a busy CI machine takes its time.
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(90);

    private static string Name(AppSession app, string automationId) => app.Find(automationId).Current.Name;

    private static string WaitFor(AppSession app, string automationId, Func<string, bool> done, string expected)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (true)
        {
            var text = Name(app, automationId);
            if (done(text))
            {
                return text;
            }
            Assert.True(DateTime.UtcNow < deadline, $"'{automationId}' reads '{text}', expected {expected}");
            Thread.Sleep(50);
        }
    }

    private static void WaitForEnabled(AppSession app, string automationId, bool enabled)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (app.Find(automationId).Current.IsEnabled != enabled)
        {
            Assert.True(DateTime.UtcNow < deadline, $"'{automationId}' did not become {(enabled ? "enabled" : "disabled")}");
            Thread.Sleep(50);
        }
    }

    private static void Press(AppSession app, string automationId)
    {
        var button = app.Find(automationId);
        Assert.True(button.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke), $"'{automationId}' cannot be pressed");
        ((InvokePattern)invoke).Invoke();
    }

    [Theory]
    [InlineData(Strings.Chinese)]
    [InlineData(Strings.English)]
    public void WithoutTheServiceThereIsNothingToPress(string language)
    {
        var strings = Strings.For(language);
        // A pipe nobody listens on, so that a service installed on this machine is not found instead.
        using var app = AppSession.Start("--language", language, "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        app.WaitForName(Detail, strings["overview.no_core"]);
        Assert.Equal(strings["overview.state.disconnected"], Name(app, State));
        var button = app.Find(Connect);
        Assert.Equal(strings["overview.connect"], button.Current.Name);
        Assert.False(button.Current.IsEnabled);
        Assert.Equal(Overview.Unknown, Name(app, Node));
        Assert.Equal(Overview.Unknown, Name(app, DownloadRate));
        Assert.Equal(Overview.Unknown, Name(app, UploadRate));
        Assert.Equal(Overview.Unknown, Name(app, Connections));
        app.Screenshot($"overview-no-core-{language}");
    }

    [Theory]
    [InlineData(Strings.Chinese, "light")]
    [InlineData(Strings.English, "dark")]
    public async Task TheButtonConnectsAndDisconnectsThroughTheService(string language, string theme)
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", language, "--theme", theme, "--pipe", service.PipeName);

        // A new installation: no node, so nothing to connect through.
        app.WaitForName(Node, strings["overview.node.none"]);
        Assert.Equal(strings["overview.state.disconnected"], Name(app, State));
        Assert.False(app.Find(Connect).Current.IsEnabled);

        // Connecting writes the second window's proxy settings, not the machine's real ones.
        await using var second = await SecondWindow.JoinAsync(service.PipeName);

        // Traffic leaves directly: connecting works without a node, and needs no server anywhere.
        await second.AskAsync("set_direct_egress", """{ "enabled": true }""");
        app.WaitForName(Node, strings["overview.node.direct"]);
        WaitForEnabled(app, Connect, true);
        Assert.Equal(strings["overview.connect"], Name(app, Connect));

        Press(app, Connect);
        WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
        WaitFor(app, Connect, text => text == strings["overview.disconnect"], $"'{strings["overview.disconnect"]}'");
        WaitForEnabled(app, Connect, true);
        // The counters are the engine's own: numbers with units, not the mark for "unknown".
        var rate = new Regex(@"^\d+(\.\d)? (B|KB|MB|GB)/s$");
        WaitFor(app, DownloadRate, rate.IsMatch, "a rate");
        Assert.Matches(rate, Name(app, UploadRate));
        Assert.Matches(@"^\d+$", Name(app, Connections));
        var total = new Regex(Regex.Escape(strings["overview.total"]).Replace(@"\{0}", @"\d+(\.\d)? (B|KB|MB|GB)"));
        Assert.Matches(total, Name(app, DownloadTotal));
        Assert.Matches(total, Name(app, UploadTotal));
        Assert.True(second.Proxy.Read().Enabled, "connecting did not point the second window's proxy settings at the engine");
        Assert.Equal("connected", (await second.AskAsync(Overview.Command)).GetProperty("state").GetString());
        app.Screenshot($"overview-connected-{language}-{theme}");

        Press(app, Connect);
        WaitFor(app, State, text => text == strings["overview.state.disconnected"], $"'{strings["overview.state.disconnected"]}'");
        WaitFor(app, Connect, text => text == strings["overview.connect"], $"'{strings["overview.connect"]}'");
        WaitFor(app, DownloadRate, text => text == Overview.Unknown, "no rate");
        Assert.Equal(Overview.Unknown, Name(app, Connections));
        Assert.False(second.Proxy.Read().Enabled, "disconnecting left the proxy settings pointing at the engine");
        Assert.Equal("disconnected", (await second.AskAsync(Overview.Command)).GetProperty("state").GetString());
    }

    private const string Routing = "Overview.RoutingMode";
    private const string TunMode = "Overview.Tun";
    private const string TunNote = "Overview.TunNote";

    // What the core names its adapter (platform-windows, WindowsTunSettings::default).
    private const string AdapterName = "AnixOps Net";

    private static bool Selected(AppSession app, string automationId) =>
        ((SelectionItemPattern)app.Find(automationId).GetCurrentPattern(SelectionItemPattern.Pattern)).Current.IsSelected;

    private static bool IsOn(AppSession app, string automationId) =>
        ((TogglePattern)app.Find(automationId).GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState == ToggleState.On;

    private static void Choose(AppSession app, string automationId)
    {
        var option = app.Find(automationId);
        Assert.True(option.TryGetCurrentPattern(SelectionItemPattern.Pattern, out var selection), $"'{automationId}' cannot be chosen");
        ((SelectionItemPattern)selection).Select();
    }

    private static void Flip(AppSession app, string automationId)
    {
        var toggle = app.Find(automationId);
        Assert.True(toggle.TryGetCurrentPattern(TogglePattern.Pattern, out var pattern), $"'{automationId}' cannot be switched");
        ((TogglePattern)pattern).Toggle();
    }

    private static void WaitUntil(Func<bool> done, Func<string> failure)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (!done())
        {
            Assert.True(DateTime.UtcNow < deadline, failure());
            Thread.Sleep(50);
        }
    }

    /// <summary>Waits until the core, asked from the second window, says this about the routing mode and TUN mode.</summary>
    private static async Task WaitForCoreAsync(SecondWindow second, string routing, bool tun)
    {
        var deadline = DateTime.UtcNow + Patience;
        NetworkMode last;
        while (true)
        {
            last = NetworkMode.Read(await second.AskAsync(NetworkMode.Command));
            if (NetworkMode.Name(last.Routing) == routing && last.Tun == tun)
            {
                return;
            }
            Assert.True(DateTime.UtcNow < deadline, $"the core says {NetworkMode.Name(last.Routing)} and TUN {last.Tun}, expected {routing} and TUN {tun}");
            await Task.Delay(50);
        }
    }

    [Theory]
    [InlineData(Strings.Chinese, "light")]
    [InlineData(Strings.English, "dark")]
    public async Task TheRoutingModeAndTunSwitchChangeTheCoreAndFollowIt(string language, string theme)
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", language, "--theme", theme, "--pipe", service.PipeName);
        await using var second = await SecondWindow.JoinAsync(service.PipeName);

        // The names are the window's own wording, and the footnote says what TUN mode does.
        foreach (var mode in NetworkMode.Modes)
        {
            Assert.Equal(strings[NetworkMode.WordingId(mode)], app.Find($"{Routing}.{mode}").Current.Name);
        }
        Assert.Equal(strings["network.routing"], app.Find(Routing).Current.Name);
        Assert.Equal(strings["overview.tun"], app.Find(TunMode).Current.Name);
        app.WaitForName(TunNote, strings["network.tun.note"]);

        // A new installation uses the rules and has TUN mode off; the window shows that once the core answers.
        WaitUntil(() => Selected(app, $"{Routing}.Rule"), () => "the rule mode is not the one chosen at the start");
        Assert.False(IsOn(app, TunMode));
        WaitForEnabled(app, TunMode, true);

        // The window changes the core: the core's own answer says so.
        Choose(app, $"{Routing}.Global");
        await WaitForCoreAsync(second, "global", tun: false);
        app.Screenshot($"overview-routing-global-{language}-{theme}");
        Choose(app, $"{Routing}.Direct");
        await WaitForCoreAsync(second, "direct", tun: false);
        Choose(app, $"{Routing}.Rule");
        await WaitForCoreAsync(second, "rule", tun: false);

        // The core changes: the window follows it at the next poll.
        await second.AskAsync(NetworkMode.SetRoutingCommand, """{ "mode": "global" }""");
        WaitUntil(() => Selected(app, $"{Routing}.Global"), () => "the window does not show the mode the core was given");
        await second.AskAsync(NetworkMode.SetRoutingCommand, """{ "mode": "rule" }""");
        WaitUntil(() => Selected(app, $"{Routing}.Rule"), () => "the window does not show the rule mode again");

        // The TUN switch: on, then off, each one the core's state.
        Flip(app, TunMode);
        await WaitForCoreAsync(second, "rule", tun: true);
        WaitUntil(() => IsOn(app, TunMode), () => "the switch is not on while the core says TUN mode is on");
        app.Screenshot($"overview-tun-on-{language}-{theme}");
        Flip(app, TunMode);
        await WaitForCoreAsync(second, "rule", tun: false);
        WaitUntil(() => !IsOn(app, TunMode), () => "the switch is on while the core says TUN mode is off");
        await second.AskAsync(NetworkMode.SetTunCommand, """{ "enabled": true }""");
        WaitUntil(() => IsOn(app, TunMode), () => "the window does not show that the core turned TUN mode on");
        await second.AskAsync(NetworkMode.SetTunCommand, """{ "enabled": false }""");
        WaitUntil(() => !IsOn(app, TunMode), () => "the window does not show that the core turned TUN mode off");

        // While connected the TUN switch and the routing mode are both still on offer.
        // Traffic leaves directly, so that connecting needs no server (and the second window's proxy settings are written).
        await second.AskAsync("set_direct_egress", """{ "enabled": true }""");
        WaitForEnabled(app, Connect, true);
        Press(app, Connect);
        WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
        WaitForEnabled(app, TunMode, true);
        WaitForEnabled(app, $"{Routing}.Global", true);
        Choose(app, $"{Routing}.Global");
        await WaitForCoreAsync(second, "global", tun: false);
        // The engine restarts on the new mode and stays connected.
        WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
        Press(app, Connect);
        WaitFor(app, State, text => text == strings["overview.state.disconnected"], $"'{strings["overview.state.disconnected"]}'");
        WaitForEnabled(app, TunMode, true);
        Choose(app, $"{Routing}.Rule");
        await WaitForCoreAsync(second, "rule", tun: false);
    }

    /// <summary>
    /// TUN mode as the user turns it, connected: the switch reconnects the running core, which makes the Wintun
    /// adapter, and turning it off while still connected removes the adapter again. It changes this machine's
    /// routes for a few seconds, so it runs only where it is asked for (a CI step of its own, with the service's
    /// <c>wintun.dll</c> beside it), like the service's own TUN tests.
    /// </summary>
    [Fact]
    public async Task TheTunSwitchMakesAndRemovesTheServicesAdapterWhileConnected()
    {
        if (Environment.GetEnvironmentVariable("ANIXOPS_NET_TUN_TESTS") != "1" || Environment.GetEnvironmentVariable("ANIXOPS_NET_INSTALLED") == "1" || !ServiceProcess.Available())
        {
            return;
        }
        var strings = Strings.For(Strings.English);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", Strings.English, "--theme", "light", "--pipe", service.PipeName);
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        Assert.Null(Array.Find(NetworkInterface.GetAllNetworkInterfaces(), adapter => adapter.Name == AdapterName));

        // Nothing leaves the machine through a node: the traffic goes out directly.
        await second.AskAsync("set_direct_egress", """{ "enabled": true }""");
        await second.AskAsync(NetworkMode.SetRoutingCommand, """{ "mode": "direct" }""");
        WaitForEnabled(app, TunMode, true);

        try
        {
            WaitForEnabled(app, Connect, true);
            Press(app, Connect);
            WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
            Assert.Null(Array.Find(NetworkInterface.GetAllNetworkInterfaces(), adapter => adapter.Name == AdapterName));

            // Connected, the switch is still on offer; turning it on reconnects and makes the adapter. The first
            // time the driver is installed too, which takes a while.
            WaitForEnabled(app, TunMode, true);
            Flip(app, TunMode);
            await WaitForCoreAsync(second, "direct", tun: true);
            WaitUntil(() => IsOn(app, TunMode), () => "the switch is not on while the core says TUN mode is on");
            WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
            WaitUntil(
                () => Array.Find(NetworkInterface.GetAllNetworkInterfaces(), adapter => adapter.Name == AdapterName) is { OperationalStatus: OperationalStatus.Up },
                () => "the service made no adapter for the TUN switch while connected");
            WaitForEnabled(app, TunMode, true);
            app.Screenshot("overview-tun-connected-en-light");

            // Off again while still connected: the adapter goes, the connection stays.
            Flip(app, TunMode);
            await WaitForCoreAsync(second, "direct", tun: false);
            WaitUntil(() => !IsOn(app, TunMode), () => "the switch is on while the core says TUN mode is off");
            WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
            WaitUntil(
                () => Array.Find(NetworkInterface.GetAllNetworkInterfaces(), adapter => adapter.Name == AdapterName) is null,
                () => "the adapter is still there after TUN mode was turned off while connected");
        }
        finally
        {
            if (app.Find(Connect).Current.Name == strings["overview.disconnect"])
            {
                Press(app, Connect);
            }
        }

        WaitFor(app, State, text => text == strings["overview.state.disconnected"], $"'{strings["overview.state.disconnected"]}'");
        WaitForEnabled(app, TunMode, true);
    }
    /// <summary>
    /// The panels under the counters, against the real service: each has the names the parity gate looks for, the
    /// connect button names its shortcut, and while connected the lists and the exit panel hold what the core says.
    /// </summary>
    [Theory]
    [InlineData(Strings.Chinese, "light")]
    [InlineData(Strings.English, "dark")]
    public async Task ThePanelsShowTheSubscriptionTheSpeedTheDelayAndTheConnections(string language, string theme)
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", language, "--theme", theme, "--pipe", service.PipeName);
        await using var second = await SecondWindow.JoinAsync(service.PipeName);

        // The shortcut is named for UI Automation, and the panels carry the catalogue's names.
        Assert.Contains("Ctrl+Shift+C", app.Find(Connect).Current.AcceleratorKey, StringComparison.OrdinalIgnoreCase);
        foreach (var (id, wording) in new[]
        {
            ("Overview.TrafficChart", "overview.traffic_chart"),
            ("Overview.SubscriptionUpdate", "overview.subscription_update"),
            ("Overview.DelayRetest", "overview.delay_retest"),
            ("Overview.Delay", "overview.delay"),
            ("Overview.TopTraffic", "overview.top_traffic"),
            ("Overview.TopApps", "overview.top_apps"),
            ("Overview.EgressSplit", "overview.egress_split"),
            ("Overview.Recent", "overview.recent"),
        })
        {
            Assert.Equal(strings[wording], app.Find(id).Current.Name);
        }

        // Without a subscription the card says so and the update button waits.
        app.WaitForName("Overview.Subscription", strings["overview.subscription.none"]);
        Assert.False(app.Find("Overview.SubscriptionUpdate").Current.IsEnabled);
        // Not connected: nothing is timed.
        Assert.False(app.Find("Overview.DelayRetest").Current.IsEnabled);
        Assert.Equal(Overview.Unknown, Name(app, "Overview.TrafficPeak"));

        // Connected, the speed is sampled: the peak is a rate, and the chart is there.
        await second.AskAsync("set_direct_egress", """{ "enabled": true }""");
        WaitForEnabled(app, Connect, true);
        Press(app, Connect);
        WaitFor(app, State, text => text == strings["overview.state.connected"], $"'{strings["overview.state.connected"]}'");
        WaitFor(app, "Overview.TrafficPeak", text => text.Contains("/s", StringComparison.Ordinal), "a peak rate");
        Assert.NotNull(app.Find("Overview.TrafficChart"));
        // The exit address row is there; its text is the address, or the mark while the probe has not answered.
        Assert.False(string.IsNullOrEmpty(Name(app, "Overview.EgressIp")));
        Assert.False(string.IsNullOrEmpty(Name(app, "Overview.DirectProbe")));
        app.Screenshot($"overview-panels-{language}-{theme}");

        Press(app, Connect);
        WaitFor(app, State, text => text == strings["overview.state.disconnected"], $"'{strings["overview.state.disconnected"]}'");
        WaitFor(app, "Overview.TrafficPeak", text => text == Overview.Unknown, "no peak after disconnecting");
    }
}
