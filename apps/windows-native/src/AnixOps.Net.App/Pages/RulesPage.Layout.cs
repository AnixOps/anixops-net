using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

public sealed partial class RulesPage
{
    // The table of my rules needs its fixed columns (38 + 136 + 80 + 52 and the gaps) and a value column that can be read; the
    // inspector (300) beside it only when the pane has both. Narrower (the window's least size is about 600 here), the
    // inspector lies under the table, full width, so that no column is pushed out of view (docs/ui-ux.md, 主窗口最小尺寸).
    private const double BesideLeast = 860;
    private const double InspectorBelowHeight = 260;

    private double minePaneWidth;

    private void OnMinePaneSized(object sender, SizeChangedEventArgs e)
    {
        if (Math.Abs(e.NewSize.Width - minePaneWidth) < 1)
        {
            return;
        }
        minePaneWidth = e.NewSize.Width;
        PlaceInspector();
    }

    private void PlaceInspector()
    {
        var below = minePaneWidth > 0 && minePaneWidth < BesideLeast;
        // Under the table the inspector takes a part of the height that the least window does not have to spare: it is there
        // only for a rule that is chosen, and then the busiest rules (the inspector has the chosen rule's own hits) give
        // way to it, so that neither is cut off at the bottom of the window.
        var chosen = selected is { } index && index < document.Count;
        var underneath = inspectorOpen && below && chosen;
        InspectorColumn.Width = inspectorOpen && !below ? new GridLength(300) : new GridLength(0);
        InspectorRow.Height = underneath ? new GridLength(InspectorBelowHeight) : new GridLength(0);
        InspectorPane.Visibility = below && !underneath ? Visibility.Collapsed : Visibility.Visible;
        HitsBox.Visibility = underneath ? Visibility.Collapsed : Visibility.Visible;
        Grid.SetRow(InspectorPane, below ? 1 : 0);
        Grid.SetColumn(InspectorPane, below ? 0 : 1);
        Grid.SetColumnSpan(InspectorPane, below ? 2 : 1);
        InspectorPane.Width = below ? double.NaN : 300;
        InspectorPane.BorderThickness = below ? new Thickness(0, 1, 0, 0) : new Thickness(1, 0, 0, 0);
    }
}
