using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The mesh page: the network's name and state with the join switch, the banners, and the members grouped by
/// region. It asks the core once a second while it is shown; what the answers mean for the page is decided in
/// <see cref="MeshShown"/>. In demo mode the status snapshot is the built-in one (<see cref="MeshDemo"/>) and
/// nothing that changes state is sent; the shared <c>view.mesh_*</c> questions still go to the service.
/// </summary>
public sealed partial class MeshPage : Page
{
    /// <summary>What the page works with.</summary>
    /// <param name="Strings">The interface language's wording.</param>
    /// <param name="Core">The window's link to the core.</param>
    /// <param name="Demo">Show the made-up network, and send nothing that changes state.</param>
    /// <param name="Variant">With <paramref name="Demo"/>: <c>pending</c> or <c>rejected</c>, or null.</param>
    public sealed record Model(Strings Strings, CoreLink Core, bool Demo, string? Variant);

    // What is asked is read from memory; an answer that takes this long is not coming.
    private static readonly TimeSpan AskPatience = TimeSpan.FromSeconds(10);

    // Joining starts the engine and may change the system's settings; it is given the time that takes.
    private static readonly TimeSpan PressPatience = TimeSpan.FromSeconds(120);

    // The widths of the table's columns after the member's: address, connection, transport, latency.
    private static readonly double[] ColumnWidths = [150, 120, 64, 88];

    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    private Strings? strings;
    private CoreLink? core;
    private bool demo;
    private string? variant;
    private bool active;

    // The last round of answers, and whether the core said it has no mesh.
    private MeshAnswers? answers;
    private bool unavailable;

    // What the member list is narrowed by, and which view is chosen (0 is the members).
    private MeshQuery query = new();
    private int view;

    // Why the last press of the join switch did not work, and whether it is still out.
    private string? refusal;
    private bool joinBusy;
    private bool settingSwitch;

    // Questions are numbered so that an answer overtaken by a newer question is dropped.
    private int asked;
    private int unanswered;

    // Counts the cores that went away: what was asked of one says nothing about the next.
    private int era;

    // What the user unfolded or folded, by group key and by member id; the rows that show all their children.
    private readonly Dictionary<string, bool> groupOpen = [];
    private readonly Dictionary<string, bool> rowOpen = [];
    private readonly HashSet<string> allChildren = [];

    // The rows are made again only when what they show changed: a fingerprint of the last drawing.
    private string lastDrawn = "";
    private int version;

    // The controls that can hold the focus, by automation id: the focus goes back to the same one after a redraw.
    private readonly Dictionary<string, Control> focusable = [];

