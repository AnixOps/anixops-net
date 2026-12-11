using System.Globalization;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>What is wrong with the form of 添加网络.</summary>
public enum MeshFormProblem
{
    Name,
    Secret,
    Peers,
    Peer,
    Address,
    AddressMissing,
    EncryptionMissing,
}

/// <summary>A peer line read: `[tcp://|udp://]host[:port]`.</summary>
public sealed record MeshPeer(string Server, int Port, string Transport);

/// <summary>
/// What the form of 添加网络 holds (docs/mesh-ui.md, 添加网络): name, secret, peers, virtual address and encryption. The
/// region is assigned by the network. It is the Apple clients' <c>MeshNetworkDraft</c>; the configuration it makes is the
/// kernel's <c>config_version: 1</c> structure, with the secret, which is what the core's <c>save_mesh_network</c> takes.
/// </summary>
/// <param name="Name">The network's name.</param>
/// <param name="Secret">The network's secret.</param>
/// <param name="Peers">One peer per line.</param>
/// <param name="Address">The IPv4 virtual address with its prefix. Required: the kernel gives none to a network the device joins on its own.</param>
/// <param name="Standard">The encryption mode: true runs the older mode without forward secrecy, false forward secrecy. Null until the user chooses: nothing is preselected, detected or assumed, and the form is not valid without it.</param>
public sealed record MeshNetworkForm(string Name, string Secret, string Peers, string Address, bool? Standard)
{
    /// <summary>The default listening port of mesh members.</summary>
    public const int DefaultPort = 11010;

    /// <summary>The first thing wrong with the form, or null when it can be saved.</summary>
    public MeshFormProblem? Problem => Validate(out _);

    public static MeshNetworkForm Prefill(JsonElement answer) => new(
        MeshJson.Text(answer, "name") ?? "",
        "",
        MeshJson.Text(answer, "peers") ?? "",
        MeshJson.Text(answer, "address") ?? "",
        MeshJson.Member(answer, "standard") is { } standard && standard.ValueKind is JsonValueKind.True or JsonValueKind.False
            ? standard.GetBoolean() : null);

    /// <summary>The line that is wrong, for <see cref="MeshFormProblem.Peer"/>.</summary>
    public string? ProblemLine
    {
        get
        {
            Validate(out var line);
            return line;
        }
    }

    /// <summary>The name as it is saved: trimmed.</summary>
    public string TrimmedName => Name.Trim();

