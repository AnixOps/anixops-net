using System.Diagnostics;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Windows.System;

namespace AnixOps.Net.App.Pages;

/// <summary>The request list: a toolbar, a virtualising table over the engine's capture, and the inspector of the selected request.</summary>
public sealed partial class RequestsPage : Page
{
    /// <summary>What the page shows.</summary>
    /// <param name="Strings">The interface language's wording.</param>
    /// <param name="Core">The link to the core; null in the tests that need none.</param>
    /// <param name="Rows">Made-up requests (<c>--demo-rows</c>), shown instead of the capture when <paramref name="Demo"/>.</param>
    /// <param name="Demo">Whether the requests are made up: the list is then local and not asked of the core.</param>
    /// <param name="Measure">A file to write the list's timings to, after which the app exits; or null.</param>
    public sealed record Model(Strings Strings, CoreLink? Core, IReadOnlyList<RequestRow> Rows, bool Demo, string? Measure);

    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(10);

    private IReadOnlyList<RequestRow> all = [];
    private IReadOnlyList<RequestRow> shown = [];
    private Strings? strings;
    private CoreLink? core;
    private bool demo;
    private string shownFilter = "";
    private string scope = "all";
    private readonly HashSet<string> quick = [];
    private string sortBy = "seq";
    private bool descending;
    private readonly RequestFeed feed = new();
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    private bool polling;
    private bool dirty;
    private bool filterChanged = true;
    private string? engineFilter;
    private CaptureStatus? capture;
    private RequestRow? selected;
    private bool restoring;
    private long epoch;
    private Exchange? exchange;
    private string? connectionLoaded;
    private IReadOnlyList<ToggleMenuFlyoutItem> quickItems = [];

    public RequestsPage()
    {
        InitializeComponent();
        // Selected here, not in the markup: the selection event would fire while the panels it shows are still being built.
        Tabs.SelectedIndex = 0;
        timer.Tick += (_, _) => _ = PollAsync();
        Unloaded += (_, _) => timer.Stop();
        SizeChanged += (_, _) => PlaceInspector();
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
        demo = model.Demo;
        all = model.Rows;
        Words(strings);
        Show("");
        DrawInspector();
        DrawState();

        if (model.Measure is { } file)
        {
            Loaded += async (_, _) => await MeasureAsync(file);
        }
        else if (!demo && core is not null)
        {
            timer.Start();
            _ = PollAsync();
        }
    }

    // ---- wording and names

