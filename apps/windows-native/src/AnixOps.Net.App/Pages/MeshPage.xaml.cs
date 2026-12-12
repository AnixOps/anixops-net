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
/// The mesh page: the network's name and state with the join switch, the banners, and the members grouped by
/// region, the subnets, the paths, and the details of the member or subnet that was chosen. It asks the core once a second while it is shown; what the answers mean for the page is decided in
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

    // The columns of the members table after the member's are the user's (N17): which are shown, in what order and how
    // wide is MeshColumnLayout's. The name is the only column that takes what is left (N9); when the card is too narrow
    // for all that are shown the others give way in the order of MeshColumns.DropOrder until the name has its least
    // width. The latency never goes. A column of no width is not drawn.
    private sealed record MemberColumn(MeshColumn Column, double Width);

    // The least width of the name column: the unfold button, the dot, a name and the role tag.
    private const double NameMinimum = 200;

    // What a row of the card takes besides its columns: its inset on both sides (16), the card's border (2) and the
    // room of the scroll bar (16).
    private const double RowInsets = 50;

    // The space between two columns of a row.
    private const double ColumnGap = 12;

    // Where what an unfolded row holds starts: under the dot of the rows, after the row's inset, the unfold button's place and the gap.
    private const double ChildIndent = 50;

    // The width of the pane of the details. Beside the lists it takes this and the gap. When the lists would then be
    // narrower than InlineLeast (the least that holds a name, a role and the latency), the navigation folds to its
    // rail (the Expanded pane, OpenPaneLength 220, is NavGain wider than the rail's 48) while the details are open,
    // and is put back when they close or the page is left. Only when even that leaves less (a body narrower than
    // 380 + 16 + 480 = 876 with the rail, so a window narrower than about 990 with the pane open, or 820 on the
    // rail) does the pane become a sheet over the lists, full height, closed by a press outside it.
    private const double PaneWidth = 380;
    private const double PaneGap = 16;
    private const double InlineLeast = 480;
    private const double OverlayInset = 12;
    private const double NavGain = 172;

    // The bar over the tables is always one row (N20). From BarWide of list on its buttons carry their names; below it the
    // grouping, the sort order and the columns' menu are icons (the names are in their tooltips and automation names), and
    // below BarNarrow the filter is an icon too. The header card stacks its keys over its values below StackBelow.
    private const double BarWide = 820;
    private const double BarNarrow = 600;
    private const double StackBelow = 420;

    // How long "Copied" stands in the place of a copy button's icon (M18).
    private static readonly TimeSpan CopiedFor = TimeSpan.FromSeconds(1.5);

    // The columns of the paths tables after the first: state, borders, latency, loss; waypoints, state, menu.
    private static readonly double[] LinkWidths = [150, 130, 104, 64];
    private static readonly double[] CustomWidths = [180, 132, 28];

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
    private bool? pressing;
    private bool settingSwitch;

    // Questions are numbered so that an answer overtaken by a newer question is dropped.
    private int asked;
    private int unanswered;

    // Counts the cores that went away: what was asked of one says nothing about the next.
    private int era;

    // The member (by id) or the subnet (by address) whose details stand at the right, or null.
    private string? selected;

    // How the page is laid out at its width: whether the details lie over the lists, whether the search has a row of its
    // own, whether the header card stacks its lines, and the columns each table has. Worked out from the width of the
    // body at each drawing; the key says when the rows must be made again.
    private double bodyWidth;
    private bool overlay;
    private bool wantCompact;
    private bool navCollapsed;
    private NavigationView? navigation;
    private NavigationViewPaneDisplayMode savedMode;
    private bool iconTools;
    private bool iconFilter;
    private string barState = "";
    private bool stacked;
    private List<MemberColumn> memberColumns = new();
    private List<MemberColumn> subnetColumns = new();
    private string layoutKey = "";

    // The members table as the user set it, where it is kept, and how the list is ordered by the header (N16, N17).
    private MeshColumnLayout layout = MeshColumnLayout.Standard;
    private readonly string? settingsFile = MeshTableStore.DefaultFile();
    private MeshSorting sorting = new();

    // The same for the subnets table: its columns are kept under their own name, and the core does not sort subnets, so
    // the page orders them (MeshSubnetSorting).
    private MeshColumnLayout subnetLayout = MeshColumnLayout.StandardSubnets;
    private MeshSubnetSorting subnetSorting = new();

    // The pieces of the members table that stay on top while it scrolls under them (N16, N18, N29): the group headers
    // of the last drawing, and what the bar made last shows.
    private sealed record Pin(string Key, FrameworkElement Group, Func<FrameworkElement> Header);
    private readonly List<Pin> pins = new();
    private string stickyKey = "";
    private int drawn;

    // Skeleton rows appear only when the wait took 300 ms and stay at least 400 ms (M15).
    private readonly BusyGate busy = new();
    private readonly DispatcherTimer busyTimer = new() { Interval = TimeSpan.FromMilliseconds(100) };

    // The copy button that says "Copied" for a moment (M18), and the timer that takes it back.
    private string? copied;
    private readonly DispatcherTimer copiedTimer = new() { Interval = CopiedFor };

    // Keyboard (K6): the page puts the focus in the search when it opens; closing the details gives it back to the name
    // button that opened them.
    private bool focusSearch;
    private string? opener;
    private string? returnFocus;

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
        undoTimer.Tick += (_, _) => ClearUndo();
        removedTimer.Tick += (_, _) =>
        {
            removedTimer.Stop();
            RemovedBar.IsOpen = false;
        };
        busyTimer.Tick += (_, _) =>
        {
            if (active)
            {
                Draw();
            }
        };
        copiedTimer.Tick += (_, _) =>
        {
            copiedTimer.Stop();
            copied = null;
            if (active)
            {
                Draw();
            }
        };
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
        focusSearch = true;
        layout = MeshTableStore.Load(settingsFile, MeshTableStore.Members);
        subnetLayout = MeshTableStore.Load(settingsFile, MeshTableStore.Subnets);

        Heading.Text = words["nav.mesh"];
        SearchBox.PlaceholderText = words["mesh.search"];
        FitSearchHint();
        AutomationProperties.SetName(SearchBox, words["mesh.search"]);
        GroupButton.Content = words["mesh.group"];
        FilterButton.Content = words["mesh.filter"];
        SortButton.Content = words["mesh.sort"];
        ColumnsButton.Content = words["mesh.columns"];
        AutomationProperties.SetName(FilterTag, words["mesh.filter.clear"]);
        ToolTipService.SetToolTip(FilterTag, words["mesh.filter.clear"]);
        Fill(GroupMenu, "Group", MeshQuery.GroupBys, value => words["mesh.group." + value], () => query.GroupBy, value => query = query with { GroupBy = value });
        Fill(FilterMenu, "Filter", MeshQuery.Filters, FilterText, () => query.Filter, value => query = query with { Filter = value });
        // The menu and the header's names agree: a choice in the menu is that order, ascending.
        Fill(SortMenu, "Sort", MeshQuery.Sorts, value => words["mesh.sort." + value], () => query.Sort, value =>
        {
            sorting = MeshSorting.Choose(value);
            query = query with { Sort = value };
        });

        AutomationProperties.SetName(JoinSwitch, words["mesh.join"]);
        // The switch says what it controls beside it; whether it is on is said by the switch and the state line.
        JoinLabel.Text = words["mesh.join"];
        SecurityLabel.Text = words["mesh.security"];
        DomainLabel.Text = words["mesh.domain"];
        AddressLabel.Text = words["mesh.address"];
        RegionLabel.Text = words["mesh.region"];
        ShowCopy(CopyDomainButton, CopyDomainIcon, "domain", words["mesh.domain.copy"]);
        ShowCopy(CopyAddressButton, CopyAddressIcon, "address", words["mesh.address.copy"]);

        AutomationProperties.SetName(Views, words["mesh.view"]);
        MembersView.Text = words["mesh.view.members"];
        SubnetsView.Text = words["mesh.view.subnets"];
        PathsView.Text = words["mesh.view.paths"];
        OwnView.Text = words["mesh.view.own"];

        MoreButton.Content = words["mesh.menu"];
        AutomationProperties.SetName(MoreButton, words["mesh.menu"]);
        MoreSettings.Text = words["mesh.action.network_settings"];
        MoreAdd.Text = words["mesh.network.add"];
        MoreRemove.Text = words["mesh.network.remove"];
        AddButton.Content = words["mesh.network.add"];
        UndoButton.Content = words["mesh.path.undo"];
        UiLanguage.Apply(MoreMenu, words.Language);

        AutomationProperties.SetName(CloseDetailButton, words["mesh.detail.close"]);
        ToolTipService.SetToolTip(CloseDetailButton, words["mesh.detail.close"]);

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
        wantCompact = false;
        ApplyNavigation();
        timer.Stop();
        busyTimer.Stop();
        copiedTimer.Stop();
        undoTimer.Stop();
        removedTimer.Stop();
        dialogLeaving = true;
        dialogLife?.Hide();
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
            JsonElement? capabilities;
            if (demo)
            {
                snapshot = MeshDemo.Status(strings, variant);
                capabilities = MeshDemo.Capabilities;
            }
            else
            {
                try
                {
                    (snapshot, capabilities) = await ReadMeshPageStatus(core);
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
            var subnets = MeshSubnets.Read(await core.AskAsync(MeshSubnets.Command, MeshSubnets.Args(status.Raw, asking.Search), patience: AskPatience));
            var paths = MeshPaths.Read(await core.AskAsync(MeshPaths.Command, MeshEntry.Args(status.Raw), patience: AskPatience));
            var region = MeshRegion.Read(await core.AskAsync(MeshRegion.Command, MeshRegion.Args(status.Raw, capabilities), patience: AskPatience));
            if (capabilities is null)
            {
                // An older service may still infer that actions are available from status alone.
                region = region with { CanRequest = false, CanWithdraw = false };
            }
            if (mine == asked && from == era && Connected)
            {
                answers = new MeshAnswers(status, entry, members, notices, subnets, paths, region);
                unavailable = false;
            }
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // Keep read-only status until the next tick; a failed read grants no region action.
            if (mine == asked && from == era && answers is { Region: { } previousRegion } previous)
            {
                answers = previous with { Region = previousRegion with { CanRequest = false, CanWithdraw = false } };
            }
        }
        finally
        {
            unanswered--;
        }
    }

    /// <summary>The code of a refusal for a command that did not get an answer: the core does not know it, or something else went wrong.</summary>
    private static string MeshFailureCode(Exception error) => CoreCompat.Incompatible(error) ? "unsupported" : "other";

    private static async Task<(JsonElement Status, JsonElement? Capabilities)> ReadMeshPageStatus(CoreLink core)
    {
        try
        {
            var pair = await core.AskAsync(MeshStatus.WithCapabilitiesCommand, patience: AskPatience);
            if (pair.ValueKind != JsonValueKind.Object || !pair.TryGetProperty("status", out var status))
            {
                return (default, null);
            }
            var hasCapabilities = pair.TryGetProperty("capabilities", out var capabilityReply)
                && capabilityReply.ValueKind == JsonValueKind.Object;
            return (status, hasCapabilities ? capabilityReply : null);
        }
        catch (RefusedException error) when (error.Message == $"unknown command {MeshStatus.WithCapabilitiesCommand}")
        {
            return (await core.AskAsync(MeshStatus.Command, MeshStatus.Args(), patience: AskPatience), null);
        }
    }

    // Joins or leaves the network. The page keeps showing what the core said until it knows what came of it.
    private async void OnJoinToggled(object sender, RoutedEventArgs e)
    {
        if (settingSwitch || core is null || !active || joinBusy || answers?.Status.Network is not { } network)
        {
            return;
        }
        if (demo)
        {
            // Nothing is sent in demo mode: the switch stays as the network is, and the page says why.
            refusal = "demo";
            Draw(force: true);
            return;
        }
        var wanted = JoinSwitch.IsOn;
        joinBusy = true;
        pressing = wanted;
        refusal = null;
        Draw();
        var from = era;
        string? problem = null;
        try
        {
            problem = MeshStatus.RefusalCode(await core.AskAsync(MeshStatus.JoinCommand, MeshStatus.JoinArgs(network.Id, wanted), patience: PressPatience));
        }
        catch (Exception error)
        {
            // A core that does not know the command (or reads it differently) is told apart from a plain failure. Nothing may
            // escape an async void, so a timeout or any other failure of the question is said here too.
            problem = MeshFailureCode(error);
        }
        joinBusy = false;
        pressing = null;
        if (from != era)
        {
            return;
        }
        refusal = problem;
        try
        {
            await RefreshAsync();
        }
        catch (Exception)
        {
            // The answer to the press stands; the next round of questions brings the status.
        }
        if (problem is null && answers?.Status.Network is { } after)
        {
            // The core said yes, but its status does not agree: say so instead of letting the switch turn back unexplained.
            var joined = after.State is "joined" or "joining" or "partial";
            if (joined != wanted)
            {
                refusal = wanted ? "join_unconfirmed" : "leave_unconfirmed";
            }
        }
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
        var next = chosen == SubnetsView ? 1 : chosen == PathsView ? 2 : chosen == OwnView ? 3 : 0;
        if (next != 2)
        {
            // The way back of a removed path is for the paths view only.
            ClearUndo();
        }
        if (next != view)
        {
            // A member's details are no subnet's.
            selected = null;
        }
        view = next;
        Draw();
    }

    private void OnScrimPressed(object sender, PointerRoutedEventArgs e)
    {
        e.Handled = true;
        CloseDetail();
    }

    private void OnCloseDetail(object sender, RoutedEventArgs e) => CloseDetail();

    // Escape closes the details from anywhere inside them.
    private void OnDetailKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == Windows.System.VirtualKey.Escape)
        {
            e.Handled = true;
            CloseDetail();
        }
    }

    // Closing the details gives the focus back to the name that opened them (K6).
    private void CloseDetail()
    {
        returnFocus = opener;
        selected = null;
        Draw();
    }

    private void OnCopyDomain(object sender, RoutedEventArgs e) => Copied("domain", DomainText.Text);

    private void OnCopyAddress(object sender, RoutedEventArgs e) => Copied("address", AddressText.Text);

    // Copies, and says so in the button's own place for a moment: its icon is a check and its name "Copied", then they
    // go back (M18). No toast.
    private void Copied(string key, string text)
    {
        Copy(text);
        copied = key;
        copiedTimer.Stop();
        copiedTimer.Start();
        Draw();
    }

    private void ShowCopy(Button button, FontIcon icon, string key, string label)
    {
        var done = copied == key;
        var name = done ? strings!["node.copied"] : label;
        icon.Glyph = done ? "\uE73E" : "\uE8C8";
        AutomationProperties.SetName(button, name);
        AutomationProperties.SetLiveSetting(button, AutomationLiveSetting.Polite);
        ToolTipService.SetToolTip(button, name);
    }

    // The filter that is on is a tag; pressing it takes the filter off.
    private void OnClearFilter(object sender, RoutedEventArgs e)
    {
        query = query with { Filter = "all" };
        Check(FilterMenu, query.Filter);
        OnQueryChanged();
    }

    // Marks the item of a radio menu that stands for the value, without taking it for the user's choice.
    private static void Check(MenuFlyout menu, string value)
    {
        foreach (var item in menu.Items.OfType<RadioMenuFlyoutItem>())
        {
            item.IsChecked = AutomationProperties.GetAutomationId(item).EndsWith("." + value, StringComparison.Ordinal);
        }
    }

    // A column's name was pressed: sort by it, or turn the order round when the table already is sorted by it (N16). The
    // core sorts ascending, so a new column is asked of it; the turning round is the page's own.
    private void SortBy(string id)
    {
        var before = sorting;
        sorting = sorting.Press(id);
        if (sorting.Id != before.Id)
        {
            query = query with { Sort = id };
            Check(SortMenu, id);
            OnQueryChanged();
            return;
        }
        version++;
        Draw();
    }

    // A subnet column's name was pressed: the page orders the rows itself (the core does not sort subnets).
    private void SortSubnetsBy(string id)
    {
        subnetSorting = subnetSorting.Press(id);
        version++;
        Draw();
    }

    // The menu of the columns (N17): shown or hidden, earlier or later, how wide, and the way back to the standard.
    // It is made again each time it opens, from the layout as it is.
    private void OnColumnsOpening(object? sender, object e)
    {
        if (strings is null)
        {
            return;
        }
        var words = strings;
        // The menu is of the table that is shown: the subnets' columns on the subnets view, else the members'.
        var current = view == 1 ? subnetLayout : layout;
        ColumnsMenu.Items.Clear();
        foreach (var entry in current.Entries)
        {
            var column = entry.Column;
            var id = "Mesh.Columns." + MeshColumns.Id(column);
            var sub = new MenuFlyoutSubItem { Text = words[MeshColumns.TitleKey(column)] };
            AutomationProperties.SetAutomationId(sub, id);
            var visible = new ToggleMenuFlyoutItem { Text = words["mesh.columns.visible"], IsChecked = entry.Visible };
            AutomationProperties.SetAutomationId(visible, id + ".visible");
            visible.Click += (_, _) => Change(current.WithVisible(column, !entry.Visible));
            sub.Items.Add(visible);
            var earlier = new MenuFlyoutItem { Text = words["mesh.columns.earlier"], IsEnabled = current.CanShift(column, true) };
            AutomationProperties.SetAutomationId(earlier, id + ".earlier");
            earlier.Click += (_, _) => Change(current.Shift(column, true));
            sub.Items.Add(earlier);
            var later = new MenuFlyoutItem { Text = words["mesh.columns.later"], IsEnabled = current.CanShift(column, false) };
            AutomationProperties.SetAutomationId(later, id + ".later");
            later.Click += (_, _) => Change(current.Shift(column, false));
            sub.Items.Add(later);
            sub.Items.Add(new MenuFlyoutSeparator());
            foreach (var width in MeshColumns.Widths)
            {
                var item = new RadioMenuFlyoutItem
                {
                    Text = words[MeshColumns.TitleKey(width)],
                    GroupName = "MeshWidth" + MeshColumns.Id(column),
                    IsChecked = entry.Width == width,
                };
                AutomationProperties.SetAutomationId(item, id + ".width." + MeshColumns.Id(width));
                item.Click += (_, _) => Change(current.WithWidth(column, width));
                sub.Items.Add(item);
            }
            ColumnsMenu.Items.Add(sub);
        }
        ColumnsMenu.Items.Add(new MenuFlyoutSeparator());
        var restore = new MenuFlyoutItem { Text = words["mesh.columns.restore"], IsEnabled = !current.IsStandard };
        AutomationProperties.SetAutomationId(restore, "Mesh.Columns.restore");
        restore.Click += (_, _) => Change(MeshColumnLayout.StandardFor(view == 1 ? MeshTableStore.Subnets : MeshTableStore.Members));
        ColumnsMenu.Items.Add(restore);
        UiLanguage.Apply(ColumnsMenu, words.Language);
    }

    // The columns were changed: kept for the next time (per table), and drawn.
    private void Change(MeshColumnLayout next)
    {
        if (view == 1)
        {
            subnetLayout = next;
            MeshTableStore.Save(settingsFile, MeshTableStore.Subnets, subnetLayout);
        }
        else
        {
            layout = next;
            MeshTableStore.Save(settingsFile, MeshTableStore.Members, layout);
        }
        version++;
        Draw();
    }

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
        UiLanguage.Apply(menu, strings!.Language);
    }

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
        var print = $"{view}|{version}|{joinBusy}|{Connected}|{selected}|{layoutKey}|{sorting}|{subnetSorting}|{copied}|{skeleton}|{ownBusy}|{JsonSerializer.Serialize(shown)}|{JsonSerializer.Serialize(detail)}";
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
        DrawMore(shown.Kind);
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
        UndoBar.Visibility = paths ? Visibility.Visible : Visibility.Collapsed;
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
            var row = answers.Members.Groups.SelectMany(group => group.Rows).FirstOrDefault(candidate => candidate.Id == selected);
            return row is null ? null : MeshDetailShown.ForMember(strings, row, answers.Status);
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

    // A card of the paths view: its lines are rows as high as a button.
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
        lines.Add(PathHead(
            CustomWidths,
            (strings!["mesh.column.target"], false),
            (strings["mesh.column.via"], false),
            (strings["mesh.column.state"], true)));
        IReadOnlyList<MeshCustomShown> shown = customAll ? paths.Custom : paths.Custom.Take(PathsFolded).ToList();
        foreach (var path in shown)
        {
            var line = PathLine(CustomWidths);
            AutomationProperties.SetAutomationId(line, "Mesh.Paths.Custom." + path.Id);
            AutomationProperties.SetName(line, path.Target);
            var details = string.Join("\n", new[] { path.Detail, path.Via, path.State, path.Problem }.OfType<string>());
            AutomationProperties.SetHelpText(line, details);
            ToolTipService.SetToolTip(line, path.Target + "\n" + details);
            var target = new Grid { ColumnSpacing = 8 };
            target.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(path.Detail is null ? 1 : 2, GridUnitType.Star) });
            target.Children.Add(Plain(path.Target, "MeshCell", path.Mono));
            foreach (var (note, weight) in new[] { (path.Detail, path.Problem is null ? 2 : 1), (path.Problem, 2) })
            {
                if (note is not null)
                {
                    target.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(weight, GridUnitType.Star) });
                    target.Children.Add(At(Plain(note, "MeshCellSecondary"), target.ColumnDefinitions.Count - 1));
                }
            }
            line.Children.Add(At(target, 0));
            line.Children.Add(At(Plain(path.Via, "MeshCellSecondary"), 1));
            var state = StateCell(path.State, path.StateTone);
            state.HorizontalAlignment = HorizontalAlignment.Right;
            line.Children.Add(At(state, 2));
            if (paths.CanEdit && !paths.ReadOnly)
            {
                line.Children.Add(At(PathTools(path), 3));
            }
            lines.Add(line);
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
        var line = new Grid { ColumnSpacing = 8, MinHeight = 28, Padding = new Thickness(16, 0, 16, 0) };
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
        AutomationProperties.SetName(line, child.Detail is { } said ? child.Name + " " + said : child.Name);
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
        if (child.Kind == "subnet")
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
        return line;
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
