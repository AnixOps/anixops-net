using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;

namespace AnixOps.Net.App.UiTests;

/// <summary>One run of the built app, seen through UI Automation.</summary>
public sealed class AppSession : IDisposable
{
    /// <summary>The app's executable: named by ANIXOPS_NET_APP_EXE, or the one this solution built.</summary>
    public const string ExecutableVariable = "ANIXOPS_NET_APP_EXE";

    /// <summary>Where screenshots go; without it they are not taken.</summary>
    public const string ScreenshotsVariable = "ANIXOPS_NET_SCREENSHOTS";

    /// <summary>Tells the app to answer layout requests; the same name as LayoutDump.Variable in the app.</summary>
    private const string LayoutVariable = "ANIXOPS_NET_LAYOUT_DUMP";

    private const string ExecutableName = "AnixOpsNet.exe";
#if DEBUG
    private const string Configuration = "Debug";
#else
    private const string Configuration = "Release";
#endif

    private static readonly TimeSpan StartPatience = TimeSpan.FromSeconds(60);
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(15);

    private readonly Process process;

    private AppSession(Process process, AutomationElement window)
    {
        this.process = process;
        Window = window;
        // The settings are a window of their own, and a process's main window is the one on top: remember which was first.
        mainHandle = window.Current.NativeWindowHandle;
    }

    private readonly int mainHandle;

    /// <summary>The app's main window.</summary>
    public AutomationElement Window { get; }

    /// <summary>Every top-level window of the app: the main window, and the settings window while it is open.</summary>
    public IReadOnlyList<AutomationElement> Windows() =>
        SettingsWindow() is { } settings ? [Window, settings] : [Window];

    /// <summary>The settings window, or null while it is not open: the app's other visible window.</summary>
    public AutomationElement? SettingsWindow()
    {
        var found = IntPtr.Zero;
        EnumWindows(
            (candidate, _) =>
            {
                GetWindowThreadProcessId(candidate, out var owner);
                if (owner != (uint)process.Id || candidate.ToInt32() == mainHandle || !IsWindowVisible(candidate))
                {
                    return true;
                }
                var kind = new System.Text.StringBuilder(256);
                GetClassName(candidate, kind, kind.Capacity);
                if (kind.ToString() == "WinUIDesktopWin32WindowClass")
                {
                    found = candidate;
                    return false;
                }
                return true;
            },
            IntPtr.Zero);
        return found == IntPtr.Zero ? null : AutomationElement.FromHandle(found);
    }

    /// <summary>What to add to "no window" for the next reader: whether the process is alive and responding, what it has
    /// used, and every top-level window it owns, visible or not.</summary>
    private static string Diagnose(Process process)
    {
        var text = new System.Text.StringBuilder();
        try
        {
            process.Refresh();
            text.Append($" (process {process.Id}: HasExited={process.HasExited}");
            if (!process.HasExited)
            {
                text.Append($", Responding={process.Responding}, threads={process.Threads.Count}, TotalProcessorTime={process.TotalProcessorTime}, MainWindowHandle={process.MainWindowHandle}");
            }
            text.Append(')');
        }
        catch (Exception error) when (error is InvalidOperationException or System.ComponentModel.Win32Exception or NotSupportedException)
        {
            text.Append($" (process state unavailable: {error.Message})");
        }
        var windows = new List<string>();
        EnumWindows(
            (candidate, _) =>
            {
                GetWindowThreadProcessId(candidate, out var owner);
                if (owner == (uint)process.Id)
                {
                    var kind = new System.Text.StringBuilder(256);
                    GetClassName(candidate, kind, kind.Capacity);
                    var title = new System.Text.StringBuilder(256);
                    GetWindowText(candidate, title, title.Capacity);
                    windows.Add($"0x{candidate.ToInt64():X} class='{kind}' title='{title}' visible={IsWindowVisible(candidate)}");
                }
                return true;
            },
            IntPtr.Zero);
        text.Append(windows.Count == 0 ? "; the process owns no top-level window" : "; top-level windows: " + string.Join("; ", windows));
        return text.ToString();
    }

