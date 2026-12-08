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
/// Carries out the <c>anixops://</c> links the system handed the app. A program the system starts for a link gives it to the
/// core (<c>receive_app_links</c>) and the window that is open takes it (<c>take_app_links</c>, asked every second); a program
/// that is the only one carries out the links it was started with. What a link does is what the button of the same name does
/// (<see cref="AppLinks"/>); an import is never saved without the user's yes.
/// </summary>
internal sealed class AppLinkRunner
{
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan Change = TimeSpan.FromSeconds(120);

    private readonly Strings strings;
    private readonly CoreLink core;
    private readonly Func<XamlRoot?> root;
    private readonly Action bringToFront;
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    private readonly Queue<string> started;
    private bool busy;

    /// <param name="started">The links the program was started with: carried out once the core answers.</param>
    public AppLinkRunner(Strings strings, CoreLink core, Func<XamlRoot?> root, Action bringToFront, IEnumerable<string> started)
    {
        this.strings = strings;
        this.core = core;
        this.root = root;
        this.bringToFront = bringToFront;
        this.started = new Queue<string>(started);
    }

    public void Start()
    {
        timer.Tick += (_, _) => _ = RunAsync();
        timer.Start();
    }

    public void Stop() => timer.Stop();

    private async Task RunAsync()
    {
        if (busy || core.Status.State != LinkState.Connected)
        {
            return;
        }
        busy = true;
        try
        {
            var links = new List<string>(started);
            started.Clear();
            try
            {
                links.AddRange(AppLinks.Read(await core.AskAsync(AppLinks.Take, JsonSerializer.SerializeToElement(new { }), Patience)));
            }
            catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
            {
                // A core that does not keep links, or that is gone: nothing to take.
            }
            foreach (var link in links)
            {
                bringToFront();
                await CarryOutAsync(link);
            }
        }
        finally
        {
            busy = false;
        }
    }

    private async Task<JsonElement> AskAsync(string command, JsonElement args) => await core.AskAsync(command, args, Change);

    private async Task CarryOutAsync(string link)
    {
        LinkOutcome outcome;
        try
        {
            outcome = await AppLinks.ExecuteAsync(AskAsync, link);
        }
        catch (RefusedException refused)
        {
            outcome = new LinkOutcome(LinkOutcomeKind.Refused, refused.Message);
        }
        catch (Exception error) when (error is IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            outcome = new LinkOutcome(LinkOutcomeKind.Refused, error.Message);
        }
        switch (outcome.Kind)
        {
            case LinkOutcomeKind.Done:
                return;
            case LinkOutcomeKind.Import:
                await AskImportAsync(outcome.Detail ?? "");
                return;
            case LinkOutcomeKind.Missing:
                await SayAsync(strings.Format("applink.node_missing", outcome.Detail ?? ""));
                return;
            case LinkOutcomeKind.Invalid:
                await SayAsync(strings.Format("applink.invalid", outcome.Detail ?? link));
                return;
            default:
                await SayAsync(strings.Format("applink.failed", outcome.Detail ?? ""));
                return;
        }
    }

    private ContentDialog? Dialog(string title, string words, string id)
    {
        if (root() is not { } xaml)
        {
            return null;
        }
        var text = new TextBlock
        {
            Text = words,
            IsTextSelectionEnabled = true,
            TextWrapping = TextWrapping.Wrap,
            Width = 360,
            Style = (Style)Application.Current.Resources["OpticalBodyFullTextStyle"],
        };
        AutomationProperties.SetAutomationId(text, id + ".Text");
        return RootDialogs.Make(xaml, UiLanguage.Tag(strings.Language), title, text, id);
    }

    private async Task AskImportAsync(string url)
    {
        if (Dialog(strings["applink.import.title"], url, "AppLink.Import") is not { } dialog)
        {
            return;
        }
        dialog.PrimaryButtonText = strings["applink.import.confirm"];
        dialog.CloseButtonText = strings["action.cancel"];
        // Cancel answers Return and Escape: a link from outside saves nothing by a keystroke meant for another window.
        dialog.DefaultButton = ContentDialogButton.Close;
        if (await RootDialogs.ShowAsync(dialog) != ContentDialogResult.Primary)
        {
            return;
        }
        try
        {
            await AskAsync("import_subscription", JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["location"] = url }));
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            await SayAsync(strings.Format("applink.failed", error.Message));
        }
    }

    private async Task SayAsync(string words)
    {
        if (Dialog(strings["app.name"], words, "AppLink.Failed") is not { } dialog)
        {
            return;
        }
        dialog.CloseButtonText = strings["action.close"];
        await RootDialogs.ShowAsync(dialog);
    }
}
