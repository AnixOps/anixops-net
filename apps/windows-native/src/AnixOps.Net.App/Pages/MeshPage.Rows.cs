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
/// The rows and cells of the members and subnets tables of the mesh page, and its small drawing helpers. See <see cref="MeshPage"/>.
/// </summary>
public sealed partial class MeshPage
{
    private double[] MemberWidths => memberColumns.Select(column => column.Width).ToArray();

    private double[] SubnetWidths => subnetColumns.Select(column => column.Width).ToArray();

    // A cell of the subnets table after the subnet: not drawn while its column is hidden or has no width.
    private void SubnetCell(Grid line, MeshColumn column, FrameworkElement element)
    {
        var at = subnetColumns.FindIndex(known => known.Column == column);
        if (at >= 0 && subnetColumns[at].Width > 0)
        {
            line.Children.Add(At(element, at + 1));
        }
    }

    // The grid column of a member column, or -1 when it is hidden or has given way.
    private int MemberSpot(MeshColumn column)
    {
        var at = memberColumns.FindIndex(known => known.Column == column);
        return at >= 0 && memberColumns[at].Width > 0 ? at + 1 : -1;
    }

    // A cell after the name: not drawn while its column is hidden or has no width.
    private void MemberCell(Grid line, MeshColumn column, FrameworkElement element)
    {
        var spot = MemberSpot(column);
        if (spot > 0)
        {
            line.Children.Add(At(element, spot));
        }
    }

    // Whether there is room beside the name for what is said of the member: not when the table is down to the name and
    // one column.
    private bool Captions => memberColumns.Count(column => column.Width > 0) >= 2;