    public MeshPage()
    {
        InitializeComponent();
        timer.Tick += OnTick;
        Unloaded += (_, _) => Leave();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        if (e.Parameter is not Model model)
        {
            return;
        }
        var words = model.Strings;
        strings = words;
        core = model.Core;
        demo = model.Demo;
        variant = model.Variant;
        active = true;

        Heading.Text = words["nav.mesh"];
        SearchBox.PlaceholderText = words["mesh.search"];
        AutomationProperties.SetName(SearchBox, words["mesh.search"]);
        GroupButton.Content = words["mesh.group"];
        FilterButton.Content = words["mesh.filter"];
        SortButton.Content = words["mesh.sort"];
        Fill(GroupMenu, "Group", MeshQuery.GroupBys, value => words["mesh.group." + value], () => query.GroupBy, value => query = query with { GroupBy = value });
        Fill(FilterMenu, "Filter", MeshQuery.Filters, FilterText, () => query.Filter, value => query = query with { Filter = value });
        Fill(SortMenu, "Sort", MeshQuery.Sorts, value => words["mesh.sort." + value], () => query.Sort, value => query = query with { Sort = value });

        AutomationProperties.SetName(JoinSwitch, words["mesh.join"]);
        JoinSwitch.OnContent = words["mesh.state.joined"];
        JoinSwitch.OffContent = words["mesh.state.not_joined"];
        SecurityLabel.Text = words["mesh.security"];
        DomainLabel.Text = words["mesh.domain"];
        AddressLabel.Text = words["mesh.address"];
        RegionLabel.Text = words["mesh.region"];
        AutomationProperties.SetName(CopyDomainButton, words["mesh.domain.copy"]);
        ToolTipService.SetToolTip(CopyDomainButton, words["mesh.domain.copy"]);
        AutomationProperties.SetName(CopyAddressButton, words["mesh.address.copy"]);
        ToolTipService.SetToolTip(CopyAddressButton, words["mesh.address.copy"]);

        AutomationProperties.SetName(Views, words["mesh.view"]);
        MembersView.Text = words["mesh.view.members"];
        SubnetsView.Text = words["mesh.view.subnets"];
        PathsView.Text = words["mesh.view.paths"];
        OwnView.Text = words["mesh.view.own"];
        ViewPlaceholder.Message = words["page.unfinished"];

        HeadMember.Text = words["mesh.column.member"];
        HeadAddress.Text = words["mesh.address"];
        HeadConnection.Text = words["mesh.column.connection"];
        HeadTransport.Text = words["mesh.column.transport"];
        HeadLatency.Text = words["mesh.column.latency"];

        Draw(force: true);
        core.Changed += OnCoreChanged;
        timer.Start();
        OnTick(this, EventArgs.Empty);
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        base.OnNavigatedFrom(e);
        Leave();
    }

    private void Leave()
    {
        if (!active)
        {
            return;
        }
        active = false;
        timer.Stop();
        if (core is not null)
        {
            core.Changed -= OnCoreChanged;
        }
    }

    private bool Connected => core?.Status.State == LinkState.Connected;

    private MeshLink Link => core?.Status.State switch
    {
        LinkState.Connected => MeshLink.Connected,
        LinkState.Unavailable => MeshLink.Unavailable,
        _ => MeshLink.Connecting,
    };

    // Raised on a thread of the link; the page is touched on its own.
    private void OnCoreChanged(LinkStatus status) => DispatcherQueue.TryEnqueue(() =>
    {
        if (!active)
        {
            return;
        }
        if (!Connected)
        {
            // What a core that is gone said last is not what the one that comes back will say.
            asked++;
            era++;
            answers = null;
            unavailable = false;
            refusal = null;
        }
        Draw();
        OnTick(this, EventArgs.Empty);
    });

    private async void OnTick(object? sender, object e)
    {
        if (!active || unanswered > 0 || !Connected)
        {
            return;
        }
        await RefreshAsync();
        if (active)
        {
            Draw();
        }
    }

