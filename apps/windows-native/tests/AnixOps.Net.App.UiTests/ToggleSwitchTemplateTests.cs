using System;
using System.IO;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>A guard on the source of the switch template, which needs no window: WinUI's ToggleSwitch looks these parts up by name.</summary>
public sealed class ToggleSwitchTemplateTests
{
    [Theory]
    [InlineData("SwitchAreaGrid")]
    [InlineData("SwitchThumb")]
    [InlineData("SwitchKnobBounds")]
    [InlineData("KnobTranslateTransform")]
    public void TheSwitchTemplateKeepsThePartsWinUiTakesThePointerFrom(string part)
    {
        var root = new DirectoryInfo(AppContext.BaseDirectory);
        while (root is not null && !File.Exists(Path.Combine(root.FullName, "AnixOps.Net.slnx")))
        {
            root = root.Parent;
        }
        Assert.NotNull(root);
        var xaml = File.ReadAllText(Path.Combine(root!.FullName, "src", "AnixOps.Net.App", "Theme", "MacStyle.xaml"));
        var start = xaml.IndexOf("<Style x:Key=\"MacSwitchStyle\"", StringComparison.Ordinal);
        Assert.True(start >= 0, "the switch style is gone");
        var end = xaml.IndexOf("</Style>", start, StringComparison.Ordinal);
        Assert.Contains($"x:Name=\"{part}\"", xaml[start..end]);
    }
}
