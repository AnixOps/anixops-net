using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.App.Pages;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Animation;

namespace AnixOps.Net.App;

/// <summary>The main window: the app's own title bar over a sidebar and the current page.</summary>
public sealed partial class MainWindow : Window
{
    // In effective pixels; the window is sized for the monitor's scale when it opens.
    private const int InitialWidth = 1180;
    private const int InitialHeight = 760;

    private readonly Strings strings;
    private readonly Launch launch;
    private readonly CoreLink core;
    private UiPrefs prefs;
    private AppPrefs appPrefs;
    private readonly AppLinkRunner links;
    private Appearance appearance;
    private IReadOnlyList<RequestRow>? demoRequests;
    private SettingsWindow? settings;

    // The mesh entry of the sidebar: there only while the core has a mesh (asked every few seconds), or in demo mode.
    private static readonly TimeSpan MeshPatience = TimeSpan.FromSeconds(10);
    private readonly DispatcherTimer meshTimer = new() { Interval = TimeSpan.FromSeconds(2) };
    private NavigationViewItem? meshItem;
    private bool meshAvailable;
    private bool meshAsking;
    private bool meshAttention;
    private InfoBadge? meshBadge;

    // The connection at the foot of the sidebar: what the core says, what the user asked for that it has not finished,
    // and the subscriptions under the proxies entry. Asked every two seconds while the core service is there.
    private static readonly TimeSpan ConnectionPatience = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan PressPatience = TimeSpan.FromSeconds(120);
    private static readonly JsonElement NoArgs = JsonSerializer.SerializeToElement(new Dictionary<string, string>());
    private readonly DispatcherTimer connectionTimer = new() { Interval = TimeSpan.FromSeconds(2) };
    private Overview? connection;
    private Pending connectionPending;
    private string? connectionFailure;
    // Why the core's state is not known although it answers: a refusal or an answer this window cannot read (a core of
    // another version). Stands until the next good answer or until the core changes.
    private string? connectionProblem;
    private int connectionAsked;
    private bool connectionBusy;
    private bool drawingConnection;
    private NavigationViewItem? proxiesItem;
    private IReadOnlyList<string> subscriptionNames = [];

    /// <summary>The tag of a subscription entry of the sidebar: the proxies page, with the nodes of that subscription.</summary>
    private sealed record SubscriptionTag(string Heading);

    public MainWindow(Launch launch, Strings strings, CoreLink core, UiPrefs prefs, AppPrefs appPrefs)
    {
        this.prefs = prefs;
        this.appPrefs = appPrefs;
        this.strings = strings;
        this.launch = launch;
        this.core = core;
        InitializeComponent();
        if (LayoutDump.Enabled)
        {
            // The UI tests that photograph the window ask it for the layout of the picture (LayoutDump).
            LayoutHook.Install(this, strings.Language);
        }

        // The font an ideograph falls back to follows the element's Language (the system's unless set: 组 shows as 組 for
        // Simplified Chinese). Set on the root, every page, the sidebar and the controls made later inherit it.
        Root.Language = UiLanguage.Tag(strings.Language);
        Title = strings["app.name"];
        AppName.Text = strings["app.name"];
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        // An unpackaged window does not take the program's icon on its own (title bar, Alt+Tab).
        AppWindow.SetIcon(System.IO.Path.Combine(AppContext.BaseDirectory, "AnixOpsNet.ico"));
        // No smaller than every page lays out in (WindowLimits); the opening size below is larger.
        WindowMinimum.Install(this);

        // What the command line names wins over what the user chose in the settings.
        ApplyAppearance(launch.Appearance != Appearance.System ? launch.Appearance : prefs.Appearance);

        var scale = GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(this)) / 96.0;
        // The window opens whole on the display it is on: no larger than the work area, and not placed across its edge.
        var area = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        var width = Math.Min((int)(InitialWidth * scale), area.Width);
        var height = Math.Min((int)(InitialHeight * scale), area.Height);
        var left = Math.Clamp(AppWindow.Position.X, area.X, area.X + area.Width - width);
        var top = Math.Clamp(AppWindow.Position.Y, area.Y, area.Y + area.Height - height);
        AppWindow.MoveAndResize(new Windows.Graphics.RectInt32(left, top, width, height));

