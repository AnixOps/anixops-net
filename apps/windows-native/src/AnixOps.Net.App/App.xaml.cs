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
        InitializeComponent();
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var launch = Launch.Parse(Environment.GetCommandLineArgs().Skip(1));
        var program = Environment.ProcessPath ?? System.IO.Path.Combine(AppContext.BaseDirectory, "AnixOpsNet.exe");
        UrlScheme.EnsureRegistered(program);
        // How the app is used and what the first start settled; an earlier user of this account keeps the proxy.
        var appPrefs = AppPrefs.Load(AppPrefs.DefaultPath())
            .SettleExisting(UiPrefs.DefaultPath() is { } saved && System.IO.File.Exists(saved));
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
        var pipe = launch.Pipe ?? Channel.DefaultPipeName;
        var core = new CoreLink(version, session, pipe);
        // A program the system started for a link, with a window already open on the same core: the link goes to that window
        // through the core, and this program ends.
        var owner = new Mutex(true, @"Local\AnixOpsNet.Window." + pipe.Replace('\\', '_'), out var first);
        if (!first && launch.LinkList.Count > 0)
        {
            _ = HandOverAsync(core, launch.LinkList, owner);
            return;
        }
        window = new MainWindow(launch, strings, core, prefs, appPrefs);
        window.Closed += (_, _) =>
        {
            if (first)
            {
                owner.ReleaseMutex();
            }
        };
        window.Closed += async (_, _) => await core.DisposeAsync();
        // An AI tool's action waits for the user's answer in a dialog of the main window.
        var shown = window;
        session.Confirmer = new ActionConfirmer(strings, () => shown.Content?.XamlRoot, shown.DispatcherQueue, () => shown.Activate());
        window.Activate();
        core.Start();
    }

    // Gives the links to the core, which keeps them for the window that is open, and ends the program. Waits for the core a
    // little while: a program started by the system is not one the user waits for.
    private async Task HandOverAsync(CoreLink core, IReadOnlyList<string> links, Mutex owner)
    {
        try
        {
            core.Start();
            var until = DateTime.UtcNow + TimeSpan.FromSeconds(20);
            while (core.Status.State != LinkState.Connected && DateTime.UtcNow < until)
            {
                await Task.Delay(100);
            }
            if (core.Status.State == LinkState.Connected)
            {
                await core.AskAsync(AppLinks.Receive, AppLinks.ReceiveArgs(links), TimeSpan.FromSeconds(10));
            }
        }
        catch (Exception error) when (error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // The window that is open cannot be told; there is nothing more this program can do for the link.
        }
        finally
        {
            await core.DisposeAsync();
            owner.Dispose();
            Exit();
        }
    }
}
