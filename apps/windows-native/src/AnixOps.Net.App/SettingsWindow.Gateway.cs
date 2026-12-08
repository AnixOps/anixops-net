using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Automation;

namespace AnixOps.Net.App;

/// <summary>The gateway group of the Network tab (<see cref="SettingsGateway"/>).</summary>
public sealed partial class SettingsWindow
{
    private readonly ToggleSwitch gatewaySwitch = new();
    private readonly TextBlock gatewayRouter = ValueText("Settings.GatewayRouter");
    private readonly TextBlock gatewayDns = ValueText("Settings.GatewayDns");
    private readonly TextBlock gatewayForwarding = ValueText("Settings.GatewayForwarding");
    private readonly TextBlock gatewayReason = Note("Settings.GatewayReason");
    private readonly TextBlock gatewayEnded = Note("Settings.GatewayEnded");
    private readonly TextBlock gatewayFirewall = Note("Settings.GatewayFirewall");
    private readonly TextBlock gatewayCommand = ValueText("Settings.GatewayCommand");
    private readonly Button gatewayCopy = new();
    private StackPanel? gatewayDetails;
    private bool gatewayCopied;
    private bool gatewaySensitive;

    /// <summary>The heading, the card and the sentences of the group, as one element of the Network tab.</summary>
    private UIElement GatewayBlock()
    {
        var s = strings;
        Switch(gatewaySwitch, s["settings.gateway"], "Settings.Gateway", on => Send(SettingsGateway.Set, SettingsGateway.SetArgs(on)));
        // Whether it can be used is the gateway's own decision (connected, TUN mode), not just the core's presence.
        needsCore.Remove(gatewaySwitch);
        gatewaySwitch.IsEnabled = false;

        gatewayDetails = new StackPanel { Visibility = Visibility.Collapsed };
        foreach (var (title, value) in new[] { (s["gateway.router"], gatewayRouter), (s["gateway.dns"], gatewayDns), (s["gateway.forwarding"], gatewayForwarding) })
        {
            gatewayDetails.Children.Add(new Microsoft.UI.Xaml.Controls.Border { Style = (Style)Root.Resources["SettingsHairline"] });
            gatewayDetails.Children.Add(Row(title, value));
        }
        var column = new StackPanel();
        column.Children.Add(Row(s["settings.gateway"], gatewaySwitch));
        column.Children.Add(gatewayDetails);

        gatewayCommand.HorizontalAlignment = HorizontalAlignment.Left;
        gatewayCommand.FontFamily = (Microsoft.UI.Xaml.Media.FontFamily)Application.Current.Resources["BrandMonoFontFamily"];
        gatewayCommand.Margin = new Thickness(4, 0, 4, 0);
        Push(gatewayCopy, s["gateway.copy"], s["gateway.copy"], "Settings.GatewayCopy", CopyGatewayCommand);
        needsCore.Remove(gatewayCopy);
        gatewayCopy.HorizontalAlignment = HorizontalAlignment.Left;
        gatewayCopy.Margin = new Thickness(4, 0, 4, 0);
        gatewayReason.Visibility = Visibility.Collapsed;
        gatewayEnded.Visibility = Visibility.Collapsed;
        gatewayFirewall.Visibility = Visibility.Collapsed;
        gatewayCommand.Visibility = Visibility.Collapsed;
        gatewayCopy.Visibility = Visibility.Collapsed;

        var block = new StackPanel { Spacing = 8 };
        block.Children.Add(Heading(s["gateway.title"]));
        block.Children.Add(new Microsoft.UI.Xaml.Controls.Border { Style = (Style)Root.Resources["SettingsCard"], Child = column });
        block.Children.Add(Note("Settings.GatewayNote", s["gateway.note"]));
        block.Children.Add(gatewayReason);
        block.Children.Add(gatewayEnded);
        block.Children.Add(gatewayFirewall);
        block.Children.Add(gatewayCommand);
        block.Children.Add(gatewayCopy);
        return block;
    }

    private async Task<SettingsGateway> AskGatewayAsync()
    {
        try
        {
            return SettingsGateway.Read(await core.AskAsync(SettingsGateway.Status, null, AskPatience));
        }
        catch (RefusedException)
        {
            return SettingsGateway.Off;
        }
    }

    private void CopyGatewayCommand()
    {
        var package = new Windows.ApplicationModel.DataTransfer.DataPackage();
        package.SetText(gatewayCommand.Text);
        Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(package);
        gatewayCopied = true;
        gatewayFirewall.Text = strings["gateway.copied"];
    }

    /// <summary>Puts what the core says on the controls (called with <c>drawing</c> set, so that nothing is sent back).</summary>
    private void ApplyGateway(SettingsGateway gateway)
    {
        var page = gateway.Show(strings);
        Put(gatewaySwitch, page.On);
        gatewaySensitive = page.Sensitive;
        gatewaySwitch.IsEnabled = Connected && page.Sensitive;
        if (gatewayDetails is not null)
        {
            gatewayDetails.Visibility = page.Details ? Visibility.Visible : Visibility.Collapsed;
        }
        Put(gatewayRouter, page.Router);
        Put(gatewayDns, page.Dns);
        Put(gatewayForwarding, page.Forwarding);
        Put(gatewayReason, page.Reason);
        gatewayReason.Visibility = page.Reason.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        Put(gatewayEnded, page.Ended);
        gatewayEnded.Visibility = page.Ended.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        var warn = page.Hint.Length > 0;
        if (!warn)
        {
            gatewayCopied = false;
        }
        if (!gatewayCopied)
        {
            Put(gatewayFirewall, page.Firewall);
        }
        Put(gatewayCommand, page.Hint);
        var shown = warn ? Visibility.Visible : Visibility.Collapsed;
        gatewayFirewall.Visibility = shown;
        gatewayCommand.Visibility = shown;
        gatewayCopy.Visibility = shown;
        gatewayCopy.IsEnabled = warn;
    }

    /// <summary>The core went or came back: the switch is on only when both the core and the gateway allow it.</summary>
    private void GatewayCoreChanged(bool connected)
    {
        gatewaySwitch.IsEnabled = connected && gatewaySensitive;
    }
}
