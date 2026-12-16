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
/// 组网 with the proxy off, through the service: joining a network starts an engine for the mesh alone (with its
/// own adapter, no proxy), the network's subnet is routed to that adapter and nothing else (never a default route),
/// and leaving the network stops it again.
///
/// These make a network adapter for a few seconds, so they run only where they are asked for
/// (<see cref="TunModeTests.Variable"/>), in a CI step of their own.
/// </summary>
public sealed class MeshOnlyTests
{
    internal const string AdapterName = "AnixOps Net";
    internal const string Network = "ci-mesh-only";
    internal const string Subnet = "10.144.144.0/24";

    private static bool Set(string variable) => Environment.GetEnvironmentVariable(variable) == "1";

    internal static IReadOnlyList<string> AdapterAddresses() =>
        Adapter()?.GetIPProperties().UnicastAddresses.Select(unicast => unicast.Address.ToString()).ToList() ?? [];

    internal static NetworkInterface? Adapter() =>
        NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(candidate => candidate.Name == AdapterName);

    internal static IPAddress? SourceAddress()
    {
        using var socket = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp);
        try
        {
            socket.Connect(new IPEndPoint(IPAddress.Parse("203.0.113.1"), 9));
        }
        catch (SocketException error) when (error.SocketErrorCode is SocketError.HostUnreachable or SocketError.NetworkUnreachable)
        {
            return null;
        }
        return ((IPEndPoint)socket.LocalEndPoint!).Address;
    }

    // A legacy network: a managed one without the member list (`native_keys`) waits for it, builds no links and
    // contributes no routes, and this test needs the subnet's route.
    internal static JsonElement Config() => ServiceTests.Json("""
        {
          "config": {
            "config_version": 1,
            "network": { "name": "ci-mesh-only", "secret": "ci-mesh-only-secret", "kind": "legacy" },
            "node": { "role": "access", "address": "10.144.144.5/24" },
            "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }]
          }
        }
        """);

    /// <summary>The last <c>mesh_status</c> answer, for the message of a failure.</summary>
    private static string lastStatus = "(none asked yet)";

    /// <summary>The status the core answers: a running engine has a <c>tunnel</c> section, the offline placeholder has none.</summary>
    private static async Task<JsonElement?> TunnelAsync(CoreLink link)
    {
        var answer = await link.AskAsync("mesh_status_with_capabilities");
        lastStatus = answer.GetRawText();
        if (answer.TryGetProperty("status", out var status)
            && status.ValueKind == JsonValueKind.Object
            && status.TryGetProperty("tunnel", out var tunnel)
            && tunnel.ValueKind == JsonValueKind.Object)
        {
            return tunnel.Clone();
        }
        return null;
    }

    /// <summary>Polls until <paramref name="done"/> is true, without blocking a thread, and fails with <paramref name="failure"/>.</summary>
    internal static async Task PollAsync(Func<Task<bool>> done, Func<string> failure, TimeSpan timeout)
    {
        var deadline = DateTime.UtcNow + timeout;
        while (!await done())
        {
            if (DateTime.UtcNow >= deadline)
            {
                throw new Xunit.Sdk.XunitException(failure());
            }
            await Task.Delay(250);
        }
    }

    /// <summary>The routes the adapter carries (IPv4 destination prefixes), from the system's own routing table.</summary>
    internal static async Task<IReadOnlyList<string>> AdapterRoutesAsync()
    {
        var powershell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        var start = new ProcessStartInfo(powershell)
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        foreach (var argument in new[]
        {
            "-NoProfile", "-NonInteractive", "-Command",
            $"Get-NetRoute -InterfaceAlias '{AdapterName}' -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object {{ $_.DestinationPrefix }}",
        })
        {
            start.ArgumentList.Add(argument);
        }
        using var process = Process.Start(start) ?? throw new InvalidOperationException("PowerShell did not start");
        var output = await process.StandardOutput.ReadToEndAsync();
        await process.WaitForExitAsync();
        return output.Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
    }

    /// <summary>
    /// The alias of the interface the system's routing table sends a packet for <paramref name="address"/> out of
    /// (<c>Find-NetRoute</c>: the longest prefix, then the lowest metric, as the stack itself decides), or an empty
    /// string when it answers nothing.
    /// </summary>
    internal static async Task<string> BestRouteInterfaceAsync(string address)
    {
        var powershell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        var start = new ProcessStartInfo(powershell)
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        foreach (var argument in new[]
        {
            "-NoProfile", "-NonInteractive", "-Command",
            $"Find-NetRoute -RemoteIPAddress '{address}' -ErrorAction SilentlyContinue | Where-Object {{ $_.DestinationPrefix }} | Select-Object -First 1 | ForEach-Object {{ $_.InterfaceAlias }}",
        })
        {
            start.ArgumentList.Add(argument);
        }
        using var process = Process.Start(start) ?? throw new InvalidOperationException("PowerShell did not start");
        var output = await process.StandardOutput.ReadToEndAsync();
        await process.WaitForExitAsync();
        return output.Trim();
    }

    /// <summary>What the service wrote to its log, for the message of a failure.</summary>
    internal static string ReadLog(string directory)
    {
        try
        {
            var path = Path.Combine(directory, "logs", "app.log");
            using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            using var reader = new StreamReader(stream);
            var lines = reader.ReadToEnd().Split('\n');
            return string.Join('\n', lines.TakeLast(60));
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            return $"(the service's log could not be read: {error.Message})";
        }
    }

    private static async Task MeshAloneRunsWhileJoinedAsync(string pipeName, Func<string> serviceState, Func<string> serviceLog)
    {
        try
        {
            await RunAsync(pipeName, serviceState);
        }
        catch (Exception error)
        {
            // Without this a failure says only that no engine answers; the log says why it did not start.
            throw new Xunit.Sdk.XunitException(
                $"{error.Message}\n--- {serviceState()}\n--- last mesh_status answer:\n{lastStatus}\n--- the service's app.log (last lines):\n{serviceLog()}",
                error);
        }
    }

    private static async Task RunAsync(string pipeName, Func<string> serviceState)
    {
        using var proxyKey = new ScratchKey();
        using var runKey = new ScratchKey();
        var proxy = new RegistryProxyStore(proxyKey.Path, announce: false);
        var handler = new SessionHandler(proxy, new RegistryLoginEntry(@"C:\Program Files\AnixOps\Net\AnixOpsNet.exe", runKey.Path));

        Assert.Null(Adapter());
        var before = SourceAddress();
        Assert.NotNull(before);

        await using var link = new CoreLink("0.3.0", handler, pipeName, TimeSpan.FromMilliseconds(100));
        link.Start();
        await Until.TrueAsync(() => link.Status.State == LinkState.Connected, () => $"the link is {link.Status}; {serviceState()}");

        // The proxy is off: nothing is connected, and a network is saved and joined.
        Assert.Null(await TunnelAsync(link));
        var failed = true;
        try
        {
            await link.AskAsync("save_mesh_network", Config(), TimeSpan.FromSeconds(120));

            // An engine runs for the mesh alone: it answers with its tunnel, and the adapter is up.
            JsonElement? tunnel = null;
            await PollAsync(
                async () =>
                {
                    tunnel = await TunnelAsync(link);
                    return tunnel is not null;
                },
                () => $"no engine answers for the mesh alone; {serviceState()}",
                TimeSpan.FromSeconds(60));
            Assert.True(tunnel!.Value.GetProperty("routesVersion").GetInt64() >= 1);
            await PollAsync(
                () => Task.FromResult(Adapter() is { OperationalStatus: OperationalStatus.Up }),
                () => $"the adapter is {Adapter()?.OperationalStatus.ToString() ?? "not there"}; {serviceState()}",
                TimeSpan.FromSeconds(30));

            // The network's subnet is routed to the adapter (the engine names it; the service puts it there)...
            IReadOnlyList<string> routes = Array.Empty<string>();
            await PollAsync(
                async () =>
                {
                    routes = await AdapterRoutesAsync();
                    return routes.Contains(Subnet);
                },
                () => $"{Subnet} is not routed to the adapter; its routes: [{string.Join(", ", routes)}]; {serviceState()}",
                TimeSpan.FromSeconds(30));
            // ...and the mesh never adds a default route, nor either half of one.
            Assert.DoesNotContain("0.0.0.0/0", routes);
            Assert.DoesNotContain("0.0.0.0/1", routes);
            Assert.DoesNotContain("128.0.0.0/1", routes);
            Assert.Equal(before, SourceAddress());
            // The node's own mesh address is on the adapter (the kernel reports it bare): Windows answers a ping to it
            // and sources the mesh's traffic from it. Without it, no ping to a member or to this device got an answer.
            await PollAsync(
                () => Task.FromResult(AdapterAddresses().Contains("10.144.144.5")),
                () => $"the adapter does not carry 10.144.144.5; it has [{string.Join(", ", AdapterAddresses())}]; {serviceState()}",
                TimeSpan.FromSeconds(30));
            failed = false;
        }
        finally
        {
            // Cleanup never hides what failed: a second failure here is only noted.
            try
            {
                await link.AskAsync("set_mesh_joined", ServiceTests.Json($$"""{ "network": "{{Network}}", "joined": false }"""), TimeSpan.FromSeconds(60));
            }
            catch (Exception error) when (failed)
            {
                Console.Error.WriteLine($"leaving the network failed after the test failed: {error.Message}");
            }
            if (failed)
            {
                try
                {
                    await link.AskAsync("remove_mesh_network", ServiceTests.Json($$"""{ "network": "{{Network}}" }"""));
                }
                catch (Exception error)
                {
                    Console.Error.WriteLine($"removing the network failed after the test failed: {error.Message}");
                }
            }
        }

        // Left: the engine stops and its adapter goes.
        await PollAsync(() => Task.FromResult(Adapter() is null), () => "the adapter is still there after leaving the network", TimeSpan.FromSeconds(30));
        Assert.Null(await TunnelAsync(link));
        Assert.Equal(before, SourceAddress());

        await link.AskAsync("remove_mesh_network", ServiceTests.Json($$"""{ "network": "{{Network}}" }"""));
    }

    [Fact]
    public async Task TheServiceRunsTheMeshAloneWhileANetworkIsJoined()
    {
        if (!Set(TunModeTests.Variable) || Set(TunModeTests.InstalledVariable))
        {
            return;
        }
        var executable = ServiceProcess.Executable() ?? throw new InvalidOperationException($"{ServiceProcess.ExecutableVariable} is not set");
        var library = Path.Combine(Path.GetDirectoryName(executable)!, "wintun.dll");
        Assert.True(File.Exists(library), $"{library} is not there");

        using var service = ServiceProcess.Start();
        await MeshAloneRunsWhileJoinedAsync(
            service.PipeName,
            () => service.HasExited(out var code) ? $"the service exited with code {code}" : "the service runs",
            () => ReadLog(service.Directory));
    }
}
