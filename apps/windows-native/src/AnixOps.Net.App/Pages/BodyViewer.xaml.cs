using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>A body as text: formatted, raw or hex, with buttons that save it or open it in another app.</summary>
public sealed partial class BodyViewer : UserControl
{
    private byte[] bytes = [];
    private BodyText.Mode mode = BodyText.Mode.Pretty;

    public BodyViewer()
    {
        InitializeComponent();
    }

    /// <summary>The user asked to save (false) or open (true) the body as it is shown.</summary>
    public event Action<bool>? Wanted;

    /// <summary>The bytes as shown, decompressed when they could be.</summary>
    public byte[] Bytes => bytes;

    /// <summary>Names the controls: the body's own id and, for the side that can be saved, the buttons' ids.</summary>
    public void Prepare(Strings strings, string bodyId, string? saveId, string? openId)
    {
        AutomationProperties.SetAutomationId(Text, bodyId);
        AutomationProperties.SetName(Text, strings["requests.body"]);
        AutomationProperties.SetName(Modes, strings["requests.body.mode"]);
        PrettyMode.Text = strings["requests.body.mode.pretty"];
        RawMode.Text = strings["requests.body.mode.raw"];
        HexMode.Text = strings["requests.body.mode.hex"];
        AutomationProperties.SetName(SaveButton, strings["requests.body_save"]);
        ToolTipService.SetToolTip(SaveButton, strings["requests.body_save"]);
        AutomationProperties.SetName(OpenButton, strings["requests.body_open"]);
        ToolTipService.SetToolTip(OpenButton, strings["requests.body_open"]);
        if (saveId is not null)
        {
            AutomationProperties.SetAutomationId(SaveButton, saveId);
        }
        if (openId is not null)
        {
            AutomationProperties.SetAutomationId(OpenButton, openId);
        }
        empty = strings["requests.body.empty"];
        Draw();
    }

    private string empty = "";

    /// <summary>Shows a body. <paramref name="note"/> says what the viewer did to it or why it is not whole.</summary>
    public void Show(byte[] data, string? note)
    {
        bytes = data;
        Note.Text = note ?? "";
        Note.Visibility = string.IsNullOrEmpty(note) ? Visibility.Collapsed : Visibility.Visible;
        SaveButton.IsEnabled = data.Length > 0;
        OpenButton.IsEnabled = data.Length > 0;
        Draw();
    }

    private void Draw() => Text.Text = bytes.Length == 0 ? empty : BodyText.Show(bytes, mode);

    private void OnModeChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        var selected = sender.SelectedItem;
        mode = selected == HexMode ? BodyText.Mode.Hex : selected == RawMode ? BodyText.Mode.Raw : BodyText.Mode.Pretty;
        Draw();
    }

    private void OnSave(object sender, RoutedEventArgs e) => Wanted?.Invoke(false);

    private void OnOpen(object sender, RoutedEventArgs e) => Wanted?.Invoke(true);
}
