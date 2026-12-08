using AnixOps.Net.App.Controls;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace AnixOps.Net.App;

/// <summary>
/// The first start: the user agreement, then the choice of how the app is used, as the Apple clients and the Linux window ask
/// them (docs/debug-mode.md). Each is asked once and kept in <see cref="AppPrefs"/>. Declining the agreement says that the app
/// cannot be used without it and offers to read it again or to quit. Dialogs of the main window, one after the other; their
/// automation ids are <c>FirstRun.Terms</c> and <c>FirstRun.ModeChoice</c>.
/// </summary>
internal static class FirstRun
{
    /// <summary>Asks what <paramref name="prefs"/> says is still to be asked; <paramref name="changed"/> hears the preferences after each answer
    /// (they are saved before it is called).</summary>
    public static async Task AskAsync(Strings strings, XamlRoot root, AppPrefs prefs, Action<AppPrefs> changed, Action quit)
    {
        var language = UiLanguage.Tag(strings.Language);
        while (prefs.NeedsTerms)
        {
            if (await TermsAsync(strings, root, language))
            {
                prefs = prefs with { Terms = AppPrefs.TermsVersion };
                Keep(prefs, changed);
            }
            else if (!await ReadAgainAsync(strings, root, language))
            {
                quit();
                return;
            }
        }
        if (prefs.NeedsMode)
        {
            prefs = prefs with { Mode = await ModeAsync(strings, root, language) };
            Keep(prefs, changed);
        }
    }

    private static void Keep(AppPrefs prefs, Action<AppPrefs> changed)
    {
        try
        {
            prefs.Save(AppPrefs.DefaultPath());
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // A folder that cannot be written asks again at the next start; the app is usable meanwhile.
        }
        changed(prefs);
    }

    private static TextBlock Words(string text, string style = "SecondaryCaptionFullTextStyle") => new()
    {
        Text = text,
        TextWrapping = TextWrapping.Wrap,
        Style = (Style)Application.Current.Resources[style],
    };

    private static async Task<bool> TermsAsync(Strings strings, XamlRoot root, string language)
    {
        var column = new StackPanel { Spacing = 8, Width = 360 };
        column.Children.Add(Words(strings["first_run.terms.summary"]));
        column.Children.Add(Words(strings["first_run.terms.data"]));
        var full = new HyperlinkButton
        {
            Content = strings["first_run.terms.full"],
            NavigateUri = new Uri(Settings.TermsUrl),
            Padding = new Thickness(0),
        };
        AutomationProperties.SetName(full, strings["first_run.terms.full"]);
        AutomationProperties.SetAutomationId(full, "FirstRun.TermsFull");
        column.Children.Add(full);
        var dialog = RootDialogs.Make(root, language, strings["first_run.terms"], column, "FirstRun.Terms");
        dialog.PrimaryButtonText = strings["first_run.terms.accept"];
        dialog.CloseButtonText = strings["first_run.terms.decline"];
        dialog.DefaultButton = ContentDialogButton.Primary;
        return await RootDialogs.ShowAsync(dialog) == ContentDialogResult.Primary;
    }

    /// <summary>True to read the agreement again, false to quit.</summary>
    private static async Task<bool> ReadAgainAsync(Strings strings, XamlRoot root, string language)
    {
        var dialog = RootDialogs.Make(root, language, strings["first_run.terms"], Words(strings["first_run.terms.declined"], "OpticalBodyFullTextStyle"), "FirstRun.TermsDeclined");
        dialog.PrimaryButtonText = strings["first_run.terms.full"];
        dialog.CloseButtonText = strings["action.quit"];
        dialog.DefaultButton = ContentDialogButton.Primary;
        return await RootDialogs.ShowAsync(dialog) == ContentDialogResult.Primary;
    }

    private static async Task<AppMode> ModeAsync(Strings strings, XamlRoot root, string language)
    {
        var column = new StackPanel { Spacing = 8, Width = 360 };
        column.Children.Add(Words(strings["first_run.mode_choice.summary"]));
        // Network debugging is chosen at first (docs/debug-mode.md); the proxy is one click away.
        var choices = new RadioButtons { SelectedIndex = 0 };
        var wording = new[] { ("first_run.mode_choice.debug", AppMode.Debug), ("first_run.mode_choice.proxy", AppMode.Proxy) };
        foreach (var (id, mode) in wording)
        {
            var option = new RadioButton { Content = Words(strings[id], "OpticalBodyFullTextStyle"), Tag = mode };
            AutomationProperties.SetName(option, strings[id]);
            AutomationProperties.SetAutomationId(option, "FirstRun.Mode." + AppPrefs.Id(mode));
            choices.Items.Add(option);
        }
        AutomationProperties.SetName(choices, strings["first_run.mode_choice"]);
        column.Children.Add(choices);
        var dialog = RootDialogs.Make(root, language, strings["first_run.mode_choice"], column, "FirstRun.ModeChoice");
        dialog.PrimaryButtonText = strings["first_run.mode_choice.start"];
        dialog.DefaultButton = ContentDialogButton.Primary;
        // The only button: closing the dialog any other way (Escape) starts with what was selected.
        await RootDialogs.ShowAsync(dialog);
        return choices.SelectedItem is RadioButton { Tag: AppMode chosen } ? chosen : AppMode.Debug;
    }
}
