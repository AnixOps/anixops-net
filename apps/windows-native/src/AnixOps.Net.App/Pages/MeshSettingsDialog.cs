using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// 网络设置: whether internal domain names resolve (a switch, in effect at once), their suffix (kept with 保存) and the default routing (in
/// effect at once). A part the snapshot has no field for is not offered. The changes are sent by the page; a refusal puts the control
/// back as it was and is said in the dialog.
/// </summary>
internal sealed class MeshSettingsDialog : ContentDialog
{
    private readonly Strings strings;
    private readonly InfoBar bar = MeshDialogs.ErrorBar("Mesh.Settings.Error");
    private readonly Func<bool, string, Task<string?>> setDns;
    private readonly Func<string, Task<string?>> setPolicy;

    // What the core has now: the controls go back to it when a change is refused.
    private bool enabled;
    private string suffix;
    private string policy;
    private bool setting;
    private ToggleSwitch? toggle;
    private TextBox? suffixBox;
    private Button? saveButton;
    private RadioButtons? policyChoices;
    private readonly string? readOnlyNote;

    public MeshSettingsDialog(Strings strings, MeshSettings settings, Func<bool, string, Task<string?>> setDns, Func<string, Task<string?>> setPolicy)
    {
        this.strings = strings;
        this.setDns = setDns;
        this.setPolicy = setPolicy;
        enabled = settings.DnsEnabled ?? false;
        suffix = settings.Suffix ?? MeshSettings.DefaultSuffix;
        policy = settings.Policy == "hops" ? "hops" : "latency";
        readOnlyNote = MeshPaths.ReadOnlyNote(settings.DeviceManaged, settings.NotSaved);
        MeshDialogs.Prepare(this, strings, strings["mesh.action.network_settings"], "Mesh.Settings.Dialog");
        CloseButtonText = strings["action.close"];
        // Closing is not the main action of this dialog: its one button keeps the default look (actions A1, E1).
        DefaultButton = ContentDialogButton.None;
        var column = MeshDialogs.Column(440);
        if (settings.DnsEnabled is not null)
        {
            column.Children.Add(Domains());
        }
        if (settings.Policy is not null)
        {
            column.Children.Add(Routing());
        }
        if (settings.DnsEnabled is null && settings.Policy is null)
        {
            // With no engine running nothing was refused: the settings simply wait for it.
            column.Children.Add(MeshDialogs.Note(strings[settings.EngineRunning ? "mesh.failure.unsupported" : "mesh.settings.offline"], "Mesh.Settings.None"));
        }
        column.Children.Add(bar);
        Content = column;
    }

