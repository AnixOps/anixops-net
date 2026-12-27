using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>A form dialog that knows whether the person changed anything in it (C4: leaving it then asks 放弃更改？).</summary>
internal interface IDirtyDialog
{
    bool IsDirty { get; }
}

/// <summary>放弃更改？ (actions.md C4): asked once when a form with edits is cancelled. 继续编辑 is the default; 放弃 is the danger button.
/// A ContentDialog cannot be nested, so the page shows this one after the form has closed and shows the form again on 继续编辑.</summary>
internal sealed class MeshDiscardDialog : ContentDialog
{
    public MeshDiscardDialog(Strings strings)
    {
        MeshDialogs.Prepare(this, strings, strings["form.discard_title"], "Mesh.Discard.Dialog");
        PrimaryButtonText = strings["action.discard"];
        PrimaryButtonStyle = (Style)Application.Current.Resources["DangerButtonStyle"];
        CloseButtonText = strings["action.keep_editing"];
        DefaultButton = ContentDialogButton.Close;
        Content = MeshDialogs.Note(strings["form.discard_body"], "Mesh.Discard.Body");
    }
}

/// <summary>
/// The forms of the mesh page: the request to change the region, the form of 添加网络, the network settings and the editor of a custom
/// path. Each is a ContentDialog; what it sends is the page's (a function that answers with the reason it was refused, or null),
/// so that demo mode, the link and the refusals are dealt with in one place. What a sentence says is the catalogue's; the
/// rules of what is valid are <c>MeshNetworkForm</c>, <c>MeshSettings</c> and <c>MeshPathEditing</c>.
/// </summary>
internal static class MeshDialogs
{
    /// <summary>The look every dialog of the page starts from: the system's dialog, the interface language (a dialog is not under the
    /// window's root), the title.</summary>
    public static void Prepare(ContentDialog dialog, Strings strings, string title, string id)
    {
        dialog.Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"];
        dialog.Title = title;
        dialog.Language = UiLanguage.Tag(strings.Language);
        DialogLife.Tidy(dialog);
        AutomationProperties.SetAutomationId(dialog, id);
    }

    /// <summary>The column the fields of a dialog stand in.</summary>
    public static StackPanel Column(double width) => new() { Width = width, Spacing = 16 };

    /// <summary>Lets a dialog be as wide as a column of <paramref name="contentWidth"/>: the system's dialog is 548 wide at most, 500 of it
    /// inside its 24 padding, and a wider column sticks out of the panel at the right. The width is the content, the padding on both sides
    /// and the 1 border on both sides (the same as the ContentDialogMaxWidth resource of SubscriptionsDialog.xaml).</summary>
    public static void WidenFor(ContentDialog dialog, double contentWidth) =>
        dialog.Resources["ContentDialogMaxWidth"] = contentWidth + (2 * 24) + (2 * 1);

    /// <summary>A heading of a part of a dialog: a level of its own, not bold for emphasis.</summary>
    public static TextBlock Heading(string text)
    {
        var heading = new TextBlock { Text = text, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], TextWrapping = TextWrapping.Wrap };
        AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level2);
        return heading;
    }

    /// <summary>A line of explanation under a field: the size of the values, in label 2. The style carries the brush as a ThemeResource, so
