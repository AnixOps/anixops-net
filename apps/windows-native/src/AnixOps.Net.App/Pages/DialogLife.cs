using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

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
        Tidy(dialog);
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

    /// <summary>
    /// Makes the row of buttons at the foot of <paramref name="dialog"/> look like the foot of a macOS sheet. The system's dialog
    /// spreads its buttons over the whole width (a lone Close button is as wide as half the dialog); this keeps them at the right
    /// edge, each at its own width but not narrower than 80, in the order the system puts them. The buttons are parts of the
    /// dialog's template, so they can only be reached once it is open. A dialog whose template does not have them is left as it is.
    /// </summary>
    public static void Tidy(ContentDialog dialog)
    {
        dialog.Opened += (_, _) =>
        {
            if (Find(dialog, "CommandSpace") is not Grid commands)
            {
                return;
            }
            commands.HorizontalAlignment = HorizontalAlignment.Right;
            // A column that shares what is left would still be as wide as the dialog; one that fits its button is not.
            foreach (var column in commands.ColumnDefinitions)
            {
                if (column.Width.IsStar)
                {
                    column.Width = GridLength.Auto;
                }
            }
            foreach (var child in commands.Children)
            {
                if (child is Button { Visibility: Visibility.Visible } button)
                {
                    button.MinWidth = 80;
                    // The default button is drawn by the system's accent style (the template names it itself, so the look's
                    // cannot replace it), which is 32 high: it takes the push button's measures, like the others.
                    button.MinHeight = (double)Application.Current.Resources["MacControlHeight"];
                    button.Padding = (Thickness)Application.Current.Resources["MacControlPadding"];
                    button.CornerRadius = (CornerRadius)Application.Current.Resources["MacButtonRadius"];
                    button.HorizontalAlignment = HorizontalAlignment.Stretch;
                }
            }
        };
    }

    // The element of the visual tree under <parent> with this name, or null.
    private static FrameworkElement? Find(DependencyObject parent, string name)
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);
            if (child is FrameworkElement { Name: var found } element && found == name)
            {
                return element;
            }
            if (Find(child, name) is { } inside)
            {
                return inside;
            }
        }
        return null;
    }
}
