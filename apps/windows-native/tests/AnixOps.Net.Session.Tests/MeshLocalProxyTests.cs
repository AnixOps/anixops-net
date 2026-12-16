using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Text.Json;
using AnixOps.Net.Ipc;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.Session.Tests;

/// <summary>
/// 组网 beside the local proxy (1.4 coexistence), through the service: with a network joined, connecting the proxy in its
/// local proxy mode (no TUN) leaves the mesh's adapter, its routes and its own address exactly where they were, the page
/// does not say the mesh is paused and the engine declares <c>mesh_local_proxy</c>, traffic through the proxy's listener
/// still arrives, and disconnecting or switching to TUN mode and back does not drop the mesh.
///
/// A peer to ping, connect to and resolve names of needs a second node, which this project does not run: what is proved
/// here is what the service's own machine shows (the adapter, its routes and addresses, a ping to the mesh address the
/// adapter carries, the proxy's traffic). Like <see cref="MeshOnlyTests"/> it makes an adapter for a few seconds, so it
/// runs only where it is asked for (<see cref="TunModeTests.Variable"/>).
/// </summary>
public sealed class MeshLocalProxyTests
{
    private const string OwnMeshAddress = "10.144.144.5";

    private static bool Set(string variable) => Environment.GetEnvironmentVariable(variable) == "1";

    private static string lastStatus = "(none asked yet)";

    /// <summary>The page's answer (status and capabilities of the same instance), kept for the message of a failure.</summary>
    private static async Task<JsonElement> StatusAsync(CoreLink link)
    {
        var answer = await link.AskAsync("mesh_status_with_capabilities");
        lastStatus = answer.GetRawText();
        return answer;
    }

    private static async Task<bool> EngineAnswersAsync(CoreLink link)
    {
        var answer = await StatusAsync(link);
        return answer.TryGetProperty("status", out var status)
            && status.ValueKind == JsonValueKind.Object
            && status.TryGetProperty("tunnel", out var tunnel)
            && tunnel.ValueKind == JsonValueKind.Object;
    }

    /// <summary>
    /// The adapter's IPv4 interface index, or -1 while there is none: an adapter that is being set up or torn down has no IPv4
    /// binding yet (or any more), and the system then refuses to read its IPv4 properties.
    /// </summary>
    private static int AdapterIndex()
    {
        try
        {
            return MeshOnlyTests.Adapter()?.GetIPProperties().GetIPv4Properties().Index ?? -1;
        }
        catch (NetworkInformationException)
        {
            return -1;
        }
    }

    /// <summary>Waits until the adapter is up with its IPv4 binding and returns its index.</summary>
    private static async Task<int> SettledAdapterIndexAsync(Func<string> serviceState, string when)
    {
        var index = -1;
        await MeshOnlyTests.PollAsync(
            () =>
            {
                index = MeshOnlyTests.Adapter() is { OperationalStatus: OperationalStatus.Up } ? AdapterIndex() : -1;
                return Task.FromResult(index >= 0);
            },
            () => $"the adapter has no IPv4 binding {when}; {serviceState()}",
            TimeSpan.FromSeconds(90));
        return index;
    }

    private static bool ProxyAnswers(int proxyPort)
    {
        try
        {
            using var client = new TcpClient();
            client.Connect(IPAddress.Loopback, proxyPort);
            return true;
        }
        catch (SocketException)
        {
            return false;
        }
    }

    /// <summary>Fetches a page through the local proxy: what arrives has been carried by the proxy, not by the mesh.</summary>
    private static async Task FetchThroughTheProxyAsync(int proxyPort, Func<string, string> failure)
    {
        using var client = new HttpClient(new SocketsHttpHandler
        {
            Proxy = new WebProxy($"http://127.0.0.1:{proxyPort}"),
            UseProxy = true,
        })
        { Timeout = TimeSpan.FromSeconds(15) };
        var deadline = DateTime.UtcNow + TimeSpan.FromSeconds(60);
        while (true)
        {
            string problem;
            try
            {
                using var answer = await client.GetAsync("https://github.com/robots.txt");
                if (answer.IsSuccessStatusCode)
                {
                    return;
                }
                problem = $"github.com answered {(int)answer.StatusCode}";
            }
            catch (Exception error) when (error is HttpRequestException or TaskCanceledException)
            {
                problem = error.Message;
            }
            Assert.True(DateTime.UtcNow < deadline, failure(problem));
            await Task.Delay(500);
        }
    }

    private static async Task<bool> PingsOwnMeshAddressAsync()
    {
        using var ping = new Ping();
        try
        {
            var reply = await ping.SendPingAsync(IPAddress.Parse(OwnMeshAddress), 2000);
            return reply.Status == IPStatus.Success;
        }
        catch (PingException)
        {
            return false;
        }
    }

