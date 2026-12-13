using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The paths part of the mesh page: the policy, links and custom path cards, and the member groups. See <see cref="MeshPage"/>.
/// </summary>
public sealed partial class MeshPage
{
    // Paths: three sections, read only.

    private void DrawPaths(MeshPathsShown paths)
    {
        PathsPanel.Children.Clear();
        PathsPanel.Children.Add(Section(strings!["mesh.paths.default"], PolicyCard(paths)));
        PathsPanel.Children.Add(Section(strings["mesh.paths.links"], LinksCard(paths)));
        // A device-managed network, or one that is not saved here, is shown as it is: no way to add, edit or remove, and one sentence that says why.
        // Without the engine's command (capabilities.mesh_commands) the paths are read-only too.
        PathsPanel.Children.Add(Section(strings["mesh.paths.custom"], CustomCard(paths), paths.CanEdit && !paths.ReadOnly ? AddPathButton() : null));
    }

    // A heading above a card.
    private FrameworkElement Section(string title, FrameworkElement card, Button? action = null)
    {
        var stack = new StackPanel { Spacing = 4 };
        var heading = new TextBlock { Text = title, Style = Look("MeshStrong") };
        AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level2);
        if (action is null)
        {
            stack.Children.Add(heading);
        }
        else
        {
            // The part's one action stands at the right of its heading.
            var head = new Grid { ColumnSpacing = 8 };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.Children.Add(heading);
            action.VerticalAlignment = VerticalAlignment.Center;
            head.Children.Add(At(action, 1));
            stack.Children.Add(head);
        }
        stack.Children.Add(card);
        return stack;
    }

    // A card of the paths view, with a hairline between its rows.
    private Border Card(IEnumerable<FrameworkElement> lines)
    {
        var stack = new StackPanel();
        foreach (var line in lines)
        {
            if (stack.Children.Count > 0)
            {
                stack.Children.Add(Hairline());
            }
            stack.Children.Add(line);
        }
        return new Border { Style = Look("MeshCard"), Child = stack };
    }

    // A line of such a card, with the columns after the first of the given widths.
    private Grid PathLine(double[]? widths)
    {
        var line = new Grid { ColumnSpacing = 16, Padding = (Thickness)Resources["MeshFactPadding"] };
        UiGeometry.SetRole(line, "row");
        line.RowDefinitions.Add(new RowDefinition { MinHeight = (double)Resources["MeshIconSize"] });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        foreach (var width in widths ?? Array.Empty<double>())
        {
            line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(width) });
        }
        return line;
    }

    private Grid PathHead(double[] widths, params (string Text, bool Right)[] columns)
    {
        var line = PathLine(widths);
        for (var index = 0; index < columns.Length; index++)
        {
            var head = new TextBlock { Text = columns[index].Text, Style = Look("MeshNote"), TextWrapping = TextWrapping.NoWrap };
            if (columns[index].Right)
            {
                head.HorizontalAlignment = HorizontalAlignment.Right;
            }
            line.Children.Add(At(head, index));
        }
        return line;
    }

    private Border PolicyCard(MeshPathsShown paths)
    {
        var line = PathLine([]);
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line.Children.Add(new TextBlock { Text = strings!["mesh.paths.policy"], Style = Look("MeshCellSecondary") });
        var value = new TextBlock { Text = paths.Policy, Style = Look("MeshCell"), HorizontalAlignment = HorizontalAlignment.Right };
        AutomationProperties.SetAutomationId(value, "Mesh.Paths.Policy");
        line.Children.Add(At(value, 1));
        var lines = new List<FrameworkElement> { line };
        if (paths.ManagedNote is { } note)
        {
            var sentence = PathLine(null);
            var text = new TextBlock { Text = note, Style = Look("MeshCellSecondary"), TextWrapping = TextWrapping.Wrap };
            AutomationProperties.SetAutomationId(text, "Mesh.Paths.ManagedNote");
            sentence.Children.Add(text);
            lines.Add(sentence);
        }
        return Card(lines);
    }

    private Border LinksCard(MeshPathsShown paths)
    {
        var lines = new List<FrameworkElement>();
        if (paths.LinksEmpty is { } empty)
        {
            var line = PathLine(null);
            var text = new TextBlock { Text = empty, Style = Look("MeshCellSecondary") };
            AutomationProperties.SetAutomationId(text, "Mesh.Paths.LinksEmpty");
            line.Children.Add(text);
            lines.Add(line);
            return Card(lines);
        }
        lines.Add(PathHead(
            LinkWidths,
            (strings!["mesh.column.link"], false),
            (strings["mesh.column.state"], false),
            (strings["mesh.column.border"], false),
            (strings["mesh.column.latency"], true),
            (strings["mesh.column.loss"], true)));
        for (var index = 0; index < paths.Links.Count; index++)
        {
            var link = paths.Links[index];
            var line = PathLine(LinkWidths);
            AutomationProperties.SetAutomationId(line, "Mesh.Paths.Link." + index);
            AutomationProperties.SetName(line, link.Title);
            var title = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
            title.Children.Add(new TextBlock { Text = link.Title, Style = Look("MeshCell") });
            if (link.Via is { } via)
            {
                title.Children.Add(new TextBlock { Text = via, Style = Look("MeshNote") });
            }
            line.Children.Add(At(title, 0));
            line.Children.Add(At(StateCell(link.State, link.StateTone), 1));
            line.Children.Add(At(Plain(link.Borders, "MeshCellSecondary"), 2));
            line.Children.Add(At(LatencyCell(link.Latency, link.LatencyTone), 3));
            line.Children.Add(At(Plain(link.Loss, "MeshNumber", right: true), 4));
            lines.Add(line);
        }
        return Card(lines);
    }

    private Border CustomCard(MeshPathsShown paths)
    {
        var lines = new List<FrameworkElement>();
        if (paths.CustomEmpty is { } empty)
        {
            var line = PathLine(null);
            var text = new TextBlock { Text = empty, Style = Look("MeshCellSecondary") };
            AutomationProperties.SetAutomationId(text, "Mesh.Paths.CustomEmpty");
            line.Children.Add(text);
            lines.Add(line);
            return Card(lines);
        }
        var editable = paths.CanEdit && !paths.ReadOnly;
        double[]? actions = editable ? [(double)Resources["MeshIconSize"]] : null;
        var heading = PathLine(actions);
        heading.Children.Add(PathTitle(Plain(strings!["mesh.column.target"], "MeshNote"), Plain(strings["mesh.column.state"], "MeshNote")));
        lines.Add(heading);
        IReadOnlyList<MeshCustomShown> shown = customAll ? paths.Custom : paths.Custom.Take(PathsFolded).ToList();
        foreach (var path in shown)
        {
            lines.Add(CustomPathLine(path, actions));
        }
        if (paths.Custom.Count > PathsFolded)
        {
            // Beyond five the list folds in place; the add action stays at the heading (N26).
            var fold = PathLine(null);
            var toggle = new HyperlinkButton
            {
                Content = customAll ? strings["mesh.path.show_less"] : strings.Format("mesh.path.show_all", paths.Custom.Count),
                Padding = new Thickness(0),
            };
            AutomationProperties.SetAutomationId(toggle, "Mesh.Paths.Fold");
            toggle.Click += (_, _) =>
            {
                customAll = !customAll;
                Draw(force: true);
            };
            focusable["Mesh.Paths.Fold"] = toggle;
            fold.Children.Add(toggle);
            lines.Add(fold);
        }
        return Card(lines);
    }

    // A state as a dot in its colour and the word.
    private StackPanel StateCell(string text, MeshTone tone)
    {
        var cell = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        cell.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(tone)) });
        cell.Children.Add(new TextBlock { Text = text, Style = Look("MeshCell") });
        return cell;
    }

    private FrameworkElement BuildGroup(MeshGroupShown group)
    {
        var open = groupOpen.TryGetValue(group.Key, out var chosen) ? chosen : group.Open;
        var stack = new StackPanel();
        // A row of the group is a line of the card, after a hairline; the first of the first group follows the table's header.
        var first = true;
        void Add(FrameworkElement line)
        {
            if (!first)
            {
                stack.Children.Add(Hairline());
            }
            first = false;
            stack.Children.Add(line);
        }
        if (group.Summary is { } summary)
        {
            Add(BuildSummary(group, summary, open, false));
            pins.Add(new Pin(group.Key, stack, () => BuildSummary(group, summary, open, true)));
            if (open)
            {
                foreach (var range in summary.Ranges)
                {
                    Add(BuildRange(range));
                }
            }
        }
        else if (group.Title is not null)
        {
            Add(BuildHeader(group, open, false));
            pins.Add(new Pin(group.Key, stack, () => BuildHeader(group, open, true)));
        }
        // Without a title the list is not grouped: its rows are always there.
        if (open || group.Title is null)
        {
            foreach (var row in sorting.Order(group.Rows))
            {
                Add(BuildRow(row));
            }
        }
        return stack;
    }
}
