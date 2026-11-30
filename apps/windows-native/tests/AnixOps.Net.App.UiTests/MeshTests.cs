using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The mesh page, pictured in demo mode: the CI core has the mesh closed, so the demo snapshot stands in for it.</summary>
public sealed class MeshTests
{
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMembersViewIsPictured(string language, string theme)
    {
        var strings = Strings.For(language);
        // The demo snapshot is made in the app, but the shared views that read it are the core's: the service is needed.
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.WaitForName("Page.Title", strings["nav.mesh"]);
        // The header appears once the demo answers have been read.
        app.Find("Mesh.Network");
        app.Find("Mesh.Views");
        app.Screenshot($"mesh-members-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMembersLoadingStateIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "joining", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // The network is being joined and has no members yet: skeleton rows (they show once the wait took 300 ms), not
        // an empty list and not a line of text.
        app.Find("Mesh.Loading");
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Mesh.Empty");
        app.Screenshot($"mesh-members-loading-{theme}-{language}");
    }

    [Fact]
    public void ThePressOfAColumnNameSortsAndThePressAgainReverses()
    {
        var strings = Strings.For("en");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // The list starts sorted by name, ascending; the name of the column says so.
        app.WaitForHelp("Mesh.Head.name", strings["mesh.sort.ascending"]);
        app.Select("Mesh.Head.name");
        app.WaitForHelp("Mesh.Head.name", strings["mesh.sort.descending"]);
        app.Select("Mesh.Head.latency");
        app.WaitForHelp("Mesh.Head.latency", strings["mesh.sort.ascending"]);
        app.WaitForHelp("Mesh.Head.name", "");
    }

    [Fact]
    public void ACopyButtonSaysCopiedInItsOwnPlaceAndThenGoesBack()
    {
        var strings = Strings.For("en");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.CopyDomain");
        app.WaitForName("Mesh.CopyDomain", strings["node.copied"]);
        app.WaitForName("Mesh.CopyDomain", strings["mesh.domain.copy"]);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    [InlineData("en", "dark")]
    public void TheSubnetsViewIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Subnets");
        app.Find("Mesh.SubnetRow.192.168.20.0/24");
        // The host group unfolds into its virtual machines.
        app.Select("Mesh.SubnetToggle.10.127.3.0/24");
        app.Find("Mesh.Child.subnet.10.127.3.0/24.build-1");
        // The external range is a row of its own, named by its whole range.
        app.Find("Mesh.SubnetRow.100.101.2.3/32");
        app.Screenshot($"mesh-subnets-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    [InlineData("en", "dark")]
    public void ThePathsViewIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "paths", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Paths");
        app.Find("Mesh.Paths.Policy");
        app.Find("Mesh.Paths.Link.0");
        app.Find("Mesh.Paths.Custom.p-1");
        app.Screenshot($"mesh-paths-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheDetailsOfAMemberArePictured(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // lon-host is a host: it advertises virtual machines.
        app.Select("Mesh.Select.m-3");
        app.WaitForName("Mesh.Detail.Title", "lon-host");
        app.Find("Mesh.Detail.Copy.domain");
        app.Find("Mesh.Detail.Copy.address");
        Assert.Equal(strings["mesh.detail.close"], app.Find("Mesh.Detail.Close").Current.Name);
        app.Screenshot($"mesh-detail-{theme}-{language}");
    }

    [Fact]
    public void TheDetailsOfASubnetAreOpenedAndClosed()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Subnets");
        app.Select("Mesh.SubnetSelect.10.127.3.0/24");
        app.WaitForName("Mesh.Detail.Title", "10.127.3.0/24");
        app.Select("Mesh.Detail.Close");
        app.WaitUntilGone("Mesh.Detail.Title");
    }

    [Fact]
    public void TheJoinSwitchIsEnabledInDemoModeAndSaysWhyItChangesNothing()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        var join = app.Find("Mesh.Join");
        // A switch that is on and greyed out reads as broken: it is enabled, and a press is answered on the page.
        Assert.True(join.Current.IsEnabled);
        Assert.Equal(ToggleState.On, ((TogglePattern)join.GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
        ((TogglePattern)join.GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        app.Find("Mesh.Refusal");
        // Nothing was sent: the switch is as the network is.
        Assert.Equal(ToggleState.On, ((TogglePattern)app.Find("Mesh.Join").GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
    }
}