    /// <summary>What the mesh stands on: the adapter (the same one, up), its subnet route, no default route, the node's own address.</summary>
    private static async Task AssertMeshIsUpAsync(CoreLink link, int index, Func<string> serviceState, string when)
    {
        await MeshOnlyTests.PollAsync(
            async () => await EngineAnswersAsync(link),
            () => $"no engine answers for the mesh {when}; {serviceState()}",
            TimeSpan.FromSeconds(60));
        Assert.True(
            MeshOnlyTests.Adapter() is { OperationalStatus: OperationalStatus.Up },
            $"the adapter is not up {when}; {serviceState()}");
        var now = await SettledAdapterIndexAsync(serviceState, when);
        Assert.True(index == now, $"the adapter changed {when} (index {index}, now {now})");
        IReadOnlyList<string> routes = Array.Empty<string>();
        await MeshOnlyTests.PollAsync(
            async () =>
            {
                routes = await MeshOnlyTests.AdapterRoutesAsync();
                return routes.Contains(MeshOnlyTests.Subnet);
            },
            () => $"{MeshOnlyTests.Subnet} is not routed to the adapter {when}; its routes: [{string.Join(", ", routes)}]; {serviceState()}",
            TimeSpan.FromSeconds(30));
        Assert.DoesNotContain("0.0.0.0/0", routes);
        Assert.DoesNotContain("0.0.0.0/1", routes);
        Assert.DoesNotContain("128.0.0.0/1", routes);
        await MeshOnlyTests.PollAsync(
            () => Task.FromResult(MeshOnlyTests.AdapterAddresses().Contains(OwnMeshAddress)),
            () => $"the adapter does not carry {OwnMeshAddress} {when}; it has [{string.Join(", ", MeshOnlyTests.AdapterAddresses())}]",
            TimeSpan.FromSeconds(30));
        await MeshOnlyTests.PollAsync(
            PingsOwnMeshAddressAsync,
            () => $"a ping to {OwnMeshAddress} gets no answer {when}; {serviceState()}",
            TimeSpan.FromSeconds(30));
    }

