using System.Text.Json;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The test environments above the redirects: one card with the choice of the one in use and its direct switch, and one with
/// its entries, what the engine counted for them and the connection test.
/// </summary>
public sealed partial class ExtensionsPage
{
    private EnvList environments = EnvList.Nothing;
    private EnvStatus environmentStatus = EnvStatus.Nothing;
    private string? environmentsRaw;
    private string? environmentStatusRaw;

    // What the latest connection test of an entry said, by entry id.
    private readonly Dictionary<string, string> probes = [];

    private async Task<(JsonElement? List, JsonElement? Status)> AskEnvironmentsAsync() =>
        (await AskAsync(Environments.ListCommand), await AskAsync(Environments.StatusCommand));

    private void TakeEnvironments((JsonElement? List, JsonElement? Status) answers)
    {
        if (answers.List is { } list)
        {
            // A test belongs to the entry as it was: another environment or a changed entry starts over.
            if (list.GetRawText() != environmentsRaw)
            {
                probes.Clear();
            }
            environmentsRaw = list.GetRawText();
            environments = Environments.Read(list);
        }
        if (answers.Status is { } status)
        {
            environmentStatusRaw = status.GetRawText();
            environmentStatus = Environments.ReadStatus(status);
        }
    }

    private void DrawEnvironmentCards()
    {
        if (Fresh("environments", environmentsRaw, Connected.ToString()))
        {
            DrawEnvironmentChoice();
        }
        var tests = string.Join(',', probes.Select(probe => probe.Key + "=" + probe.Value).Order());
        if (Fresh("environment-entries", environmentsRaw, environmentStatusRaw, tests, Connected.ToString(), string.Join(',', expanded.Order())))
        {
            DrawEnvironmentEntries();
        }
    }

    private void DrawEnvironmentChoice()
    {
        var picker = new ComboBox { MinWidth = 200, VerticalAlignment = VerticalAlignment.Center, IsEnabled = Connected };
        Named(picker, "Environments.Picker", strings["environment.picker"]);
        picker.Items.Add(new ComboBoxItem { Content = strings["environment.none"] });
        foreach (var one in environments.List)
        {
            picker.Items.Add(new ComboBoxItem { Content = one.Name, Tag = one.Id });
        }
        var active = environments.ActiveEnvironment;
        picker.SelectedIndex = active is null ? 0 : environments.List.ToList().FindIndex(one => one.Id == active.Id) + 1;
        picker.SelectionChanged += (_, _) =>
        {
            if (!drawing && picker.SelectedItem is ComboBoxItem item && item.Tag as string != environments.Active)
            {
                _ = ActAsync(Environments.ActivateCommand, Environments.Activate(item.Tag as string));
            }
        };
        var ends = new List<UIElement> { picker };
        if (active is not null)
        {
            ends.Add(More(strings["environment.section"], "Environments.More",
                (strings["environment.rename"], () => _ = RenameEnvironmentAsync(active), false),
                (strings["extensions.menu.delete"], () => _ = RemoveEnvironmentAsync(active), true)));
        }
        var rows = new List<UIElement> { Row(Label(strings["environment.picker"]), ends.ToArray()) };
        if (active is not null)
        {
            var direct = Switch(strings["environment.direct"], "Environments.Direct", active.Direct,
                on => _ = ActAsync(Environments.SetDirectCommand, Environments.SetDirect(active.Id, on)));
            direct.IsEnabled = Connected;
            rows.Add(Row(Label(strings["environment.direct"]), Label(strings["environment.direct_note"], true), direct));
        }
        Fill("environments", strings["environment.section"], rows.ToArray(),
            TextButton(strings["environment.new"], "Environments.New", () => _ = NewEnvironmentAsync(), Connected));
        Foot("environments", ExtensionsDialogs.Note(strings["environment.note"]));
    }

    private void DrawEnvironmentEntries()
    {
        var active = environments.ActiveEnvironment;
        var visibility = active is null ? Visibility.Collapsed : Visibility.Visible;
        headings["environment-entries"].Visibility = visibility;
        ((FrameworkElement)cards["environment-entries"].Parent).Visibility = visibility;
        if (active is null)
        {
            return;
        }
        var items = new List<UIElement>();
        foreach (var entry in active.Entries)
        {
            items.Add(EnvironmentEntry(active, entry));
        }
        Fill("environment-entries", active.Name,
            [ListOf("environment-entries", "Environments.Entries", active.Name, items, strings["environment.entries_empty"])],
            TextButton(strings["environment.add_entry"], "Environments.AddEntry", () => _ = EditRedirectAsync(null, active.Id), Connected));
    }

