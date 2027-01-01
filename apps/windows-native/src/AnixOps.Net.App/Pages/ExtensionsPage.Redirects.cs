using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>A plugin's redirect lines: shown and approved before they apply, and listed read-only with the user's own.</summary>
public sealed partial class ExtensionsPage
{
    private IReadOnlyList<ExtPluginRedirect> pluginRedirects = [];

    /// <summary>The person's switch of a plugin. Turning on one whose redirects are not approved asks first.</summary>
    private async Task SwitchPluginAsync(ExtPlugin plugin, bool on)
    {
        if (!on || plugin.RedirectCount == 0 || plugin.RedirectsApproved)
        {
            await ActAsync(Extensions.PluginEnabledCommand, Extensions.PluginEnabled(plugin.Id, on));
            return;
        }
        if (await AskAsync(Extensions.PluginDetailsCommand, Extensions.Id(plugin.Id)) is { } found)
        {
            var lines = Extensions.ReadPluginDetails(found).Redirects;
            var column = ExtensionsDialogs.Column();
            column.Children.Add(ExtensionsDialogs.Note(strings["extensions.plugin.redirects.ask_body"]));
            column.Children.Add(RedirectList(lines));
            var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings.Format("extensions.plugin.redirects.ask_title", plugin.Name),
                "Extensions.PluginRedirects.Dialog", column, strings["extensions.plugin.redirects.allow"], strings["extensions.confirm.cancel"]);
            dialog.SecondaryButtonText = strings["extensions.plugin.redirects.skip"];
            dialog.DefaultButton = ContentDialogButton.Close;
            var answer = await dialog.ShowAsync();
            if (answer != ContentDialogResult.None)
            {
                var rules = answer == ContentDialogResult.Primary ? lines.Select(line => line.Rule) : Enumerable.Empty<string>();
                await ActAsync(Extensions.PluginEnabledCommand, Extensions.PluginApproved(plugin.Id, true, rules));
                return;
            }
        }
        // Not confirmed: the switch goes back to what the core holds.
        drawn.Remove("plugins");
        await RefreshAsync();
    }

    /// <summary>The lines as the confirmation and the details show them, scrolling when there are many.</summary>
    private static ScrollViewer RedirectList(IReadOnlyList<ExtRedirectLine> lines)
    {
        var text = ExtensionsDialogs.Note(string.Join("\n", lines.Select(line => line.Match + " → " + line.To)), "Extensions.PluginRedirects.Lines");
        text.IsTextSelectionEnabled = true;
        return new ScrollViewer { Content = text, MaxHeight = 200 };
    }

    /// <summary>The redirects of a plugin in its details: the lines, and the switch that allows them.</summary>
    private void AddRedirectDetails(StackPanel column, ExtPlugin plugin, ExtPluginDetails details)
    {
        if (details.Redirects.Count == 0)
        {
            return;
        }
        column.Children.Add(ExtensionsDialogs.Note(strings["extensions.plugin.redirects.ask_body"]));
        column.Children.Add(RedirectList(details.Redirects));
        var allow = new ToggleSwitch { Header = strings["extensions.plugin.redirects.switch"], OffContent = "", OnContent = "", IsOn = details.RedirectsApproved };
        AutomationProperties.SetName(allow, strings["extensions.plugin.redirects.switch"]);
        AutomationProperties.SetAutomationId(allow, "Extensions.PluginRedirects.Allow");
        allow.Toggled += (_, _) => _ = ActAsync(Extensions.PluginEnabledCommand,
            Extensions.PluginApproved(plugin.Id, plugin.Enabled, allow.IsOn ? details.Redirects.Select(line => line.Rule) : Enumerable.Empty<string>()));
        column.Children.Add(allow);
    }

    /// <summary>The rows of the plugins' redirects, below the user's own: read-only, each naming its plugin.</summary>
    private IEnumerable<UIElement> PluginRedirectRows() =>
        pluginRedirects.Select(redirect =>
        {
            var source = strings.Format("extensions.redirect.from_plugin", redirect.Plugin);
            if (redirect.OverLimit)
            {
                source += " · " + strings["extensions.redirect.over_limit"];
            }
            return (UIElement)Row(Label(redirect.Match + " → " + redirect.To), Label(source, true));
        });
}
