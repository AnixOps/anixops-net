using AnixOps.Net.Presentation;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class CaptureControlsTests
{
    [Fact]
    public void WithoutAReadableStatusTheTrafficControlsWaitAndTheCaptionSaysSo()
    {
        var controls = CaptureControls.For(null);
        Assert.True(controls.SwitchEnabled);
        Assert.False(controls.ClearEnabled);
        Assert.False(controls.ExportEnabled);
        Assert.False(controls.SaveEnabled);
        Assert.Equal("activity.capture.idle", controls.CaptionKey);
    }

    [Fact]
    public void WithAStatusTheSwitchIsEnabledAndTheRestFollowsTheTraffic()
    {
        var empty = CaptureControls.For(new CaptureStatus(false, 0, 100, 0));
        Assert.True(empty.SwitchEnabled);
        Assert.False(empty.ClearEnabled);
        Assert.False(empty.ExportEnabled);
        Assert.False(empty.SaveEnabled);
        Assert.Null(empty.CaptionKey);

        var busy = CaptureControls.For(new CaptureStatus(true, 10, 100, 2));
        Assert.True(busy.SwitchEnabled);
        Assert.True(busy.ClearEnabled);
        Assert.True(busy.ExportEnabled);
        Assert.True(busy.SaveEnabled);
    }
}
