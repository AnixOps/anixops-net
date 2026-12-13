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
/// The subnets table of the mesh page, the column heads and the sticky group header. See <see cref="MeshPage"/>.
/// </summary>
public sealed partial class MeshPage
{
    // Subnets.

    private void DrawSubnets(MeshSubnetsShown table)
    {
        SubnetStack.Children.Clear();
        Write(SubnetsEmpty, table.Empty);
        Write(SubnetsRefused, table.Refused);
        SubnetsCard.Visibility = table.Empty is null ? Visibility.Visible : Visibility.Collapsed;
        foreach (var row in table.Rows)
        {
            SubnetStack.Children.Add(Hairline());
            SubnetStack.Children.Add(BuildSubnet(row));
        }
    }

    // One subnet: the compact line, and under it what it unfolds into (virtual machines of a host group, the other
    // advertisers, the ranges it overlaps).
    private FrameworkElement BuildSubnet(MeshSubnetShown row)
    {
        var key = "subnet:" + row.Id;
        var expandable = row.Children.Count > 0;
        var open = expandable && rowOpen.TryGetValue(key, out var chosen) && chosen;
        var stack = new StackPanel();
        var line = NewLine(SubnetWidths);
        Choose(line, row.Id);
        AutomationProperties.SetAutomationId(line, "Mesh.SubnetRow." + row.Id);
        AutomationProperties.SetName(line, row.Display);

        // The unfold button's place, the name, and after it what is said of the subnet: the same cell as a member's.
        var lead = new Grid { Width = 28, Height = 28 };
        if (expandable)
        {
            var button = new Button { Content = Chevron(open), Style = Look("MeshIconButton") };
            var id = "Mesh.SubnetToggle." + row.Id;
            AutomationProperties.SetAutomationId(button, id);
            AutomationProperties.SetName(button, row.Display);
            AutomationProperties.SetHelpText(button, OpenWord(open));
            button.Click += (_, _) => Toggle(rowOpen, key, !open);
            focusable[id] = button;
            lead.Children.Add(button);
        }
        // A named network is listed by its name, with its range after it as a secondary text; an unnamed one by its range.
        var named = row.Label is not null;
        var shownName = row.Label ?? row.Display;
        var title = new TextBlock { Style = Look("MeshCell") };
        if (!named)
        {
            Monospaced(title);
        }
        var choose = NameButton(title, "Mesh.SubnetSelect." + row.Id, row.Id, named ? row.Label + " " + row.Display : row.Display);
        // Cut to the width of the button, which the strip decides on whatever the text inside is at the moment.
        MiddleEllipsis.Set(title, shownName, choose);
        ToolTipService.SetToolTip(title, named ? row.Label + "\n" + row.Display : row.Display);
        var notes = new List<FrameworkElement>();
        if (named)
        {
            notes.Add(Monospaced(new TextBlock { Text = row.Display, Style = Look("MeshNote") }));
        }
        notes.AddRange(row.Marks.Select(text => (FrameworkElement)new TextBlock { Text = text, Style = Look("MeshNote") }));
        var strip = new NameStrip { NaturalName = MiddleEllipsis.Width(title, shownName), Captions = subnetColumns.Count(column => column.Width > 0) >= 2 };
        strip.Fill(lead, choose, new List<FrameworkElement>(), notes);
        line.Children.Add(At(strip, 0));

        // A LAN subnet has no type, a refused one no latency: the cell says so to assistive technology.
        var type = Plain(row.Type ?? MeshShown.Unknown, "MeshCell");
        if (row.Type is null)
        {
            AutomationProperties.SetName(type, strings!["mesh.not_applicable"]);
        }
        SubnetCell(line, MeshColumn.Type, type);
        SubnetCell(line, MeshColumn.Advertiser, Plain(row.Advertiser, "MeshCell"));
        SubnetCell(line, MeshColumn.Region, Plain(row.Region, "MeshCellSecondary"));
        var latency = LatencyCell(row.Latency, row.LatencyTone);
        if (row.Latency == MeshShown.Unknown)
        {
            AutomationProperties.SetName(latency, strings!["mesh.not_applicable"]);
        }
        SubnetCell(line, MeshColumn.Latency, latency);
        stack.Children.Add(line);

        if (open)
        {
            var shownAll = allChildren.Contains(key);
            var count = shownAll ? row.Children.Count : row.Visible;
            for (var index = 0; index < count; index++)
            {
                stack.Children.Add(Hairline());
                stack.Children.Add(BuildChild(row.Children[index], "subnet." + row.Id));
            }
            if (!shownAll && row.Remaining is { } remaining)
            {
                stack.Children.Add(Hairline());
                var more = new HyperlinkButton { Content = remaining, Margin = new Thickness(ChildIndent, 0, 0, 0) };
                var id = "Mesh.More." + key;
                AutomationProperties.SetAutomationId(more, id);
                more.Click += (_, _) =>
                {
                    allChildren.Add(key);
                    version++;
                    Draw();
                };
                focusable[id] = more;
                stack.Children.Add(more);
            }
        }
        return stack;
    }