    /// <summary>Asks the core for the status and what the shared layer makes of it, and keeps the answers unless a newer
    /// question went out meanwhile.</summary>
    private async Task RefreshAsync()
    {
        if (core is null || strings is null || !Connected)
        {
            return;
        }
        var mine = ++asked;
        var from = era;
        var asking = query;
        unanswered++;
        try
        {
            JsonElement snapshot;
            if (demo)
            {
                snapshot = MeshDemo.Status(strings, variant);
            }
            else
            {
                try
                {
                    snapshot = await core.AskAsync(MeshStatus.Command, MeshStatus.Args(), patience: AskPatience);
                }
                catch (RefusedException)
                {
                    // A core that is built without a mesh refuses the command.
                    if (mine == asked && from == era)
                    {
                        answers = null;
                        unavailable = true;
                    }
                    return;
                }
            }
            var status = MeshStatus.Read(snapshot);
            if (!status.Available)
            {
                if (mine == asked && from == era)
                {
                    answers = null;
                    unavailable = true;
                }
                return;
            }
            var entry = MeshEntry.Read(await core.AskAsync(MeshEntry.Command, MeshEntry.Args(status.Raw), patience: AskPatience));
            var members = MeshMembers.Read(await core.AskAsync(MeshMembers.Command, asking.Args(status.Raw), patience: AskPatience));
            var notices = MeshNotice.Read(await core.AskAsync(MeshNotice.Command, MeshEntry.Args(status.Raw), patience: AskPatience));
            if (mine == asked && from == era && Connected)
            {
                answers = new MeshAnswers(status, entry, members, notices);
                unavailable = false;
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // The link says so itself when the core is gone; a slow answer is asked for again at the next tick.
        }
        finally
        {
            unanswered--;
        }
    }

    // Joins or leaves the network. The page keeps showing what the core said until it knows what came of it.
    private async void OnJoinToggled(object sender, RoutedEventArgs e)
    {
        if (settingSwitch || demo || core is null || !active || joinBusy || answers?.Status.Network is not { } network)
        {
            return;
        }
        var wanted = JoinSwitch.IsOn;
        joinBusy = true;
        refusal = null;
        Draw();
        var from = era;
        string? problem = null;
        try
        {
            problem = MeshStatus.RefusalCode(await core.AskAsync(MeshStatus.JoinCommand, MeshStatus.JoinArgs(network.Id, wanted), patience: PressPatience));
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = "other";
        }
        joinBusy = false;
        if (from != era)
        {
            return;
        }
        refusal = problem;
        await RefreshAsync();
        if (active)
        {
            Draw(force: true);
        }
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e)
    {
        if (SearchBox.Text == query.Search)
        {
            return;
        }
        query = query with { Search = SearchBox.Text };
        OnQueryChanged();
    }

    private async void OnQueryChanged()
    {
        version++;
        await RefreshAsync();
        if (active)
        {
            Draw();
        }
    }

    private void OnViewChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        var chosen = sender.SelectedItem;
        view = chosen == SubnetsView ? 1 : chosen == PathsView ? 2 : chosen == OwnView ? 3 : 0;
        Draw();
    }

    private void OnCopyDomain(object sender, RoutedEventArgs e) => Copy(DomainText.Text);

    private void OnCopyAddress(object sender, RoutedEventArgs e) => Copy(AddressText.Text);

    private static void Copy(string text)
    {
        try
        {
            var package = new DataPackage();
            package.SetText(text);
            Clipboard.SetContent(package);
            // Kept after this window is gone.
            Clipboard.Flush();
        }
        catch (Exception problem) when (problem is COMException or UnauthorizedAccessException)
        {
            // Another program holds the clipboard; the text can still be selected and copied by hand.
        }
    }

    private string FilterText(string value) =>
        value is "gateway" or "host" or "border" ? strings!["mesh.role." + value] : strings!["mesh.filter." + value];

    // One radio item per value in a menu of the tools; choosing one asks the core again.
    private void Fill(MenuFlyout menu, string name, IReadOnlyList<string> values, Func<string, string> text, Func<string> current, Action<string> choose)
    {
        menu.Items.Clear();
        foreach (var value in values)
        {
            var item = new RadioMenuFlyoutItem { Text = text(value), GroupName = "Mesh" + name, IsChecked = value == current() };
            AutomationProperties.SetAutomationId(item, "Mesh." + name + "." + value);
            item.Click += (_, _) =>
            {
                choose(value);
                OnQueryChanged();
            };
            menu.Items.Add(item);
        }
    }

    // Drawing.

    private void Draw(bool force = false)
    {
        if (strings is null)
        {
            return;
        }
        var shown = MeshShown.Show(strings, Link, demo, answers, unavailable, query, refusal);
        var print = $"{view}|{version}|{joinBusy}|{Connected}|{JsonSerializer.Serialize(shown)}";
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
        Tools.Visibility = members ? Visibility.Visible : Visibility.Collapsed;
        ViewPlaceholder.IsOpen = network && view != 0;
        MembersPanel.Visibility = members ? Visibility.Visible : Visibility.Collapsed;
        if (members && shown.Members is { } list)
        {
            DrawMembers(list);
        }

        if (!string.IsNullOrEmpty(focusedId) && focusable.TryGetValue(focusedId, out var again))
        {
            again.Focus(FocusState.Programmatic);
        }
    }

