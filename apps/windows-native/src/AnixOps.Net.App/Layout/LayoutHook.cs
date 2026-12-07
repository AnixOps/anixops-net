using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;

namespace AnixOps.Net.App;

/// <summary>
/// Lets the UI tests ask the window for the layout of what they have just photographed (see <see cref="LayoutDump"/>).
/// The request is a WM_COPYDATA message to the window, which Windows hands to the UI thread and which returns when the
/// file is written: 1 when it was, 0 when it was not (the reason is in <c>&lt;file&gt;.error</c> beside it). It is
/// installed only when the test sets <see cref="LayoutDump.Variable"/>.
/// </summary>
internal sealed class LayoutHook
{
    /// <summary>The tag of the request in COPYDATASTRUCT.dwData: "ANXL".</summary>
    public const int Tag = 0x4C584E41;

    private const uint CopyDataMessage = 0x004A;
    private const uint SubclassId = 0x41585A4C;

    // The delegate is kept here: native code holds only its address.
    private static readonly List<LayoutHook> installed = [];

    private readonly Window window;
    private readonly string language;
    private readonly IntPtr handle;
    private readonly SubclassProcedure procedure;

    private LayoutHook(Window window, string language)
    {
        this.window = window;
        this.language = language;
        handle = WinRT.Interop.WindowNative.GetWindowHandle(window);
        procedure = Procedure;
    }

    private delegate IntPtr SubclassProcedure(IntPtr window, uint message, IntPtr wParam, IntPtr lParam, UIntPtr id, UIntPtr data);

    /// <summary>Answers the requests of the tests that started this window.</summary>
    public static void Install(Window window, string language)
    {
        var hook = new LayoutHook(window, language);
        if (!SetWindowSubclass(hook.handle, hook.procedure, new UIntPtr(SubclassId), UIntPtr.Zero))
        {
            throw new InvalidOperationException("the layout hook was not installed");
        }
        installed.Add(hook);
    }

    private IntPtr Procedure(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam, UIntPtr id, UIntPtr data)
    {
        if (message == CopyDataMessage)
        {
            var copy = Marshal.PtrToStructure<CopyData>(lParam);
            if (copy.Tag == (IntPtr)Tag)
            {
                var request = Marshal.PtrToStringUni(copy.Data, copy.Size / 2) ?? "";
                return Answer(request) ? (IntPtr)1 : IntPtr.Zero;
            }
        }
        return DefSubclassProc(hwnd, message, wParam, lParam);
    }

    private bool Answer(string request)
    {
        var picture = request[(request.LastIndexOf('|') + 1)..];
        try
        {
            // The XAML content is drawn by a child window of the top-level window, and its top left is the origin of
            // the coordinates of the visual tree; the top-level window's own client area can start above it (the
            // frame's top border). Without the child (a host that draws the content itself) the client area is it.
            var content = FindWindowEx(handle, IntPtr.Zero, "Microsoft.UI.Content.DesktopChildSiteBridge", null);
            var origin = new NativePoint();
            if (!ClientToScreen(content != IntPtr.Zero ? content : handle, ref origin))
            {
                throw new InvalidOperationException("the window's client area is not on the screen");
            }
            LayoutDump.Write(window, language, request, origin.X, origin.Y);
            return true;
        }
        catch (Exception error)
        {
            try
            {
                File.WriteAllText(Path.ChangeExtension(picture, null) + ".layout.json.error", error.ToString());
            }
            catch (IOException)
            {
                // The test then reports that no reason was left.
            }
            return false;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct CopyData
    {
        public IntPtr Tag;
        public int Size;
        public IntPtr Data;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct NativePoint
    {
        public int X;
        public int Y;
    }

    [DllImport("comctl32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetWindowSubclass(IntPtr window, SubclassProcedure procedure, UIntPtr id, UIntPtr data);

    [DllImport("comctl32.dll")]
    private static extern IntPtr DefSubclassProc(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string? className, string? title);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ClientToScreen(IntPtr window, ref NativePoint point);
}
