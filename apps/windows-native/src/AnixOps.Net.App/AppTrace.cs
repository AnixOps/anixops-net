namespace AnixOps.Net.App;

/// <summary>
/// What a test run that keeps its screenshots also keeps of the app's own start and of what ended it: a window that is gone
/// before a test could ask it anything leaves no other trace. Written only when <c>ANIXOPS_NET_SCREENSHOTS</c> names a folder.
/// </summary>
internal static class AppTrace
{
    private static readonly object Gate = new();

    public static void Write(string line)
    {
        try
        {
            var folder = Environment.GetEnvironmentVariable("ANIXOPS_NET_SCREENSHOTS");
            if (string.IsNullOrEmpty(folder))
            {
                return;
            }
            lock (Gate)
            {
                Directory.CreateDirectory(folder);
                File.AppendAllText(
                    Path.Combine(folder, "app-trace.txt"),
                    $"{DateTime.UtcNow:HH:mm:ss.fff} pid {Environment.ProcessId} {line}{Environment.NewLine}");
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // A trace that cannot be written is not worth a failure.
        }
    }

    /// <summary>Records the exceptions that end the process or that nothing observed.</summary>
    public static void Hook()
    {
        AppDomain.CurrentDomain.UnhandledException += (_, error) => Write($"unhandled: {error.ExceptionObject}");
        TaskScheduler.UnobservedTaskException += (_, error) => Write($"unobserved: {error.Exception}");
        // An exception that something caught and turned into a failure of the process (the system's report names only the code).
        var seen = 0;
        AppDomain.CurrentDomain.FirstChanceException += (_, error) =>
        {
            if (Interlocked.Increment(ref seen) <= 60)
            {
                Write($"first chance: {error.Exception}");
            }
        };
    }
}
