using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App;

/// <summary>
/// The confirmation the user answers before the app takes an action an AI tool asked for (docs/mcp-desktop.md section 6): a
/// dialog of the app's own, which the AI tool cannot answer, with the action in words, the choice to allow actions of the
/// same kind for 15 minutes, and Deny and Allow. Deny is the default button and what Escape does, so Return cannot allow
/// an action by a keystroke meant for another window. No answer within 60 seconds counts as no answer, and so does nothing
/// else: closing the dialog refuses. One question at a time; a second is refused at once.
/// </summary>
internal sealed class ActionConfirmer : IActionConfirmer
{
    private readonly Strings strings;
    private readonly Func<XamlRoot?> root;
    private readonly DispatcherQueue queue;
    private readonly Action bringToFront;
    private bool open;

    /// <param name="strings">The interface language's wording.</param>
    /// <param name="root">The main window's root, which the dialog is shown over; null while there is none.</param>
    /// <param name="queue">The interface's thread.</param>
    /// <param name="bringToFront">Brings the window the dialog is in to the front, so the question is seen.</param>
    public ActionConfirmer(Strings strings, Func<XamlRoot?> root, DispatcherQueue queue, Action bringToFront)
    {
        this.strings = strings;
        this.root = root;
        this.queue = queue;
        this.bringToFront = bringToFront;
    }

    public Task<JsonElement> ConfirmAsync(JsonElement action, CancellationToken cancel)
    {
        var done = new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);
        var started = queue.TryEnqueue(async () =>
        {
            try
            {
                done.SetResult(await AskAsync(action, cancel));
            }
            catch (Exception problem)
            {
                done.SetException(problem);
            }
        });
        if (!started)
        {
            throw new RefusedException("the window is gone");
        }
        return done.Task;
    }

    private async Task<JsonElement> AskAsync(JsonElement action, CancellationToken cancel)
    {
        var words = AgentActions.Describe(strings, action) ?? throw new RefusedException("this window does not know that action");
        if (open)
        {
            throw new RefusedException("another confirmation is open");
        }
        var xamlRoot = root() ?? throw new RefusedException("no window is open to ask in");
        open = true;
        try
        {
            bringToFront();
            var grant = new CheckBox { Content = strings["agent_confirm.grant"] };
            AutomationProperties.SetAutomationId(grant, "AgentConfirm.Grant");
            AutomationProperties.SetName(grant, strings["agent_confirm.grant"]);
            var what = new TextBlock
            {
                Text = words,
                IsTextSelectionEnabled = true,
                TextWrapping = TextWrapping.Wrap,
                Style = (Style)Application.Current.Resources["OpticalBodyFullTextStyle"],
            };
            AutomationProperties.SetAutomationId(what, "AgentConfirm.Action");
            var note = new TextBlock
            {
                Text = strings["agent_confirm.note"],
                TextWrapping = TextWrapping.Wrap,
                Style = (Style)Application.Current.Resources["SecondaryCaptionFullTextStyle"],
            };
            var form = new StackPanel { Spacing = 12, Width = 320 };
            form.Children.Add(what);
            form.Children.Add(grant);
            form.Children.Add(note);
            var dialog = new ContentDialog
            {
                Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"],
                Title = strings["agent_confirm.title"],
                Content = form,
                PrimaryButtonText = strings["agent_confirm.allow"],
                CloseButtonText = strings["agent_confirm.deny"],
                // Deny answers Return and Escape; Allow needs a press.
                DefaultButton = ContentDialogButton.Close,
                XamlRoot = xamlRoot,
                RequestedTheme = (xamlRoot.Content as FrameworkElement)?.ActualTheme ?? ElementTheme.Default,
                Language = UiLanguage.Tag(strings.Language),
            };
            Pages.DialogLife.Tidy(dialog);
            AutomationProperties.SetAutomationId(dialog, "AgentConfirm.Dialog");
            // The time is up: the question closes itself and the core hears that nobody answered.
            using var timeout = cancel.Register(() => queue.TryEnqueue(() => dialog.Hide()));
            var result = await dialog.ShowAsync();
            return cancel.IsCancellationRequested ? AgentActions.NoAnswer : AgentActions.Answer(result == ContentDialogResult.Primary, grant.IsChecked == true);
        }
        catch (COMException)
        {
            // Another dialog holds the window's one place for dialogs.
            throw new RefusedException("another dialog is open");
        }
        finally
        {
            open = false;
        }
    }
}