    private delegate bool EnumWindowsProc(IntPtr window, IntPtr parameter);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr parameter);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool IsWindowVisible(IntPtr window);

    /// <summary>Starts the app and waits for its window.</summary>
    public static AppSession Start(params string[] arguments) => Start(new Dictionary<string, string>(), arguments);

    /// <summary>Starts the app with more variables in its environment (a file of its own for what the first start settled, say).
    /// A test's window does not ask the first-run questions unless the arguments say <c>--first-run show</c>.</summary>
    public static AppSession Start(IReadOnlyDictionary<string, string> environment, params string[] arguments)
    {
        var start = new ProcessStartInfo(Executable()) { UseShellExecute = false };
        if (!string.IsNullOrEmpty(Environment.GetEnvironmentVariable(ScreenshotsVariable)))
        {
            // The window then answers the request for the layout of each picture (LayoutDump in the app).
            start.Environment[LayoutVariable] = "1";
        }
        // The colour scheme and language a test picks in the settings go to a file of its own, not the user's.
        start.Environment["ANIXOPS_NET_UI_PREFS"] = Path.Combine(Path.GetTempPath(), "anixops-ui-" + Guid.NewGuid().ToString("N") + ".json");
        start.Environment["ANIXOPS_NET_APP_PREFS"] = Path.Combine(Path.GetTempPath(), "anixops-app-" + Guid.NewGuid().ToString("N") + ".json");
        foreach (var (name, value) in environment)
        {
            start.Environment[name] = value;
        }
        if (!arguments.Contains("--first-run"))
        {
            start.ArgumentList.Add("--first-run");
            start.ArgumentList.Add("skip");
        }
        foreach (var argument in arguments)
        {
            start.ArgumentList.Add(argument);
        }
        var process = Process.Start(start) ?? throw new InvalidOperationException("the app did not start");
        try
        {
            var deadline = DateTime.UtcNow + StartPatience;
            while (true)
            {
                if (process.HasExited)
                {
                    throw new InvalidOperationException($"the app exited with code {process.ExitCode} before showing a window");
                }
                process.Refresh();
                if (process.MainWindowHandle != IntPtr.Zero)
                {
                    break;
                }
                if (DateTime.UtcNow > deadline)
                {
                    throw new TimeoutException($"the app showed no window within {StartPatience.TotalSeconds:0} s{Diagnose(process)}");
                }
                Thread.Sleep(100);
            }
            return new AppSession(process, AutomationElement.FromHandle(process.MainWindowHandle));
        }
        catch
        {
            Stop(process);
            throw;
        }
    }

    /// <summary>The element with this automation id, waiting for it to appear.</summary>
    public AutomationElement Find(string automationId)
    {
        var condition = new PropertyCondition(AutomationElement.AutomationIdProperty, automationId);
        AutomationElement? found = null;
        Wait(() => (found = Windows().Select(window => window.FindFirst(TreeScope.Descendants, condition)).FirstOrDefault(element => element is not null)) is not null, () => $"no element '{automationId}'" + Ended());
        return found!;
    }

    /// <summary>The bounds of the element with this automation id, once layout has given it a size.</summary>
    public System.Windows.Rect WaitForBounds(string automationId)
    {
        var element = Find(automationId);
        Wait(() => !element.Current.BoundingRectangle.IsEmpty, $"'{automationId}' has no bounds");
        return element.Current.BoundingRectangle;
    }

    /// <summary>What to add to a failure when the app is no longer running: how it ended.</summary>
    private string Ended()
    {
        try
        {
            process.Refresh();
            return process.HasExited ? $" (the app has exited with code {process.ExitCode}){CrashRecord()}" : " (the app is running)";
        }
        catch (InvalidOperationException)
        {
            return "";
        }
    }

    /// <summary>The newest crash and runtime records Windows wrote for the app (the module that failed, the exception code and its
    /// offset), so that a crash with no managed exception can be read from the log of the run. Empty when none can be read.</summary>
    private static string CrashRecord()
    {
        try
        {
            var query = new ProcessStartInfo("wevtutil.exe")
            {
                UseShellExecute = false,
                RedirectStandardOutput = true,
                CreateNoWindow = true,
            };
            foreach (var argument in new[]
            {
                "qe", "Application", "/c:3", "/rd:true", "/f:text",
                "/q:*[System[Provider[@Name='Application Error' or @Name='.NET Runtime' or @Name='Windows Error Reporting'] and TimeCreated[timediff(@SystemTime) <= 120000]]]",
            })
            {
                query.ArgumentList.Add(argument);
            }
            using var reader = Process.Start(query);
            if (reader is null)
            {
                return "";
            }
            var text = reader.StandardOutput.ReadToEnd();
            return reader.WaitForExit(10_000) && text.Trim().Length > 0 ? Environment.NewLine + text.Trim() : "";
        }
        catch (Exception error) when (error is System.ComponentModel.Win32Exception or InvalidOperationException or IOException)
        {
            return "";
        }
    }

    /// <summary>Waits until no element has this automation id: a closed pane, a folded row.</summary>
    public void WaitUntilGone(string automationId)
    {
        var condition = new PropertyCondition(AutomationElement.AutomationIdProperty, automationId);
        Wait(() => Windows().All(window => window.FindFirst(TreeScope.Descendants, condition) is null), $"'{automationId}' is still there");
    }

    /// <summary>Selects a sidebar entry the way assistive technology does.</summary>
    public void Select(string automationId)
    {
        var item = Find(automationId);
        if (item.TryGetCurrentPattern(SelectionItemPattern.Pattern, out var selection))
        {
            ((SelectionItemPattern)selection).Select();
        }
        else if (item.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke))
        {
            ((InvokePattern)invoke).Invoke();
        }
        else
        {
            throw new InvalidOperationException($"'{automationId}' can be neither selected nor invoked");
        }
    }

    /// <summary>Waits until the element with this automation id has this name.</summary>
    public void WaitForName(string automationId, string expected)
    {
        var last = "";
        Wait(
            () => (last = Find(automationId).Current.Name) == expected,
            () => $"'{automationId}' reads '{last}', expected '{expected}'");
    }

    /// <summary>Waits until the element with this automation id has this help text (what the page says of its state in words).</summary>
    public void WaitForHelp(string automationId, string expected)
    {
        var last = "";
        Wait(
            () => (last = Find(automationId).Current.HelpText) == expected,
            () => $"'{automationId}' has the help text '{last}', expected '{expected}'");
    }

    /// <summary>Every element under the window, in tree order.</summary>
    public IReadOnlyList<AutomationElement> Elements() =>
        Windows().SelectMany(window => window.FindAll(TreeScope.Descendants, Condition.TrueCondition).Cast<AutomationElement>()).ToList();

    public void ResizeWidth(int width)
    {
        var handle = new IntPtr(mainHandle);
        var pixels = (int)Math.Round(width * GetDpiForWindow(handle) / 96.0);
        var height = (int)Window.Current.BoundingRectangle.Height;
        const uint noZOrder = 0x0004;
        if (!SetWindowPos(handle, IntPtr.Zero, 0, 0, pixels, height, NoMove | noZOrder | NoActivate))
        {
            throw new InvalidOperationException("the test window could not be resized");
        }
        Wait(() => Math.Abs(Window.Current.BoundingRectangle.Width - pixels) <= 1, $"the test window did not resize to {pixels} px");
    }

    /// <summary>
    /// Saves a picture of the window as <paramref name="name"/>.png, if a screenshot directory is set, and the layout of
    /// what is on it as <paramref name="name"/>.layout.json (ui_geometry.py). <paramref name="form"/> declares a picture
    /// of a dialog, a form that a button sends: the dialog is what is measured.
    /// </summary>
    public string? Screenshot(string name, bool form = false, bool settings = false)
    {
        var directory = Environment.GetEnvironmentVariable(ScreenshotsVariable);
        if (string.IsNullOrEmpty(directory))
        {
            return null;
        }
        Directory.CreateDirectory(directory);
        var target = settings ? SettingsWindow() ?? throw new InvalidOperationException($"{name}: the settings window is not open") : Window;
        var handle = new IntPtr(target.Current.NativeWindowHandle);
        // The picture is a copy of the screen, so whatever lies over the window is in it: on the runner it was the
        // host's console. The window is held on top while it is photographed, and checked to be what is on the screen.
        SetWindowPos(handle, HwndTopmost, 0, 0, 0, 0, NoMove | NoSize | ShowWindowFlag);
        try
        {
            ForceForeground(handle);
            // Page transitions and the backdrop settle within a few hundred milliseconds.
            Thread.Sleep(800);
            // The visible frame of the window, not its UIA bounds: those include the invisible resize border, which shows the
            // desktop. The dump takes its origin from the same rectangle (left, top, width, height of the request).
            var bounds = VisibleFrame(handle) ?? target.Current.BoundingRectangle;
            var path = Path.Combine(directory, name + ".png");
            // The picture and the layout are of the same moment, and the layout must be what the picture shows: a
            // screen copy can be of a frame the compositor has not yet replaced (a dialog that is open in the visual
            // tree but not yet on the screen), and identical copies in a row do not tell that. A picture that does
            // not show a text of its layout is taken again, within the patience.
            var deadline = DateTime.UtcNow + Patience;
            while (true)
            {
                WaitUncovered(handle, process.Id, bounds, name);
                using var bitmap = SettledCapture(handle, bounds);
                bitmap.Save(path, ImageFormat.Png);
                WriteLayout(handle, path, bounds, bitmap.Size, form);
                var missing = TextWithoutInk(bitmap, Path.ChangeExtension(path, null) + ".layout.json");
                if (missing is null)
                {
                    return path;
                }
                if (DateTime.UtcNow > deadline)
                {
                    throw new InvalidOperationException(
                        $"{name}: the picture does not show the layout it was taken with after {Patience.TotalSeconds:0} s: {missing}");
                }
                ForceForeground(handle);
                Thread.Sleep(500);
            }
        }
        finally
        {
            SetWindowPos(handle, HwndNoTopmost, 0, 0, 0, 0, NoMove | NoSize | NoActivate);
        }
    }

    /// <summary>
    /// The first text of the layout whose frame has no ink on the picture (one colour only), described; null if every
    /// text that is measured is drawn. The frames are in the picture's pixels. Only a text that is one whole line (a
    /// frame as high as its font, one line) is looked at: a text that the layout clips or wraps into a column too narrow
    /// for it (a header of a collapsed column, a caption cut at its box) is in the layout and draws nothing there, which
    /// is not a picture older than the layout. A text that is drawn has a colour that stands out from what is behind it,
    /// so a whole line whose frame is of one colour is a picture older than the layout.
    /// </summary>
    private static string? TextWithoutInk(Bitmap picture, string layout)
    {
        using var document = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(layout));
        foreach (var node in document.RootElement.GetProperty("nodes").EnumerateArray())
        {
            if (node.GetProperty("role").GetString() != "text")
            {
                continue;
            }
            var frame = node.GetProperty("frame").EnumerateArray().Select(value => value.GetDouble()).ToArray();
            if (node.GetProperty("lines").GetInt32() != 1 || frame[3] < node.GetProperty("fontPx").GetDouble())
            {
                continue;
            }
            var left = Math.Max(0, (int)Math.Floor(frame[0]));
            var top = Math.Max(0, (int)Math.Floor(frame[1]));
            var right = Math.Min(picture.Width, (int)Math.Ceiling(frame[0] + frame[2]));
            var bottom = Math.Min(picture.Height, (int)Math.Ceiling(frame[1] + frame[3]));
            if (right <= left || bottom <= top)
            {
                continue;
            }
            var counts = new Dictionary<int, int>();
            for (var y = top; y < bottom; y++)
            {
                for (var x = left; x < right; x++)
                {
                    var rgb = picture.GetPixel(x, y).ToArgb() & 0xFFFFFF;
                    counts[rgb] = counts.GetValueOrDefault(rgb) + 1;
                }
            }
            var background = Color.FromArgb(counts.MaxBy(pair => pair.Value).Key | unchecked((int)0xFF000000));
            var ink = counts.Keys.Any(rgb =>
            {
                var pixel = Color.FromArgb(rgb | unchecked((int)0xFF000000));
                return Math.Max(Math.Abs(pixel.R - background.R), Math.Max(Math.Abs(pixel.G - background.G), Math.Abs(pixel.B - background.B))) >= 40;
            });
            if (!ink)
            {
                var label = node.TryGetProperty("label", out var text) ? text.GetString() : "";
                return $"text '{label}' at ({left},{top})-({right},{bottom}) has no ink";
            }
        }
        return null;
    }

    /// <summary>
    /// A picture of the screen area that is identical to the one before it, so that the layout asked for right after
    /// it is the layout of the same frame. Whatever still moves after the patience is photographed as it is.
    /// </summary>
    private static Bitmap SettledCapture(IntPtr handle, System.Windows.Rect bounds)
    {
        var deadline = DateTime.UtcNow + TimeSpan.FromSeconds(5);
        var previous = Present(handle, bounds);
        while (true)
        {
            Thread.Sleep(150);
            var next = Present(handle, bounds);
            if (Same(previous, next) || DateTime.UtcNow > deadline)
            {
                previous.Dispose();
                return next;
            }
            previous.Dispose();
            previous = next;
        }
    }

    /// <summary>
    /// A copy of the screen area after the window was asked to repaint and the compositor has composed a frame since: a
    /// copy of a frame that the compositor had not yet replaced (a dialog open in the visual tree but not yet on the
    /// screen) is of an older moment than the layout that is asked for right after it.
    /// </summary>
    private static Bitmap Present(IntPtr handle, System.Windows.Rect bounds)
    {
        RedrawWindow(handle, IntPtr.Zero, IntPtr.Zero, RedrawInvalidate | RedrawAllChildren | RedrawUpdateNow | RedrawFrame);
        DwmFlush();
        DwmFlush();
        return Capture(bounds);
    }

    private static Bitmap Capture(System.Windows.Rect bounds)
    {
        var bitmap = new Bitmap((int)bounds.Width, (int)bounds.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen((int)bounds.Left, (int)bounds.Top, 0, 0, bitmap.Size);
        return bitmap;
    }

    private static bool Same(Bitmap a, Bitmap b)
    {
        var rectangle = new Rectangle(Point.Empty, a.Size);
        var left = a.LockBits(rectangle, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        var right = b.LockBits(rectangle, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            var length = Math.Abs(left.Stride) * left.Height;
            var one = new byte[length];
            var two = new byte[length];
            Marshal.Copy(left.Scan0, one, 0, length);
            Marshal.Copy(right.Scan0, two, 0, length);
            return one.AsSpan().SequenceEqual(two);
        }
        finally
        {
            a.UnlockBits(left);
            b.UnlockBits(right);
        }
    }

    /// <summary>Waits until the screen shows this window, and nothing else, at points across it; says what covers it if not.</summary>
    private static void WaitUncovered(IntPtr handle, int processId, System.Windows.Rect bounds, string name)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (true)
        {
            var cover = Covering(processId, bounds);
            if (cover is null)
            {
                return;
            }
            if (DateTime.UtcNow > deadline)
            {
                throw new InvalidOperationException(
                    $"{name}: the window is covered at {cover}; window rect {bounds}, foreground {Describe(GetForegroundWindow())}, dpi {GetDpiForWindow(handle)}");
            }
            ForceForeground(handle);
            Thread.Sleep(200);
        }
    }

    /// <summary>The first probe point where a window of another process is on top, described; null if none. The app's own popups count as the app.</summary>
    private static string? Covering(int processId, System.Windows.Rect bounds)
    {
        foreach (var fx in new[] { 0.1, 0.5, 0.9 })
        {
            foreach (var fy in new[] { 0.1, 0.5, 0.9 })
            {
                var x = (int)(bounds.Left + bounds.Width * fx);
                var y = (int)(bounds.Top + bounds.Height * fy);
                var top = GetAncestor(WindowFromPoint(new NativePoint { X = x, Y = y }), RootAncestor);
                GetWindowThreadProcessId(top, out var owner);
                if (owner != (uint)processId)
                {
                    return $"({x},{y}) by {Describe(top)}";
                }
            }
        }
        return null;
    }

    private static string Describe(IntPtr window)
    {
        var text = new System.Text.StringBuilder(256);
        var kind = new System.Text.StringBuilder(256);
        GetWindowText(window, text, text.Capacity);
        GetClassName(window, kind, kind.Capacity);
        return $"0x{window.ToInt64():X} class '{kind}' title '{text}'";
    }

    /// <summary>
    /// SetForegroundWindow alone is refused to a process that is not in the foreground, which a test run from a
    /// service-hosted console is not; attaching to the input of the foreground window's thread makes it allowed.
    /// </summary>
    private static void ForceForeground(IntPtr handle)
    {
        if (IsIconic(handle))
        {
            ShowWindowCommand(handle, Restore);
        }
        var foreground = GetForegroundWindow();
        var other = GetWindowThreadProcessId(foreground, out _);
        var own = GetCurrentThreadId();
        var attached = other != 0 && other != own && AttachThreadInput(own, other, true);
        try
        {
            BringWindowToTop(handle);
            SetForegroundWindow(handle);
        }
        finally
        {
            if (attached)
            {
                AttachThreadInput(own, other, false);
            }
        }
    }

    private static System.Windows.Rect? VisibleFrame(IntPtr window)
    {
        if (DwmGetWindowAttribute(window, ExtendedFrameBounds, out var frame, Marshal.SizeOf<NativeRect>()) != 0)
        {
            return null;
        }
        return new System.Windows.Rect(frame.Left, frame.Top, frame.Right - frame.Left, frame.Bottom - frame.Top);
    }

    private static void WriteLayout(IntPtr window, string picture, System.Windows.Rect bounds, Size size, bool form)
    {
        var request = string.Join('|', (int)bounds.Left, (int)bounds.Top, size.Width, size.Height, form ? 1 : 0, picture);
        var text = Marshal.StringToHGlobalUni(request);
        try
        {
            var copy = new CopyData { Tag = new IntPtr(LayoutTag), Size = request.Length * 2, Data = text };
            if (SendMessageTimeout(window, CopyDataMessage, IntPtr.Zero, ref copy, AbortIfHung, 30000, out var answer) == IntPtr.Zero)
            {
                throw new InvalidOperationException($"the window did not answer the layout request for {picture}");
            }
            if (answer == IntPtr.Zero)
            {
                var reason = Path.ChangeExtension(picture, null) + ".layout.json.error";
                throw new InvalidOperationException(
                    $"the window could not write the layout of {picture}: " + (File.Exists(reason) ? File.ReadAllText(reason) : "no reason was left"));
            }
        }
        finally
        {
            Marshal.FreeHGlobal(text);
        }
    }

    /// <summary>Types into a text box the way assistive technology does.</summary>
    public void SetText(string automationId, string text)
    {
        var box = Find(automationId);
        if (!box.TryGetCurrentPattern(ValuePattern.Pattern, out var value))
        {
            throw new InvalidOperationException($"'{automationId}' takes no text");
        }
        ((ValuePattern)value).SetValue(text);
    }

    /// <summary>Waits for the app to exit by itself and gives its exit code.</summary>
    public int WaitForExit(TimeSpan patience)
    {
        if (!process.WaitForExit((int)patience.TotalMilliseconds))
        {
            throw new TimeoutException($"the app was still running after {patience.TotalSeconds:0} s");
        }
        return process.ExitCode;
    }

    /// <summary>Whether the app's process has ended.</summary>
    public bool HasExited
    {
        get
        {
            process.Refresh();
            return process.HasExited;
        }
    }

    /// <summary>Asks the main window to close, as the user does with its close button.</summary>
    public void CloseWindow() => process.CloseMainWindow();

    /// <summary>The directory for screenshots and other things worth keeping from a run, or null.</summary>
    public static string? KeepDirectory()
    {
        var directory = Environment.GetEnvironmentVariable(ScreenshotsVariable);
        if (string.IsNullOrEmpty(directory))
        {
            return null;
        }
        Directory.CreateDirectory(directory);
        return directory;
    }

    public void Dispose() => Stop(process);

    private static void Stop(Process process)
    {
        try
        {
            if (!process.HasExited)
            {
                process.CloseMainWindow();
                if (!process.WaitForExit(5000))
                {
                    process.Kill(entireProcessTree: true);
                    process.WaitForExit(5000);
                }
            }
        }
        catch (InvalidOperationException)
        {
            // Already gone.
        }
        finally
        {
            process.Dispose();
        }
    }

    private static void Wait(Func<bool> done, string failure) => Wait(done, () => failure);

    private static void Wait(Func<bool> done, Func<string> failure)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (!done())
        {
            if (DateTime.UtcNow > deadline)
            {
                throw new TimeoutException(failure());
            }
            Thread.Sleep(50);
        }
    }

    /// <summary>The app's executable: named by ANIXOPS_NET_APP_EXE, or the one this solution built.</summary>
    public static string Executable()
    {
        var named = Environment.GetEnvironmentVariable(ExecutableVariable);
        if (!string.IsNullOrEmpty(named))
        {
            return named;
        }
        // tests/AnixOps.Net.App.UiTests/bin/<configuration>/<framework>/ is four levels below apps/windows-native.
        var root = new DirectoryInfo(AppContext.BaseDirectory);
        while (root is not null && !File.Exists(Path.Combine(root.FullName, "AnixOps.Net.slnx")))
        {
            root = root.Parent;
        }
        if (root is null)
        {
            throw new FileNotFoundException($"set {ExecutableVariable}: the solution directory was not found above {AppContext.BaseDirectory}");
        }
        var output = Path.Combine(root.FullName, "src", "AnixOps.Net.App", "bin");
        var separator = Path.DirectorySeparatorChar;
        var built = Directory.Exists(output)
            ? Directory.EnumerateFiles(output, ExecutableName, SearchOption.AllDirectories)
                .Where(path => path.Contains($"{separator}{Configuration}{separator}", StringComparison.OrdinalIgnoreCase))
                .OrderByDescending(File.GetLastWriteTimeUtc)
                .FirstOrDefault()
            : null;
        return built ?? throw new FileNotFoundException($"set {ExecutableVariable}: no {Configuration} build of {ExecutableName} under {output}");
    }

    private static readonly IntPtr HwndTopmost = new(-1);
    private static readonly IntPtr HwndNoTopmost = new(-2);
    private const uint NoSize = 0x0001;
    private const uint NoMove = 0x0002;
    private const uint NoActivate = 0x0010;
    private const uint ShowWindowFlag = 0x0040;
    private const int Restore = 9;
    private const uint RootAncestor = 2;

    [StructLayout(LayoutKind.Sequential)]
    private struct NativePoint
    {
        public int X;
        public int Y;
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetForegroundWindow(IntPtr window);

    /// <summary>Waits until the condition holds, within the usual patience.</summary>
    public void WaitUntil(Func<bool> done, string failure) => Wait(done, failure);

    /// <summary>
    /// Clicks the element with the real mouse: the cursor is put on the middle of its bounds and a left button press and
    /// release are sent as input, so the click goes through hit testing and the pointer events of the window like a
    /// user's. No UI Automation pattern is used: those reach a control without its pointer input, which is how a
    /// template that lost the parts WinUI needs for the mouse (the ToggleSwitch's thumb) passed every test.
    /// </summary>
    public void ClickWithMouse(string automationId)
    {
        var element = Find(automationId);
        // The window the element is in (the settings window lies over the main one): brought to the front, so the click
        // lands on it and not on a window under the same point.
        var owner = Owner(element) ?? Window;
        ForceForeground(new IntPtr(owner.Current.NativeWindowHandle));
        Thread.Sleep(150);
        // An element scrolled out of its viewport is brought into view first, as a person would scroll to it.
        if (element.Current.IsOffscreen && element.TryGetCurrentPattern(ScrollItemPattern.Pattern, out var scroll))
        {
            ((ScrollItemPattern)scroll).ScrollIntoView();
            Thread.Sleep(250);
        }
        Wait(() => !element.Current.BoundingRectangle.IsEmpty && !element.Current.IsOffscreen, $"'{automationId}' has no bounds on screen");
        var bounds = element.Current.BoundingRectangle;
        var x = (int)Math.Round(bounds.X + bounds.Width / 2);
        var y = (int)Math.Round(bounds.Y + bounds.Height / 2);
        SetCursorPos(x, y);
        Thread.Sleep(100);
        var inputs = new[] { MouseInput(0x0002), MouseInput(0x0004) };
        SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>());
        Thread.Sleep(250);
    }

    // The top-level window an element belongs to: its last ancestor below the desktop.
    private static AutomationElement? Owner(AutomationElement element)
    {
        var walker = TreeWalker.ControlViewWalker;
        var root = AutomationElement.RootElement;
        AutomationElement? current = element;
        while (current is not null)
        {
            var parent = walker.GetParent(current);
            if (parent is null || Automation.Compare(parent, root))
            {
                return current;
            }
            current = parent;
        }
        return null;
    }

    private static Input MouseInput(uint flags) => new() { Type = 0, Mouse = new MouseInputData { Flags = flags } };

    [StructLayout(LayoutKind.Sequential)]
    private struct MouseInputData
    {
        public int X;
        public int Y;
        public uint Data;
        public uint Flags;
        public uint Time;
        public UIntPtr Extra;
    }

    // INPUT is a union of mouse, keyboard and hardware input; the mouse one is the largest, so it sets the size.
    [StructLayout(LayoutKind.Sequential)]
    private struct Input
    {
        public uint Type;
        public MouseInputData Mouse;
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetCursorPos(int x, int y);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern uint SendInput(uint count, Input[] inputs, int size);

    [DllImport("user32.dll")]
    private static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

    /// <summary>Presses and releases Escape in the window, which light-dismisses an open flyout.</summary>
    public void PressEscape()
    {
        ForceForeground(new IntPtr(Window.Current.NativeWindowHandle));
        const byte Escape = 0x1B;
        const uint KeyUp = 0x0002;
        keybd_event(Escape, 0, 0, UIntPtr.Zero);
        keybd_event(Escape, 0, KeyUp, UIntPtr.Zero);
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool BringWindowToTop(IntPtr window);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);

    [DllImport("user32.dll", EntryPoint = "ShowWindow")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ShowWindowCommand(IntPtr window, int command);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool IsIconic(IntPtr window);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);

    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AttachThreadInput(uint attach, uint to, [MarshalAs(UnmanagedType.Bool)] bool on);

    [DllImport("user32.dll")]
    private static extern IntPtr WindowFromPoint(NativePoint point);

    [DllImport("user32.dll")]
    private static extern IntPtr GetAncestor(IntPtr window, uint flags);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, System.Text.StringBuilder text, int count);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr window, System.Text.StringBuilder text, int count);

    // The tag of the request, "ANXL": the same as LayoutHook.Tag in the app.
    private const int LayoutTag = 0x4C584E41;
    private const uint CopyDataMessage = 0x004A;
    private const uint AbortIfHung = 0x0002;

    [StructLayout(LayoutKind.Sequential)]
    private struct CopyData
    {
        public IntPtr Tag;
        public int Size;
        public IntPtr Data;
    }

    private const int ExtendedFrameBounds = 9;

    [StructLayout(LayoutKind.Sequential)]
    private struct NativeRect
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    private const uint RedrawInvalidate = 0x0001;
    private const uint RedrawUpdateNow = 0x0100;
    private const uint RedrawAllChildren = 0x0080;
    private const uint RedrawFrame = 0x0400;

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool RedrawWindow(IntPtr window, IntPtr rectangle, IntPtr region, uint flags);

    [DllImport("dwmapi.dll")]
    private static extern int DwmFlush();

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out NativeRect value, int size);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wParam, ref CopyData lParam, uint flags, uint timeout, out IntPtr result);
}
