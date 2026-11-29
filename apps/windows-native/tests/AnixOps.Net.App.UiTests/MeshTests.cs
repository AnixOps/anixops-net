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

    [Fact]
    public void TheJoinSwitchIsOffInDemoMode()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        var join = app.Find("Mesh.Join");
        Assert.False(join.Current.IsEnabled);
    }
}
