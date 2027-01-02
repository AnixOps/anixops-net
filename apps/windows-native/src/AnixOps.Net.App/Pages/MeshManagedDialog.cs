using System.Text.Json;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// 受管接入: joining with a credential of the control panel, leaving, and the native protocol switch of each managed network.
/// It asks the core what it shows every two seconds while it is open; the credential is only sent, never kept. A dialog cannot
/// be opened over a dialog, so what cannot be undone is confirmed in a flyout of its control.
/// </summary>
internal sealed class MeshManagedDialog : ContentDialog, IDirtyDialog
{
    private readonly Strings strings;
    private readonly Func<Task<(string Key, MeshManaged? Shown)>> ask;
    private readonly Func<string, JsonElement, Task<string?>> send;
    private readonly StackPanel column = MeshDialogs.Column(440);
    private readonly InfoBar bar = MeshDialogs.ErrorBar("Mesh.Managed.Error");
    private readonly TextBox control = new();
    private readonly PasswordBox credential = new();
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(2) };
    private string? drawn;
    private bool busy;

    /// <summary>A credential was typed and not sent: closing asks first.</summary>
    public bool IsDirty => credential.Password.Length > 0;

    public MeshManagedDialog(Strings strings, Func<Task<(string Key, MeshManaged? Shown)>> ask,
        Func<string, JsonElement, Task<string?>> send)
    {
        this.strings = strings;
        this.ask = ask;
        this.send = send;
        MeshDialogs.Prepare(this, strings, strings["mesh.managed.title"], "Mesh.Managed.Dialog");
        CloseButtonText = strings["action.close"];
        // Enter in a field joins; it does not close the dialog.
        DefaultButton = ContentDialogButton.None;
        control.Header = strings["mesh.managed.control"];
        AutomationProperties.SetAutomationId(control, "Mesh.Managed.Control");
        credential.Header = strings["mesh.managed.credential"];
        AutomationProperties.SetAutomationId(credential, "Mesh.Managed.Credential");
        control.KeyDown += OnFieldKey;
        credential.KeyDown += OnFieldKey;
        var outer = MeshDialogs.Column(440);
        outer.Children.Add(column);
        outer.Children.Add(bar);
        Content = new ScrollViewer { Content = outer };
        timer.Tick += async (_, _) => await ReloadAsync();
        Opened += async (_, _) =>
        {
            timer.Start();
            await ReloadAsync();
        };
        Closed += (_, _) => timer.Stop();
    }

    /// <summary>Drops what was typed once the dialog is left.</summary>
    public void Forget() => credential.Password = "";

    private async void OnFieldKey(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == Windows.System.VirtualKey.Enter)
        {
            e.Handled = true;
            await JoinAsync();
        }
    }

    private Task JoinAsync() => ChangeAsync(MeshManaged.EnrollCommand, MeshManaged.EnrollArgs(control.Text, credential.Password));

    private async Task ReloadAsync()
    {
        if (busy)
        {
            return;
        }
        var (key, shown) = await ask();
        // Drawn again only when it says something else, so that what is being typed stays.
        if (key != drawn && !busy)
        {
            drawn = key;
            Draw(shown);
        }
    }

    /// <summary>Sends a command that changes the device; a refusal is said in the dialog.</summary>
    private async Task ChangeAsync(string command, JsonElement args)
    {
        if (busy)
        {
            return;
        }
        busy = true;
        column.Opacity = 0.6;
        column.IsHitTestVisible = false;
        MeshDialogs.Say(bar, null);
        var problem = await send(command, args);
        if (problem is null)
        {
            credential.Password = "";
        }
        else
        {
            MeshDialogs.Say(bar, MeshManaged.Refusal(strings, problem));
        }
        busy = false;
        column.Opacity = 1;
        column.IsHitTestVisible = true;
        // Also after a refusal: a switch goes back to where the core has it.
        drawn = null;
        await ReloadAsync();
    }

    private void Draw(MeshManaged? shown)
    {
        column.Children.Clear();
        if (shown is { CanJoin: false })
        {
            Forget();
        }
        if (shown is null)
        {
            column.Children.Add(MeshDialogs.Note(strings["mesh.managed.error.other"]));
            return;
        }
        column.Children.Add(MeshDialogs.Note(strings["mesh.managed.note"]));
        var status = new TextBlock { Text = shown.Status, TextWrapping = TextWrapping.Wrap };
        AutomationProperties.SetAutomationId(status, "Mesh.Managed.Status");
        column.Children.Add(status);
        foreach (var note in shown.Notes)
        {
            column.Children.Add(MeshDialogs.Note(note));
        }
        if (shown.CanJoin)
        {
            if (control.Text.Length == 0)
            {
                control.Text = shown.Control ?? "";
            }
            column.Children.Add(control);
            column.Children.Add(credential);
            var join = new Button { Content = strings["mesh.managed.join"], HorizontalAlignment = HorizontalAlignment.Right };
            join.Style = (Style)Application.Current.Resources["AccentButtonStyle"];
            AutomationProperties.SetAutomationId(join, "Mesh.Managed.Join");
            join.Click += async (_, _) => await JoinAsync();
            column.Children.Add(join);
        }
        else if (shown.Control is { } address)
        {
            column.Children.Add(MeshDialogs.Note(strings["mesh.managed.control"] + " · " + address));
        }
        if (shown.Networks.Count > 0)
        {
            column.Children.Add(MeshDialogs.Heading(strings["mesh.managed.networks"]));
            foreach (var network in shown.Networks)
            {
                Draw(network);
            }
        }
        if (shown.CanLeave)
        {
            column.Children.Add(Ending("Mesh.Managed.Leave", "mesh.managed.leave", "mesh.managed.leave", MeshManaged.LeaveCommand));
        }
        if (shown.CanReset)
        {
            column.Children.Add(Ending("Mesh.Managed.Reset", "mesh.managed.reset", "mesh.managed.reset.accept", MeshManaged.ResetCommand));
        }
    }

    private void Draw(MeshManagedNetwork network)
    {
        var (row, toggle) = MeshDialogs.SwitchRow(network.Id + " · " + strings["mesh.native.switch"],
            "Mesh.Managed.Native." + network.Id, network.Checked);
        toggle.IsEnabled = network.Available;
        var reverting = false;
        toggle.Toggled += async (_, _) =>
        {
            if (reverting)
            {
                return;
            }
            var on = toggle.IsOn;
            var args = MeshManaged.SwitchArgs(network.Id, on);
            if (!on && network.Confirm is { } confirm)
            {
                // The switch stays on until the answer is yes.
                reverting = true;
                toggle.IsOn = true;
                reverting = false;
                Ask(confirm.Title, confirm.Message, confirm.Accept, MeshManaged.SwitchCommand, args).ShowAt(toggle);
                return;
            }
            await ChangeAsync(MeshManaged.SwitchCommand, args);
        };
        column.Children.Add(row);
        foreach (var line in network.Lines)
        {
            column.Children.Add(MeshDialogs.Note(line));
        }
        foreach (var (address, path) in network.Peers)
        {
            column.Children.Add(MeshDialogs.Note(address + " · " + path));
        }
    }

    /// <summary>A danger button, which asks first.</summary>
    private Button Ending(string id, string label, string accept, string command)
    {
        var button = new Button
        {
            Content = strings[label],
            Style = (Style)Application.Current.Resources["DangerButtonStyle"],
        };
        AutomationProperties.SetAutomationId(button, id);
        button.Flyout = Ask(strings[label + ".title"], strings[label + ".message"], strings[accept], command,
            JsonSerializer.SerializeToElement(new { }));
        return button;
    }

    private Flyout Ask(string title, string message, string accept, string command, JsonElement args)
    {
        var flyout = new Flyout();
        var panel = new StackPanel { Width = 320, Spacing = 12 };
        panel.Children.Add(MeshDialogs.Heading(title));
        panel.Children.Add(MeshDialogs.Note(message));
        var yes = new Button
        {
            Content = accept,
            Style = (Style)Application.Current.Resources["DangerButtonStyle"],
        };
        AutomationProperties.SetAutomationId(yes, "Mesh.Managed.Confirm");
        yes.Click += async (_, _) =>
        {
            flyout.Hide();
            await ChangeAsync(command, args);
        };
        // Cancel comes first, so that it has the focus when the flyout opens and answers Enter (D6).
        var no = new Button { Content = strings["action.cancel"] };
        AutomationProperties.SetAutomationId(no, "Mesh.Managed.Cancel");
        no.Click += (_, _) => flyout.Hide();
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, HorizontalAlignment = HorizontalAlignment.Right };
        buttons.Children.Add(no);
        buttons.Children.Add(yes);
        panel.Children.Add(buttons);
        flyout.Content = panel;
        return flyout;
    }
}
