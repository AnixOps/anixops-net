using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Microsoft.UI.Xaml.Navigation;
using Windows.Storage.Streams;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The extensions page: the plugins, HTTPS decryption (the switch, the root certificate, the domains and what decryption did),
/// the mappings, the traffic redirects and the phone capture's proxy credentials. It asks the core when it is opened, after every
/// change and every three seconds while it is shown; a card is drawn again only when what it shows changed, so a
/// menu or a focus is not taken from the person. What the core's answers mean is decided in
/// <see cref="Extensions"/>; this draws it.
/// </summary>
public sealed partial class ExtensionsPage : Page
{
    /// <summary>What the page works with.</summary>
    /// <param name="Strings">The interface language's wording.</param>
    /// <param name="Core">The window's link to the core.</param>
    /// <param name="Handle">The window's handle, for the file picker.</param>
    public sealed record Model(Strings Strings, CoreLink Core, Func<IntPtr> Handle, string Title);

    private static readonly TimeSpan AskPatience = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan ChangePatience = TimeSpan.FromSeconds(120);

    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(3) };
    private readonly Dictionary<string, string> drawn = [];
    private readonly Dictionary<string, StackPanel> cards = [];
    private readonly HashSet<string> expanded = [];
    private Strings strings = null!;
    private CoreLink? core;
    private Func<IntPtr> handle = () => IntPtr.Zero;
    private bool active;
    private bool drawing;
    private bool refreshing;
    private bool changing;
    private int era;

    // Why a read of the core failed in a way that stands (it refused, or answered in a shape this window cannot read: a core of
    // another version), and whether the page says so now.
    private string? readProblem;
    private bool readProblemShown;

    // What the core last said; null while it has not.
    private bool decrypting;
    private bool connected;
    private bool capturing;
    private ExtRoot? root;
    private string? fingerprint;
    private IReadOnlyList<ExtPlugin> plugins = System.Array.Empty<ExtPlugin>();
    private IReadOnlyList<ExtDomain> domains = System.Array.Empty<ExtDomain>();
    private IReadOnlyList<ExtHostResult> results = System.Array.Empty<ExtHostResult>();
    private IReadOnlyList<ExtMapping> mappings = System.Array.Empty<ExtMapping>();
    private IReadOnlyList<ExtRedirect> redirects = System.Array.Empty<ExtRedirect>();
    private ExtLanAuth? auth;
    private string? shareUrl;
    private ExtLanShare share = new(false, false, 8899, []);
    private string portText = "8899";
    private IReadOnlyList<string> setupSteps = System.Array.Empty<string>();
    private ToggleSwitch? decryptSwitch;

    public ExtensionsPage()
    {
        InitializeComponent();
        timer.Tick += async (_, _) => await RefreshAsync();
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
        handle = model.Handle;
        active = true;
        Heading.Text = strings[model.Title];
        core.Changed += OnCoreChanged;
        BuildCards();
        timer.Start();
        _ = RefreshAsync();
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

    private void OnCoreChanged(LinkStatus status) => DispatcherQueue.TryEnqueue(() =>
    {
        if (!active)
        {
            return;
        }
        if (!Connected)
        {
            era++;
            drawn.Clear();
        }
        _ = RefreshAsync();
    });

    // ---- asking the core

    private async Task<JsonElement?> AskAsync(string command, JsonElement? args = null, TimeSpan? patience = null)
    {
        if (core is null)
        {
            return null;
        }
        try
        {
            return await core.AskAsync(command, args, patience ?? AskPatience);
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            // A lost or slow link is said by the window itself; a core of another version stays, and the page says so.
            if (CoreCompat.Incompatible(error))
            {
                readProblem ??= CoreCompat.Reason(strings, error);
            }
            return null;
        }
    }

    /// <summary>Sends a change; the page then reads the core again. Null when it was taken, otherwise the core's words.</summary>
    private async Task<string?> ChangeAsync(string command, JsonElement? args = null)
    {
        if (core is null)
        {
            return null;
        }
        string? problem = null;
        changing = true;
        try
        {
            await core.AskAsync(command, args, ChangePatience);
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            problem = CoreCompat.Reason(strings, error);
        }
        finally
        {
            changing = false;
        }
        if (problem is not null)
        {
            // Controls still show what was refused: draw the cards again from the core.
            drawn.Clear();
        }
        await RefreshAsync();
        return problem;
    }

    /// <summary>A change made from the page itself: a refusal is said at the top of the page.</summary>
    private async Task ActAsync(string command, JsonElement? args = null)
    {
        var problem = await ChangeAsync(command, args);
        if (active)
        {
            Say(problem);
        }
    }

    private void Say(string? problem)
    {
        Problem.Severity = InfoBarSeverity.Error;
        Problem.Message = problem is null ? "" : strings.Format("extensions.failed", problem);
        Problem.IsOpen = problem is not null;
    }

    private async Task RefreshAsync()
    {
        if (!active || refreshing || changing || core is null)
        {
            return;
        }
        refreshing = true;
        var mine = era;
        try
        {
            if (!Connected)
            {
                connected = false;
                DrawAll();
                return;
            }
            readProblem = null;
            var snapshot = await AskAsync(Extensions.SnapshotCommand);
            var status = await AskAsync(Extensions.RootStatusCommand);
            var print = await AskAsync(Extensions.RootFingerprintCommand);
            var pluginList = await AskAsync(Extensions.PluginsCommand);
            var domainList = await AskAsync(Extensions.DomainsCommand);
            var resultList = await AskAsync(Extensions.ResultsCommand);
            var mappingList = await AskAsync(Extensions.MappingsCommand);
            var redirectList = await AskAsync(Extensions.RedirectsCommand);
            var environmentAnswers = await AskEnvironmentsAsync();
            var pluginRedirectList = await AskAsync(Extensions.PluginRedirectsCommand);
            var credentials = await AskAsync(Extensions.AuthCommand);
            var shareAnswer = await AskAsync(Extensions.ShareCommand);
            var capture = await AskAsync(Extensions.ControlCommand, Extensions.CaptureStatus());
            // Which steps are still to do is the core's to say (its decrypt_setup view); the page tells it what it knows.
            var setup = await AskAsync(Extensions.SetupCommand, Extensions.SetupArgs(
                snapshot is { } sn && Extensions.Connected(sn),
                status is { } st ? Extensions.ReadRoot(st).Trusted : null,
                snapshot is { } sd && Extensions.Decrypting(sd),
                domainList is { } dm ? Extensions.DecryptedDomains(Extensions.ReadDomains(dm)) : 0,
                capture is { } cp && Extensions.CaptureOn(cp)));
            if (active && mine == era && !changing)
            {
                // A read that stands refused is said at the top of the page, and taken back once the core answers again.
                if (readProblem is not null)
                {
                    Say(readProblem);
                    readProblemShown = true;
                }
                else if (readProblemShown)
                {
                    Say(null);
                    readProblemShown = false;
                }
            }
            if (!active || mine != era || changing)
            {
                return;
            }
            setupSteps = setup is { } steps ? Extensions.ReadSteps(steps) : setupSteps;
            if (snapshot is { } shot)
            {
                decrypting = Extensions.Decrypting(shot);
                connected = Extensions.Connected(shot);
            }
            root = status is { } s ? Extensions.ReadRoot(s) : root;
            fingerprint = print is { } p ? Extensions.ReadFingerprint(p) : null;
            plugins = pluginList is { } pl ? Extensions.ReadPlugins(pl) : plugins;
            domains = domainList is { } dl ? Extensions.ReadDomains(dl) : domains;
            results = resultList is { } rl ? Extensions.ReadResults(rl) : results;
            mappings = mappingList is { } ml ? Extensions.ReadMappings(ml) : mappings;
            redirects = redirectList is { } rd ? Extensions.ReadRedirects(rd) : redirects;
            TakeEnvironments(environmentAnswers);
            pluginRedirects = pluginRedirectList is { } pr ? Extensions.ReadPluginRedirects(pr) : pluginRedirects;
            auth = credentials is { } c ? Extensions.ReadAuth(c) : auth;
            capturing = capture is { } k && Extensions.CaptureOn(k);
            shareUrl = ReadShareUrl(shareAnswer);
            if (shareAnswer is { } shared)
            {
                share = Extensions.ReadShare(shared);
                // The field follows the share while it is on; while it is off it keeps what the person typed.
                if (share.Enabled || share.Running)
                {
                    portText = share.Port.ToString(System.Globalization.CultureInfo.InvariantCulture);
                }
            }
            // The share's counters change every poll; only what the page shows decides a redraw.
            var shareKey = string.Join('|', share.Enabled, share.Running, share.Port, string.Join(',', share.Addresses), shareUrl);
            DrawAll(snapshot?.GetRawText(), status?.GetRawText(), print?.GetRawText(), pluginList?.GetRawText(), domainList?.GetRawText(),
                resultList?.GetRawText(), mappingList?.GetRawText(), redirectList?.GetRawText() + pluginRedirectList?.GetRawText(), credentials?.GetRawText(), shareKey, capture?.GetRawText());
        }
        finally
        {
            refreshing = false;
        }
    }

    private static JsonElement ControlRequest(string command) =>
        JsonSerializer.SerializeToElement(new { request = new { cmd = command } });

    /// <summary>The setup page of a running share: its first address and port, or null.</summary>
    private static string? ReadShareUrl(JsonElement? answer)
    {
        if (answer is not { ValueKind: JsonValueKind.Object } share
            || !share.TryGetProperty("running", out var running) || running.ValueKind != JsonValueKind.True
            || !share.TryGetProperty("port", out var port) || !port.TryGetInt32(out var number)
            || !share.TryGetProperty("addresses", out var addresses) || addresses.ValueKind != JsonValueKind.Array)
        {
            return null;
        }
        foreach (var address in addresses.EnumerateArray())
        {
            if (address.ValueKind == JsonValueKind.String && address.GetString() is { Length: > 0 } text)
            {
                return "http://" + text + ":" + number + "/";
            }
        }
        return null;
    }

    // ---- drawing

    private void BuildCards()
    {
        foreach (var key in new[] { "plugins", "https", "setup", "domains", "results", "mappings", "environments", "environment-entries", "redirects", "phone" })
        {
            var inner = new StackPanel();
            var card = new Border { Child = inner, Style = (Style)Resources["ExtensionsCard"] };
            var title = new TextBlock { Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level2);
            var heading = new Grid { Margin = new Thickness(0, 12, 0, 0), ColumnSpacing = 8 };
            heading.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            heading.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            heading.Children.Add(title);
            var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            Grid.SetColumn(actions, 1);
            heading.Children.Add(actions);
            heading.Tag = (title, actions);
            Cards.Children.Add(heading);
            Cards.Children.Add(card);
            // What explains a card (a note, a picture) is under it, not in it: the card holds only its rows.
            var footer = new StackPanel { Visibility = Visibility.Collapsed };
            Cards.Children.Add(footer);
            footers[key] = footer;
            cards[key] = inner;
            frames[key] = card;
            headings[key] = heading;
        }
        DrawAll();
    }

    private readonly Dictionary<string, Grid> headings = [];
    // Each card's border, kept here: <c>Parent</c> is null until the page is in the live tree.
    private readonly Dictionary<string, Border> frames = [];
    private readonly Dictionary<string, StackPanel> footers = [];

    private void Foot(string key, params UIElement[] parts)
    {
        var footer = footers[key];
        footer.Children.Clear();
        foreach (var part in parts)
        {
            footer.Children.Add(part);
        }
        footer.Visibility = parts.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private bool Fresh(string key, params string?[] parts)
    {
        var signature = string.Join('\u001f', parts.Select(part => part ?? "∅"));
        if (drawn.TryGetValue(key, out var before) && before == signature)
        {
            return false;
        }
        drawn[key] = signature;
        return true;
    }

    private void DrawAll(string? snapshot = null, string? status = null, string? print = null, string? pluginList = null, string? domainList = null,
        string? resultList = null, string? mappingList = null, string? redirectList = null, string? credentials = null, string? share = null, string? capture = null)
    {
        if (cards.Count == 0)
        {
            return;
        }
        drawing = true;
        try
        {
            var summary = strings.Format("extensions.summary", plugins.Count, strings[decrypting ? "extensions.state.on" : "extensions.state.off"]);
            Summary.Text = connected || Connected ? summary : strings["extensions.empty.core"];
            var expandedKey = string.Join(',', expanded.Order());
            if (Fresh("plugins", pluginList, expandedKey)) { DrawPlugins(); }
            if (Fresh("https", snapshot is null ? "" : decrypting.ToString(), status, print, domainList is null ? "" : "d")) { DrawHttps(); }
            if (Fresh("setup", connected.ToString(), string.Join(",", setupSteps))) { DrawSetup(); }
            if (Fresh("domains", domainList, expandedKey)) { DrawDomains(); }
            if (Fresh("results", resultList, expandedKey)) { DrawResults(); }
            if (Fresh("mappings", mappingList, expandedKey)) { DrawMappings(); }
            DrawEnvironmentCards();
            if (Fresh("redirects", redirectList, expandedKey)) { DrawRedirects(); }
            if (Fresh("phone", credentials, share)) { _ = DrawPhoneAsync(); }
        }
        finally
        {
            drawing = false;
        }
    }

    // ---- small builders

    private static T Named<T>(T element, string id, string? name = null) where T : DependencyObject
    {
        AutomationProperties.SetAutomationId(element, id);
        if (name is not null)
        {
            AutomationProperties.SetName(element, name);
        }
        return element;
    }

    private static TextBlock Label(string text, bool secondary = false, bool single = true, double maxWidth = double.PositiveInfinity)
    {
        var block = new TextBlock
        {
            Text = text,
            VerticalAlignment = VerticalAlignment.Center,
            Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
        };
        if (secondary)
        {
            block.Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];
        }
        if (single)
        {
            // BodyTextBlockStyle wraps; a one-line value must not, or a long one (a fingerprint) breaks
            // into several lines and its first baseline leaves the name's.
            block.TextWrapping = TextWrapping.NoWrap;
            block.TextTrimming = TextTrimming.CharacterEllipsis;
        }
        if (!double.IsPositiveInfinity(maxWidth))
        {
            // A long value (a fingerprint) is cut, not given the room the name needs.
            block.MaxWidth = maxWidth;
            ToolTipService.SetToolTip(block, text);
        }
        return block;
    }

    private static Button TextButton(string text, string id, Action click, bool enabled = true)
    {
        var button = new Button { Content = text, IsEnabled = enabled, VerticalAlignment = VerticalAlignment.Center };
        Named(button, id, text);
        button.Click += (_, _) => click();
        return button;
    }

    private ToggleSwitch Switch(string name, string id, bool on, Action<bool> changed)
    {
        var toggle = new ToggleSwitch { MinWidth = 0, OffContent = "", OnContent = "", IsOn = on, VerticalAlignment = VerticalAlignment.Center };
        Named(toggle, id, name);
        toggle.Toggled += (_, _) =>
        {
            if (!drawing)
            {
                changed(toggle.IsOn);
            }
        };
        return toggle;
    }

    /// <summary>A line of a card: the name, then what stands at its end.</summary>
    private static Grid Row(UIElement start, params UIElement[] ends)
    {
        var row = new Grid { Padding = new Thickness(16, 10, 16, 10), ColumnSpacing = 12 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        UiGeometry.SetRole(row, "row");
        row.Children.Add(start);
        for (var index = 0; index < ends.Length; index++)
        {
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            Grid.SetColumn((FrameworkElement)ends[index], index + 1);
            row.Children.Add(ends[index]);
        }
        return row;
    }

    private static Rectangle Line()
    {
        var line = new Rectangle { Height = 1, Fill = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["DividerStrokeColorDefaultBrush"] };
        UiGeometry.SetRole(line, "separator");
        return line;
    }

    private void Fill(string key, string title, UIElement[] rows, params UIElement[] actions)
    {
        var heading = headings[key];
        var (block, strip) = ((TextBlock, StackPanel))heading.Tag;
        block.Text = title;
        strip.Children.Clear();
        foreach (var action in actions)
        {
            strip.Children.Add(action);
        }
        var inner = cards[key];
        inner.Children.Clear();
        var first = true;
        foreach (var row in rows)
        {
            if (!first)
            {
                inner.Children.Add(Line());
            }
            inner.Children.Add(row);
            first = false;
        }
    }

    /// <summary>The rows of a list as one named list, the first <see cref="Extensions.ListLimit"/> and a button for the rest.</summary>
    private UIElement ListOf(string key, string listId, string listName, IReadOnlyList<UIElement> items, string empty)
    {
        var list = new ListView();
        ReadOnlyList.Keep(list);
        Named(list, listId, listName);
        ScrollViewer.SetVerticalScrollMode(list, ScrollMode.Disabled);
        ScrollViewer.SetVerticalScrollBarVisibility(list, ScrollBarVisibility.Disabled);
        var all = expanded.Contains(key);
        var shown = all ? items.Count : Math.Min(items.Count, Extensions.ListLimit);
        for (var index = 0; index < shown; index++)
        {
            list.Items.Add(new ListViewItem { Content = items[index], Padding = new Thickness(0), HorizontalContentAlignment = HorizontalAlignment.Stretch, MinHeight = 0 });
        }
        if (items.Count == 0)
        {
            list.Items.Add(new ListViewItem { Content = Row(Label(empty, true)), Padding = new Thickness(0), IsEnabled = false, MinHeight = 0 });
        }
        var panel = new StackPanel();
        panel.Children.Add(list);
        if (items.Count > Extensions.ListLimit)
        {
            var more = new HyperlinkButton
            {
                Content = all ? strings["extensions.showing_all"] : strings.Format("extensions.more", items.Count - Extensions.ListLimit),
                Margin = new Thickness(8, 0, 0, 8),
            };
            Named(more, listId + ".More", (string)more.Content);
            more.Click += (_, _) =>
            {
                if (!expanded.Add(key))
                {
                    expanded.Remove(key);
                }
                DrawAll();
            };
            panel.Children.Add(more);
        }
        return panel;
    }

    private Button More(string what, string id, params (string Text, Action Click, bool Danger)[] items)
    {
        var button = new Button
        {
            Content = new FontIcon { Glyph = "" },
            Padding = new Thickness(0),
            Width = 36,
            Height = 32,
            Background = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["SubtleFillColorTransparentBrush"],
            BorderThickness = new Thickness(0),
            VerticalAlignment = VerticalAlignment.Center,
        };
        var name = strings.Format("extensions.row_more", what);
        Named(button, id, name);
        ToolTipService.SetToolTip(button, name);
        var menu = new MenuFlyout();
        foreach (var (text, click, _) in items)
        {
            var item = new MenuFlyoutItem { Text = text };
            item.Click += (_, _) => click();
            menu.Items.Add(item);
        }
        UiLanguage.Apply(menu, strings.Language);
        button.Flyout = menu;
        return button;
    }

    // ---- the cards

    private void DrawPlugins()
    {
        var items = plugins.Select<ExtPlugin, UIElement>(plugin =>
        {
            var name = Label(plugin.Name);
            var level = Label(strings[Extensions.LevelWording(plugin.Level)], plugin.Level is not ("none" or "unsupported"));
            return Row(
                name,
                Label(Extensions.DomainsText(strings, plugin.Hostnames), true),
                level,
                Switch(strings.Format("extensions.toggle", plugin.Name), "Extensions.Plugin.Enabled." + plugin.Id, plugin.Enabled,
                    on => _ = SwitchPluginAsync(plugin, on)),
                More(plugin.Name, "Extensions.Plugin.More." + plugin.Id,
                    (strings["extensions.menu.view"], () => _ = ShowPluginAsync(plugin), false),
                    (strings["extensions.menu.delete"], () => _ = RemovePluginAsync(plugin), true)));
        }).ToList();
        Fill("plugins", strings["extensions.plugins"], [ListOf("plugins", "Extensions.Plugins", strings["extensions.plugins"], items, strings["extensions.plugin.empty"])],
            TextButton(strings["extensions.plugin_import"], "Extensions.PluginImport", () => _ = ImportPluginAsync(), Connected));
    }

    private void DrawHttps()
    {
        decryptSwitch = Switch(strings["extensions.decrypt"], "Extensions.Decrypt", decrypting, on => _ = ToggleDecryptAsync(on));
        decryptSwitch.IsEnabled = Connected;
        var generated = root?.Generated ?? false;
        var trusted = root?.Trusted ?? false;
        var rootText = root is null ? strings["extensions.root.unknown"] : !generated ? strings["extensions.root.missing"] : strings[trusted ? "extensions.root.trusted" : "extensions.root.untrusted"];
        var rootRow = Row(
            Label(strings["extensions.root_status"]),
            Named(Label(rootText, true), "Extensions.RootStatus"),
            TextButton(strings["extensions.root_trust"], "Extensions.RootTrust", () => _ = ActAsync(Extensions.RootTrustCommand), Connected && !trusted),
            TextButton(strings["extensions.root_remove"], "Extensions.RootRemove", () => _ = ActAsync(Extensions.RootRemoveCommand), Connected && trusted));
        var customRow = Row(
            Label(strings["extensions.custom_root_fingerprint"]),
            Named(Label(fingerprint ?? "—", true, maxWidth: 280), "Extensions.CustomRootFingerprint", fingerprint ?? "—"),
            TextButton(strings["extensions.custom_root_import"], "Extensions.CustomRootImport", () => _ = ImportRootAsync(), Connected));
        var installed = root?.Trusted ?? false;
        var certRow = Row(
            Label(strings["extensions.cert"]),
            Named(Label(strings[installed ? "extensions.cert.installed" : "extensions.cert.not_installed"], true), "Extensions.CertStatus"),
            TextButton(strings["extensions.cert_install"], "Extensions.CertInstall", () => _ = ActAsync(Extensions.CertInstallCommand), Connected && !installed),
            TextButton(strings["extensions.cert_remove"], "Extensions.CertRemove", () => _ = RemoveCertificateAsync(), Connected && installed && root?.Thumbprint is not null));
        var note = new TextBlock
        {
            Text = strings["extensions.decrypt.note"] + " " + strings["extensions.root.note"],
            Margin = new Thickness(16, 4, 16, 12),
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
            Style = (Style)Application.Current.Resources["OpticalCaptionTextStyle"],
            TextWrapping = TextWrapping.Wrap,
        };
        Named(note, "Extensions.DecryptNote");
        Fill("https", strings["extensions.decrypt.section"], [Row(Label(strings["extensions.decrypt"]), decryptSwitch), rootRow, certRow, customRow]);
        Foot("https", note);
    }

    private void DrawSetup()
    {
        // While the core does not answer there is no view to read: the first step is to connect.
        IReadOnlyList<string> steps = connected ? setupSteps : new[] { "connect" };
        var text = steps.Count == 0
            ? strings["extensions.setup.ready"]
            : string.Join("\n", steps.Select((step, index) => (index + 1) + ". " + strings[Extensions.StepWording(step)]));
        var block = new TextBlock
        {
            Text = text,
            Margin = new Thickness(16, 12, 16, 12),
            Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
            TextWrapping = TextWrapping.Wrap,
        };
        Named(block, "Extensions.DebugSetup");
        Fill("setup", strings["extensions.debug_setup"], [block]);
    }

    private void DrawDomains()
    {
        var items = domains.Select<ExtDomain, UIElement>(domain => Row(
            Label(domain.Pattern),
            Label(Extensions.DomainKind(strings, domain), true),
            Switch(strings.Format("extensions.toggle", domain.Pattern), "Extensions.Domain.Enabled." + domain.Pattern, domain.Enabled,
                on => _ = ActAsync(Extensions.DomainEnabledCommand, Extensions.DomainEnabled(domain.Pattern, on))),
            More(domain.Pattern, "Extensions.Domain.More." + domain.Pattern,
                (strings["extensions.menu.edit"], () => _ = EditDomainAsync(domain), false),
                (strings["extensions.menu.delete"], () => _ = RemoveDomainAsync(domain), true)))).ToList();
        Fill("domains", strings["extensions.decrypt_hosts"], [ListOf("domains", "Extensions.DecryptHosts", strings["extensions.decrypt_hosts"], items, strings["extensions.domain.empty"])],
            TextButton(strings["extensions.decrypt_host_add"], "Extensions.DecryptHostAdd", () => _ = EditDomainAsync(null), Connected));
    }

    private void DrawResults()
    {
        var items = results.Select<ExtHostResult, UIElement>(result =>
        {
            var failure = result.LastFailure is { Length: > 0 } reason && result.Failed > 0
                ? Label(strings.Format("extensions.result.reason", reason), true)
                : Label("", true);
            return Row(Label(result.Host), failure, Label(Extensions.ResultText(strings, result), true));
        }).ToList();
        Fill("results", strings["extensions.decrypt_results"], [ListOf("results", "Extensions.DecryptResults", strings["extensions.decrypt_results"], items, strings["extensions.results.empty"])],
            TextButton(strings["extensions.decrypt_results_clear"], "Extensions.DecryptResultsClear", () => _ = ActAsync(Extensions.ClearResultsCommand), Connected && results.Count > 0));
    }

    private void DrawMappings()
    {
        var items = mappings.Select<ExtMapping, UIElement>(mapping =>
        {
            var title = mapping.Name.Length > 0 ? mapping.Name : mapping.Pattern;
            return Row(
                Label(title),
                Label(strings[mapping.Kind == "remote" ? "extensions.mapping.remote" : "extensions.mapping.local"], true),
                Switch(strings.Format("extensions.toggle", title), "Extensions.Mapping.Enabled." + mapping.Id, mapping.Enabled,
                    on => _ = ActAsync(Extensions.SaveMappingCommand, Extensions.SaveMapping(mapping with { Enabled = on }))),
                More(title, "Extensions.Mapping.More." + mapping.Id,
                    (strings["extensions.menu.edit"], () => _ = EditMappingAsync(mapping), false),
                    (strings["extensions.menu.delete"], () => _ = RemoveMappingAsync(mapping, title), true)));
        }).ToList();
        var add = new Button { Content = strings["extensions.mapping_add"], IsEnabled = Connected, VerticalAlignment = VerticalAlignment.Center };
        Named(add, "Extensions.MappingAdd", strings["extensions.mapping_add"]);
        var menu = new MenuFlyout();
        foreach (var kind in new[] { "local", "remote" })
        {
            var item = new MenuFlyoutItem { Text = strings["extensions.mapping." + kind] };
            var chosen = kind;
            item.Click += (_, _) => _ = EditMappingAsync(new ExtMapping("", "", true, chosen, "url", "https://", 200, chosen == "remote" ? "https://" : "", [], ""));
            menu.Items.Add(item);
        }
        UiLanguage.Apply(menu, strings.Language);
        add.Flyout = menu;
        Fill("mappings", strings["extensions.mappings"], [ListOf("mappings", "Extensions.Mappings", strings["extensions.mappings"], items, strings["extensions.mapping.empty"])], add);
    }

    private void DrawRedirects()
    {
        var items = redirects.Select<ExtRedirect, UIElement>(redirect =>
        {
            var title = redirect.HasDraft ? redirect.Source + " → " + redirect.Target : redirect.Match + " → " + redirect.Target;
            var menu = new List<(string Text, Action Click, bool Danger)>();
            if (redirect.HasDraft)
            {
                menu.Add((strings["extensions.menu.edit"], () => _ = EditRedirectAsync(redirect), false));
            }
            menu.Add((strings["extensions.menu.delete"], () => _ = RemoveRedirectAsync(redirect, title), true));
            return Row(
                Label(title),
                Switch(strings.Format("extensions.toggle", title), "Extensions.Redirect.Enabled." + redirect.Id, redirect.Enabled,
                    on => _ = ActAsync(Extensions.SaveRedirectsCommand, Extensions.SaveRedirects(redirects.Select(entry => entry.Id == redirect.Id ? entry with { Enabled = on } : entry)))),
                More(title, "Extensions.Redirect.More." + redirect.Id, menu.ToArray()));
        }).Concat(PluginRedirectRows()).ToList();
        Fill("redirects", strings["extensions.redirects"], [ListOf("redirects", "Extensions.Redirects", strings["extensions.redirects"], items, strings["extensions.redirect.empty"])],
            TextButton(strings["extensions.redirect_add"], "Extensions.RedirectAdd", () => _ = EditRedirectAsync(null), Connected));
    }

    private async Task DrawPhoneAsync()
    {
        var credentials = auth;
        var required = Switch(strings["extensions.lan_auth_required"], "Extensions.LanAuthRequired", credentials?.Required ?? true, on => _ = ActAsync(Extensions.AuthRequiredCommand, Extensions.Required(on)));
        required.IsEnabled = Connected && credentials is not null;
        var user = Named(Label(credentials?.Username ?? "—", true), "Extensions.LanAuthUser");
        var password = Named(Label(credentials?.Password ?? "—", true), "Extensions.LanAuthPassword");
        user.IsTextSelectionEnabled = true;
        password.IsTextSelectionEnabled = true;
        var shareSwitch = Switch(strings["extensions.lan_share"], "Extensions.LanShare", share.Enabled, on => _ = ToggleShareAsync(on));
        shareSwitch.IsEnabled = Connected;
        var portBox = new TextBox { Text = portText, Width = 96, TextAlignment = TextAlignment.Right, VerticalAlignment = VerticalAlignment.Center, MaxLength = 5 };
        Named(portBox, "Extensions.LanPort", strings["extensions.lan_port"]);
        portBox.IsEnabled = Connected;
        portBox.TextChanged += (_, _) => portText = portBox.Text;
        portBox.KeyDown += (_, key) =>
        {
            if (key.Key == Windows.System.VirtualKey.Enter)
            {
                _ = ChangePortAsync();
            }
        };
        portBox.LostFocus += (_, _) => _ = ChangePortAsync();
        var address = Extensions.ShareAddress(share);
        var rows = new List<UIElement>
        {
            Row(Label(strings["extensions.lan_share"]), shareSwitch),
            Row(Label(strings["extensions.lan_port"]), portBox),
        };
        if (address is not null)
        {
            var shown = Named(Label(address, true), "Extensions.LanShareAddress");
            shown.IsTextSelectionEnabled = true;
            rows.Add(Row(Label(strings["extensions.lan_share.address"]), shown));
        }
        else if (share.Running)
        {
            rows.Add(Row(Label(strings["extensions.lan_share.no_address"], true, false)));
        }
        else if (share.Enabled)
        {
            rows.Add(Row(Label(strings["extensions.lan_share.waiting"], true, false)));
        }
        rows.AddRange(new UIElement[]
        {
            Row(Label(strings["extensions.lan_auth_required"]), required),
            Row(Label(strings["extensions.lan_auth_user"]), user),
            Row(Label(strings["extensions.lan_auth_password"]), password),
        });
        var note = (credentials is { Required: false } ? strings["extensions.lan_auth.open"] : strings["extensions.phone.note"]);
        var noteText = new TextBlock
        {
            Text = note,
            Margin = new Thickness(16, 8, 16, 8),
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
            Style = (Style)Application.Current.Resources["OpticalCaptionTextStyle"],
            TextWrapping = TextWrapping.Wrap,
        };
        var foot = new List<UIElement> { noteText };
        var qr = new Microsoft.UI.Xaml.Controls.Image { Width = 160, Height = 160, HorizontalAlignment = Microsoft.UI.Xaml.HorizontalAlignment.Left, Margin = new Thickness(16, 8, 16, 12) };
        var idle = Label(strings["extensions.phone_qr.idle"], true, false);
        idle.Margin = new Thickness(16, 8, 16, 12);
        idle.TextWrapping = TextWrapping.Wrap;
        var svg = shareUrl is null ? null : await AskAsync(Extensions.QrCommand, Extensions.QrText(shareUrl));
        if (svg is { ValueKind: JsonValueKind.String } text && text.GetString() is { Length: > 0 } markup && await TryShowAsync(qr, markup))
        {
            Named(qr, "Extensions.PhoneQr", strings["extensions.phone_qr"]);
            foot.Add(qr);
        }
        else
        {
            Named(idle, "Extensions.PhoneQr");
            foot.Add(idle);
        }
        Fill("phone", strings["extensions.phone"], rows.ToArray(),
            TextButton(strings["extensions.lan_auth_copy"], "Extensions.LanAuthCopy", () => CopyCredentials(), credentials is not null),
            TextButton(strings["extensions.lan_auth_regenerate"], "Extensions.LanAuthRegenerate", () => _ = RegenerateAsync(), Connected && credentials is not null));
        Foot("phone", foot.ToArray());
    }

    private static async Task<bool> TryShowAsync(Microsoft.UI.Xaml.Controls.Image image, string svg)
    {
        try
        {
            using var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream))
            {
                writer.WriteString(svg);
                await writer.StoreAsync();
                writer.DetachStream();
            }
            stream.Seek(0);
            var source = new SvgImageSource();
            await source.SetSourceAsync(stream);
            image.Source = source;
            return true;
        }
        catch (Exception error) when (error is InvalidOperationException or System.Runtime.InteropServices.COMException or ArgumentException)
        {
            return false;
        }
    }

    // ---- actions

    private async Task ToggleDecryptAsync(bool on)
    {
        if (on && !await ExtensionsDialogs.ConsentAsync(strings, XamlRoot, ActualTheme))
        {
            drawing = true;
            decryptSwitch!.IsOn = false;
            drawing = false;
            return;
        }
        await ActAsync(on ? Extensions.EnableCommand : Extensions.DisableCommand);
    }

    /// <summary>The switch of the phone capture: the core keeps it, opens the port on the network only while it is on and always asks phones for the password it keeps.</summary>
    private async Task ToggleShareAsync(bool on)
    {
        if (!on)
        {
            await ActAsync(Extensions.StopShareCommand);
            return;
        }
        if (Extensions.ParsePort(portText) is not { } port)
        {
            Say(strings["extensions.lan_share.port_invalid"]);
            // The switch goes back to what the core holds.
            drawn.Remove("phone");
            await RefreshAsync();
            return;
        }
        await ActAsync(Extensions.StartShareCommand, Extensions.SharePort(port));
    }

    /// <summary>A new port while the share is on starts it again there; while it is off the port is only kept for the switch.</summary>
    private async Task ChangePortAsync()
    {
        if (!share.Enabled || Extensions.ParsePort(portText) is not { } port || port == share.Port)
        {
            return;
        }
        await ActAsync(Extensions.StartShareCommand, Extensions.SharePort(port));
    }

    private void CopyCredentials()
    {
        if (auth is null)
        {
            return;
        }
        var data = new Windows.ApplicationModel.DataTransfer.DataPackage();
        data.SetText(Extensions.AuthLine(auth));
        Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(data);
    }

    private async Task RemoveCertificateAsync()
    {
        if (root?.Thumbprint is not { } thumbprint)
        {
            return;
        }
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings["extensions.cert.remove_title"], strings["extensions.cert.remove_body"],
                strings["extensions.cert_remove"], true, "Extensions.CertRemove.Dialog"))
        {
            await ActAsync(Extensions.CertRemoveCommand, Extensions.Thumbprint(thumbprint));
        }
    }

    private async Task RegenerateAsync()
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings["extensions.lan_auth.regenerate_title"], strings["extensions.lan_auth.regenerate_body"],
                strings["extensions.confirm.regenerate"], false, "Extensions.Regenerate.Dialog"))
        {
            await ActAsync(Extensions.RegenerateAuthCommand);
        }
    }

    private async Task RemovePluginAsync(ExtPlugin plugin)
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings.Format("extensions.plugin.remove_title", plugin.Name), strings["extensions.plugin.remove_body"],
                strings["extensions.confirm.delete"], true, "Extensions.PluginRemove.Dialog"))
        {
            await ActAsync(Extensions.RemovePluginCommand, Extensions.Id(plugin.Id));
        }
    }

    private async Task RemoveDomainAsync(ExtDomain domain)
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings.Format("extensions.domain.remove_title", domain.Pattern), null,
                strings["extensions.confirm.delete"], true, "Extensions.DomainRemove.Dialog"))
        {
            await ActAsync(Extensions.RemoveDomainCommand, Extensions.RemoveDomain(domain.Pattern));
        }
    }

    private async Task RemoveMappingAsync(ExtMapping mapping, string title)
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings.Format("extensions.mapping.remove_title", title), null,
                strings["extensions.confirm.delete"], true, "Extensions.MappingRemove.Dialog"))
        {
            await ActAsync(Extensions.RemoveMappingCommand, Extensions.Id(mapping.Id));
        }
    }

    private async Task RemoveRedirectAsync(ExtRedirect redirect, string title)
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings.Format("extensions.redirect.remove_title", title), null,
                strings["extensions.confirm.delete"], true, "Extensions.RedirectRemove.Dialog"))
        {
            await ActAsync(Extensions.SaveRedirectsCommand, Extensions.SaveRedirects(redirects.Where(entry => entry.Id != redirect.Id)));
        }
    }
}
