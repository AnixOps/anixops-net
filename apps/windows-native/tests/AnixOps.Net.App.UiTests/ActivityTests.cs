using System;
using System.Linq;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The activity page: its controls are all there, named, and no placeholder stands in for them.</summary>
public sealed class ActivityTests
{
    private static readonly string[] Locators =
    [
        "Activity.Session", "Activity.LastError", "Activity.ConfigCheck", "Activity.Diagnostics", "Activity.Capture",
        "Activity.CaptureClear", "Activity.Export", "Activity.Sessions", "Activity.SessionSave", "Activity.Logs",
        "Activity.LogLevel", "Activity.LogsClear", "Activity.TrafficStats", "Activity.PathLatency",
    ];

    [Theory]
    [InlineData(Strings.Chinese)]
    [InlineData(Strings.English)]
    public void EveryControlOfThePageIsThereAndNamed(string language)
    {
        var strings = Strings.For(language);
        // A pipe nobody listens on, so that a service installed on this machine is not found instead.
        using var app = AppSession.Start("--language", language, "--page", Sections.Activity, "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        app.WaitForName("Page.Title", strings["nav.activity"]);
        foreach (var locator in Locators)
        {
            var element = app.Find(locator);
            Assert.False(string.IsNullOrWhiteSpace(element.Current.Name), $"'{locator}' has no name");
        }
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Page.Unfinished");
        app.Screenshot($"activity-no-core-{language}");
    }

    [Fact]
    public void TheCaptureSwitchIsNamedAndWaitsForTheEngine()
    {
        var strings = Strings.For(Strings.English);
        using var app = AppSession.Start("--language", "en", "--page", Sections.Activity, "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        var capture = app.Find("Activity.Capture");
        Assert.Equal(strings["activity.capture"], capture.Current.Name);
        Assert.True(capture.TryGetCurrentPattern(TogglePattern.Pattern, out _), "the capture switch has no toggle state");
        // No core, so no engine: the switch is disabled and the caption says why. The toggling itself is checked by the parity gate with a connected core.
        Assert.False(capture.Current.IsEnabled, "the capture switch is enabled with no engine");
        Assert.Equal(strings["activity.capture.idle"], app.Find("Activity.CaptureState").Current.Name);
    }
}
