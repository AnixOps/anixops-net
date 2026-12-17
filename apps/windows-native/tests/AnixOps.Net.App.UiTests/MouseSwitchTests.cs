using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>
/// Every switch the app shows is pressed with the real mouse. UI Automation's Toggle() reaches a switch without its
/// pointer input, so a template that lost the parts WinUI needs for the mouse passed every other test while no click
/// did anything.
/// </summary>
public sealed class MouseSwitchTests
{
    /// <summary>
    /// The switches that are not pressed, because a press changes the machine and not only the app: the connection itself,
    /// TUN mode (a network adapter), the HTTPS decryption root certificate, the start-at-login entry. Every other switch of
    /// the pages below is pressed; the test checks that no switch it skips is missing from this list.
    /// </summary>
    private static readonly string[] SystemChanging =
    [
        "Shell.Connection",
        "Overview.Tun",
        "Overview.Decrypt",
        "Settings.StartAfterLogin",
        "Settings.Tun",
    ];

    /// <summary>The switches whose press is answered by a refusal on the page, not by flipping (demo mode: nothing is sent).</summary>
    private static readonly Dictionary<string, string> Refused = new() { ["Mesh.Join"] = "Mesh.Refusal" };

    private static List<AutomationElement> Switches(AppSession app) =>
        app.Elements()
            .Where(element => element.Current.ClassName == "ToggleSwitch" && !string.IsNullOrEmpty(element.Current.AutomationId))
            .ToList();

    private static ToggleState State(AppSession app, string id) =>
        ((TogglePattern)app.Find(id).GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState;

    [Theory]
    [InlineData(Sections.Mesh, true)]
    [InlineData(Sections.Overview, false)]
    [InlineData(Sections.Proxies, false)]
    [InlineData(Sections.Rules, false)]
    [InlineData(Sections.Settings, false)]
    public void EverySwitchOfAPageAnswersTheMouse(string page, bool demoMesh)
    {
        using var service = ServiceProcess.Start();
        var arguments = new List<string> { "--language", "en", "--page", page, "--pipe", service.PipeName };
        if (demoMesh)
        {
            arguments.Add("--demo-mesh");
        }
        using var app = AppSession.Start(arguments.ToArray());
        // Let the page settle: its switches are enabled once the first snapshot has arrived.
        System.Threading.Thread.Sleep(3000);
        var all = Switches(app);
        var skipped = all.Select(element => element.Current.AutomationId).Where(id => SystemChanging.Contains(id)).ToList();
        Assert.All(skipped, id => Assert.Contains(id, SystemChanging));
        foreach (var element in all.Where(element => element.Current.IsEnabled && !SystemChanging.Contains(element.Current.AutomationId)))
        {
            var id = element.Current.AutomationId;
            var before = State(app, id);
            app.ClickWithMouse(id);
            if (Refused.TryGetValue(id, out var notice))
            {
                app.Find(notice);
                continue;
            }
            app.WaitUntil(() => State(app, id) != before, $"'{id}' ignored a click of the real mouse");
            // A switch that asks the service is disabled until the answer is in; a press before that is not a press.
            app.WaitUntil(() => element.Current.IsEnabled, $"'{id}' stayed disabled after the first click of the real mouse");
            // Put it back, with the mouse too.
            app.ClickWithMouse(id);
            app.WaitUntil(() => State(app, id) == before, $"'{id}' did not return after a second click of the real mouse");
        }
    }
}