    private void DrawHeader(MeshHeaderShown header)
    {
        NetworkName.Text = header.Name;
        StateDot.Style = Look(DotName(header.StatusTone));
        StateText.Text = header.Status;
        settingSwitch = true;
        JoinSwitch.IsOn = header.Joined;
        settingSwitch = false;
        // Nothing that changes state is sent in demo mode.
        JoinSwitch.IsEnabled = !demo && !joinBusy && Connected;

        var security = header.Security is not null;
        SecurityRow.Visibility = security ? Visibility.Visible : Visibility.Collapsed;
        SecurityText.Text = header.Security ?? "";
        SecurityTag.Style = Look("MeshTag" + TagName(header.SecurityTone));
        SecurityText.Style = Look("MeshTagText" + TagName(header.SecurityTone));

        var domain = header.Domain is not null;
        DomainRow.Visibility = domain ? Visibility.Visible : Visibility.Collapsed;
        DomainText.Text = header.Domain ?? "";
        var address = header.Address is not null;
        AddressRow.Visibility = address ? Visibility.Visible : Visibility.Collapsed;
        AddressText.Text = header.Address ?? "";
        var region = header.Region is not null;
        RegionRow.Visibility = region ? Visibility.Visible : Visibility.Collapsed;
        RegionText.Text = header.Region ?? "";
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
                var text = new TextBlock { Text = detail, IsTextSelectionEnabled = true, Style = Look("MeshCaption") };
                bar.Content = new Expander { Header = strings!["mesh.detail"], Content = text };
            }
            NoticeStack.Children.Add(bar);
        }
    }

    private void DrawMembers(MeshMembersShown list)
    {
        MemberStack.Children.Clear();
        Write(MembersEmpty, list.Empty);
        TableHead.Visibility = list.Empty is null ? Visibility.Visible : Visibility.Collapsed;
        foreach (var group in list.Groups)
        {
            MemberStack.Children.Add(BuildGroup(group));
        }
    }

    private FrameworkElement BuildGroup(MeshGroupShown group)
    {
        var open = groupOpen.TryGetValue(group.Key, out var chosen) ? chosen : group.Open;
        var stack = new StackPanel();
        if (group.Summary is { } summary)
        {
            stack.Children.Add(BuildSummary(group, summary, open));
            if (open)
            {
                foreach (var range in summary.Ranges)
                {
                    stack.Children.Add(BuildRange(range));
                }
            }
        }
        else if (group.Title is not null)
        {
            stack.Children.Add(BuildHeader(group, open));
        }
        // Without a title the list is not grouped: its rows are always there.
        if (open || group.Title is null)
        {
            foreach (var row in group.Rows)
            {
                stack.Children.Add(BuildRow(row));
            }
        }
        return stack;
    }

    private Grid NewLine()
    {
        var line = new Grid { ColumnSpacing = 12, MinHeight = 28, Padding = new Thickness(8, 0, 8, 0) };
        UiGeometry.SetRole(line, "row");
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        foreach (var width in ColumnWidths)
        {
            line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(width) });
        }
        return line;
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
    private FrameworkElement BuildHeader(MeshGroupShown group, bool open)
    {
        var line = new Grid { ColumnSpacing = 8 };
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        line.Children.Add(At(Chevron(open), 0));
        line.Children.Add(At(new TextBlock { Text = group.Title ?? "", Style = Look("MeshStrong") }, 1));
        line.Children.Add(At(new TextBlock { Text = group.Count ?? "", Style = Look("MeshCaption") }, 2));
        line.Children.Add(At(new TextBlock { Text = group.Detail ?? "", Style = Look("MeshCaption") }, 3));
        var button = new Button { Content = line, Style = Look("MeshLineButton") };
        UiGeometry.SetRole(line, "row");
        var id = "Mesh.GroupHeader." + group.Key;
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, group.Title + " " + group.Count);
        AutomationProperties.SetHelpText(button, OpenWord(open));
        button.Click += (_, _) => Toggle(groupOpen, group.Key, !open);
        focusable[id] = button;
        return button;
    }

    // Another region as one line: its state, the way out, the latency and, when the link reports it, the loss.
    private FrameworkElement BuildSummary(MeshGroupShown group, MeshSummaryShown summary, bool open)
    {
        var line = NewLine();
        line.Padding = new Thickness(0);
        var name = new Grid { ColumnSpacing = 8 };
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        name.Children.Add(At(Chevron(open), 0));
        name.Children.Add(At(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(summary.StateTone)) }, 1));
        name.Children.Add(At(new TextBlock { Text = group.Title ?? "", Style = Look("MeshStrong") }, 2));
        name.Children.Add(At(MakeTag(new MeshTag(summary.State, summary.StateTone)), 3));
        name.Children.Add(At(new TextBlock { Text = summary.Via ?? "", Style = Look("MeshCaption") }, 4));
        line.Children.Add(At(name, 0));
        line.Children.Add(At(new TextBlock { Text = summary.Detail ?? "", Style = Look("MeshCaption"), TextTrimming = TextTrimming.CharacterEllipsis }, 1, 3));
        line.Children.Add(At(LatencyCell(summary.Latency, summary.LatencyTone), 4));
        var button = new Button { Content = line, Style = Look("MeshLineButton") };
        var id = "Mesh.GroupHeader." + group.Key;
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, group.Title + " " + summary.State + (summary.Via is null ? "" : " " + summary.Via));
        AutomationProperties.SetHelpText(button, OpenWord(open));
        button.Click += (_, _) => Toggle(groupOpen, group.Key, !open);
        focusable[id] = button;
        return button;
    }

    // A summary range of another region, under its line.
    private FrameworkElement BuildRange(MeshRangeShown range)
    {
        var line = NewLine();
        var name = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(36, 0, 0, 0) };
        name.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(range.State)) });
        name.Children.Add(new TextBlock { Text = range.Text, Style = Look("MeshCell"), FontFamily = Mono });
        if (range.Kind is { } kind)
        {
            name.Children.Add(MakeTag(kind));
        }
        line.Children.Add(At(name, 0));
        line.Children.Add(At(LatencyCell(range.Latency, range.LatencyTone), 4));
        return line;
    }

    // One member: the compact line, and under it what it unfolds into.
    private FrameworkElement BuildRow(MeshRowShown row)
    {
        var expandable = row.Children.Count > 0;
        var open = expandable && (rowOpen.TryGetValue(row.Id, out var chosen) ? chosen : row.Open);
        var stack = new StackPanel();
        var line = NewLine();
        AutomationProperties.SetAutomationId(line, "Mesh.Row." + row.Id);

        var name = new Grid { ColumnSpacing = 6 };
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (expandable)
        {
            var button = new Button { Content = Chevron(open), Style = Look("MeshIconButton") };
            var id = "Mesh.Toggle." + row.Id;
            AutomationProperties.SetAutomationId(button, id);
            AutomationProperties.SetName(button, row.Name);
            AutomationProperties.SetHelpText(button, OpenWord(open));
            button.Click += (_, _) => Toggle(rowOpen, row.Id, !open);
            focusable[id] = button;
            name.Children.Add(At(button, 0));
        }
        name.Children.Add(At(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(row.State)) }, 1));
        var title = new TextBlock { Text = row.Name, Style = Look("MeshCell") };
        ToolTipService.SetToolTip(title, row.Tooltip);
        name.Children.Add(At(title, 2));
        var tags = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        var captions = new List<TextBlock>();
        // A row has one badge, its role (alignment.md G11); the marks after the role are said as text.
        for (var index = 0; index < row.Tags.Count; index++)
        {
            if (index == 0)
            {
                tags.Children.Add(MakeTag(row.Tags[index]));
                continue;
            }
            var mark = new TextBlock { Text = row.Tags[index].Text, Style = Look("MeshCaption") };
            captions.Add(mark);
            tags.Children.Add(mark);
        }
        if (row.Contains is { } contains)
        {
            var mark = new TextBlock { Text = contains, Style = Look("MeshCaption") };
            captions.Add(mark);
            tags.Children.Add(mark);
        }
        YieldToName(name, title, tags, captions);
        name.Children.Add(At(tags, 3));
        line.Children.Add(At(name, 0));
        line.Children.Add(At(new TextBlock { Text = row.Address, Style = Look("MeshCellSecondary"), FontFamily = Mono }, 1));
        line.Children.Add(At(new TextBlock { Text = row.Connection, Style = Look("MeshCell") }, 2));
        line.Children.Add(At(new TextBlock { Text = row.Transport, Style = Look("MeshCellSecondary") }, 3));
        line.Children.Add(At(LatencyCell(row.Latency, row.LatencyTone), 4));
        stack.Children.Add(line);

        if (open)
        {
            var shownAll = allChildren.Contains(row.Id);
            var count = shownAll ? row.Children.Count : row.Visible;
            for (var index = 0; index < count; index++)
            {
                stack.Children.Add(BuildChild(row.Children[index]));
            }
            if (!shownAll && row.Remaining is { } remaining)
            {
                var more = new HyperlinkButton { Content = remaining, Margin = new Thickness(36, 0, 0, 0) };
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

    // The name has priority in the member cell: when the name, the role and the captions together do not fit, the
    // captions give way first (they are repeated in the unfolded row); the name is cut only when it does not fit
    // beside the role either.
    private static void YieldToName(Grid cell, TextBlock title, StackPanel tags, List<TextBlock> captions)
    {
        if (captions.Count == 0)
        {
            return;
        }
        cell.SizeChanged += (_, e) =>
        {
            foreach (var caption in captions)
            {
                caption.Visibility = Visibility.Visible;
            }
            var infinite = new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity);
            title.Measure(infinite);
            tags.Measure(infinite);
            var fixedWidth = 0.0;
            for (var index = 0; index < cell.ColumnDefinitions.Count; index++)
            {
                if (cell.ColumnDefinitions[index].Width.IsAbsolute)
                {
                    fixedWidth += cell.ColumnDefinitions[index].Width.Value;
                }
            }
            foreach (var child in cell.Children)
            {
                if (child is Microsoft.UI.Xaml.Shapes.Ellipse { Width: > 0 } dot)
                {
                    fixedWidth += dot.Width;
                }
            }
            var gaps = cell.ColumnSpacing * (cell.ColumnDefinitions.Count - 1);
            var fits = fixedWidth + gaps + title.DesiredSize.Width + tags.DesiredSize.Width <= e.NewSize.Width;
            foreach (var caption in captions)
            {
                caption.Visibility = fits ? Visibility.Visible : Visibility.Collapsed;
            }
        };
    }

    private FrameworkElement BuildChild(MeshChildShown child)
    {
        var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(36, 2, 0, 2) };
        UiGeometry.SetRole(line, "row");
        line.Children.Add(new FontIcon
        {
            FontSize = TypeSize("Body"),
            VerticalAlignment = VerticalAlignment.Center,
            Glyph = child.Kind switch
            {
                "vm" => "",
                "device" => "",
                _ => "",
            },
        });
        var text = new TextBlock { Text = child.Name, Style = Look(child.Match ? "MeshStrong" : "MeshCell") };
        if (child.Kind == "subnet")
        {
            text.FontFamily = Mono;
        }
        line.Children.Add(text);
        if (child.Detail is { } detail)
        {
            line.Children.Add(new TextBlock { Text = detail, Style = Look("MeshCaption") });
        }
        return line;
    }

    // The latency as a dot in its tone and the number, right aligned; the unit is in the column's header.
    private FrameworkElement LatencyCell(string text, MeshTone tone)
    {
        var cell = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
        cell.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(tone)) });
        cell.Children.Add(new TextBlock { Text = text, Style = Look("MeshNumber") });
        return cell;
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
