using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App;

/// <summary>
/// The one place a window has for a dialog: a <see cref="ContentDialog"/> over a root stands alone, a second one fails. The
/// first-run questions, the question of an imported link and its failures are asked one after the other through this.
/// </summary>
internal static class RootDialogs
{
    private static readonly SemaphoreSlim Place = new(1, 1);

    /// <summary>Shows <paramref name="dialog"/> when the window has no other dialog open; the result is what the user pressed.</summary>
    public static async Task<ContentDialogResult> ShowAsync(ContentDialog dialog)
    {
        await Place.WaitAsync();
        try
        {
            // Another dialog (an AI tool's question, which this class does not queue) can hold the window's place: wait for it.
            for (var attempt = 0; ; attempt++)
            {
                try
                {
                    return await dialog.ShowAsync();
                }
                catch (COMException) when (attempt < 60)
                {
                    await Task.Delay(1000);
                }
            }
        }
        finally
        {
            Place.Release();
        }
    }

    /// <summary>A dialog in the look of the app's others, over <paramref name="root"/>.</summary>
    public static ContentDialog Make(XamlRoot root, string language, string title, object content, string automationId)
    {
        var dialog = new ContentDialog
        {
            Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"],
            Title = title,
            Content = content,
            XamlRoot = root,
            RequestedTheme = (root.Content as FrameworkElement)?.ActualTheme ?? ElementTheme.Default,
            Language = language,
        };
        Pages.DialogLife.Tidy(dialog);
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetAutomationId(dialog, automationId);
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(dialog, title);
        return dialog;
    }
}
