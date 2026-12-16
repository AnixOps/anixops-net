using System.Diagnostics;
using System.Net.NetworkInformation;
using System.Runtime.InteropServices;
using System.Text.Json;
using AnixOps.Net.Ipc;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.Session.Tests;

/// <summary>
/// 组网 next to another overlay (mesh-status.md, 与其他组网软件共存; intranet-mesh §15.4): a second Wintun adapter named
/// "Tailscale" has the address 100.76.1.2/32 and the route 100.64.0.0/10, as Tailscale has them. The client joins one
/// network whose range is free and one whose range lies inside 100.64.0.0/10, and the machine must stay as it was:
///
/// - the adapter for the mesh carries only exact prefixes of its own, the free range among them, never a default route;
/// - the range inside the other overlay's is not put on the adapter, and the service's log names the adapter and the
///   route that hold it;
/// - the other adapter's address and routes, and the machine's default routes, are the same while the networks are
///   joined and after they are left; the other adapter's route is never taken over.
///
/// These make network adapters and change routes for a few seconds, so they run only where they are asked for
/// (<see cref="TunModeTests.Variable"/>), in a CI step of their own.
/// </summary>
public sealed class MeshCoexistTests
{
    private const string MeshAdapter = "AnixOps Net";
    private const string OtherAdapter = "Tailscale";
    private const string OtherAddress = "100.76.1.2";
    private const string OtherRoute = "100.64.0.0/10";
    private const string FreeNetwork = "ci-coexist-free";
    private const string FreeSubnet = "10.144.145.0/24";
    private const string OverlappingNetwork = "ci-coexist-overlap";
    private const string OverlappingSubnet = "100.70.0.0/24";
    // The tunnel's own DNS addresses, routed into the mesh adapter as host routes (mesh-status.md tunnel.dns).
    private const string DnsRoute4 = "198.18.0.2/32";
    private const string DnsRoute6 = "fd00::53/128";

    private static bool Set(string variable) => Environment.GetEnvironmentVariable(variable) == "1";

    private static NetworkInterface? Adapter(string name) =>
        NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(candidate => candidate.Name == name);

    // Legacy networks, as in MeshOnlyTests: a managed one without the member list waits for it and routes nothing.
    private static JsonElement Config(string network, string address) => ServiceTests.Json($$"""
        {
          "config": {
            "config_version": 1,
            "network": { "name": "{{network}}", "secret": "{{network}}-secret", "kind": "legacy" },
            "node": { "role": "access", "address": "{{address}}" },
            "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }]
          }
        }
        """);

    /// <summary>Saves (and so joins) a legacy network and fails with the answer when the client refused it.</summary>
    private static async Task SaveAsync(CoreLink link, string network, string address)
    {
        var answer = await link.AskAsync("save_mesh_network", Config(network, address), TimeSpan.FromSeconds(120));
        var text = answer.GetRawText();
        if (answer.TryGetProperty("ok", out var ok) && ok.ValueKind == JsonValueKind.False)
        {
            throw new Xunit.Sdk.XunitException($"saving {network} ({address}) was refused: {text}\n--- mesh_status:\n{await StatusAsync(link)}");
        }
    }

    /// <summary>The core's <c>mesh_status</c> answer, for the message of a failure.</summary>
    private static async Task<string> StatusAsync(CoreLink link)
    {
        try
        {
            return (await link.AskAsync("mesh_status_with_capabilities")).GetRawText();
        }
        catch (Exception error)
        {
            return $"(could not be read: {error.Message})";
        }
    }

    /// <summary>Runs a PowerShell command and answers its output lines.</summary>
    private static async Task<IReadOnlyList<string>> PowerShellAsync(string command)
    {
        var powershell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        var start = new ProcessStartInfo(powershell)
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        foreach (var argument in new[] { "-NoProfile", "-NonInteractive", "-Command", command })
        {
            start.ArgumentList.Add(argument);
        }
        using var process = Process.Start(start) ?? throw new InvalidOperationException("PowerShell did not start");
        var output = process.StandardOutput.ReadToEndAsync();
        var error = process.StandardError.ReadToEndAsync();
        await process.WaitForExitAsync();
        if (process.ExitCode != 0)
        {
            throw new InvalidOperationException($"PowerShell failed ({process.ExitCode}): {await error}\n{command}");
        }
        return (await output).Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
    }

