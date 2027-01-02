using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Navigation;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The rules page: my rules (a table with an inspector, hit counts and what importing left out), rule sets, data (data lists and
/// device names) and DNS. The core holds everything and says what it accepts; this asks for it every few seconds while the page is
/// shown, draws the answers and sends the user's changes. A refusal is shown in the core's words and the controls go back to what
/// the core holds. What the answers mean is decided in <see cref="RuleCommands"/>.
/// </summary>
public sealed partial class RulesPage : Page
{
    /// <summary>What the page works with.</summary>
    /// <param name="Strings">The interface language's wording.</param>
    /// <param name="Core">The window's link to the core.</param>
    /// <param name="Demo">Made-up answers instead of the core's (<c>--demo-rules</c>).</param>
    /// <param name="Tab">The tab to open on (<c>--rules-tab</c>), or null for my rules.</param>
    public sealed record Model(Strings Strings, CoreLink Core, bool Demo = false, string? Tab = null);

    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(3) };
    private Strings? strings;
    private CoreLink? core;
    private bool demo;
    private bool active;

    // While the page itself sets controls, what they report is not the user's change.
    private bool drawing;
    private bool refreshing;
    // The save that is out, and how many were begun. Changes are made one at a time: on the document and version the one
    // before left behind.
    private Task pendingSave = Task.CompletedTask;
    private int saves;

    private RulesTab tab = RulesTab.Mine;
    private bool inspectorOpen = true;
    private string filter = "";
    private int? selected;
    private string inspected = "";
    private DialogLife? shown;

    // What the core last said.
    private RuleDocument document = RuleDocument.Parse("");
    private bool haveRules;
    // The version of the saved rules the document was read at, sent back with a change.
    private string? version;
    private RuleHits? hits;
    private IReadOnlyList<string> warnings = Array.Empty<string>();
    private RuleSets sets = RuleSets.Empty;
    private IReadOnlyList<DataList> dataLists = Array.Empty<DataList>();
    private IReadOnlyList<DeviceName> devices = Array.Empty<DeviceName>();
    private DnsPreset preset = DnsPreset.System;
    private NetworkMode? network;
    private bool routingChanging;
    private CustomDns dns = CustomDns.Empty;
    private bool dnsLoaded;

    // Why the last read or change did not work, per place.
    private string? trouble;
    private string? ruleError;
    private string? setsError;
    private string? dataError;
    private string? dnsError;
    private bool dnsSaved;

    // What the lists show now, so that an unchanged answer does not rebuild them (and lose the selection and scrolling).
    private IReadOnlyList<RuleRow> ruleRows = Array.Empty<RuleRow>();
    private IReadOnlyList<HitRow> hitRows = Array.Empty<HitRow>();
    private IReadOnlyList<RuleSetRow> setRows = Array.Empty<RuleSetRow>();
    private IReadOnlyList<PairRow> dataRows = Array.Empty<PairRow>();
    private IReadOnlyList<PairRow> deviceRows = Array.Empty<PairRow>();

    public RulesPage()
    {
        InitializeComponent();
        foreach (var list in new[] { HitList, SetList, DataTable, DeviceTable })
        {
            ReadOnlyList.Keep(list);
        }
        timer.Tick += async (_, _) => await RefreshAsync();
        Unloaded += (_, _) => Leave();
    }

    private Strings S => strings ?? throw new InvalidOperationException("the page has no wording yet");

    private bool Saving => !pendingSave.IsCompleted;

    private bool Connected => demo || core?.Status.State == LinkState.Connected;

    private ulong NowMs => demo ? 180_001UL : (ulong)DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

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
        tab = RuleCommands.TabFromId(model.Tab) ?? RulesTab.Mine;
        active = true;
        Word();
        core.Changed += OnCoreChanged;
        Draw();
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
        // A dialog does not outlive the page it is over.
        shown?.Hide();
    }

    private void OnCoreChanged(LinkStatus status) => DispatcherQueue.TryEnqueue(() =>
    {
        if (!active)
        {
            return;
        }
        if (!Connected)
        {
            // What a core that is gone said last is not what the one that comes back will say.
            hits = null;
            dnsLoaded = false;
        }
        Draw();
        _ = RefreshAsync();
    });

    // The wording of everything that does not change.
    private void Word()
    {
        var s = S;
        Heading.Text = s["nav.rules"];
        SetName(AddButton, s["rules.add"]);
        SetName(TestButton, s["rules.test"]);
        SetName(EditButton, s["rules.my_edit"]);
        SetName(ClearButton, s["rules.hits_clear"]);
        SetName(InspectorButton, s["rules.inspector"]);
        SetName(UpdateButton, s["rules.rule_sets_update"]);
        DataAddButton.Content = s["rules.data_list_add"];
        DeviceAddButton.Content = s["rules.device_add"];
        SetName(DataAddButton, s["rules.data_list_add"]);
        SetName(DeviceAddButton, s["rules.device_add"]);
        SearchBox.PlaceholderText = s["rules.search"];
        AutomationProperties.SetName(SearchBox, s["rules.search"]);
        AutomationProperties.SetName(Tabs, s["rules.tabs"]);
        foreach (var (button, which) in TabButtons())
        {
            button.Text = s[RuleCommands.TabWording(which)];
            AutomationProperties.SetName(button, s[RuleCommands.TabWording(which)]);
        }

        // My rules.
        ColEnabled.Text = s["rules.col.enabled"];
        ColKind.Text = s["rules.col.kind"];
        ColValue.Text = s["rules.col.value"];
        ColPolicy.Text = s["rules.col.policy"];
        ColHits.Text = s["rules.col.hits"];
        AutomationProperties.SetName(RuleList, s["rules.list"]);
        AutomationProperties.SetName(HitList, s["rules.hits"]);
        HitsTitle.Text = s["rules.hits.title"];
        WarningsTitle.Text = s["rules.import_warnings"];
        InspectorHint.Text = s["rules.inspector.none"];
        KindLabel.Text = s["rules.field.kind"];
        ValueLabel.Text = s["rules.field.value"];
        PolicyLabel.Text = s["rules.field.policy"];
        NoResolveLabel.Text = s["rules.field.no_resolve"];
        StatHitsLabel.Text = s["rules.stat.hits"];
        StatLastLabel.Text = s["rules.stat.last"];
        AutomationProperties.SetName(KindBox, s["rules.field.kind"]);
        AutomationProperties.SetName(ValueBox, s["rules.field.value"]);
        AutomationProperties.SetName(PolicyBox, s["rules.field.policy"]);
        AutomationProperties.SetName(NoResolveSwitch, s["rules.field.no_resolve"]);
        RemoveButton.Content = s["rules.remove"];
        AutomationProperties.SetName(RemoveButton, s["rules.remove"]);
        drawing = true;
        foreach (var kind in RuleCommands.Kinds)
        {
            KindBox.Items.Add(kind);
        }
        foreach (var policy in RuleCommands.Policies)
        {
            PolicyBox.Items.Add(policy);
        }
        drawing = false;

        // Rule sets.
        SetColName.Text = s["rules.col.name"];
        SetColSource.Text = s["rules.col.source"];
        SetColEntries.Text = s["rules.col.entries"];
        SetColUpdated.Text = s["rules.col.updated"];
        SetColStatus.Text = s["rules.col.status"];
        AutomationProperties.SetName(SetList, s["rules.rule_sets"]);
        SetsEmpty.Text = s["rules.empty.sets"];

        // Data.
        DataHeading.Text = s["rules.data_lists"];
        DataNote.Text = s["rules.data_lists.note"];
        DataEmpty.Text = s["rules.empty.data"];
        DevicesHeading.Text = s["rules.device_names"];
        DevicesNote.Text = s["rules.device_names.note"];
        DevicesEmpty.Text = s["rules.empty.devices"];
        AutomationProperties.SetLabeledBy(DataTable, DataHeading);
        AutomationProperties.SetLabeledBy(DeviceTable, DevicesHeading);

        // The routing mode, on every tab.
        RoutingLabel.Text = s["rules.routing_mode"];
        AutomationProperties.SetName(RoutingChoices, s["rules.routing_mode"]);
        foreach (var (item, mode) in RoutingButtons())
        {
            item.Content = s[NetworkMode.WordingId(mode)];
            AutomationProperties.SetName(item, s[NetworkMode.WordingId(mode)]);
        }

        // DNS.
        DnsHeading.Text = s["rules.dns_preset"];
        AutomationProperties.SetLabeledBy(PresetChoices, DnsHeading);
        foreach (var (button, which) in PresetButtons())
        {
            button.Content = s[RuleCommands.Wording(which)];
            AutomationProperties.SetName(button, s[RuleCommands.Wording(which)]);
        }
        CustomHeading.Text = s["rules.custom_dns"];
        CustomNote.Text = s["rules.custom_dns.note"];
        AutomationProperties.SetLabeledBy(ServersBox, CustomHeading);
        DnsRulesBox.Header = s["rules.custom_dns.rules"];
        AutomationProperties.SetName(DnsRulesBox, s["rules.custom_dns.rules"]);
        HostsBox.Header = s["rules.custom_dns.hosts"];
        AutomationProperties.SetName(HostsBox, s["rules.custom_dns.hosts"]);
        FakeIpLabel.Text = s["rules.fake_ip"];
        AutomationProperties.SetName(FakeIpSwitch, s["rules.fake_ip"]);
        FakeIpNote.Text = s["rules.fake_ip.note"];
        DnsSaveButton.Content = s["rules.custom_dns_save"];
        AutomationProperties.SetName(DnsSaveButton, s["rules.custom_dns_save"]);
        DnsSaved.Text = s["rules.saved"];
    }

    private void SetName(Control control, string text)
    {
        AutomationProperties.SetName(control, text);
        ToolTipService.SetToolTip(control, text);
    }

    private (ListViewItem Button, RoutingMode Mode)[] RoutingButtons() =>
        [(RoutingRule, RoutingMode.Rule), (RoutingGlobal, RoutingMode.Global), (RoutingDirect, RoutingMode.Direct)];

    private (SelectorBarItem Button, RulesTab Tab)[] TabButtons() =>
        [(TabMine, RulesTab.Mine), (TabSets, RulesTab.Sets), (TabData, RulesTab.Data), (TabDns, RulesTab.Dns)];

    private (ListViewItem Button, DnsPreset Preset)[] PresetButtons() =>
        [(PresetSystem, DnsPreset.System), (PresetEncrypted, DnsPreset.Encrypted), (PresetCustom, DnsPreset.Custom)];

    private static bool Failed(Exception error) =>
        error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException;

    private async Task<JsonElement> AskAsync(string command, JsonElement? args = null)
    {
        if (demo)
        {
            return RuleCommands.Demo.Answer(command, args ?? RuleCommands.NoArgs);
        }
        if (core is null)
        {
            throw new ObjectDisposedException(nameof(RulesPage));
        }
        return await core.AskAsync(command, args, RuleCommands.Patience);
    }

    /// <summary>Sends a change; null when the core took it, otherwise why not (its own words when it refused).</summary>
    private async Task<string?> SendAsync(string command, JsonElement args)
    {
        try
        {
            await AskAsync(command, args);
            return null;
        }
        catch (RefusedException refused)
        {
            return refused.Message;
        }
        catch (Exception error) when (Failed(error))
        {
            return S["rules.unavailable"];
        }
    }

    /// <summary>The refusal of saving the DNS settings in the interface language; null when the core took them.</summary>
    private string? SavedDnsFailure(string? refusal) => refusal is null ? null : RuleCommands.DnsFailureText(S, refusal);

    private string? ReadProblem(Exception error) => error is RefusedException ? error.Message : S["rules.unavailable"];

    /// <summary>Asks the core for what the shown tab needs and keeps the answers.</summary>
    private async Task RefreshAsync()
    {
        if (!active || refreshing || Saving)
        {
            return;
        }
        refreshing = true;
        var asked = tab;
        try
        {
            if (!Connected)
            {
                trouble = S["rules.unavailable"];
                return;
            }
            trouble = null;
            await ReadNetworkAsync();
            switch (asked)
            {
                case RulesTab.Mine:
                    await ReadMineAsync();
                    break;
                case RulesTab.Sets:
                    try
                    {
                        sets = RuleSets.Read(await AskAsync(RuleCommands.RuntimeControl, RuleSets.Request));
                    }
                    catch (Exception error) when (Failed(error))
                    {
                        // Without an engine there are no rule sets; the page says so in its empty state.
                        sets = RuleSets.Empty;
                    }
                    break;
                case RulesTab.Data:
                    try
                    {
                        dataLists = RuleCommands.ReadDataLists(await AskAsync(RuleCommands.DataSources));
                        devices = RuleCommands.ReadDevices(await AskAsync(RuleCommands.Devices));
                    }
                    catch (Exception error) when (Failed(error))
                    {
                        trouble = ReadProblem(error);
                    }
                    break;
                case RulesTab.Dns:
                    try
                    {
                        preset = RuleCommands.ReadPreset(await AskAsync(RuleCommands.Snapshot));
                        if (!dnsLoaded)
                        {
                            dns = CustomDns.Read(await AskAsync(RuleCommands.CustomDnsCommand));
                            dnsLoaded = true;
                            DrawDnsText();
                        }
                    }
                    catch (Exception error) when (Failed(error))
                    {
                        trouble = ReadProblem(error);
                    }
                    break;
            }
        }
        finally
        {
            refreshing = false;
            if (active)
            {
                Draw();
            }
        }
    }

    /// <summary>Asks the core which routing mode it uses; while a change of it is out, the answer would be the old one.</summary>
    private async Task ReadNetworkAsync()
    {
        if (routingChanging)
        {
            return;
        }
        try
        {
            network = NetworkMode.Read(await AskAsync(NetworkMode.Command));
        }
        catch (Exception error) when (Failed(error))
        {
            network = null;
        }
    }

    // The rules, their version, what importing left out and the hit counts are kept together, after the last answer: a
    // change made while they are read must not meet a document of one time and a version of another.
    private async Task ReadMineAsync()
    {
        var begun = saves;
        RuleDocument read;
        string? readVersion;
        try
        {
            var mine = await AskAsync(RuleCommands.MyRules);
            read = RuleDocument.Parse(RuleCommands.ReadText(mine));
            readVersion = RuleCommands.ReadVersion(mine);
        }
        catch (Exception error) when (Failed(error))
        {
            trouble = ReadProblem(error);
            return;
        }
        IReadOnlyList<string> readWarnings = Array.Empty<string>();
        try
        {
            readWarnings = RuleCommands.ReadWarnings(await AskAsync(RuleCommands.RoutingWarnings));
        }
        catch (Exception error) when (Failed(error))
        {
            // Nothing to warn of without an answer.
        }
        RuleHits? readHits = null;
        try
        {
            readHits = RuleHits.Read(await AskAsync(RuleCommands.RuntimeControl, RuleHits.Request));
        }
        catch (Exception error) when (Failed(error))
        {
            // Hit counts need a running engine.
        }
        // A save begun meanwhile makes these answers old.
        if (begun != saves)
        {
            return;
        }
        document = read;
        version = readVersion;
        haveRules = true;
        warnings = readWarnings;
        hits = readHits;
        Draw();
    }

    // ---- Drawing ----

    private void Draw()
    {
        if (!active || strings is null)
        {
            return;
        }
        var wasDrawing = drawing;
        drawing = true;
        try
        {
            var mine = tab == RulesTab.Mine;
            MinePane.Visibility = Show(mine);
            SetsPane.Visibility = Show(tab == RulesTab.Sets);
            DataPane.Visibility = Show(tab == RulesTab.Data);
            DnsPane.Visibility = Show(tab == RulesTab.Dns);
            SearchBox.Visibility = Show(mine);
            AddButton.Visibility = Show(mine);
            TestButton.Visibility = Show(mine);
            EditButton.Visibility = Show(mine);
            ClearButton.Visibility = Show(mine);
            InspectorButton.Visibility = Show(mine);
            UpdateButton.Visibility = Show(tab == RulesTab.Sets);
            foreach (var (button, which) in TabButtons())
            {
                if (which == tab && Tabs.SelectedItem != button)
                {
                    Tabs.SelectedItem = button;
                }
            }
            TroubleText.Text = trouble ?? "";
            TroubleText.Visibility = Show(trouble is not null);
            UpdateButton.IsEnabled = Connected;
            if (!routingChanging)
            {
                RoutingChoices.SelectedIndex = network is { } known ? NetworkMode.Modes.ToList().IndexOf(known.Routing) : -1;
            }
            RoutingChoices.IsEnabled = Connected && network is not null && !routingChanging;
            switch (tab)
            {
                case RulesTab.Mine:
                    DrawMine();
                    break;
                case RulesTab.Sets:
                    DrawSets();
                    break;
                case RulesTab.Data:
                    DrawData();
                    break;
                default:
                    DrawDns();
                    break;
            }
        }
        finally
        {
            drawing = wasDrawing;
        }
    }

    private static Visibility Show(bool visible) => visible ? Visibility.Visible : Visibility.Collapsed;

    private static bool Replace<T>(ref IReadOnlyList<T> current, IReadOnlyList<T> wanted)
    {
        if (current.SequenceEqual(wanted))
        {
            return false;
        }
        current = wanted;
        return true;
    }

    private void DrawMine()
    {
        var s = S;
        var rows = RuleCommands.Rows(document, hits, filter, s);
        CountText.Text = filter.Trim().Length == 0
            ? s.Format("rules.count", document.Count)
            : s.Format("rules.count.filtered", rows.Count, document.Count);
        CountText.Visibility = Show(haveRules);
        ErrorText.Text = ruleError ?? "";
        ErrorText.Visibility = Show(ruleError is not null);
        EmptyText.Text = filter.Trim().Length == 0 ? s["rules.empty.mine"] : s["rules.empty.filter"];
        EmptyText.Visibility = Show(haveRules && rows.Count == 0);
        WarningsText.Text = string.Join("\n", warnings);
        WarningsBox.Visibility = Show(warnings.Count > 0);

        if (Replace(ref ruleRows, rows))
        {
            RuleList.ItemsSource = rows;
        }
        var wanted = rows.FirstOrDefault(row => row.Index == selected);
        if (!Equals(RuleList.SelectedItem, wanted))
        {
            RuleList.SelectedItem = wanted;
        }
        if (wanted is null)
        {
            selected = null;
        }

        IReadOnlyList<HitRow> hitsShown = hits is null ? Array.Empty<HitRow>() : RuleRows.Hits(hits);
        if (Replace(ref hitRows, hitsShown))
        {
            HitList.ItemsSource = hitsShown;
        }
        HitsNote.Text = hits is null
            ? s["rules.hits.offline"]
            : hitsShown.Count == 0 || hits.Busiest(1).Count == 0
                ? s["rules.hits.empty"]
                : hits.Unused > 0 ? s.Format("rules.hits.unused", hits.Unused) : "";
        ClearButton.IsEnabled = hits is not null && hits.Busiest(1).Count > 0;
        DrawInspector();
    }

    private void DrawInspector()
    {
        var s = S;
        PlaceInspector();
        InspectorHint.Text = s["rules.inspector.none"];
        if (selected is not { } index || index >= document.Count)
        {
            InspectorHint.Visibility = Visibility.Visible;
            InspectorForm.Visibility = Visibility.Collapsed;
            inspected = "";
            return;
        }
        InspectorHint.Visibility = Visibility.Collapsed;
        InspectorForm.Visibility = Visibility.Visible;
        EnableInspector(!Saving);
        var rule = document.Rules[index];
        var key = $"{index}|{rule.Line}";
        if (key != inspected)
        {
            inspected = key;
            // A rule the lists have no word for (the core may know more types) is shown as it is.
            ShowChoice(KindBox, rule.Kind, RuleCommands.Kinds);
            ShowChoice(PolicyBox, rule.Policy, RuleCommands.Policies);
            ValueBox.Text = rule.Value;
            NoResolveSwitch.IsOn = rule.NoResolve;
        }
        var counted = hits is not null && hits.Fits(document) && document.HitPlace(index) is { } place ? hits.Rules[place] : null;
        StatHits.Text = RuleCommands.Count(counted?.Hits);
        StatLast.Text = counted?.LastMs is { } last ? RuleCommands.Ago(s, NowMs, last) : "—";
    }

    // No change of the chosen rule while a save is out: the answer draws the fields again.
    private void EnableInspector(bool enabled)
    {
        foreach (var control in new Control[] { KindBox, ValueBox, PolicyBox, NoResolveSwitch, RemoveButton })
        {
            control.IsEnabled = enabled;
        }
    }

    private static void ShowChoice(ComboBox box, string value, IReadOnlyList<string> known)
    {
        while (box.Items.Count > known.Count)
        {
            box.Items.RemoveAt(box.Items.Count - 1);
        }
        if (!known.Contains(value))
        {
            box.Items.Add(value);
        }
        box.SelectedItem = value;
    }

    private void DrawSets()
    {
        var s = S;
        var rows = RuleRows.Sets(sets, s, NowMs);
        if (Replace(ref setRows, rows))
        {
            SetList.ItemsSource = rows;
        }
        SetsEmpty.Visibility = Show(rows.Count == 0);
        SetsError.Text = setsError ?? "";
        SetsError.Visibility = Show(setsError is not null);
        SetsMissing.Text = s.Format("rules.sets.missing", string.Join(", ", sets.Missing));
        SetsMissing.Visibility = Show(sets.Missing.Count > 0);
    }

    private void DrawData()
    {
        var s = S;
        var data = RuleRows.DataLists(dataLists, s);
        if (Replace(ref dataRows, data))
        {
            DataTable.ItemsSource = data;
        }
        var named = RuleRows.Devices(devices, s);
        if (Replace(ref deviceRows, named))
        {
            DeviceTable.ItemsSource = named;
        }
        DataEmpty.Visibility = Show(data.Count == 0);
        DevicesEmpty.Visibility = Show(named.Count == 0);
        DataError.Text = dataError ?? "";
        DataError.Visibility = Show(dataError is not null);
    }

    private void DrawDns()
    {
        var index = Array.FindIndex(PresetButtons(), pair => pair.Preset == preset);
        if (PresetChoices.SelectedIndex != index)
        {
            PresetChoices.SelectedIndex = index;
        }
        PresetNote.Text = S[RuleCommands.NoteWording(preset)];
        if (FakeIpSwitch.IsOn != dns.FakeIp)
        {
            FakeIpSwitch.IsOn = dns.FakeIp;
        }
        DnsError.Text = dnsError ?? "";
        DnsError.Visibility = Show(dnsError is not null);
        DnsSaved.Visibility = Show(dnsSaved);
    }

    // The text fields are the user's while they are typing: they are set from the core when it is first read and after a save.
    private void DrawDnsText()
    {
        var wasDrawing = drawing;
        drawing = true;
        ServersBox.Text = dns.Servers;
        DnsRulesBox.Text = dns.Rules;
        HostsBox.Text = dns.Hosts;
        drawing = wasDrawing;
    }

    // ---- The user's changes ----

    private void OnTab(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        var wanted = TabButtons().FirstOrDefault(entry => entry.Button == sender.SelectedItem).Tab;
        if (sender.SelectedItem is null || !active || drawing || wanted == tab)
        {
            return;
        }
        tab = wanted;
        trouble = null;
        ruleError = null;
        setsError = null;
        dataError = null;
        dnsError = null;
        dnsSaved = false;
        Draw();
        _ = RefreshAsync();
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e)
    {
        if (drawing)
        {
            return;
        }
        filter = SearchBox.Text;
        Draw();
    }

    private void OnInspector(object sender, RoutedEventArgs e)
    {
        if (drawing)
        {
            return;
        }
        inspectorOpen = InspectorButton.IsChecked == true;
        Draw();
    }

    private void OnRuleSelected(object sender, SelectionChangedEventArgs e)
    {
        if (drawing)
        {
            return;
        }
        selected = (RuleList.SelectedItem as RuleRow)?.Index;
        ruleError = null;
        Draw();
    }

    /// <summary>Waits until no save is out; the document and the version are then the ones to change.</summary>
    private async Task SettleAsync()
    {
        while (Saving)
        {
            await pendingSave;
        }
    }

    /// <summary>Saves the rules made on the saved text of <paramref name="loaded"/>; null when the core took them and they are what
    /// the page holds now, otherwise why not. After a refusal the page holds what the core does.</summary>
    private async Task<string?> SaveRulesAsync(RuleDocument next, string? loaded)
    {
        var done = new TaskCompletionSource();
        pendingSave = done.Task;
        saves++;
        // Disabling the focused field reports that it lost the focus, which is no change while a save is out.
        EnableInspector(false);
        try
        {
            version = RuleCommands.ReadSavedVersion(await AskAsync(RuleCommands.SaveMyRules, RuleCommands.SaveArgs(next.Text, loaded)));
            document = next;
            haveRules = true;
            return null;
        }
        catch (RefusedException refused)
        {
            // The table and its switches are drawn again from what the core holds.
            ruleRows = Array.Empty<RuleRow>();
            await ReadMineAsync();
            return RuleCommands.SaveFailureText(S, refused.Message);
        }
        catch (Exception error) when (Failed(error))
        {
            ruleRows = Array.Empty<RuleRow>();
            return S["rules.unavailable"];
        }
        finally
        {
            done.SetResult();
            EnableInspector(!Saving);
            inspected = "";
            Draw();
        }
    }

    private async Task ChangeRulesAsync(RuleDocument next, string? loaded)
    {
        ruleError = await SaveRulesAsync(next, loaded);
        inspected = "";
        Draw();
        await RefreshAsync();
    }

    private async void OnFieldChanged(object sender, SelectionChangedEventArgs e) => await ApplyEditAsync();

    private async void OnNoResolveToggled(object sender, RoutedEventArgs e) => await ApplyEditAsync();

    private async void OnValueLostFocus(object sender, RoutedEventArgs e) => await ApplyEditAsync();

    private async void OnValueKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == Windows.System.VirtualKey.Enter)
        {
            e.Handled = true;
            await ApplyEditAsync();
        }
    }

    /// <summary>Saves what the inspector says of the chosen rule, if it differs from the rule.</summary>
    private async Task ApplyEditAsync()
    {
        if (drawing || Saving || !active || selected is not { } index || index >= document.Count)
        {
            return;
        }
        if (KindBox.SelectedItem is not string kind || PolicyBox.SelectedItem is not string policy)
        {
            return;
        }
        var made = new Rule(kind, ValueBox.Text.Trim(), policy, NoResolveSwitch.IsOn, document.Rules[index].Enabled);
        if (made == document.Rules[index])
        {
            return;
        }
        if (made.Value.Length == 0)
        {
            ruleError = S["rules.value.empty"];
            inspected = "";
            Draw();
            return;
        }
        var next = document.Copy();
        next.Replace(index, made);
        await ChangeRulesAsync(next, version);
    }

    /// <summary>The switch of a rule's row; setting it while a row is drawn reports what the rule is already.</summary>
    private async void OnRuleToggled(object sender, RoutedEventArgs e)
    {
        if (drawing || !active || sender is not ToggleSwitch { DataContext: RuleRow row } toggle || toggle.IsOn == row.Enabled)
        {
            return;
        }
        var on = toggle.IsOn;
        // Off until the core answers.
        toggle.IsEnabled = false;
        try
        {
            await SettleAsync();
            if (!active)
            {
                return;
            }
            var next = document.Copy();
            if (row.Index < document.Count
                && document.Rules[row.Index] is var rule
                && (rule.Kind, rule.Value, rule.Policy, rule.Enabled) == (row.Kind, row.Value, row.Policy, row.Enabled)
                && next.SetEnabled(row.Index, on))
            {
                await ChangeRulesAsync(next, version);
            }
            else
            {
                // The row is no longer that rule: the table is drawn again from what the page holds.
                ruleRows = Array.Empty<RuleRow>();
                Draw();
            }
        }
        finally
        {
            toggle.IsEnabled = true;
        }
    }

    private async void OnRemove(object sender, RoutedEventArgs e)
    {
        await SettleAsync();
        if (!active || selected is not { } index || index >= document.Count)
        {
            return;
        }
        // The rules as the question names them: a change made elsewhere meanwhile refuses the removal.
        var asked = document.Copy();
        var loaded = version;
        var rule = asked.Rules[index];
        var confirm = RulesDialogs.Confirm(S, S["rules.remove"], S.Format("rules.remove.confirm", rule.Label), S["action.remove"], "Rules.Remove.Dialog");
        if (await ShowAsync(confirm) != ContentDialogResult.Primary)
        {
            return;
        }
        if (asked.Remove(index))
        {
            selected = null;
            await ChangeRulesAsync(asked, loaded);
        }
    }

    private async void OnAdd(object sender, RoutedEventArgs e)
    {
        var dialog = RulesDialogs.AddRule(S, async rule =>
        {
            await SettleAsync();
            var next = document.Copy();
            next.Insert(selected, rule);
            var problem = await SaveRulesAsync(next, version);
            if (problem is null)
            {
                ruleError = null;
                Draw();
            }
            return problem;
        });
        await ShowAsync(dialog);
        await RefreshAsync();
    }

    private async void OnEdit(object sender, RoutedEventArgs e)
    {
        await SettleAsync();
        var loaded = version;
        string Latest()
        {
            loaded = version;
            return document.Text;
        }
        var dialog = RulesDialogs.EditText(S, document.Text, Latest, async text =>
        {
            var problem = await SaveRulesAsync(RuleDocument.Parse(text), loaded);
            if (problem is null)
            {
                ruleError = null;
                Draw();
            }
            return problem;
        });
        await ShowAsync(dialog);
        await RefreshAsync();
    }

    private async void OnTest(object sender, RoutedEventArgs e)
    {
        var dialog = RulesDialogs.Test(S, async question =>
        {
            try
            {
                return (RuleTest.Read(await AskAsync(RuleCommands.RuntimeControl, question.Request), S), null);
            }
            catch (RefusedException refused)
            {
                return (null, refused.Message);
            }
            catch (Exception error) when (Failed(error))
            {
                return (null, S["rules.unavailable"]);
            }
        });
        await ShowAsync(dialog);
    }

    private async void OnClearHits(object sender, RoutedEventArgs e)
    {
        ruleError = await SendAsync(RuleCommands.RuntimeControl, RuleHits.ClearRequest);
        Draw();
        await RefreshAsync();
    }

    private async void OnUpdateSets(object sender, RoutedEventArgs e)
    {
        UpdateButton.IsEnabled = false;
        setsError = await SendAsync(RuleCommands.RuntimeControl, RuleSets.UpdateRequest);
        Draw();
        await RefreshAsync();
    }

    private async void OnDataAdd(object sender, RoutedEventArgs e)
    {
        var s = S;
        var dialog = RulesDialogs.Pair(
            s,
            s["rules.data_list_add.title"],
            "Rules.DataAdd.Dialog",
            (s["rules.data.name"], "Rules.DataName"),
            (s["rules.data.url"], "Rules.DataUrl"),
            (name, url) => SendAsync(RuleCommands.SaveDataSource, RuleCommands.Args(("name", name), ("url", url))));
        await ShowAsync(dialog);
        dataError = null;
        await RefreshAsync();
    }

    private async void OnDeviceAdd(object sender, RoutedEventArgs e)
    {
        var s = S;
        var dialog = RulesDialogs.Pair(
            s,
            s["rules.device_add.title"],
            "Rules.DeviceAdd.Dialog",
            (s["rules.device.address"], "Rules.DeviceAddress"),
            (s["rules.device.name"], "Rules.DeviceName"),
            (address, name) => SendAsync(RuleCommands.SaveDevice, RuleCommands.Args(("address", address), ("name", name))));
        await ShowAsync(dialog);
        dataError = null;
        await RefreshAsync();
    }

    private async void OnRemoveData(object sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: string name })
        {
            dataError = await SendAsync(RuleCommands.RemoveDataSource, RuleCommands.Args(("name", name)));
            Draw();
            await RefreshAsync();
        }
    }

    private async void OnRemoveDevice(object sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: string address })
        {
            dataError = await SendAsync(RuleCommands.RemoveDevice, RuleCommands.Args(("address", address)));
            Draw();
            await RefreshAsync();
        }
    }

    private async void OnRoutingChanged(object sender, SelectionChangedEventArgs e)
    {
        if (drawing || !active || routingChanging || RoutingChoices.SelectedIndex is < 0 or > 2)
        {
            return;
        }
        var wanted = NetworkMode.Modes[RoutingChoices.SelectedIndex];
        if (wanted == network?.Routing)
        {
            return;
        }
        // The core restarts a running engine on a new mode and refuses what it cannot do; the choice goes back to what it holds.
        routingChanging = true;
        Draw();
        trouble = await SendAsync(NetworkMode.SetRoutingCommand, NetworkMode.RoutingArgs(wanted));
        routingChanging = false;
        await ReadNetworkAsync();
        Draw();
    }

    private async void OnPresetChanged(object sender, SelectionChangedEventArgs e)
    {
        if (drawing || !active || PresetChoices.SelectedIndex is < 0 or > 2)
        {
            return;
        }
        var wanted = PresetButtons()[PresetChoices.SelectedIndex].Preset;
        if (wanted == preset)
        {
            return;
        }
        // The choice takes effect at once; one the core refuses goes back to what the core holds.
        dnsError = await SendAsync(RuleCommands.SetDnsPreset, RuleCommands.PresetArgs(wanted));
        if (dnsError is null)
        {
            preset = wanted;
        }
        dnsSaved = false;
        Draw();
    }

    private async void OnFakeIpToggled(object sender, RoutedEventArgs e)
    {
        if (drawing || !active || FakeIpSwitch.IsOn == dns.FakeIp)
        {
            return;
        }
        var wanted = dns with { FakeIp = FakeIpSwitch.IsOn };
        dnsError = SavedDnsFailure(await SendAsync(RuleCommands.SaveCustomDns, wanted.Args));
        if (dnsError is null)
        {
            dns = wanted;
        }
        dnsSaved = false;
        Draw();
    }

    private async void OnSaveDns(object sender, RoutedEventArgs e)
    {
        var wanted = new CustomDns(ServersBox.Text, DnsRulesBox.Text, HostsBox.Text, dns.FakeIp);
        dnsError = SavedDnsFailure(await SendAsync(RuleCommands.SaveCustomDns, wanted.Args));
        dnsSaved = dnsError is null;
        if (dnsSaved)
        {
            dns = wanted;
        }
        Draw();
    }

    /// <summary>Shows a dialog over the page; one at a time.</summary>
    private async Task<ContentDialogResult> ShowAsync(ContentDialog dialog)
    {
        if (shown is not null || !active)
        {
            return ContentDialogResult.None;
        }
        dialog.XamlRoot = XamlRoot;
        shown = new DialogLife(dialog);
        try
        {
            return await dialog.ShowAsync();
        }
        finally
        {
            shown = null;
        }
    }
}