    private static Grid NewLine(double[] widths)
    {
        var line = new Grid { ColumnSpacing = ColumnGap, MinHeight = 28, Padding = new Thickness(16, 0, 16, 0) };
        UiGeometry.SetRole(line, "row");
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        foreach (var width in widths)
        {
            line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(width) });
        }
        return line;
    }

    private Grid NewLine() => NewLine(MemberWidths);

    // The first column of a row has the name; the others are cells. The line that is chosen shows it.
    private void Choose(Grid line, string key)
    {
        if (selected == key)
        {
            line.Background = (Brush)Application.Current.Resources["SubtleFillColorSecondaryBrush"];
        }
    }

    // The name of a row as a button that chooses the row: its details stand at the right.
    private Button NameButton(TextBlock text, string id, string key, string name)
    {
        var button = new Button { Content = text, Style = Look("MeshNameButton") };
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, name);
        button.Click += (_, _) =>
        {
            selected = key;
            opener = id;
            version++;
            Draw();
        };
        focusable[id] = button;
        return button;
    }

    private static T At<T>(T element, int column, int span = 1)
        where T : FrameworkElement
    {
        Grid.SetColumn(element, column);
        Grid.SetColumnSpan(element, span);
        return element;
    }

    private string OpenWord(bool open) => strings![open ? "mesh.expanded" : "mesh.collapsed"];

    private static FontIcon Chevron(bool open) => new() { FontSize = TypeSize("Caption"), Glyph = open ? "" : "" };

    // A group's title with how many it holds, and what is worst in it.
    private FrameworkElement BuildHeader(MeshGroupShown group, bool open, bool pinned)
    {
        // The title starts where a member's dot does (the row's 16 + the 28 of the unfold button's place + 6), with or without a chevron.
        var line = new Grid { ColumnSpacing = 6, MinHeight = 28, Padding = new Thickness(16, 0, 16, 0) };
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var chevron = Chevron(open);
        chevron.HorizontalAlignment = HorizontalAlignment.Center;
        chevron.VerticalAlignment = VerticalAlignment.Center;
        line.Children.Add(At(chevron, 0));
        line.Children.Add(At(new TextBlock { Text = group.Title ?? "", Style = Look("MeshStrong") }, 1));
        line.Children.Add(At(new TextBlock { Text = group.Count ?? "", Style = Look("MeshNote") }, 2));
        line.Children.Add(At(new TextBlock { Text = group.Detail ?? "", Style = Look("MeshNote"), TextTrimming = TextTrimming.CharacterEllipsis }, 3));
        var button = new Button { Content = line, Style = Look("MeshLineButton") };
        UiGeometry.SetRole(line, "row");
        var id = (pinned ? "Mesh.Sticky.GroupHeader." : "Mesh.GroupHeader.") + group.Key;
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, group.Title + " " + group.Count);
        AutomationProperties.SetHelpText(button, OpenWord(open));
        button.Click += (_, _) => Toggle(groupOpen, group.Key, !open);
        if (!pinned)
        {
            focusable[id] = button;
        }
        return button;
    }

    // Another region as one line: its state, the way out, the latency and, when the link reports it, the loss. The
    // name cell is a member's (the unfold button's place, the dot, the name, the state as the one tag, the detour as a
    // caption); what is said of the link (the border it leaves by, the loss) stands in the connection column, where the
    // members' own connection is, and over the transport column when that is drawn too.
    private FrameworkElement BuildSummary(MeshGroupShown group, MeshSummaryShown summary, bool open, bool pinned)
    {
        var line = NewLine();
        var lead = new Grid { ColumnSpacing = 6, Height = 28 };
        lead.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        lead.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var chevron = Chevron(open);
        chevron.HorizontalAlignment = HorizontalAlignment.Center;
        chevron.VerticalAlignment = VerticalAlignment.Center;
        lead.Children.Add(At(chevron, 0));
        lead.Children.Add(At(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(summary.StateTone)) }, 1));
        var captions = new List<FrameworkElement>();
        if (summary.Via is { } via)
        {
            captions.Add(new TextBlock { Text = via, Style = Look("MeshNote") });
        }
        var strip = new NameStrip { Captions = Captions };
        strip.Fill(lead, new TextBlock { Text = group.Title ?? "", Style = Look("MeshStrong") }, new List<FrameworkElement> { MakeTag(new MeshTag(summary.State, summary.StateTone)) }, captions);
        line.Children.Add(At(strip, 0));
        if (summary.Detail is { } detail)
        {
            // From the connection column to the end of the transport column when that is next to it; without them it is
            // only in the tooltip.
            var connection = MemberSpot(MeshColumn.Connection);
            var transport = MemberSpot(MeshColumn.Transport);
            var from = connection > 0 ? connection : transport;
            if (from > 0)
            {
                var said = new TextBlock { Text = detail, Style = Look("MeshNote"), TextTrimming = TextTrimming.CharacterEllipsis };
                ToolTipService.SetToolTip(said, detail);
                line.Children.Add(At(said, from, connection > 0 && transport == connection + 1 ? 2 : 1));
            }
        }
        MemberCell(line, MeshColumn.Latency, LatencyCell(summary.Latency, summary.LatencyTone));
        var button = new Button { Content = line, Style = Look("MeshLineButton") };
        var id = (pinned ? "Mesh.Sticky.GroupHeader." : "Mesh.GroupHeader.") + group.Key;
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, group.Title + " " + summary.State + (summary.Via is null ? "" : " " + summary.Via) + (summary.Detail is null ? "" : " " + summary.Detail));
        AutomationProperties.SetHelpText(button, OpenWord(open));
        ToolTipService.SetToolTip(button, summary.Detail);
        button.Click += (_, _) => Toggle(groupOpen, group.Key, !open);
        if (!pinned)
        {
            focusable[id] = button;
        }
        return button;
    }

    // A summary range of another region, under its line.
    private FrameworkElement BuildRange(MeshRangeShown range)
    {
        var line = NewLine();
        var name = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, Margin = new Thickness(34, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
        name.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(range.State)) });
        name.Children.Add(Monospaced(new TextBlock { Text = range.Text, Style = Look("MeshCell") }));
        if (range.Kind is { } kind)
        {
            name.Children.Add(MakeTag(kind));
        }
        line.Children.Add(At(name, 0));
        MemberCell(line, MeshColumn.Latency, LatencyCell(range.Latency, range.LatencyTone));
        return line;
    }

    // One member: the compact line, and under it what it unfolds into.
    private FrameworkElement BuildRow(MeshRowShown row)
    {
        var expandable = row.Children.Count > 0;
        var open = expandable && (rowOpen.TryGetValue(row.Id, out var chosen) ? chosen : row.Open);
        var stack = new StackPanel();
        var line = NewLine();
        Choose(line, row.Id);
        AutomationProperties.SetAutomationId(line, "Mesh.Row." + row.Id);

        // The cell of the name (N9, N34): the unfold button's place and the dot, the name, then the role as the one
        // tag directly after it, and what else is said of the member after the tag. The name is the only part that
        // gives way; the captions go before it is cut.
        var lead = new Grid { ColumnSpacing = 6, Height = 28 };
        lead.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        lead.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (expandable)
        {
            var button = new Button { Content = Chevron(open), Style = Look("MeshIconButton") };
            var id = "Mesh.Toggle." + row.Id;
            AutomationProperties.SetAutomationId(button, id);
            AutomationProperties.SetName(button, row.Name);
            AutomationProperties.SetHelpText(button, OpenWord(open));
            button.Click += (_, _) => Toggle(rowOpen, row.Id, !open);
            focusable[id] = button;
            lead.Children.Add(At(button, 0));
        }
        lead.Children.Add(At(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(row.State)) }, 1));
        var title = new TextBlock { Text = row.Name, Style = Look("MeshCell") };
        ToolTipService.SetToolTip(title, row.Tooltip);
        var tags = new List<FrameworkElement>();
        var captions = new List<FrameworkElement>();
        // A row has one badge, its role (alignment.md G11); the marks after the role are said as text.
        for (var index = 0; index < row.Tags.Count; index++)
        {
            if (index == 0)
            {
                tags.Add(MakeTag(row.Tags[index]));
                continue;
            }
            captions.Add(new TextBlock { Text = row.Tags[index].Text, Style = Look("MeshNote") });
        }
        if (row.Contains is { } contains)
        {
            captions.Add(new TextBlock { Text = contains, Style = Look("MeshNote") });
        }
        var strip = new NameStrip { Captions = Captions };
        strip.Fill(lead, NameButton(title, "Mesh.Select." + row.Id, row.Id, row.Name), tags, captions);
        line.Children.Add(At(strip, 0));
        MemberCell(line, MeshColumn.Address, Plain(row.Address, "MeshCellSecondary", mono: true));
        MemberCell(line, MeshColumn.Connection, Plain(row.Connection, "MeshCell"));
        MemberCell(line, MeshColumn.Transport, Plain(row.Transport, "MeshCellSecondary"));
        MemberCell(line, MeshColumn.Latency, row.Self ? Plain(row.Latency, "MeshCell", right: true) : LatencyCell(row.Latency, row.LatencyTone));
        stack.Children.Add(line);

        if (open)
        {
            var shownAll = allChildren.Contains(row.Id);
            var count = shownAll ? row.Children.Count : row.Visible;
            for (var index = 0; index < count; index++)
            {
                stack.Children.Add(Hairline());
                stack.Children.Add(BuildChild(row.Children[index], "member." + row.Id));
            }
            if (!shownAll && row.Remaining is { } remaining)
            {
                stack.Children.Add(Hairline());
                var more = new HyperlinkButton { Content = remaining, Margin = new Thickness(ChildIndent, 0, 0, 0) };
                var id = "Mesh.More." + row.Id;
                AutomationProperties.SetAutomationId(more, id);
                more.Click += (_, _) =>
                {
                    allChildren.Add(row.Id);
                    version++;
                    Draw();
                };
                focusable[id] = more;
                stack.Children.Add(more);
            }
        }
        return stack;
    }

    private FrameworkElement BuildChild(MeshChildShown child, string owner)
    {
        // As high as a row, and inset like the others, so that the card's last line is a row like any other.
        var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, MinHeight = 28, Padding = new Thickness(ChildIndent, 0, 16, 0) };
        UiGeometry.SetRole(line, "row");
        AutomationProperties.SetAutomationId(line, "Mesh.Child." + owner + "." + child.Name);
        var state = child.Online is { } online ? strings![online ? "mesh.device.online" : "mesh.device.offline"] : null;
        AutomationProperties.SetName(line, string.Join(" ", new[] { child.Name, child.Detail, state }.Where(part => part is not null)));
        line.Children.Add(new FontIcon
        {
            FontSize = TypeSize("Body"),
            VerticalAlignment = VerticalAlignment.Center,
            Glyph = child.Kind switch
            {
                "vm" => "",
                "device" => "",
                "member" => "\uE77B",
                _ => "",
            },
        });
        // What a search found stands on the soft accent, in the weight of the rest (H10).
        var text = new TextBlock { Text = child.Name, Style = Look("MeshCell") };
        if (child.Kind == "subnet" || child.Unnamed)
        {
            Monospaced(text);
        }
        if (child.Match)
        {
            line.Children.Add(new Border { Style = Look("MeshMatch"), Child = text });
        }
        else
        {
            line.Children.Add(text);
        }
        if (child.Detail is { } detail)
        {
            // The domain or address of a virtual machine or a device is set like every other one.
            var note = new TextBlock { Text = detail, Style = Look("MeshNote") };
            line.Children.Add(child.Kind is "vm" or "device" ? Monospaced(note) : note);
        }
        if (state is not null)
        {
            line.Children.Add(new TextBlock { Text = state, Style = Look("MeshNote") });
        }
        if (child.Kind == "device" && child.Address is { } address && !demo)
        {
            var name = ChildAction(strings!["mesh.device.name"], "Mesh.Name." + owner + "." + address, child.Name);
            // A name a scan found is not offered as the user's own, which would keep it for good.
            name.Click += async (_, _) => await NameDeviceAsync(address, child.Named ? child.Name : "");
            line.Children.Add(name);
        }
        return child.Kind == "subnet" ? WithScan(line, child.Name, owner) : line;
    }

    // A small action at the end of a child's line.
    private HyperlinkButton ChildAction(string text, string id, string of)
    {
        var button = new HyperlinkButton { Content = text, Padding = new Thickness(4, 0, 4, 0), MinHeight = 0, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, text + " " + of);
        focusable[id] = button;
        return button;
    }

    // The line of a subnet with 扫描子网 where it can be scanned, and under it how the last scan stands.
    private FrameworkElement WithScan(StackPanel line, string subnet, string owner)
    {
        if (answers?.Scan is not { } scan)
        {
            return line;
        }
        if (scan.Scannable.Contains(subnet))
        {
            var button = ChildAction(strings!["mesh.scan.action"], "Mesh.Scan." + owner + "." + subnet, subnet);
            button.IsEnabled = !scan.Busy;
            button.Click += async (_, _) => await ScanAsync(subnet);
            line.Children.Add(button);
        }
        if (scan.Note(strings!, subnet) is not { } said)
        {
            return line;
        }
        var stack = new StackPanel();
        stack.Children.Add(line);
        var note = new TextBlock { Text = said, Style = Look("MeshNote"), TextWrapping = TextWrapping.Wrap, Margin = new Thickness(ChildIndent, 0, 16, 4) };
        AutomationProperties.SetAutomationId(note, "Mesh.ScanNote." + owner + "." + subnet);
        AutomationProperties.SetLiveSetting(note, AutomationLiveSetting.Polite);
        stack.Children.Add(note);
        return stack;
    }

    // The latency as a dot in its tone and the number, right aligned; the unit is in the column's header. No value is
    // label 3 with no dot (N13): a dot would colour what is not measured.
    private FrameworkElement LatencyCell(string text, MeshTone tone)
    {
        if (text == MeshShown.Unknown)
        {
            return Plain(text, "MeshNumber", right: true);
        }
        var cell = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
        cell.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(tone)) });
        cell.Children.Add(new TextBlock { Text = text, Style = Look("MeshNumber") });
        return cell;
    }

    // A cell's text in the given style; a value that is not there is the same dash in label 3 everywhere (N13), whatever
    // the style (it is not set in the monospace font, in which the dash is drawn short).
    private TextBlock Plain(string text, string style, bool mono = false, bool right = false)
    {
        var missing = text == MeshShown.Unknown;
        var block = new TextBlock { Text = text, Style = Look(missing ? "MeshMissing" : style) };
        if (mono && !missing)
        {
            Monospaced(block);
        }
        if (right)
        {
            block.HorizontalAlignment = HorizontalAlignment.Right;
        }
        return block;
    }

    private Border MakeTag(MeshTag tag)
    {
        var name = TagName(tag.Tone);
        return new Border { Style = Look("MeshTag" + name), Child = new TextBlock { Text = tag.Text, Style = Look("MeshTagText" + name) } };
    }

    // Folding or unfolding keeps what the page shows otherwise; the rows are made again.
    private void Toggle(Dictionary<string, bool> choices, string key, bool open)
    {
        choices[key] = open;
        version++;
        Draw();
    }

    private Style Look(string key) => (Style)Resources[key];

    // The type scale and the monospace stack of BrandTokens.xaml: the size of text and of the icon next to it, and the
    // font of addresses and other identifiers.
    private static double TypeSize(string step) => (double)Application.Current.Resources["BrandType" + step + "Size"];

    // An address or a domain: the monospace stack, in the regular weight (emphasis is never made with weight, H10).
    private static TextBlock Monospaced(TextBlock block)
    {
        block.FontFamily = Mono;
        block.FontWeight = Microsoft.UI.Text.FontWeights.Normal;
        return block;
    }

    private static FontFamily Mono => (FontFamily)Application.Current.Resources["BrandMonoFontFamily"];

    private static string DotName(MeshTone tone) => "MeshDot" + (tone switch
    {
        MeshTone.Good => "Good",
        MeshTone.Info or MeshTone.Accent => "Info",
        MeshTone.Warning => "Warning",
        MeshTone.Danger => "Danger",
        _ => "Neutral",
    });

    private static string TagName(MeshTone tone) => tone switch
    {
        MeshTone.Warning => "Warning",
        MeshTone.Danger => "Danger",
        MeshTone.Neutral => "Neutral",
        _ => "Accent",
    };

    private static void Write(TextBlock block, string? text)
    {
        block.Text = text ?? "";
        block.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;
    }
}