/// that it follows the theme of the dialog (a brush looked up in the application's resources stayed dark on a dark dialog).</summary>
    public static TextBlock Note(string text, string? id = null)
    {
        var note = new TextBlock { Text = text, Style = (Style)Application.Current.Resources["SecondaryBodyTextStyle"], TextWrapping = TextWrapping.Wrap };
        if (id is not null)
        {
            AutomationProperties.SetAutomationId(note, id);
        }
        return note;
    }

    /// <summary>A line with a label and the platform's own switch at its end (an instant-effect or form setting is a switch, never a check box).</summary>
    public static (Grid Row, ToggleSwitch Switch) SwitchRow(string label, string id, bool on)
    {
        var row = new Grid { ColumnSpacing = 16 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.Children.Add(new TextBlock
        {
            Text = label,
            VerticalAlignment = VerticalAlignment.Center,
            Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
            TextWrapping = TextWrapping.Wrap,
        });
        var toggle = new ToggleSwitch { IsOn = on, OnContent = string.Empty, OffContent = string.Empty, MinWidth = 0 };
        AutomationProperties.SetAutomationId(toggle, id);
        AutomationProperties.SetName(toggle, label);
        Grid.SetColumn(toggle, 1);
        row.Children.Add(toggle);
        return (row, toggle);
    }

    /// <summary>Where a refusal or a mistake of the form is said, in the dialog itself.</summary>
    public static InfoBar ErrorBar(string id)
    {
        var bar = new InfoBar { Severity = InfoBarSeverity.Error, IsClosable = false, IsOpen = false };
        AutomationProperties.SetAutomationId(bar, id);
        return bar;
    }

    public static void Say(InfoBar bar, string? message)
    {
        bar.Message = message ?? "";
        bar.IsOpen = message is not null;
    }

    public static async Task<T> WithProgressAsync<T>(Task<T> operation, Panel progress, ProgressRing ring, TextBlock label, string message)
    {
        var delay = Task.Delay(300);
        if (await Task.WhenAny(operation, delay) == operation || operation.IsCompleted)
        {
            return await operation;
        }

        var minimum = Task.Delay(400);
        progress.Visibility = Visibility.Visible;
        ring.IsActive = true;
        ring.StartBringIntoView();
        try
        {
            // The first 300 ms precede the indicator.
            if (await Task.WhenAny(operation, Task.Delay(1700)) != operation && !operation.IsCompleted)
            {
                label.Text = message;
                label.Visibility = Visibility.Visible;
                if (FrameworkElementAutomationPeer.CreatePeerForElement(label) is { } peer)
                {
                    peer.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
                }
            }
            return await operation;
        }
        finally
        {
            await minimum;
            ring.IsActive = false;
            progress.Visibility = label.Visibility = Visibility.Collapsed;
        }
    }

    /// <summary>
    /// Makes the primary button wait for what it sends: the button is off meanwhile, a refusal keeps the dialog open and is said in
    /// the dialog's bar, and a success closes it.
    /// </summary>
    public static void OnPrimary(ContentDialog dialog, InfoBar bar, Strings strings, Func<string?> check, Func<Task<string?>> send,
        Func<bool>? canRetry = null)
    {
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                Say(bar, null);
                if (check() is { } mistake)
                {
                    args.Cancel = true;
                    Say(bar, mistake);
                    return;
                }
                dialog.IsPrimaryButtonEnabled = false;
                var problem = await send();
                if (problem is not null)
                {
                    args.Cancel = true;
                    Say(bar, MeshText.Failure(strings, problem));
                    if (dialog is MeshNetworkDialog network)
                    {
                        AutomationProperties.SetName(bar, bar.Message);
                        network.RevealRefusal();
                    }
                }
            }
            finally
            {
                dialog.IsPrimaryButtonEnabled = canRetry?.Invoke() ?? true;
                deferral.Complete();
            }
        };
    }
}

/// <summary>申请变更: the target region (each with its median latency where one was measured), an optional reason, and the line that says what a change
/// does to the virtual address over 提交申请.</summary>
internal sealed class MeshRegionDialog : ContentDialog, IDirtyDialog
{
    private Func<string> state = () => "";
    private string initial = "";

    public bool IsDirty => state() != initial;

