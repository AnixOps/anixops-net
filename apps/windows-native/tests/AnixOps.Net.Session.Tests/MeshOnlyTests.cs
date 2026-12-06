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
/// own adapter, no proxy), and leaving the network stops it again. The default route is never touched.
///
/// These make a network adapter for a few seconds, so they run only where they are asked for
/// (<see cref="TunModeTests.Variable"/>), in a CI step of their own.
/// </summary>
public sealed class MeshOnlyTests
{
    private const string AdapterName = "AnixOps Net";
    private const string Network = "ci-mesh-only";

    private static bool Set(string variable) => Environment.GetEnvironmentVariable(variable) == "1";

    private static NetworkInterface? Adapter() =>
        NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(candidate => candidate.Name == AdapterName);

    private static IPAddress? SourceAddress()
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

    private static JsonElement Config() => ServiceTests.Json("""
        {
          "config": {
            "config_version": 1,
            "network": { "name": "ci-mesh-only", "secret": "ci-mesh-only-secret", "kind": "managed", "secure_mode": true },
            "node": { "role": "access" },
            "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }]
          }
        }
        """);

    /// <summary>The status the core answers: a running engine has a <c>tunnel</c> section, the offline placeholder has none.</summary>
    private static async Task<JsonElement?> TunnelAsync(CoreLink link)
    {
        var answer = await link.AskAsync("mesh_status_with_capabilities");
        if (answer.TryGetProperty("status", out var status)
            && status.ValueKind == JsonValueKind.Object
            && status.TryGetProperty("tunnel", out var tunnel)
            && tunnel.ValueKind == JsonValueKind.Object)
        {
            return tunnel.Clone();
        }
        return null;
    }

    private static async Task MeshAloneRunsWhileJoinedAsync(string pipeName, Func<string> serviceState)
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
        try
        {
            await link.AskAsync("save_mesh_network", Config(), TimeSpan.FromSeconds(120));

            // An engine runs for the mesh alone: it answers with its tunnel, and the adapter is up.
            JsonElement? tunnel = null;
            await Until.TrueAsync(
                () =>
                {
                    tunnel = TunnelAsync(link).GetAwaiter().GetResult();
                    return tunnel is not null;
                },
                () => $"no engine answers for the mesh alone; {serviceState()}");
            Assert.True(tunnel!.Value.GetProperty("routesVersion").GetInt64() >= 1);
            await Until.TrueAsync(
                () => Adapter() is { OperationalStatus: OperationalStatus.Up },
                () => $"the adapter is {Adapter()?.OperationalStatus.ToString() ?? "not there"}; {serviceState()}");

            // The mesh adds routes of its own and never the default one.
            Assert.Equal(before, SourceAddress());
        }
        finally
        {
            await link.AskAsync("set_mesh_joined", ServiceTests.Json($$"""{ "network": "{{Network}}", "joined": false }"""), TimeSpan.FromSeconds(60));
        }

        // Left: the engine stops and its adapter goes.
        await Until.TrueAsync(() => Adapter() is null, () => "the adapter is still there after leaving the network");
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
        await MeshAloneRunsWhileJoinedAsync(service.PipeName, () => service.HasExited(out var code) ? $"the service exited with code {code}" : "the service runs");
    }
}
