using System.Globalization;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>The forms of the extensions page: each is a dialog that sends what it holds and says a refusal in its own bar.</summary>
public sealed partial class ExtensionsPage
{
    private async Task ImportPluginAsync()
    {
        var column = ExtensionsDialogs.Column();
        var url = ExtensionsDialogs.Field(strings["extensions.plugin.url"], "Extensions.PluginImport.Url");
        url.InputScope = new Microsoft.UI.Xaml.Input.InputScope { Names = { new Microsoft.UI.Xaml.Input.InputScopeName(Microsoft.UI.Xaml.Input.InputScopeNameValue.Url) } };
        var text = ExtensionsDialogs.Field(strings["extensions.plugin.text"], "Extensions.PluginImport.Text", multiline: true);
        var source = "";
        var file = new Button { Content = strings["extensions.plugin.file"] };
        AutomationProperties.SetAutomationId(file, "Extensions.PluginImport.File");
        AutomationProperties.SetName(file, strings["extensions.plugin.file"]);
        file.Click += async (_, _) =>
        {
            try
            {
                var picker = new Windows.Storage.Pickers.FileOpenPicker();
                WinRT.Interop.InitializeWithWindow.Initialize(picker, handle());
                picker.FileTypeFilter.Add("*");
                if (await picker.PickSingleFileAsync() is { } chosen)
                {
                    text.Text = await Windows.Storage.FileIO.ReadTextAsync(chosen);
                    source = chosen.Name;
                    url.Text = "";
                }
            }
            catch (Exception error) when (error is InvalidOperationException or IOException or UnauthorizedAccessException or System.Runtime.InteropServices.COMException)
            {
                // A file that cannot be read is not imported; the person can paste it instead.
            }
        };
        var bar = ExtensionsDialogs.ErrorBar("Extensions.PluginImport.Error");
        column.Children.Add(url);
        column.Children.Add(text);
        column.Children.Add(file);
        column.Children.Add(ExtensionsDialogs.Note(strings["extensions.plugin.note"]));
        column.Children.Add(bar);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings["extensions.plugin.title"], "Extensions.PluginImport.Dialog", column, strings["extensions.import"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(
            dialog, bar,
            () => url.Text.Trim().Length == 0 && text.Text.Trim().Length == 0 ? strings["extensions.plugin.url"] : null,
            () => ChangeAsync(
                url.Text.Trim().Length > 0 ? Extensions.ImportUrlCommand : Extensions.ImportTextCommand,
                url.Text.Trim().Length > 0 ? Extensions.Url(url.Text.Trim()) : Extensions.PluginText(text.Text, source)));
    }

    private async Task ShowPluginAsync(ExtPlugin plugin)
    {
        var answer = await AskAsync(Extensions.PluginDetailsCommand, Extensions.Id(plugin.Id));
        if (answer is not { } found)
        {
            return;
        }
        var details = Extensions.ReadPluginDetails(found);
        var column = ExtensionsDialogs.Column();
        column.Children.Add(ExtensionsDialogs.Note(string.Join(", ", plugin.Hostnames)));
        column.Children.Add(ExtensionsDialogs.Note(strings.Format("extensions.plugin.lines", details.Supported, details.Partial, details.Unsupported, details.Deferred)));
        if (details.Scripts.Count > 0)
        {
            column.Children.Add(ExtensionsDialogs.Note(strings["extensions.plugin.scripts"] + ": " + string.Join(", ", details.Scripts)));
        }
        AddRedirectDetails(column, plugin, details);
        var report = new TextBox { Text = details.Report, IsReadOnly = true, AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, Height = 160 };
        AutomationProperties.SetName(report, plugin.Name);
        AutomationProperties.SetAutomationId(report, "Extensions.PluginDetails.Report");
        column.Children.Add(report);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings.Format("extensions.plugin.details_title", plugin.Name), "Extensions.PluginDetails.Dialog", column, "", strings["action.close"]);
        dialog.DefaultButton = ContentDialogButton.Close;
        await dialog.ShowAsync();
    }

