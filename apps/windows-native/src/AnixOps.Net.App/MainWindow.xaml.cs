using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.App.Pages;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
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

    public MainWindow(Launch launch, Strings strings, CoreLink core, UiPrefs prefs)
    {
        this.prefs = prefs;
        this.strings = strings;
        this.launch = launch;
        this.core = core;
        InitializeComponent();
        AppTrace.Write("main window components");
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
            if (section.Id == Sections.Mesh)
            {
                meshItem = item;
            }
            (section.Footer ? Navigation.FooterMenuItems : Navigation.MenuItems).Add(item);
            // The mesh page can be opened on only where its entry shows: with a mesh in the core, or in demo mode.
            if (section.Id == launch.Page && (section.Id != Sections.Mesh || launch.DemoMesh))
            {
                first = item;
            }
        }
        ApplyMesh();
        Navigation.SelectedItem = first ?? Navigation.MenuItems[0];

        AppTrace.Write("main window sidebar");
        BuildMenu();
        AppTrace.Write("main window menu");
        Show(core.Status);
        if (launch.Settings)
        {
            // Opened from the command line (screenshots, tests): once the window is on the screen.
            Root.Loaded += (_, _) => OpenSettings(launch.SettingsTab);
        }
        core.Changed += OnCoreChanged;
        meshTimer.Tick += (_, _) => CheckMesh();
        meshTimer.Start();
        Closed += (_, _) =>
        {
            core.Changed -= OnCoreChanged;
            meshTimer.Stop();
            // The settings are the main window's: they go with it.
            settings?.Close();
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
    private static bool Skips(string what) =>
        (Environment.GetEnvironmentVariable("ANIXOPS_NET_BISECT") ?? "").Split(',').Contains(what);

    private void BuildMenu()
    {
        if (Skips("nofooter"))
        {
            Navigation.PaneFooter = null!;
        }
        AutomationProperties.SetName(MainMenu, strings["menu.main"]);
        ToolTipService.SetToolTip(MainMenu, strings["menu.main"]);
        var item = new MenuFlyoutItem { Text = strings["nav.settings"], Icon = new FontIcon { Glyph = "\uE713" } };
        item.KeyboardAcceleratorTextOverride = "Ctrl+,";
        AutomationProperties.SetAutomationId(item, "Menu.Settings");
        item.Click += (_, _) => OpenSettings(null);
        var menu = new MenuFlyout();
        menu.Items.Add(item);
        if (!Skips("noflyout"))
        {
            UiLanguage.Apply(menu, strings.Language);
            MainMenu.Flyout = menu;
        }
        if (Skips("noaccel"))
        {
            return;
        }
        // VK_OEM_COMMA.
        var accelerator = new KeyboardAccelerator { Key = (Windows.System.VirtualKey)0xBC, Modifiers = Windows.System.VirtualKeyModifiers.Control };
        accelerator.Invoked += (_, args) =>
        {
            OpenSettings(null);
            args.Handled = true;
        };
        Root.KeyboardAccelerators.Add(accelerator);
    }

    /// <summary>Opens the settings window, or brings the one that is open to the front.</summary>
    public void OpenSettings(string? tab)
    {
        if (settings is not null)
        {
            settings.Open(tab);
            return;
        }
        var opened = new SettingsWindow(strings, core, appearance, prefs, OnPrefsChanged, tab);
        opened.Closed += (_, _) => settings = null;
        settings = opened;
        opened.Activate();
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
        catch (Exception error) when (error is IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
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
    });

    private void Show(LinkStatus status)
    {
        CoreStatus.Text = status.State switch
        {
            LinkState.Connected => strings.Format("core.connected", status.CoreVersion ?? ""),
            LinkState.Unavailable => strings["core.unavailable"],
            _ => strings["core.connecting"],
        };
        CoreConnecting.Visibility = status.State == LinkState.Connecting ? Visibility.Visible : Visibility.Collapsed;
        CoreConnected.Visibility = status.State == LinkState.Connected ? Visibility.Visible : Visibility.Collapsed;
        CoreUnavailable.Visibility = status.State == LinkState.Unavailable ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.SelectedItem is not NavigationViewItem { Tag: string id } || Sections.Find(id) is not { } section)
        {
            return;
        }
        var transition = args.RecommendedNavigationTransitionInfo ?? new EntranceNavigationTransitionInfo();
        if (section.Id == Sections.Activity)
        {
            demoRequests ??= DemoRequests.Make(launch.DemoRows);
            PageFrame.Navigate(
                typeof(RequestsPage),
                new RequestsPage.Model(strings, demoRequests, Demo: launch.DemoRows > 0, launch.Measure),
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
        else if (section.Id == Sections.Mesh)
        {
            PageFrame.Navigate(typeof(MeshPage), new MeshPage.Model(strings, core, launch.DemoMesh, launch.MeshVariant), transition);
        }
        else
        {
            PageFrame.Navigate(
                typeof(SectionPage),
                new SectionPage.Model(strings[section.Title], strings[section.Summary], strings["page.unfinished"]),
                transition);
        }
        // Leaving the mesh page hides its entry again if the core has no mesh.
        ApplyMesh();
    }

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);
}
