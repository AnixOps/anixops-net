using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Microsoft.UI.Xaml.Shapes;
using Windows.ApplicationModel.DataTransfer;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// One line of the log list. A class, not the bare string: a log repeats its lines, and a list that tracks a selection
/// by item equality must never see two items that are the same.
/// </summary>
public sealed class LogRow(string text)
{
    public string Text { get; } = text;
}

/// <summary>One saved capture session in the list.</summary>
public sealed class SessionLine
{
    public SessionLine(SavedSession session, Strings strings)
    {
        Id = session.Id;
        Title = session.Name is { Length: > 0 } name ? name : strings.Format("activity.session.unnamed", J.Stamp(session.SavedAtMs));
        Details = session.Unreadable
            ? strings["activity.sessions.unreadable"]
            : strings.Format("activity.sessions.item", session.Requests?.ToString(CultureInfo.InvariantCulture) ?? "0", Measures.Size(session.Size));
        CanOpen = !session.Unreadable;
        OpenText = strings["activity.session.load"];
        DeleteText = strings["activity.session.delete"];
        OpenSays = $"{OpenText} {Title}";
        DeleteSays = $"{DeleteText} {Title}";
    }

    public string Id { get; }
    public string Title { get; }
    public string Details { get; }
    public bool CanOpen { get; }
    public string OpenText { get; }
    public string DeleteText { get; }
    public string OpenSays { get; }
    public string DeleteSays { get; }
}

/// <summary>
/// The activity page: the state of the session, the packet capture with its saved sessions, the diagnostic report, the traffic
/// statistics and the app's log. Everything is asked of the core once a second (the statistics and the log every third second).
/// </summary>
public sealed partial class ActivityPage : Page
{
    /// <summary>What the page shows.</summary>
    public sealed record Model(Strings Strings, CoreLink? Core);

    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(10);

    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    private Strings? strings;
    private CoreLink? core;
    private CaptureStatus? capture;
    private bool settingSwitch;
    private bool refreshing;
    private bool refreshAgain;
    private LinkState? seenState;
    private int ticks;
    private string period = "today";
    private IReadOnlyList<LogLine> logs = [];
    private string logModulesKey = "";
    private bool settingFilters;
    private string? lastLogText;

    public ActivityPage()
    {
        InitializeComponent();
        // The lists choose nothing, yet a screen reader and the keyboard reach each of them as a list.
        ReadOnlyList.Keep(Sessions);
        ReadOnlyList.Keep(LogList);
        timer.Tick += (_, _) => _ = RefreshAsync();
        pathTimer.Tick += (_, _) => _ = AskPathAsync();
        Unloaded += (_, _) =>
        {
            timer.Stop();
            LeavePath();
            if (core is not null)
            {
                core.Changed -= OnLinkChanged;
            }
        };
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
        Words(strings);
        DrawSession(null);
        DrawCapture();
        DrawPath();
        if (core is not null)
        {
            seenState = core.Status.State;
            core.Changed -= OnLinkChanged;
            core.Changed += OnLinkChanged;
            timer.Start();
            _ = RefreshAsync();
        }
    }

    // The engine's capture status is learned as soon as the connection changes, not at the next tick.
    // Only a change of the connection state asks again; the poll's own ticks and answers never do, so a slow
    // refresh is not followed by another one at once (that starved the UI thread and UI Automation timed out).
    private void OnLinkChanged(LinkStatus status) =>
        DispatcherQueue.TryEnqueue(() =>
        {
            if (status.State != LinkState.Connected)
            {
                FollowPath(false);
            }
            if (seenState == status.State)
            {
                return;
            }
            seenState = status.State;
            _ = RefreshAsync(askAgainWhenBusy: true);
        });