    public MeshRegionDialog(Strings strings, IReadOnlyList<MeshRegionTarget> targets, string? preselected, Func<string, string?, Task<string?>> submit)
    {
        MeshDialogs.Prepare(this, strings, strings["mesh.region.request"], "Mesh.Region.Dialog");
        PrimaryButtonText = strings["mesh.region.submit"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Primary;
        var column = MeshDialogs.Column(440);
        column.Children.Add(MeshDialogs.Heading(strings["mesh.region.target"]));

        var choices = new RadioButtons { MaxColumns = 1 };
        AutomationProperties.SetAutomationId(choices, "Mesh.Region.Targets");
        AutomationProperties.SetName(choices, strings["mesh.region.target"]);
        foreach (var target in targets)
        {
            var name = MeshText.Region(strings, target.Code);
            var text = target.LatencyMs is { } ms ? name + " · " + strings.Format("proxies.delay.ms", ms) : name;
            var item = new RadioButton { Content = text };
            AutomationProperties.SetAutomationId(item, "Mesh.Region.Target." + target.Code);
            choices.Items.Add(item);
        }
        var chosen = targets.ToList().FindIndex(target => target.Code == preselected);
        choices.SelectedIndex = targets.Count == 0 ? -1 : chosen < 0 ? 0 : chosen;
        if (targets.Count == 0)
        {
            column.Children.Add(MeshDialogs.Note(strings["mesh.region.no_targets"], "Mesh.Region.NoTargets"));
            IsPrimaryButtonEnabled = false;
        }
        else
        {
            column.Children.Add(choices);
        }

        var reason = new TextBox
        {
            Header = strings["mesh.region.reason_field"],
            AcceptsReturn = true,
            TextWrapping = TextWrapping.Wrap,
            MinHeight = 88,
            MaxLength = MeshControl.MaxReason,
            IsSpellCheckEnabled = false,
        };
        AutomationProperties.SetAutomationId(reason, "Mesh.Region.Reason");
        AutomationProperties.SetName(reason, strings["mesh.region.reason_field"]);
        column.Children.Add(reason);
        column.Children.Add(MeshDialogs.Note(strings["mesh.region.warning"], "Mesh.Region.Warning"));
        var bar = MeshDialogs.ErrorBar("Mesh.Region.Error");
        column.Children.Add(bar);
        Content = column;

        state = () => choices.SelectedIndex + "|" + reason.Text;
        initial = state();

        MeshDialogs.OnPrimary(
            this,
            bar,
            strings,
            () => null,
            () =>
            {
                var at = choices.SelectedIndex;
                return at < 0 || at >= targets.Count ? Task.FromResult<string?>("invalid_argument") : submit(targets[at].Code, MeshControl.Reason(reason.Text));
            });
    }
}

/// <summary>添加或编辑网络: name, secret, peers, virtual address (blank is automatic), the range of an automatic address, encryption, and (add only) the switch 内网域名. The region is the network's to assign.</summary>
internal sealed class MeshNetworkDialog : ContentDialog, IDirtyDialog
{
    private readonly Func<bool> dirty;
    public bool IsDirty => dirty();
    /// <summary>Scrolls the form to the refusal once the bar shows it.</summary>
    public Action RevealRefusal { get; private set; } = () => { };