    private IEnumerable<string> PeerLines =>
        Peers.Split(new[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries).Select(line => line.Trim()).Where(line => line.Length > 0);

    public MeshFormProblem? Validate(out string? line, bool keepSecret = false)
    {
        line = null;
        var name = TrimmedName;
        if (name.Length == 0 || name.EnumerateRunes().Count() > 64 || name.Contains('/') || name.Contains('\n') || name.Contains('\r'))
        {
            return MeshFormProblem.Name;
        }
        if (!keepSecret && Secret.Length == 0)
        {
            return MeshFormProblem.Secret;
        }
        var lines = PeerLines.ToList();
        if (lines.Count == 0)
        {
            return MeshFormProblem.Peers;
        }
        foreach (var candidate in lines)
        {
            if (ReadPeer(candidate) is null)
            {
                line = candidate;
                return MeshFormProblem.Peer;
            }
        }
        var address = Address.Trim();
        if (address.Length == 0)
        {
            return MeshFormProblem.AddressMissing;
        }
        if (!ValidAddress(address))
        {
            return MeshFormProblem.Address;
        }
        if (Standard is null)
        {
            return MeshFormProblem.EncryptionMissing;
        }
        return null;
    }

    /// <summary>The sentence for a problem, in the interface language.</summary>
    public static string Text(Strings strings, MeshFormProblem problem, string? line) => problem switch
    {
        MeshFormProblem.Name => strings["mesh.add.problem_name"],
        MeshFormProblem.Secret => strings["mesh.add.problem_secret"],
        MeshFormProblem.Peers => strings["mesh.add.problem_peers"],
        MeshFormProblem.Peer => strings.Format("mesh.add.problem_peer", line ?? ""),
        MeshFormProblem.AddressMissing => strings["mesh.add.problem_address_missing"],
        MeshFormProblem.EncryptionMissing => strings["mesh.add.problem_encryption_missing"],
        _ => strings["mesh.add.problem_address"],
    };

    /// <summary>
    /// The configuration <c>save_mesh_network</c> takes, with the secret; null while <see cref="Problem"/> is not null. A
    /// personal computer is a full node: the role is left out, so that the kernel's default for the platform applies (full), and the core adds the listening port when the network is saved (members then reach it directly, not through a relay). The address is always written.
    /// </summary>
    public JsonElement? Config()
    {
        if (Problem is not null || Standard is not { } standard)
        {
            return null;
        }
        var network = new JsonObject
        {
            ["name"] = TrimmedName,
            ["secret"] = Secret,
            ["kind"] = standard ? "legacy" : "managed",
            ["secure_mode"] = !standard,
        };
        var node = new JsonObject();
        node["address"] = Address.Trim();
        var peers = new JsonArray();
        foreach (var line in PeerLines)
        {
            if (ReadPeer(line) is { } peer)
            {
                peers.Add(new JsonObject { ["server"] = peer.Server, ["port"] = peer.Port, ["transport"] = peer.Transport });
            }
        }
        var config = new JsonObject { ["config_version"] = 1, ["network"] = network, ["node"] = node, ["peers"] = peers };
        return JsonSerializer.SerializeToElement(config);
    }

    /// <summary>A peer line: `[tcp://|udp://]host[:port]`, with IPv6 hosts in brackets.</summary>
    public static MeshPeer? ReadPeer(string line)
    {
        var rest = line.Trim();
        var transport = "tcp";
        foreach (var scheme in new[] { "tcp", "udp" })
        {
            if (rest.StartsWith(scheme + "://", StringComparison.OrdinalIgnoreCase))
            {
                transport = scheme;
                rest = rest[(scheme.Length + 3)..];
                break;
            }
        }
        string host;
        var port = DefaultPort;
        if (rest.StartsWith('['))
        {
            var close = rest.IndexOf(']');
            if (close < 0)
            {
                return null;
            }
            host = rest[1..close];
            var after = rest[(close + 1)..];
            if (after.Length > 0)
            {
                if (!after.StartsWith(':') || !Port(after[1..], out port))
                {
                    return null;
                }
            }
            if (!IPAddress.TryParse(host, out var v6) || v6.AddressFamily != AddressFamily.InterNetworkV6)
            {
                return null;
            }
        }
        else
        {
            var parts = rest.Split(':');
            if (parts.Length > 2 || parts[0].Length == 0)
            {
                return null;
            }
            host = parts[0];
            if (parts.Length == 2 && !Port(parts[1], out port))
            {
                return null;
            }
            if (!host.All(character => character < 128 && (char.IsAsciiLetterOrDigit(character) || character is '.' or '-')))
            {
                return null;
            }
        }
        return new MeshPeer(host, port, transport);
    }

    private static bool Port(string text, out int port) =>
        int.TryParse(text, NumberStyles.None, CultureInfo.InvariantCulture, out port) && port is > 0 and <= 65535;

    /// <summary>An IPv4 address with a prefix of /8 to /30 (<c>node.address</c>).</summary>
    public static bool ValidAddress(string text)
    {
        var parts = text.Split('/');
        return parts.Length == 2
            && parts[0].Count(character => character == '.') == 3
            && IPAddress.TryParse(parts[0], out var address)
            && address.AddressFamily == AddressFamily.InterNetwork
            && address.ToString() == parts[0]
            && int.TryParse(parts[1], NumberStyles.None, CultureInfo.InvariantCulture, out var prefix)
            && prefix is >= 8 and <= 30;
    }
}

/// <summary>
/// The network settings of the network the snapshot names: whether internal domain names resolve, their suffix and the default
/// routing. What the snapshot does not say is null and is not drawn as a choice.
/// </summary>
/// <param name="Network">The network's id.</param>
/// <param name="Name">The name it is shown under.</param>
/// <param name="DnsEnabled">Whether internal domain names resolve.</param>
/// <param name="Suffix">The suffix (`mesh.internal` by default).</param>
/// <param name="Policy">`latency` or `hops`.</param>
/// <param name="DeviceManaged">The network follows device configuration (<c>deviceManaged</c>; missing is false): the routing is shown, not chosen.</param>
/// <param name="NotSaved">The network runs from the user's own profile and is not saved here (<c>savedHere</c> is false): the routing is shown, not chosen.</param>
/// <param name="EngineRunning">False for the core's placeholder snapshot (<c>engineRunning: false</c>): no engine runs, so nothing can be changed.</param>
public sealed record MeshSettings(string Network, string Name, bool? DnsEnabled, string? Suffix, string? Policy, bool DeviceManaged = false, bool NotSaved = false, bool EngineRunning = true)
{
    /// <summary>The suffix a network has when it says none.</summary>
    public const string DefaultSuffix = "mesh.internal";

    /// <summary>The most bytes a suffix has.</summary>
    public const int MaxSuffixBytes = 172;

    /// <summary>Reads the network of a snapshot, or null when it has none.</summary>
    public static MeshSettings? Read(JsonElement status)
    {
        if (MeshJson.Member(status, "network") is not { ValueKind: JsonValueKind.Object } network)
        {
            return null;
        }
        var id = MeshJson.Text(network, "id") ?? "";
        // With no engine behind the snapshot nothing can be changed, whatever values it carries.
        var running = MeshJson.Member(network, "engineRunning") is not { ValueKind: JsonValueKind.False };
        return new MeshSettings(
            id,
            MeshJson.Text(network, "name") ?? id,
            running && MeshJson.Member(network, "dnsEnabled") is { ValueKind: JsonValueKind.True or JsonValueKind.False } enabled ? enabled.ValueKind == JsonValueKind.True : null,
            MeshJson.Text(network, "dnsSuffix"),
            running ? MeshJson.Text(network, "routingPolicy") : null,
            MeshJson.Member(network, "deviceManaged") is { ValueKind: JsonValueKind.True },
            MeshJson.Member(network, "savedHere") is { ValueKind: JsonValueKind.False },
            running);
    }

    /// <summary>Whether a suffix is one the core takes: at least two labels, the last of them `internal`, at most 172 bytes.</summary>
    public static bool ValidSuffix(string suffix)
    {
        var labels = suffix.Split('.');
        return labels.Length >= 2
            && labels.All(label => label.Length > 0 && label.All(character => character < 128 && (char.IsAsciiLetterOrDigit(character) || character == '-')))
            && string.Equals(labels[^1], "internal", StringComparison.OrdinalIgnoreCase)
            && Encoding.UTF8.GetByteCount(suffix) <= MaxSuffixBytes;
    }
}
