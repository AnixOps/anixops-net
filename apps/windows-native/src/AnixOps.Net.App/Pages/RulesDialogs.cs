using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The forms of the rules page: a new rule, the rule text, the rule tester, a new data list or device name, and the question before a
/// rule is removed. Each is a ContentDialog the page shows; what it sends is the page's (a function that answers with the reason it
/// was refused, or null). A refusal is said in the core's own words in the dialog and the dialog stays open. What a sentence
/// says is the catalogue's; what is a valid rule is the core's.
/// </summary>
internal static class RulesDialogs
{
    private const double Width = 480;

    private static ContentDialog Start(Strings strings, string title, string id, string? confirm)
    {
        var dialog = new ContentDialog();
        MeshDialogs.Prepare(dialog, strings, title, id);
        if (confirm is not null)
        {
            dialog.PrimaryButtonText = confirm;
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.CloseButtonText = strings["action.cancel"];
        }
        else
        {
            dialog.CloseButtonText = strings["action.close"];
            dialog.DefaultButton = ContentDialogButton.Close;
        }
        return dialog;
    }

    /// <summary>Makes the primary button wait for what it sends: it is off meanwhile, a refusal keeps the dialog open and is said in the
    /// dialog's bar as the core wrote it, and success closes the dialog.</summary>
    // The buttons of a ContentDialog are parts of its template; they get the ids the page's checks look for once the dialog is open.
    private static void NameButtons(ContentDialog dialog, string? primary, string? secondary)
    {
        dialog.Opened += (_, _) =>
        {
            void Walk(DependencyObject node)
            {
                for (var index = 0; index < Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(node); index++)
                {
                    var child = Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChild(node, index);
                    if (child is Button { Name: "PrimaryButton" } one && primary is not null)
                    {
                        AutomationProperties.SetAutomationId(one, primary);
                    }
                    else if (child is Button { Name: "SecondaryButton" } two && secondary is not null)
                    {
                        AutomationProperties.SetAutomationId(two, secondary);
                    }
                    Walk(child);
                }
            }
            Walk(dialog);
        };
    }

