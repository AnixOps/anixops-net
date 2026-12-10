using System.Text.Json;
using System.Text.Json.Nodes;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// Sends a captured request again, edited if the user likes: method, address, headers and body in, the status, the time and the
/// response body out. The core sends it (<c>replay_request</c>); this only asks and shows.
/// </summary>
public sealed class ReplayDialog : ContentDialog
{
    private readonly Strings strings;
    private readonly Func<string, JsonElement, Task<JsonElement>> ask;
    private readonly TextBox method = new();
    private readonly TextBox url = new();
    private readonly TextBox headers = new() { AcceptsReturn = true, TextWrapping = TextWrapping.NoWrap, MinHeight = 72, MaxHeight = 120 };
    private readonly TextBox body = new() { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MinHeight = 56, MaxHeight = 120 };
    private readonly TextBlock status = new() { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    private readonly TextBox result = new() { AcceptsReturn = true, IsReadOnly = true, TextWrapping = TextWrapping.Wrap, MinHeight = 72, MaxHeight = 200 };

    public ReplayDialog(
        Strings strings,
        Func<string, JsonElement, Task<JsonElement>> ask,
        string methodText,
        string urlText,
        IReadOnlyList<Header> headerLines,
        byte[] bodyBytes)
    {
        this.strings = strings;
        this.ask = ask;
        Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"];
        Language = UiLanguage.Tag(strings.Language);
        DialogLife.Tidy(this);
        Title = strings.Format("requests.replay.title", methodText);
        PrimaryButtonText = strings["requests.replay.send"];
        CloseButtonText = strings["action.close"];
        DefaultButton = ContentDialogButton.Primary;
        PrimaryButtonClick += OnSend;

        method.Text = methodText;
        url.Text = urlText;
        headers.Text = string.Join('\n', headerLines.Select(header => $"{header.Name}: {header.Value}"));
        body.Text = BodyText.IsText(bodyBytes) ? BodyText.Raw(bodyBytes) : "";
        Named(method, "requests.replay.method", "Requests.Replay.Method");
        Named(url, "requests.replay.url", "Requests.Replay.Url");
        Named(headers, "requests.replay.headers", "Requests.Replay.Headers");
        Named(body, "requests.replay.body", "Requests.Replay.Body");
        AutomationProperties.SetName(result, strings["requests.tab.response"]);
        AutomationProperties.SetAutomationId(result, "Requests.Replay.Result");
        AutomationProperties.SetAutomationId(status, "Requests.Replay.Status");
        AutomationProperties.SetLiveSetting(status, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);

        var panel = new StackPanel { Width = 520, Spacing = 8 };
        panel.Children.Add(method);
        panel.Children.Add(url);
        panel.Children.Add(headers);
        panel.Children.Add(body);
        panel.Children.Add(status);
        panel.Children.Add(result);
        Content = panel;
    }

    private void Named(TextBox box, string wording, string id)
    {
        box.Header = strings[wording];
        AutomationProperties.SetName(box, strings[wording]);
        AutomationProperties.SetAutomationId(box, id);
    }

    private async void OnSend(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        // The dialog stays open to show what came back.
        args.Cancel = true;
        var lines = new JsonArray();
        foreach (var line in headers.Text.Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries))
        {
            var colon = line.IndexOf(':', StringComparison.Ordinal);
            if (colon > 0)
            {
                lines.Add(new JsonArray(line[..colon].Trim(), line[(colon + 1)..].Trim()));
            }
        }
        var request = new JsonObject
        {
            ["method"] = method.Text.Trim(),
            ["url"] = url.Text.Trim(),
            ["headers"] = lines,
            ["body_base64"] = Convert.ToBase64String(System.Text.Encoding.UTF8.GetBytes(body.Text)),
        };
        status.Text = strings["requests.replay.sending"];
        IsPrimaryButtonEnabled = false;
        try
        {
            var answer = await ask("replay_request", CaptureCommands.Args(("request", request)));
            var bytes = Convert.FromBase64String(J.Text(answer, "bodyBase64"));
            status.Text = strings.Format(
                "requests.replay.result",
                J.Number(answer, "status"),
                Measures.Duration((int)Math.Clamp(J.Number(answer, "elapsedMs"), 0, int.MaxValue)));
            result.Text = BodyText.Show(bytes, BodyText.Mode.Pretty);
        }
        catch (Exception error) when (error is IOException or TimeoutException or RefusedException or ChannelClosedException or FormatException)
        {
            status.Text = strings.Format("requests.replay.failed", error.Message);
        }
        finally
        {
            IsPrimaryButtonEnabled = true;
        }
    }
}