    // 内网域名: the switch, and the suffix with its button.
    private StackPanel Domains()
    {
        var part = new StackPanel { Spacing = 8 };
        part.Children.Add(MeshDialogs.Heading(strings["mesh.domain"]));

        var row = new Grid { ColumnSpacing = 16 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.Children.Add(new TextBlock
        {
            Text = strings["mesh.settings.dns_enabled"],
            VerticalAlignment = VerticalAlignment.Center,
            Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
            TextWrapping = TextWrapping.Wrap,
        });
        toggle = new ToggleSwitch { IsOn = enabled, OnContent = string.Empty, OffContent = string.Empty, MinWidth = 0 };
        AutomationProperties.SetAutomationId(toggle, "Mesh.Settings.Dns");
        AutomationProperties.SetName(toggle, strings["mesh.settings.dns_enabled"]);
        toggle.Toggled += OnDnsToggled;
        Grid.SetColumn(toggle, 1);
        row.Children.Add(toggle);
        part.Children.Add(row);

        var line = new Grid { ColumnSpacing = 8 };
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        suffixBox = new TextBox { Header = strings["mesh.settings.suffix"], Text = suffix, IsSpellCheckEnabled = false };
        AutomationProperties.SetAutomationId(suffixBox, "Mesh.Settings.Suffix");
        AutomationProperties.SetName(suffixBox, strings["mesh.settings.suffix"]);
        suffixBox.TextChanged += (_, _) => saveButton!.IsEnabled = suffixBox.Text.Trim() != suffix;
        line.Children.Add(suffixBox);
        saveButton = new Button
        {
            Content = strings["action.save"],
            VerticalAlignment = VerticalAlignment.Bottom,
            IsEnabled = false,
            Style = (Style)Application.Current.Resources["AccentButtonStyle"],
        };
        AutomationProperties.SetAutomationId(saveButton, "Mesh.Settings.Save");
        saveButton.Click += OnSaveSuffix;
        Grid.SetColumn(saveButton, 1);
        line.Children.Add(saveButton);
        part.Children.Add(line);
        return part;
    }

    // 默认选路: the two policies, in effect at once.
    private StackPanel Routing()
    {
        var part = new StackPanel { Spacing = 8 };
        part.Children.Add(MeshDialogs.Heading(strings["mesh.paths.default"]));
        if (readOnlyNote is not null)
        {
            // Device-managed or not saved here: the value as plain text and the one sentence that says why it is not a choice.
            var value = new TextBlock
            {
                Text = strings["mesh.policy." + policy],
                Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
                TextWrapping = TextWrapping.Wrap,
            };
            AutomationProperties.SetAutomationId(value, "Mesh.Settings.Policy.Value");
            part.Children.Add(value);
            part.Children.Add(MeshDialogs.Note(strings[readOnlyNote], "Mesh.Settings.Policy.Managed"));
            return part;
        }
        policyChoices = new RadioButtons { MaxColumns = 1 };
        AutomationProperties.SetAutomationId(policyChoices, "Mesh.Settings.Policy");
        AutomationProperties.SetName(policyChoices, strings["mesh.paths.default"]);
        foreach (var value in new[] { "latency", "hops" })
        {
            var item = new RadioButton { Content = strings["mesh.policy." + value] };
            AutomationProperties.SetAutomationId(item, "Mesh.Settings.Policy." + value);
            policyChoices.Items.Add(item);
        }
        policyChoices.SelectedIndex = policy == "hops" ? 1 : 0;
        policyChoices.SelectionChanged += OnPolicyChosen;
        part.Children.Add(policyChoices);
        return part;
    }

    private async void OnDnsToggled(object sender, RoutedEventArgs e)
    {
        if (setting || toggle is null)
        {
            return;
        }
        var wanted = toggle.IsOn;
        toggle.IsEnabled = false;
        MeshDialogs.Say(bar, null);
        var problem = await setDns(wanted, suffix);
        if (problem is null)
        {
            enabled = wanted;
        }
        else
        {
            MeshDialogs.Say(bar, MeshText.Failure(strings, problem));
            setting = true;
            toggle.IsOn = enabled;
            setting = false;
        }
        toggle.IsEnabled = true;
    }

    private async void OnSaveSuffix(object sender, RoutedEventArgs e)
    {
        if (suffixBox is null || saveButton is null)
        {
            return;
        }
        var wanted = suffixBox.Text.Trim();
        MeshDialogs.Say(bar, null);
        if (!MeshSettings.ValidSuffix(wanted))
        {
            MeshDialogs.Say(bar, strings["mesh.settings.suffix_invalid"]);
            return;
        }
        saveButton.IsEnabled = false;
        var problem = await setDns(enabled, wanted);
        if (problem is null)
        {
            suffix = wanted;
        }
        else
        {
            MeshDialogs.Say(bar, MeshText.Failure(strings, problem));
        }
        saveButton.IsEnabled = suffixBox.Text.Trim() != suffix;
    }

    private async void OnPolicyChosen(object sender, SelectionChangedEventArgs e)
    {
        if (setting || policyChoices is null || policyChoices.SelectedIndex < 0)
        {
            return;
        }
        var wanted = policyChoices.SelectedIndex == 1 ? "hops" : "latency";
        if (wanted == policy)
        {
            return;
        }
        policyChoices.IsEnabled = false;
        MeshDialogs.Say(bar, null);
        var problem = await setPolicy(wanted);
        if (problem is null)
        {
            policy = wanted;
        }
        else
        {
            MeshDialogs.Say(bar, MeshText.Failure(strings, problem));
            setting = true;
            policyChoices.SelectedIndex = policy == "hops" ? 1 : 0;
            setting = false;
        }
        policyChoices.IsEnabled = true;
    }
}
