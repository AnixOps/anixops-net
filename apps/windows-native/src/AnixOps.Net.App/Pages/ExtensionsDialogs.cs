using AnixOps.Net.App.Controls;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The dialogs of the extensions page and of the overview's HTTPS decryption switch: the confirmation before decryption
/// is turned on (G3), the confirmations of a deletion and the forms. Each is a ContentDialog; what a form sends is the
/// page's, which answers with the reason it was refused or null.
/// </summary>
internal static class ExtensionsDialogs
{
    public static ContentDialog Make(Strings strings, XamlRoot root, ElementTheme theme, string title, string id, UIElement content, string primary, string close)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = root,
            RequestedTheme = theme,
            Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"],
            Title = title,
            Content = content,
            PrimaryButtonText = primary,
            CloseButtonText = close,
            DefaultButton = ContentDialogButton.Primary,
            Language = UiLanguage.Tag(strings.Language),
        };
        DialogLife.Tidy(dialog);
        AutomationProperties.SetAutomationId(dialog, id);
        return dialog;
    }

    public static TextBlock Note(string text, string? id = null)
    {
        var note = new TextBlock
        {
            Text = text,
            Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"],
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
            TextWrapping = TextWrapping.Wrap,
        };
        if (id is not null)
        {
            AutomationProperties.SetAutomationId(note, id);
        }
        return note;
    }

    public static StackPanel Column() => new() { Width = 440, Spacing = 12 };

    public static InfoBar ErrorBar(string id)
    {
        var bar = new InfoBar { Severity = InfoBarSeverity.Error, IsClosable = false, IsOpen = false };
        AutomationProperties.SetAutomationId(bar, id);
        return bar;
    }

    /// <summary>A text field with its label as the header and as the accessible name.</summary>
    public static TextBox Field(string label, string id, string text = "", bool multiline = false, double height = 0)
    {
        var box = new TextBox { Header = label, Text = text, IsSpellCheckEnabled = false };
        if (multiline)
        {
            box.AcceptsReturn = true;
            box.TextWrapping = TextWrapping.Wrap;
            box.Height = height > 0 ? height : 110;
        }
        AutomationProperties.SetName(box, label);
        AutomationProperties.SetAutomationId(box, id);
        return box;
    }

    /// <summary>Asks the person to turn HTTPS decryption on (G3). True when they agreed.</summary>
    public static async Task<bool> ConsentAsync(Strings strings, XamlRoot root, ElementTheme theme)
    {
        var body = Note(strings["extensions.consent.body"], "Extensions.DecryptConsent");
        var dialog = Make(strings, root, theme, strings["extensions.consent.title"], "Extensions.DecryptConsent.Dialog", body, strings["extensions.consent.accept"], strings["extensions.confirm.cancel"]);
        dialog.DefaultButton = ContentDialogButton.Close;
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }

    /// <summary>Asks the person to confirm something that cannot be taken back at once. Cancel is the default.</summary>
    public static async Task<bool> ConfirmAsync(Strings strings, XamlRoot root, ElementTheme theme, string title, string? body, string confirm, bool danger, string id)
    {
        var dialog = Make(strings, root, theme, title, id, body is null ? new StackPanel() : Note(body), confirm, strings["extensions.confirm.cancel"]);
        if (danger)
        {
            dialog.PrimaryButtonStyle = (Style)Application.Current.Resources["DangerButtonStyle"];
        }
        dialog.DefaultButton = ContentDialogButton.Close;
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }

    /// <summary>
    /// Shows a form. The primary button waits for what it sends: a mistake of the form or a refusal keeps the dialog open and
    /// is said in its bar; a success closes it. True when it was sent.
    /// </summary>
    public static async Task<bool> FormAsync(ContentDialog dialog, InfoBar bar, Func<string?> check, Func<Task<string?>> send)
    {
        var sent = false;
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                bar.IsOpen = false;
                if (check() is { } mistake)
                {
                    args.Cancel = true;
                    bar.Message = mistake;
                    bar.IsOpen = true;
                    return;
                }
                dialog.IsPrimaryButtonEnabled = false;
                var problem = await send();
                if (problem is not null)
                {
                    args.Cancel = true;
                    bar.Message = problem;
                    bar.IsOpen = true;
                }
                else
                {
                    sent = true;
                }
            }
            finally
            {
                dialog.IsPrimaryButtonEnabled = true;
                deferral.Complete();
            }
        };
        await dialog.ShowAsync();
        return sent;
    }
}
