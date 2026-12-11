using System;
using System.Runtime.InteropServices;
using System.Threading;
using AnixOps.Net.Presentation;

namespace AnixOps.Net.App.UiTests;

// The size of the main window: the tests that photograph a page at the window's least size (docs/ui-ux.md, 主窗口最小尺寸) and
// the one that asks for less.
public sealed partial class AppSession
{
    private static readonly IntPtr PerMonitorV2 = new(-4);
    private const uint NoMoveFlag = 0x0002;
    private const uint NoZOrderFlag = 0x0004;
    private const uint NoActivateFlag = 0x0010;

    /// <summary>The main window's outer size in device pixels, and the DPI it is drawn at.</summary>
    public (int Width, int Height, uint Dpi) OuterSize()
    {
        var handle = new IntPtr(mainHandle);
        var before = SetThreadDpiAwarenessContext(PerMonitorV2);
        try
        {
            if (!GetWindowRect(handle, out var rect))
            {
                throw new InvalidOperationException("the window's size cannot be read");
            }
            return (rect.Right - rect.Left, rect.Bottom - rect.Top, GetDpiForWindow(handle));
        }
        finally
        {
            SetThreadDpiAwarenessContext(before);
        }
    }

    /// <summary>The least outer size the app allows at the window's DPI, as <see cref="WindowLimits"/> says.</summary>
    public (int Width, int Height) LeastSize() => WindowLimits.Physical(OuterSize().Dpi);

    /// <summary>Asks for this outer size (device pixels), keeping the window's place, and returns the size it has after.</summary>
    public (int Width, int Height) Resize(int width, int height)
    {
        var handle = new IntPtr(mainHandle);
        var before = SetThreadDpiAwarenessContext(PerMonitorV2);
        try
        {
            if (!SetWindowPos(handle, IntPtr.Zero, 0, 0, width, height, NoMoveFlag | NoZOrderFlag | NoActivateFlag))
            {
                throw new InvalidOperationException($"the window cannot be sized to {width} x {height}");
            }
        }
        finally
        {
            SetThreadDpiAwarenessContext(before);
        }
        var size = OuterSize();
        return (size.Width, size.Height);
    }

    /// <summary>
    /// Sizes the window to its least size, by asking for exactly that, and waits for the page to be laid out at it. The
    /// pictures that follow are the ones that G1-G14 read for narrow windows.
    /// </summary>
    public void ResizeToLeast()
    {
        var (width, height) = LeastSize();
        var actual = Resize(width, height);
        if (actual != (width, height))
        {
            throw new InvalidOperationException($"the window is {actual.Width} x {actual.Height} after asking for its least size {width} x {height}");
        }
        // The page re-plans on its size changes (columns, inspector, search); give the layout a moment before the next look.
        Thread.Sleep(500);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct SizeRect
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetWindowRect(IntPtr window, out SizeRect rect);

    [DllImport("user32.dll")]
    private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
}