    private void Words(Strings words)
    {
        Heading.Text = words["nav.requests"];
        FilterBox.PlaceholderText = words["requests.filter"];
        AutomationProperties.SetName(FilterBox, words["requests.filter"]);
        AutomationProperties.SetName(Table, words["requests.table"]);
        SeqHeader.Text = words["column.seq"];
        MethodHeader.Text = words["column.method"];
        StatusHeader.Text = words["column.status"];
        HostHeader.Text = words["column.host"];
        PathHeader.Text = words["column.path"];
        TypeHeader.Text = words["column.type"];
        SizeHeader.Text = words["column.size"];
        DurationHeader.Text = words["column.duration"];

        AutomationProperties.SetName(Scope, words["requests.scope"]);
        ScopeAll.Text = words["requests.scope.all"];
        ScopeActive.Text = words["requests.scope.active"];
        ScopeEnded.Text = words["requests.scope.ended"];
        ScopeFailed.Text = words["requests.scope.failed"];

        Label(QuickButton, words["requests.quick_filter"]);
        Label(ReplayButton, words["requests.replay"]);
        // KeyboardAccelerator does not fill the UI Automation accelerator key; a disabled button must still name its shortcut.
        AutomationProperties.SetAcceleratorKey(ReplayButton, "Ctrl+R");
        Label(PauseButton, words["requests.pause"]);
        Label(ClearButton, words["requests.clear"]);
        Label(MoreButton, words["requests.more"]);
        Label(InspectorToggle, words["requests.inspector_toggle"]);

        var items = new List<ToggleMenuFlyoutItem>();
        foreach (var id in RequestView.QuickIds)
        {
            var item = new ToggleMenuFlyoutItem { Text = words["requests.quick." + id], Tag = id };
            item.Click += OnQuickClicked;
            QuickMenu.Items.Add(item);
            items.Add(item);
        }
        quickItems = items;

        foreach (var (column, text) in new[]
        {
            ("seq", words["column.seq"]), ("status", words["column.status"]), ("host", words["column.host"]),
            ("path", words["column.path"]), ("size", words["column.size"]), ("duration", words["column.duration"]),
        })
        {
            var item = new MenuFlyoutItem { Text = words.Format("requests.sort", text), Tag = column };
            item.Click += (_, _) => SortBy(column);
            MoreMenu.Items.Add(item);
        }
        MoreMenu.Items.Add(new MenuFlyoutSeparator());
        var curl = new MenuFlyoutItem { Text = words["requests.export_curl"] };
        AutomationProperties.SetAutomationId(curl, "Requests.ExportCurl");
        curl.Click += OnExportCurl;
        MoreMenu.Items.Add(curl);

        AutomationProperties.SetName(Inspector, words["requests.inspector"]);
        AutomationProperties.SetName(Tabs, words["requests.inspector_tabs"]);
        OverviewTab.Content = words["requests.tab.overview"];
        RequestTab.Content = words["requests.tab.request"];
        ResponseTab.Content = words["requests.tab.response"];
        TimelineTab.Content = words["requests.tab.timeline"];
        ConnectionTab.Content = words["requests.tab.connection"];
        DecryptButton.Content = words["requests.decrypt_host"];
        RequestHeadersTitle.Text = words["requests.headers"];
        ResponseHeadersTitle.Text = words["requests.headers"];
        AutomationProperties.SetName(RequestHeaders, words["requests.headers"] + " " + words["requests.tab.request"]);
        AutomationProperties.SetName(ResponseHeaders, words["requests.headers"] + " " + words["requests.tab.response"]);
        TimelineTitle.Text = words["requests.timeline"];
        SiblingsTitle.Text = words["requests.timeline.siblings"];
        MessagesTitle.Text = words["requests.messages"];
        FramesTitle.Text = words["requests.frames"];
        AutomationProperties.SetName(Timeline, words["requests.timeline"]);
        AutomationProperties.SetName(Siblings, words["requests.timeline.siblings"]);
        AutomationProperties.SetName(Messages, words["requests.messages"]);
        AutomationProperties.SetName(Frames, words["requests.frames"]);
        AutomationProperties.SetName(ConnectionRaw, words["requests.connection_raw"]);
        RequestBody.Prepare(words, "Requests.RequestBody", null, null);
        ResponseBody.Prepare(words, "Requests.Body", "Requests.BodySave", "Requests.BodyOpen");
        RequestBody.Wanted += open => _ = SaveBodyAsync(RequestBody, exchange?.Request, open);
        ResponseBody.Wanted += open => _ = SaveBodyAsync(ResponseBody, exchange?.Response, open);
    }

    private static void Label(FrameworkElement element, string text)
    {
        AutomationProperties.SetName(element, text);
        ToolTipService.SetToolTip(element, text);
    }

    // ---- the list

    private void OnFilterChanged(object sender, TextChangedEventArgs e)
    {
        Show(FilterBox.Text);
        if (!demo && core is not null)
        {
            filterChanged = true;
            _ = PollAsync();
        }
    }