    public MeshNetworkDialog(Strings strings, IReadOnlyCollection<string> taken,
        Func<JsonElement, Task<JsonElement>> reviewForm, Func<JsonElement, Task<JsonElement>> planForm,
        Func<MeshNetworkForm, Task<string?>> submit, MeshNetworkForm? prefill = null)
    {
        var submission = new MeshNetworkSubmission(prefill);
        var editing = prefill is not null;
        var id = editing ? "Mesh.Edit." : "Mesh.Add.";
        var title = editing ? strings.Format("mesh.edit.title", prefill!.Name) : strings["mesh.network.add"];
        MeshDialogs.Prepare(this, strings, title, id + "Dialog");
        PrimaryButtonText = strings[editing ? "action.save" : "mesh.join"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Primary;
        var column = new StackPanel { MaxWidth = 440, Spacing = 16 };

        var name = new TextBox { Header = strings["mesh.add.name"], Text = prefill?.Name ?? "", IsReadOnly = editing, IsSpellCheckEnabled = false };
        AutomationProperties.SetAutomationId(name, id + "Name");
        AutomationProperties.SetName(name, strings["mesh.add.name"]);
        var secret = new PasswordBox { Header = strings["mesh.add.secret"], PlaceholderText = editing ? strings["mesh.edit.keep_secret"] : "" };
        AutomationProperties.SetAutomationId(secret, id + "Secret");
        AutomationProperties.SetName(secret, strings["mesh.add.secret"]);
        var peers = new TextBox
        {
            Header = strings["mesh.add.peers"],
            PlaceholderText = "203.0.113.10:11010",
            AcceptsReturn = true,
            TextWrapping = TextWrapping.Wrap,
            MinHeight = 76,
            IsSpellCheckEnabled = false,
        };
        peers.Text = prefill?.Peers ?? "";
        AutomationProperties.SetAutomationId(peers, id + "Peers");
        AutomationProperties.SetName(peers, strings["mesh.add.peers"]);
        // The example is the catalogue's (a documentation range); the hint says that blank is automatic.
        var address = new TextBox { Header = strings["mesh.address"], IsSpellCheckEnabled = false };
        address.Text = prefill?.Address ?? "";
        AutomationProperties.SetAutomationId(address, id + "Address");
        AutomationProperties.SetName(address, strings["mesh.address"]);
        var range = new TextBox { Header = strings["mesh.add.range"], IsSpellCheckEnabled = false };
        range.Text = prefill?.Range ?? "";
        // The ids are whole literals so that the parity gate (docs/parity/features.json, M3) finds them in the package.
        AutomationProperties.SetAutomationId(range, editing ? "Mesh.Edit.Range" : "Mesh.Add.Range");
        AutomationProperties.SetName(range, strings["mesh.add.range"]);
        // 内网域名: on at first for a network of one's own (1.4.0); a saved network's switch is in its settings.
        var (dnsRow, dns) = MeshDialogs.SwitchRow(strings["mesh.add.dns"], editing ? "Mesh.Edit.Dns" : "Mesh.Add.Dns", true);
        var security = new RadioButtons { Header = strings["mesh.security"], MaxColumns = 1 };
        // No selection until the user picks a mode (add): nothing is preselected.
        var forwardSecrecy = new RadioButton { Content = strings["mesh.security.forward_secrecy"] };
        var standard = new RadioButton { Content = strings["mesh.add.standard"] };
        AutomationProperties.SetAutomationId(forwardSecrecy, id + "Security.ForwardSecrecy");
        AutomationProperties.SetAutomationId(standard, id + "Security.Standard");
        security.Items.Add(forwardSecrecy);
        security.Items.Add(standard);
        security.SelectedIndex = prefill?.Standard switch { true => 1, false => 0, _ => -1 };
        AutomationProperties.SetAutomationId(security, id + "Security");
        AutomationProperties.SetName(security, strings["mesh.security"]);
        var standardNote = MeshDialogs.Note(strings["mesh.add.standard_note"], id + "StandardNote");
        var bar = MeshDialogs.ErrorBar(id + "Error");
        var retry = new Button { Content = strings["mesh.retry"] };
        AutomationProperties.SetAutomationId(retry, id + "Retry");
        var ring = new ProgressRing { Width = 16, Height = 16 };
        AutomationProperties.SetAutomationId(ring, id + "Saving");
        AutomationProperties.SetName(ring, strings["mesh.edit.saving"]);
        var saving = MeshDialogs.Note("");
        saving.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(saving, AutomationLiveSetting.Polite);
        var progress = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed };
        progress.Children.Add(ring);
        progress.Children.Add(saving);

        // The bar is the first thing of the form: a narrow dialog scrolls, and a refusal or a mistake said at the end of the form was
        // outside the viewport (the dialog opens at its top, and the scroll viewer is moved back there to say it).
        column.Children.Add(bar);
        column.Children.Add(name);
        column.Children.Add(secret);
        var peerBlock = new StackPanel { Spacing = 4 };
        peerBlock.Children.Add(peers);
        peerBlock.Children.Add(MeshDialogs.Note(strings["mesh.add.peers_hint"], id + "PeersHint"));
        column.Children.Add(peerBlock);
        var addressBlock = new StackPanel { Spacing = 4 };
        addressBlock.Children.Add(address);
        // Until the shared layer has answered, the note is the required one and there is no range field; its answer replaces both.
        var addressHint = MeshDialogs.Note(strings[MeshAddressPlan.DefaultHint], id + "AddressHint");
        addressBlock.Children.Add(addressHint);
        column.Children.Add(addressBlock);
        var rangeBlock = new StackPanel { Spacing = 4 };
        rangeBlock.Children.Add(range);
        rangeBlock.Children.Add(MeshDialogs.Note(strings["mesh.add.range_hint"], id + "RangeHint"));
        rangeBlock.Visibility = Visibility.Collapsed;
        column.Children.Add(rangeBlock);
        TextBox? listen = null;
        if (prefill?.Listen is { } port)
        {
            listen = new TextBox { Header = strings["mesh.edit.listen"], Text = port, IsSpellCheckEnabled = false };
            AutomationProperties.SetAutomationId(listen, id + "Listen");
            AutomationProperties.SetName(listen, strings["mesh.edit.listen"]);
            column.Children.Add(listen);
        }
        var securityBlock = new StackPanel { Spacing = 4 };
        securityBlock.Children.Add(security);
        securityBlock.Children.Add(standardNote);
        column.Children.Add(securityBlock);
        if (!editing)
        {
            column.Children.Add(dnsRow);
        }
        if (editing)
        {
            column.Children.Add(MeshDialogs.Note(strings["mesh.edit.reconnect"], id + "Reconnect"));
        }
        if (editing)
        {
            column.Children.Add(progress);
        }
        // In a window of the least height the form is taller than the dialog may be: the form scrolls in a scroll area of its own whose
        // height follows the window (the dialog's title and buttons stay in view), and what the user needs to read is scrolled to
        // explicitly after the layout pass: the refusal when there is one, else the explanation of the chosen encryption mode.
        // The system's scroll-into-view request did not move a dialog's own scroll area reliably, so it is not used here.
        var scroller = new ScrollViewer
        {
            Content = column,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollMode = ScrollMode.Auto,
            HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };
        Content = scroller;
        // What a dialog spends outside its content, measured on the default ContentDialog template: the title row (about 64), the
        // button row with its paddings (about 88), the dialog's own paddings (about 24) and the margin between the dialog and the
        // window (about 56). An empirical allowance: the scroll area never needs more than the window's height minus this.
        const double chrome = 232;
        void FitToWindow()
        {
            if (XamlRoot is { } root)
            {
                scroller.MaxHeight = Math.Max(160, root.Size.Height - chrome);
            }
        }
        // The scroll is a request, not a single call: the extent of the form changes when a block above the target is shown or hidden,
        // when a hint wraps differently or when the window is resized, and a view change asked for before that clamps to the old extent
        // or is undone by the focus (the first field has it when the dialog opens). The request therefore stays open on a short timer
        // (not on a count of layout passes, which other layout work burns within a frame) until the target has been wholly in view on two
        // consecutive ticks, or about two seconds have passed. Every new request restarts it. Nothing moves the form without a request.
        const int tickMs = 50;
        const int stableTicks = 2;
        const int maxTicks = 40;
        var ticks = 0;
        var stable = 0;
        Microsoft.UI.Dispatching.DispatcherQueueTimer? scrollTimer = null;
        bool ScrollOnce()
        {
            FrameworkElement? target = bar.IsOpen ? bar
                : security.SelectedIndex == 1 && standardNote.Visibility == Visibility.Visible ? standardNote : null;
            if (target is null)
            {
                return true;
            }
            scroller.UpdateLayout();
            var top = target.TransformToVisual(column).TransformPoint(new Windows.Foundation.Point(0, 0)).Y;
            var bottom = top + target.ActualHeight;
            var offset = scroller.VerticalOffset;
            var viewport = scroller.ViewportHeight;
            var wanted = top < offset ? top : bottom > offset + viewport ? bottom - viewport : offset;
            if (Math.Abs(wanted - offset) > 0.5)
            {
                scroller.ChangeView(null, wanted, null, disableAnimation: true);
                return false;
            }
            return true;
        }
        void StopScroll() => scrollTimer?.Stop();
        void OnScrollTick(Microsoft.UI.Dispatching.DispatcherQueueTimer sender, object args)
        {
            stable = ScrollOnce() ? stable + 1 : 0;
            if (stable >= stableTicks || ++ticks > maxTicks)
            {
                StopScroll();
            }
        }
        void ShowWhatMatters()
        {
            ticks = 0;
            stable = 0;
            if (scrollTimer is null)
            {
                scrollTimer = DispatcherQueue.CreateTimer();
                scrollTimer.Interval = TimeSpan.FromMilliseconds(tickMs);
                scrollTimer.IsRepeating = true;
                scrollTimer.Tick += OnScrollTick;
            }
            if (!scrollTimer.IsRunning)
            {
                scrollTimer.Start();
            }
            DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () => ScrollOnce());
        }
        void OnRootChanged(XamlRoot sender, XamlRootChangedEventArgs args) => FitToWindow();
        XamlRoot? watched = null;
        Opened += (_, _) =>
        {
            FitToWindow();
            if (XamlRoot is { } root && !ReferenceEquals(watched, root))
            {
                if (watched is not null)
                {
                    watched.Changed -= OnRootChanged;
                }
                watched = root;
                root.Changed += OnRootChanged;
            }
            ShowWhatMatters();
        };
        Closed += (_, _) =>
        {
            StopScroll();
            if (watched is not null)
            {
                watched.Changed -= OnRootChanged;
                watched = null;
            }
        };
        // Not on the height of the form (column.SizeChanged): the error bar also carries the live validation, so it opens, closes
        // and wraps while the user types, and every such change would scroll the field being typed in out of the viewport.
        // The scroll happens when the dialog opens, when the viewport changes, when the encryption is chosen and when a refusal is shown.
        scroller.SizeChanged += (_, _) => ShowWhatMatters();
        // The bar lies above every field: when it opens, closes or wraps while the form is scrolled, the fields below it move by the
        // bar's height at an unchanged offset, and a field just above the viewport comes into it while the one being typed in
        // slides away. The offset follows the bar so that the fields stay where the user left them; at the top nothing is moved.
        bar.SizeChanged += (_, args) =>
        {
            var change = args.NewSize.Height - args.PreviousSize.Height;
            // The column's spacing lies between the bar and the field below it only while the bar is shown.
            change += (args.NewSize.Height > 0 ? 1 : 0) * column.Spacing - (args.PreviousSize.Height > 0 ? 1 : 0) * column.Spacing;
            var offset = scroller.VerticalOffset;
            if (offset > 0 && Math.Abs(change) > 0.5)
            {
                scroller.ChangeView(null, Math.Max(0, offset + change), null, disableAnimation: true);
            }
        };
        security.SelectionChanged += (_, _) => ShowWhatMatters();
        RevealRefusal = ShowWhatMatters;