    private async Task ImportRootAsync()
    {
        var column = ExtensionsDialogs.Column();
        var certificate = ExtensionsDialogs.Field(strings["extensions.root_import.cert"], "Extensions.CustomRootImport.Certificate", multiline: true);
        var key = ExtensionsDialogs.Field(strings["extensions.root_import.key"], "Extensions.CustomRootImport.Key", multiline: true);
        var bar = ExtensionsDialogs.ErrorBar("Extensions.CustomRootImport.Error");
        column.Children.Add(certificate);
        column.Children.Add(key);
        column.Children.Add(ExtensionsDialogs.Note(strings["extensions.root_import.note"]));
        column.Children.Add(bar);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings["extensions.root_import.title"], "Extensions.CustomRootImport.Dialog", column, strings["extensions.import"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(
            dialog, bar,
            () => certificate.Text.Trim().Length == 0 ? strings["extensions.root_import.cert"] : key.Text.Trim().Length == 0 ? strings["extensions.root_import.key"] : null,
            () => ChangeAsync(Extensions.RootImportCommand, Extensions.RootImport(certificate.Text, key.Text)));
    }

    private async Task EditDomainAsync(ExtDomain? domain)
    {
        var column = ExtensionsDialogs.Column();
        var host = ExtensionsDialogs.Field(strings["extensions.domain.field"], "Extensions.Domain.Host", domain?.Pattern ?? "");
        var exclude = new CheckBox { Content = strings["extensions.domain.exclude_field"], IsChecked = domain?.Exclude ?? false };
        AutomationProperties.SetName(exclude, strings["extensions.domain.exclude_field"]);
        AutomationProperties.SetAutomationId(exclude, "Extensions.Domain.Exclude");
        var bar = ExtensionsDialogs.ErrorBar("Extensions.Domain.Error");
        column.Children.Add(host);
        column.Children.Add(exclude);
        column.Children.Add(ExtensionsDialogs.Note(strings["extensions.domain.note"]));
        column.Children.Add(bar);
        var title = domain is null ? strings["extensions.domain.add_title"] : strings.Format("extensions.domain.edit_title", domain.Pattern);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, title, "Extensions.Domain.Dialog", column, strings[domain is null ? "extensions.confirm.add" : "extensions.confirm.save"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(
            dialog, bar,
            () => host.Text.Trim().Length == 0 ? strings["extensions.domain.field"] : null,
            () => ChangeAsync(
                domain is null ? Extensions.AddDomainCommand : Extensions.EditDomainCommand,
                domain is null ? Extensions.AddDomain(host.Text.Trim(), exclude.IsChecked == true) : Extensions.EditDomain(domain.Pattern, host.Text.Trim(), exclude.IsChecked == true)));
    }

    private async Task EditMappingAsync(ExtMapping mapping)
    {
        var isNew = mapping.Id.Length == 0;
        var column = ExtensionsDialogs.Column();
        var name = ExtensionsDialogs.Field(strings["extensions.mapping.name"], "Extensions.Mapping.Name", mapping.Name);
        var match = new ComboBox { Header = strings["extensions.mapping.match"], HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (var kind in new[] { "url", "prefix", "regex" })
        {
            match.Items.Add(new ComboBoxItem { Content = strings["extensions.mapping.match." + kind], Tag = kind });
        }
        match.SelectedIndex = Math.Max(0, Array.IndexOf(new[] { "url", "prefix", "regex" }, mapping.Match));
        AutomationProperties.SetName(match, strings["extensions.mapping.match"]);
        AutomationProperties.SetAutomationId(match, "Extensions.Mapping.Match");
        var pattern = ExtensionsDialogs.Field(strings["extensions.mapping.pattern"], "Extensions.Mapping.Pattern", mapping.Pattern);
        var status = ExtensionsDialogs.Field(strings["extensions.mapping.status"], "Extensions.Mapping.Status", mapping.Status.ToString(CultureInfo.InvariantCulture));
        var headers = ExtensionsDialogs.Field(strings["extensions.mapping.headers"], "Extensions.Mapping.Headers", string.Join("\n", mapping.Headers.Select(header => header.Name + ": " + header.Value)), multiline: true, height: 80);
        var body = ExtensionsDialogs.Field(strings["extensions.mapping.body"], "Extensions.Mapping.Body", mapping.BodyText, multiline: true);
        var target = ExtensionsDialogs.Field(strings["extensions.mapping.target"], "Extensions.Mapping.Target", mapping.Target);
        var bar = ExtensionsDialogs.ErrorBar("Extensions.Mapping.Error");
        column.Children.Add(name);
        column.Children.Add(match);
        column.Children.Add(pattern);
        if (mapping.Kind == "remote")
        {
            column.Children.Add(target);
        }
        else
        {
            column.Children.Add(status);
            column.Children.Add(headers);
            column.Children.Add(body);
        }
        column.Children.Add(ExtensionsDialogs.Note(strings["extensions.mapping.note"]));
        column.Children.Add(bar);
        var title = isNew ? strings["extensions.mapping.add_title"] : strings.Format("extensions.mapping.edit_title", mapping.Name.Length > 0 ? mapping.Name : mapping.Pattern);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, title, "Extensions.Mapping.Dialog", new ScrollViewer { Content = column, MaxHeight = 520 }, strings[isNew ? "extensions.confirm.add" : "extensions.confirm.save"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(
            dialog, bar,
            () =>
            {
                if (pattern.Text.Trim().Length == 0)
                {
                    return strings["extensions.mapping.pattern"];
                }
                if (mapping.Kind == "remote" && target.Text.Trim().Length == 0)
                {
                    return strings["extensions.mapping.target"];
                }
                return mapping.Kind != "remote" && !int.TryParse(status.Text.Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out _) ? strings["extensions.mapping.status"] : null;
            },
            () =>
            {
                var lines = new List<(string, string)>();
                foreach (var line in headers.Text.Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
                {
                    var colon = line.IndexOf(':');
                    if (colon > 0)
                    {
                        lines.Add((line[..colon].Trim(), line[(colon + 1)..].Trim()));
                    }
                }
                var saved = mapping with
                {
                    Name = name.Text.Trim(),
                    Match = (string)((ComboBoxItem)match.SelectedItem).Tag,
                    Pattern = pattern.Text.Trim(),
                    Target = mapping.Kind == "remote" ? target.Text.Trim() : "",
                    Status = mapping.Kind == "remote" ? mapping.Status : int.Parse(status.Text.Trim(), CultureInfo.InvariantCulture),
                    Headers = mapping.Kind == "remote" ? [] : lines,
                    BodyText = mapping.Kind == "remote" ? "" : body.Text,
                };
                return ChangeAsync(Extensions.SaveMappingCommand, Extensions.SaveMapping(saved));
            });
    }

    /// <summary>The form of one redirect: a standalone one, or with <paramref name="environment"/> one of that environment.</summary>
    private async Task EditRedirectAsync(ExtRedirect? redirect, string? environment = null)
    {
        var column = ExtensionsDialogs.Column();
        var source = ExtensionsDialogs.Field(strings["extensions.redirect.source"], "Extensions.Redirect.Source", redirect?.Source ?? "");
        var ports = ExtensionsDialogs.Field(strings["extensions.redirect.ports"], "Extensions.Redirect.Ports", redirect?.Ports ?? "");
        var network = new ComboBox { Header = strings["extensions.redirect.network"], HorizontalAlignment = HorizontalAlignment.Stretch };
        var kinds = new[] { "any", "tcp", "udp" };
        network.Items.Add(new ComboBoxItem { Content = strings["extensions.redirect.network.any"], Tag = "any" });
        network.Items.Add(new ComboBoxItem { Content = "TCP", Tag = "tcp" });
        network.Items.Add(new ComboBoxItem { Content = "UDP", Tag = "udp" });
        network.SelectedIndex = Math.Max(0, Array.IndexOf(kinds, redirect?.Network ?? "any"));
        AutomationProperties.SetName(network, strings["extensions.redirect.network"]);
        AutomationProperties.SetAutomationId(network, "Extensions.Redirect.Network");
        var target = ExtensionsDialogs.Field(strings["extensions.redirect.target"], "Extensions.Redirect.Target", redirect?.Target ?? "");
        var bar = ExtensionsDialogs.ErrorBar("Extensions.Redirect.Error");
        column.Children.Add(source);
        column.Children.Add(ports);
        column.Children.Add(network);
        column.Children.Add(target);
        column.Children.Add(bar);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings[redirect is null ? "extensions.redirect.add_title" : "extensions.redirect.edit_title"], "Extensions.Redirect.Dialog", column, strings[redirect is null ? "extensions.confirm.add" : "extensions.confirm.save"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(
            dialog, bar,
            () => source.Text.Trim().Length == 0 ? strings["extensions.redirect.source"] : target.Text.Trim().Length == 0 ? strings["extensions.redirect.target"] : null,
            () =>
            {
                var from = source.Text.Trim();
                var range = ports.Text.Trim();
                var kind = (string)((ComboBoxItem)network.SelectedItem).Tag;
                var to = target.Text.Trim();
                return environment is null
                    ? ChangeAsync(Extensions.AddRedirectCommand, Extensions.AddRedirect(from, range, kind, to, redirect?.Id))
                    : ChangeAsync(Environments.AddEntryCommand, Environments.AddEntry(environment, from, range, kind, to, redirect?.Id));
            });
    }
}
