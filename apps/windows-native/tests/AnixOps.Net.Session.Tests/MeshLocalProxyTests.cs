using System.Diagnostics;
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

    /// <summary>A member's address inside the mesh's subnet that is not this node's: nobody answers it.</summary>
    private const string MemberAddress = "10.144.144.9";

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

    /// <summary>The IPv4 unicast packets the system has sent into the mesh adapter so far.</summary>
    private static long AdapterPacketsSent()
        => MeshOnlyTests.Adapter()?.GetIPv4Statistics().UnicastPacketsSent ?? throw new InvalidOperationException("the mesh adapter is gone");

    /// <summary>
    /// Holds a SOCKS5 CONNECT to <see cref="MemberAddress"/> through the proxy's listener open for <paramref name="window"/>
    /// and answers the local addresses the system gave the connections the proxy's engine opened towards the member.
    /// Nobody answers the member, so the CONNECT never completes; the connection stays half-open in the TCP table while
    /// the engine retries, and its local address says which interface the system routed it out of: the mesh adapter's
    /// address when it follows the routing table, the physical card's when a process-wide socket binding (which the mesh
    /// engine must not install beside the proxy) pins it. The adapter's packet counter is not used for this: the
    /// adapter's own background traffic (name queries to the engine's resolver) is as large as the retried SYNs.
    /// A loopback target would never reach that binding.
    /// </summary>
    private static async Task<IReadOnlyList<string>> LocalAddressesOfConnectionsToTheMemberAsync(int proxyPort, TimeSpan window)
    {
        using var client = new TcpClient();
        await client.ConnectAsync(IPAddress.Loopback, proxyPort);
        var stream = client.GetStream();
        await stream.WriteAsync(new byte[] { 5, 1, 0 });
        var greeting = new byte[2];
        await stream.ReadExactlyAsync(greeting);
        Assert.Equal(new byte[] { 5, 0 }, greeting);
        var request = new byte[] { 5, 1, 0, 1 }.Concat(IPAddress.Parse(MemberAddress).GetAddressBytes()).Concat(new byte[] { 0, 80 }).ToArray();
        await stream.WriteAsync(request);
        var member = IPAddress.Parse(MemberAddress);
        var seen = new SortedSet<string>(StringComparer.Ordinal);
        var deadline = DateTime.UtcNow + window;
        while (DateTime.UtcNow < deadline)
        {
            foreach (var connection in IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpConnections())
            {
                if (connection.RemoteEndPoint.Address.Equals(member) && connection.RemoteEndPoint.Port == 80)
                {
                    seen.Add(connection.LocalEndPoint.Address.ToString());
                }
            }
            if (seen.Count > 0 && seen.All(address => address == OwnMeshAddress))
            {
                // Seen out of the mesh adapter; the rest of the window would only repeat it.
                break;
            }
            await Task.Delay(100);
        }
        return seen.ToList();
    }

    /// <summary>
    /// 1.4 coexistence, socket binding: beside the local proxy the mesh engine installs no process-wide socket protector,
    /// so a proxied connection to a mesh member follows the routing table into the mesh adapter instead of being pinned to
    /// the physical card.
    /// </summary>
    private static async Task AssertProxyConnectionsFollowTheRoutingTableAsync(int proxyPort, Func<string> serviceState)
    {
        var sent = AdapterPacketsSent();
        var addresses = await LocalAddressesOfConnectionsToTheMemberAsync(proxyPort, TimeSpan.FromSeconds(20));
        Assert.True(
            addresses.Count > 0,
            $"the proxy opened no connection to {MemberAddress} (port 80) within 20 s of the request; {serviceState()}");
        Assert.True(
            addresses.All(address => address == OwnMeshAddress),
            $"a proxied connection to {MemberAddress}, inside the mesh's subnet, did not follow the routing table into the mesh adapter ({OwnMeshAddress}): its local addresses were [{string.Join(", ", addresses)}]; the adapter sent {AdapterPacketsSent() - sent} packets meanwhile; {serviceState()}");
    }

    /// <summary>The rule group the mesh's inbound firewall rules are in, and the name of the scope block's filters.</summary>
    private const string FirewallGroup = "AnixOps Mesh";
    private const string ScopeBlockName = "AnixOps Net mesh scope block";

    /// <summary>Runs a program and answers its standard output (empty lines dropped); a failing exit code is an error.</summary>
    private static async Task<IReadOnlyList<string>> RunAsync(string program, params string[] arguments)
    {
        var start = new ProcessStartInfo(program)
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        foreach (var argument in arguments)
        {
            start.ArgumentList.Add(argument);
        }
        using var process = Process.Start(start) ?? throw new InvalidOperationException($"{program} did not start");
        var output = process.StandardOutput.ReadToEndAsync();
        var error = process.StandardError.ReadToEndAsync();
        await process.WaitForExitAsync();
        if (process.ExitCode != 0)
        {
            throw new InvalidOperationException($"{program} failed ({process.ExitCode}): {await error}{await output}");
        }
        return (await output).Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
    }

    /// <summary>
    /// The mesh's inbound firewall rules as <c>direction action protocol ports</c>, sorted: an allow rule for each of TCP
    /// and UDP on the node's listen port, and the block of everything else that arrives on the adapter for this program.
    /// </summary>
    private static async Task<IReadOnlyList<string>> FirewallRulesAsync()
    {
        var powershell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        var lines = await RunAsync(
            powershell,
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            $"Get-NetFirewallRule -PolicyStore PersistentStore -Group '{FirewallGroup}' -ErrorAction SilentlyContinue | "
            + "Where-Object { $_.Enabled -eq 'True' } | ForEach-Object { "
            + "$port = Get-NetFirewallPortFilter -PolicyStore PersistentStore -AssociatedNetFirewallRule $_; "
            + "'{0} {1} {2} {3}' -f $_.Direction, $_.Action, $port.Protocol, ($port.LocalPort -join ',') }");
        return lines.Order(StringComparer.Ordinal).ToList();
    }

    /// <summary>Whether the filters of the scope block (the persistent ones that fail a mesh range closed) stand.</summary>
    private static async Task<bool> ScopeBlockStandsAsync()
    {
        var file = Path.Combine(Path.GetTempPath(), $"anixops-wfp-{Guid.NewGuid():N}.xml");
        try
        {
            await RunAsync(Path.Combine(Environment.SystemDirectory, "netsh.exe"), "wfp", "show", "filters", $"file={file}");
            var listing = await File.ReadAllBytesAsync(file);
            return Contains(listing, System.Text.Encoding.UTF8.GetBytes(ScopeBlockName))
                || Contains(listing, System.Text.Encoding.Unicode.GetBytes(ScopeBlockName));
        }
        finally
        {
            File.Delete(file);
        }
    }

    private static bool Contains(byte[] haystack, byte[] needle) => haystack.AsSpan().IndexOf(needle) >= 0;

    /// <summary>The port the saved network listens on (the shared default of a desktop node), as the edit form reads it.</summary>
    private static async Task<string> ListenPortAsync(CoreLink link)
    {
        var form = await link.AskAsync("mesh_network_form", ServiceTests.Json($$"""{ "network": "{{MeshOnlyTests.Network}}" }"""));
        var port = form.TryGetProperty("listen", out var listen) && listen.ValueKind == JsonValueKind.String ? listen.GetString() : null;
        Assert.True(
            !string.IsNullOrEmpty(port) && ushort.TryParse(port, out _),
            $"the node does not listen, so members cannot connect to it directly (listen is not a port): {form.GetRawText()}");
        return port!;
    }

    /// <summary>
    /// What a node that accepts direct connections stands on while an engine carries the mesh (the proxy off, beside the
    /// local proxy, and in TUN mode, where the proxy's engine carries it): the inbound rules allow its listen port over TCP
    /// and UDP and block the rest for this program on the adapter, the scope block is not there although the adapter is
    /// healthy, and the page names no fault of the device. The rules of an engine that took over are put in once the
    /// kernel has removed the earlier engine's, which takes a while, so they are waited for.
    /// </summary>
    private static async Task AssertNodeAcceptsDirectConnectionsAsync(CoreLink link, Func<string> serviceState, string when)
    {
        var port = await ListenPortAsync(link);
        IReadOnlyList<string> rules = Array.Empty<string>();
        await MeshOnlyTests.PollAsync(
            async () =>
            {
                rules = await FirewallRulesAsync();
                return rules.Contains($"Inbound Allow TCP {port}") && rules.Contains($"Inbound Allow UDP {port}") && rules.Contains("Inbound Block Any Any");
            },
            () => $"the firewall rules do not allow TCP and UDP on {port} and block the rest {when}; the rules of the group: [{string.Join("; ", rules)}]; {serviceState()}",
            TimeSpan.FromSeconds(120));
        Assert.False(await ScopeBlockStandsAsync(), $"the scope block stands {when} although the adapter is healthy; {serviceState()}");
        var answer = await StatusAsync(link);
        var network = answer.GetProperty("status").GetProperty("network");
        var failure = network.TryGetProperty("failure", out var found) && found.ValueKind == JsonValueKind.Object
            && found.TryGetProperty("code", out var code)
                ? code.GetString()
                : null;
        Assert.DoesNotContain(
            failure,
            new[] { "paused_local_proxy", "adapter_unavailable", "firewall_failed", "route_failed", "dns_failed", "block_failed", "permission_denied" });
        if (network.TryGetProperty("local_dns", out var issues) && issues.ValueKind == JsonValueKind.Array)
        {
            var codes = issues.EnumerateArray().Select(issue => issue.TryGetProperty("code", out var c) ? c.GetString() : null);
            Assert.DoesNotContain("firewall_failed", codes);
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

    /// <summary>
    /// The TUN phase itself (the proxy's engine carries the mesh on the adapter, which also carries the proxy's own
    /// routes, so a default route there is expected): the system routes the mesh's subnet to the adapter, the node's
    /// own address is on it and answers a ping, and what a node that accepts direct connections stands on is in place.
    /// The proxy's adapter carries the mesh through its capture routes (<c>0.0.0.0/1</c> and <c>128.0.0.0/1</c>, which
    /// nothing excludes), so the subnet has no route of its own there, unlike the mesh alone, whose adapter lists it.
    /// What matters is where a packet for a member goes, so the check asks the routing table for the best route to the
    /// member's address and requires the adapter, not a listed prefix.
    /// </summary>
    private static async Task AssertMeshStandsInTunModeAsync(CoreLink link, Func<string> serviceState)
    {
        var bestInterface = string.Empty;
        IReadOnlyList<string> routes = Array.Empty<string>();
        await MeshOnlyTests.PollAsync(
            async () =>
            {
                bestInterface = await MeshOnlyTests.BestRouteInterfaceAsync(MemberAddress);
                if (string.Equals(bestInterface, MeshOnlyTests.AdapterName, StringComparison.OrdinalIgnoreCase))
                {
                    return true;
                }

                routes = await MeshOnlyTests.AdapterRoutesAsync();
                return false;
            },
            () => $"the best route to {MemberAddress} (inside {MeshOnlyTests.Subnet}) leaves through '{bestInterface}', not the adapter '{MeshOnlyTests.AdapterName}', in TUN mode; the adapter's routes: [{string.Join(", ", routes)}]; {serviceState()}",
            TimeSpan.FromSeconds(90));
        await MeshOnlyTests.PollAsync(
            () => Task.FromResult(MeshOnlyTests.AdapterAddresses().Contains(OwnMeshAddress)),
            () => $"the adapter does not carry {OwnMeshAddress} in TUN mode; it has [{string.Join(", ", MeshOnlyTests.AdapterAddresses())}]",
            TimeSpan.FromSeconds(60));
        await MeshOnlyTests.PollAsync(
            PingsOwnMeshAddressAsync,
            () => $"a ping to {OwnMeshAddress} gets no answer in TUN mode; {serviceState()}",
            TimeSpan.FromSeconds(60));
        await AssertNodeAcceptsDirectConnectionsAsync(link, serviceState, "in TUN mode");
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
            await AssertNodeAcceptsDirectConnectionsAsync(link, serviceState, "beside the local proxy");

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

            // A direct connection of the proxy to a member of the mesh's subnet goes into the mesh adapter.
            await AssertProxyConnectionsFollowTheRoutingTableAsync(proxyPort, serviceState);

            // The proxy's traffic is not touched: a page fetched through its listener arrives.
            await FetchThroughTheProxyAsync(proxyPort, problem => $"nothing arrives through the local proxy beside the mesh: {problem}; {serviceState()}");

            // Switching the proxy to TUN mode and back while connected does not drop the mesh (the proxy's engine carries
            // it in TUN mode, on the same adapter's name).
            await link.AskAsync("set_tun_mode", ServiceTests.Json("""{ "enabled": true }"""), patience: TimeSpan.FromSeconds(120));
            await MeshOnlyTests.PollAsync(
                async () => await EngineAnswersAsync(link),
                () => $"no engine answers for the mesh after switching to TUN mode; {serviceState()}",
                TimeSpan.FromSeconds(90));
            await AssertMeshStandsInTunModeAsync(link, serviceState);
            await link.AskAsync("set_tun_mode", ServiceTests.Json("""{ "enabled": false }"""), patience: TimeSpan.FromSeconds(120));
            await MeshOnlyTests.PollAsync(
                () => Task.FromResult(ProxyAnswers(proxyPort)),
                () => $"the local proxy's listener does not answer after switching back from TUN mode; {serviceState()}",
                TimeSpan.FromSeconds(60));
            index = await SettledAdapterIndexAsync(serviceState, "after switching back from TUN mode");
            await AssertMeshIsUpAsync(link, index, serviceState, "after switching back from TUN mode");
            await AssertNodeAcceptsDirectConnectionsAsync(link, serviceState, "after switching back from TUN mode");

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