    // The header of the two tables follows the width of their columns: each is made again when the layout changes.
    private void ApplyColumns()
    {
        MemberHeadHost.Child = BuildMemberHead(false);
        SubnetHeadHost.Child = BuildSubnetHead(false);
    }

    // The header row of the members table (N16): the names of the columns that sort are the sort controls. A press sorts
    // by the column, a second press turns the order round, and the arrow shows which it is. Its context menu is the
    // columns' menu (N17). The copy that stays on top while the table scrolls is made with `pinned`.
    private Grid BuildMemberHead(bool pinned)
    {
        var line = NewLine();
        line.ContextFlyout = ColumnsMenu;
        line.Children.Add(At(HeadCell(strings!["mesh.column.member"], "name", false, pinned), 0));
        for (var index = 0; index < memberColumns.Count; index++)
        {
            var column = memberColumns[index];
            if (column.Width > 0)
            {
                var head = HeadCell(strings[MeshColumns.TitleKey(column.Column)], MeshColumns.Sort(column.Column), MeshColumns.Right(column.Column), pinned);
                line.Children.Add(At(head, index + 1));
            }
        }
        return line;
    }

    // The header row of the subnets table (N16, N17): the same as the members', with every column sorting (the page orders
    // the rows) and the same columns' menu on its context menu.
    private Grid BuildSubnetHead(bool pinned)
    {
        var line = NewLine(SubnetWidths);
        line.ContextFlyout = ColumnsMenu;
        line.Children.Add(At(HeadCell(strings!["mesh.column.subnet"], MeshSubnetSorting.Subnet, false, pinned, subnets: true), 0));
        for (var index = 0; index < subnetColumns.Count; index++)
        {
            var column = subnetColumns[index];
            if (column.Width > 0)
            {
                var head = HeadCell(strings[MeshColumns.TitleKey(column.Column)], MeshColumns.SubnetSort(column.Column), MeshColumns.Right(column.Column), pinned, subnets: true);
                line.Children.Add(At(head, index + 1));
            }
        }
        return line;
    }

