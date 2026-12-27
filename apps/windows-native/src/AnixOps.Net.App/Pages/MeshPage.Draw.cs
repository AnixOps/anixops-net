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
/// Layout and drawing of the mesh page: the draw pass, the layout of the body and the bar, the header, the notices, the members and the detail of one member or subnet. See <see cref="MeshPage"/>.
/// </summary>
public sealed partial class MeshPage
{
    // Drawing.

    private void Draw(bool force = false)
    {
        if (strings is null)
        {
            return;
        }
        var ordered = answers is { Subnets: { } listed }
            ? answers with { Subnets = listed with { Rows = subnetSorting.Order(listed.Rows, strings) } }
            : answers;
        var shown = MeshShown.Show(strings, Link, demo, ordered, unavailable, query, refusal, joinBusy ? pressing : null);
        var detail = shown.Kind == MeshPageKind.Network ? DetailFor() : null;
        Plan(detail is not null);
        // The list is loading before the first answer and while a network is joined that has no members yet; the skeleton
        // rows show only once that has taken 300 ms and stay 400 ms (M15).
        var waiting = shown.Kind == MeshPageKind.Waiting;
        var loading = waiting || (shown.Kind == MeshPageKind.Network && view == 0 && shown.Members is { Loading: true });
        var skeleton = busy.Update(loading, DateTime.UtcNow);
        if (busy.Pending)
        {
            busyTimer.Start();
        }
        else
        {
            busyTimer.Stop();
        }
        var print = $"{view}|{version}|{joinBusy}|{Connected}|{selected}|{layoutKey}|{sorting}|{subnetSorting}|{copied}|{skeleton}|{ownBusy}|{answers?.Scan?.Text}|{JsonSerializer.Serialize(shown)}|{JsonSerializer.Serialize(detail)}";
        DrawMore(shown.Kind);
        if (!force && print == lastDrawn)
        {
            return;
        }
        lastDrawn = print;

        var network = shown.Kind == MeshPageKind.Network;
        Write(DemoText, shown.Demo);
        Write(MessageText, shown.Message.Length > 0 ? shown.Message : null);
        Write(MessageDetail, shown.Kind == MeshPageKind.NoNetwork ? strings["mesh.empty.detail"] : null);

        HeaderCard.Visibility = network ? Visibility.Visible : Visibility.Collapsed;
        if (shown.Header is { } header)
        {
            DrawHeader(header);
            if (view == 3)
            {
                // The page of this device has the domain, the address and the region in its own parts.
                foreach (var part in new FrameworkElement[] { DomainRow, DomainSep, AddressRow, AddressSep, RegionRow, RegionSep })
                {
                    part.Visibility = Visibility.Collapsed;
                }
            }
        }
        RefusalBar.Message = shown.Refusal ?? "";
        RefusalBar.IsOpen = shown.Refusal is not null;

        // What had the focus before the rows are made again.
        var focused = XamlRoot is null ? null : FocusManager.GetFocusedElement(XamlRoot) as DependencyObject;
        var focusedId = focused is null ? null : AutomationProperties.GetAutomationId(focused);
        focusable.Clear();

        DrawNotices(shown.Notices);
        Views.Visibility = network ? Visibility.Visible : Visibility.Collapsed;
        var members = network && view == 0;
        var subnets = network && view == 1;
        var paths = network && view == 2;
        var own = network && view == 3;
        ApplyColumns();
        // The bar over the tables is the search, and for the member list the filter with its tag, the count, the grouping,
        // the sort order and the columns' menu.
        FilterBar.Visibility = members || subnets ? Visibility.Visible : Visibility.Collapsed;
        FilterButton.Visibility = members ? Visibility.Visible : Visibility.Collapsed;
        Tools.Visibility = members || subnets ? Visibility.Visible : Visibility.Collapsed;
        GroupButton.Visibility = members ? Visibility.Visible : Visibility.Collapsed;
        SortButton.Visibility = members ? Visibility.Visible : Visibility.Collapsed;
        var tagged = members && query.Filter != "all";
        FilterTag.Visibility = tagged ? Visibility.Visible : Visibility.Collapsed;
        if (tagged)
        {
            FilterTagText.Text = FilterText(query.Filter);
            AutomationProperties.SetHelpText(FilterTag, FilterTagText.Text);
        }
        ApplyLayout();
        OwnPanel.Visibility = own ? Visibility.Visible : Visibility.Collapsed;
        UndoBar.Visibility = paths || own ? Visibility.Visible : Visibility.Collapsed;
        MembersPanel.Visibility = members || waiting ? Visibility.Visible : Visibility.Collapsed;
        SubnetsPanel.Visibility = subnets ? Visibility.Visible : Visibility.Collapsed;
        PathsPanel.Visibility = paths ? Visibility.Visible : Visibility.Collapsed;
        CountText.Visibility = Visibility.Collapsed;
        if (waiting)
        {
            MembersCard.Visibility = Visibility.Collapsed;
            DrawSkeleton(skeleton, strings["core.connecting"]);
            MembersEmpty.Visibility = Visibility.Collapsed;
        }
        else if (members && shown.Members is { } list)
        {
            DrawMembers(list, skeleton);
        }
        if (subnets && shown.Subnets is { } table)
        {
            DrawSubnets(table);
        }
        if (paths && shown.Paths is { } sections)
        {
            DrawPaths(sections);
        }
        if (own)
        {
            DrawOwn(shown.Own);
        }
        DrawDetail(detail);
        ApplyPane();

        // The focus goes back to what had it, or, when the details were just closed, to the name that opened them (K6);
        // a page that has just opened puts it in the search.
        var target = returnFocus ?? focusedId;
        var wanted = returnFocus is not null;
        returnFocus = null;
        if (!string.IsNullOrEmpty(target) && focusable.TryGetValue(target, out var again))
        {
            again.Focus(FocusState.Programmatic);
        }
        else if ((wanted || focusSearch) && FilterBar.Visibility == Visibility.Visible && SearchBox.Focus(FocusState.Programmatic))
        {
            focusSearch = false;
        }
        drawn++;
        DispatcherQueue.TryEnqueue(UpdateSticky);
    }

