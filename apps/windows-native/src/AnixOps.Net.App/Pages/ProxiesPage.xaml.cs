using System.Collections.ObjectModel;
using System.Text.Json;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Navigation;
using PolicyGroups = AnixOps.Net.Presentation.Groups;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The proxies page: the toolbar (where a subscription is imported, its update, the search, the delay test), the
/// table of the nodes of one subscription, the inspector of the chosen node and the status bar. It asks the core once a second while it is shown; what the answer means for
/// the page is decided in <see cref="Proxies"/>. The selected row is the node in use; selecting another row
/// asks the core to use that node. A row's button opens the node's details, where it is changed, removed or
/// shared.
/// </summary>
public sealed partial class ProxiesPage : Page
{
    /// <summary>What the page works with.</summary>
    /// <param name="Strings">The interface language's wording.</param>
    /// <param name="Core">The window's link to the core.</param>
    /// <param name="Subscription">The heading of the subscription chosen in the sidebar, or null for every node.</param>
    public sealed record Model(Strings Strings, CoreLink Core, string? Subscription = null);

    // The list is read from memory; an answer that takes this long is not coming.
    private static readonly TimeSpan AskPatience = TimeSpan.FromSeconds(10);

    // Importing downloads the subscription; switching can restart the engine.
    private static readonly TimeSpan ActPatience = TimeSpan.FromSeconds(120);

    // A node that does not answer takes seconds, and a subscription can have thousands.
    private static readonly TimeSpan TestPatience = TimeSpan.FromMinutes(30);

    // A checkup runs latency rounds and, when asked, a download of several seconds; the core answers when
    // it is over.
    private static readonly TimeSpan CheckupPatience = TimeSpan.FromMinutes(2);

