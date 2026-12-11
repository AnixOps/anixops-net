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

    /// <summary>A line of explanation under a field: the size of the values, in label 2.</summary>
    public static TextBlock Note(string text, string? id = null)
    {
        var note = new TextBlock { Text = text, Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"], Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"], TextWrapping = TextWrapping.Wrap };
        if (id is not null)
        {
            AutomationProperties.SetAutomationId(note, id);
        }
        return note;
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
                    if (dialog is MeshNetworkDialog)
                    {
                        AutomationProperties.SetName(bar, bar.Message);
                        bar.StartBringIntoView();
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

/// <summary>添加或编辑网络: name, secret, peers, virtual address and encryption. The region is the network's to assign.</summary>
internal sealed class MeshNetworkDialog : ContentDialog, IDirtyDialog
{
    private readonly Func<bool> dirty;
    public bool IsDirty => dirty();

    public MeshNetworkDialog(Strings strings, IReadOnlyCollection<string> taken,
        Func<JsonElement, Task<JsonElement>> reviewForm,
        Func<MeshNetworkForm, Task<string?>> submit, MeshNetworkForm? prefill = null)
    {
        var submission = new MeshNetworkSubmission(prefill);
        var editing = prefill is not null;
        var id = editing ? "Mesh.Edit." : "Mesh.Add.";
        MeshDialogs.Prepare(this, strings, strings[editing ? "mesh.network.edit" : "mesh.network.add"], id + "Dialog");
        PrimaryButtonText = strings[editing ? "action.save" : "mesh.join"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Primary;
        var column = MeshDialogs.Column(440);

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
        var address = new TextBox { Header = strings["mesh.address"], PlaceholderText = "10.144.144.5/24", IsSpellCheckEnabled = false };
        address.Text = prefill?.Address ?? "";
        AutomationProperties.SetAutomationId(address, id + "Address");
        AutomationProperties.SetName(address, strings["mesh.address"]);
        var security = new ComboBox { Header = strings["mesh.security"], HorizontalAlignment = HorizontalAlignment.Stretch };
        security.Items.Add(strings["mesh.security.forward_secrecy"]);
        security.Items.Add(strings["mesh.add.standard"]);
        security.SelectedIndex = prefill?.Standard switch { true => 1, false => 0, _ => -1 };
        AutomationProperties.SetAutomationId(security, id + "Security");
        AutomationProperties.SetName(security, strings["mesh.security"]);
        var standardNote = MeshDialogs.Note(strings["mesh.add.standard_note"], id + "StandardNote");
        standardNote.Visibility = security.SelectedIndex == 1 ? Visibility.Visible : Visibility.Collapsed;
        security.SelectionChanged += (_, _) => standardNote.Visibility = security.SelectedIndex == 1 ? Visibility.Visible : Visibility.Collapsed;
        var bar = MeshDialogs.ErrorBar(id + "Error");

        column.Children.Add(name);
        column.Children.Add(secret);
        var peerBlock = new StackPanel { Spacing = 4 };
        peerBlock.Children.Add(peers);
        peerBlock.Children.Add(MeshDialogs.Note(strings["mesh.add.peers_hint"], id + "PeersHint"));
        column.Children.Add(peerBlock);
        column.Children.Add(address);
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
        if (editing)
        {
            column.Children.Add(MeshDialogs.Note(strings["mesh.edit.reconnect"], id + "Reconnect"));
        }
        column.Children.Add(bar);
        Content = column;

        MeshNetworkForm Form() => new(
            name.Text,
            secret.Password,
            peers.Text,
            address.Text,
            security.SelectedIndex switch { 0 => false, 1 => true, _ => null })
        {
            Listen = listen?.Text,
        };
        var initial = Form();
        var changed = false;
        var revision = 0;
        var checking = Task.CompletedTask;
        dirty = () => editing ? changed : Form() != initial;
        Closing += async (_, args) =>
        {
            if (submission.Pending)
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
            name.IsEnabled = secret.IsEnabled = peers.IsEnabled = address.IsEnabled = security.IsEnabled = !pending;
            if (listen is not null)
            {
                listen.IsEnabled = !pending;
            }
            if (GetTemplateChild("CloseButton") is Button cancel)
            {
                cancel.IsEnabled = !pending;
            }
        }

        void Refresh()
        {
            if (submission.Pending)
            {
                return;
            }
            IsPrimaryButtonEnabled = false;
            checking = ReviewAsync(++revision);
        }

        async Task ReviewAsync(int version)
        {
            var form = Form();
            try
            {
                if (submission.NeedsReview(form))
                {
                    await Task.Delay(75);
                    if (version != revision)
                    {
                        return;
                    }
                }
                form = await submission.CheckAsync(form, reviewForm);
            }
            catch (Exception error) when (CoreCompat.Caught(error))
            {
                if (version == revision)
                {
                    changed = submission.IsDirty(form);
                    MeshDialogs.Say(bar, MeshText.Failure(strings, CoreCompat.Incompatible(error) ? "unsupported" : "other"));
                    AutomationProperties.SetName(bar, bar.Message);
                    bar.StartBringIntoView();
                }
                return;
            }
            if (version != revision || submission.Pending)
            {
                return;
            }
            changed = submission.IsDirty(form);
            IsPrimaryButtonEnabled = submission.CanSubmit(form, out var problem, out var line);
            string? message = null;
            if (!editing && form.Review?.InvalidPeer is { } invalidPeer)
            {
                message = MeshNetworkForm.Text(strings, MeshFormProblem.Peer, invalidPeer);
            }
            else if (problem is { } issue
                && (editing || issue is MeshFormProblem.Address or MeshFormProblem.AddressMissing or MeshFormProblem.EncryptionMissing))
            {
                message = MeshNetworkForm.Text(strings, issue, line);
            }
            MeshDialogs.Say(bar, message);
            AutomationProperties.SetName(bar, bar.Message);
        }
        name.TextChanged += (_, _) => Refresh();
        secret.PasswordChanged += (_, _) => Refresh();
        peers.TextChanged += (_, _) => Refresh();
        address.TextChanged += (_, _) => Refresh();
        if (listen is not null)
        {
            listen.TextChanged += (_, _) => Refresh();
        }
        security.SelectionChanged += (_, _) => Refresh();
        Refresh();

        MeshDialogs.OnPrimary(
            this,
            bar,
            strings,
            () => !editing && taken.Contains(Form().TrimmedName) ? strings["mesh.add.taken"] : null,
            () => submission.SendAsync(Form(), reviewForm, submit, Busy),
            () => !submission.ReviewFailed);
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