        AutomationProperties.SetName(Navigation, strings["nav.label"]);
        // The page the window opens on when none was asked for: where the chosen mode starts.
        var startPage = launch.Page == Sections.Overview && !launch.Settings ? AppPrefs.Home(appPrefs.ModeInUse) : launch.Page;
        NavigationViewItem? first = null;
        foreach (var section in Sections.All)
        {
            var item = new NavigationViewItem
            {
                Content = strings[section.Title],
                Tag = section.Id,
                Icon = new FontIcon { Glyph = section.Glyph },
            };
            AutomationProperties.SetAutomationId(item, section.AutomationId);
            // The look's pill (docs/ui-ux.md): radius and inset from the tokens; the colours are the sidebar's resources.
            item.CornerRadius = (CornerRadius)Application.Current.Resources["MacPillRadius"];
            item.Margin = (Thickness)Application.Current.Resources["MacSidebarItemMargin"];
            item.FontSize = (double)Application.Current.Resources["MacTypeBodySize"];
            if (section.Id == Sections.Mesh)
            {
                meshItem = item;
            }
            if (section.Id == Sections.Proxies)
            {
                proxiesItem = item;
            }
            if (section.Id == Sections.Activity)
            {
                // A small grey heading over the pages that observe: activity and requests.
                Navigation.MenuItems.Add(new NavigationViewItemHeader
                {
                    Content = strings["nav.observe"],
                    FontSize = (double)Application.Current.Resources["MacTypeSecondarySize"],
                });
            }
            (section.Footer ? Navigation.FooterMenuItems : Navigation.MenuItems).Add(item);
            // The mesh page can be opened on only where its entry shows: with a mesh in the core, or in demo mode.
            if (section.Id == startPage && (section.Id != Sections.Mesh || launch.DemoMesh))
            {
                first = item;
            }
        }
        ApplyMesh();
        Navigation.SelectedItem = first ?? Navigation.MenuItems.OfType<NavigationViewItem>().First();
        ApplyMode();