    private static readonly JsonElement NoArgs = JsonSerializer.SerializeToElement(new Dictionary<string, string>());

    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };

    // The rows of the table, in the order they are shown. Set as the list's source here, not with x:Bind: a public collection
    // of ProxyRow bound in the XAML makes the compiler write a setter-calling type description of the record.
    private ObservableCollection<ProxyRow> Rows { get; } = [];

    // The servers and ports of the nodes, as the core's node details say them (the node list does not carry them): asked
    // for a node when its row first gets a control, and again after the node was saved.
    private readonly Dictionary<string, (string Server, ulong Port)> addresses = [];
    private readonly HashSet<string> addressAsked = [];
    private bool redrawQueued;

    // Whether the core sends all traffic directly (null while it has not said), whether a change of that is out, and the
    // protocol the table is narrowed to (null: every protocol).
    private bool? directEgress;
    private bool directEgressBusy;
    private string? protocolFilter;
    private IReadOnlyList<string> protocolItems = [];

    // What the core said to the last check of the profile or choice of the fastest node.
    private string? result;

    // How the rows are sorted by name: 0 as the core lists them, 1 ascending, 2 descending.
    private int sorting;
    private Strings? strings;
    private CoreLink? core;
    private string? subscription;
    private bool active;

    private Proxies? proxies;

    // The subscriptions the core says there are (null while it has not said), the ones it is still working
    // on, and the list of them while it is open.
    private IReadOnlyList<Subscription>? subscriptions;
    private readonly HashSet<string> changing = [];
    private SubscriptionsDialog? dialog;

    // The policy groups the core says there are (null while it has not said), the ones it is still choosing
    // a member for, and the list of them while it is open.
    private IReadOnlyList<Group>? policies;
    private readonly HashSet<string> choosing = [];
    private GroupsDialog? policyDialog;

    // The node whose details are open (null when none are), whether the core is saving or removing it, why
    // that did not work, and the dialog that shows it. "opening" is set while the core is asked for a
    // node's details, so that a second press does not ask again.
    private NodeDetails? node;
    private bool nodeBusy;
    private string? nodeProblem;
    private NodeDialog? nodeDialog;

    // The checkup of the node whose details are open: whether it runs, what it found and why it did not
    // work. Checkups are numbered so that the answer for a dialog that has closed since is dropped.
    private int checkups;
    private bool checkupRunning;
    private IReadOnlyList<CheckupSection>? checkupSections;
    private string? checkupProblem;
    private bool opening;
    private string query = "";
    private ProxiesBusy busy;

    // Why the last thing the user asked for did not work, and why the core would not give the list.
    private string? failure;
    private string? trouble;

    // Questions are numbered so that an answer overtaken by a newer question is dropped.
    private int asked;
    private int unanswered;

    // Counts the changes of the link to the core, so that the answer to something asked of a core that has
    // gone since is not taken for the present one's.
    private int era;

    // The rows the list holds now, to change only what differs.
    private IReadOnlyList<ProxyRow> drawn = [];

    // Set while the page itself changes the list, so that this is not taken for the user choosing a node.
    private bool syncing;

    public ProxiesPage()
    {
        InitializeComponent();
        NodeList.ItemsSource = Rows;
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
        strings = model.Strings;
        core = model.Core;
        subscription = model.Subscription;
        active = true;

        // The page is the proxies page, or one subscription of it (an entry of the sidebar under Proxies).
        Heading.Text = subscription ?? strings["nav.proxies"];
        NameColumn.Text = strings["proxies.column.name"];
        ProtocolColumn.Text = strings["proxies.column.protocol"];
        DelayColumn.Text = strings["proxies.column.delay"];
        InspectorNameKey.Text = strings["proxies.column.name"];
        InspectorProtocolKey.Text = strings["proxies.column.protocol"];
        InspectorDelayKey.Text = strings["proxies.column.delay"];
        AddressColumn.Text = strings["proxies.column.address"];
        InspectorAddressKey.Text = strings["proxies.column.address"];
        InspectorPortKey.Text = strings["node.port"];
        UseButton.Content = strings["proxies.use"];
        TestNodeButton.Content = strings["proxies.test_one"];
        AutomationProperties.SetName(FastestButton, strings["proxies.select_fastest"]);
        ToolTipService.SetToolTip(FastestButton, strings["proxies.select_fastest"]);
        AutomationProperties.SetName(CheckButton, strings["proxies.check_profile"]);
        ToolTipService.SetToolTip(CheckButton, strings["proxies.check_profile"]);
        AutomationProperties.SetName(ProtocolBox, strings["proxies.protocol_filter"]);
        ToolTipService.SetToolTip(ProtocolBox, strings["proxies.protocol_filter"]);
        DirectEgressLabel.Text = strings["proxies.direct_egress"];
        AutomationProperties.SetName(DirectEgressSwitch, strings["proxies.direct_egress"]);
        ToolTipService.SetToolTip(DirectEgressSwitch, strings["proxies.direct_egress"]);
        AutomationProperties.SetName(AddButton, strings["proxies.add"]);
        ToolTipService.SetToolTip(AddButton, strings["proxies.add"]);
        AutomationProperties.SetName(UpdateButton, strings["proxies.update_current"]);
        ToolTipService.SetToolTip(UpdateButton, strings["proxies.update_current"]);
        AutomationProperties.SetName(SubscriptionsButton, strings["proxies.subscriptions"]);
        ToolTipService.SetToolTip(SubscriptionsButton, strings["proxies.subscriptions"]);
        AutomationProperties.SetName(InspectorButton, strings["proxies.inspector"]);
        ToolTipService.SetToolTip(InspectorButton, strings["proxies.inspector"]);
        AutomationProperties.SetName(SortButton, strings["proxies.column.name"]);
        LinkBox.PlaceholderText = strings["proxies.import.link"];
        AutomationProperties.SetName(LinkBox, strings["proxies.import.link"]);
        SearchBox.PlaceholderText = strings["proxies.search"];
        AutomationProperties.SetName(SearchBox, strings["proxies.search"]);
        AutomationProperties.SetName(NodeList, strings["proxies.list"]);
        GroupsButton.Content = strings["proxies.groups"];
        Draw();

        InspectorColumn.RegisterPropertyChangedCallback(UIElement.VisibilityProperty, (_, _) =>
            InspectorButton.IsChecked = InspectorColumn.Visibility == Visibility.Visible);
        InspectorButton.IsChecked = InspectorColumn.Visibility == Visibility.Visible;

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
        dialog?.Close();
        policyDialog?.Close();
        nodeDialog?.Close();
        if (core is not null)
        {
            core.Changed -= OnCoreChanged;
        }
    }

    private bool Connected => core?.Status.State == LinkState.Connected;

    // Raised on a thread of the link; the page is touched on its own.
    private void OnCoreChanged(LinkStatus status) => DispatcherQueue.TryEnqueue(() =>
    {
        if (!active)
        {
            return;
        }
        // What was known and what was asked belong to the connection that was.
        era++;
        asked++;
        proxies = null;
        subscriptions = null;
        changing.Clear();
        policies = null;
        choosing.Clear();
        directEgress = null;
        directEgressBusy = false;
        result = null;
        node = null;
        nodeBusy = false;
        nodeProblem = null;
        addresses.Clear();
        addressAsked.Clear();
        ForgetCheckup();
        busy = default;
        failure = null;
        trouble = null;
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

    /// <summary>Asks the core for the list the search leaves and keeps the answer, unless a newer question went out meanwhile.</summary>
    private async Task RefreshAsync()
    {
        if (core is null)
        {
            return;
        }
        var mine = ++asked;
        unanswered++;
        try
        {
            var answer = await core.AskAsync(Proxies.Command, Proxies.Args(query), AskPatience);
            if (mine == asked && Connected)
            {
                proxies = Proxies.Read(answer);
                trouble = null;
            }
        }
        catch (RefusedException refused)
        {
            if (mine == asked)
            {
                proxies = null;
                trouble = refused.Message;
            }
        }
        catch (Exception error) when (error is IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // The link says so itself when the core is gone; a slow answer is asked for again.
        }
        finally
        {
            unanswered--;
        }
        await RefreshSubscriptionsAsync();
    }

    /// <summary>Asks the core which subscriptions and which policy groups there are. An answer that does not come leaves what was known.</summary>
    private async Task RefreshSubscriptionsAsync()
    {
        if (core is null)
        {
            return;
        }
        var asking = era;
        try
        {
            var answer = await core.AskAsync(Subscriptions.Command, NoArgs, AskPatience);
            if (asking == era && Connected)
            {
                subscriptions = Subscriptions.Read(answer);
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // Asked for again at the next tick.
        }
        try
        {
            var answer = await core.AskAsync(Proxies.Snapshot, NoArgs, AskPatience);
            if (asking == era && Connected && !directEgressBusy)
            {
                directEgress = Proxies.ReadDirectEgress(answer);
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // Asked for again at the next tick.
        }
        try
        {
            var answer = await core.AskAsync(PolicyGroups.Command, NoArgs, AskPatience);
            if (asking == era && Connected)
            {
                policies = PolicyGroups.Read(answer);
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // Asked for again at the next tick.
        }
    }

    /// <summary>Asks again at once, not at the next tick: also while an earlier question is still out.</summary>
    private async void RefreshNow()
    {
        if (!active || !Connected)
        {
            return;
        }
        await RefreshAsync();
        if (active)
        {
            Draw();
        }
    }

    private async void Act(ProxyAction action)
    {
        if (core is null || !active)
        {
            return;
        }
        var asking = era;
        busy = busy.With(action.Kind, true);
        failure = null;
        result = null;
        Draw();

        string? problem = null;
        string? said = null;
        try
        {
            var link = core;
            var patience = action.Kind is ProxyActionKind.Test or ProxyActionKind.Fastest ? TestPatience : ActPatience;
            if (action.Kind == ProxyActionKind.Import && SubscriptionFile.IsPath(action.Value) && strings is { } wording)
            {
                // The core service opens no path a window names: the file is read here, as this user.
                var args = await Task.Run(() => SubscriptionFile.Args(action.Value, wording));
                await link.AskAsync(SubscriptionFile.Command, args, patience);
            }
            else
            {
                var answer = await link.AskAsync(action.Command, action.Args(), patience);
                if (strings is { } answerWording)
                {
                    said = action.Kind switch
                    {
                        ProxyActionKind.Fastest => Proxies.FastestResult(answerWording, answer),
                        ProxyActionKind.Check => Settings.ValidateResult(answerWording, answer),
                        _ => null,
                    };
                }
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = error.Message;
        }
        if (asking != era)
        {
            // The core that was asked is gone; what it was busy with went with it.
            return;
        }
        // The list as it is after this, before the page stops saying that the core is busy with it.
        await RefreshAsync();
        if (asking != era)
        {
            return;
        }
        busy = busy.With(action.Kind, false);
        failure = problem;
        result = problem is null && said is { Length: > 0 } ? said : null;
        if (action.Kind == ProxyActionKind.Import && problem is null)
        {
            LinkBox.Text = "";
            AddFlyout.Hide();
        }
        if (active)
        {
            Draw();
        }
    }

    /// <summary>Asks the core for a change to one subscription. The others do not wait for it.</summary>
    private async void Change(SubscriptionChange change)
    {
        if (core is null || !active || !Connected || !changing.Add(change.Id))
        {
            return;
        }
        var asking = era;
        failure = null;
        Draw();

        string? problem = null;
        try
        {
            await core.AskAsync(change.Command, change.Args(), ActPatience);
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = error.Message;
        }
        if (asking != era)
        {
            // The core that was asked is gone; what it was busy with went with it.
            return;
        }
        // The nodes and the subscriptions as they are after this, before the row can be asked again.
        await RefreshAsync();
        if (asking != era)
        {
            return;
        }
        changing.Remove(change.Id);
        failure = problem;
        if (active)
        {
            Draw();
        }
    }

    /// <summary>Tells the core which member the user chose for a policy group. The other groups do not wait for it.</summary>
    private async void Choose(GroupChoice choice)
    {
        if (core is null || !active || !Connected || !choosing.Add(choice.Group))
        {
            return;
        }
        var asking = era;
        failure = null;
        Draw();

        string? problem = null;
        try
        {
            await core.AskAsync(GroupChoice.Command, choice.Args(), ActPatience);
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = error.Message;
        }
        if (asking != era)
        {
            // The core that was asked is gone; what it was busy with went with it.
            return;
        }
        // The nodes and the groups as they are after this, before a member can be chosen in the group again.
        await RefreshAsync();
        if (asking != era)
        {
            return;
        }
        choosing.Remove(choice.Group);
        failure = problem;
        if (active)
        {
            Draw();
        }
    }

    /// <summary>Whether a dialog is over the page: Windows shows one at a time.</summary>
    private bool DialogOpen => dialog is not null || policyDialog is not null || nodeDialog is not null;

    private void OnDetailsLoaded(object sender, RoutedEventArgs e)
    {
        // The button shows only a picture: what it does is said in its tooltip and to a screen reader.
        if (sender is Button button && strings is not null)
        {
            AutomationProperties.SetName(button, strings["node.details"]);
            ToolTipService.SetToolTip(button, strings["node.details"]);
        }
    }

    /// <summary>Asks the core about the node of the row whose button was pressed and shows the answer in a dialog.</summary>
    private async void OnDetails(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is not ProxyRow row
            || strings is null || core is null || !active || !Connected || DialogOpen || opening)
        {
            return;
        }
        var asking = era;
        opening = true;
        NodeDetails details;
        try
        {
            details = Node.Read(await core.AskAsync(Node.Command, Node.Args(row.Id), AskPatience));
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            if (asking == era && active)
            {
                failure = error.Message;
                Draw();
            }
            return;
        }
        finally
        {
            opening = false;
        }
        if (asking != era || !active || DialogOpen)
        {
            return;
        }
        node = details;
        nodeBusy = false;
        nodeProblem = null;
        failure = null;
        ForgetCheckup();
        var opened = new NodeDialog(strings, SaveNode, RemoveNode, CheckNode) { XamlRoot = XamlRoot, RequestedTheme = ActualTheme };
        nodeDialog = opened;
        Draw();
        try
        {
            await opened.ShowAsync();
        }
        finally
        {
            nodeDialog = null;
            node = null;
            nodeProblem = null;
            ForgetCheckup();
            if (active)
            {
                NodeList.Focus(FocusState.Programmatic);
            }
        }
    }

    /// <summary>
    /// Saves what the user typed for the node whose details are open: the core says first whether it can be
    /// saved, and afterwards what the node is now.
    /// </summary>
    private async void SaveNode(NodeDraft draft)
    {
        if (core is null || strings is null || !active || !Connected || nodeBusy || node is not { } details)
        {
            return;
        }
        var asking = era;
        nodeBusy = true;
        nodeProblem = null;
        Draw();

        string? problem = null;
        NodeDetails? now = null;
        try
        {
            problem = Node.Problem(strings, await core.AskAsync(NodeDraft.CheckCommand, draft.CheckArgs(), AskPatience));
            if (problem is null)
            {
                await core.AskAsync(NodeDraft.SaveCommand, draft.SaveArgs(details.Id), ActPatience);
                now = Node.Read(await core.AskAsync(Node.Command, Node.Args(details.Id), AskPatience));
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem ??= error.Message;
        }
        if (asking != era)
        {
            // The core that was asked is gone; what it was busy with went with it.
            return;
        }
        // The list as it is after this, before the node can be saved again.
        await RefreshAsync();
        if (asking != era)
        {
            return;
        }
        nodeBusy = false;
        if (node?.Id == details.Id)
        {
            nodeProblem = problem;
            node = now ?? node;
        }
        // The server or the port may be another now: asked for again when the row is drawn.
        addresses.Remove(details.Id);
        addressAsked.Remove(details.Id);
        if (active)
        {
            Draw();
        }
    }

    /// <summary>Drops the checkup of a dialog that closed: its answer, when it comes, is not drawn.</summary>
    private void ForgetCheckup()
    {
        checkups++;
        checkupRunning = false;
        checkupSections = null;
        checkupProblem = null;
    }

    /// <summary>Runs a checkup of the node whose details are open; <paramref name="throughput"/> adds the download.</summary>
    private async void CheckNode(bool throughput)
    {
        if (core is null || strings is null || !active || !Connected || checkupRunning || node is not { } details)
        {
            return;
        }
        var mine = ++checkups;
        checkupRunning = true;
        checkupProblem = null;
        Draw();

        IReadOnlyList<CheckupSection>? sections = null;
        string? problem = null;
        try
        {
            sections = Checkup.Show(strings, await core.AskAsync(Checkup.Command, Checkup.Args(details.Id, throughput), CheckupPatience));
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = error.Message;
        }
        if (mine != checkups)
        {
            return;
        }
        checkupRunning = false;
        checkupSections = sections;
        checkupProblem = problem;
        if (active)
        {
            Draw();
        }
    }

    /// <summary>Removes the node whose details are open. Its dialog goes with it.</summary>
    private async void RemoveNode()
    {
        if (core is null || !active || !Connected || nodeBusy || node is not { } details)
        {
            return;
        }
        var asking = era;
        nodeBusy = true;
        nodeProblem = null;
        Draw();

        string? problem = null;
        try
        {
            await core.AskAsync(Node.Remove, Node.Args(details.Id), ActPatience);
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = error.Message;
        }
        if (asking != era)
        {
            return;
        }
        await RefreshAsync();
        if (asking != era)
        {
            return;
        }
        nodeBusy = false;
        if (node?.Id == details.Id)
        {
            if (problem is null)
            {
                node = null;
            }
            else
            {
                nodeProblem = problem;
            }
        }
        if (active)
        {
            Draw();
        }
    }

    private async void OnGroups(object sender, RoutedEventArgs e)
    {
        // One dialog at a time.
        if (strings is null || DialogOpen || policies is not { Count: > 0 })
        {
            return;
        }
        var opened = new GroupsDialog(strings, Choose) { XamlRoot = XamlRoot, RequestedTheme = ActualTheme };
        policyDialog = opened;
        Draw();
        try
        {
            await opened.ShowAsync();
        }
        finally
        {
            policyDialog = null;
            if (active && GroupsButton.Visibility == Visibility.Visible)
            {
                GroupsButton.Focus(FocusState.Programmatic);
            }
        }
    }

    private async void OnSubscriptions(object sender, RoutedEventArgs e)
    {
        if (strings is null || DialogOpen || subscriptions is null)
        {
            return;
        }
        var opened = new SubscriptionsDialog(strings, Change) { XamlRoot = XamlRoot, RequestedTheme = ActualTheme };
        dialog = opened;
        Draw();
        try
        {
            await opened.ShowAsync();
        }
        finally
        {
            dialog = null;
            if (active)
            {
                SubscriptionsButton.Focus(FocusState.Programmatic);
            }
        }
    }

    private void OnImport(object sender, RoutedEventArgs e)
    {
        var location = LinkBox.Text.Trim();
        if (location.Length > 0 && Shown().CanImport)
        {
            Act(new ProxyAction(ProxyActionKind.Import, location));
        }
    }

    private void OnLinkKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == Windows.System.VirtualKey.Enter)
        {
            e.Handled = true;
            OnImport(sender, e);
        }
    }

    private void OnAddOpened(object? sender, object e)
    {
        LinkBox.Focus(FocusState.Programmatic);
    }

    private void OnInspector(object sender, RoutedEventArgs e)
    {
        InspectorColumn.Visibility = InspectorButton.IsChecked == true ? Visibility.Visible : Visibility.Collapsed;
    }

    /// <summary>Downloads the subscription of the page again.</summary>
    private void OnUpdate(object sender, RoutedEventArgs e)
    {
        if (CurrentSubscription() is { Refreshable: true } current)
        {
            Change(new SubscriptionChange(SubscriptionChangeKind.Update, current.Id));
        }
    }

    /// <summary>Sorts by name: ascending, then descending, then as the core lists the nodes.</summary>
    private void OnSort(object sender, RoutedEventArgs e)
    {
        sorting = (sorting + 1) % 3;
        SortGlyph.Visibility = sorting == 0 ? Visibility.Collapsed : Visibility.Visible;
        SortGlyph.Glyph = sorting == 2 ? "\uE70D" : "\uE70E";
        Draw();
    }

    /// <summary>Uses the node the inspector shows.</summary>
    private void OnUse(object sender, RoutedEventArgs e)
    {
        if (NodeList.SelectedItem is ProxyRow row && !row.Selected && Shown().CanSwitch)
        {
            Act(new ProxyAction(ProxyActionKind.Switch, row.Id));
        }
    }

    /// <summary>Tests the delay of exactly the node the inspector shows, by its id: a node of a similar name is not tested.</summary>
    private void OnTestNode(object sender, RoutedEventArgs e)
    {
        if (NodeList.SelectedItem is ProxyRow row && Shown().CanTest)
        {
            Act(new ProxyAction(ProxyActionKind.TestOne, row.Id));
        }
    }

    /// <summary>Tests every node and uses the fastest.</summary>
    private void OnFastest(object sender, RoutedEventArgs e)
    {
        if (Shown().CanFastest)
        {
            Act(new ProxyAction(ProxyActionKind.Fastest, ""));
        }
    }

    /// <summary>Asks the core whether the engine can run the profile.</summary>
    private void OnCheck(object sender, RoutedEventArgs e)
    {
        if (Shown().CanCheck)
        {
            Act(new ProxyAction(ProxyActionKind.Check, ""));
        }
    }

    private void OnProtocolChanged(object sender, SelectionChangedEventArgs e)
    {
        if (syncing || strings is null)
        {
            return;
        }
        // Item 0 is "all protocols".
        protocolFilter = ProtocolBox.SelectedIndex > 0 && ProtocolBox.SelectedIndex <= protocolItems.Count
            ? protocolItems[ProtocolBox.SelectedIndex - 1]
            : null;
        Draw();
    }

    /// <summary>Sends all traffic directly, or through the node again: the core restarts a running engine on it.</summary>
    private async void OnDirectEgress(object sender, RoutedEventArgs e)
    {
        // Until the core has said, the switch reads as off.
        var known = directEgress ?? false;
        if (syncing || core is null || !active || !Connected || directEgressBusy || DirectEgressSwitch.IsOn == known)
        {
            return;
        }
        var wanted = DirectEgressSwitch.IsOn;
        var asking = era;
        directEgressBusy = true;
        // Busy is shown at once, not at the next redraw: a second press while the core is still answering would
        // flip the switch back on screen, be ignored above, and then be overwritten by the answer.
        DirectEgressSwitch.IsEnabled = false;
        failure = null;
        string? problem = null;
        try
        {
            await core.AskAsync(Proxies.SetDirectEgress, Proxies.DirectEgressArgs(wanted), ActPatience);
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            problem = error.Message;
        }
        if (asking != era)
        {
            return;
        }
        directEgressBusy = false;
        if (problem is null)
        {
            directEgress = wanted;
        }
        failure = problem;
        if (active)
        {
            Draw();
        }
        RefreshNow();
    }

    /// <summary>The subscription the page is about: the one it is named after, or the one of the chosen node.</summary>
    private Subscription? CurrentSubscription()
    {
        if (subscriptions is null || strings is null)
        {
            return null;
        }
        var heading = subscription ?? (NodeList.SelectedItem as ProxyRow)?.Heading;
        return heading is null
            ? null
            : subscriptions.FirstOrDefault(each => (each.Pasted ? strings["proxies.group.pasted"] : each.Name) == heading);
    }

    private void OnTest(object sender, RoutedEventArgs e)
    {
        if (Shown().CanTest)
        {
            Act(new ProxyAction(ProxyActionKind.Test, query));
        }
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e)
    {
        if (SearchBox.Text == query)
        {
            return;
        }
        query = SearchBox.Text;
        RefreshNow();
    }

    private void OnSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        DrawInspector();
        if (syncing || NodeList.SelectedItem is not ProxyRow row)
        {
            return;
        }
        // Choosing the node that is already in use asks for nothing.
        if (!row.Selected && Shown().CanSwitch)
        {
            Act(new ProxyAction(ProxyActionKind.Switch, row.Id));
        }
    }

    private void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        if (!args.InRecycleQueue && args.Item is ProxyRow row && strings is not null)
        {
            AutomationProperties.SetName(args.ItemContainer, row.Label);
            AutomationProperties.SetHelpText(args.ItemContainer, row.Description(strings));
            Want(row.Id);
            ShowAddress(args.ItemContainer);
        }
    }

    // Below this width the table has no room for the address column beside the name (the inspector shows the address):
    // the column collapses instead of the name running into the protocol.
    private const double AddressMinTableWidth = 640;
    private bool addressShown = true;

    private void OnTableSizeChanged(object sender, SizeChangedEventArgs e)
    {
        var shown = e.NewSize.Width >= AddressMinTableWidth;
        if (shown == addressShown)
        {
            return;
        }
        addressShown = shown;
        AddressHeaderColumn.Width = shown ? (GridLength)Application.Current.Resources["MacColumnAddress"] : new GridLength(0);
        AddressColumn.Visibility = shown ? Visibility.Visible : Visibility.Collapsed;
        for (var i = 0; i < NodeList.Items.Count; i++)
        {
            if (NodeList.ContainerFromIndex(i) is SelectorItem item)
            {
                ShowAddress(item);
            }
        }
    }

    // The row's template may not exist yet when its container is prepared: the row sets its address column once it is loaded.
    private void OnRowLoaded(object sender, RoutedEventArgs e) => ShowAddress(sender as Grid);

    private void ShowAddress(SelectorItem container) => ShowAddress(container.ContentTemplateRoot as Grid);

    private void ShowAddress(Grid? grid)
    {
        if (grid is not null && grid.ColumnDefinitions.Count > 3)
        {
            grid.ColumnDefinitions[3].Width = addressShown ? (GridLength)Application.Current.Resources["MacColumnAddress"] : new GridLength(0);
            foreach (var child in grid.Children)
            {
                if (child is TextBlock text && Grid.GetColumn(text) == 3)
                {
                    text.Visibility = addressShown ? Visibility.Visible : Visibility.Collapsed;
                }
            }
        }
    }

    private ProxiesShown Shown() =>
        Proxies.Show(strings!, core?.Status.State != LinkState.Unavailable, proxies, busy, failure ?? trouble);

    private void Draw()
    {
        if (strings is null)
        {
            return;
        }
        var shown = Shown();
        ImportButton.Content = shown.Import;
        ImportButton.IsEnabled = shown.CanImport;
        var current = CurrentSubscription();
        UpdateButton.IsEnabled = current is { Refreshable: true } && !changing.Contains(current.Id);
        FastestButton.IsEnabled = shown.CanFastest;
        CheckButton.IsEnabled = shown.CanCheck;
        // The test button is only a picture: its wording is its name and its tooltip.
        AutomationProperties.SetName(TestButton, shown.Test);
        ToolTipService.SetToolTip(TestButton, shown.Test);
        TestButton.IsEnabled = shown.CanTest;
        // One subscription's page lists its nodes only (all of them when that subscription is gone).
        var rows = subscription is not null && shown.Rows.Any(row => row.Heading == subscription)
            ? shown.Rows.Where(row => row.Heading == subscription).ToList()
            : shown.Rows;
        var all = ReferenceEquals(rows, shown.Rows);
        DrawProtocols(rows);
        if (protocolFilter is not null)
        {
            rows = Proxies.OfProtocol(rows, protocolFilter);
            all = false;
        }
        rows = Ordered(rows);
        CountText.Text = all ? shown.Count : Proxies.Count(strings, (ulong)rows.Count);
        var updated = CurrentSubscription()?.Updated;
        UpdatedText.Text = updated is null ? "" : strings.Format("subscriptions.updated", Subscriptions.UpdatedAgo(strings, updated, DateTime.UtcNow));
        UpdatedText.Visibility = UpdatedDot.Visibility = updated is null ? Visibility.Collapsed : Visibility.Visible;
        Write(ErrorText, shown.Error);
        Write(ResultText, result);
        DrawDirectEgress();
        Write(NoticeText, shown.Notice);
        NodeList.Visibility = shown.Notice is null ? Visibility.Visible : Visibility.Collapsed;
        SubscriptionsButton.IsEnabled = subscriptions is not null;
        GroupsButton.Visibility = policies is { Count: > 0 } ? Visibility.Visible : Visibility.Collapsed;
        if (policyDialog is not null)
        {
            if (policies is not { Count: > 0 })
            {
                // The core that listed them is gone, or a subscription without groups came into use: there
                // is nothing left to choose in.
                policyDialog.Close();
            }
            else
            {
                policyDialog.Show(PolicyGroups.Show(strings, policies, choosing));
            }
        }
        if (nodeDialog is not null)
        {
            if (node is null)
            {
                // The node was removed, or the core that described it is gone.
                nodeDialog.Close();
            }
            else
            {
                nodeDialog.Show(Node.Show(strings, node, nodeBusy, nodeProblem));
                nodeDialog.ShowCheckup(checkupRunning, checkupSections, checkupProblem);
            }
        }
        if (dialog is not null)
        {
            if (subscriptions is null)
            {
                // The core that listed them is gone: nothing of what the dialog shows can be asked for.
                dialog.Close();
            }
            else
            {
                dialog.Show(Subscriptions.Show(strings, subscriptions, changing, DateTime.UtcNow));
            }
        }

        syncing = true;
        try
        {
            Sync(rows);
            // While the core is switching, the row the user chose stays selected, whatever the core still
            // says is in use.
            // The row is looked for among the ones the list holds: an equal row of a later answer is not it.
            var inUse = drawn.FirstOrDefault(row => row.Selected);
            if (!busy.Switching && !ReferenceEquals(NodeList.SelectedItem, inUse))
            {
                NodeList.SelectedItem = inUse;
            }
        }
        finally
        {
            syncing = false;
        }
        DrawInspector();
    }

    /// <summary>Makes the protocol filter hold "all protocols" and the protocols of these rows, keeping the user's choice while it is still there.</summary>
    private void DrawProtocols(IReadOnlyList<ProxyRow> rows)
    {
        if (strings is null)
        {
            return;
        }
        var wanted = Proxies.Protocols(rows);
        if (protocolFilter is not null && !wanted.Contains(protocolFilter))
        {
            protocolFilter = null;
        }
        var selected = protocolFilter is null ? 0 : wanted.ToList().IndexOf(protocolFilter) + 1;
        syncing = true;
        try
        {
            if (!wanted.SequenceEqual(protocolItems) || ProtocolBox.Items.Count != wanted.Count + 1)
            {
                protocolItems = wanted;
                ProtocolBox.Items.Clear();
                ProtocolBox.Items.Add(strings["proxies.protocol.all"]);
                foreach (var protocol in wanted)
                {
                    ProtocolBox.Items.Add(protocol);
                }
            }
            if (ProtocolBox.SelectedIndex != selected)
            {
                ProtocolBox.SelectedIndex = selected;
            }
            ProtocolBox.IsEnabled = wanted.Count > 0;
        }
        finally
        {
            syncing = false;
        }
    }

    /// <summary>Makes the switch say what the core says about the egress.</summary>
    private void DrawDirectEgress()
    {
        DirectEgressSwitch.IsEnabled = Connected && !directEgressBusy;
        if (directEgress is { } on && DirectEgressSwitch.IsOn != on && !directEgressBusy)
        {
            syncing = true;
            try
            {
                DirectEgressSwitch.IsOn = on;
            }
            finally
            {
                syncing = false;
            }
        }
    }

    /// <summary>The rows with the servers and ports the page knows, in the order the user chose.</summary>
    private IReadOnlyList<ProxyRow> Ordered(IReadOnlyList<ProxyRow> rows)
    {
        IEnumerable<ProxyRow> ordered = rows.Select(row =>
            addresses.TryGetValue(row.Id, out var known) ? row with { Address = Node.Address(known.Server, known.Port) } : row);
        if (sorting == 1)
        {
            ordered = ordered.OrderBy(row => row.Label, StringComparer.CurrentCultureIgnoreCase);
        }
        else if (sorting == 2)
        {
            ordered = ordered.OrderByDescending(row => row.Label, StringComparer.CurrentCultureIgnoreCase);
        }
        return ordered.ToList();
    }

    /// <summary>Asks the core for the server and port of a node, once, when its row first gets a control.</summary>
    private async void Want(string id)
    {
        if (core is null || !active || !Connected || addresses.ContainsKey(id) || !addressAsked.Add(id))
        {
            return;
        }
        var asking = era;
        try
        {
            var details = Node.Read(await core.AskAsync(Node.Command, Node.Args(id), AskPatience));
            if (asking != era || !active)
            {
                return;
            }
            addresses[id] = (details.Server, details.Port);
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // The node is gone, or the core is slow: the cell stays empty.
            return;
        }
        if (!redrawQueued)
        {
            // The answers of a screenful of rows come together: drawn once.
            redrawQueued = true;
            DispatcherQueue.TryEnqueue(() =>
            {
                redrawQueued = false;
                if (active)
                {
                    Draw();
                }
            });
        }
    }

    /// <summary>The inspector beside the table and the status bar: the facts of the chosen row, or nothing while none is chosen.</summary>
    private void DrawInspector()
    {
        if (strings is null)
        {
            return;
        }
        DrawFooter();
        if (NodeList.SelectedItem is not ProxyRow row)
        {
            InspectorBody.Visibility = Visibility.Collapsed;
            // The buttons stay where they are, but with no node chosen there is nothing for them to use or test.
            UseButton.IsEnabled = false;
            TestNodeButton.IsEnabled = false;
            return;
        }
        Want(row.Id);
        InspectorName.Text = row.Label;
        InspectorProtocol.Text = row.Protocol.Length > 0 ? row.Protocol : Overview.Unknown;
        InspectorAddress.Text = addresses.TryGetValue(row.Id, out var known) ? known.Server : Overview.Unknown;
        InspectorPort.Text = known.Server is null ? Overview.Unknown : known.Port.ToString(System.Globalization.CultureInfo.InvariantCulture);
        InspectorDelay.Text = row.Delay.Length > 0 ? row.Delay : Overview.Unknown;
        UseButton.IsEnabled = !row.Selected && Shown().CanSwitch;
        TestNodeButton.IsEnabled = Shown().CanTest;
        InspectorBody.Visibility = Visibility.Visible;
    }

    /// <summary>The status bar: how many nodes are chosen, how much of the subscription is used and when it expires.</summary>
    private void DrawFooter()
    {
        if (strings is null)
        {
            return;
        }
        var parts = new List<string>();
        if (NodeList.SelectedItem is ProxyRow)
        {
            parts.Add(strings.Format("proxies.status.selected", 1));
        }
        if (CurrentSubscription() is { } current)
        {
            if (current.Used is { } used)
            {
                parts.Add(current.Total is { } total
                    ? strings.Format("subscriptions.usage", Overview.Size(used), Overview.Size(total))
                    : strings.Format("subscriptions.usage.used", Overview.Size(used)));
            }
            if (current.Expired)
            {
                parts.Add(strings["subscriptions.expired"]);
            }
            else if (current.ExpireDate is { } day)
            {
                parts.Add(strings.Format("subscriptions.expire", day));
            }
        }
        FooterText.Text = string.Join(" · ", parts);
        FooterBar.Visibility = parts.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
    }

    /// <summary>Makes the list hold these rows, changing only what differs so that it stays where the user scrolled it.</summary>
    private void Sync(IReadOnlyList<ProxyRow> wanted)
    {
        if (drawn.SequenceEqual(wanted))
        {
            return;
        }
        var sameNodes = Rows.Count == wanted.Count && Rows.Zip(wanted).All(pair => pair.First.Id == pair.Second.Id);
        if (sameNodes)
        {
            // The same nodes with other delays, servers or another one in use.
            for (var index = 0; index < wanted.Count; index++)
            {
                if (Rows[index] != wanted[index])
                {
                    Rows[index] = wanted[index];
                }
            }
        }
        else
        {
            Rows.Clear();
            foreach (var row in wanted)
            {
                Rows.Add(row);
            }
        }
        drawn = Rows.ToList();
    }

    private static void Write(TextBlock block, string? text)
    {
        block.Text = text ?? "";
        block.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;
    }
}
