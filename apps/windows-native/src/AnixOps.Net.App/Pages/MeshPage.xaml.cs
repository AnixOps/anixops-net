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

    // The columns of the links table after the first: state, borders, latency, loss.
    private static readonly double[] LinkWidths = [150, 130, 104, 64];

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
            // The made-up network of the demo has no devices to ask for.
            var scan = demo ? null : await AskScanAsync(core, status.Raw);
            var members = MeshMembers.Read(await core.AskAsync(MeshMembers.Command, asking.Args(status.Raw, scan?.Devices, scan?.Scanned), patience: AskPatience));
            var notices = MeshNotice.Read(await core.AskAsync(MeshNotice.Command, MeshEntry.Args(status.Raw), patience: AskPatience));
            var acquiring = await AskAcquiringAsync(core, status.Raw);
            var subnets = MeshSubnets.Read(await core.AskAsync(MeshSubnets.Command, MeshSubnets.Args(status.Raw, asking.Search), patience: AskPatience));
            var paths = MeshPaths.Read(await core.AskAsync(MeshPaths.Command, MeshEntry.Args(status.Raw), patience: AskPatience));
            var region = MeshRegion.Read(await core.AskAsync(MeshRegion.Command, MeshRegion.Args(status.Raw, capabilities), patience: AskPatience));
            var bidirectional = MeshBidirectional.Read(await core.AskAsync(MeshBidirectional.Command, MeshBidirectional.Args(status.Raw, capabilities), patience: AskPatience));
            if (capabilities is null)
            {
                // An older service may still infer that actions are available from status alone.
                region = region with { CanRequest = false, CanWithdraw = false };
            }
            var (directs, ownDirect) = await AskDirectsAsync(core, status.Raw);
            if (mine == asked && from == era && Connected)
            {
                answers = new MeshAnswers(status, entry, members, notices, subnets, paths, region, bidirectional, acquiring, directs, ownDirect, scan);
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

    // How each member is reached and this device's NAT type: the shared layer judges (view.mesh_direct), the page only
    // keeps the answers. A service that does not know the question gives none, so the lines are left out.
    private static async Task<(IReadOnlyDictionary<string, MeshDirect>? Members, MeshDirect? Own)> AskDirectsAsync(CoreLink core, JsonElement status)
    {
        try
        {
            var own = MeshDirect.Read(await core.AskAsync(MeshDirect.Command, MeshDirect.Args(null, status), patience: AskPatience));
            var members = new Dictionary<string, MeshDirect>();
            foreach (var (id, member) in MeshDirect.Askable(status))
            {
                members[id] = MeshDirect.Read(await core.AskAsync(MeshDirect.Command, MeshDirect.Args(member, null), patience: AskPatience));
            }
            return (members, own);
        }
        catch (Exception error) when (CoreCompat.Incompatible(error))
        {
            return (null, null);
        }
    }

    // The devices behind the advertised subnets. A service that does not know the question offers no scan.
    private static async Task<MeshScan?> AskScanAsync(CoreLink core, JsonElement status)
    {
        try
        {
            return MeshScan.Read(await core.AskAsync(MeshScan.Command, MeshScan.Args(status), patience: AskPatience));
        }
        catch (Exception error) when (CoreCompat.Incompatible(error))
        {
            return null;
        }
    }

    // Starting a scan returns at once; its progress comes with the next rounds.
    private async Task ScanAsync(string subnet)
    {
        refusal = await SendAsync(MeshScan.ScanCommand, MeshScan.ScanArgs(subnet));
        if (active)
        {
            Draw(force: true);
        }
    }

    // 命名: the name kept on this device for an address; saved empty, it is removed.
    private async Task NameDeviceAsync(string address, string name)
    {
        if (strings is null)
        {
            return;
        }
        await ShowDialogAsync(new MeshDeviceDialog(strings, address, name, typed => SendAsync(
            typed.Length == 0 ? RuleCommands.RemoveDevice : RuleCommands.SaveDevice,
            typed.Length == 0 ? RuleCommands.Args(("address", address)) : RuleCommands.Args(("address", address), ("name", typed)))));
        if (active)
        {
            Draw(force: true);
        }
    }

    // Why the device has no virtual address yet. A service that does not know the question has no banner; the page still draws.
    private static async Task<MeshAcquiring?> AskAcquiringAsync(CoreLink core, JsonElement status)
    {
        try
        {
            return MeshAcquiring.Read(await core.AskAsync(MeshAcquiring.Command, MeshEntry.Args(status), patience: AskPatience));
        }
        catch (Exception error) when (CoreCompat.Incompatible(error))
        {
            return null;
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
        if ((next != 2 && removedPath is not null) || (next != 3 && removedGrant is not null))
        {
            // The way back of a removed path is for the paths view, that of a grant for this device's view.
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
}
