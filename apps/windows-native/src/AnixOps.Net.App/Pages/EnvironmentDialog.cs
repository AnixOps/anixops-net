using System.Text.Json;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The form that sends what a connection goes to to a test server: the matching fields come from the core, the person chooses
/// or names an environment and gives the new target.
/// </summary>
internal static class EnvironmentDialog
{
    private static readonly TimeSpan AskPatience = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan ChangePatience = TimeSpan.FromSeconds(120);

    public static async Task ShowAsync(Strings strings, CoreLink core, XamlRoot root, ElementTheme theme, string connection, string network)
    {
        EnvMatching matching;
        EnvList environments;
        try
        {
            matching = Environments.ReadMatching(await core.AskAsync(Environments.DraftCommand, Environments.Draft(connection, network), AskPatience));
            environments = Environments.Read(await core.AskAsync(Environments.ListCommand, null, AskPatience));
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            await ExtensionsDialogs.Make(strings, root, theme, strings["environment.go_title"], "Environments.Go.Refused",
                ExtensionsDialogs.Note(strings.Format("extensions.failed", CoreCompat.Reason(strings, error))), "", strings["action.close"]).ShowAsync();
            return;
        }

        var picker = new ComboBox { Header = strings["environment.section"], HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(picker, strings["environment.section"]);
        AutomationProperties.SetAutomationId(picker, "Environments.Go.Environment");
        foreach (var one in environments.List)
        {
            picker.Items.Add(new ComboBoxItem { Content = one.Name, Tag = one.Id });
        }
        picker.Items.Add(new ComboBoxItem { Content = strings["environment.new_choice"] });
        // The one in use is ready; without one, the first; with none saved, a new one.
        picker.SelectedIndex = Math.Max(0, environments.List.ToList().FindIndex(one => one.Id == environments.Active));
        string? Chosen() => (picker.SelectedItem as ComboBoxItem)?.Tag as string;

        var name = ExtensionsDialogs.Field(strings["environment.name"], "Environments.Go.Name");
        var target = ExtensionsDialogs.Field(strings["extensions.redirect.target"], "Environments.Go.Target");
        void ShowName() => name.Visibility = Chosen() is null ? Visibility.Visible : Visibility.Collapsed;
        ShowName();
        picker.SelectionChanged += (_, _) => ShowName();

        var bar = ExtensionsDialogs.ErrorBar("Environments.Go.Error");
        var column = ExtensionsDialogs.Column();
        column.Children.Add(ExtensionsDialogs.Note(matching.Text, "Environments.Go.Matching"));
        column.Children.Add(picker);
        column.Children.Add(name);
        column.Children.Add(target);
        column.Children.Add(ExtensionsDialogs.Note(strings["environment.go_note"]));
        column.Children.Add(bar);
        var dialog = ExtensionsDialogs.Make(strings, root, theme, strings["environment.go_title"], "Environments.Go.Dialog", column,
            strings["extensions.confirm.save"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(dialog, bar,
            () => Chosen() is null && name.Text.Trim().Length == 0 ? strings["environment.name"]
                : target.Text.Trim().Length == 0 ? strings["extensions.redirect.target"]
                : null,
            async () =>
            {
                try
                {
                    await Environments.RedirectConnectionAsync(
                        (command, args) => core.AskAsync(command, args, ChangePatience),
                        Chosen(), name.Text.Trim(), environments.Active, matching, target.Text.Trim());
                    return null;
                }
                catch (Exception error) when (CoreCompat.Caught(error))
                {
                    return CoreCompat.Reason(strings, error);
                }
            });
    }
}