    private void OnScopeChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        var item = sender.SelectedItem;
        scope = item == ScopeActive ? "active" : item == ScopeEnded ? "ended" : item == ScopeFailed ? "failed" : "all";
        if (strings is not null)
        {
            Show(FilterBox.Text);
        }
    }

    private void OnQuickClicked(object sender, RoutedEventArgs e)
    {
        quick.Clear();
        foreach (var item in quickItems.Where(item => item.IsChecked))
        {
            quick.Add((string)item.Tag);
        }
        filterChanged = true;
        _ = PollAsync();
    }

    private void OnHeaderTapped(object sender, TappedRoutedEventArgs e)
    {
        var column = (sender as FrameworkElement)?.Name switch
        {
            nameof(SeqHeader) => "seq",
            nameof(StatusHeader) => "status",
            nameof(HostHeader) => "host",
            nameof(PathHeader) => "path",
            nameof(SizeHeader) => "size",
            nameof(DurationHeader) => "duration",
            _ => null,
        };
        if (column is not null)
        {
            SortBy(column);
        }
    }

    private void SortBy(string column)
    {
        descending = sortBy == column && !descending;
        sortBy = column;
        var arrow = descending ? " ↓" : " ↑";
        if (strings is not null)
        {
            SeqHeader.Text = strings["column.seq"] + (column == "seq" ? arrow : "");
            StatusHeader.Text = strings["column.status"] + (column == "status" ? arrow : "");
            HostHeader.Text = strings["column.host"] + (column == "host" ? arrow : "");
            PathHeader.Text = strings["column.path"] + (column == "path" ? arrow : "");
            SizeHeader.Text = strings["column.size"] + (column == "size" ? arrow : "");
            DurationHeader.Text = strings["column.duration"] + (column == "duration" ? arrow : "");
        }
        if (!demo && core is not null)
        {
            _ = PollAsync(force: true);
        }
    }

    private void Show(string filter)
    {
        if (strings is null)
        {
            return;
        }
        var rows = demo ? RequestFilter.Apply(all, filter) : all;
        if (scope != "all")
        {
            rows = rows.Where(row => RequestView.InScope(row, scope)).ToList();
        }
        var keep = selected;
        var viewer = demo ? null : Descendant<ScrollViewer>(Table);
        var offset = viewer?.VerticalOffset ?? 0;
        Table.ItemsSource = rows;
        shown = rows;
        if (!demo)
        {
            if (keep is not null)
            {
                var place = -1;
                for (var index = 0; index < rows.Count; index++)
                {
                    if (rows[index].SameRequest(keep))
                    {
                        place = index;
                        break;
                    }
                }
                restoring = true;
                Table.SelectedIndex = place;
                restoring = false;
                if (place >= 0)
                {
                    selected = rows[place];
                }
            }
            if (viewer is not null && offset > 0)
            {
                Table.UpdateLayout();
                viewer.ChangeView(null, offset, null, disableAnimation: true);
            }
        }
        CountText.Text = strings.Format("requests.shown", rows.Count, all.Count);
        DrawEmpty(rows.Count);
        shownFilter = filter;
    }

    private void DrawEmpty(int rows)
    {
        if (strings is null)
        {
            return;
        }
        var text = all.Count > 0 ? strings["requests.none"]
            : capture is { Enabled: false } && !demo ? strings["requests.off"]
            : strings["requests.empty"];
        Empty.Text = text;
        Empty.Visibility = rows == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    // A row is read out as one sentence instead of eight separate texts.
    private void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        if (!args.InRecycleQueue && args.Item is RequestRow row)
        {
            AutomationProperties.SetName(args.ItemContainer, row.ToString());
            if (args.ItemContainer.ContentTemplateRoot is Grid { Children.Count: > 2 } grid && grid.Children[2] is TextBlock status)
            {
                status.Foreground = ToneBrush(row.Tone);
            }
        }
    }

    private Brush ToneBrush(string tone) => tone switch
    {
        "success" => ToneSuccess.Foreground,
        "warning" => ToneWarning.Foreground,
        "danger" => ToneDanger.Foreground,
        _ => ToneNormal.Foreground,
    };

    // j and k move the selection, as in the other clients; the keys are left to the filter box while it has the focus.
    private void OnTableKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var step = e.Key switch { VirtualKey.J => 1, VirtualKey.K => -1, _ => 0 };
        if (step == 0 || shown.Count == 0)
        {
            return;
        }
        var next = Math.Clamp(Table.SelectedIndex + step, 0, shown.Count - 1);
        Table.SelectedIndex = next;
        Table.ScrollIntoView(shown[next]);
        e.Handled = true;
    }

    private void OnSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (restoring)
        {
            return;
        }
        selected = Table.SelectedItem as RequestRow;
        exchange = null;
        connectionLoaded = null;
        DrawInspector();
        if (selected is not null)
        {
            _ = LoadDetailAsync(selected);
        }
    }

    // ---- polling

    private Task<JsonElement> AskAsync(string command) =>
        core is null
            ? Task.FromException<JsonElement>(new ChannelClosedException("the core service is not connected"))
            : core.AskAsync(command, null, Patience);

    private Task<JsonElement> AskAsync(string command, JsonElement args) =>
        core is null
            ? Task.FromException<JsonElement>(new ChannelClosedException("the core service is not connected"))
            : core.AskAsync(command, args, Patience);

    private static bool Gone(Exception error) =>
        error is IOException or TimeoutException or OperationCanceledException or ObjectDisposedException or RefusedException;

    private async Task PollAsync(bool force = false)
    {
        if (core is null || demo || strings is null)
        {
            return;
        }
        if (polling)
        {
            dirty = true;
            return;
        }
        polling = true;
        try
        {
            do
            {
                dirty = false;
                if (filterChanged || engineFilter is null)
                {
                    filterChanged = false;
                    var combined = await AskAsync("view.combine_filter", RequestView.CombineArgs(quick, FilterBox.Text));
                    engineFilter = combined.ValueKind == JsonValueKind.String ? combined.GetString() ?? "" : "";
                    feed.Reset();
                    force = true;
                }
                capture = CaptureStatus.Read(await AskAsync(CaptureCommands.Control, CaptureCommands.Request("capture")));
                var rows = await feed.PollAsync(AskAsync, engineFilter, sortBy, descending, force);
                force = false;
                if (rows is not null)
                {
                    all = rows;
                    Show(FilterBox.Text);
                }
                ShowFilterProblem();
            }
            while (dirty);
            if (selected is { Pending: true } || exchange is { InProgress: true })
            {
                if (selected is not null)
                {
                    await LoadDetailAsync(selected);
                }
            }
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            // The core says so itself when it is gone; a slow answer is asked for again at the next tick.
        }
        finally
        {
            polling = false;
            DrawState();
        }
    }

    private void ShowFilterProblem()
    {
        if (strings is null)
        {
            return;
        }
        if (feed.InvalidAt is { } at)
        {
            Notice.Severity = InfoBarSeverity.Warning;
            Notice.Message = strings.Format("requests.invalid_filter", at + 1);
            Notice.IsOpen = true;
        }
        else if (Notice.Severity == InfoBarSeverity.Warning)
        {
            Notice.IsOpen = false;
        }
    }

    private void DrawState()
    {
        if (strings is null)
        {
            return;
        }
        var enabled = capture?.Enabled == true;
        PauseIcon.Glyph = enabled ? "" : "";
        Label(PauseButton, strings[enabled ? "requests.pause" : "requests.resume"]);
        PauseButton.IsEnabled = capture is not null;
        ReplayButton.IsEnabled = selected is not null && core is not null && !demo;
        DrawEmpty(shown.Count);
    }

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

    // ---- toolbar actions

    private async void OnPause(object sender, RoutedEventArgs e)
    {
        try
        {
            var next = capture?.Enabled != true;
            capture = CaptureStatus.Read(await AskAsync(
                CaptureCommands.Control,
                CaptureCommands.Request("set_capture", ("enabled", CaptureCommands.V(next)))));
            DrawState();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private async void OnClear(object sender, RoutedEventArgs e)
    {
        try
        {
            if (demo || core is null)
            {
                all = [];
                Show(FilterBox.Text);
                return;
            }
            await AskAsync(CaptureCommands.Control, CaptureCommands.Request("clear_capture"));
            feed.Reset();
            selected = null;
            all = [];
            Show(FilterBox.Text);
            DrawInspector();
            await PollAsync(force: true);
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private void OnInspectorToggle(object sender, RoutedEventArgs e) => PlaceInspector();

    // Width the table needs for its fixed columns, the path column's minimum and the row padding, and the inspector's own: the two sit
    // side by side only when the page has both, otherwise the inspector goes under the table so that no column is pushed out of view.
    private const double SideBySideWidth = 1100;
    private const double InspectorHeight = 260;

    private void PlaceInspector()
    {
        var on = InspectorToggle.IsChecked == true;
        var beside = ActualWidth - 64 >= SideBySideWidth;
        Inspector.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        Body.RowSpacing = !beside && on ? 12 : 0;
        Body.ColumnSpacing = beside && on ? 16 : 0;
        Grid.SetRow(Inspector, beside ? 0 : 1);
        Grid.SetColumn(Inspector, beside ? 1 : 0);
        InspectorColumn.Width = beside && on ? new GridLength(380) : new GridLength(0);
        InspectorRow.Height = !beside && on ? new GridLength(InspectorHeight) : new GridLength(0);
    }

    private async void OnExportCurl(object sender, RoutedEventArgs e)
    {
        if (selected is null || strings is null)
        {
            return;
        }
        try
        {
            var answer = await AskAsync("export_capture", CaptureCommands.Args(
                ("format", CaptureCommands.V("curl")),
                ("id", CaptureCommands.V(selected.ConnectionId)),
                ("options", new JsonObject { ["exchange"] = selected.Index })));
            Say(strings.Format("activity.export.saved", J.Text(answer, "location")));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private async void OnDecryptHost(object sender, RoutedEventArgs e)
    {
        if (selected is null || strings is null || selected.Host.Length == 0)
        {
            return;
        }
        try
        {
            await AskAsync("add_decrypt_host", CaptureCommands.Args(("host", CaptureCommands.V(selected.Host)), ("exclude", CaptureCommands.V(false))));
            Say(strings.Format("requests.decrypt_host.done", selected.Host));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    private void OnReplayAccelerator(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        args.Handled = true;
        if (ReplayButton.IsEnabled)
        {
            OnReplay(sender, new RoutedEventArgs());
        }
    }

    private async void OnReplay(object sender, RoutedEventArgs e)
    {
        if (selected is null || strings is null || core is null)
        {
            return;
        }
        var request = exchange?.Request;
        var dialog = new ReplayDialog(
            strings,
            AskAsync,
            exchange?.Method ?? selected.Method,
            exchange?.Url ?? selected.Url,
            request?.Headers ?? [],
            request?.Body.Bytes ?? [])
        {
            XamlRoot = XamlRoot,
            RequestedTheme = ActualTheme,
        };
        await dialog.ShowAsync();
    }

    // ---- the inspector

    private void OnTabChanged(object sender, SelectionChangedEventArgs args)
    {
        var tab = Tabs.SelectedItem as ListViewItem;
        OverviewPanel.Visibility = tab == OverviewTab ? Visibility.Visible : Visibility.Collapsed;
        RequestPanel.Visibility = tab == RequestTab ? Visibility.Visible : Visibility.Collapsed;
        ResponsePanel.Visibility = tab == ResponseTab ? Visibility.Visible : Visibility.Collapsed;
        TimelinePanel.Visibility = tab == TimelineTab ? Visibility.Visible : Visibility.Collapsed;
        ConnectionPanel.Visibility = tab == ConnectionTab ? Visibility.Visible : Visibility.Collapsed;
        if ((tab == TimelineTab || tab == ConnectionTab) && selected is not null)
        {
            _ = LoadConnectionAsync(selected);
        }
    }

    private void DrawInspector()
    {
        if (strings is null)
        {
            return;
        }
        var row = selected;
        SelectHint.Text = row is null ? strings["requests.select"] : "";
        SelectHint.Visibility = row is null ? Visibility.Visible : Visibility.Collapsed;
        InspectorHost.Text = row?.Host ?? "";
        InspectorLine.Text = row is null ? "" : string.Join(" · ", new[] { row.Method, row.Version, row.StatusText }.Where(part => part.Length > 0));
        DecryptButton.IsEnabled = row is not null && core is not null && !demo && row.Host.Length > 0;
        ReplayButton.IsEnabled = row is not null && core is not null && !demo;
        Fields.Children.Clear();
        if (row is not null)
        {
            Field("requests.field.url", row.Url.Length > 0 ? row.Url : row.Host + row.Path);
            Field("column.method", row.Method);
            Field("column.status", row.StatusText);
            Field("requests.field.version", row.Version);
            if (row.StartedMs > 0)
            {
                Field("requests.field.started", J.Stamp(row.StartedMs));
            }
            Field("column.duration", row.DurationText);
            Field("column.size", row.SizeText);
            Field("requests.field.connection", row.ConnectionId.ToString(System.Globalization.CultureInfo.InvariantCulture));
            if (exchange?.Note is { Length: > 0 } note)
            {
                Field("requests.field.note", strings.Find("requests.note." + note) ?? note);
            }
        }
        RequestHeaders.ItemsSource = null;
        ResponseHeaders.ItemsSource = null;
        Timeline.ItemsSource = null;
        Siblings.ItemsSource = null;
        Messages.ItemsSource = null;
        Frames.ItemsSource = null;
        ConnectionRaw.Text = "";
        ConnectionTotals.Text = "";
        RequestBody.Show([], null);
        ResponseBody.Show([], null);
    }

    private void Field(string key, string value)
    {
        if (strings is null || value.Length == 0)
        {
            return;
        }
        var line = new Grid { ColumnSpacing = 12 };
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(96) });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var name = new TextBlock { Text = strings[key], Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], Foreground = ToneMuted.Foreground };
        var text = new TextBlock { Text = value, Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        Grid.SetColumn(text, 1);
        line.Children.Add(name);
        line.Children.Add(text);
        Fields.Children.Add(line);
    }

    private async Task LoadDetailAsync(RequestRow row)
    {
        if (core is null || strings is null)
        {
            return;
        }
        var mine = ++epoch;
        try
        {
            var answer = await AskAsync(CaptureCommands.Control, CaptureCommands.Request(
                "capture_exchange",
                ("id", CaptureCommands.V(row.ConnectionId)),
                ("index", CaptureCommands.V(row.Index)),
                ("since_message", CaptureCommands.V(0))));
            var found = CaptureRead.ReadExchange(answer);
            var request = found is null ? null : await Undo(found.Request);
            var response = found is null ? null : await Undo(found.Response);
            if (mine != epoch)
            {
                return;
            }
            exchange = found;
            if (found is null)
            {
                SelectHint.Text = strings["requests.gone"];
                SelectHint.Visibility = Visibility.Visible;
                return;
            }
            RequestHeaders.ItemsSource = found.Request.Headers.Select(header => $"{header.Name}: {header.Value}").ToList();
            ResponseHeaders.ItemsSource = found.Response.Headers.Select(header => $"{header.Name}: {header.Value}").ToList();
            RequestBody.Show(request!.Bytes, request.Note);
            ResponseBody.Show(response!.Bytes, response.Note);
            DrawTimeline(found);
            DrawMessages(found);
            if (found.Note is { Length: > 0 } note && Fields.Children.Count > 0)
            {
                Field("requests.field.note", strings.Find("requests.note." + note) ?? note);
            }
            if (TimelinePanel.Visibility == Visibility.Visible || ConnectionPanel.Visibility == Visibility.Visible)
            {
                await LoadConnectionAsync(row);
            }
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            // Asked again with the next selection or tick.
        }
    }

    private sealed record Shown(byte[] Bytes, string? Note);

    /// <summary>The body of one side with its Content-Encoding undone by the core, and what to say about it.</summary>
    private async Task<Shown> Undo(Side side)
    {
        var bytes = side.Body.Bytes;
        string? note = side.Body.Truncated && strings is not null
            ? strings.Format("requests.body.truncated", Measures.Size(bytes.Length), Measures.Size(side.Body.Size))
            : null;
        var coding = side.HeaderValue("Content-Encoding")?.Trim();
        if (bytes.Length > 0 && !string.IsNullOrEmpty(coding) && !string.Equals(coding, "identity", StringComparison.OrdinalIgnoreCase) && strings is not null)
        {
            try
            {
                var decoded = await AskAsync("decode_body", CaptureCommands.Args(("request", new JsonObject
                {
                    ["data_base64"] = Convert.ToBase64String(bytes),
                    ["content_encoding"] = coding,
                    ["complete"] = !side.Body.Truncated,
                })));
                bytes = Convert.FromBase64String(J.Text(decoded, "data_base64"));
                note = strings.Format("requests.body.decoded", coding);
            }
            catch (Exception error) when (Gone(error) || error is ChannelClosedException or FormatException)
            {
                // Shown as captured.
            }
        }
        return new Shown(bytes, note);
    }

    private void DrawTimeline(Exchange found)
    {
        if (strings is null)
        {
            return;
        }
        var lines = new List<string> { $"{J.Clock(found.StartedMs)}  {strings["requests.timeline.started"]}" };
        if (found.EndedMs is { } ended)
        {
            lines.Add($"{J.Clock(ended)}  {strings["requests.timeline.ended"]}, {Measures.Duration((int)Math.Clamp(ended - found.StartedMs, 0, int.MaxValue))}");
        }
        else
        {
            lines.Add(strings["requests.timeline.waiting"]);
        }
        Timeline.ItemsSource = lines;
    }

    private void DrawMessages(Exchange found)
    {
        if (strings is null)
        {
            return;
        }
        var lines = found.Messages.Select(message =>
        {
            var way = strings[message.Up ? "requests.messages.up" : "requests.messages.down"];
            var text = message.Text.Length > 0 ? message.Text.ReplaceLineEndings(" ") : Measures.Size(message.Size);
            return $"{J.Clock(message.AtMs)}  {way}  {message.Kind}{(message.Label is null ? "" : " " + message.Label)}  {text}";
        }).ToList();
        Messages.ItemsSource = lines.Count == 0 ? new List<string> { strings["requests.messages.empty"] } : lines;
    }

    private async Task LoadConnectionAsync(RequestRow row)
    {
        if (core is null || strings is null)
        {
            return;
        }
        var key = $"{row.ConnectionId}/{row.Index}";
        if (connectionLoaded == key)
        {
            return;
        }
        connectionLoaded = key;
        var mine = epoch;
        try
        {
            var kept = CaptureRead.ReadConnection(await AskAsync(CaptureCommands.Control, CaptureCommands.Request("capture_connection", ("id", CaptureCommands.V(row.ConnectionId)))));
            IReadOnlyList<H2Frame> frames = [];
            if (row.Version.Contains('2', StringComparison.Ordinal))
            {
                frames = CaptureRead.ReadFrames(await AskAsync(CaptureCommands.Control, CaptureCommands.Request(
                    "capture_h2_frames",
                    ("id", CaptureCommands.V(row.ConnectionId)),
                    ("since", CaptureCommands.V(0)))));
            }
            if (mine != epoch)
            {
                return;
            }
            Siblings.ItemsSource = kept?.Http
                .Select(line => $"{(line.Index == row.Index ? "› " : "  ")}{line.Method} {line.Status?.ToString(System.Globalization.CultureInfo.InvariantCulture) ?? "…"} {line.Url}")
                .ToList() ?? [];
            Frames.ItemsSource = frames.Count == 0
                ? new List<string> { strings["requests.frames.empty"] }
                : frames.Select(frame =>
                    $"{J.Clock(frame.AtMs)}  {frame.Link} {(frame.Up ? "↑" : "↓")}  {frame.Type} {frame.Flags}  #{frame.Stream}  {frame.Length} B{(frame.Error is null ? "" : "  " + frame.Error)}").ToList();
            if (kept is null || kept.Chunks.Count == 0)
            {
                ConnectionTotals.Text = "";
                ConnectionRaw.Text = strings["requests.connection_raw.empty"];
                return;
            }
            ConnectionTotals.Text = strings.Format("requests.connection.totals", Measures.Size(kept.UpSeen), Measures.Size(kept.DownSeen));
            if (kept.Truncated)
            {
                ConnectionTotals.Text += "\n" + strings["requests.connection.truncated"];
            }
            var text = new StringBuilder();
            foreach (var chunk in kept.Chunks)
            {
                text.Append(chunk.Up ? "↑ " : "↓ ").Append(J.Clock(chunk.AtMs)).Append(' ').Append(Measures.Size(chunk.Data.Length)).Append('\n');
                text.Append(BodyText.Hex(chunk.Data, 4096)).Append('\n');
                if (text.Length > 200_000)
                {
                    break;
                }
            }
            ConnectionRaw.Text = text.ToString();
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            connectionLoaded = null;
        }
    }

    private async Task SaveBodyAsync(BodyViewer viewer, Side? side, bool open)
    {
        if (strings is null || side is null || viewer.Bytes.Length == 0)
        {
            return;
        }
        try
        {
            var name = selected?.Path.Split('?')[0].Split('/').LastOrDefault(part => part.Length > 0) ?? selected?.Host ?? "body";
            var file = new JsonObject
            {
                ["data_base64"] = Convert.ToBase64String(viewer.Bytes),
                ["content_type"] = side.HeaderValue("Content-Type") ?? "",
                ["name"] = name,
            };
            var answer = await AskAsync(open ? "open_body" : "save_body", CaptureCommands.Args(("file", file)));
            Say(strings.Format("requests.body.saved", J.Text(answer, "location")));
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            Fail(error);
        }
    }

    // Everything below measures the list for docs/architecture/desktop-native.md ("过关标准" 1): how long a
    // filter takes to show, and whether any row inside the viewport is blank on the frame after a move.

    private static readonly string[] MeasuredFilters = ["api", "api 404", "example.org", "no-such-request", "users json", ""];
    private const int ScrollSteps = 240;
    private const int FilterRepetitions = 7;
    private static readonly JsonSerializerOptions Indented = new() { WriteIndented = true };

    private async Task MeasureAsync(string file)
    {
        var filters = new List<FilterSample>();
        ScrollSample? scroll = null;
        string? error = null;
        try
        {
            await FramesAsync(5);
            foreach (var text in MeasuredFilters)
            {
                // Each repetition goes from "something else" to the text, so the list really re-filters and
                // re-renders every time; typing the same text again would change nothing.
                var other = text.Length == 0 ? "example" : "";
                await ApplyAsync(other);
                // One untimed round for JIT and the first layout.
                await ApplyAsync(text);
                var samples = new List<double>(FilterRepetitions);
                for (var round = 0; round < FilterRepetitions; round++)
                {
                    await ApplyAsync(other);
                    // A collection should not land inside a timed repetition.
                    GC.Collect();
                    GC.WaitForPendingFinalizers();
                    GC.Collect();
                    samples.Add(await ApplyAsync(text));
                }
                filters.Add(new FilterSample(text, shown.Count, Median(samples), samples));
            }
            scroll = await SweepAsync();
        }
        catch (Exception problem)
        {
            error = problem.ToString();
        }
        var directory = Path.GetDirectoryName(Path.GetFullPath(file));
        if (!string.IsNullOrEmpty(directory))
        {
            Directory.CreateDirectory(directory);
        }
        File.WriteAllText(file, JsonSerializer.Serialize(new Measurement(all.Count, filters, scroll, error), Indented));
        Application.Current.Exit();
    }

    /// <summary>Sets the filter text and returns the milliseconds until two frames after the list showed it.</summary>
    private async Task<double> ApplyAsync(string text)
    {
        var watch = Stopwatch.StartNew();
        FilterBox.Text = text;
        await UntilAsync(() => shownFilter == text);
        await FramesAsync(2);
        watch.Stop();
        return watch.Elapsed.TotalMilliseconds;
    }

    private static double Median(List<double> values)
    {
        var sorted = values.Order().ToList();
        var middle = sorted.Count / 2;
        return sorted.Count % 2 == 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
    }

    private async Task<ScrollSample> SweepAsync()
    {
        var rows = shown;
        var viewer = Descendant<ScrollViewer>(Table) ?? throw new InvalidOperationException("the list has no scroll viewer");
        var first = Table.ContainerFromIndex(0) as ListViewItem ?? throw new InvalidOperationException("the first row is not shown");
        var rowHeight = first.ActualHeight;
        var viewport = viewer.ViewportHeight;
        var range = viewer.ScrollableHeight;
        if (rowHeight <= 0 || viewport <= 0 || range <= 0)
        {
            throw new InvalidOperationException($"nothing to scroll: row {rowHeight}, viewport {viewport}, range {range}");
        }

        var blank = 0;
        var worst = 0.0;
        var state = 0x2545F4914F6CDD1DUL;
        for (var step = 0; step < ScrollSteps; step++)
        {
            // Half the moves page down from the top, as the wheel and Page Down do; the other half jump
            // anywhere, as dragging the scroll bar does.
            double target;
            if (step < ScrollSteps / 2)
            {
                target = Math.Min(range, (step + 1) * viewport * 0.9);
            }
            else
            {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                target = Math.Floor(state % 1_000_000 / 1_000_000.0 * range);
            }
            if (Math.Abs(viewer.VerticalOffset - target) < 1)
            {
                continue;
            }
            var watch = Stopwatch.StartNew();
            viewer.ChangeView(null, target, null, disableAnimation: true);
            await UntilAsync(() => Math.Abs(viewer.VerticalOffset - target) < 1);
            await FramesAsync(1);
            watch.Stop();
            worst = Math.Max(worst, watch.Elapsed.TotalMilliseconds);

            var top = (int)Math.Floor(viewer.VerticalOffset / rowHeight);
            var bottom = Math.Min(rows.Count - 1, (int)Math.Floor((viewer.VerticalOffset + viewport - 1) / rowHeight));
            for (var index = top; index <= bottom; index++)
            {
                if (Table.ContainerFromIndex(index) is not ListViewItem { ContentTemplateRoot: not null })
                {
                    blank++;
                }
            }
        }
        return new ScrollSample(ScrollSteps, blank, worst, rowHeight, viewport);
    }

    /// <summary>Completes after this many frames have been prepared.</summary>
    private static Task FramesAsync(int count)
    {
        var done = new TaskCompletionSource();
        void OnRendering(object? sender, object e)
        {
            if (--count <= 0)
            {
                CompositionTarget.Rendering -= OnRendering;
                done.TrySetResult();
            }
        }
        CompositionTarget.Rendering += OnRendering;
        return done.Task;
    }

    /// <summary>Completes on the first frame on which the condition holds; fails after ten seconds.</summary>
    private static Task UntilAsync(Func<bool> condition)
    {
        var done = new TaskCompletionSource();
        var watch = Stopwatch.StartNew();
        void OnRendering(object? sender, object e)
        {
            if (condition())
            {
                CompositionTarget.Rendering -= OnRendering;
                done.TrySetResult();
            }
            else if (watch.Elapsed > TimeSpan.FromSeconds(10))
            {
                CompositionTarget.Rendering -= OnRendering;
                done.TrySetException(new TimeoutException("the list did not settle within ten seconds"));
            }
        }
        CompositionTarget.Rendering += OnRendering;
        return done.Task;
    }

    private static T? Descendant<T>(DependencyObject root)
        where T : DependencyObject
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(root); index++)
        {
            var child = VisualTreeHelper.GetChild(root, index);
            if (child is T found)
            {
                return found;
            }
            if (Descendant<T>(child) is { } deeper)
            {
                return deeper;
            }
        }
        return null;
    }
}