    /// <summary>The IPv4 routes of an adapter as <c>prefix next-hop metric</c>, sorted: everything that identifies them.</summary>
    private static async Task<IReadOnlyList<string>> RoutesAsync(string alias)
    {
        var lines = await PowerShellAsync(
            $"Get-NetRoute -InterfaceAlias '{alias}' -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object {{ '{{0}} {{1}} {{2}}' -f $_.DestinationPrefix, $_.NextHop, $_.RouteMetric }}");
        return lines.Order(StringComparer.Ordinal).ToList();
    }

    /// <summary>The destination prefixes of an adapter's IPv4 routes.</summary>
    private static async Task<IReadOnlyList<string>> PrefixesAsync(string alias) =>
        (await RoutesAsync(alias)).Select(line => line.Split(' ')[0]).ToList();

    /// <summary>The destination prefixes of an adapter's IPv6 routes.</summary>
    private static async Task<IReadOnlyList<string>> PrefixesV6Async(string alias)
    {
        var lines = await PowerShellAsync(
            $"Get-NetRoute -InterfaceAlias '{alias}' -AddressFamily IPv6 -ErrorAction SilentlyContinue | ForEach-Object {{ $_.DestinationPrefix }}");
        return lines.Order(StringComparer.Ordinal).ToList();
    }

    /// <summary>The machine's IPv4 default routes (any adapter) as <c>adapter next-hop metric</c>, sorted.</summary>
    private static async Task<IReadOnlyList<string>> DefaultRoutesAsync()
    {
        var lines = await PowerShellAsync(
            "Get-NetRoute -DestinationPrefix '0.0.0.0/0' -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object { '{0} {1} {2}' -f $_.InterfaceAlias, $_.NextHop, $_.RouteMetric }");
        return lines.Order(StringComparer.Ordinal).ToList();
    }

    private static async Task<IReadOnlyList<string>> AddressesAsync(string alias)
    {
        var lines = await PowerShellAsync(
            $"Get-NetIPAddress -InterfaceAlias '{alias}' -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object {{ '{{0}}/{{1}}' -f $_.IPAddress, $_.PrefixLength }}");
        return lines.Order(StringComparer.Ordinal).ToList();
    }

    /// <summary>
    /// A second Wintun adapter standing for another overlay: its own name, a session so that it is up, the address
    /// and the route of Tailscale. Closing it removes the adapter, as Wintun does for an adapter it created.
    /// </summary>
    private sealed class OtherOverlay : IDisposable
    {
        private IntPtr adapter;
        private IntPtr session;