    // The name of a column: a button that sorts when the column can be sorted, else a text; the same size and colour
    // either way (label 2, the size of the values). The arrow stands after the name, or before it in a column of numbers,
    // which end at the right edge. The name says in words which way the table is sorted, for assistive technology.
    private FrameworkElement HeadCell(string title, string? sort, bool right, bool pinned, bool subnets = false)
    {
        if (sort is null)
        {
            var plain = new TextBlock { Text = title, Style = Look("MeshNote") };
            if (right)
            {
                plain.HorizontalAlignment = HorizontalAlignment.Right;
            }
            return plain;
        }
        var current = subnets ? subnetSorting.Id == sort : sorting.Id == sort;
        var descending = subnets ? subnetSorting.Descending : sorting.Descending;
        var label = new TextBlock { Text = title, Style = Look("MeshNote") };
        var arrow = new FontIcon
        {
            FontSize = TypeSize("Caption"),
            VerticalAlignment = VerticalAlignment.Center,
            Glyph = descending ? "\uE70D" : "\uE70E",
            Visibility = current ? Visibility.Visible : Visibility.Collapsed,
        };
        var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
        if (right)
        {
            content.Children.Add(arrow);
            content.Children.Add(label);
        }
        else
        {
            content.Children.Add(label);
            content.Children.Add(arrow);
        }
        var button = new Button
        {
            Content = content,
            Style = Look("MeshHeadButton"),
            HorizontalAlignment = right ? HorizontalAlignment.Right : HorizontalAlignment.Left,
        };
        var id = (pinned ? "Mesh.Sticky.Head." : "Mesh.Head.") + (subnets ? "subnet." : "") + sort;
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, title);
        AutomationProperties.SetHelpText(button, !current ? "" : strings![descending ? "mesh.sort.descending" : "mesh.sort.ascending"]);
        button.Click += (_, _) =>
        {
            if (subnets)
            {
                SortSubnetsBy(sort);
            }
            else
            {
                SortBy(sort);
            }
        };
        if (!pinned)
        {
            focusable[id] = button;
        }
        return button;
    }

    // What is on top of the table while it scrolls: its header row and, for the members, the group the list is in. The
    // bar is shown only while the table's own header is out of sight, at the card's place and width, and made again only
    // when the group it holds changes (the page is drawn again, or another group reaches the top).
    private void UpdateSticky()
    {
        if (!active || strings is null || ListHost.ActualHeight <= 0)
        {
            return;
        }
        var members = MembersPanel.Visibility == Visibility.Visible && MembersCard.Visibility == Visibility.Visible;
        var subnets = SubnetsPanel.Visibility == Visibility.Visible && SubnetsCard.Visibility == Visibility.Visible;
        if (!members && !subnets)
        {
            StickyBar.Visibility = Visibility.Collapsed;
            return;
        }
        var card = members ? MembersCard : SubnetsCard;
        var head = members ? MemberHeadHost : SubnetHeadHost;
        var origin = Position(head);
        var top = Position(card);
        if (origin.Y >= -0.5 || head.ActualHeight <= 0 || top.Y + card.ActualHeight < head.ActualHeight + 1)
        {
            StickyBar.Visibility = Visibility.Collapsed;
            return;
        }
        // The group that is at the top: the last one that began above the bar's lower edge and has rows left under it.
        var bar = head.ActualHeight + 1;
        Pin? pinned = null;
        if (members)
        {
            foreach (var pin in pins)
            {
                var from = Position(pin.Group).Y;
                if (from <= bar && from + pin.Group.ActualHeight > bar + head.ActualHeight)
                {
                    pinned = pin;
                }
            }
        }
        var key = (members ? "members" : "subnets") + "|" + drawn + "|" + (pinned?.Key ?? "");
        if (key != stickyKey)
        {
            stickyKey = key;
            var stack = new StackPanel();
            stack.Children.Add(members ? BuildMemberHead(true) : BuildSubnetHead(true));
            if (pinned is not null)
            {
                stack.Children.Add(Hairline());
                stack.Children.Add(pinned.Header());
            }
            StickyBar.Child = stack;
        }
        StickyBar.Margin = new Thickness(top.X, 0, 0, 0);
        StickyBar.Width = card.ActualWidth;
        StickyBar.Visibility = Visibility.Visible;
    }

    // Where an element is in the list's frame, which does not scroll.
    private Windows.Foundation.Point Position(FrameworkElement element) =>
        element.TransformToVisual(ListHost).TransformPoint(new Windows.Foundation.Point(0, 0));

    private void OnListScrolled(object? sender, ScrollViewerViewChangedEventArgs e) => UpdateSticky();
}
