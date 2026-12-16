using AnixOps.Net.Presentation;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class WindowLimitsTests
{
    [Fact]
    public void TheLeastSizeIsNineHundredByFiveHundredAndSixtyAtOneTimes()
    {
        Assert.Equal((900, 560), WindowLimits.Physical(96));
    }

    [Theory]
    [InlineData(120u, 1125, 700)]
    [InlineData(144u, 1350, 840)]
    [InlineData(192u, 1800, 1120)]
    public void TheLeastSizeScalesWithTheDpi(uint dpi, int width, int height)
    {
        Assert.Equal((width, height), WindowLimits.Physical(dpi));
    }

    [Fact]
    public void TheLeastSizeIsRoundedToWholePixels()
    {
        // 900 * 108 / 96 = 1012.5 and 560 * 108 / 96 = 630: the half is rounded to a whole pixel either way.
        var (width, height) = WindowLimits.Physical(108);
        Assert.Equal(630, height);
        Assert.True(width >= 1012 && width <= 1013);
    }
}
