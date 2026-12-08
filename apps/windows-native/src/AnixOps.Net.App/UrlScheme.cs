using Microsoft.Win32;

namespace AnixOps.Net.App;

/// <summary>
/// The <c>anixops://</c> scheme. The installer registers it for all users (installer/windows-native/Package.wxs, under
/// HKEY_CLASSES_ROOT); a copy of the app that was not installed (unpacked, built) registers it for the signed-in user the first
/// time it runs, under HKEY_CURRENT_USER, so that the links open this program. A registration that exists is left as it is.
/// </summary>
internal static class UrlScheme
{
    public const string Name = "anixops";

    /// <summary>Registers the scheme for the user unless it is registered already.</summary>
    public static void EnsureRegistered(string program)
    {
        try
        {
            using (var existing = Registry.ClassesRoot.OpenSubKey(Name))
            {
                if (existing?.GetValue("URL Protocol") is not null)
                {
                    return;
                }
            }
            using var scheme = Registry.CurrentUser.CreateSubKey(@"Software\Classes\" + Name);
            scheme.SetValue("", "URL:AnixOps Net");
            scheme.SetValue("URL Protocol", "");
            using var icon = scheme.CreateSubKey("DefaultIcon");
            icon.SetValue("", $"\"{program}\",0");
            using var command = scheme.CreateSubKey(@"shell\open\command");
            command.SetValue("", $"\"{program}\" \"%1\"");
        }
        catch (Exception error) when (error is UnauthorizedAccessException or System.Security.SecurityException or IOException)
        {
            // A registry that cannot be written leaves the links to the installer's registration.
        }
    }
}
