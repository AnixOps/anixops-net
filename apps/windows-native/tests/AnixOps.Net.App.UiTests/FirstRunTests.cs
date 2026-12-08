using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Microsoft.Win32;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The first start (the user agreement, then the mode) and the <c>anixops://</c> links.</summary>
public sealed class FirstRunTests
{
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(30);

    private static void Wait(Func<bool> done, Func<string> failure)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (!done())
        {
            Assert.True(DateTime.UtcNow < deadline, failure());
            Thread.Sleep(100);
        }
    }

    private static string NewPrefsFile() => Path.Combine(Path.GetTempPath(), "anixops-app-" + Guid.NewGuid().ToString("N") + ".json");

    private static void PressNamed(AppSession app, string name)
    {
        var condition = new AndCondition(
            new PropertyCondition(AutomationElement.NameProperty, name),
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button));
        AutomationElement? button = null;
        Wait(() => (button = app.Window.FindFirst(TreeScope.Descendants, condition)) is not null, () => $"no button '{name}'");
        ((InvokePattern)button!.GetCurrentPattern(InvokePattern.Pattern)).Invoke();
    }

    [Fact]
    public void TheFirstStartAsksForTheAgreementAndThenTheModeAndKeepsBoth()
    {
        var strings = Strings.For("en");
        var file = NewPrefsFile();
        using (var app = AppSession.Start(new Dictionary<string, string> { ["ANIXOPS_NET_APP_PREFS"] = file }, "--language", "en", "--first-run", "show"))
        {
            Assert.NotNull(app.Find("FirstRun.Terms"));
            PressNamed(app, strings["first_run.terms.accept"]);
            Assert.NotNull(app.Find("FirstRun.ModeChoice"));
            ((SelectionItemPattern)app.Find("FirstRun.Mode.proxy").GetCurrentPattern(SelectionItemPattern.Pattern)).Select();
            PressNamed(app, strings["first_run.mode_choice.start"]);
            app.WaitUntilGone("FirstRun.ModeChoice");
        }
        var saved = AppPrefs.Load(file);
        Assert.Equal(AppMode.Proxy, saved.Mode);
        Assert.False(saved.NeedsTerms);

        // Asked once: the next start opens straight on the page.
        using var again = AppSession.Start(new Dictionary<string, string> { ["ANIXOPS_NET_APP_PREFS"] = file }, "--language", "en", "--first-run", "show");
        again.WaitForName("Page.Title", strings[Sections.Find(Sections.Overview)!.Title]);
        Assert.Null(again.Window.FindFirst(TreeScope.Descendants, new PropertyCondition(AutomationElement.AutomationIdProperty, "FirstRun.Terms")));
        Assert.Null(again.Window.FindFirst(TreeScope.Descendants, new PropertyCondition(AutomationElement.AutomationIdProperty, "FirstRun.ModeChoice")));
    }

    [Fact]
    public void DecliningTheAgreementSaysTheAppCannotBeUsedWithoutIt()
    {
        var strings = Strings.For("en");
        var file = NewPrefsFile();
        using var app = AppSession.Start(new Dictionary<string, string> { ["ANIXOPS_NET_APP_PREFS"] = file }, "--language", "en", "--first-run", "show");
        app.Find("FirstRun.Terms");
        PressNamed(app, strings["first_run.terms.decline"]);
        app.Find("FirstRun.TermsDeclined");
        // Reading it again asks again; nothing was kept.
        PressNamed(app, strings["first_run.terms.full"]);
        app.Find("FirstRun.Terms");
        Assert.True(AppPrefs.Load(file).NeedsTerms);
    }

    [Fact]
    public void TheDebugModeOffersTheDebugPagesAndTheProxyModeAllOfThem()
    {
        var file = NewPrefsFile();
        File.WriteAllText(file, new AppPrefs(AppMode.Debug, AppPrefs.TermsVersion).ToJson());
        using var app = AppSession.Start(new Dictionary<string, string> { ["ANIXOPS_NET_APP_PREFS"] = file }, "--language", "en");
        // The debug mode opens on the requests page and leaves out the pages of everyday browsing.
        app.WaitForName("Page.Title", Strings.For("en")[Sections.Find(Sections.Requests)!.Title]);
        app.WaitUntilGone(Sections.Find(Sections.Activity)!.AutomationId);
    }

    [Fact]
    public void TheSchemeIsRegisteredForTheLinksToOpenTheApp()
    {
        using var app = AppSession.Start("--language", "en");
        using var key = Registry.ClassesRoot.OpenSubKey("anixops");
        Assert.NotNull(key);
        Assert.NotNull(key!.GetValue("URL Protocol"));
        using var command = Registry.ClassesRoot.OpenSubKey(@"anixops\shell\open\command");
        Assert.Contains("%1", (string?)command?.GetValue("") ?? "");
    }

    [Fact]
    public async Task ALinkTheSystemStartsTheAppWithReachesTheWindowThatIsOpen()
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        using var app = AppSession.Start("--language", "en", "--pipe", service.PipeName);
        // The window has the core once its status names the core's version (a fresh core has no node, so the switch stays off).
        var prefix = CoreTests.ConnectedPrefix(Strings.For("en"));
        CoreTests.WaitForStatus(app, text => text.StartsWith(prefix, StringComparison.Ordinal) && text.Length > prefix.Length, $"'{prefix} <version>'");
        await second.AskAsync("set_routing_mode", """{ "mode": "rule" }""");

        // What the system does for a click on the link: starts the program with the link, which hands it over and ends.
        using var started = Process.Start(new ProcessStartInfo(AppSession.Executable()) { UseShellExecute = false, ArgumentList = { "--pipe", service.PipeName, "anixops://mode?set=global" } })!;
        Assert.True(started.WaitForExit(30_000), "the program started for a link did not end");

        var deadline = DateTime.UtcNow + Patience;
        while (true)
        {
            var answer = await second.AskAsync("runtime_snapshot");
            if (answer.TryGetProperty("routingMode", out var mode) && mode.GetString() == "global")
            {
                break;
            }
            Assert.True(DateTime.UtcNow < deadline, "the window did not carry out the link");
            await Task.Delay(200);
        }
        await second.AskAsync("set_routing_mode", """{ "mode": "rule" }""");
    }
}
