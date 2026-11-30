using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// Knows whether a <see cref="ContentDialog"/> is on screen, so that the page that opened it can close it
/// without touching a dialog that is not. <c>Hide()</c> on a dialog whose popup is gone, which is what a page
/// finds when its window is closing and it is unloaded, is an access violation inside WinUI, not an exception.
/// </summary>
public sealed class DialogLife
{
    private readonly ContentDialog dialog;
    private bool open;

    public DialogLife(ContentDialog dialog)
    {
        this.dialog = dialog;
        dialog.Opened += (_, _) => open = true;
        dialog.Closed += (_, _) => open = false;
    }

    /// <summary>Hides the dialog if it is open and the window it belongs to is still there; otherwise does nothing.</summary>
    public void Hide()
    {
        if (!open)
        {
            return;
        }
        // The window's content is gone while the window closes: the popup went with it.
        if (dialog.XamlRoot?.Content is null)
        {
            open = false;
            return;
        }
        dialog.Hide();
    }
}
