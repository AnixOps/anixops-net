using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class CliToolTests
{
    [Fact]
    public void TheToolIsBesideTheWindow()
    {
        Assert.Equal(@"C:\Program Files\AnixOps\Net\anixops.exe", CliTool.Path(@"C:\Program Files\AnixOps\Net\"));
        Assert.Equal(@"C:\Program Files\AnixOps\Net\anixops.exe", CliTool.Path(@"C:\Program Files\AnixOps\Net"));
    }

    [Fact]
    public void ThePathIsSearchedForTheTool()
    {
        var present = new Func<string, bool>(path => path == @"C:\Program Files\AnixOps\Net\anixops.exe");
        Assert.True(CliTool.OnPath(@"C:\Windows;C:\Program Files\AnixOps\Net", present));
        // The MSI's entry ends with a backslash, and entries may be quoted.
        Assert.True(CliTool.OnPath(@"C:\Windows;""C:\Program Files\AnixOps\Net\""", present));
        Assert.False(CliTool.OnPath(@"C:\Windows;C:\Tools", present));
        Assert.False(CliTool.OnPath("", present));
        Assert.False(CliTool.OnPath(null, present));
        Assert.False(CliTool.OnPath(";;  ;", present));
        // A character no path holds is skipped, not an error.
        Assert.False(CliTool.OnPath("C:\\bad|<>\0dir;C:\\Windows", present));
    }

    [Fact]
    public void OnThePathTheCommandRunsTheTool()
    {
        Assert.Equal("anixops status", CliTool.Command(@"C:\Program Files\AnixOps\Net\anixops.exe", true));
    }

    [Fact]
    public void OffThePathTheCommandAddsTheFolderToTheUsersPathOnce()
    {
        var command = CliTool.Command(@"D:\Portable Net\anixops.exe", false);
        Assert.Contains("$d = 'D:\\Portable Net';", command);
        Assert.Contains("GetEnvironmentVariable('Path', 'User')", command);
        Assert.Contains("-notcontains $d", command);
        Assert.Contains("SetEnvironmentVariable('Path'", command);
        // The user's own PATH, never the machine's.
        Assert.DoesNotContain("'Machine'", command);
        // A quote in the folder's name does not end the string.
        Assert.Contains("$d = 'D:\\o''neil';", CliTool.Command(@"D:\o'neil\anixops.exe", false));
    }

    [Fact]
    public void EveryWordOfTheGroupIsInEveryLanguage()
    {
        string[] ids =
        [
            "settings.cli_group", "settings.cli_location", "settings.cli_copy", "settings.cli_copied",
            CliTool.NoteWording(true), CliTool.NoteWording(false),
        ];
        foreach (var language in Strings.Languages)
        {
            Assert.All(ids, id => Assert.NotEmpty(Strings.For(language)[id]));
        }
    }
}