        MeshNetworkForm Form() => new(
            name.Text,
            secret.Password,
            peers.Text,
            address.Text,
            security.SelectedIndex switch { 0 => false, 1 => true, _ => null })
        {
            Listen = listen?.Text,
            Range = range.Text,
            Dns = dns.IsOn,
        };
        var initial = Form();
        var changed = false;
        var submitting = false;
        var canSubmit = false;
        var revision = 0;
        var checking = Task.CompletedTask;
        dirty = () => editing ? changed : Form() != initial;
        Closing += async (_, args) =>
        {
            if (submitting)
            {
                args.Cancel = true;
            }
            else if (!checking.IsCompleted)
            {
                var deferral = args.GetDeferral();
                try { await checking; }
                finally { deferral.Complete(); }
            }
        };

        void Busy(bool pending)
        {
            name.IsEnabled = secret.IsEnabled = peers.IsEnabled = address.IsEnabled = range.IsEnabled = security.IsEnabled = dns.IsEnabled = !pending;
            if (listen is not null)
            {
                listen.IsEnabled = !pending;
            }
            if (GetTemplateChild("CloseButton") is Button cancel)
            {
                cancel.IsEnabled = !pending;
            }
        }

        // The button stays off until the shared layer's review says the form is valid (and, for an edit, changed). The
        // address, the range and the encryption mode are the last fields that can keep it off, so their problems are said at once;
        // the others are said on pressing the button.
        void Refresh()
        {
            if (submitting)
            {
                return;
            }
            retry.IsEnabled = canSubmit = IsPrimaryButtonEnabled = false;
            standardNote.Visibility = security.SelectedIndex == 1 ? Visibility.Visible : Visibility.Collapsed;
            checking = ReviewAsync(++revision);
        }

