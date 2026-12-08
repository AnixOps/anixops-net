using System;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The rules page, with the made-up rules of <c>--demo-rules</c> (no core is asked): the tabs, the table and its hit counts,
/// the forms behind the toolbar and the DNS choice.</summary>
public sealed class RulesTests
{
    // A pipe nobody listens on: the demo needs no core, and a service installed on this machine is not found instead.
    private static AppSession Start(string language, string theme, string? tab = null)
    {
        var arguments = new System.Collections.Generic.List<string>
        {
            "--language", language, "--theme", theme, "--page", Sections.Rules, "--demo-rules",
            "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"),
        };
        if (tab is not null)
        {
            arguments.Add("--rules-tab");
            arguments.Add(tab);
        }
        return AppSession.Start(arguments.ToArray());
    }

    private static void Press(AppSession app, string automationId)
    {
        var button = app.Find(automationId);
        Assert.True(button.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke), $"'{automationId}' cannot be pressed");
        ((InvokePattern)invoke).Invoke();
    }

    private static void Choose(AppSession app, string automationId)
    {
        app.Select(automationId);
        var tab = app.Find(automationId);
        Assert.True(tab.TryGetCurrentPattern(SelectionItemPattern.Pattern, out var selection), $"'{automationId}' cannot be selected");
        Assert.True(((SelectionItemPattern)selection).Current.IsSelected, $"'{automationId}' is not reported as selected");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void MyRulesShowTheTableTheHitsAndWhatImportingLeftOut(string language, string theme)
    {
        var strings = Strings.For(language);
        using var app = Start(language, theme);
        app.WaitForName("Page.Title", strings["nav.rules"]);
        app.WaitForName("Rules.Count", strings.Format("rules.count", 7));
        app.Find("Rules.List");
        app.Find("Rules.Hits");
        app.Find("Rules.ImportWarnings");
        // Nothing is chosen yet: the inspector says so, and the buttons that act on a rule are the toolbar's.
        app.Find("Rules.Add");
        app.Find("Rules.MyEdit");
        app.Find("Rules.HitsClear");
        app.Screenshot($"rules-mine-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light", "sets")]
    [InlineData("en", "dark", "sets")]
    [InlineData("zh", "light", "data")]
    [InlineData("en", "light", "data")]
    [InlineData("zh", "light", "dns")]
    [InlineData("en", "dark", "dns")]
    public void EveryTabHasItsPage(string language, string theme, string tab)
    {
        var strings = Strings.For(language);
        using var app = Start(language, theme, tab);
        app.WaitForName("Page.Title", strings["nav.rules"]);
        switch (tab)
        {
            case "sets":
                app.Find("Rules.RuleSets");
                app.Find("Rules.RuleSetsUpdate");
                break;
            case "data":
                app.Find("Rules.DataLists");
                app.Find("Rules.DeviceNames");
                app.Find("Rules.DataListAdd");
                app.Find("Rules.DeviceAdd");
                break;
            default:
                app.Find("Rules.DnsPreset");
                app.Find("Rules.CustomDns");
                app.Find("Rules.FakeIp");
                app.Find("Rules.CustomDnsSave");
                break;
        }
        app.Screenshot($"rules-{tab}-{theme}-{language}");
    }

    [Fact]
    public void TheTabsSwitchThePage()
    {
        using var app = Start("en", "light");
        Choose(app, "Rules.TabSets");
        app.Find("Rules.RuleSets");
        Choose(app, "Rules.TabData");
        app.Find("Rules.DataLists");
        Choose(app, "Rules.TabDns");
        app.Find("Rules.DnsPreset");
        Choose(app, "Rules.TabMine");
        app.Find("Rules.List");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("en", "dark")]
    public void ANewRuleIsWrittenInADialog(string language, string theme)
    {
        var strings = Strings.For(language);
        using var app = Start(language, theme);
        app.Find("Rules.List");
        Press(app, "Rules.Add");
        app.Find("Rules.Add.Dialog");
        app.Find("Rules.Add.Kind");
        app.Find("Rules.Add.Value");
        app.Find("Rules.Add.Policy");
        Assert.Equal(strings["rules.field.no_resolve"], app.Find("Rules.Add.NoResolve").Current.Name);
        app.Screenshot($"rules-add-{theme}-{language}", form: true);
    }

    [Fact]
    public void TheRuleTextIsEditedInADialog()
    {
        var strings = Strings.For("en");
        using var app = Start("en", "light");
        app.Find("Rules.List");
        Press(app, "Rules.MyEdit");
        app.Find("Rules.Edit.Dialog");
        var text = app.Find("Rules.MyRules");
        Assert.Equal(strings["rules.my_rules"], text.Current.Name);
        Assert.True(text.TryGetCurrentPattern(ValuePattern.Pattern, out var value));
        Assert.Contains("DOMAIN-SUFFIX,intranet.example.com,DIRECT", ((ValuePattern)value).Current.Value, StringComparison.Ordinal);
        Assert.Equal(strings["rules.my_save"], app.Find("Rules.MySave").Current.Name);
        Assert.Equal(strings["rules.my_revert"], app.Find("Rules.MyRevert").Current.Name);
        app.Screenshot("rules-edit-light-en", form: true);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("en", "dark")]
    public void TheTesterSaysWhichRuleMatches(string language, string theme)
    {
        var strings = Strings.For(language);
        using var app = Start(language, theme);
        app.Find("Rules.List");
        Press(app, "Rules.Test");
        app.Find("Rules.Test.Dialog");
        app.SetText("Rules.TestInput", "files.example.com");
        Press(app, "Rules.TestRun");
        // The result is two lines: the rule that matched and the route.
        var matched = strings.Format("rules.test.matched", "DOMAIN-SUFFIX,files.example.com");
        var deadline = DateTime.UtcNow + TimeSpan.FromSeconds(30);
        while (!app.Find("Rules.TestResult").Current.Name.StartsWith(matched, StringComparison.Ordinal))
        {
            Assert.True(DateTime.UtcNow < deadline, "the tester did not answer");
            System.Threading.Thread.Sleep(50);
        }
        Assert.Contains(strings.Format("rules.test.route", "Proxy \u2192 Node 1"), app.Find("Rules.TestResult").Current.Name, StringComparison.Ordinal);
        app.Screenshot($"rules-test-{theme}-{language}", form: true);
    }

    [Fact]
    public void ADataListAndADeviceNameAreAddedInDialogs()
    {
        using var app = Start("en", "light", "data");
        Press(app, "Rules.DataListAdd");
        app.Find("Rules.DataAdd.Dialog");
        app.Find("Rules.DataName");
        app.Find("Rules.DataUrl");
        app.Screenshot("rules-data-add-light-en", form: true);
    }

    [Fact]
    public void TheDnsChoiceIsSwitchedAtOnce()
    {
        var strings = Strings.For("en");
        using var app = Start("en", "light", "dns");
        app.Find("Rules.DnsPreset");
        Assert.Equal(strings["rules.dns.system"], app.Find("Rules.DnsPreset.System").Current.Name);
        app.Select("Rules.DnsPreset.Encrypted");
        app.WaitForName("Rules.DnsPreset.Encrypted", strings["rules.dns.encrypted"]);
        app.Screenshot("rules-dns-encrypted-light-en");
    }

    [Fact]
    public void TheRoutingModeIsOnEveryTabAndTheListsCanBeReached()
    {
        var strings = Strings.For("en");
        using var app = Start("en", "light");
        Assert.Equal(strings["rules.routing_mode"], app.Find("Rules.RoutingMode").Current.Name);
        Assert.Equal(strings["network.routing.rule"], app.Find("Rules.RoutingMode.Rule").Current.Name);
        Assert.True(app.Find("Rules.Hits").TryGetCurrentPattern(SelectionPattern.Pattern, out _), "the hit list offers no selection pattern");
        Choose(app, "Rules.TabSets");
        Assert.True(app.Find("Rules.RuleSets").TryGetCurrentPattern(SelectionPattern.Pattern, out _), "the rule set list offers no selection pattern");
        Choose(app, "Rules.TabData");
        Assert.True(app.Find("Rules.DataLists").TryGetCurrentPattern(SelectionPattern.Pattern, out _), "the data list offers no selection pattern");
        Assert.True(app.Find("Rules.DeviceNames").TryGetCurrentPattern(SelectionPattern.Pattern, out _), "the device list offers no selection pattern");
        Choose(app, "Rules.TabDns");
        app.Find("Rules.RoutingMode");
    }
}
