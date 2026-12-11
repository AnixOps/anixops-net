using System.Runtime.InteropServices;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;

namespace AnixOps.Net.App;

/// <summary>
/// Holds a window to <see cref="WindowLimits"/>: answers WM_GETMINMAXINFO with the least size at the DPI of the monitor the
/// window is on now (so it follows the window to another monitor). The size is the outer one, like the window's own.
/// </summary>
internal sealed class WindowMinimum
{
    private const uint GetMinMaxInfoMessage = 0x0024;
    private const uint SubclassId = 0x41584D4E;

    // The delegate is kept here: native code holds only its address.
    private static readonly List<WindowMinimum> installed = [];

    private readonly SubclassProcedure procedure;

    private WindowMinimum() => procedure = Procedure;

    private delegate IntPtr SubclassProcedure(IntPtr window, uint message, IntPtr wParam, IntPtr lParam, UIntPtr id, UIntPtr data);

    /// <summary>Makes the window refuse to be dragged or sized smaller than the least size.</summary>
    public static void Install(Window window)
    {
        var minimum = new WindowMinimum();
        var handle = WinRT.Interop.WindowNative.GetWindowHandle(window);
        if (!SetWindowSubclass(handle, minimum.procedure, new UIntPtr(SubclassId), UIntPtr.Zero))
        {
            throw new InvalidOperationException("the window's least size was not installed");
        }
        installed.Add(minimum);
    }

    private static IntPtr Procedure(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam, UIntPtr id, UIntPtr data)
    {
        if (message == GetMinMaxInfoMessage)
        {
            var info = Marshal.PtrToStructure<MinMaxInfo>(lParam);
            var (width, height) = WindowLimits.Physical(GetDpiForWindow(hwnd));
            info.MinTrackWidth = width;
            info.MinTrackHeight = height;
            Marshal.StructureToPtr(info, lParam, false);
            return IntPtr.Zero;
        }
        return DefSubclassProc(hwnd, message, wParam, lParam);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MinMaxInfo
    {
        public int ReservedX;
        public int ReservedY;
        public int MaxSizeWidth;
        public int MaxSizeHeight;
        public int MaxPositionX;
        public int MaxPositionY;
        public int MinTrackWidth;
        public int MinTrackHeight;
        public int MaxTrackWidth;
        public int MaxTrackHeight;
    }

    [DllImport("comctl32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetWindowSubclass(IntPtr window, SubclassProcedure procedure, UIntPtr id, UIntPtr data);

    [DllImport("comctl32.dll")]
    private static extern IntPtr DefSubclassProc(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);
}
