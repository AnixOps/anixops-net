using System;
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
/// Every page at the window's least size (<see cref="WindowLimits"/>, docs/ui-ux.md "主窗口最小尺寸"): the pictures are named
/// <c>narrow-&lt;page&gt;-&lt;theme&gt;-&lt;language&gt;</c> and their layout files go through the same checks as the pictures at the
/// default size (G1-G14, the cut and the heights of the controls). The settings window cannot be sized and has no picture here.
/// </summary>
public sealed class NarrowWindowTests
{
    private static string Idle() => "AnixOpsNet.Test." + Guid.NewGuid().ToString("N");

    private static void Until(Func<bool> done, string failure)
    {
        var deadline = DateTime.UtcNow + TimeSpan.FromSeconds(30);
        while (!done())
        {
            Assert.True(DateTime.UtcNow < deadline, failure);
            Thread.Sleep(50);
        }
    }

    [Fact]
    public void TheWindowCannotBeSizedBelowItsLeastSize()
    {
        using var app = AppSession.Start("--language", "en", "--pipe", Idle());
        var least = app.LeastSize();
        Assert.Equal(WindowLimits.Physical(app.OuterSize().Dpi), least);
        Assert.Equal(least, app.Resize(least.Width - 200, least.Height - 150));
        Assert.Equal(least, app.Resize(120, 120));
        // Asking for the least size is accepted as it is, and a window already at it stays.
        Assert.Equal(least, app.Resize(least.Width, least.Height));
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMeshMembersArePicturedAtTheLeastSize(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Find("Mesh.Views");
        app.ResizeToLeast();
        app.Screenshot($"narrow-mesh-members-{theme}-{language}");
    }

    [Fact]
    public void TheDetailsOfAMemberArePicturedAtTheLeastSize()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "zh", "--theme", "light", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.ResizeToLeast();
        // lon-host is a host: it advertises virtual machines. At this width the details lie over the list.
        app.Select("Mesh.Select.m-3");
        app.WaitForName("Mesh.Detail.Title", "lon-host");
        app.Screenshot("narrow-mesh-detail-light-zh");
    }

    [Fact]
    public void TheMeshSubnetsArePicturedAtTheLeastSize()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "zh", "--theme", "light", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.ResizeToLeast();
        app.Select("Mesh.View.Subnets");
        app.Find("Mesh.SubnetRow.192.168.20.0/24");
        app.Select("Mesh.SubnetToggle.10.127.3.0/24");
        app.Find("Mesh.Child.subnet.10.127.3.0/24.build-1");
        app.Screenshot("narrow-mesh-subnets-light-zh");
    }

    [Fact]
    public void TheMeshPathsArePicturedAtTheLeastSize()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "zh", "--theme", "light", "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "paths", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.ResizeToLeast();
        app.Select("Mesh.View.Paths");
        app.Find("Mesh.Paths.Policy");
        app.Find("Mesh.Paths.Link.0");
        app.Find("Mesh.Paths.Custom.p-1");
        app.Screenshot("narrow-mesh-paths-light-zh");
    }

    [Fact]
    public void ThisDeviceInTheMeshIsPicturedAtTheLeastSize()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "zh", "--theme", "light", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.ResizeToLeast();
        app.Select("Mesh.View.Own");
        app.Find("Mesh.Own.Identity.name");
        app.Find("Mesh.Own.Subnet.1.Advertise");
        app.Screenshot("narrow-mesh-own-light-zh");
    }

    [Theory]
    [InlineData("zh")]
    [InlineData("en")]
    public void TheOverviewIsPicturedAtTheLeastSize(string language)
    {
        using var app = AppSession.Start("--language", language, "--theme", "light", "--pipe", Idle());
        app.Find("Overview.Connect");
        app.ResizeToLeast();
        app.Screenshot($"narrow-overview-light-{language}");
    }

    [Fact]
    public async Task TheProxiesWithANodeArePicturedAtTheLeastSize()
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "en", "--theme", "light", "--page", Sections.Proxies, "--pipe", service.PipeName);
        app.Find("Proxies.Notice");
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        using var server = new SubscriptionServer(_ => "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.20:11111#Alpha");
        await second.AskAsync("import_subscription", JsonSerializer.Serialize(new { location = server.Link }));
        var list = app.Find("Proxies.List");
        Until(
            () =>
            {
                try
                {
                    return list.FindAll(TreeScope.Descendants, new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem)).Count == 1;
                }
                catch (ElementNotAvailableException)
                {
                    return false;
                }
            },
            "the node is not on the page");
        app.ResizeToLeast();
        app.Screenshot("narrow-proxies-light-en");
    }

    [Theory]
    [InlineData("mine")]
    [InlineData("sets")]
    [InlineData("data")]
    [InlineData("dns")]
    public void TheRulesArePicturedAtTheLeastSize(string tab)
    {
        using var app = AppSession.Start(
            "--language", "zh", "--theme", "light", "--page", Sections.Rules, "--demo-rules", "--rules-tab", tab, "--pipe", Idle());
        app.WaitForName("Page.Title", Strings.For("zh")["nav.rules"]);
        app.ResizeToLeast();
        app.Screenshot($"narrow-rules-{tab}-light-zh");
    }

    [Fact]
    public void ARuleChosenAtTheLeastSizeShowsItsInspectorBelowTheTable()
    {
        using var app = AppSession.Start(
            "--language", "zh", "--theme", "light", "--page", Sections.Rules, "--demo-rules", "--rules-tab", "mine", "--pipe", Idle());
        app.WaitForName("Page.Title", Strings.For("zh")["nav.rules"]);
        app.ResizeToLeast();
        var list = app.Find("Rules.List");
        app.WaitUntil(() => list.FindFirst(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem)) is not null, "the table has no row");
        var row = list.FindFirst(TreeScope.Descendants, new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem))!;
        Assert.True(row.TryGetCurrentPattern(SelectionItemPattern.Pattern, out var selection), "a rule row cannot be chosen");
        ((SelectionItemPattern)selection).Select();
        // Narrower than the width where the inspector sits at the right, a chosen rule puts it below the table.
        var inspector = app.Find("Rules.Inspector");
        app.WaitUntil(() => !inspector.Current.IsOffscreen && !inspector.Current.BoundingRectangle.IsEmpty, "the inspector is not on the page");
        app.Screenshot("narrow-rules-mine-selected-light-zh");
    }

    [Fact]
    public void TheRequestsArePicturedAtTheLeastSize()
    {
        using var app = AppSession.Start("--language", "en", "--theme", "light", "--page", Sections.Requests, "--demo-rows", "200");
        app.WaitForName("Page.Title", Strings.For("en")["nav.requests"]);
        app.ResizeToLeast();
        app.Screenshot("narrow-requests-light-en");
    }

    [Fact]
    public void TheActivityIsPicturedAtTheLeastSize()
    {
        using var app = AppSession.Start("--language", "zh", "--theme", "light", "--page", Sections.Activity, "--pipe", Idle());
        app.WaitForName("Page.Title", Strings.For("zh")["nav.activity"]);
        app.ResizeToLeast();
        app.Screenshot("narrow-activity-light-zh");
    }

    [Fact]
    public void TheExtensionsArePicturedAtTheLeastSize()
    {
        using var app = AppSession.Start("--language", "zh", "--theme", "light", "--page", Sections.Extensions, "--pipe", Idle());
        app.WaitForName("Page.Title", Strings.For("zh")["nav.extensions"]);
        app.ResizeToLeast();
        app.Screenshot("narrow-extensions-light-zh");
    }
}