        async Task ReviewAsync(int version)
        {
            var form = Form();
            try
            {
                // Every change asks the shared layer about the address and range: a short pause lets a typed word be one question.
                await Task.Delay(75);
                if (version != revision)
                {
                    return;
                }
                form = await submission.CheckAsync(form, reviewForm, planForm);
            }
            catch (Exception error) when (CoreCompat.Caught(error))
            {
                if (version == revision)
                {
                    changed = submission.IsDirty(form);
                    ShowRetry();
                    MeshDialogs.Say(bar, strings["mesh.failure.edit_validation"]);
                    AutomationProperties.SetName(bar, bar.Message);
                    RevealRefusal();
                }
                return;
            }
            if (version != revision || submitting)
            {
                return;
            }
            if (form.Plan is { } plan)
            {
                var hint = strings[plan.HintId];
                var hintChanged = addressHint.Text != hint;
                addressHint.Text = hint;
                var rangeShown = plan.AutoAddress ? Visibility.Visible : Visibility.Collapsed;
                if (rangeBlock.Visibility != rangeShown)
                {
                    rangeBlock.Visibility = rangeShown;
                    // The range field and its hint lie above the encryption explanation: when the shared layer's answer shows or hides
                    // them after the dialog opened, the explanation moves out of the viewport at an unchanged offset. Only a change of
                    // the block scrolls, so that typing in a field never moves the form.
                    ShowWhatMatters();
                }
                else if (hintChanged && address.FocusState == FocusState.Unfocused)
                {
                    // The hint of another kind of address wraps differently at the least width; not while the address is being typed.
                    ShowWhatMatters();
                }
            }
            changed = submission.IsDirty(form);
            canSubmit = IsPrimaryButtonEnabled = submission.CanSubmit(form, out var problem, out var line);
            bar.ActionButton = null;
            string? message = null;
            if (!editing && form.Review?.InvalidPeer is { } invalidPeer)
            {
                message = MeshNetworkForm.Text(strings, MeshFormProblem.Peer, invalidPeer);
            }
            else if (problem is { } issue
                && (editing || issue is MeshFormProblem.Peer or MeshFormProblem.Address or MeshFormProblem.AddressMissing or MeshFormProblem.Range
                    or MeshFormProblem.RangeWithAddress or MeshFormProblem.AutoNeedsStandard or MeshFormProblem.EncryptionMissing))
            {
                message = MeshNetworkForm.Text(strings, issue, line);
            }
            MeshDialogs.Say(bar, message);
            AutomationProperties.SetName(bar, bar.Message);
        }

