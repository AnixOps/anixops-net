using System.Text.Json;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.App.Controls;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The part of the mesh page that changes the network: the page of this device (identity, region, roles, advertised subnets,
/// how it runs), the 更多 menu (network settings, add a network, remove it), the custom paths and the dialogs of them. What is
/// sent is made in <see cref="MeshControl"/>; in demo mode nothing is sent and the page says so (<c>demo_change</c>).
/// </summary>
public sealed partial class MeshPage
{
    // How long a removed path can be brought back (T0: removing a path is undone, not asked about).
    private static readonly TimeSpan UndoFor = TimeSpan.FromSeconds(8);

    // The height of the rows of this device's page that hold a switch or a button, so that every row of a card is as high.
    private const double OwnRowHeight = 32;

    private readonly DispatcherTimer undoTimer = new() { Interval = UndoFor };
    private MeshPathSlot? removedPath;

    // The grant taken back last (its place and what it was), which the same bar can put back.
    private (int Place, MeshGrant Grant)? removedGrant;
    private bool grantsAll;

    // The control whose change is out: the others wait for it.
    private string? ownBusy;

    // The page of this device as last drawn, and the dialog that is open (one at a time).
    private MeshOwnShown? ownShown;
    private ContentDialog? openDialog;
    private DialogLife? dialogLife;
    private bool dialogLeaving;
    private bool readingEdit;

    // The custom paths show five rows until the person asks for all of them (N26).
    private const int PathsFolded = 5;
    private bool customAll;
    private readonly DispatcherTimer removedTimer = new() { Interval = UndoFor };

    private static bool LinkFailure(Exception error) => CoreCompat.Caught(error);

    // The 更多 menu is on the page of a network and, with the one item that is not destructive, on the empty page.
    private void DrawMore(MeshPageKind kind)
    {
        var network = kind == MeshPageKind.Network;
        var none = kind == MeshPageKind.NoNetwork;
        var any = network ? Visibility.Visible : Visibility.Collapsed;
        MoreButton.Visibility = network || none ? Visibility.Visible : Visibility.Collapsed;
        MoreSettings.Visibility = any;
        MoreEdit.Text = strings!["mesh.network.edit"];
        MoreEdit.Visibility = network && CanEditNetwork ? Visibility.Visible : Visibility.Collapsed;
        MoreSeparator.Visibility = any;
        MoreRemove.Visibility = any;
        AddButton.Visibility = none ? Visibility.Visible : Visibility.Collapsed;
        DrawManaged(kind);
    }

    // Sending.

    /// <summary>Sends a command that changes the mesh and answers the reason it was refused, or null. Nothing is sent in demo mode.</summary>
    private async Task<string?> SendAsync(string command, JsonElement args)
    {
        if (demo)
        {
            return "demo_change";
        }
        if (core is null || !Connected)
        {
            return "other";
        }
        try
        {
            var problem = MeshStatus.RefusalCode(await core.AskAsync(command, args, patience: PressPatience));
            if (problem is null)
            {
                await RefreshAsync();
            }
            return problem;
        }
        catch (Exception error) when (LinkFailure(error))
        {
            return MeshFailureCode(error);
        }
    }

    // A change of this device's page: the control that made it is busy meanwhile, a refusal is said over the page, and the
    // page is drawn again either way (a switch goes back to what the core says).
    private async Task ChangeAsync(string key, Func<MeshNetwork, JsonElement> build)
    {
        if (ownBusy is not null || answers?.Status.Network is not { } network)
        {
            return;
        }
        var from = era;
        ownBusy = key;
        refusal = null;
        Draw(force: true);
        var problem = await SendAsync("runtime_control", build(network));
        ownBusy = null;
        if (from == era)
        {
            refusal = problem;
        }
        if (active)
        {
            Draw(force: true);
        }
    }

    // Dialogs.

    private async Task ShowDialogAsync(ContentDialog opened)
    {
        if (openDialog is not null || !active || XamlRoot is null)
        {
            return;
        }
        opened.XamlRoot = XamlRoot;
        opened.RequestedTheme = ActualTheme;
        openDialog = opened;
        dialogLeaving = false;
        try
        {
            while (true)
            {
                dialogLife = new DialogLife(opened);
                var result = await opened.ShowAsync();
                // Cancel or Esc over a form with edits asks once (C4). A dialog cannot be opened over a dialog, so the form has closed
                // and is shown again, as it was left, on 继续编辑.
                if (result != ContentDialogResult.None || dialogLeaving || !active || strings is null || opened is not IDirtyDialog { IsDirty: true })
                {
                    break;
                }
                var ask = new MeshDiscardDialog(strings) { XamlRoot = XamlRoot, RequestedTheme = ActualTheme };
                dialogLife = new DialogLife(ask);
                if (await ask.ShowAsync() == ContentDialogResult.Primary || dialogLeaving || !active)
                {
                    break;
                }
            }
        }
        finally
        {
            openDialog = null;
            dialogLife = null;
        }
    }

    private async void OnOpenSettings(object sender, RoutedEventArgs e)
    {
        if (strings is null || answers is null || MeshSettings.Read(answers.Status.Raw) is not { } settings)
        {
            return;
        }
        var network = answers.Status.Network;
        // The policy switch is offered only while the engine runs mesh_set_policy (capabilities.mesh_commands). A
        // device-managed network, or one not saved here, still shows the routing, as text with its note (the dialog
        // draws it read-only).
        if (answers.Region is not { CanSetPolicy: true } && !settings.DeviceManaged && !settings.NotSaved)
        {
            settings = settings with { Policy = null };
        }
        await ShowDialogAsync(new MeshSettingsDialog(
            strings,
            settings,
            (enabled, suffix) => network is null ? Task.FromResult<string?>("other") : SendAsync("runtime_control", MeshControl.SetDns(network.Id, enabled, suffix)),
            policy => network is null ? Task.FromResult<string?>("other") : SendAsync("runtime_control", MeshControl.SetPolicy(network.Id, policy))));
    }

    private async void OnAddNetwork(object sender, RoutedEventArgs e)
    {
        if (strings is null)
        {
            return;
        }
        var taken = await TakenAsync();
        await ShowDialogAsync(new MeshNetworkDialog(strings, taken, ReviewFormAsync, PlanFormAsync, JoinAsync));
    }

    private Task<JsonElement> ReviewFormAsync(JsonElement args) =>
        core is null ? Task.FromException<JsonElement>(new System.IO.IOException())
            : core.AskAsync(MeshControl.ReviewCommand, args, patience: AskPatience);

    private Task<JsonElement> PlanFormAsync(JsonElement args) =>
        core is null ? Task.FromException<JsonElement>(new System.IO.IOException())
            : core.AskAsync(MeshControl.PlanCommand, args, patience: AskPatience);

    private bool CanEditNetwork => Connected && answers?.Status.Network is { CanEdit: true };

    private async void OnEditNetwork(object sender, RoutedEventArgs e)
    {
        if (readingEdit || openDialog is not null || !CanEditNetwork || core is null || strings is null
            || answers?.Status.Network is not { } network)
        {
            return;
        }

        var from = era;
        var args = JsonSerializer.SerializeToElement(new { network = network.Id });
        var loading = strings["mesh.edit.loading"];
        readingEdit = true;
        MoreButton.IsEnabled = false;
        refusal = null;
        Draw(force: true);
        AutomationProperties.SetName(EditLoadingRing, loading);
        MeshNetworkForm initial;
        try
        {
            var answer = demo ? MeshDemo.EditFormFor(variant) : await MeshDialogs.WithProgressAsync(
                core.AskAsync(MeshControl.FormCommand, args, patience: AskPatience),
                EditLoadingProgress, EditLoadingRing, EditLoadingLabel, loading);
            if (from != era || !active)
            {
                return;
            }
            if (answers?.Status.Network?.Id != network.Id)
            {
                refusal = "edit_switched";
                return;
            }
            if (!CanEditNetwork)
            {
                refusal = "not_allowed";
                return;
            }
            if (MeshNetworkForm.EditRefusal(answer) is { } problem)
            {
                refusal = problem == "other" ? "edit_load_failed" : problem;
                return;
            }
            initial = MeshNetworkForm.Prefill(answer);
            if (initial.Name != network.Id)
            {
                refusal = "edit_load_failed";
                return;
            }
        }
        catch (Exception error) when (LinkFailure(error))
        {
            if (from == era && active)
            {
                refusal = "edit_load_failed";
            }
            return;
        }
        finally
        {
            readingEdit = false;
            MoreButton.IsEnabled = true;
            if (from == era && active && refusal is not null)
            {
                Draw(force: true);
            }
        }

        Task<string?> SubmitAsync(MeshNetworkForm form)
        {
            if (answers?.Status.Network?.Id != network.Id || from != era)
            {
                return Task.FromResult<string?>("edit_switched");
            }
            if (!CanEditNetwork)
            {
                return Task.FromResult<string?>("not_allowed");
            }
            return demo && variant == "edit-no-listen" ? Task.FromResult<string?>("edit_not_saved")
                : SendAsync(MeshControl.EditCommand, MeshControl.Edit(network.Id, form));
        }
        await ShowDialogAsync(new MeshNetworkDialog(strings, Array.Empty<string>(), ReviewFormAsync, PlanFormAsync, SubmitAsync, initial));
    }

    // The names a new network cannot have: the saved ones.
    private async Task<IReadOnlyCollection<string>> TakenAsync()
    {
        var names = new List<string>();
        if (answers?.Status.Network is { } network)
        {
            names.Add(network.Name);
        }
        if (core is null || demo || !Connected)
        {
            return names;
        }
        try
        {
            names.AddRange(MeshControl.SavedNames(await core.AskAsync(MeshControl.NetworksCommand, patience: AskPatience)));
        }
        catch (Exception error) when (LinkFailure(error))
        {
            // The core says it again when the network is saved.
        }
        return names;
    }

    private Task<string?> JoinAsync(MeshNetworkForm form)
    {
        if (demo)
        {
            return Task.FromResult<string?>("demo_change");
        }
        return form.Config() is { } config
            ? SendAsync(MeshControl.SaveCommand, MeshControl.Save(config))
            : Task.FromResult<string?>("invalid_argument");
    }

    private async void OnRemoveNetwork(object sender, RoutedEventArgs e)
    {
        if (strings is null || answers?.Status.Network is not { } network)
        {
            return;
        }
        await ShowDialogAsync(new MeshRemoveDialog(strings, network.Name, async () =>
        {
            var problem = await SendAsync(MeshControl.RemoveCommand, MeshControl.Remove(network.Name));
            if (problem is null)
            {
                // The network is gone from the page: say which one was removed (D8).
                RemovedBar.Message = strings.Format("mesh.network.removed", network.Name);
                RemovedBar.IsOpen = true;
                removedTimer.Stop();
                removedTimer.Start();
            }
            return problem;
        }));
    }

    private async Task RequestRegionAsync()
    {
        if (strings is null || answers?.Region is not { } region || answers.Status.Network is not { } network)
        {
            return;
        }
        await ShowDialogAsync(new MeshRegionDialog(
            strings,
            region.Targets,
            ownShown?.Region?.Preselected,
            (code, reason) => SendAsync("runtime_control", MeshControl.RequestRegion(network.Id, code, reason))));
    }

    // The page of this device.

    private void DrawOwn(MeshOwnShown? own)
    {
        ownShown = own;
        OwnPanel.Children.Clear();
        if (own is null)
        {
            var none = new TextBlock { Text = strings!["mesh.own.none"], Style = Look("MeshNote"), TextWrapping = TextWrapping.Wrap };
            AutomationProperties.SetAutomationId(none, "Mesh.Own.None");
            OwnPanel.Children.Add(none);
            return;
        }
        if (own.Identity.Count > 0)
        {
            OwnPanel.Children.Add(Section(strings!["mesh.own.identity"], FactsCard("Identity", own.Identity)));
        }
        if (own.Region is { } region)
        {
            OwnPanel.Children.Add(Section(strings!["mesh.region"], RegionCard(region)));
        }
        if (own.Roles is { } roles)
        {
            OwnPanel.Children.Add(Section(strings!["mesh.own.roles"], RolesCard(roles)));
        }
        if (own.Waypoint is { } waypoint)
        {
            OwnPanel.Children.Add(Section(strings!["mesh.waypoint.title"], WaypointCard(waypoint)));
            if (GrantsCard(waypoint) is { } grants)
            {
                var add = waypoint.CanEdit ? OwnButton(strings["mesh.waypoint.grant_add"], "Mesh.Own.Waypoint.GrantAdd", () => _ = AddGrantAsync(waypoint)) : null;
                OwnPanel.Children.Add(Section(strings["mesh.waypoint.grants"], grants, add));
            }
        }
        if (own.Advertising is { } advertising)
        {
            OwnPanel.Children.Add(Section(strings!["mesh.own.advertised"], AdvertisedCard(advertising, own.AdvertisingEmpty)));
        }
        if (own.Running.Count > 0)
        {
            OwnPanel.Children.Add(Section(strings!["mesh.own.running"], FactsCard("Running", own.Running)));
        }
    }

    // Key and value lines, drawn as the details pane draws them (the same address font, the same copy button).
    private Border FactsCard(string section, IReadOnlyList<MeshOwnLine> lines)
    {
        var rows = new List<FrameworkElement>();
        for (var index = 0; index < lines.Count; index++)
        {
            var line = lines[index];
            rows.Add(BuildFact(section, index, new MeshFact(line.Key, line.Label, line.Value, line.Copy, null, line.Mono), "Mesh.Own."));
        }
        return Card(rows);
    }

    // A row of this device's page that holds a switch or a button.
    private Grid OwnLine()
    {
        var line = new Grid { ColumnSpacing = 16, Padding = (Thickness)Resources["MeshFactPadding"] };
        UiGeometry.SetRole(line, "row");
        line.RowDefinitions.Add(new RowDefinition { MinHeight = OwnRowHeight });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        return line;
    }

    private bool CanChange => ownBusy is null && Connected;

    private Button OwnButton(string text, string id, Action press)
    {
        var button = new Button { Content = text, IsEnabled = CanChange, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetAutomationId(button, id);
        button.Click += (_, _) => press();
        focusable[id] = button;
        return button;
    }

    private Border RegionCard(MeshRegionShown region)
    {
        var lines = new List<FrameworkElement>();
        var line = OwnLine();
        // The region's name and its basis; the sentence is cut with an ellipsis only when the row is too narrow, and says all in its tip.
        var name = new Grid { ColumnSpacing = 16, VerticalAlignment = VerticalAlignment.Center };
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        name.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        name.Children.Add(new TextBlock { Text = strings!["mesh.region.current"], Style = Look("MeshCellSecondary") });
        // The value sits at the right of its cell, as the values of the identity card do (G8).
        var value = new TextBlock { Text = region.Current, Style = Look("MeshCell"), HorizontalAlignment = HorizontalAlignment.Right };
        AutomationProperties.SetAutomationId(value, "Mesh.Own.Region");
        ToolTipService.SetToolTip(value, region.Current);
        name.Children.Add(At(value, 1));
        line.Children.Add(name);
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        // One action at a time: asking for a change, or, while one is waiting, withdrawing it.
        if (region.CanWithdraw)
        {
            buttons.Children.Add(OwnButton(strings["mesh.region.withdraw"], "Mesh.Own.Region.Withdraw", () => _ = ChangeAsync("region", network => MeshControl.WithdrawRegionRequest(network.Id))));
        }
        else if (region.CanRequest)
        {
            buttons.Children.Add(OwnButton(strings["mesh.region.request"], "Mesh.Own.Region.Request", () => _ = RequestRegionAsync()));
        }
        line.Children.Add(At(buttons, 1));
        lines.Add(line);

        if (region.Status is { } status)
        {
            var row = OwnLine();
            // Two lines of text take more room than one: the row's padding is that of a paragraph.
            row.Padding = new Thickness(16, 8, 16, 8);
            row.ColumnDefinitions.Clear();
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnSpacing = 8;
            // The dot is centred on the text block beside it: on both lines when there is a reason, on the one line when there is not (G9).
            var dot = new Microsoft.UI.Xaml.Shapes.Ellipse { Style = Look(DotName(status.Tone)), VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(dot);
            var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            var sentence = new TextBlock { Text = status.Text, Style = Look("MeshParagraph") };
            AutomationProperties.SetAutomationId(sentence, "Mesh.Own.Region.Status");
            text.Children.Add(sentence);
            if (status.Reason is { } reason)
            {
                var why = new TextBlock { Text = reason, Style = Look("MeshParagraphNote") };
                AutomationProperties.SetAutomationId(why, "Mesh.Own.Region.Reason");
                text.Children.Add(why);
            }
            row.Children.Add(At(text, 1));
            lines.Add(row);
        }
        return Card(lines);
    }

    // 作为双向途经点: the switch that takes effect at once (the whole setting is sent), alone in its group (N27).
    private Border WaypointCard(MeshWaypointShown waypoint) =>
        Card(new List<FrameworkElement>
        {
            RoleLine(
                strings!["mesh.waypoint.title"],
                waypoint.Note,
                "Mesh.Own.Waypoint",
                waypoint.Enabled,
                wanted => ChangeAsync("waypoint", network => MeshControl.SetBidirectionalWaypoint(network.Id, MeshBidirectional.SettingFor(wanted, waypoint.Grants))),
                waypoint.CanSwitch),
        });

    // The grants, in the group under the switch: a verified member and one range each on one line (the range in the address font, as
    // the subnets are), with the button that takes it back; more than five fold (N26). Null where there is nothing to show or add.
    private Border? GrantsCard(MeshWaypointShown waypoint)
    {
        if (waypoint.Grants.Count == 0 && !waypoint.CanEdit)
        {
            return null;
        }
        var lines = new List<FrameworkElement>();
        if (waypoint.Grants.Count == 0)
        {
            var none = OwnLine();
            var note = new TextBlock { Text = strings!["mesh.waypoint.grant_none"], Style = Look("MeshParagraphNote"), TextWrapping = TextWrapping.Wrap };
            AutomationProperties.SetAutomationId(note, "Mesh.Own.Waypoint.None");
            none.Children.Add(note);
            lines.Add(none);
        }
        var shown = MeshBidirectional.GrantsVisible(waypoint.Grants.Count, grantsAll);
        for (var index = 0; index < shown; index++)
        {
            var at = index;
            var grant = waypoint.Grants[index];
            var line = OwnLine();
            var text = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = grant.Name, Style = Look("MeshCell"), TextTrimming = TextTrimming.CharacterEllipsis });
            var target = Monospaced(new TextBlock { Text = grant.Target, Style = Look("MeshCell") });
            AutomationProperties.SetAutomationId(target, "Mesh.Own.Waypoint.Grant." + at + ".Target");
            text.Children.Add(target);
            AutomationProperties.SetAutomationId(line, "Mesh.Own.Waypoint.Grant." + at);
            AutomationProperties.SetName(line, grant.Name + " " + grant.Target);
            line.Children.Add(text);
            if (waypoint.CanEdit)
            {
                line.Children.Add(At(OwnButton(strings!["mesh.waypoint.grant_remove"], "Mesh.Own.Waypoint.GrantRemove." + at, () => _ = RemoveGrantAsync(waypoint, at)), 1));
            }
            lines.Add(line);
        }
        if (waypoint.Grants.Count > MeshBidirectional.GrantsFolded)
        {
            // Beyond five the list folds in place; the add action stays at the heading (N26).
            var fold = OwnLine();
            var toggle = new HyperlinkButton
            {
                Content = grantsAll ? strings!["mesh.path.show_less"] : strings!.Format("mesh.path.show_all", waypoint.Grants.Count),
                Padding = new Thickness(0),
            };
            AutomationProperties.SetAutomationId(toggle, "Mesh.Own.Waypoint.Fold");
            toggle.Click += (_, _) =>
            {
                grantsAll = !grantsAll;
                Draw(force: true);
            };
            focusable["Mesh.Own.Waypoint.Fold"] = toggle;
            fold.Children.Add(toggle);
            lines.Add(fold);
        }
        if (waypoint.CanEdit)
        {
            var revoke = OwnLine();
            revoke.Children.Add(new TextBlock { Text = strings!["mesh.waypoint.revoke_note"], Style = Look("MeshParagraphNote"), TextWrapping = TextWrapping.Wrap });
            lines.Add(revoke);
        }
        return Card(lines);
    }

    // Taking a grant back is not asked about: it is done, and said with the way back (T0), as removing a path is.
    private async Task RemoveGrantAsync(MeshWaypointShown waypoint, int at)
    {
        if (ownBusy is not null || strings is null || answers?.Status.Network is not { } network || at >= waypoint.Grants.Count)
        {
            return;
        }
        var from = era;
        var grant = waypoint.Grants[at];
        var rest = waypoint.Grants.Where((_, place) => place != at).ToList();
        ownBusy = "waypoint";
        refusal = null;
        Draw(force: true);
        var problem = await SendAsync("runtime_control", MeshControl.SetBidirectionalWaypoint(network.Id, MeshBidirectional.SettingFor(waypoint.Enabled, rest)));
        ownBusy = null;
        if (from == era)
        {
            refusal = problem;
            if (problem is null)
            {
                removedPath = null;
                removedGrant = (at, grant);
                UndoBar.Message = strings.Format("mesh.waypoint.grant_removed", grant.Name, grant.Target);
                UndoBar.IsOpen = true;
                undoTimer.Stop();
                undoTimer.Start();
            }
        }
        if (active)
        {
            Draw(force: true);
        }
    }

    private Border RolesCard(MeshRolesShown roles)
    {
        var lines = new List<FrameworkElement>();
        if (roles.Relay is { } relay)
        {
            lines.Add(RoleLine(strings!["mesh.role.relay"], strings["mesh.role.relay_note"], "Mesh.Own.Relay", relay, wanted => ChangeAsync("relay", network => MeshControl.SetRelay(network.Id, wanted))));
        }
        if (roles.HostMode is { } host)
        {
            lines.Add(RoleLine(strings!["mesh.role.host_mode"], null, "Mesh.Own.HostMode", host, wanted => ChangeAsync("host", network => MeshControl.SetHostMode(network.Id, wanted))));
        }
        return Card(lines);
    }

    // A role: its name (and a word of explanation under it) and a switch that takes effect at once. A refusal draws the page again, which puts the switch back.
    private Grid RoleLine(string label, string? note, string id, bool on, Func<bool, Task> change, bool available = true)
    {
        var line = OwnLine();
        var name = new TextBlock { Text = label, Style = Look("MeshCell"), TextTrimming = TextTrimming.None, TextWrapping = TextWrapping.Wrap };
        if (note is null)
        {
            line.Children.Add(name);
        }
        else
        {
            // Two lines of text take more room than one: the row's padding is that of a paragraph.
            line.Padding = new Thickness(16, 8, 16, 8);
            var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(name);
            // The full line box under the last line is room for descenders that this text does not need: trimmed to the baseline,
            // the block of the two texts is as high as its ink and sits in the middle of the row (G6, G9).
            var explanation = new TextBlock { Text = note, Style = Look("MeshParagraphNote"), TextLineBounds = TextLineBounds.TrimToBaseline };
            AutomationProperties.SetAutomationId(explanation, id + ".Note");
            text.Children.Add(explanation);
            line.Children.Add(text);
        }
        var toggle = new ToggleSwitch
        {
            IsOn = on,
            OnContent = string.Empty,
            OffContent = string.Empty,
            MinWidth = 0,
            IsEnabled = CanChange && available,
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetAutomationId(toggle, id);
        AutomationProperties.SetName(toggle, label);
        toggle.Toggled += async (_, _) =>
        {
            if (toggle.IsOn != on)
            {
                await change(toggle.IsOn);
            }
        };
        focusable[id] = toggle;
        line.Children.Add(At(toggle, 1));
        return line;
    }

    private Border AdvertisedCard(IReadOnlyList<MeshAdvertisedShown> rows, string? empty)
    {
        var lines = new List<FrameworkElement>();
        if (empty is not null)
        {
            var line = OwnLine();
            var note = new TextBlock { Text = empty, Style = Look("MeshCellSecondary") };
            AutomationProperties.SetAutomationId(note, "Mesh.Own.AdvertisedNone");
            line.Children.Add(note);
            return Card(new List<FrameworkElement> { line });
        }
        for (var index = 0; index < rows.Count; index++)
        {
            var row = rows[index];
            var line = OwnLine();
            AutomationProperties.SetAutomationId(line, "Mesh.Own.Subnet." + index);
            var text = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
            var cidr = Monospaced(new TextBlock { Text = row.Cidr, Style = Look("MeshCell") });
            AutomationProperties.SetAutomationId(cidr, "Mesh.Own.Subnet." + index + ".Cidr");
            text.Children.Add(cidr);
            if (row.Hint is { } hint)
            {
                text.Children.Add(new TextBlock { Text = hint, Style = Look("MeshNote"), TextTrimming = TextTrimming.CharacterEllipsis });
            }
            line.Children.Add(text);
            if (row.Action is { } action)
            {
                var range = row.Cidr;
                var advertise = action == "advertise";
                line.Children.Add(At(
                    OwnButton(
                        strings![advertise ? "mesh.advertise.start" : "mesh.advertise.stop"],
                        "Mesh.Own.Subnet." + index + (advertise ? ".Advertise" : ".Withdraw"),
                        () => _ = ChangeAsync("subnet", network => advertise ? MeshControl.Advertise(network.Id, range) : MeshControl.Withdraw(network.Id, range))),
                    1));
            }
            lines.Add(line);
        }
        return Card(lines);
    }

    // The custom paths.

    private Button AddPathButton()
    {
        var button = new Button { Content = strings!["mesh.path.add"] };
        AutomationProperties.SetAutomationId(button, "Mesh.Paths.Add");
        button.Click += (_, _) => _ = EditPathAsync(null);
        focusable["Mesh.Paths.Add"] = button;
        return button;
    }

    private Grid CustomPathLine(MeshCustomShown path, double[]? actions)
    {
        const string separator = " · ";
        var line = PathLine(actions);
        var inset = line.Padding;
        var verticalPadding = (double)Application.Current.Resources["BrandSpacingMd"];
        line.Padding = new Thickness(inset.Left, verticalPadding, inset.Right, verticalPadding);
        var secondary = string.Join(separator, new[] { path.Detail, path.Via }.OfType<string>());
        var detail = (TextBlock)((DataTemplate)Resources["MeshPathDetails"]).LoadContent();
        ((Run)detail.Inlines[0]).Text = path.Problem is null ? secondary : secondary + separator;
        ((Run)detail.Inlines[1]).Text = path.Problem ?? "";
        var label = string.Join("\n", new[] { path.Target, path.State, secondary, path.Problem, path.Note }.OfType<string>());
        AutomationProperties.SetAutomationId(line, "Mesh.Paths.Custom." + path.Id);
        AutomationProperties.SetName(line, label);
        ToolTipService.SetToolTip(line, label);

        var target = Plain(path.Target, "MeshCell", path.Mono);
        target.TextTrimming = TextTrimming.None;
        // Keep the entire target visible when a long name or address reaches the state column.
        var fittedTarget = new Viewbox
        {
            Child = target,
            HorizontalAlignment = HorizontalAlignment.Left,
            VerticalAlignment = VerticalAlignment.Center,
            StretchDirection = StretchDirection.DownOnly,
        };
        // Tight text bounds leave descenders and taller glyphs outside their layout frames.
        var text = new StackPanel
        {
            Spacing = (double)Application.Current.Resources["BrandSpacingXs"],
            VerticalAlignment = VerticalAlignment.Center,
        };
        text.Children.Add(fittedTarget);
        text.Children.Add(detail);
        line.Children.Add(PathTitle(text, CustomPathState(path)));
        if (actions is not null)
        {
            line.Children.Add(At(PathTools(path), 1));
        }
        return line;
    }

    private static Grid PathTitle(FrameworkElement target, FrameworkElement state)
    {
        var title = new Grid { ColumnSpacing = 12 };
        title.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        title.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        title.Children.Add(target);
        title.Children.Add(At(state, 1));
        return title;
    }

    private StackPanel CustomPathState(MeshCustomShown path)
    {
        var style = path.StateTone switch
        {
            MeshTone.Good => "MeshPathDotGood",
            MeshTone.Warning => "MeshPathDotWarning",
            _ => "MeshPathDotNeutral",
        };
        var dot = new TextBlock { Text = "●", Style = Look(style) };
        AutomationProperties.SetAccessibilityView(dot, AccessibilityView.Raw);
        var state = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        state.Children.Add(dot);
        state.Children.Add(new TextBlock { Text = path.State, Style = Look("MeshCell"), TextTrimming = TextTrimming.None });
        return state;
    }

    // The one tool of a custom path's row: 更多 (S3), with 编辑, a separator and 移除 (O3). Activating the row edits it as well.
    private Button PathTools(MeshCustomShown path)
    {
        var menu = new MenuFlyout { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedRight };
        var edit = new MenuFlyoutItem { Text = strings!["action.edit"], Icon = new FontIcon { Glyph = "\uE70F" } };
        AutomationProperties.SetAutomationId(edit, "Mesh.Paths.Edit." + path.Id);
        edit.Click += (_, _) => _ = EditPathAsync(path.Id);
        var remove = new MenuFlyoutItem
        {
            Text = strings["action.remove"],
            Icon = new FontIcon { Glyph = "\uE74D" },
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["BrandDangerBrush"],
        };
        AutomationProperties.SetAutomationId(remove, "Mesh.Paths.Remove." + path.Id);
        remove.Click += (_, _) => _ = RemovePathAsync(path);
        menu.Items.Add(edit);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(remove);
        UiLanguage.Apply(menu, strings.Language);
        var icon = new FontIcon { FontSize = TypeSize("Body"), Glyph = "\uE712" };
        var id = "Mesh.Paths.More." + path.Id;
        var button = new Button { Style = Look("MeshIconButton"), Content = icon, Flyout = menu, HorizontalAlignment = HorizontalAlignment.Right };
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, strings["mesh.menu"]);
        ToolTipService.SetToolTip(button, strings["mesh.menu"]);
        focusable[id] = button;
        return button;
    }

    private async Task EditPathAsync(string? id)
    {
        if (strings is null || answers?.Status.Network is not { } network)
        {
            return;
        }
        var raw = answers.Status.Raw;
        MeshPathSlot? editing = null;
        if (id is not null)
        {
            editing = MeshPathEditing.Current(raw).FirstOrDefault(slot => slot.Id == id);
            if (editing is null)
            {
                return;
            }
        }
        var members = MeshPathEditing.Members(raw);
        var subnets = (answers.Subnets?.Rows ?? new List<MeshSubnetRow>()).Where(row => row.State != "refused").ToList();
        var replaced = editing?.Id;
        var bidirectional = answers.Bidirectional;
        await ShowDialogAsync(new MeshPathDialog(
            strings,
            members,
            subnets,
            editing,
            draft => SetPathsAsync(network, replaced, draft),
            bidirectional?.CanEdit == true,
            BehindBridgeAsync));
    }

    // Whether the shared layer says a subnet holds an external network behind a bridge (the external host then sees the bridge's address).
    private async Task<bool> BehindBridgeAsync(string cidr)
    {
        if (core is null || answers is null || demo)
        {
            return false;
        }
        try
        {
            return MeshBidirectional.Bridge(await core.AskAsync(MeshBidirectional.Command, MeshBidirectional.Args(answers.Status.Raw, null, cidr), patience: AskPatience));
        }
        catch (Exception error) when (LinkFailure(error))
        {
            return false;
        }
    }

    // The setting 「作为双向途经点」 is sent whole, with a grant added or taken out, or turned on or off.
    private async Task<string?> SetWaypointAsync(MeshNetwork network, JsonElement setting) =>
        await SendAsync("runtime_control", MeshControl.SetBidirectionalWaypoint(network.Id, setting));

    private async Task AddGrantAsync(MeshWaypointShown waypoint)
    {
        if (strings is null || answers?.Status.Network is not { } network)
        {
            return;
        }
        await ShowDialogAsync(new MeshGrantDialog(
            strings,
            waypoint.Members,
            grant => SetWaypointAsync(network, MeshBidirectional.SettingFor(waypoint.Enabled, new List<MeshGrant>(waypoint.Grants) { grant }))));
    }

    // Sends the whole list of paths after taking one out and putting one in (the core takes the list, not a change).
    private async Task<string?> SetPathsAsync(MeshNetwork network, string? remove, MeshPathDraft? add)
    {
        if (demo)
        {
            return "demo_change";
        }
        if (answers is null || MeshPathEditing.Routing(answers.Status.Raw, remove, add) is not { } list)
        {
            // A member on the path has no virtual address.
            return "path_address";
        }
        return await SendAsync("runtime_control", MeshControl.SetPaths(network.Id, list));
    }

    // Removing a path is not asked about: it is done, and said with the way back (T0).
    private async Task RemovePathAsync(MeshCustomShown path)
    {
        if (strings is null || answers?.Status.Network is not { } network)
        {
            return;
        }
        var slot = MeshPathEditing.Current(answers.Status.Raw).FirstOrDefault(item => item.Id == path.Id);
        if (slot is null)
        {
            return;
        }
        refusal = null;
        var problem = await SetPathsAsync(network, slot.Id, null);
        if (problem is not null)
        {
            refusal = problem;
            if (active)
            {
                Draw(force: true);
            }
            return;
        }
        removedPath = slot;
        UndoBar.Message = strings.Format("mesh.path.removed", path.Target);
        UndoBar.IsOpen = true;
        undoTimer.Stop();
        undoTimer.Start();
        if (active)
        {
            Draw(force: true);
        }
    }

    private async void OnUndoRemoval(object sender, RoutedEventArgs e)
    {
        if (removedGrant is { } taken)
        {
            ClearUndo();
            await ChangeAsync("waypoint", network =>
            {
                var current = ownShown?.Waypoint;
                return MeshControl.SetBidirectionalWaypoint(
                    network.Id,
                    MeshBidirectional.SettingFor(current?.Enabled ?? true, MeshBidirectional.WithGrantAt(current?.Grants ?? [], taken.Grant, taken.Place)));
            });
            return;
        }
        if (removedPath is not { } slot || answers?.Status.Network is not { } network)
        {
            return;
        }
        ClearUndo();
        var problem = await SetPathsAsync(network, null, slot.Draft);
        refusal = problem;
        if (active)
        {
            Draw(force: true);
        }
    }

    // The bar was closed by the person: the way back is gone.
    private void OnUndoClosed(InfoBar sender, InfoBarClosedEventArgs args)
    {
        removedPath = null;
        removedGrant = null;
        undoTimer.Stop();
    }

    private void ClearUndo()
    {
        removedPath = null;
        removedGrant = null;
        undoTimer.Stop();
        UndoBar.IsOpen = false;
    }
}