    /// <summary>An entry's row and, while the engine counts and tests, what it said under it.</summary>
    private UIElement EnvironmentEntry(EnvEnvironment environment, EnvEntry entry)
    {
        var redirect = entry.Redirect;
        var title = (redirect.HasDraft ? redirect.Source : redirect.Match) + " → " + redirect.Target;
        var menu = new List<(string Text, Action Click, bool Danger)>();
        if (redirect.HasDraft)
        {
            menu.Add((strings["extensions.menu.edit"], () => _ = EditRedirectAsync(redirect, environment.Id), false));
        }
        menu.Add((strings["extensions.menu.delete"], () => _ = RemoveEnvironmentEntryAsync(environment, redirect, title), true));
        var row = Row(
            Label(title),
            Switch(strings.Format("extensions.toggle", title), "Environments.Entry.Enabled." + redirect.Id, redirect.Enabled,
                on => _ = ActAsync(Environments.SaveEntriesCommand, Environments.SaveEntries(environment.Id,
                    environment.Entries.Select(one => one.Redirect.Id == redirect.Id ? one with { Redirect = one.Redirect with { Enabled = on } } : one)))),
            More(title, "Environments.Entry.More." + redirect.Id, menu.ToArray()));
        var column = new StackPanel();
        column.Children.Add(row);
        if (!environmentStatus.Supported)
        {
            return column;
        }
        var counted = environmentStatus.Entries.FirstOrDefault(one => one.Id == redirect.Id);
        var sentence = probes.TryGetValue(redirect.Id, out var probed) ? probed
            : counted is not null ? Environments.StatusSentence(strings, counted)
            : "";
        // While a test runs its own button says so and takes no second press.
        var busy = sentence == strings["environment.probing"];
        if (busy)
        {
            sentence = counted is null ? "" : Environments.StatusSentence(strings, counted);
        }
        if (entry.ProbeHost is { } host)
        {
            var button = TextButton(strings[busy ? "environment.probing" : "environment.probe"], "Environments.Probe." + redirect.Id,
                () => _ = ProbeAsync(redirect.Id, Environments.Probe(host, entry.ProbePort, environment.Direct)), Connected && !busy);
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(button, strings.Format("environment.probe_named", title));
            var said = Label(sentence, true);
            Microsoft.UI.Xaml.Documents.Typography.SetNumeralAlignment(said, FontNumeralAlignment.Tabular);
            column.Children.Add(Row(said, button));
        }
        else
        {
            var why = strings[entry.Udp ? "environment.probe_udp" : "environment.probe_no_target"];
            column.Children.Add(Row(Label(sentence.Length > 0 ? sentence + " · " + why : why, true)));
        }
        return column;
    }

    private async Task ProbeAsync(string id, JsonElement args)
    {
        if (core is null)
        {
            return;
        }
        probes[id] = strings["environment.probing"];
        DrawAll();
        string? sentence = null;
        try
        {
            sentence = Environments.ProbeSentence(strings, await core.AskAsync(Environments.ProbeCommand, args, AskPatience));
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            Say(CoreCompat.Reason(strings, error));
        }
        if (sentence is null)
        {
            probes.Remove(id);
        }
        else
        {
            probes[id] = sentence;
        }
        if (active)
        {
            DrawAll();
        }
    }

    private async Task NewEnvironmentAsync()
    {
        var name = ExtensionsDialogs.Field(strings["environment.name"], "Environments.Name");
        var bar = ExtensionsDialogs.ErrorBar("Environments.Error");
        var column = ExtensionsDialogs.Column();
        column.Children.Add(name);
        column.Children.Add(ExtensionsDialogs.Note(strings["environment.note"]));
        column.Children.Add(bar);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings["environment.new_title"], "Environments.New.Dialog", column,
            strings["environment.confirm_new"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(dialog, bar,
            () => name.Text.Trim().Length == 0 ? strings["environment.name"] : null,
            () => CreateEnvironmentAsync(name.Text.Trim()));
    }

    /// <summary>Creates and puts in use, as one change of the page. Null when it was taken, otherwise the core's words.</summary>
    private async Task<string?> CreateEnvironmentAsync(string name)
    {
        if (core is null)
        {
            return null;
        }
        string? problem = null;
        changing = true;
        try
        {
            await Environments.CreateInUseAsync((command, args) => core.AskAsync(command, args, ChangePatience), name);
        }
        catch (Exception error) when (CoreCompat.Caught(error))
        {
            problem = CoreCompat.Reason(strings, error);
        }
        finally
        {
            changing = false;
        }
        await RefreshAsync();
        return problem;
    }

    private async Task RenameEnvironmentAsync(EnvEnvironment environment)
    {
        var name = ExtensionsDialogs.Field(strings["environment.name"], "Environments.Name", environment.Name);
        var bar = ExtensionsDialogs.ErrorBar("Environments.Error");
        var column = ExtensionsDialogs.Column();
        column.Children.Add(name);
        column.Children.Add(bar);
        var dialog = ExtensionsDialogs.Make(strings, XamlRoot, ActualTheme, strings["environment.rename_title"], "Environments.Rename.Dialog", column,
            strings["extensions.confirm.save"], strings["extensions.confirm.cancel"]);
        await ExtensionsDialogs.FormAsync(dialog, bar,
            () => name.Text.Trim().Length == 0 ? strings["environment.name"] : null,
            () => ChangeAsync(Environments.RenameCommand, Environments.Rename(environment.Id, name.Text.Trim())));
    }

    private async Task RemoveEnvironmentAsync(EnvEnvironment environment)
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings.Format("environment.remove_title", environment.Name),
                strings["environment.remove_body"], strings["extensions.confirm.delete"], true, "Environments.Remove.Dialog"))
        {
            await RemoveAsync(environment.Name, Environments.DeleteCommand, Extensions.Id(environment.Id));
        }
    }

    private async Task RemoveEnvironmentEntryAsync(EnvEnvironment environment, ExtRedirect redirect, string title)
    {
        if (await ExtensionsDialogs.ConfirmAsync(strings, XamlRoot, ActualTheme, strings.Format("extensions.redirect.remove_title", title), null,
                strings["extensions.confirm.delete"], true, "Environments.EntryRemove.Dialog"))
        {
            await RemoveAsync(title, Environments.SaveEntriesCommand,
                Environments.SaveEntries(environment.Id, environment.Entries.Where(one => one.Redirect.Id != redirect.Id)));
        }
    }

    /// <summary>Deletes, and says by name what is gone (D8).</summary>
    private async Task RemoveAsync(string name, string command, JsonElement args)
    {
        var problem = await ChangeAsync(command, args);
        if (!active)
        {
            return;
        }
        Say(problem);
        if (problem is null)
        {
            Problem.Severity = InfoBarSeverity.Success;
            Problem.Message = strings.Format("environment.removed", name);
            Problem.IsOpen = true;
        }
    }
}
