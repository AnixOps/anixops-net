namespace AnixOps.Net.Presentation;

/// <summary>
/// The settings window's group for the command-line tool <c>anixops</c> (docs/desktop-cli.md), without a window: where
/// the tool is, whether it is on the PATH, and the command the window copies. The MSI installs it beside the window and
/// puts that folder on the system PATH; the portable ZIP does not, and then the command copied adds the folder to the
/// current user's PATH, which the window cannot do for itself. The same as the Linux window's
/// apps/linux-native/src/settings_cli.rs.
/// </summary>
public static class CliTool
{
    public const string FileName = "anixops.exe";

    /// <summary>The command the window copies when the tool is on the PATH.</summary>
    public const string TryCommand = "anixops status";

    /// <summary>Where the tool is: beside the window's own folder's files.</summary>
    public static string Path(string windowFolder) => System.IO.Path.Combine(windowFolder, FileName);

    /// <summary>Whether a file named <c>anixops.exe</c> is in a folder of <paramref name="pathVariable"/>.</summary>
    public static bool OnPath(string? pathVariable, Func<string, bool> exists)
    {
        if (string.IsNullOrWhiteSpace(pathVariable))
        {
            return false;
        }
        foreach (var entry in pathVariable.Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            var folder = entry.Trim().Trim('"');
            if (folder.Length == 0)
            {
                continue;
            }
            string candidate;
            try
            {
                candidate = System.IO.Path.Combine(folder, FileName);
            }
            catch (ArgumentException)
            {
                // A character a path cannot hold: not a folder to look in.
                continue;
            }
            if (exists(candidate))
            {
                return true;
            }
        }
        return false;
    }

    /// <summary>
    /// The command to copy: one that runs the tool when it is on the PATH, else the PowerShell that adds its folder to the
    /// current user's PATH once (a quote in the folder's name is doubled, as PowerShell reads a single-quoted string).
    /// </summary>
    public static string Command(string tool, bool onPath)
    {
        if (onPath)
        {
            return TryCommand;
        }
        var folder = System.IO.Path.GetDirectoryName(tool) ?? "";
        var quoted = "'" + folder.Replace("'", "''") + "'";
        return $"$d = {quoted}; $p = [Environment]::GetEnvironmentVariable('Path', 'User'); "
            + "if (($p -split ';') -notcontains $d) { [Environment]::SetEnvironmentVariable('Path', (($p + ';' + $d).TrimStart(';')), 'User') }";
    }

    /// <summary>The wording id of the sentence under the group.</summary>
    public static string NoteWording(bool onPath) => onPath ? "settings.cli_note_in_path_windows" : "settings.cli_note_path";
}
