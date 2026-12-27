using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>How the last scan of one subnet stands (<c>subnet_devices</c>).</summary>
/// <param name="State">`scanning`, `done` or `failed`.</param>
public sealed record MeshSubnetScan(string State, long Done, long Total, long Found, string? Error);

/// <summary>The machines behind the advertised subnets (docs/mesh-ui.md, 子网内的设备): which subnets can be scanned, how each
/// scan stands, and the named and found devices, which the member list takes as they are.</summary>
/// <param name="Text">The answer as it came: what tells two answers apart.</param>
public sealed record MeshScan(
    IReadOnlySet<string> Scannable,
    IReadOnlyDictionary<string, MeshSubnetScan> Scans,
    JsonElement Devices,
    JsonElement Scanned,
    string Text)
{
    public const string Command = "subnet_devices";
    public const string ScanCommand = "scan_subnet";
    public const string NameCommand = "name_subnet_device";

    public static JsonElement Args(JsonElement status) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, object> { ["status"] = status });

    public static JsonElement ScanArgs(string subnet) =>
        JsonSerializer.SerializeToElement(new Dictionary<string, string> { ["subnet"] = subnet });

    /// <summary>A scan is running: another one would be refused.</summary>
    public bool Busy => Scans.Values.Any(scan => scan.State == "scanning");

    public static MeshScan Read(JsonElement answer)
    {
        var scannable = MeshJson.List(answer, "scannable")
            .Where(item => item.ValueKind == JsonValueKind.String)
            .Select(item => item.GetString() ?? "")
            .ToHashSet(StringComparer.Ordinal);
        var scans = new Dictionary<string, MeshSubnetScan>(StringComparer.Ordinal);
        if (MeshJson.Member(answer, "scans") is { ValueKind: JsonValueKind.Object } found)
        {
            foreach (var scan in found.EnumerateObject())
            {
                scans[scan.Name] = new MeshSubnetScan(
                    MeshJson.Text(scan.Value, "state") ?? "",
                    MeshJson.Int(scan.Value, "done") ?? 0,
                    MeshJson.Int(scan.Value, "total") ?? 0,
                    MeshJson.Int(scan.Value, "found") ?? 0,
                    MeshJson.Text(scan.Value, "error"));
            }
        }
        return new MeshScan(
            scannable,
            scans,
            JsonSerializer.SerializeToElement(MeshJson.List(answer, "devices")),
            JsonSerializer.SerializeToElement(MeshJson.List(answer, "scanned")),
            answer.ValueKind == JsonValueKind.Undefined ? "" : answer.GetRawText());
    }

    /// <summary>The line under a subnet: the progress, what was found or why it failed; null before any scan.</summary>
    public string? Note(Strings strings, string subnet)
    {
        if (!Scans.TryGetValue(subnet, out var scan))
        {
            return null;
        }
        return scan.State switch
        {
            "scanning" => strings.Format("mesh.scan.progress", scan.Done, scan.Total),
            "done" => scan.Found == 0 ? strings["mesh.scan.empty"] : strings.Format("mesh.scan.found", scan.Found),
            _ => strings.Find("mesh.scan.error." + scan.Error) ?? strings["mesh.scan.error.failed"],
        };
    }
}
