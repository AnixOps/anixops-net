using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The group 「监测节点」 of the member list in demo mode (<c>--mesh-variant monitors</c>): folded by default, with its
/// count in the header, and counted nowhere else. Both states are pictured; the pictures go through the geometry checks
/// (G1-G14) like the others.</summary>
public sealed class MeshMonitorTests
{
    private const string Header = "Mesh.GroupHeader." + MeshMembers.MonitorsKey;
    private const string Row = "Mesh.Select.m-9";

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMonitorGroupIsFoldedByDefault(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "monitors", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        var header = app.Find(Header);
        Assert.Equal(strings["mesh.monitors"] + " " + strings.Format("mesh.count", 1), header.Current.Name);
        Assert.Equal(strings["mesh.collapsed"], header.Current.HelpText);
        // Folded: the instance's row is not there, and the members' count does not include it.
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == Row);
        Assert.Equal(strings.Format("mesh.count", 5), app.Find("Mesh.Count").Current.Name);
        app.Screenshot($"mesh-monitors-folded-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMonitorGroupUnfoldsIntoItsInstances(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "monitors", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select(Header);
        app.Find(Row);
        app.WaitForName(Header, strings["mesh.monitors"] + " " + strings.Format("mesh.count", 1));
        Assert.Equal(strings["mesh.expanded"], app.Find(Header).Current.HelpText);
        Assert.Equal(strings.Format("mesh.count", 5), app.Find("Mesh.Count").Current.Name);
        app.Screenshot($"mesh-monitors-open-{theme}-{language}");
    }
}
