using System.Globalization;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Session;
using Microsoft.UI.Xaml;

namespace AnixOps.Net.App;

/// <summary>The application: one main window.</summary>
public partial class App : Application
{
    private MainWindow? window;

    public App()
    {
        AppTrace.Hook();
        AppTrace.Write("app constructor");
        InitializeComponent();
        AppTrace.Write("app resources loaded");
        // A test run that keeps its screenshots keeps what an unhandled exception said, too (a window that closes by
        // itself leaves no other trace).
        UnhandledException += (_, error) => AppTrace.Write($"xaml unhandled: {error.Message} {error.Exception}");
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        AppTrace.Write("launched");
        var launch = Launch.Parse(Environment.GetCommandLineArgs().Skip(1));
        // What the user chose in the settings; the command line wins over it.
        var prefs = UiPrefs.Load(UiPrefs.DefaultPath());
        var strings = Strings.For(launch.Language ?? prefs.Language ?? Strings.Preferred(CultureInfo.CurrentUICulture.Name));
        // What the core asks of this user's session is answered here: the window runs as the user, without
        // administrator rights, and the core runs as a system service.
        var session = new SessionHandler(
            new RegistryProxyStore(),
            new RegistryLoginEntry(Environment.ProcessPath ?? System.IO.Path.Combine(AppContext.BaseDirectory, "AnixOpsNet.exe")),
            new UserRootStore());
        var version = typeof(App).Assembly.GetName().Version?.ToString(3) ?? "0.0.0";
        var core = new CoreLink(version, session, launch.Pipe ?? Channel.DefaultPipeName);
        AppTrace.Write("making the main window");
        window = new MainWindow(launch, strings, core, prefs);
        AppTrace.Write("main window made");
        window.Closed += async (_, _) => await core.DisposeAsync();
        window.Activate();
        AppTrace.Write("main window active");
        core.Start();
    }
}
