using System.Text.Json;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The entry to 受管接入: in the 更多 menu and, where there is no network, beside 添加网络. It is there only where the service
/// answers for the managed device (an older service does not).
/// </summary>
public sealed partial class MeshPage
{
    private static readonly TimeSpan ManagedEvery = TimeSpan.FromSeconds(30);
    private DateTime managedAsked = DateTime.MinValue;
    private bool managedShown;
    private MeshPageKind managedKind;

    private void DrawManaged(MeshPageKind kind)
    {
        managedKind = kind;
        var on = (demo ? DemoManaged is not null : managedShown) && kind is MeshPageKind.Network or MeshPageKind.NoNetwork;
        MoreManaged.Text = strings!["mesh.managed.title"];
        MoreManaged.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        ManagedButton.Content = strings["mesh.managed.title"];
        ManagedButton.Visibility = on && kind == MeshPageKind.NoNetwork ? Visibility.Visible : Visibility.Collapsed;
        _ = LookForManagedAsync();
    }

    // The demo shows the entry only for its managed-* variants, which the pictures are taken with.
    private JsonElement? DemoManaged => demo ? MeshManagedDemo.Answer(variant) : null;

    private async Task LookForManagedAsync()
    {
        if (demo || DateTime.UtcNow - managedAsked < ManagedEvery)
        {
            return;
        }
        managedAsked = DateTime.UtcNow;
        var shown = (await AskManagedAsync()).Shown is not null;
        if (shown != managedShown)
        {
            managedShown = shown;
            if (active && strings is not null)
            {
                DrawManaged(managedKind);
            }
        }
    }

    // What the dialog shows, with a text that changes whenever it does. Any error is no entry.
    private async Task<(string Key, MeshManaged? Shown)> AskManagedAsync()
    {
        if (strings is not null && DemoManaged is { } sample)
        {
            return (sample.GetRawText(), MeshManaged.Read(strings, sample));
        }
        if (demo || core is null || strings is null || !Connected)
        {
            return ("", null);
        }
        try
        {
            var none = JsonSerializer.SerializeToElement(new { });
            var device = await core.AskAsync(MeshManaged.DeviceCommand, none, patience: AskPatience);
            JsonElement? native = null;
            try
            {
                native = await core.AskAsync(MeshManaged.NativeCommand, none, patience: AskPatience);
            }
            catch (Exception error) when (LinkFailure(error))
            {
                // The switches are hidden on any error; joining and leaving stay.
            }
            var view = await core.AskAsync(MeshManaged.ViewCommand, MeshManaged.ViewArgs(device, native), patience: AskPatience);
            return (view.GetRawText(), MeshManaged.Read(strings, view));
        }
        catch (Exception error) when (LinkFailure(error))
        {
            return ("", null);
        }
    }

    private async void OnManagedAccess(object sender, RoutedEventArgs e)
    {
        if (strings is null || (demo && DemoManaged is null))
        {
            return;
        }
        var dialog = new MeshManagedDialog(strings, AskManagedAsync, SendAsync);
        await ShowDialogAsync(dialog);
        dialog.Forget();
    }
}