        [DllImport("wintun.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr WintunCreateAdapter(string name, string tunnelType, ref Guid requestedGuid);

        [DllImport("wintun.dll", SetLastError = true)]
        private static extern IntPtr WintunStartSession(IntPtr adapter, uint capacity);

        [DllImport("wintun.dll")]
        private static extern void WintunEndSession(IntPtr session);

        [DllImport("wintun.dll")]
        private static extern void WintunCloseAdapter(IntPtr adapter);

        public static async Task<OtherOverlay> CreateAsync(string library)
        {
            // Loaded by path, so that the imports above find it by name.
            NativeLibrary.Load(library);
            var overlay = new OtherOverlay();
            try
            {
                var guid = Guid.NewGuid();
                overlay.adapter = WintunCreateAdapter(OtherAdapter, "Tailscale", ref guid);
                if (overlay.adapter == IntPtr.Zero)
                {
                    throw new InvalidOperationException($"the second adapter could not be created (error {Marshal.GetLastWin32Error()})");
                }
                overlay.session = WintunStartSession(overlay.adapter, 0x20000);
                if (overlay.session == IntPtr.Zero)
                {
                    throw new InvalidOperationException($"the second adapter has no session (error {Marshal.GetLastWin32Error()})");
                }
                await Until.TrueAsync(() => Adapter(OtherAdapter) is { OperationalStatus: OperationalStatus.Up }, () => "the second adapter does not come up");
                // Tailscale's own shape: a host address, and the whole CGNAT range on the adapter (on-link).
                await PowerShellAsync($"New-NetIPAddress -InterfaceAlias '{OtherAdapter}' -IPAddress '{OtherAddress}' -PrefixLength 32 -AddressFamily IPv4 | Out-Null");
                await PowerShellAsync($"New-NetRoute -InterfaceAlias '{OtherAdapter}' -DestinationPrefix '{OtherRoute}' -NextHop '0.0.0.0' -RouteMetric 5 | Out-Null");
                return overlay;
            }
            catch
            {
                overlay.Dispose();
                throw;
            }
        }

        public void Dispose()
        {
            if (session != IntPtr.Zero)
            {
                WintunEndSession(session);
                session = IntPtr.Zero;
            }
            if (adapter != IntPtr.Zero)
            {
                WintunCloseAdapter(adapter);
                adapter = IntPtr.Zero;
            }
        }
    }

    private static async Task RunAsync(string pipeName, string library, Func<string> serviceState, Func<string> serviceLog)
    {
        using var proxyKey = new ScratchKey();
        using var runKey = new ScratchKey();
        var proxy = new RegistryProxyStore(proxyKey.Path, announce: false);
        var handler = new SessionHandler(proxy, new RegistryLoginEntry(@"C:\Program Files\AnixOps\Net\AnixOpsNet.exe", runKey.Path));

        Assert.Null(Adapter(MeshAdapter));
        Assert.Null(Adapter(OtherAdapter));
        var before = MeshOnlyTests.SourceAddress();
        Assert.NotNull(before);

        using var overlay = await OtherOverlay.CreateAsync(library);
        // Windows adds the host route of the overlay's address once the address has passed duplicate address
        // detection; the snapshot waits for it, so that it shows the overlay as it stays.
        await MeshOnlyTests.PollAsync(
            async () => (await RoutesAsync(OtherAdapter)).Any(line => line.StartsWith($"{OtherAddress}/32 ", StringComparison.Ordinal)),
            () => $"the overlay adapter has no host route for {OtherAddress}",
            TimeSpan.FromSeconds(30));
        var otherRoutes = await RoutesAsync(OtherAdapter);
        var otherAddresses = await AddressesAsync(OtherAdapter);
        var defaultRoutes = await DefaultRoutesAsync();
        Assert.Contains(OtherRoute, otherRoutes.Select(line => line.Split(' ')[0]));
        Assert.Contains($"{OtherAddress}/32", otherAddresses);
        // The simulation holds the range the second network lies in, as Tailscale holds 100.64.0.0/10.
        Assert.Contains(OtherRoute, await PrefixesAsync(OtherAdapter));

        await using var link = new CoreLink("0.3.0", handler, pipeName, TimeSpan.FromMilliseconds(100));
        link.Start();
        await Until.TrueAsync(() => link.Status.State == LinkState.Connected, () => $"the link is {link.Status}; {serviceState()}");

        var failed = true;
        try
        {
            // The client joins one network at a time (saving a second leaves the first), so the two ranges are
            // checked one after the other: the free one first, as in the mesh-alone test.
            await SaveAsync(link, FreeNetwork, "10.144.145.5/24");

            // The free range is routed to the mesh adapter, as in the mesh-alone test...
            IReadOnlyList<string> routes = Array.Empty<string>();
            await MeshOnlyTests.PollAsync(
                async () =>
                {
                    routes = Adapter(MeshAdapter) is null ? Array.Empty<string>() : await PrefixesAsync(MeshAdapter);
                    return routes.Contains(FreeSubnet);
                },
                () => $"{FreeSubnet} is not routed to the mesh adapter; its routes: [{string.Join(", ", routes)}]; {serviceState()}",
                TimeSpan.FromSeconds(60));

            // ...and so are the tunnel's own DNS addresses, as host routes of both families: an address lying in
            // another adapter's range (an fd00::/64 LAN holds fd00::53) never keeps them off.
            IReadOnlyList<string> routes6 = Array.Empty<string>();
            await MeshOnlyTests.PollAsync(
                async () =>
                {
                    routes = await PrefixesAsync(MeshAdapter);
                    routes6 = await PrefixesV6Async(MeshAdapter);
                    return routes.Contains(DnsRoute4) && routes6.Contains(DnsRoute6);
                },
                () => $"the DNS host routes are not on the mesh adapter; IPv4: [{string.Join(", ", routes)}]; IPv6: [{string.Join(", ", routes6)}]; {serviceState()}",
                TimeSpan.FromSeconds(60));

            // ...then the network inside the other overlay's range replaces it.
            await SaveAsync(link, OverlappingNetwork, "100.70.0.5/24");

            // ...the one inside the other overlay's range is not. The service applies the engine's routes on its own
            // round (every 2 s, after the firewall's slow calls), so the test waits until that round has looked at
            // the other adapters for the new range (its log line, which lists the network's range alone: the DNS host
            // routes are not asked about), then reads the routing table: a late route would
            // show there.
            await MeshOnlyTests.PollAsync(
                () => Task.FromResult(serviceLog().Contains($"other adapters checked for [{OverlappingSubnet}]", StringComparison.Ordinal)),
                () => $"the service did not look at the other adapters for {OverlappingSubnet}:\n{serviceLog()}",
                TimeSpan.FromSeconds(60));
            await Task.Delay(TimeSpan.FromSeconds(4));
            routes = await PrefixesAsync(MeshAdapter);
            Assert.DoesNotContain(OverlappingSubnet, routes);
            Assert.DoesNotContain(OtherRoute, routes);
            Assert.DoesNotContain("0.0.0.0/0", routes);
            Assert.DoesNotContain("0.0.0.0/1", routes);
            Assert.DoesNotContain("128.0.0.0/1", routes);
            // The DNS host routes stay although the range is left out.
            Assert.Contains(DnsRoute4, routes);
            Assert.Contains(DnsRoute6, await PrefixesV6Async(MeshAdapter));
            // Nothing wider than a /24 was added by the client: every prefix on the adapter is the adapter's own (host and on-link routes of its addresses, multicast, broadcast).
            foreach (var prefix in routes)
            {
                var length = int.Parse(prefix[(prefix.IndexOf('/') + 1)..]);
                Assert.True(length >= 24 || prefix == "224.0.0.0/4", $"the mesh adapter carries {prefix}; routes: [{string.Join(", ", routes)}]");
            }

            // The service says which adapter and which route kept the range local.
            var log = serviceLog();
            var status = await StatusAsync(link);
            Assert.True(
                log.Contains("kept off the adapter", StringComparison.Ordinal)
                && log.Contains(OverlappingSubnet, StringComparison.Ordinal)
                && log.Contains(OtherAdapter, StringComparison.Ordinal)
                && log.Contains(OtherRoute, StringComparison.Ordinal),
                $"the log does not name the overlap:\n{log}\n--- mesh_status:\n{status}");

            // The other overlay's adapter and the default routes are exactly as they were, and its range is
            // still its own.
            Assert.Equal(otherRoutes, await RoutesAsync(OtherAdapter));
            Assert.Equal(otherAddresses, await AddressesAsync(OtherAdapter));
            Assert.Equal(defaultRoutes, await DefaultRoutesAsync());
            Assert.Equal(before, MeshOnlyTests.SourceAddress());
            failed = false;
        }
        finally
        {
            // Cleanup never hides what failed: a second failure here is only noted.
            foreach (var network in new[] { FreeNetwork, OverlappingNetwork })
            {
                try
                {
                    await link.AskAsync("set_mesh_joined", ServiceTests.Json($$"""{ "network": "{{network}}", "joined": false }"""), TimeSpan.FromSeconds(60));
                }
                catch (Exception error) when (failed)
                {
                    Console.Error.WriteLine($"leaving {network} failed after the test failed: {error.Message}");
                }
            }
        }

        // Left: the mesh adapter goes with its routes, and only those. The other adapter keeps what it had.
        await MeshOnlyTests.PollAsync(() => Task.FromResult(Adapter(MeshAdapter) is null), () => "the mesh adapter is still there after leaving the networks", TimeSpan.FromSeconds(30));
        Assert.Equal(otherRoutes, await RoutesAsync(OtherAdapter));
        Assert.Equal(otherAddresses, await AddressesAsync(OtherAdapter));
        Assert.Equal(defaultRoutes, await DefaultRoutesAsync());
        Assert.Equal(before, MeshOnlyTests.SourceAddress());

        foreach (var network in new[] { FreeNetwork, OverlappingNetwork })
        {
            await link.AskAsync("remove_mesh_network", ServiceTests.Json($$"""{ "network": "{{network}}" }"""));
        }
    }

    [Fact]
    public async Task TheMeshStaysOffAnotherOverlaysRangeAndLeavesItsAdapterAlone()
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
            await RunAsync(
                service.PipeName,
                library,
                () => service.HasExited(out var code) ? $"the service exited with code {code}" : "the service runs",
                () => MeshOnlyTests.ReadLog(service.Directory));
        }
        catch (Exception error)
        {
            throw new Xunit.Sdk.XunitException(
                $"{error.Message}\n--- the service's app.log (last lines):\n{MeshOnlyTests.ReadLog(service.Directory)}",
                error);
        }
    }
}
