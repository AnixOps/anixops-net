using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;

namespace AnixOps.Net.App;

/// <summary>
/// The settings, in a window of their own as the macOS Settings are: tabs along the top (<see cref="SettingsTabs"/>) and
/// the groups of each as rounded cards. The core holds almost all of them, and each change takes effect when it is
/// made (<see cref="Settings"/>); the colour scheme and the language are the window's own (<see cref="UiPrefs"/>).
/// The window asks the core every two seconds while it is open.
/// </summary>
public sealed partial class SettingsWindow : Window
{
    // In effective pixels.
    private const int InitialWidth = 640;
    private const int InitialHeight = 620;

    // Every row of a group is this tall, whatever its end holds; the buttons are compact so none is taller.
    private const double RowHeight = 44;

    // The most requests of AI tools the list shows, newest first (the core keeps 200).
    private const int AgentLogRows = 5;

    private static readonly TimeSpan AskPatience = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan PressPatience = TimeSpan.FromSeconds(120);

    // The core gives the download page 30 seconds.
    private static readonly TimeSpan UpdatePatience = TimeSpan.FromSeconds(45);
    private static readonly JsonElement Empty = JsonSerializer.SerializeToElement(new { });

    private readonly Strings strings;
    private readonly CoreLink core;
    private readonly Action<UiPrefs> prefsChanged;
    private AppMode appMode;
    private readonly Action<AppMode> modeChanged;
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(2) };
    private readonly Dictionary<string, (Button Button, Border Mark, UIElement Panel)> tabs = [];
    private readonly List<Control> needsCore = [];

    // The switches and pickers.
    private readonly ToggleSwitch startAfterLogin = new();
    private readonly ToggleSwitch autoConnect = new();
    private readonly ToggleSwitch tun = new();
    private readonly ToggleSwitch autoUpdate = new();
    private readonly ToggleSwitch autoRecover = new();
    private readonly ToggleSwitch autoFastest = new();
    private readonly ComboBox modeBox = new();
    private readonly ToggleSwitch blockQuic = new();
    private readonly ToggleSwitch onDemandEnabled = new();
    private readonly ComboBox otherWifi = new();
    private readonly ComboBox other = new();
    private readonly ComboBox appearanceBox = new();
    private readonly ComboBox languageBox = new();
    private readonly ToggleSwitch notifications = new();
    private readonly ToggleSwitch crashReports = new();
    private readonly ToggleSwitch metrics = new();
    private readonly ToggleSwitch agentRead = new();
    private readonly ToggleSwitch agentAct = new();
    private readonly ComboBox agentContent = new();

    // The values and the buttons.
    private readonly TextBlock version = ValueText("Settings.Version");
    private readonly TextBlock integrity = ValueText("Settings.Integrity");
    private readonly TextBlock coldStart = ValueText("Settings.ColdStart");
    private readonly TextBlock coreStatus = ValueText("Settings.CoreStatus");
    private readonly TextBlock systemProxy = ValueText("Settings.SystemProxyStatus");
    private readonly TextBlock metricsAddress = ValueText("Settings.MetricsAddress");
    private readonly TextBlock cliLocation = ValueText("Settings.CliLocation");
    private readonly Button cliCopy = new();
    private readonly TextBlock updateStatus = ValueText("Settings.UpdateStatus");
    private readonly Button updateCheck = new();
    private readonly HyperlinkButton updateOpen = new();
    private readonly StackPanel updateStatusRow = new();
    private readonly StackPanel updateOpenRow = new();
    private readonly TextBlock updateUnsigned = Note("Settings.UpdateUnsigned");
    private readonly Button restore = new();
    private readonly Button validate = new();
    private readonly Button restart = new();
    private readonly Button agentCopy = new();
    private readonly Button agentClear = new();
    private readonly TextBlock agentConfiguration = Note("Settings.AgentConfig");
    private readonly StackPanel agentLogRows = new();
    private readonly TextBlock restoreDone = Note("Settings.RestoreDone");
    private readonly TextBlock validateResult = Note("Settings.ValidateResult");
    private readonly TextBlock restartDone = Note("Settings.RestartDone");
    private readonly StackPanel ruleRows = new();
    private readonly UIElement metricsRow;

    private string cliTool = "";
    private bool cliOnPath;
    private UpdateState updateState = new(UpdateKind.Idle);
    private Button? addRule;
    private OnDemandRules rules = OnDemandRules.Read(Empty);
    private AgentAccess agent = AgentAccess.Off;
    private IReadOnlyList<AgentLogEntry> shownLog = [];
    private bool agentLogDrawn;
    private UiPrefs prefs;
    private bool drawing;
    private bool asking;
    private bool closed;
    private bool unreachableShown;
    private int epoch;

    /// <param name="strings">The interface language's wording.</param>
    /// <param name="core">The window's link to the core.</param>
    /// <param name="appearance">The colour scheme the window opens in.</param>
    /// <param name="prefs">The window's own settings as they stand.</param>
    /// <param name="prefsChanged">Called with the new window settings when the user changes one.</param>
    /// <param name="appMode">The mode the app is used in.</param>
    /// <param name="modeChanged">Called with the new mode when the user picks one.</param>
    /// <param name="tab">The tab to open on (<see cref="SettingsTabs.All"/>), or null for the first.</param>
    public SettingsWindow(Strings strings, CoreLink core, Appearance appearance, UiPrefs prefs, Action<UiPrefs> prefsChanged, AppMode appMode, Action<AppMode> modeChanged, string? tab)
    {
        this.appMode = appMode;
        this.modeChanged = modeChanged;
        this.strings = strings;
        this.core = core;
        this.prefs = prefs;
        this.prefsChanged = prefsChanged;
        InitializeComponent();
        if (LayoutDump.Enabled)
        {
            LayoutHook.Install(this, strings.Language);
        }
        Root.Language = UiLanguage.Tag(strings.Language);
        Title = strings["nav.settings"];
        AppWindow.SetIcon(System.IO.Path.Combine(AppContext.BaseDirectory, "AnixOpsNet.ico"));
        ApplyAppearance(appearance);

        var scale = GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(this)) / 96.0;
        var area = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        var width = Math.Min((int)(InitialWidth * scale), area.Width);
        var height = Math.Min((int)(InitialHeight * scale), area.Height);
        var left = Math.Clamp(AppWindow.Position.X, area.X, area.X + area.Width - width);
        var top = Math.Clamp(AppWindow.Position.Y, area.Y, area.Y + area.Height - height);
        AppWindow.MoveAndResize(new Windows.Graphics.RectInt32(left, top, width, height));
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsResizable = false;
            presenter.IsMaximizable = false;
        }

        // Nothing to say yet: a note with no words takes no room (the stack still puts its spacing around one that shows).
        restoreDone.Visibility = Visibility.Collapsed;
        validateResult.Visibility = Visibility.Collapsed;
        restartDone.Visibility = Visibility.Collapsed;
        metricsRow = BuildPanels();
        metricsRow.Visibility = Visibility.Collapsed;
        ShowUpdate(updateState);
        Select(tab is not null && SettingsTabs.All.Contains(tab) ? tab : SettingsTabs.General);
        DrawRules();
        Show();

        core.Changed += OnCoreChanged;
        timer.Tick += (_, _) => _ = RefreshAsync();
        timer.Start();
        Closed += (_, _) =>
        {
            closed = true;
            timer.Stop();
            core.Changed -= OnCoreChanged;
        };
        _ = RefreshAsync();
    }

    /// <summary>The window's colours, in the window and its title bar.</summary>
    public void ApplyAppearance(Appearance appearance)
    {
        Root.RequestedTheme = appearance switch
        {
            Appearance.Light => ElementTheme.Light,
            Appearance.Dark => ElementTheme.Dark,
            _ => ElementTheme.Default,
        };
        AppWindow.TitleBar.PreferredTheme = appearance switch
        {
            Appearance.Light => TitleBarTheme.Light,
            Appearance.Dark => TitleBarTheme.Dark,
            _ => TitleBarTheme.UseDefaultAppMode,
        };
    }

    /// <summary>Brings the window to the front on another tab.</summary>
    public void Open(string? tab)
    {
        if (tab is not null && SettingsTabs.All.Contains(tab))
        {
            Select(tab);
        }
        Activate();
    }

    // ---- building

    private static TextBlock ValueText(string id)
    {
        var text = new TextBlock
        {
            VerticalAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Right,
            Style = (Style)Application.Current.Resources["SecondaryBodyFullTextStyle"],
            IsTextSelectionEnabled = true,
            TextWrapping = TextWrapping.Wrap,
        };
        AutomationProperties.SetAutomationId(text, id);
        return text;
    }

    private static TextBlock Note(string id, string text = "")
    {
        var note = new TextBlock
        {
            Text = text,
            Style = (Style)Application.Current.Resources["SecondaryCaptionFullTextStyle"],
            TextWrapping = TextWrapping.Wrap,
            Margin = new Thickness(4, 0, 4, 0),
        };
        AutomationProperties.SetAutomationId(note, id);
        return note;
    }

    private TextBlock Heading(string text)
    {
        var heading = new TextBlock
        {
            Text = text,
            Margin = new Thickness(4, 8, 0, 0),
            Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"],
        };
        AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level2);
        return heading;
    }

    /// <summary>A card with its rows, a hairline between two.</summary>
    private Border Card(params UIElement[] rows)
    {
        var column = new StackPanel();
        foreach (var row in rows)
        {
            if (column.Children.Count > 0)
            {
                column.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
            }
            column.Children.Add(row);
        }
        return new Border { Style = (Style)Root.Resources["SettingsCard"], Child = column };
    }

    /// <summary>One line of a card: the title and what is set at its end.</summary>
    private Grid Row(string title, UIElement control)
    {
        var row = new Grid { Padding = new Thickness(16, 10, 16, 10), MinHeight = RowHeight, ColumnSpacing = 16 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        UiGeometry.SetRole(row, "row");
        var label = new TextBlock
        {
            Text = title,
            VerticalAlignment = VerticalAlignment.Center,
            Style = (Style)Application.Current.Resources["OpticalBodyFullTextStyle"],
            TextWrapping = TextWrapping.Wrap,
        };
        Grid.SetColumn(control as FrameworkElement ?? throw new ArgumentException("not an element"), 1);
        row.Children.Add(label);
        row.Children.Add(control);
        return row;
    }

    private static void Name(FrameworkElement control, string name, string id)
    {
        AutomationProperties.SetName(control, name);
        AutomationProperties.SetAutomationId(control, id);
    }

    private ToggleSwitch Switch(ToggleSwitch toggle, string title, string id, Action<bool> changed)
    {
        toggle.MinWidth = 0;
        toggle.OnContent = "";
        toggle.OffContent = "";
        toggle.VerticalAlignment = VerticalAlignment.Center;
        Name(toggle, title, id);
        toggle.Toggled += (_, _) =>
        {
            if (!drawing && !closed)
            {
                changed(toggle.IsOn);
            }
        };
        needsCore.Add(toggle);
        return toggle;
    }

    private ComboBox Choice(ComboBox box, string title, string id, IEnumerable<string> items, Action<int> changed)
    {
        box.MinWidth = 160;
        box.VerticalAlignment = VerticalAlignment.Center;
        foreach (var item in items)
        {
            box.Items.Add(item);
        }
        Name(box, title, id);
        box.SelectionChanged += (_, _) =>
        {
            if (!drawing && !closed && box.SelectedIndex >= 0)
            {
                changed(box.SelectedIndex);
            }
        };
        return box;
    }

    private Button Push(Button button, string label, string title, string id, Action pressed, bool coreNeeded = true)
    {
        button.Content = label;
        button.MinWidth = 96;
        button.MinHeight = 28;
        button.Padding = new Thickness(12, 3, 12, 3);
        button.VerticalAlignment = VerticalAlignment.Center;
        Name(button, title, id);
        button.Click += (_, _) => pressed();
        if (coreNeeded)
        {
            needsCore.Add(button);
        }
        return button;
    }

    private HyperlinkButton Link(string uri, string title, string id)
    {
        var link = new HyperlinkButton { Content = strings["settings.view"], NavigateUri = new Uri(uri), VerticalAlignment = VerticalAlignment.Center, MinHeight = 28, Padding = new Thickness(0, 3, 0, 3) };
        Name(link, title, id);
        return link;
    }

    private static UIElement Panel(params UIElement[] parts)
    {
        var column = new StackPanel { Spacing = 8, Margin = new Thickness(24, 8, 24, 24) };
        UiGeometry.SetRole(column, "page-content");
        foreach (var part in parts)
        {
            column.Children.Add(part);
        }
        return new ScrollViewer { VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Content = column };
    }

    /// <summary>A row with the hairline above it, so that the two show and hide together.</summary>
    private StackPanel Hairlined(UIElement row)
    {
        var column = new StackPanel();
        column.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
        column.Children.Add(row);
        return column;
    }

    /// <summary>
    /// The version, then the check for a newer version: only when the button is pressed, and a newer version is shown
    /// with a link to the download page (nothing is downloaded). The rows of the result show once there is one.
    /// </summary>
    private Border AboutCard()
    {
        var s = strings;
        updateOpen.Content = s["settings.update.open"];
        updateOpen.VerticalAlignment = VerticalAlignment.Center;
        updateOpen.MinHeight = 28;
        updateOpen.Padding = new Thickness(0, 3, 0, 3);
        Name(updateOpen, s["settings.update.open"], "Settings.UpdateOpen");
        updateStatusRow.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
        updateStatusRow.Children.Add(Row(s["settings.update.status"], updateStatus));
        updateOpenRow.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
        updateOpenRow.Children.Add(Row(s["settings.update.page"], updateOpen));
        updateUnsigned.Text = s["settings.update.unsigned"];
        var column = new StackPanel();
        column.Children.Add(Row(s["settings.version"], version));
        column.Children.Add(Hairlined(Row(s["settings.update"], Push(updateCheck, s["settings.update_check"], s["settings.update_check"], "Settings.UpdateCheck", CheckForUpdate))));
        column.Children.Add(updateStatusRow);
        column.Children.Add(updateOpenRow);
        column.Children.Add(Hairlined(Row(s["settings.terms"], Link(Settings.TermsUrl, s["settings.terms"], "Settings.Terms"))));
        column.Children.Add(Hairlined(Row(s["settings.privacy_policy"], Link(Settings.PrivacyUrl, s["settings.privacy_policy"], "Settings.PrivacyPolicy"))));
        return new Border { Style = (Style)Root.Resources["SettingsCard"], Child = column };
    }

    private UIElement BuildPanels()
    {
        var s = strings;
        var actions = Settings.Actions.Select(action => s[Settings.ActionWording(action)]).ToArray();

        // 通用
        var modes = AppPrefs.Modes.Select(mode => s[AppPrefs.Wording(mode)]).ToArray();
        var general = Panel(
            Heading(s["settings.group.mode"]),
            Card(Row(s["settings.mode"], Choice(modeBox, s["settings.mode"], "Settings.Mode", modes, at => { appMode = AppPrefs.Modes[at]; modeChanged(appMode); }))),
            Note("Settings.ModeNote", s["settings.mode.note"]),
            Heading(s["settings.group.startup"]),
            Card(
                Row(s["settings.start_after_login"], Switch(startAfterLogin, s["settings.start_after_login"], "Settings.StartAfterLogin", _ => SavePreferences())),
                Row(s["settings.auto_connect"], Switch(autoConnect, s["settings.auto_connect"], "Settings.AutoConnect", _ => SavePreferences()))),
            Heading(s["settings.group.connection"]),
            Card(
                Row(s["settings.tun"], Switch(tun, s["settings.tun"], "Settings.Tun", on => Send(NetworkMode.SetTunCommand, NetworkMode.TunArgs(on)))),
                Row(s["settings.auto_update_subscriptions"], Switch(autoUpdate, s["settings.auto_update_subscriptions"], "Settings.AutoUpdateSubscriptions", _ => SavePreferences())),
                Row(s["settings.auto_recover"], Switch(autoRecover, s["settings.auto_recover"], "Settings.AutoRecover", _ => SavePreferences())),
                Row(s["settings.auto_fastest"], Switch(autoFastest, s["settings.auto_fastest"], "Settings.AutoFastest", _ => SavePreferences()))),
            Note("Settings.TunNote", s["settings.tun.note"]),
            Note("Settings.AutoNote", s["settings.auto.note"]),
            Heading(s["settings.group.about"]),
            AboutCard(),
            updateUnsigned);

        // 网络
        var rulesCard = new Border { Style = (Style)Root.Resources["SettingsCard"], Child = new ListRegion(s["settings.on_demand"], "Settings.OnDemand", ruleRows) };
        var recovery = Row(s["settings.restore_network"], Push(restore, s["settings.restore"], s["settings.restore_network"], "Settings.RestoreNetwork", RestoreNetwork));
        var network = Panel(
            Heading(s["settings.group.traffic"]),
            Card(Row(s["settings.block_quic"], Switch(blockQuic, s["settings.block_quic"], "Settings.BlockQuic", on => Send(Settings.SetBlockQuic, Settings.BlockQuicArgs(on))))),
            Note("Settings.BlockQuicNote", s["settings.block_quic.note"]),
            GatewayBlock(),
            Heading(s["settings.group.on_demand"]),
            Card(
                Row(s["settings.on_demand.enabled"], Switch(onDemandEnabled, s["settings.on_demand.enabled"], "Settings.OnDemand.Enabled", on => Send(Settings.OnDemand, rules.Update(new OnDemandEdit.Enabled(on))))),
                Row(s["settings.on_demand.other_wifi"], Choice(otherWifi, s["settings.on_demand.other_wifi"], "Settings.OnDemand.OtherWifi", actions, at => Send(Settings.OnDemand, rules.Update(new OnDemandEdit.OtherWifi(Settings.Actions[at]))))),
                Row(s["settings.on_demand.other"], Choice(other, s["settings.on_demand.other"], "Settings.OnDemand.Other", actions, at => Send(Settings.OnDemand, rules.Update(new OnDemandEdit.Other(Settings.Actions[at])))))),
            Note("Settings.OnDemandNote", s["settings.on_demand.note"]),
            Heading(s["settings.on_demand.heading"]),
            rulesCard,
            Heading(s["settings.group.recovery"]),
            Card(recovery),
            Note("Settings.RestoreNote", s["settings.restore.note"]),
            restoreDone);
        needsCore.Add(otherWifi);
        needsCore.Add(other);

        // 外观
        var appearanceNames = new[] { s["settings.follow_system"], s["settings.appearance.light"], s["settings.appearance.dark"] };
        var languageNames = new[] { s["settings.follow_system"], Settings.LanguageName(Strings.Chinese), Settings.LanguageName(Strings.TraditionalChinese), Settings.LanguageName(Strings.English) };
        var appearance = Panel(
            Heading(s["settings.tab.appearance"]),
            Card(
                Row(s["settings.appearance"], Choice(appearanceBox, s["settings.appearance"], "Settings.Appearance", appearanceNames, ChooseAppearance)),
                Row(s["settings.language"], Choice(languageBox, s["settings.language"], "Settings.Language", languageNames, ChooseLanguage))),
            Note("Settings.LanguageNote", s["settings.language.note"]));
        appearanceBox.SelectedIndex = prefs.Appearance switch { Appearance.Light => 1, Appearance.Dark => 2, _ => 0 };
        languageBox.SelectedIndex = prefs.Language switch { Strings.Chinese => 1, Strings.TraditionalChinese => 2, Strings.English => 3, _ => 0 };

        // 通知
        var alerts = Panel(
            Heading(s["settings.tab.notifications"]),
            Card(Row(s["settings.notifications"], Switch(notifications, s["settings.notifications"], "Settings.Notifications", on => Send(Settings.Notifications, Settings.NotificationArgs(strings.Language, on))))),
            Note("Settings.NotificationsNote", s["settings.notifications.note"]));

        // 隐私
        var privacy = Panel(
            Heading(s["settings.tab.privacy"]),
            Card(
                Row(s["settings.crash_reports"], Switch(crashReports, s["settings.crash_reports"], "Settings.CrashReports", on => Send(Settings.SetCrashReports, Settings.CrashReportArgs(on)))),
                Row(s["settings.integrity"], integrity),
                Row(s["settings.cold_start"], coldStart)),
            Note("Settings.CrashReportsNote", s["settings.crash_reports.note"]));

        // 高级
        // The command-line tool (docs/desktop-cli.md) needs no core: where it is, and the command to copy.
        cliTool = CliTool.Path(AppContext.BaseDirectory);
        cliOnPath = CliTool.OnPath(Environment.GetEnvironmentVariable("PATH"), File.Exists);
        // A long path stays on one line (trimmed, full text in the tooltip): a wrapped value would sit on a lower baseline than its key.
        cliLocation.MaxWidth = 360;
        cliLocation.TextWrapping = TextWrapping.NoWrap;
        cliLocation.TextTrimming = TextTrimming.CharacterEllipsis;
        cliLocation.Text = cliTool;
        ToolTipService.SetToolTip(cliLocation, cliTool);
        // The address and the hairline above it show and hide together: a hairline left over would be a row's worth of padding.
        var metricsAddressRow = new StackPanel();
        metricsAddressRow.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
        metricsAddressRow.Children.Add(Row(s["settings.metrics.address"], metricsAddress));
        var advanced = Panel(
            Heading(s["settings.group.core"]),
            Card(
                Row(s["settings.core_status"], coreStatus),
                Row(s["settings.system_proxy_status"], systemProxy),
                Row(s["settings.validate"], Push(validate, s["settings.validate.run"], s["settings.validate"], "Settings.Validate", ValidateConfiguration)),
                Row(s["settings.restart_core"], Push(restart, s["settings.restart.run"], s["settings.restart_core"], "Settings.RestartCore", RestartCore))),
            validateResult,
            restartDone,
            Heading(s["settings.group.metrics"]),
            new Border
            {
                Style = (Style)Root.Resources["SettingsCard"],
                Child = MetricsCard(Row(s["settings.metrics"], Switch(metrics, s["settings.metrics"], "Settings.Metrics", on => Send(Settings.SetMetrics, Settings.MetricsArgs(on)))), metricsAddressRow),
            },
            Note("Settings.MetricsNote", s["settings.metrics.note"]),
            Heading(s["settings.cli_group"]),
            Card(
                Row(s["settings.cli_location"], cliLocation),
                Row(s["settings.cli_copy"], Push(cliCopy, s["settings.cli_copy"], s["settings.cli_copy"], "Settings.CliCopy", CopyCliCommand, coreNeeded: false))),
            Note("Settings.CliNote", s[CliTool.NoteWording(cliOnPath)]),
            Heading(s["settings.group.agent"]),
            Card(Row(s["settings.agent_access"], Switch(agentRead, s["settings.agent_access"], "Settings.AgentAccess", on => Send(Settings.SetAgentAccess, AgentAccess.Args(on, agent.Content))))),
            Note("Settings.AgentNote", s["settings.agent_access.note"]),
            Heading(s["settings.group.agent_setup"]),
            Card(
                Row(s["settings.agent_act"], Switch(agentAct, s["settings.agent_act"], "Settings.AgentAct", on => Send(Settings.SetAgentAccess, AgentAccess.Args(agent.Read, agent.Content, on)))),
                Row(s["settings.agent_content"], AgentContentChoice()),
                Row(s["settings.agent_config"], AgentCopyButton()),
                AgentConfigurationRow()),
            Note("Settings.AgentActNote", s["settings.agent_act.note"]),
            Heading(s["settings.agent_log"]),
            AgentLogCard(),
            Note("Settings.AgentLogNote", s["settings.agent_log.note"]));

        var panels = new (string Id, UIElement Panel)[]
        {
            (SettingsTabs.General, general),
            (SettingsTabs.Network, network),
            (SettingsTabs.Appearance, appearance),
            (SettingsTabs.Notifications, alerts),
            (SettingsTabs.Privacy, privacy),
            (SettingsTabs.Advanced, advanced),
        };
        foreach (var (id, panel) in panels)
        {
            var name = s[SettingsTabs.Wording(id)];
            var mark = new Border { Style = (Style)Root.Resources["SettingsTabSelected"], Visibility = Visibility.Collapsed };
            var content = new StackPanel { Spacing = 2, Margin = new Thickness(12, 6, 12, 6), HorizontalAlignment = HorizontalAlignment.Center };
            content.Children.Add(new FontIcon { Glyph = SettingsTabs.Glyph(id), FontSize = (double)Application.Current.Resources["BrandTypeTitleSize"], HorizontalAlignment = HorizontalAlignment.Center });
            content.Children.Add(new TextBlock { Text = name, Style = (Style)Application.Current.Resources["OpticalCaptionTextStyle"], HorizontalAlignment = HorizontalAlignment.Center });
            var button = new Button
            {
                Content = content,
                Style = (Style)Root.Resources["SettingsTabButton"],
            };
            Name(button, name, "Settings.Tab." + id);
            var chosen = id;
            button.Click += (_, _) => Select(chosen);
            var cell = new Grid();
            cell.Children.Add(mark);
            cell.Children.Add(button);
            Tabs.Children.Add(cell);
            panel.Visibility = Visibility.Collapsed;
            Panels.Children.Add(panel);
            tabs[id] = (button, mark, panel);
        }
        return metricsAddressRow;
    }

    private ComboBox AgentContentChoice()
    {
        var names = AgentAccess.Levels.Select(level => strings[Settings.AgentContentWording(level)]);
        Choice(agentContent, strings["settings.agent_content"], "Settings.AgentContent", names, at =>
            Send(Settings.SetAgentAccess, AgentAccess.Args(agent.Read, AgentAccess.Levels[at])));
        // Needs the core, and a read switch that is on: Show and Apply decide.
        agentContent.IsEnabled = false;
        return agentContent;
    }

    /// <summary>The button that copies the configuration. It works without the core: the text is made from the window's own path.</summary>
    private Button AgentCopyButton()
    {
        Push(agentCopy, strings["settings.agent_config.copy"], strings["settings.agent_config"], "Settings.AgentConfigCopy", CopyAgentConfiguration);
        needsCore.Remove(agentCopy);
        return agentCopy;
    }

    /// <summary>The configuration text, in a row of its own under the button's row.</summary>
    private UIElement AgentConfigurationRow()
    {
        agentConfiguration.Text = Settings.AgentConfiguration(AgentToolPath());
        agentConfiguration.IsTextSelectionEnabled = true;
        agentConfiguration.FontFamily = (FontFamily)Application.Current.Resources["BrandMonoFontFamily"];
        agentConfiguration.Margin = new Thickness(0);
        var holder = new Grid { Padding = new Thickness(16, 10, 16, 10) };
        UiGeometry.SetRole(holder, "row");
        holder.Children.Add(agentConfiguration);
        return holder;
    }

    /// <summary>The program that serves AI tools, beside the window's own program (the installer puts them in one folder).</summary>
    private static string AgentToolPath() => System.IO.Path.Combine(AppContext.BaseDirectory, "anixops-mcp.exe");

    private Border AgentLogCard()
    {
        Push(agentClear, strings["settings.agent_log.clear"], strings["settings.agent_log.clear"], "Settings.AgentLogClear", () => Send(Settings.ClearAgentAccessLog, Empty));
        agentClear.HorizontalAlignment = HorizontalAlignment.Left;
        var clearRow = new Grid { Padding = new Thickness(16, 12, 16, 12) };
        UiGeometry.SetRole(clearRow, "row");
        clearRow.Children.Add(agentClear);
        var column = new StackPanel();
        column.Children.Add(new ListRegion(strings["settings.agent_log"], "Settings.AgentLog", agentLogRows));
        column.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
        column.Children.Add(clearRow);
        DrawAgentLog([]);
        return new Border { Style = (Style)Root.Resources["SettingsCard"], Child = column };
    }

    private DispatcherTimer? copiedTimer;

    private void CopyAgentConfiguration()
    {
        try
        {
            var package = new Windows.ApplicationModel.DataTransfer.DataPackage();
            package.SetText(agentConfiguration.Text);
            Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(package);
            // Kept after this window is gone.
            Windows.ApplicationModel.DataTransfer.Clipboard.Flush();
        }
        catch (Exception problem) when (problem is COMException or UnauthorizedAccessException)
        {
            // Another program holds the clipboard; the text is selectable and can be copied by hand.
            return;
        }
        agentCopy.Content = strings["settings.agent_config.copied"];
        copiedTimer?.Stop();
        copiedTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(1500) };
        copiedTimer.Tick += (_, _) =>
        {
            copiedTimer?.Stop();
            agentCopy.Content = strings["settings.agent_config.copy"];
        };
        copiedTimer.Start();
    }

    /// <summary>The list of the AI tools' requests, newest first. Drawn again only when it changed.</summary>
    private void DrawAgentLog(IReadOnlyList<AgentLogEntry> entries)
    {
        if (agentLogDrawn && entries.SequenceEqual(shownLog))
        {
            return;
        }
        agentLogDrawn = true;
        shownLog = entries;
        agentLogRows.Children.Clear();
        if (entries.Count == 0)
        {
            var empty = new Grid { Padding = new Thickness(16, 12, 16, 12) };
            UiGeometry.SetRole(empty, "row");
            empty.Children.Add(new TextBlock
            {
                Text = strings["settings.agent_log.empty"],
                Style = (Style)Application.Current.Resources["SecondaryBodyTextStyle"],
            });
            agentLogRows.Children.Add(empty);
        }
        var first = true;
        foreach (var entry in entries)
        {
            var row = new Grid { Padding = new Thickness(16, 10, 16, 10), MinHeight = RowHeight, ColumnSpacing = 16 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            UiGeometry.SetRole(row, "row");
            var time = new TextBlock
            {
                Text = Settings.AgentLogTime(entry.AtMs),
                VerticalAlignment = VerticalAlignment.Center,
                Style = (Style)Application.Current.Resources["SecondaryBodyTextStyle"],
            };
            var call = new TextBlock
            {
                Text = entry.Call,
                VerticalAlignment = VerticalAlignment.Center,
                FontFamily = (FontFamily)Application.Current.Resources["BrandMonoFontFamily"],
                Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
                TextTrimming = TextTrimming.CharacterEllipsis,
            };
            var outcome = new TextBlock
            {
                Text = strings[Settings.AgentOutcomeWording(entry.Outcome)],
                VerticalAlignment = VerticalAlignment.Center,
                Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
            };
            Grid.SetColumn(call, 1);
            Grid.SetColumn(outcome, 2);
            row.Children.Add(time);
            row.Children.Add(call);
            row.Children.Add(outcome);
            if (!first)
            {
                agentLogRows.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
            }
            first = false;
            agentLogRows.Children.Add(row);
        }
    }

    /// <summary>The content level and the action switch are offered while reading is on, and while there is a core to tell.</summary>
    private void UpdateAgentControls()
    {
        var offered = Connected && agent.Read;
        agentContent.IsEnabled = offered;
        agentAct.IsEnabled = offered;
    }

    private StackPanel MetricsCard(UIElement switchRow, UIElement addressRow)
    {
        var column = new StackPanel();
        column.Children.Add(switchRow);
        column.Children.Add(addressRow);
        return column;
    }

    private void Select(string id)
    {
        foreach (var (tab, (_, mark, panel)) in tabs)
        {
            var open = tab == id;
            mark.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
            panel.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
        }
        Title = strings[SettingsTabs.Wording(id)];
    }

    // ---- the window's own settings

    private void ChooseAppearance(int at)
    {
        var appearance = at switch { 1 => Appearance.Light, 2 => Appearance.Dark, _ => Appearance.System };
        if (appearance == prefs.Appearance)
        {
            return;
        }
        prefs = prefs with { Appearance = appearance };
        Save();
    }

    private void ChooseLanguage(int at)
    {
        string? language = at switch { 1 => Strings.Chinese, 2 => Strings.TraditionalChinese, 3 => Strings.English, _ => null };
        if (language == prefs.Language)
        {
            return;
        }
        prefs = prefs with { Language = language };
        Save();
    }

    private void Save()
    {
        try
        {
            prefs.Save(UiPrefs.DefaultPath());
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            Say(strings.Format("settings.failed", error.Message));
        }
        prefsChanged(prefs);
    }

    // ---- the core

    private bool Connected => core.Status.State == LinkState.Connected;

    private void OnCoreChanged(LinkStatus status) => DispatcherQueue.TryEnqueue(() =>
    {
        if (!closed)
        {
            Show();
            _ = RefreshAsync();
        }
    });

    /// <summary>Says that the core is not there, and turns off what needs it; or takes that back.</summary>
    private void Show()
    {
        var connected = Connected;
        foreach (var control in needsCore)
        {
            control.IsEnabled = connected;
        }
        GatewayCoreChanged(connected);
        UpdateAgentControls();
        ruleRows.IsHitTestVisible = connected;
        if (addRule is not null)
        {
            addRule.IsEnabled = connected;
        }
        if (!connected)
        {
            unreachableShown = true;
            Say(strings["settings.unreachable"]);
        }
        else if (unreachableShown)
        {
            unreachableShown = false;
            Say(null);
        }
    }

    private void Say(string? words)
    {
        Notice.Text = words ?? "";
        Notice.Visibility = string.IsNullOrEmpty(words) ? Visibility.Collapsed : Visibility.Visible;
    }

    private async Task RefreshAsync()
    {
        if (asking || closed || !Connected)
        {
            return;
        }
        asking = true;
        var mine = ++epoch;
        try
        {
            var basics = SettingsBasics.Read(await core.AskAsync(Settings.Snapshot, null, AskPatience));
            var health = SettingsHealth.Read(await core.AskAsync(Settings.Health, null, AskPatience));
            var alerts = await core.AskAsync(Settings.Notifications, Settings.NotificationAsk(strings.Language), AskPatience);
            var wifi = OnDemandRules.Read(await core.AskAsync(Settings.OnDemand, Empty, AskPatience));
            var access = AgentAccess.From(await core.AskAsync(Settings.AgentAccessRead, Empty, AskPatience));
            var log = AgentLogEntry.ReadAll(await core.AskAsync(Settings.AgentAccessLog, Empty, AskPatience), AgentLogRows);
            // A core without the gateway (or one that refuses) leaves the group off, not the window unreachable.
            var gateway = await AskGatewayAsync();
            // An answer that a change has overtaken says what was, not what is.
            if (mine == epoch && !closed)
            {
                Apply(basics, health, Settings.NotificationsOn(alerts), wifi, gateway, access, log);
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // The link says so itself when the core is gone; a slow answer is asked for again.
        }
        finally
        {
            asking = false;
        }
    }

    private static void Put(ToggleSwitch toggle, bool on)
    {
        if (toggle.IsOn != on)
        {
            toggle.IsOn = on;
        }
    }

    private static void Put(ComboBox box, int at)
    {
        if (box.SelectedIndex != at)
        {
            box.SelectedIndex = at;
        }
    }

    private static void Put(TextBlock text, string value)
    {
        if (text.Text != value)
        {
            text.Text = value;
        }
    }

    private void Apply(SettingsBasics basics, SettingsHealth health, bool alerts, OnDemandRules wifi, SettingsGateway gateway, AgentAccess access, IReadOnlyList<AgentLogEntry> log)
    {
        drawing = true;
        try
        {
            Put(startAfterLogin, basics.StartAfterLogin);
            Put(autoConnect, basics.AutoConnect);
            Put(tun, basics.Tun);
            Put(autoUpdate, basics.AutoUpdateSubscriptions);
            Put(autoRecover, basics.AutoRecover);
            Put(autoFastest, basics.AutoFastest);
            Put(modeBox, AppPrefs.Modes.ToList().IndexOf(appMode));
            Put(blockQuic, basics.BlockQuic);
            Put(version, typeof(App).Assembly.GetName().Version?.ToString(3) ?? "0.0.0");
            Put(coreStatus, Settings.CoreState(strings, basics.CoreLabel));
            Put(systemProxy, Settings.ProxyState(strings, basics.ProxyLabel));
            Put(notifications, alerts);
            Put(crashReports, health.CrashReports);
            Put(metrics, health.MetricsEnabled);
            agent = access;
            Put(agentRead, access.Read);
            Put(agentAct, access.Act);
            Put(agentContent, AgentAccess.Levels.ToList().IndexOf(access.Content));
            UpdateAgentControls();
            agentClear.IsEnabled = Connected;
            DrawAgentLog(log);
            Put(integrity, Settings.IntegrityState(strings, health.Integrity));
            Put(coldStart, Settings.ColdStart(strings, health.ColdStartMs));
            var address = health.MetricsError is { } problem ? problem : health.MetricsAddress;
            ((FrameworkElement)metricsRow).Visibility = metrics.IsOn && address is not null ? Visibility.Visible : Visibility.Collapsed;
            Put(metricsAddress, address ?? "");
            rules = wifi;
            Put(onDemandEnabled, wifi.Enabled);
            Put(otherWifi, Settings.Actions.ToList().IndexOf(wifi.OtherWifi));
            Put(other, Settings.Actions.ToList().IndexOf(wifi.Other));
            ApplyGateway(gateway);
            DrawRules();
        }
        finally
        {
            drawing = false;
        }
    }

    private List<WifiRule> shownRules = [];
    private bool rulesDrawn;

    /// <summary>The list of Wi-Fi rules, the last row the button that adds one. Drawn again only when the rules changed.</summary>
    private void DrawRules()
    {
        var now = rules.Rules.ToList();
        if (rulesDrawn && now.SequenceEqual(shownRules))
        {
            return;
        }
        rulesDrawn = true;
        shownRules = now;
        ruleRows.Children.Clear();
        var actions = Settings.Actions.Select(action => strings[Settings.ActionWording(action)]).ToArray();
        if (now.Count == 0)
        {
            var empty = new Grid { Padding = new Thickness(16, 12, 16, 12) };
            UiGeometry.SetRole(empty, "row");
            empty.Children.Add(new TextBlock
            {
                Text = strings["settings.on_demand.empty"],
                Style = (Style)Application.Current.Resources["SecondaryBodyTextStyle"],
            });
            AddRule(empty);
        }
        var index = 0;
        foreach (var rule in now)
        {
            index++;
            var box = new ComboBox { MinWidth = 140, VerticalAlignment = VerticalAlignment.Center };
            foreach (var item in actions)
            {
                box.Items.Add(item);
            }
            box.SelectedIndex = Settings.Actions.ToList().IndexOf(rule.Action);
            Name(box, rule.Ssid, "Settings.OnDemand.Rule." + index);
            var ssid = rule.Ssid;
            box.SelectionChanged += (_, _) =>
            {
                if (!drawing && !closed && box.SelectedIndex >= 0 && Settings.Actions[box.SelectedIndex] != rule.Action)
                {
                    Send(Settings.OnDemand, rules.Update(new OnDemandEdit.Set(ssid, Settings.Actions[box.SelectedIndex])));
                }
            };
            var remove = new Button
            {
                Content = new FontIcon { Glyph = "\uE74D", FontSize = (double)Application.Current.Resources["BrandTypeBodySize"] },
                VerticalAlignment = VerticalAlignment.Center,
            };
            var removeName = strings.Format("settings.on_demand.remove", rule.Ssid);
            Name(remove, removeName, "Settings.OnDemand.Remove." + index);
            ToolTipService.SetToolTip(remove, removeName);
            remove.Click += (_, _) => Send(Settings.OnDemand, rules.Update(new OnDemandEdit.Remove(ssid)));
            var end = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
            end.Children.Add(box);
            end.Children.Add(remove);
            AddRule(Row(rule.Ssid, end));
        }
        var add = new Button { Content = strings["settings.on_demand_add"], VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Left };
        Name(add, strings["settings.on_demand_add"], "Settings.OnDemandAdd");
        add.Click += async (_, _) => await AskForRule();
        add.IsEnabled = Connected;
        addRule = add;
        var addRow = new Grid { Padding = new Thickness(16, 12, 16, 12) };
        UiGeometry.SetRole(addRow, "row");
        addRow.Children.Add(add);
        AddRule(addRow);
    }

    // One item of the list; a hairline above it unless it is the first.
    private void AddRule(UIElement row)
    {
        var item = new StackPanel();
        if (ruleRows.Children.Count > 0)
        {
            item.Children.Add(new Border { Style = (Style)Root.Resources["SettingsHairline"] });
        }
        item.Children.Add(row);
        ruleRows.Children.Add(item);
    }

    private async Task AskForRule()
    {
        var name = new TextBox { PlaceholderText = strings["settings.on_demand.name"] };
        Name(name, strings["settings.on_demand.name"], "Settings.OnDemand.NewName");
        var action = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch, SelectedIndex = 0 };
        foreach (var item in Settings.Actions.Select(a => strings[Settings.ActionWording(a)]))
        {
            action.Items.Add(item);
        }
        Name(action, strings["settings.on_demand"], "Settings.OnDemand.NewAction");
        var form = new StackPanel { Spacing = 12, Width = 320 };
        form.Children.Add(name);
        form.Children.Add(action);
        var dialog = new ContentDialog
        {
            Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"],
            Title = strings["settings.on_demand_add"],
            Content = form,
            PrimaryButtonText = strings["settings.on_demand_add"],
            CloseButtonText = strings["action.cancel"],
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = Root.XamlRoot,
            RequestedTheme = Root.ActualTheme,
            Language = UiLanguage.Tag(strings.Language),
        };
        Pages.DialogLife.Tidy(dialog);
        AutomationProperties.SetAutomationId(dialog, "Settings.OnDemand.Dialog");
        if (await dialog.ShowAsync() != ContentDialogResult.Primary || !Settings.SsidValid(name.Text))
        {
            return;
        }
        var chosen = Settings.Actions[Math.Max(action.SelectedIndex, 0)];
        Send(Settings.OnDemand, rules.Update(new OnDemandEdit.Add(name.Text, chosen)));
    }

    private void SavePreferences() =>
        Send(Settings.SavePreferences, Settings.PreferenceArgs(startAfterLogin.IsOn, autoConnect.IsOn, autoUpdate.IsOn, autoRecover.IsOn, autoFastest.IsOn));

    /// <summary>Sends a change to the core; the window then shows what the core holds, whether it took the change or not.</summary>
    private async void Send(string command, JsonElement args) => await ChangeAsync(command, args, PressPatience, null);

    private async Task<JsonElement?> ChangeAsync(string command, JsonElement args, TimeSpan patience, Action<JsonElement>? answered)
    {
        if (closed || !Connected)
        {
            return null;
        }
        // What was asked before this change says what was.
        epoch++;
        Say(null);
        JsonElement? answer = null;
        try
        {
            var result = await core.AskAsync(command, args, patience);
            answer = result;
            answered?.Invoke(result);
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            if (!closed)
            {
                Say(strings.Format("settings.failed", SettingsGateway.FailureText(strings, error.Message)));
            }
        }
        // The core's state as it is after this, whether it took the change or not.
        asking = false;
        await RefreshAsync();
        return answer;
    }

    /// <summary>Asks the core for the newest version and shows what it says.</summary>
    private async void CheckForUpdate()
    {
        if (updateState.Kind == UpdateKind.Checking || closed || !Connected)
        {
            return;
        }
        ShowUpdate(new UpdateState(UpdateKind.Checking));
        UpdateState result;
        try
        {
            result = UpdateCheck.Read(await core.AskAsync(UpdateCheck.Command, Empty, UpdatePatience));
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            result = new UpdateState(UpdateKind.Failed, Error: error is RefusedException ? error.Message : "update.unreachable");
        }
        if (!closed)
        {
            ShowUpdate(result);
        }
    }

    /// <summary>Puts a state of the check on the update group: the line that says it, and the rows that belong to it.</summary>
    private void ShowUpdate(UpdateState state)
    {
        updateState = state;
        var words = UpdateCheck.Words(strings, state);
        Put(updateStatus, words);
        updateStatusRow.Visibility = words.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
        var available = state.Kind == UpdateKind.Available;
        updateOpenRow.Visibility = available ? Visibility.Visible : Visibility.Collapsed;
        updateUnsigned.Visibility = available ? Visibility.Visible : Visibility.Collapsed;
        updateOpen.NavigateUri = available && UpdateCheck.AllowedPage(state.Page) ? new Uri(state.Page) : null;
        updateCheck.IsEnabled = state.Kind != UpdateKind.Checking && Connected;
    }

    private async void RestoreNetwork()
    {
        restoreDone.Text = "";
        await ChangeAsync(Settings.Restore, Empty, PressPatience, _ => restoreDone.Text = strings["settings.restore.done"]);
        restoreDone.Visibility = string.IsNullOrEmpty(restoreDone.Text) ? Visibility.Collapsed : Visibility.Visible;
    }

    private void CopyCliCommand()
    {
        try
        {
            var package = new DataPackage();
            package.SetText(CliTool.Command(cliTool, cliOnPath));
            Clipboard.SetContent(package);
            // Kept after this window is gone.
            Clipboard.Flush();
        }
        catch (Exception problem) when (problem is COMException or UnauthorizedAccessException)
        {
            // Another program holds the clipboard: nothing was copied, and the button does not say it was.
            return;
        }
        // The button says so in its own place and goes back after a moment (no toast); its name for assistive
        // technology says it too, so that it is read from the one button and not looked for among its parts.
        cliCopy.Content = strings["settings.cli_copied"];
        AutomationProperties.SetName(cliCopy, strings["settings.cli_copied"]);
        _ = RestoreCopyLabel();
    }

    private async Task RestoreCopyLabel()
    {
        await Task.Delay(TimeSpan.FromMilliseconds(1500));
        if (!closed)
        {
            cliCopy.Content = strings["settings.cli_copy"];
            AutomationProperties.SetName(cliCopy, strings["settings.cli_copy"]);
        }
    }

    private async void ValidateConfiguration()
    {
        validateResult.Text = "";
        await ChangeAsync(Settings.Validate, Empty, PressPatience, result => validateResult.Text = Settings.ValidateResult(strings, result));
        validateResult.Visibility = string.IsNullOrEmpty(validateResult.Text) ? Visibility.Collapsed : Visibility.Visible;
    }

    private async void RestartCore()
    {
        restartDone.Text = "";
        await ChangeAsync(Settings.Restart, Empty, PressPatience, _ => restartDone.Text = strings["settings.restart.done"]);
        restartDone.Visibility = string.IsNullOrEmpty(restartDone.Text) ? Visibility.Collapsed : Visibility.Visible;
    }

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);
}