    // The width of the body decides how the page is laid out (N9): the details lie over the lists when the lists would
    // be too narrow beside them, the columns of the tables give way in their order, the search keeps the width of its
    // hint, and the header card stacks its lines when it is narrow.
    private void OnBodySizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (Math.Abs(e.NewSize.Width - bodyWidth) < 1)
        {
            return;
        }
        bodyWidth = e.NewSize.Width;
        Draw();
    }

    private void Plan(bool detailOpen)
    {
        var known = bodyWidth > 0;
        navigation ??= FindNavigation();
        // What the navigation can give: the width of the body is the one with the pane as it is now, so the width with
        // the pane unfolded is worked out from it, and the decision does not depend on its own effect.
        var gain = navigation is not null && (navCollapsed || navigation.DisplayMode == NavigationViewDisplayMode.Expanded) ? NavGain : 0;
        var unfolded = navCollapsed ? bodyWidth - gain : bodyWidth;
        var needed = PaneWidth + PaneGap + InlineLeast;
        wantCompact = detailOpen && known && unfolded < needed && unfolded + gain >= needed;
        var width = !known ? 0 : wantCompact ? unfolded + gain : unfolded;
        var beside = detailOpen && known && width >= needed;
        overlay = detailOpen && known && !beside;
        var list = beside ? width - PaneWidth - PaneGap : width;
        memberColumns = Fit(layout, known ? list : double.PositiveInfinity);
        subnetColumns = Fit(subnetLayout, known ? list : double.PositiveInfinity);
        iconTools = known && list < BarWide;
        iconFilter = known && list < BarNarrow;
        stacked = known && list < StackBelow;
        layoutKey = string.Join(
            "|", overlay, wantCompact, iconTools, iconFilter, stacked, string.Join(",", memberColumns.Select(column => column.Column + ":" + column.Width)), string.Join(",", subnetColumns.Select(column => column.Column + ":" + column.Width)));
    }

    private NavigationView? FindNavigation()
    {
        DependencyObject? current = this;
        while (current is not null)
        {
            current = VisualTreeHelper.GetParent(current);
            if (current is NavigationView found)
            {
                return found;
            }
        }
        return null;
    }

    // Folds the navigation to its rail while the details need the room, and puts the user's mode back after.
    private void ApplyNavigation()
    {
        if (navigation is null || wantCompact == navCollapsed)
        {
            return;
        }
        if (wantCompact)
        {
            savedMode = navigation.PaneDisplayMode;
            navigation.PaneDisplayMode = NavigationViewPaneDisplayMode.LeftCompact;
        }
        else
        {
            navigation.PaneDisplayMode = savedMode;
        }
        navCollapsed = wantCompact;
    }

    // The columns the user shows, in their order, with the width they chose; the ones that do not fit a card of this width
    // are given no width, in the order the table's layout says they give way. A column the user hid stays hidden: it is
    // not in the list at all.
    private static List<MemberColumn> Fit(MeshColumnLayout table, double room)
    {
        var shown = table.Shown.Select(entry => new MemberColumn(entry.Column, MeshColumns.Pixels(entry.Column, entry.Width))).ToList();
        // The gap counts for every column, drawn or not: a grid puts its spacing between all of them.
        var need = RowInsets + NameMinimum + ColumnGap * shown.Count + shown.Sum(column => column.Width);
        foreach (var column in table.DropOrder)
        {
            if (need <= room)
            {
                break;
            }
            var at = shown.FindIndex(known => known.Column == column);
            if (at < 0)
            {
                continue;
            }
            need -= shown[at].Width;
            shown[at] = shown[at] with { Width = 0 };
        }
        return shown;
    }

    private void ApplyLayout()
    {
        ApplyBar();

        // The lines of the header card: key and value side by side, or the value under its key.
        Grid.SetRow(JoinPanel, stacked ? 1 : 0);
        Grid.SetColumn(JoinPanel, stacked ? 1 : 2);
        if (stacked)
        {
            JoinPanel.HorizontalAlignment = HorizontalAlignment.Left;
        }
        else
        {
            JoinPanel.ClearValue(FrameworkElement.HorizontalAlignmentProperty);
        }
        Stack(SecurityLabel, SecurityTag);
        Stack(DomainLabel, DomainLine);
        Stack(AddressLabel, AddressLine);
        Stack(RegionLabel, RegionText);
    }

    // The buttons of the bar: their names, or only their icons with the names in the tooltips (never a second row).
    // The hint of the search box is cut by nothing: when the box is too narrow for the whole sentence (the details pane is
    // open), it says the short one.
    private void OnSearchSized(object sender, SizeChangedEventArgs e) => FitSearchHint();

    private void FitSearchHint()
    {
        if (strings is null || SearchBox.ActualWidth <= 0)
        {
            return;
        }
        var probe = new TextBlock { Text = strings["mesh.search"], FontSize = SearchBox.FontSize, FontFamily = SearchBox.FontFamily, TextWrapping = TextWrapping.NoWrap };
        probe.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
        // The box's own padding and the room of its clear and search buttons.
        var fits = probe.DesiredSize.Width + 48 <= SearchBox.ActualWidth;
        var hint = strings[fits ? "mesh.search" : "mesh.search.short"];
        if (SearchBox.PlaceholderText != hint)
        {
            SearchBox.PlaceholderText = hint;
        }
    }

    private void ApplyBar()
    {
        var state = $"{iconTools}|{iconFilter}|{strings!.Language}";
        if (state == barState)
        {
            return;
        }
        barState = state;
        BarButton(FilterButton, strings["mesh.filter"], "\uE71C", iconFilter);
        BarButton(GroupButton, strings["mesh.group"], "\uE8FD", iconTools);
        BarButton(SortButton, strings["mesh.sort"], "\uE8CB", iconTools);
        BarButton(ColumnsButton, strings["mesh.columns"], "\uE80A", iconTools);
    }

    private static void BarButton(DropDownButton button, string name, string glyph, bool icon)
    {
        button.Content = icon ? new FontIcon { FontSize = TypeSize("Body"), Glyph = glyph } : name;
        ToolTipService.SetToolTip(button, icon ? name : null);
        AutomationProperties.SetName(button, name);
    }

    private void Stack(FrameworkElement key, FrameworkElement value)
    {
        Grid.SetRow(key, 0);
        Grid.SetColumn(key, 0);
        Grid.SetColumnSpan(key, stacked ? 2 : 1);
        Grid.SetRow(value, stacked ? 1 : 0);
        Grid.SetColumn(value, stacked ? 0 : 1);
        Grid.SetColumnSpan(value, stacked ? 2 : 1);
    }

    // The pane of the details beside the lists, or over them.
    private void ApplyPane()
    {
        Body.ColumnSpacing = overlay ? 0 : PaneGap;
        DetailPane.Style = Look(overlay ? "MeshPaneOverlay" : "MeshPaneInline");
        DetailPane.Width = overlay ? Math.Min(PaneWidth + OverlayInset, bodyWidth) : PaneWidth;
        DetailPane.HorizontalAlignment = overlay ? HorizontalAlignment.Right : HorizontalAlignment.Stretch;
        Grid.SetColumn(DetailPane, overlay ? 0 : 1);
        Grid.SetColumnSpan(DetailPane, overlay ? 2 : 1);
        var sheet = overlay && DetailPane.Visibility == Visibility.Visible;
        Scrim.Visibility = sheet ? Visibility.Visible : Visibility.Collapsed;
        UiGeometry.SetOccludes(DetailPane, sheet);
        ApplyNavigation();
    }

    private void DrawHeader(MeshHeaderShown header)
    {
        NetworkName.Text = header.Name;
        StateDot.Style = Look(DotName(header.StatusTone));
        StateText.Text = header.Status;
        ToolTipService.SetToolTip(StateText, header.Status);
        settingSwitch = true;
        JoinSwitch.IsOn = header.Joined;
        settingSwitch = false;
        JoinSwitch.IsEnabled = !joinBusy && Connected;

        var security = header.Security is not null;
        SecurityRow.Visibility = security ? Visibility.Visible : Visibility.Collapsed;
        SecuritySep.Visibility = SecurityRow.Visibility;
        SecurityText.Text = header.Security ?? "";
        SecurityTag.Style = Look("MeshTag" + TagName(header.SecurityTone));
        SecurityText.Style = Look("MeshTagText" + TagName(header.SecurityTone));

        var domain = header.Domain is not null;
        DomainRow.Visibility = domain ? Visibility.Visible : Visibility.Collapsed;
        DomainSep.Visibility = DomainRow.Visibility;
        MiddleEllipsis.Set(DomainText, header.Domain, DomainRoom);
        var address = header.Address is not null;
        AddressRow.Visibility = address ? Visibility.Visible : Visibility.Collapsed;
        AddressSep.Visibility = AddressRow.Visibility;
        MiddleEllipsis.Set(AddressText, header.Address, AddressRoom);
        var region = header.Region is not null;
        RegionRow.Visibility = region ? Visibility.Visible : Visibility.Collapsed;
        RegionSep.Visibility = RegionRow.Visibility;
        ShowCopy(CopyDomainButton, CopyDomainIcon, "domain", strings!["mesh.domain.copy"]);
        ShowCopy(CopyAddressButton, CopyAddressIcon, "address", strings["mesh.address.copy"]);
        RegionText.Text = header.Region ?? "";
        ToolTipService.SetToolTip(RegionText, header.Region);
    }

    private void DrawNotices(IReadOnlyList<MeshNoticeShown> notices)
    {
        NoticeStack.Children.Clear();
        for (var index = 0; index < notices.Count; index++)
        {
            var notice = notices[index];
            var bar = new InfoBar
            {
                Severity = InfoBarSeverity.Warning,
                IsClosable = false,
                IsOpen = true,
                Message = notice.Text,
            };
            AutomationProperties.SetAutomationId(bar, "Mesh.Notice." + index);
            if (notice.Detail is { } detail)
            {
                // The raw detail, for people who need to copy it into a message asking for help.
                var text = new TextBlock { Text = detail, IsTextSelectionEnabled = true, Style = Look("MeshNote") };
                bar.Content = new Expander { Header = strings!["mesh.detail"], Content = text };
            }
            if (notice.Action == "network_settings" && notice.ActionText is { } actionText)
            {
                var action = new Button { Content = actionText };
                AutomationProperties.SetAutomationId(action, "Mesh.Notice." + index + ".Settings");
                action.Click += OnOpenSettings;
                bar.ActionButton = action;
            }
            else if (notice.Action == MeshAcquiring.RangeAction && notice.ActionText is { } rangeText)
            {
                // The range of an automatic address is written in the editor of the network; one that cannot be edited has the settings only.
                var action = new Button { Content = rangeText };
                AutomationProperties.SetAutomationId(action, "Mesh.Notice." + index + ".Range");
                action.Click += (sender, args) =>
                {
                    if (CanEditNetwork)
                    {
                        OnEditNetwork(sender, args);
                    }
                    else
                    {
                        OnOpenSettings(sender, args);
                    }
                };
                bar.ActionButton = action;
            }
            NoticeStack.Children.Add(bar);
        }
    }

    private void DrawMembers(MeshMembersShown list, bool skeleton)
    {
        MemberStack.Children.Clear();
        pins.Clear();
        Write(MembersEmpty, list.Empty);
        // The table, or the skeleton rows in its place (F5): while nothing is listed yet, and while the indicator is held.
        var loading = skeleton || list.Loading;
        MembersCard.Visibility = list.Empty is null && !loading ? Visibility.Visible : Visibility.Collapsed;
        DrawSkeleton(skeleton, strings!["mesh.state.joining"]);
        if (!loading)
        {
            CountText.Text = strings!.Format("mesh.count", list.Groups.Sum(group => group.Rows.Count));
            CountText.Visibility = Visibility.Visible;
        }
        else if (list.Empty is not null)
        {
            CountText.Text = strings!.Format("mesh.count", 0);
            CountText.Visibility = Visibility.Visible;
        }
        foreach (var group in list.Groups)
        {
            MemberStack.Children.Add(Hairline());
            MemberStack.Children.Add(BuildGroup(group));
        }
        // The monitor instances are a group of their own at the end, folded unless a search or filter found one; the count
        // above leaves them out.
        if (list.Monitors is { } monitors)
        {
            MemberStack.Children.Add(Hairline());
            MemberStack.Children.Add(BuildGroup(monitors));
        }
    }

    // The hairline between two rows of a card (N15).
    private Border Hairline() => new() { Style = Look("MeshHairline") };

    // Rows of bars where the table's text will be, each bar as wide as the column's usual text (F5): the dot, a name of
    // some width, and one bar per column that is drawn. The card is announced as loading.
    private void DrawSkeleton(bool shown, string label)
    {
        MembersSkeleton.Visibility = shown ? Visibility.Visible : Visibility.Collapsed;
        MembersSkeleton.Child = null;
        if (!shown)
        {
            return;
        }
        AutomationProperties.SetName(MembersSkeleton, label);
        var names = new double[] { 150, 110, 180, 130, 160 };
        var rows = new StackPanel();
        for (var index = 0; index < names.Length; index++)
        {
            if (index > 0)
            {
                rows.Children.Add(Hairline());
            }
            var line = NewLine();
            var lead = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(34, 0, 0, 0) };
            lead.Children.Add(new Border { Style = Look("MeshSkeleton"), Width = 8, Height = 8 });
            lead.Children.Add(new Border { Style = Look("MeshSkeleton"), Width = names[index] });
            line.Children.Add(At(lead, 0));
            for (var column = 0; column < memberColumns.Count; column++)
            {
                var width = memberColumns[column].Width;
                if (width <= 0)
                {
                    continue;
                }
                var bar = new Border { Style = Look("MeshSkeleton"), Width = Math.Round(width * (index % 2 == 0 ? 0.7 : 0.55)) };
                if (MeshColumns.Right(memberColumns[column].Column))
                {
                    bar.HorizontalAlignment = HorizontalAlignment.Right;
                }
                line.Children.Add(At(bar, column + 1));
            }
            rows.Children.Add(line);
        }
        MembersSkeleton.Child = rows;
    }

    // The details at the right.

    private MeshDetailShown? DetailFor()
    {
        if (strings is null || answers is null || selected is null)
        {
            return null;
        }
        if (view == 0)
        {
            var listed = answers.Members.Groups.ToList();
            if (answers.Members.Monitors is { } monitors)
            {
                listed.Add(monitors);
            }
            var row = listed.SelectMany(group => group.Rows).FirstOrDefault(candidate => candidate.Id == selected);
            return row is null ? null : MeshDetailShown.ForMember(strings, row, answers.Status, answers.Directs?.GetValueOrDefault(row.Id));
        }
        if (view == 1)
        {
            var subnet = answers.Subnets?.Rows.FirstOrDefault(candidate => candidate.Cidr == selected);
            return subnet is null ? null : MeshDetailShown.ForSubnet(strings, subnet);
        }
        return null;
    }

    private void DrawDetail(MeshDetailShown? detail)
    {
        DetailPane.Visibility = detail is null ? Visibility.Collapsed : Visibility.Visible;
        DetailBody.Children.Clear();
        if (detail is null)
        {
            return;
        }
        DetailHeading.Text = detail.Heading;
        DetailTitle.Text = detail.Title;
        ToolTipService.SetToolTip(DetailTitle, detail.Title);
        foreach (var section in detail.Sections)
        {
            DetailBody.Children.Add(BuildSection(section));
        }
    }

    // A group of lines: a heading, if it has one, and the lines in a card.
    private FrameworkElement BuildSection(MeshDetailSection section)
    {
        var stack = new StackPanel { Spacing = 4 };
        if (section.Title is { } title)
        {
            var heading = new TextBlock { Text = title, Style = Look("MeshStrong") };
            AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level2);
            stack.Children.Add(heading);
        }
        var lines = new StackPanel();
        var index = 0;
        foreach (var fact in section.Facts)
        {
            if (index > 0)
            {
                lines.Children.Add(Hairline());
            }
            lines.Children.Add(BuildFact(section.Key, index++, fact));
        }
        stack.Children.Add(new Border { Style = Look("MeshCard"), Child = lines });
        return stack;
    }

    // One line of a card: a label and its value at the right, or one text. Every line is as high as a button.
    private Grid BuildFact(string section, int index, MeshFact fact, string prefix = "Mesh.Detail.")
    {
        var line = new Grid { ColumnSpacing = 16, Padding = (Thickness)Resources["MeshFactPadding"] };
        UiGeometry.SetRole(line, "row");
        line.RowDefinitions.Add(new RowDefinition { MinHeight = (double)Resources["MeshIconSize"] });
        var id = prefix + section + "." + fact.Key + (fact.Key is "hop" or "subnet" or "vm" or "device" or "mark" or "overlap" or "advertiser" ? "." + index : "");
        if (fact.Value is null)
        {
            var single = new TextBlock { Text = fact.Label, Style = Look("MeshCell") };
            if (fact.Mono)
            {
                Monospaced(single);
            }
            ToolTipService.SetToolTip(single, fact.Label);
            AutomationProperties.SetAutomationId(single, id);
            line.Children.Add(single);
            return line;
        }
        // The key is never cut (a key is how the value is read): its column is as wide as the key, up to 150, and a
        // longer key goes on a second line. The value takes the rest.
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto, MaxWidth = 150 });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var label = new TextBlock { Text = fact.Label, Style = Look("MeshCellSecondary"), TextWrapping = TextWrapping.Wrap, TextTrimming = TextTrimming.None, MaxWidth = 150 };
        ToolTipService.SetToolTip(label, fact.Label);
        line.Children.Add(label);

        // Only the columns that hold something: a grid's column spacing also counts the empty ones, and an empty
        // column at the end would keep the value 6 px short of the card's trailing inset (alignment.md G7).
        // A host or an address is cut in the middle (N12): the cut is made to the width of the column (a cell that
        // fills it), not to the text's own, so the text grows back when the column does.
        var mono = fact.Mono || fact.Key is "domain" or "vm" or "device";
        var middle = mono || fact.Key is "vm" or "device";
        var value = new Grid { ColumnSpacing = 6, HorizontalAlignment = middle ? HorizontalAlignment.Stretch : HorizontalAlignment.Right };
        var dotColumn = -1;
        var textColumn = 0;
        var buttonColumn = -1;
        if (fact.Dot is not null)
        {
            dotColumn = value.ColumnDefinitions.Count;
            value.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            textColumn = value.ColumnDefinitions.Count;
        }
        value.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        if (fact.CopyLabel is not null)
        {
            buttonColumn = value.ColumnDefinitions.Count;
            value.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        }
        if (fact.Dot is { } tone)
        {
            value.Children.Add(At(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(tone)) }, dotColumn));
        }
        string content = fact.Value;
        var text = new TextBlock { Text = content, Style = Look(content == MeshShown.Unknown ? "MeshMissing" : "MeshCell"), IsTextSelectionEnabled = fact.CopyLabel is not null };
        if (mono)
        {
            Monospaced(text);
        }
        ToolTipService.SetToolTip(text, content);
        AutomationProperties.SetAutomationId(text, id);
        if (middle)
        {
            // The text sits at the right of its cell like the other values, as a block as wide as its text.
            text.HorizontalAlignment = HorizontalAlignment.Right;
            var room = new Grid();
            room.Children.Add(text);
            MiddleEllipsis.Set(text, content, room);
            value.Children.Add(At(room, textColumn));
        }
        else
        {
            value.Children.Add(At(text, textColumn));
        }
        if (fact.CopyLabel is { } copy)
        {
            var icon = new FontIcon { FontSize = TypeSize("Body"), Glyph = "\uE8C8" };
            var button = new Button { Style = Look("MeshIconButton"), Content = icon };
            AutomationProperties.SetAutomationId(button, prefix + "Copy." + fact.Key);
            var copyKey = prefix + fact.Key;
            ShowCopy(button, icon, copyKey, copy);
            button.Click += (_, _) => Copied(copyKey, content);
            focusable[prefix + "Copy." + fact.Key] = button;
            value.Children.Add(At(button, buttonColumn));
        }
        Grid.SetColumn(value, 1);
        line.Children.Add(value);
        return line;
    }
}