    private static void OnPrimary(ContentDialog dialog, InfoBar bar, Func<string?> check, Func<Task<string?>> send)
    {
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                MeshDialogs.Say(bar, null);
                if (check() is { } mistake)
                {
                    args.Cancel = true;
                    MeshDialogs.Say(bar, mistake);
                    return;
                }
                dialog.IsPrimaryButtonEnabled = false;
                if (await send() is { } problem)
                {
                    args.Cancel = true;
                    MeshDialogs.Say(bar, problem);
                }
            }
            finally
            {
                dialog.IsPrimaryButtonEnabled = true;
                deferral.Complete();
            }
        };
    }

    // Wrapping text is laid out by its full line (the Tight styles are for a single line).
    private static TextBlock Note(string text, string id)
    {
        var note = new TextBlock
        {
            Text = text,
            Style = (Style)Application.Current.Resources["BodyTextBlockStyle"],
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
            TextWrapping = TextWrapping.Wrap,
        };
        AutomationProperties.SetAutomationId(note, id);
        return note;
    }

    private static TextBox Field(string name, string id, string text = "")
    {
        var box = new TextBox { Header = name, Text = text, IsSpellCheckEnabled = false };
        AutomationProperties.SetName(box, name);
        AutomationProperties.SetAutomationId(box, id);
        return box;
    }

    private static ComboBox Choice(string name, string id, IEnumerable<string> choices, string selected)
    {
        var box = new ComboBox { Header = name, HorizontalAlignment = HorizontalAlignment.Stretch };
        var all = choices.ToList();
        if (!all.Contains(selected))
        {
            all.Add(selected);
        }
        foreach (var choice in all)
        {
            box.Items.Add(choice);
        }
        box.SelectedItem = selected;
        AutomationProperties.SetName(box, name);
        AutomationProperties.SetAutomationId(box, id);
        return box;
    }

    /// <summary>A new rule: its type, value and policy, and whether the name lookup is skipped.</summary>
    public static ContentDialog AddRule(Strings strings, Func<Rule, Task<string?>> send)
    {
        var dialog = Start(strings, strings["rules.add.title"], "Rules.Add.Dialog", strings["rules.add.confirm"]);
        var kind = Choice(strings["rules.field.kind"], "Rules.Add.Kind", RuleCommands.Kinds, RuleCommands.Kinds[0]);
        var value = Field(strings["rules.field.value"], "Rules.Add.Value");
        var policy = Choice(strings["rules.field.policy"], "Rules.Add.Policy", RuleCommands.Policies, RuleCommands.Policies[0]);
        var noResolve = new ToggleSwitch { Header = strings["rules.field.no_resolve"], OffContent = "", OnContent = "" };
        AutomationProperties.SetName(noResolve, strings["rules.field.no_resolve"]);
        AutomationProperties.SetAutomationId(noResolve, "Rules.Add.NoResolve");
        var bar = MeshDialogs.ErrorBar("Rules.Add.Error");
        var column = MeshDialogs.Column(Width);
        column.Children.Add(kind);
        column.Children.Add(value);
        column.Children.Add(policy);
        column.Children.Add(noResolve);
        column.Children.Add(bar);
        dialog.Content = column;
        Rule Made() => new(
            (string)kind.SelectedItem,
            value.Text.Trim(),
            (string)policy.SelectedItem,
            noResolve.IsOn);
        NameButtons(dialog, "Rules.Add.Confirm", null);
        OnPrimary(
            dialog,
            bar,
            () => value.Text.Trim().Length == 0 ? strings["rules.value.empty"] : null,
            () => send(Made()));
        return dialog;
    }

    /// <summary>The rule text as it is saved. 还原 puts back what is saved now (<paramref name="latest"/>) without closing the
    /// dialog.</summary>
    public static ContentDialog EditText(Strings strings, string saved, Func<string> latest, Func<string, Task<string?>> send)
    {
        var dialog = Start(strings, strings["rules.my_edit.title"], "Rules.Edit.Dialog", strings["rules.my_save"]);
        dialog.SecondaryButtonText = strings["rules.my_revert"];
        var text = new TextBox
        {
            Text = saved,
            AcceptsReturn = true,
            IsSpellCheckEnabled = false,
            TextWrapping = TextWrapping.NoWrap,
            Height = 320,
            FontFamily = (Microsoft.UI.Xaml.Media.FontFamily)Application.Current.Resources["BrandMonoFontFamily"],
        };
        ScrollViewer.SetHorizontalScrollBarVisibility(text, ScrollBarVisibility.Auto);
        ScrollViewer.SetVerticalScrollBarVisibility(text, ScrollBarVisibility.Auto);
        AutomationProperties.SetName(text, strings["rules.my_rules"]);
        AutomationProperties.SetAutomationId(text, "Rules.MyRules");
        var bar = MeshDialogs.ErrorBar("Rules.Edit.Error");
        var column = MeshDialogs.Column(560);
        MeshDialogs.WidenFor(dialog, 560);
        column.Children.Add(Note(strings["rules.my_edit.note"], "Rules.Edit.Note"));
        column.Children.Add(Note(strings["rules.my_edit.disabled"], "Rules.Edit.DisabledNote"));
        column.Children.Add(text);
        column.Children.Add(bar);
        dialog.Content = column;
        dialog.SecondaryButtonClick += (_, args) =>
        {
            args.Cancel = true;
            text.Text = latest();
            MeshDialogs.Say(bar, null);
        };
        NameButtons(dialog, "Rules.MySave", "Rules.MyRevert");
        OnPrimary(dialog, bar, () => null, () => send(text.Text));
        return dialog;
    }

    /// <summary>The rule tester: a connection is described and the core says which rule matches and where it would go.
    /// <paramref name="ask"/> answers with the lines to show, or the reason it could not be asked.</summary>
    public static ContentDialog Test(Strings strings, Func<RuleTest, Task<(IReadOnlyList<string>? Lines, string? Problem)>> ask)
    {
        var dialog = Start(strings, strings["rules.test.title"], "Rules.Test.Dialog", null);
        var host = Field(strings["rules.test_input"], "Rules.TestInput");
        var port = Field(strings["rules.test.port"], "Rules.TestPort");
        port.PlaceholderText = "443";
        var protocol = Choice(strings["rules.test.protocol"], "Rules.TestProtocol", new[] { strings["rules.test.tcp"], strings["rules.test.udp"] }, strings["rules.test.tcp"]);
        var process = Field(strings["rules.test.process"], "Rules.TestProcess");
        var run = new Button { Content = strings["rules.test_run"], Style = (Style)Application.Current.Resources["AccentButtonStyle"] };
        AutomationProperties.SetName(run, strings["rules.test_run"]);
        AutomationProperties.SetAutomationId(run, "Rules.TestRun");
        var result = new TextBlock
        {
            IsTextSelectionEnabled = true,
            TextWrapping = TextWrapping.Wrap,
            Style = (Style)Application.Current.Resources["BodyTextBlockStyle"],
        };
        AutomationProperties.SetName(result, strings["rules.test_result"]);
        AutomationProperties.SetAutomationId(result, "Rules.TestResult");
        AutomationProperties.SetLiveSetting(result, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        var bar = MeshDialogs.ErrorBar("Rules.Test.Error");
        var column = MeshDialogs.Column(Width);
        column.Children.Add(Note(strings["rules.test.note"], "Rules.Test.Note"));
        column.Children.Add(host);
        column.Children.Add(port);
        column.Children.Add(protocol);
        column.Children.Add(process);
        column.Children.Add(run);
        column.Children.Add(bar);
        column.Children.Add(result);
        dialog.Content = column;
        run.Click += async (_, _) =>
        {
            var question = new RuleTest(host.Text, port.Text, protocol.SelectedIndex == 1, process.Text);
            MeshDialogs.Say(bar, null);
            result.Text = "";
            AutomationProperties.SetName(result, strings["rules.test_result"]);
            if (question.Problem is { } mistake)
            {
                MeshDialogs.Say(bar, strings[mistake]);
                return;
            }
            run.IsEnabled = false;
            try
            {
                var (lines, problem) = await ask(question);
                if (problem is not null)
                {
                    MeshDialogs.Say(bar, problem);
                }
                else if (lines is not null)
                {
                    result.Text = string.Join("\n", lines);
                    // A text block's name is what it shows: the answer is read out, and a test finds it, by its name.
                    AutomationProperties.SetName(result, result.Text);
                }
            }
            finally
            {
                run.IsEnabled = true;
            }
        };
        return dialog;
    }

    /// <summary>A form of two text fields: a data list (name, URL) or a device name (address, name).</summary>
    public static ContentDialog Pair(
        Strings strings,
        string title,
        string id,
        (string Label, string Id) first,
        (string Label, string Id) second,
        Func<string, string, Task<string?>> send)
    {
        var dialog = Start(strings, title, id, strings["rules.add.confirm"]);
        var one = Field(first.Label, first.Id);
        var two = Field(second.Label, second.Id);
        var bar = MeshDialogs.ErrorBar(id + ".Error");
        var column = MeshDialogs.Column(Width);
        column.Children.Add(one);
        column.Children.Add(two);
        column.Children.Add(bar);
        dialog.Content = column;
        OnPrimary(
            dialog,
            bar,
            () => one.Text.Trim().Length == 0 || two.Text.Trim().Length == 0 ? strings["rules.value.empty"] : null,
            () => send(one.Text.Trim(), two.Text.Trim()));
        return dialog;
    }

    /// <summary>The question before a rule is removed; Remove is the danger button, Cancel the default.</summary>
    public static ContentDialog Confirm(Strings strings, string title, string body, string confirm, string id)
    {
        var dialog = Start(strings, title, id, confirm);
        dialog.PrimaryButtonStyle = (Style)Application.Current.Resources["DangerButtonStyle"];
        dialog.DefaultButton = ContentDialogButton.Close;
        dialog.Content = Note(body, id + ".Body");
        return dialog;
    }
}
