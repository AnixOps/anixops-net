using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// The path latency of the activity page. It has a poll of its own, every five seconds while connected and on screen:
/// an answer takes up to a second and must not hold the page's other questions back.
/// </summary>
public sealed partial class ActivityPage
{
    private readonly DispatcherTimer pathTimer = new() { Interval = TimeSpan.FromSeconds(5) };
    private LatencyPath? path = LatencyPath.Nothing;
    private PathShown? pathDrawn;
    private bool pathConnected;
    private bool pathAsking;
    private bool pathLeft;
    // Counts the changes of the connection: an answer asked before one is dropped.
    private int pathEra;

    private void FollowPath(bool connected)
    {
        if (pathLeft || connected == pathConnected)
        {
            return;
        }
        pathConnected = connected;
        pathEra++;
        // Connected and not yet answered draws no card; without a connection it says so.
        path = connected ? null : LatencyPath.Nothing;
        DrawPath();
        if (connected)
        {
            pathTimer.Start();
            _ = AskPathAsync();
        }
        else
        {
            pathTimer.Stop();
        }
    }

    private void LeavePath()
    {
        pathLeft = true;
        pathTimer.Stop();
    }

    private async Task AskPathAsync()
    {
        // One question at a time, and none for a window that is not on the screen.
        if (pathLeft || pathAsking || !pathConnected || XamlRoot is { IsHostVisible: false })
        {
            return;
        }
        pathAsking = true;
        var era = pathEra;
        try
        {
            var answer = PathLatency.Read(await AskAsync(PathLatency.Command));
            if (!pathLeft && era == pathEra)
            {
                path = answer;
                DrawPath();
            }
        }
        catch (Exception error) when (Gone(error) || error is ChannelClosedException)
        {
            // What was measured last stays until an answer comes.
        }
        finally
        {
            pathAsking = false;
        }
    }

    private void DrawPath()
    {
        if (strings is null)
        {
            return;
        }
        var shown = path is null ? null : PathLatency.Show(strings, path);
        PathCard.Visibility = shown is null ? Visibility.Collapsed : Visibility.Visible;
        if (shown is null || shown.Equals(pathDrawn))
        {
            pathDrawn = shown;
            return;
        }
        pathDrawn = shown;
        PathRows.ItemsSource = shown.Rows;
        PathSummary.Text = shown.Summary ?? "";
        PathSummaryRow.Visibility = shown.Summary is null ? Visibility.Collapsed : Visibility.Visible;
        PathNotice.Text = shown.Notice ?? "";
        PathNoticeRow.Visibility = shown.Notice is null ? Visibility.Collapsed : Visibility.Visible;
    }
}
