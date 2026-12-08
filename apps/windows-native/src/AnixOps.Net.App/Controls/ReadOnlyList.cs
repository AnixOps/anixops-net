using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Controls;

/// <summary>
/// A list that shows rows and has nothing to choose. A list without selection offers no UI Automation pattern and takes no
/// keyboard focus itself, so a screen reader and the keyboard could not reach the list as a whole, only its rows. This one
/// is a single-selection list that never keeps a selection: it is reached like every other list, and what is pressed on a
/// row is the row's own control.
/// </summary>
public static class ReadOnlyList
{
    /// <summary>Makes <paramref name="list"/> a list that can be reached and keeps no selection.</summary>
    public static void Keep(ListView list)
    {
        list.SelectionMode = ListViewSelectionMode.Single;
        list.IsItemClickEnabled = false;
        list.SelectionChanged += (_, _) =>
        {
            if (list.SelectedIndex >= 0)
            {
                list.SelectedIndex = -1;
            }
        };
    }
}