        void ShowRetry()
        {
            retry.IsEnabled = true;
            bar.ActionButton = retry;
        }

        async Task<string?> SaveAsync()
        {
            if (submitting || !canSubmit)
            {
                return "invalid_argument";
            }
            submitting = true;
            try
            {
                Busy(true);
                var save = submission.SendAsync(Form(), reviewForm, planForm, submit, static _ => { });
                var problem = editing
                    ? await MeshDialogs.WithProgressAsync(save, progress, ring, saving, strings["mesh.edit.saving"])
                    : await save;
                if (submission.ReviewFailed)
                {
                    canSubmit = false;
                    ShowRetry();
                    return "edit_validation";
                }
                return (editing, problem) switch
                {
                    (true, "not_found") => "edit_switched",
                    (true, "other") => "edit_save_failed",
                    _ => problem,
                };
            }
            finally
            {
                Busy(false);
                submitting = false;
            }
        }
        name.TextChanged += (_, _) => Refresh();
        secret.PasswordChanged += (_, _) => Refresh();
        peers.TextChanged += (_, _) => Refresh();
        address.TextChanged += (_, _) => Refresh();
        range.TextChanged += (_, _) => Refresh();
        dns.Toggled += (_, _) => Refresh();
        if (listen is not null)
        {
            listen.TextChanged += (_, _) => Refresh();
        }
        security.SelectionChanged += (_, _) => Refresh();
        retry.Click += (_, _) => Refresh();
        Refresh();