    private static async Task BesideTheProxyAsync(string pipeName, int proxyPort, Func<string> serviceState)
    {
        using var proxyKey = new ScratchKey();
        using var runKey = new ScratchKey();
        var proxy = new RegistryProxyStore(proxyKey.Path, announce: false);
        var handler = new SessionHandler(proxy, new RegistryLoginEntry(@"C:\Program Files\AnixOps\Net\AnixOpsNet.exe", runKey.Path));

        Assert.Null(MeshOnlyTests.Adapter());
        var before = MeshOnlyTests.SourceAddress();
        Assert.NotNull(before);

        await using var link = new CoreLink("0.3.0", handler, pipeName, TimeSpan.FromMilliseconds(100));
        link.Start();
        await Until.TrueAsync(() => link.Status.State == LinkState.Connected, () => $"the link is {link.Status}; {serviceState()}");

        await ServiceTests.AskOnceAdmittedAsync(link, "import_subscription", JsonSerializer.Serialize(new { location = ServiceTests.Node }));
        // Everything the proxy carries goes out directly: the test node answers nobody.
        await link.AskAsync("set_routing_mode", ServiceTests.Json("""{ "mode": "direct" }"""), TimeSpan.FromSeconds(60));
        var connected = false;
        var failed = true;
        try
        {
            await link.AskAsync("save_mesh_network", MeshOnlyTests.Config(), TimeSpan.FromSeconds(120));
            await MeshOnlyTests.PollAsync(
                () => Task.FromResult(MeshOnlyTests.Adapter() is { OperationalStatus: OperationalStatus.Up }),
                () => $"the adapter is {MeshOnlyTests.Adapter()?.OperationalStatus.ToString() ?? "not there"}; {serviceState()}",
                TimeSpan.FromSeconds(60));
            var index = await SettledAdapterIndexAsync(serviceState, "with the proxy off");
            await AssertMeshIsUpAsync(link, index, serviceState, "with the proxy off");

            // The local proxy connects (no TUN): the mesh stays on the same adapter, with the same routes and address.
            await link.AskAsync("connect", patience: TimeSpan.FromSeconds(120));
            connected = true;
            await MeshOnlyTests.PollAsync(
                () => Task.FromResult(ProxyAnswers(proxyPort)),
                () => $"the local proxy's listener does not answer; {serviceState()}",
                TimeSpan.FromSeconds(30));
            await AssertMeshIsUpAsync(link, index, serviceState, "beside the local proxy");

            // The page does not say the mesh is paused, and the engine declares what lets the clients show it as running.
            var answer = await StatusAsync(link);
            var failure = answer.GetProperty("status").GetProperty("network").TryGetProperty("failure", out var found)
                && found.ValueKind == JsonValueKind.Object
                && found.TryGetProperty("code", out var code)
                    ? code.GetString()
                    : null;
            Assert.NotEqual("paused_local_proxy", failure);
            Assert.True(
                answer.TryGetProperty("capabilities", out var capabilities)
                    && capabilities.TryGetProperty("capabilities", out var inner)
                    && inner.TryGetProperty("mesh_features", out var features)
                    && features.EnumerateArray().Any(feature => feature.GetString() == "mesh_local_proxy"),
                $"the capability mesh_local_proxy is not declared: {answer.GetRawText()}");

            // The proxy's traffic is not touched: a page fetched through its listener arrives.
            await FetchThroughTheProxyAsync(proxyPort, problem => $"nothing arrives through the local proxy beside the mesh: {problem}; {serviceState()}");

            // Switching the proxy to TUN mode and back while connected does not drop the mesh (the proxy's engine carries
            // it in TUN mode, on the same adapter's name).
            await link.AskAsync("set_tun_mode", ServiceTests.Json("""{ "enabled": true }"""), patience: TimeSpan.FromSeconds(120));
            await MeshOnlyTests.PollAsync(
                async () => await EngineAnswersAsync(link),
                () => $"no engine answers for the mesh after switching to TUN mode; {serviceState()}",
                TimeSpan.FromSeconds(90));
            await link.AskAsync("set_tun_mode", ServiceTests.Json("""{ "enabled": false }"""), patience: TimeSpan.FromSeconds(120));
            await MeshOnlyTests.PollAsync(
                () => Task.FromResult(ProxyAnswers(proxyPort)),
                () => $"the local proxy's listener does not answer after switching back from TUN mode; {serviceState()}",
                TimeSpan.FromSeconds(60));
            index = await SettledAdapterIndexAsync(serviceState, "after switching back from TUN mode");
            await AssertMeshIsUpAsync(link, index, serviceState, "after switching back from TUN mode");

            // The proxy disconnects: the mesh stays where it was.
            await link.AskAsync("disconnect", patience: TimeSpan.FromSeconds(60));
            connected = false;
            await MeshOnlyTests.PollAsync(
                () => Task.FromResult(!ProxyAnswers(proxyPort)),
                () => "the local proxy still answers after disconnecting",
                TimeSpan.FromSeconds(30));
            await AssertMeshIsUpAsync(link, index, serviceState, "after the proxy disconnected");
            Assert.Equal(before, MeshOnlyTests.SourceAddress());
            failed = false;
        }
        finally
        {
            // Cleanup never hides what failed: a second failure here is only noted.
            try
            {
                if (connected)
                {
                    await link.AskAsync("disconnect", patience: TimeSpan.FromSeconds(60));
                }
                await link.AskAsync("set_mesh_joined", ServiceTests.Json($$"""{ "network": "{{MeshOnlyTests.Network}}", "joined": false }"""), TimeSpan.FromSeconds(60));
            }
            catch (Exception error) when (failed)
            {
                Console.Error.WriteLine($"cleaning up failed after the test failed: {error.Message}");
            }
        }

        // Left: the adapter goes, and the machine's route is the one it was.
        await MeshOnlyTests.PollAsync(
            () => Task.FromResult(MeshOnlyTests.Adapter() is null),
            () => "the adapter is still there after leaving the network",
            TimeSpan.FromSeconds(30));
        Assert.Equal(before, MeshOnlyTests.SourceAddress());
        await link.AskAsync("remove_mesh_network", ServiceTests.Json($$"""{ "network": "{{MeshOnlyTests.Network}}" }"""));
    }

    [Fact]
    public async Task TheMeshStaysUpBesideTheLocalProxy()
    {
        if (!Set(TunModeTests.Variable) || Set(TunModeTests.InstalledVariable))
        {
            return;
        }
        var executable = ServiceProcess.Executable() ?? throw new InvalidOperationException($"{ServiceProcess.ExecutableVariable} is not set");
        var library = Path.Combine(Path.GetDirectoryName(executable)!, "wintun.dll");
        Assert.True(File.Exists(library), $"{library} is not there");

        using var service = ServiceProcess.Start();
        try
        {
            await BesideTheProxyAsync(
                service.PipeName,
                ServiceProcess.ListenPort(service.Directory),
                () => service.HasExited(out var code) ? $"the service exited with code {code}" : "the service runs");
        }
        catch (Exception error)
        {
            throw new Xunit.Sdk.XunitException(
                $"{error.Message}\n--- last mesh_status answer:\n{lastStatus}\n--- the service's app.log (last lines):\n{MeshOnlyTests.ReadLog(service.Directory)}",
                error);
        }
    }
}
