namespace AnixOps.Net.Presentation;

/// <summary>
/// The least size of the main window (docs/ui-ux.md, "主窗口最小尺寸"), in effective pixels (1x). The app holds the window to it
/// (WM_GETMINMAXINFO), and the UI tests photograph every page at it and check that a smaller request is refused.
/// </summary>
public static class WindowLimits
{
    /// <summary>900: the sidebar is expanded from this width (220 wide), which leaves the content of a page about 660.</summary>
    public const int MinWidth = 900;

    /// <summary>560: the title bar, a page's toolbar and a few rows; every page scrolls below that.</summary>
    public const int MinHeight = 560;

    /// <summary>The size in device pixels at this DPI (96 is 1x), rounded; the same number for the app and the tests.</summary>
    public static (int Width, int Height) Physical(uint dpi) =>
        ((int)Math.Round(MinWidth * dpi / 96.0), (int)Math.Round(MinHeight * dpi / 96.0));
}