        MeshDialogs.OnPrimary(
            this,
            bar,
            strings,
            () => !editing && taken.Contains(Form().TrimmedName) ? strings["mesh.add.taken"] : null,
            SaveAsync,
            () => canSubmit && !submitting);
    }
}

/// <summary>移除网络: the question names the network and the button repeats the verb (D2); it is the platform's own question, with no name to type.
/// Cancel has the focus and answers Enter (D6). The confirming button is the one filled in the danger colour (E4).</summary>
internal sealed partial class MeshRemoveDialog : ContentDialog
{
    public MeshRemoveDialog(Strings strings, string network, Func<Task<string?>> remove)
    {
        InitializeComponent();
        MeshDialogs.Prepare(this, strings, strings.Format("mesh.network.remove_title", network), "Mesh.Remove.Dialog");
        PrimaryButtonText = strings["mesh.network.remove"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Close;
        Body.Text = strings["mesh.network.remove_body"];
        MeshDialogs.OnPrimary(this, Problem, strings, () => null, remove);
    }
}

/// <summary>命名: the name of one device of an advertised subnet, kept on this device only.</summary>
internal sealed class MeshDeviceDialog : ContentDialog, IDirtyDialog
{
    private readonly TextBox name = new();
    private readonly string initial;

    public bool IsDirty => name.Text.Trim() != initial;

    /// <param name="save">Saves the name, or removes it when empty; answers the reason it was refused, or null.</param>
    public MeshDeviceDialog(Strings strings, string address, string current, Func<string, Task<string?>> save)
    {
        initial = current;
        MeshDialogs.Prepare(this, strings, strings.Format("mesh.device.name_title", address), "Mesh.Device.Dialog");
        PrimaryButtonText = strings["action.save"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Primary;

        var column = MeshDialogs.Column(360);
        var bar = MeshDialogs.ErrorBar("Mesh.Device.Error");
        name.Header = strings["mesh.device.name_field"];
        name.Text = current;
        name.MaxLength = 64;
        AutomationProperties.SetAutomationId(name, "Mesh.Device.Name");
        AutomationProperties.SetName(name, strings["mesh.device.name_field"]);
        column.Children.Add(name);
        column.Children.Add(MeshDialogs.Note(strings["mesh.device.name_note"], "Mesh.Device.Note"));
        column.Children.Add(bar);
        Content = column;

        MeshDialogs.OnPrimary(
            this,
            bar,
            strings,
            () => name.Text.Contains(',', StringComparison.Ordinal) ? MeshText.Failure(strings, "invalid_argument") : null,
            () => save(name.Text.Trim()));
    }
}