        BuildMenu();
        Show(core.Status);
        if (launch.Settings)
        {
            // Opened from the command line (screenshots, tests): once the window is on the screen.
            Root.Loaded += (_, _) => OpenSettings(launch.SettingsTab);
        }
        AutomationProperties.SetName(ConnectionSwitch, strings["overview.connect"]);
        DrawConnection();
        // The first start asks for the user agreement and the mode; a window a test or a screenshot started does not ask.
        if (AppPrefs.AsksOnStart(launch.Pipe is not null, launch.FirstRun) && (appPrefs.NeedsTerms || appPrefs.NeedsMode))
        {
            Root.Loaded += (_, _) => _ = AskFirstRunAsync();
        }
        links = new AppLinkRunner(strings, core, () => Content?.XamlRoot, () => Activate(), launch.LinkList);
        links.Start();
        core.Changed += OnCoreChanged;
        meshTimer.Tick += (_, _) => CheckMesh();
        meshTimer.Start();
        connectionTimer.Tick += (_, _) => AskConnection();
        connectionTimer.Start();
        AskConnection();
        Closed += (_, _) =>
        {
            core.Changed -= OnCoreChanged;
            meshTimer.Stop();
            links.Stop();
            // The settings are the main window's: they go with it.
            settings?.Close();
            connectionTimer.Stop();
        };
    }

    private void ApplyAppearance(Appearance next)
    {
        appearance = next;
        Root.RequestedTheme = next switch
        {
            Appearance.Light => ElementTheme.Light,
            Appearance.Dark => ElementTheme.Dark,
            _ => ElementTheme.Default,
        };
        // The caption buttons are drawn by the system and do not follow the content's theme on their own.
        AppWindow.TitleBar.PreferredTheme = next switch
        {
            Appearance.Light => TitleBarTheme.Light,
            Appearance.Dark => TitleBarTheme.Dark,
            _ => TitleBarTheme.UseDefaultAppMode,
        };
    }

    // The app menu and its shortcut: the settings are a window of their own, not a page.
    private void BuildMenu()
    {
        AutomationProperties.SetName(MainMenu, strings["menu.main"]);
        ToolTipService.SetToolTip(MainMenu, strings["menu.main"]);
        var item = new MenuFlyoutItem { Text = strings["nav.settings"], Icon = new FontIcon { Glyph = "\uE713" } };
        item.KeyboardAcceleratorTextOverride = "Ctrl+,";
        AutomationProperties.SetAutomationId(item, "Menu.Settings");
        item.Click += (_, _) => OpenSettings(null);
        var menu = new MenuFlyout();
        menu.Items.Add(item);
        UiLanguage.Apply(menu, strings.Language);
        MainMenu.Flyout = menu;
        // Ctrl+, as a key handler: a KeyboardAccelerator on the root makes Microsoft.UI.Xaml fail fast (0xc000027b) while the window
        // is shown. VK_OEM_COMMA.
        Root.AddHandler(
            UIElement.KeyDownEvent,
            new KeyEventHandler((_, args) =>
            {
                if (args.Key == (Windows.System.VirtualKey)0xBC
                    && InputKeyboardSource.GetKeyStateForCurrentThread(Windows.System.VirtualKey.Control).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down))
                {
                    OpenSettings(null);
                    args.Handled = true;
                }
            }),
            true);
    }

    /// <summary>Opens the settings window, or brings the one that is open to the front.</summary>
    public void OpenSettings(string? tab)
    {
        if (settings is not null)
        {
            settings.Open(tab);
            return;
        }
        var opened = new SettingsWindow(strings, core, appearance, prefs, OnPrefsChanged, appPrefs.ModeInUse, OnModeChanged, tab);
        opened.Closed += (_, _) => settings = null;
        settings = opened;
        opened.Activate();
    }

    private async Task AskFirstRunAsync()
    {
        if (Content?.XamlRoot is not { } xaml)
        {
            return;
        }
        await FirstRun.AskAsync(
            strings,
            xaml,
            appPrefs,
            next =>
            {
                var moved = next.ModeInUse != appPrefs.ModeInUse;
                appPrefs = next;
                if (moved)
                {
                    GoHome();
                }
            },
            () => Application.Current.Exit());
    }

    // The mode chosen in the settings: kept for the next start, and the sidebar follows at once.
    private void OnModeChanged(AppMode mode)
    {
        appPrefs = appPrefs with { Mode = mode };
        try
        {
            appPrefs.Save(AppPrefs.DefaultPath());
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Asked again at the next start; the window follows the choice meanwhile.
        }
        GoHome();
    }

    // The sidebar offers what the mode needs, and the window opens on the mode's home page.
    private void GoHome()
    {
        var home = AppPrefs.Home(appPrefs.ModeInUse);
        foreach (var item in Navigation.MenuItems.Concat(Navigation.FooterMenuItems).OfType<NavigationViewItem>())
        {
            if (item.Tag is string id && id == home)
            {
                item.Visibility = Visibility.Visible;
                Navigation.SelectedItem = item;
                break;
            }
        }
        ApplyMode();
    }

    private void ApplyMode()
    {
        foreach (var item in Navigation.MenuItems.Concat(Navigation.FooterMenuItems).OfType<NavigationViewItem>())
        {
            // The mesh entry has its own rule (ApplyMesh); the proxies entry's subscriptions go with the entry.
            if (item.Tag is string id && id != Sections.Mesh)
            {
                item.Visibility = AppPrefs.Offers(appPrefs.ModeInUse, id, ReferenceEquals(Navigation.SelectedItem, item)) ? Visibility.Visible : Visibility.Collapsed;
                if (Sections.Find(id) is { } section)
                {
                    item.Content = strings[AppPrefs.Title(appPrefs.ModeInUse, section)];
                }
            }
        }
    }

    // The colour scheme takes effect at once, in both windows; the language at the next start.
    private void OnPrefsChanged(UiPrefs next)
    {
        var scheme = next.Appearance != prefs.Appearance;
        prefs = next;
        if (scheme)
        {
            ApplyAppearance(next.Appearance);
            settings?.ApplyAppearance(next.Appearance);
        }
    }

    // Shows the mesh entry where it belongs: always in demo mode, otherwise while the core has a mesh. The page that is
    // open stays reachable, so that it can say why there is nothing to show.
    private void ApplyMesh()
    {
        if (meshItem is null)
        {
            return;
        }
        var shown = launch.DemoMesh || meshAvailable || ReferenceEquals(Navigation.SelectedItem, meshItem);
        meshItem.Visibility = shown ? Visibility.Visible : Visibility.Collapsed;
        // A notice stands: a dot on the entry, named for assistive technology (view.mesh_entry says so, as in the Linux client).
        if (meshAttention)
        {
            if (meshBadge is null)
            {
                // The dot stands right after the name, not at the far end of the row (mesh-ui.md: one dot after the name).
                var title = strings["nav.mesh"];
                meshBadge = new InfoBadge { VerticalAlignment = VerticalAlignment.Center };
                AutomationProperties.SetAutomationId(meshBadge, "Nav.Mesh.Attention");
                AutomationProperties.SetName(meshBadge, strings["mesh.entry.attention"]);
                var label = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
                label.Children.Add(new TextBlock { Text = title, VerticalAlignment = VerticalAlignment.Center });
                label.Children.Add(meshBadge);
                AutomationProperties.SetName(meshItem, title);
                meshItem.Content = label;
            }
        }
        else if (meshBadge is not null)
        {
            meshItem.Content = strings["nav.mesh"];
            meshBadge = null;
        }
    }

    /// <summary>Asks the core whether it has a mesh and whether a notice stands; the entry follows the answers. In demo mode the
    /// snapshot is the built-in one, and the shared question still goes to the service.</summary>
    private async void CheckMesh()
    {
        if (meshAsking)
        {
            return;
        }
        if (core.Status.State != LinkState.Connected)
        {
            meshAvailable = false;
            meshAttention = false;
            ApplyMesh();
            return;
        }
        meshAsking = true;
        try
        {
            JsonElement snapshot = launch.DemoMesh
                ? MeshDemo.Status(strings, launch.MeshVariant)
                : await core.AskAsync(MeshStatus.Command, MeshStatus.Args(), patience: MeshPatience);
            var status = MeshStatus.Read(snapshot);
            meshAvailable = status.Available;
            meshAttention = status.Available
                && MeshEntry.Read(await core.AskAsync(MeshEntry.Command, MeshEntry.Args(status.Raw), patience: MeshPatience)).Attention;
        }
        catch (RefusedException)
        {
            // A core built without a mesh refuses the command.
            meshAvailable = false;
            meshAttention = false;
        }
        catch (Exception error) when (CoreCompat.Standing(error))
        {
            // An answer of another shape (a core of another version) is no mesh.
            meshAvailable = false;
            meshAttention = false;
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // The link says so itself when the core is gone; a slow answer is asked for again.
        }
        finally
        {
            meshAsking = false;
        }
        ApplyMesh();
    }

    // Raised on a thread of the link; the window is touched on its own.
    private void OnCoreChanged(LinkStatus status) => DispatcherQueue.TryEnqueue(() =>
    {
        Show(core.Status);
        CheckMesh();
        if (core.Status.State != LinkState.Connected)
        {
            // What a core that is gone said last is not what the one that comes back will say.
            connectionAsked++;
            connection = null;
            connectionFailure = null;
            connectionProblem = null;
            ApplySubscriptions([]);
        }
        DrawConnection();
        AskConnection();
    });

    private OverviewShown ConnectionShown() =>
        Overview.Show(strings, core.Status.State != LinkState.Unavailable, connection, connectionPending, connectionFailure);

    private void DrawConnection()
    {
        var shown = ConnectionShown();
        ConnectionHeadline.Text = shown.Headline;
        ConnectionNode.Text = connectionFailure ?? connectionProblem ?? shown.Node;
        var on = connectionPending == Pending.Connecting
            || (connectionPending == Pending.Nothing && connection?.State == ConnectionState.Connected);
        ConnectionDotOn.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        ConnectionDotOff.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
        drawingConnection = true;
        try
        {
            ConnectionSwitch.IsOn = on;
            ConnectionSwitch.IsEnabled = shown.Enabled;
        }
        finally
        {
            drawingConnection = false;
        }
    }

    /// <summary>Asks the core for the connection and the subscriptions; an answer that does not come leaves what was known.</summary>
    private async void AskConnection()
    {
        if (connectionBusy || connectionPending != Pending.Nothing || core.Status.State != LinkState.Connected)
        {
            return;
        }
        connectionBusy = true;
        var mine = ++connectionAsked;
        try
        {
            var answer = await core.AskAsync(Overview.Command, patience: ConnectionPatience);
            if (mine == connectionAsked && core.Status.State == LinkState.Connected)
            {
                connection = Overview.Read(answer);
                connectionProblem = null;
            }
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // The link says so itself when the core is gone and a slow answer is asked for again; a refusal or an answer of
            // another shape stands, and the foot of the sidebar says so in place of the node.
            if (CoreCompat.Standing(error) && mine == connectionAsked && core.Status.State == LinkState.Connected)
            {
                connection = null;
                connectionProblem = CoreCompat.Describe(strings, error);
            }
        }
        try
        {
            var listed = Subscriptions.Read(await core.AskAsync(Subscriptions.Command, NoArgs, ConnectionPatience));
            if (mine == connectionAsked && core.Status.State == LinkState.Connected)
            {
                ApplySubscriptions(listed.Select(sub => sub.Pasted ? strings["proxies.group.pasted"] : sub.Name).ToList());
            }
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // The list under the proxies entry stays as it was; the notice of a core of another version says why it may be short.
        }
        finally
        {
            connectionBusy = false;
        }
        DrawConnection();
    }

    /// <summary>The switch at the foot of the sidebar: it connects and disconnects as the overview's button does.</summary>
    private async void OnConnectionToggled(object sender, RoutedEventArgs e)
    {
        if (drawingConnection || connectionPending != Pending.Nothing)
        {
            return;
        }
        var shown = ConnectionShown();
        var press = ConnectionSwitch.IsOn ? Press.Connect : Press.Disconnect;
        if (!shown.Enabled || press != shown.Press)
        {
            // The switch goes back to what the core says; when the core's state is not known, the line under it says why.
            DrawConnection();
            return;
        }
        connectionPending = Overview.PendingFor(press);
        connectionFailure = null;
        DrawConnection();
        string? problem = null;
        try
        {
            await core.AskAsync(Overview.CommandFor(press), patience: PressPatience);
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // Said in the line under the switch, in words: a command an older core does not know is not shown as it came.
            problem = CoreCompat.Describe(strings, error);
        }
        try
        {
            connection = Overview.Read(await core.AskAsync(Overview.Command, patience: ConnectionPatience));
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // Asked again at the next tick.
        }
        connectionPending = Pending.Nothing;
        connectionFailure = core.Status.State == LinkState.Connected ? problem : null;
        DrawConnection();
    }

    /// <summary>Makes the subscriptions under the proxies entry the ones the core lists. A subscription that was chosen and is
    /// gone leaves the proxies entry chosen.</summary>
    private void ApplySubscriptions(IReadOnlyList<string> names)
    {
        if (proxiesItem is null || names.SequenceEqual(subscriptionNames))
        {
            return;
        }
        var chosen = (Navigation.SelectedItem as NavigationViewItem)?.Tag as SubscriptionTag;
        subscriptionNames = names;
        proxiesItem.MenuItems.Clear();
        NavigationViewItem? again = null;
        for (var index = 0; index < names.Count; index++)
        {
            var child = new NavigationViewItem
            {
                Content = names[index],
                Tag = new SubscriptionTag(names[index]),
                Icon = new FontIcon { Glyph = "\uE71B" },
                CornerRadius = (CornerRadius)Application.Current.Resources["MacPillRadius"],
                Margin = (Thickness)Application.Current.Resources["MacSidebarItemMargin"],
                FontSize = (double)Application.Current.Resources["MacTypeBodySize"],
            };
            AutomationProperties.SetAutomationId(child, $"Nav.Proxies.Subscription.{index}");
            proxiesItem.MenuItems.Add(child);
            if (chosen?.Heading == names[index])
            {
                again = child;
            }
        }
        if (chosen is not null)
        {
            Navigation.SelectedItem = again ?? proxiesItem;
        }
    }

    private void Show(LinkStatus status)
    {
        CoreStatus.Text = status.State switch
        {
            LinkState.Connected => CoreCompat.ConnectedText(strings, core.AppVersion, status.CoreVersion),
            LinkState.Unavailable => strings["core.unavailable"],
            _ => strings["core.connecting"],
        };
        // The core service of another version stays noted at the top of the window until the versions agree.
        var notice = status.State == LinkState.Connected ? CoreCompat.WindowsNotice(strings, core.AppVersion, status.CoreVersion) : null;
        CoreMismatch.Title = notice?.Title ?? "";
        CoreMismatch.Message = notice?.Message ?? "";
        CoreMismatch.IsOpen = notice is not null;
        CoreConnecting.Visibility = status.State == LinkState.Connecting ? Visibility.Visible : Visibility.Collapsed;
        CoreConnected.Visibility = status.State == LinkState.Connected ? Visibility.Visible : Visibility.Collapsed;
        CoreUnavailable.Visibility = status.State == LinkState.Unavailable ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        var transition = args.RecommendedNavigationTransitionInfo ?? new EntranceNavigationTransitionInfo();
        if (args.SelectedItem is NavigationViewItem { Tag: SubscriptionTag subscription })
        {
            // A subscription under the proxies entry: the proxies page with that subscription's nodes.
            PageFrame.Navigate(typeof(ProxiesPage), new ProxiesPage.Model(strings, core, subscription.Heading), transition);
            return;
        }
        if (args.SelectedItem is not NavigationViewItem { Tag: string id } || Sections.Find(id) is not { } section)
        {
            return;
        }
        if (section.Id == Sections.Activity)
        {
            PageFrame.Navigate(typeof(ActivityPage), new ActivityPage.Model(strings, core), transition);
        }
        else if (section.Id == Sections.Requests)
        {
            demoRequests ??= DemoRequests.Make(launch.DemoRows);
            PageFrame.Navigate(
                typeof(RequestsPage),
                new RequestsPage.Model(strings, core, demoRequests, Demo: launch.DemoRows > 0, launch.Measure),
                transition);
        }
        else if (section.Id == Sections.Proxies)
        {
            PageFrame.Navigate(typeof(ProxiesPage), new ProxiesPage.Model(strings, core), transition);
        }
        else if (section.Id == Sections.Overview)
        {
            PageFrame.Navigate(typeof(OverviewPage), new OverviewPage.Model(strings, core), transition);
        }
        else if (section.Id == Sections.Extensions)
        {
            PageFrame.Navigate(typeof(ExtensionsPage), new ExtensionsPage.Model(strings, core, () => WinRT.Interop.WindowNative.GetWindowHandle(this), AppPrefs.Title(appPrefs.ModeInUse, section)), transition);
        }
        else if (section.Id == Sections.Mesh)
        {
            PageFrame.Navigate(typeof(MeshPage), new MeshPage.Model(strings, core, launch.DemoMesh, launch.MeshVariant), transition);
        }
        else if (section.Id == Sections.Rules)
        {
            PageFrame.Navigate(typeof(RulesPage), new RulesPage.Model(strings, core, launch.DemoRules, launch.RulesTab), transition);
        }
        // Leaving the mesh page hides its entry again if the core has no mesh.
        ApplyMesh();
        ApplyMode();
    }

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);
}