    /// <summary>A time the core wrote as <c>2026-12-07 20:36 UTC</c>, on the local clock as <c>2026-12-08 04:36</c>; anything else as it is.</summary>
    private static string LocalFromCore(string written)
    {
        var text = written.Trim();
        if (text.EndsWith("UTC", StringComparison.Ordinal) &&
            DateTime.TryParseExact(text[..^3].TrimEnd(), "yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal | DateTimeStyles.AdjustToUniversal, out var utc))
        {
            return TimeZoneInfo.ConvertTimeFromUtc(utc, TimeZoneInfo.Local).ToString("yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture);
        }
        return written;
    }

    private void Words(Strings words)
    {
        Heading.Text = words["nav.activity"];
        SessionHeading.Text = words["activity.session"];
        StateLabel.Text = words["activity.session.state"];
        LastErrorLabel.Text = words["activity.last_error"];
        ConfigLabel.Text = words["activity.config_check"];
        ConfigButton.Content = words["activity.config_check.run"];
        AutomationProperties.SetName(ConfigButton, words["activity.config_check.run"] + " " + words["activity.config_check"]);
        SubscriptionLabel.Text = words["activity.subscription"];
        DiagnosticsButton.Content = words["activity.diagnostics"];
        PathHeading.Text = words["path.title"];
        AutomationProperties.SetName(PathView, words["path.title"]);
        CaptureHeading.Text = words["activity.capture_section"];
        CaptureLabel.Text = words["activity.capture"];
        AutomationProperties.SetName(CaptureSwitch, words["activity.capture"]);
        CaptureActionsLabel.Text = words["activity.export"];
        CaptureLimitLabel.Text = words["activity.capture.limit"];
        AutomationProperties.SetName(CaptureLimitBox, words["activity.capture.limit"]);
        ClearButton.Content = words["activity.capture_clear"];
        ExportButton.Content = words["activity.export"];
        foreach (var (format, key) in new[] { ("pcapng", "activity.export.pcapng"), ("har", "activity.export.har"), ("zip", "activity.export.zip") })
        {
            var item = new MenuFlyoutItem { Text = words[key], Tag = format };
            item.Click += OnExport;
            ExportMenu.Items.Add(item);
        }
        SessionsHeading.Text = words["activity.sessions"];
        SaveSessionButton.Content = words["activity.session_save"];
        AutomationProperties.SetName(Sessions, words["activity.sessions"]);
        SessionsEmpty.Text = words["activity.sessions.empty"];
        TrafficHeading.Text = words["activity.traffic_stats"];
        AutomationProperties.SetName(TrafficView, words["activity.traffic_stats"]);
        AutomationProperties.SetName(Period, words["activity.traffic.period"]);
        TodayItem.Text = words["activity.traffic.today"];
        WeekItem.Text = words["activity.traffic.week"];
        DownloadLabel.Text = words["activity.traffic.download"];
        UploadLabel.Text = words["activity.traffic.upload"];
        AutomationProperties.SetName(Bars, words["activity.traffic.chart"]);
        AutomationProperties.SetName(HostList, words["activity.traffic.hosts"]);
        HostsHeading.Text = words["activity.traffic.hosts"];
        LogsHeading.Text = words["activity.logs"];
        AutomationProperties.SetName(LogList, words["activity.logs"]);
        AutomationProperties.SetName(LevelBox, words["activity.log_level"]);
        AutomationProperties.SetName(ModuleBox, words["activity.log_module"]);
        AutomationProperties.SetName(LogSearch, words["activity.log_search"]);
        LogSearch.PlaceholderText = words["activity.log_search"];
        Label(CopyLogsButton, words["activity.logs_copy"]);
        Label(ClearLogsButton, words["activity.logs_clear"]);
        LogsEmpty.Text = words["activity.logs.empty"];
        settingFilters = true;
        foreach (var (id, key) in new[] { ("all", "activity.log_level.all"), ("warn", "activity.log_level.warn"), ("error", "activity.log_level.error") })
        {
            LevelBox.Items.Add(new ComboBoxItem { Content = words[key], Tag = id });
        }
        LevelBox.SelectedIndex = 0;
        ModuleBox.Items.Add(new ComboBoxItem { Content = words["activity.log_module.all"], Tag = "" });
        ModuleBox.SelectedIndex = 0;
        settingFilters = false;
        TrafficEmpty.Text = words["activity.traffic.empty"];
        DownloadValue.Text = Overview.Size(0);
        UploadValue.Text = Overview.Size(0);
        CopyLogsButton.IsEnabled = false;
    }

    private static void Label(FrameworkElement element, string text)
    {
        AutomationProperties.SetName(element, text);
        ToolTipService.SetToolTip(element, text);
    }

    private Task<JsonElement> AskAsync(string command, JsonElement? args = null) =>
        core is null
            ? Task.FromException<JsonElement>(new ChannelClosedException("the core service is not connected"))
            : core.AskAsync(command, args, Patience);

    private static bool Gone(Exception error) =>
        error is IOException or TimeoutException or OperationCanceledException or ObjectDisposedException or RefusedException;

    private void Say(string message, InfoBarSeverity severity = InfoBarSeverity.Informational)
    {
        Notice.Severity = severity;
        Notice.Message = message;
        Notice.IsOpen = true;
    }

    private void Fail(Exception error)
    {
        if (strings is not null)
        {
            Say(strings.Format("activity.failed", error.Message), InfoBarSeverity.Error);
        }
    }

    // ---- the poll

    private async Task RefreshAsync(bool askAgainWhenBusy = false)
    {
        if (core is null || strings is null)
        {
            return;
        }
        if (refreshing)
        {
            // What is being asked may have been asked before the change: ask again when it is done.
            refreshAgain |= askAgainWhenBusy;
            return;
        }
        refreshing = true;
        try
        {
            var snapshot = await AskAsync("runtime_snapshot");
            DrawSession(snapshot);
            try
            {
                capture = CaptureStatus.Read(await AskAsync(CaptureCommands.Control, CaptureCommands.Request("capture")));
            }
            catch (Exception error) when (error is RefusedException)
            {
                // Capture belongs to the running engine: with none, the core refuses and the switch waits for a connection.
                capture = null;
            }
            DrawCapture();
            try
            {
                DrawCaptureLimit(CaptureLimit.Read(await AskAsync(CaptureLimit.Command)));
            }
            catch (Exception error) when (error is RefusedException)
            {
                CaptureLimitBox.IsEnabled = false;
            }
            if (ticks++ % 3 == 0)
            {
                await ListSessionsAsync();
                await ShowTrafficAsync();
                await ShowLogsAsync();
            }
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            // The core says so itself when it is gone; a slow answer is asked for at the next tick.
        }
        finally
        {
            refreshing = false;
            if (refreshAgain)
            {
                refreshAgain = false;
                _ = DispatcherQueue.TryEnqueue(() => _ = RefreshAsync());
            }
        }
    }

    private void DrawSession(JsonElement? snapshot)
    {
        if (strings is null)
        {
            return;
        }
        FollowPath(snapshot is { } said && J.Text(said, "connection") == "Connected");
        if (snapshot is not { } shot)
        {
            StateText.Text = "—";
            LastErrorText.Text = strings["activity.last_error.none"];
            SubscriptionText.Text = strings["activity.subscription.never"];
            ConfigText.Text = strings["activity.config_check.idle"];
            ConfigButton.IsEnabled = false;
            DiagnosticsButton.IsEnabled = false;
            return;
        }
        StateText.Text = J.Text(shot, "connection") switch
        {
            "Connected" => strings["overview.state.connected"],
            "Core error" => strings["overview.state.core_error"],
            "Connection failed" => strings["overview.state.failed"],
            _ => strings["overview.state.disconnected"],
        };
        var error = J.Text(shot, "lastError");
        if (error.Length == 0)
        {
            error = J.Text(shot, "configurationError");
        }
        LastErrorText.Text = error.Length > 0 ? error : strings["activity.last_error.none"];
        var failure = J.Text(shot, "subscriptionError");
        var updated = J.Text(shot, "subscriptionLastUpdated");
        SubscriptionText.Text = failure.Length > 0
            ? strings.Format("activity.subscription.error", failure)
            : updated.Length > 0 ? strings.Format("subscriptions.updated", LocalFromCore(updated)) : strings["activity.subscription.never"];
        if (ConfigText.Text.Length == 0)
        {
            ConfigText.Text = strings["activity.config_check.idle"];
        }
        ConfigButton.IsEnabled = !checking;
        DiagnosticsButton.IsEnabled = !diagnosing;
    }

    private void DrawCapture()
    {
        if (strings is null)
        {
            return;
        }
        var controls = CaptureControls.For(capture);
        if (capture is not null)
        {
            settingSwitch = true;
            if (CaptureSwitch.IsOn != capture.Enabled)
            {
                CaptureSwitch.IsOn = capture.Enabled;
            }
            settingSwitch = false;
        }
        CaptureSwitch.IsEnabled = controls.SwitchEnabled;
        CaptureState.Text = capture is null
            ? strings[CaptureControls.IdleKey]
            : capture.Enabled
                ? strings.Format("activity.capture.state", Measures.Size(capture.Used), Measures.Size(capture.Budget), capture.Connections)
                : strings["activity.capture.off"];
        ClearButton.IsEnabled = controls.ClearEnabled;
        ExportButton.IsEnabled = controls.ExportEnabled;
        SaveSessionButton.IsEnabled = controls.SaveEnabled;
    }

    // ---- the session

    private bool checking;
    private bool diagnosing;

    private async void OnCheckConfig(object sender, RoutedEventArgs e)
    {
        if (strings is null || checking)
        {
            return;
        }
        checking = true;
        ConfigButton.IsEnabled = false;
        try
        {
            var answer = await AskAsync("validate_configuration");
            var parameters = J.Member(answer, "params") ?? default;
            ConfigText.Text = strings.Format("activity.config_check.ok", J.Text(parameters, "supported", "0"), J.Text(parameters, "total", "0"));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            ConfigText.Text = strings.Format("activity.config_check.failed", error.Message);
        }
        finally
        {
            checking = false;
            ConfigButton.IsEnabled = true;
        }
    }

    private async void OnDiagnostics(object sender, RoutedEventArgs e)
    {
        if (strings is null || diagnosing)
        {
            return;
        }
        diagnosing = true;
        DiagnosticsButton.IsEnabled = false;
        DiagnosticsText.Visibility = Visibility.Visible;
        try
        {
            var answer = await AskAsync("create_diagnostics");
            DiagnosticsText.Text = strings.Format("activity.diagnostics.saved", J.Text(answer, "location", J.Text(answer, "message")));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            DiagnosticsText.Text = strings.Format("activity.diagnostics.failed", error.Message);
        }
        finally
        {
            diagnosing = false;
            DiagnosticsButton.IsEnabled = true;
        }
    }

    // ---- the capture

    private bool settingLimit;

    // The choice is the core's to keep: it needs no running engine. Only a change is written.
    private void DrawCaptureLimit(CaptureLimit limit)
    {
        settingLimit = true;
        if (CaptureLimitBox.Items.Count != limit.Options.Count)
        {
            CaptureLimitBox.Items.Clear();
            foreach (var bytes in limit.Options)
            {
                CaptureLimitBox.Items.Add(new ComboBoxItem { Content = CaptureLimit.Label(bytes), Tag = bytes });
            }
        }
        var chosen = limit.Options.ToList().IndexOf(limit.Bytes);
        if (CaptureLimitBox.SelectedIndex != chosen)
        {
            CaptureLimitBox.SelectedIndex = chosen;
        }
        settingLimit = false;
        CaptureLimitBox.IsEnabled = true;
    }

    private async void OnCaptureLimitChanged(object sender, SelectionChangedEventArgs e)
    {
        if (settingLimit || CaptureLimitBox.SelectedItem is not ComboBoxItem { Tag: long bytes })
        {
            return;
        }
        try
        {
            var args = CaptureCommands.Args(("bytes", CaptureCommands.V(bytes)));
            DrawCaptureLimit(CaptureLimit.Read(await AskAsync(CaptureLimit.SetCommand, args)));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
            _ = RefreshAsync();
        }
    }

    private async void OnCaptureToggled(object sender, RoutedEventArgs e)
    {
        if (settingSwitch || core is null)
        {
            return;
        }
        try
        {
            capture = CaptureStatus.Read(await AskAsync(
                CaptureCommands.Control,
                CaptureCommands.Request("set_capture", ("enabled", CaptureCommands.V(CaptureSwitch.IsOn)))));
            DrawCapture();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
            _ = RefreshAsync();
        }
    }

    private async void OnClear(object sender, RoutedEventArgs e)
    {
        try
        {
            capture = CaptureStatus.Read(await AskAsync(CaptureCommands.Control, CaptureCommands.Request("clear_capture")));
            DrawCapture();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private async void OnExport(object sender, RoutedEventArgs e)
    {
        if (strings is null || (sender as FrameworkElement)?.Tag is not string format)
        {
            return;
        }
        try
        {
            var answer = await AskAsync("export_capture", CaptureCommands.Args(("format", CaptureCommands.V(format))));
            Say(strings.Format("activity.export.saved", J.Text(answer, "location")));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Say(strings.Format("activity.export.failed", error.Message), InfoBarSeverity.Error);
        }
    }

    // ---- the saved sessions

    private static JsonElement Action(string action, string? session = null)
    {
        var body = new JsonObject { ["action"] = action };
        if (session is not null)
        {
            body["session"] = session;
        }
        return CaptureCommands.Args(("action", body));
    }

    private async Task ListSessionsAsync()
    {
        if (strings is null)
        {
            return;
        }
        var list = CaptureRead.ReadSessions(await AskAsync("capture_session", Action("list")));
        var lines = list.OrderByDescending(session => session.SavedAtMs).Select(session => new SessionLine(session, strings)).ToList();
        var same = Sessions.ItemsSource is List<SessionLine> shown && shown.Select(line => line.Id).SequenceEqual(lines.Select(line => line.Id));
        if (!same)
        {
            Sessions.ItemsSource = lines;
        }
        SessionsEmpty.Visibility = lines.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private async void OnSaveSession(object sender, RoutedEventArgs e)
    {
        if (strings is null)
        {
            return;
        }
        try
        {
            await AskAsync("capture_session", Action("save"));
            Say(strings["activity.session_save.saved"]);
            await ListSessionsAsync();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private async void OnLoadSession(object sender, RoutedEventArgs e)
    {
        if (strings is null || (sender as FrameworkElement)?.DataContext is not SessionLine line)
        {
            return;
        }
        try
        {
            await AskAsync("capture_session", Action("load", line.Id));
            Say(strings["activity.session.loaded"]);
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private async void OnDeleteSession(object sender, RoutedEventArgs e)
    {
        if (strings is null || (sender as FrameworkElement)?.DataContext is not SessionLine line)
        {
            return;
        }
        var dialog = new ContentDialog
        {
            Title = strings.Format("activity.session.delete.confirm", line.Title),
            PrimaryButtonText = strings["activity.session.delete"],
            CloseButtonText = strings["action.cancel"],
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = XamlRoot,
            RequestedTheme = ActualTheme,
            Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"],
            Language = UiLanguage.Tag(strings.Language),
        };
        DialogLife.Tidy(dialog);
        if (await dialog.ShowAsync() != ContentDialogResult.Primary)
        {
            return;
        }
        try
        {
            await AskAsync("capture_session", Action("delete", line.Id));
            await ListSessionsAsync();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    // ---- traffic statistics

    private void OnPeriodChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        period = sender.SelectedItem == WeekItem ? "week" : "today";
        if (core is not null)
        {
            _ = ShowTrafficAsync();
        }
    }

    private async Task ShowTrafficAsync()
    {
        if (strings is null)
        {
            return;
        }
        var stats = await AskAsync("traffic_stats", CaptureCommands.Args(("clear", CaptureCommands.V(false))));
        var now = DateTimeOffset.UtcNow;
        var page = await AskAsync("view.traffic_stats", CaptureCommands.Args(
            ("hours", J.ToNode(J.Member(stats, "hours") ?? default)),
            ("period", CaptureCommands.V(period)),
            ("now", CaptureCommands.V(now.ToUnixTimeSeconds())),
            ("offset", CaptureCommands.V((long)TimeZoneInfo.Local.GetUtcOffset(now).TotalSeconds))));
        var download = J.Number(page, "download");
        var upload = J.Number(page, "upload");
        DownloadValue.Text = Overview.Size((ulong)Math.Max(0, download));
        UploadValue.Text = Overview.Size((ulong)Math.Max(0, upload));
        var bars = J.Items(page, "bars").ToList();
        var highest = bars.Select(bar => J.Number(bar, "bytes")).DefaultIfEmpty(0).Max();
        Bars.Children.Clear();
        Bars.ColumnDefinitions.Clear();
        for (var index = 0; index < bars.Count; index++)
        {
            Bars.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var bytes = J.Number(bars[index], "bytes");
            var bar = new Rectangle
            {
                Fill = BarProto.Fill,
                VerticalAlignment = VerticalAlignment.Bottom,
                Height = highest == 0 ? 0 : Math.Max(bytes > 0 ? 2 : 0, 96.0 * bytes / highest),
            };
            var start = J.Number(bars[index], "start");
            var label = period == "week"
                ? DateTimeOffset.FromUnixTimeSeconds(start).ToLocalTime().ToString("MM-dd", CultureInfo.InvariantCulture)
                : DateTimeOffset.FromUnixTimeSeconds(start).ToLocalTime().ToString("HH:00", CultureInfo.InvariantCulture);
            ToolTipService.SetToolTip(bar, strings.Format("activity.traffic.bar", label, Overview.Size((ulong)Math.Max(0, bytes))));
            Grid.SetColumn(bar, index);
            Bars.Children.Add(bar);
        }
        TrafficEmpty.Visibility = download + upload == 0 ? Visibility.Visible : Visibility.Collapsed;
        Bars.Visibility = download + upload == 0 ? Visibility.Collapsed : Visibility.Visible;
        var rows = J.Items(page, "hosts")
            .Select(host =>
            {
                var name = J.Text(host, "name");
                return $"{(name == "*" ? strings["activity.traffic.other"] : name)}    {Overview.Size((ulong)Math.Max(0, J.Number(host, "bytes")))}";
            })
            .ToList();
        HostList.ItemsSource = rows;
        HostList.Visibility = rows.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
        HostsHeading.Visibility = rows.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
    }

    // ---- the log

    private async Task ShowLogsAsync()
    {
        var answer = await AskAsync("app_logs", CaptureCommands.Args(("clear", CaptureCommands.V(false))));
        logs = CaptureRead.ReadLogs(answer);
        await DrawLogsAsync(JsonNodeOf(answer));
    }

    private static JsonNode? JsonNodeOf(JsonElement element) => J.ToNode(element);

    private async Task DrawLogsAsync(JsonNode? entries)
    {
        if (strings is null)
        {
            return;
        }
        var level = (LevelBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "all";
        var module = (ModuleBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        var page = await AskAsync("view.logs", CaptureCommands.Args(
            ("entries", entries),
            ("level", CaptureCommands.V(level)),
            ("module", CaptureCommands.V(module)),
            ("query", CaptureCommands.V(LogSearch.Text))));
        var modules = J.Items(page, "modules").Select(item => item.GetString() ?? "").ToList();
        var key = string.Join('\n', modules);
        if (key != logModulesKey)
        {
            logModulesKey = key;
            settingFilters = true;
            ModuleBox.Items.Clear();
            ModuleBox.Items.Add(new ComboBoxItem { Content = strings["activity.log_module.all"], Tag = "" });
            foreach (var name in modules)
            {
                ModuleBox.Items.Add(new ComboBoxItem { Content = name, Tag = name });
            }
            ModuleBox.SelectedIndex = Math.Max(0, modules.IndexOf(module) + 1);
            settingFilters = false;
        }
        var lines = J.Items(page, "shown")
            .Take(500)
            .Select(line => new LogRow($"{(J.Number(line, "timeMs") > 0 ? J.Clock(J.Number(line, "timeMs")) : "-")}  {J.Text(line, "level").ToUpperInvariant()}  [{J.Text(line, "module")}]  {J.Text(line, "message")}"))
            .ToList();
        var text = J.Text(page, "text");
        if (text != lastLogText || LogList.ItemsSource is null)
        {
            lastLogText = text;
            LogList.ItemsSource = lines;
        }
        CopyLogsButton.IsEnabled = lines.Count > 0;
        ClearLogsButton.IsEnabled = logs.Count > 0;
        LogsEmpty.Text = strings[logs.Count == 0 ? "activity.logs.empty" : "activity.logs.none"];
        LogsEmpty.Visibility = lines.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        copyText = text;
    }

    private string copyText = "";

    private void OnLogFilterChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!settingFilters && core is not null && strings is not null)
        {
            _ = ShowLogsAsync();
        }
    }

    private void OnLogSearchChanged(object sender, TextChangedEventArgs e)
    {
        if (core is not null && strings is not null)
        {
            _ = ShowLogsAsync();
        }
    }

    private void OnCopyLogs(object sender, RoutedEventArgs e)
    {
        var package = new DataPackage();
        package.SetText(copyText);
        Clipboard.SetContent(package);
    }

    private async void OnClearLogs(object sender, RoutedEventArgs e)
    {
        try
        {
            await AskAsync("app_logs", CaptureCommands.Args(("clear", CaptureCommands.V(true))));
            lastLogText = null;
            await ShowLogsAsync();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }
}
