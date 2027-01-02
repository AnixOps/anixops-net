using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>A plugin of the library (<c>list_mitm_plugins</c>).</summary>
public sealed record ExtPlugin(string Id, string Name, string Url, bool Enabled, string Level, IReadOnlyList<string> Hostnames, int ScriptCount, int RedirectCount = 0, bool RedirectsApproved = false);

/// <summary>One redirect a plugin asks for; <paramref name="Rule"/> is given back to approve it.</summary>
public sealed record ExtRedirectLine(string Rule, string Match, string To);

/// <summary>One approved redirect of an enabled plugin (<c>plugin_redirects</c>).</summary>
public sealed record ExtPluginRedirect(string Plugin, string Match, string To, bool OverLimit);

/// <summary>What a saved plugin holds (<c>mitm_plugin_details</c>).</summary>
public sealed record ExtPluginDetails(
    IReadOnlyList<string> Excluded,
    long Supported,
    long Partial,
    long Unsupported,
    long Deferred,
    IReadOnlyList<string> Scripts,
    IReadOnlyList<string> Resources,
    string Report,
    IReadOnlyList<ExtRedirectLine> Redirects,
    bool RedirectsApproved);

/// <summary>A line of the decryption list (<c>list_decrypt_domains</c>).</summary>
public sealed record ExtDomain(string Pattern, bool Exclude, bool Enabled);

/// <summary>What decryption did for one domain since the engine started (<c>mitm_hosts</c>).</summary>
public sealed record ExtHostResult(string Host, long Decrypted, long Failed, string? LastFailure);

/// <summary>A Map Local or Map Remote entry (<c>list_debug_mappings</c>).</summary>
public sealed record ExtMapping(
    string Id,
    string Name,
    bool Enabled,
    string Kind,
    string Match,
    string Pattern,
    int Status,
    string Target,
    IReadOnlyList<(string Name, string Value)> Headers,
    string BodyText);

/// <summary>A traffic redirect (<c>traffic_redirects</c>): the engine line and, where the editor made it, its fields.</summary>
public sealed record ExtRedirect(string Id, string Match, string Target, bool Enabled, string Source, string Ports, string Network, bool HasDraft);

/// <summary>Whether the root certificate exists and this computer trusts it, and its thumbprint in the certificate store (<c>mitm_root_status</c>).</summary>
public sealed record ExtRoot(bool Generated, bool Trusted, string? Thumbprint = null);

/// <summary>The proxy credentials of the phone capture (<c>lan_share_auth</c>).</summary>
public sealed record ExtLanAuth(bool Required, string Username, string Password);

/// <summary>
/// The phone capture share (<c>lan_share</c>): the user's switch (<paramref name="Enabled"/>, kept by the core), whether the
/// engine really runs it, its port and the addresses to point a phone at.
/// </summary>
public sealed record ExtLanShare(bool Enabled, bool Running, int Port, IReadOnlyList<string> Addresses);

/// <summary>Everything the extensions page shows, as the core last said it.</summary>
public sealed record ExtensionsState(
    bool Decrypting,
    ExtRoot Root,
    string? Fingerprint,
    IReadOnlyList<ExtPlugin> Plugins,
    IReadOnlyList<ExtDomain> Domains,
    IReadOnlyList<ExtHostResult> Results,
    IReadOnlyList<ExtMapping> Mappings,
    IReadOnlyList<ExtRedirect> Redirects,
    ExtLanAuth? Auth,
    bool Connected,
    bool Capturing);

/// <summary>
/// The extensions page without WinUI: how the core's answers are read, the arguments of its commands, the steps still to
/// do before HTTPS requests show up, and the sentences of the page. The Linux window does the same
/// (apps/linux-native/src/extensions.rs).
/// </summary>
public static class Extensions
{
    public const string SnapshotCommand = "runtime_snapshot";
    public const string RootStatusCommand = "mitm_root_status";
    public const string RootTrustCommand = "open_mitm_root";
    public const string RootRemoveCommand = "remove_mitm_root_trust";
    public const string RootFingerprintCommand = "mitm_root_fingerprint";
    public const string RootImportCommand = "import_mitm_root";
    public const string EnableCommand = "enable_https_mitm";
    public const string DisableCommand = "disable_https_mitm";
    public const string DomainsCommand = "list_decrypt_domains";
    public const string AddDomainCommand = "add_decrypt_host";
    public const string EditDomainCommand = "edit_decrypt_host";
    public const string DomainEnabledCommand = "set_decrypt_host_enabled";
    public const string RemoveDomainCommand = "remove_decrypt_host";
    public const string ResultsCommand = "mitm_hosts";
    public const string ClearResultsCommand = "clear_mitm_hosts";
    public const string PluginsCommand = "list_mitm_plugins";
    public const string PluginDetailsCommand = "mitm_plugin_details";
    public const string ImportUrlCommand = "import_mitm_plugin";
    public const string ImportTextCommand = "import_mitm_plugin_text";
    public const string PluginEnabledCommand = "set_mitm_plugin_enabled";
    public const string RemovePluginCommand = "remove_mitm_plugin";
    public const string MappingsCommand = "list_debug_mappings";
    public const string SaveMappingCommand = "save_debug_mapping";
    public const string RemoveMappingCommand = "remove_debug_mapping";
    public const string RedirectsCommand = "traffic_redirects";
    public const string PluginRedirectsCommand = "plugin_redirects";
    public const string AddRedirectCommand = "add_traffic_redirect";
    public const string SaveRedirectsCommand = "save_traffic_redirects";
    public const string AuthCommand = "lan_share_auth";
    public const string RegenerateAuthCommand = "regenerate_lan_share_auth";
    public const string AuthRequiredCommand = "set_lan_share_auth_required";
    public const string ShareCommand = "lan_share";
    public const string StartShareCommand = "start_lan_share";
    public const string StopShareCommand = "stop_lan_share";
    public const string CertInstallCommand = "install_certificate";
    public const string CertRemoveCommand = "remove_certificate";
    public const string QrCommand = "phone_qr_code";
    public const string ControlCommand = "runtime_control";

    /// <summary>The window shows at most this many domains, plugins, mappings or redirects before the rest is folded away.</summary>
    public const int ListLimit = 5;

    private static JsonElement Make(object value) => JsonSerializer.SerializeToElement(value);

    // ---- arguments

    public static JsonElement Id(string id) => Make(new Dictionary<string, string> { ["id"] = id });

    public static JsonElement Url(string url) => Make(new Dictionary<string, string> { ["url"] = url });

    public static JsonElement PluginText(string text, string source) =>
        Make(new Dictionary<string, string> { ["text"] = text, ["source"] = source });

    public static JsonElement PluginEnabled(string id, bool enabled) =>
        Make(new Dictionary<string, object> { ["id"] = id, ["enabled"] = enabled });

    public static JsonElement AddDomain(string host, bool exclude) =>
        Make(new Dictionary<string, object> { ["host"] = host, ["exclude"] = exclude });

    public static JsonElement EditDomain(string pattern, string host, bool exclude) =>
        Make(new Dictionary<string, object> { ["pattern"] = pattern, ["host"] = host, ["exclude"] = exclude });

    public static JsonElement DomainEnabled(string pattern, bool enabled) =>
        Make(new Dictionary<string, object> { ["pattern"] = pattern, ["enabled"] = enabled });

    public static JsonElement RemoveDomain(string host) => Make(new Dictionary<string, string> { ["host"] = host });

    public static JsonElement Required(bool required) => Make(new Dictionary<string, bool> { ["required"] = required });

    public static JsonElement SharePort(int port) => Make(new Dictionary<string, int> { ["port"] = port });

    public static JsonElement Thumbprint(string thumbprint) => Make(new Dictionary<string, string> { ["thumbprint"] = thumbprint });

    public static JsonElement QrText(string text) => Make(new Dictionary<string, string> { ["text"] = text });

    /// <summary><see cref="PluginEnabled"/> with the redirect lines the person approved; none takes the approval back.</summary>
    public static JsonElement PluginApproved(string id, bool enabled, IEnumerable<string> rules) =>
        Make(new Dictionary<string, object> { ["id"] = id, ["enabled"] = enabled, ["approvedRedirects"] = rules.ToArray() });

    public static JsonElement RootImport(string certificate, string key) =>
        Make(new Dictionary<string, string> { ["certificatePem"] = certificate, ["privateKeyPem"] = key });

    /// <summary>The engine command that tells whether capture is on, inside <c>runtime_control</c>.</summary>
    public static JsonElement CaptureStatus() =>
        JsonSerializer.SerializeToElement(new { request = new { cmd = "capture" } });

    /// <summary>The arguments of <c>save_debug_mapping</c>: the entry as the editor made it.</summary>
    public static JsonElement SaveMapping(ExtMapping mapping)
    {
        var entry = new JsonObject
        {
            ["id"] = mapping.Id,
            ["name"] = mapping.Name,
            ["enabled"] = mapping.Enabled,
            ["kind"] = mapping.Kind,
            ["match"] = mapping.Match,
            ["pattern"] = mapping.Pattern,
            ["status"] = mapping.Status,
            ["target"] = mapping.Target,
            ["body"] = Convert.ToBase64String(Encoding.UTF8.GetBytes(mapping.BodyText)),
        };
        var headers = new JsonArray();
        foreach (var (name, value) in mapping.Headers)
        {
            headers.Add(new JsonObject { ["name"] = name, ["value"] = value });
        }
        entry["headers"] = headers;
        return JsonSerializer.SerializeToElement(new JsonObject { ["entry"] = entry });
    }

    /// <summary>The arguments of <c>add_traffic_redirect</c>; <paramref name="replacing"/> is the id of the entry being changed.</summary>
    public static JsonElement AddRedirect(string source, string ports, string network, string target, string? replacing)
    {
        var args = new JsonObject
        {
            ["draft"] = new JsonObject { ["source"] = source, ["ports"] = ports, ["network"] = network, ["target"] = target },
        };
        if (replacing is not null)
        {
            args["replacing"] = replacing;
        }
        return JsonSerializer.SerializeToElement(args);
    }

    /// <summary>The arguments of <c>save_traffic_redirects</c>: the whole list, as the page holds it.</summary>
    public static JsonElement SaveRedirects(IEnumerable<ExtRedirect> entries)
    {
        var list = new JsonArray();
        foreach (var entry in entries)
        {
            list.Add(new JsonObject { ["id"] = entry.Id, ["match"] = entry.Match, ["target"] = entry.Target, ["enabled"] = entry.Enabled });
        }
        return JsonSerializer.SerializeToElement(new JsonObject { ["entries"] = list });
    }

    // ---- reading

    private static string Text(JsonElement owner, string name) =>
        owner.ValueKind == JsonValueKind.Object && owner.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String
            ? value.GetString() ?? ""
            : "";

    private static bool Flag(JsonElement owner, string name, bool fallback = false) =>
        owner.ValueKind == JsonValueKind.Object && owner.TryGetProperty(name, out var value)
            ? value.ValueKind == JsonValueKind.True || (value.ValueKind != JsonValueKind.False && fallback)
            : fallback;

    private static long Number(JsonElement owner, string name) =>
        owner.ValueKind == JsonValueKind.Object && owner.TryGetProperty(name, out var value) && value.TryGetInt64(out var number) ? number : 0;

    private static List<string> StringList(JsonElement owner, string name)
    {
        var list = new List<string>();
        if (owner.ValueKind == JsonValueKind.Object && owner.TryGetProperty(name, out var array) && array.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in array.EnumerateArray())
            {
                if (item.ValueKind == JsonValueKind.String)
                {
                    list.Add(item.GetString() ?? "");
                }
            }
        }
        return list;
    }

    private static IEnumerable<JsonElement> Items(JsonElement answer, string? name = null)
    {
        var array = name is not null && answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty(name, out var inner) ? inner : answer;
        return array.ValueKind == JsonValueKind.Array ? array.EnumerateArray().ToList() : [];
    }

    /// <summary>Whether the core says HTTPS decryption is on (its snapshot's <c>httpsDecryptionEnabled</c>).</summary>
    public static bool Decrypting(JsonElement snapshot) => Flag(snapshot, "httpsDecryptionEnabled");

    /// <summary>Whether the core says the client is connected.</summary>
    public static bool Connected(JsonElement snapshot) => Text(snapshot, "connection") == "Connected";

    public static ExtRoot ReadRoot(JsonElement answer) =>
        new(Flag(answer, "generated"), Flag(answer, "trusted"), Text(answer, "thumbprint") is { Length: > 0 } print ? print : null);

    public static string? ReadFingerprint(JsonElement answer) =>
        answer.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(answer.GetString()) ? answer.GetString() : null;

    public static IReadOnlyList<ExtPlugin> ReadPlugins(JsonElement answer) =>
        Items(answer)
            .Select(item => new ExtPlugin(
                Text(item, "id"), Text(item, "name"), Text(item, "url"), Flag(item, "enabled"), Text(item, "level"),
                StringList(item, "hostnames"), (int)Number(item, "scriptCount"), (int)Number(item, "redirectCount"), Flag(item, "redirectsApproved")))
            .ToList();

    public static ExtPluginDetails ReadPluginDetails(JsonElement answer) =>
        new(StringList(answer, "excludedHostnames"), Number(answer, "supportedLines"), Number(answer, "partialLines"),
            Number(answer, "unsupportedLines"), Number(answer, "deferredLines"), StringList(answer, "scripts"),
            StringList(answer, "resources"), Text(answer, "report"),
            Items(answer, "redirects").Where(item => item.ValueKind == JsonValueKind.Object)
                .Select(item => new ExtRedirectLine(Text(item, "rule"), Text(item, "match"), Text(item, "to"))).ToList(),
            Flag(answer, "redirectsApproved"));

    public static IReadOnlyList<ExtPluginRedirect> ReadPluginRedirects(JsonElement answer) =>
        Items(answer)
            .Select(item => new ExtPluginRedirect(Text(item, "plugin"), Text(item, "match"), Text(item, "to"), Flag(item, "overLimit")))
            .ToList();

    public static IReadOnlyList<ExtDomain> ReadDomains(JsonElement answer) =>
        Items(answer).Select(item => new ExtDomain(Text(item, "pattern"), Flag(item, "exclude"), Flag(item, "enabled", true))).ToList();

    public static IReadOnlyList<ExtHostResult> ReadResults(JsonElement answer) =>
        Items(answer, "hosts")
            .Select(item => new ExtHostResult(Text(item, "host"), Number(item, "decrypted"), Number(item, "failed"),
                item.ValueKind == JsonValueKind.Object && item.TryGetProperty("lastFailure", out var failure) && failure.ValueKind == JsonValueKind.String ? failure.GetString() : null))
            .ToList();

    public static IReadOnlyList<ExtMapping> ReadMappings(JsonElement answer) =>
        Items(answer, "entries")
            .Select(item =>
            {
                var headers = new List<(string, string)>();
                foreach (var header in Items(item, "headers"))
                {
                    headers.Add((Text(header, "name"), Text(header, "value")));
                }
                var body = "";
                try
                {
                    var raw = Text(item, "body");
                    body = raw.Length == 0 ? "" : Encoding.UTF8.GetString(Convert.FromBase64String(raw));
                }
                catch (FormatException)
                {
                    // A body that is not text is kept by the core; the editor shows none.
                }
                return new ExtMapping(
                    Text(item, "id"), Text(item, "name"), Flag(item, "enabled", true), Text(item, "kind"), Text(item, "match"),
                    Text(item, "pattern"), (int)(Number(item, "status") is 0 ? 200 : Number(item, "status")), Text(item, "target"), headers, body);
            })
            .ToList();

    public static IReadOnlyList<ExtRedirect> ReadRedirects(JsonElement answer) =>
        Items(answer)
            .Select(item =>
            {
                var draft = item.ValueKind == JsonValueKind.Object && item.TryGetProperty("draft", out var found) && found.ValueKind == JsonValueKind.Object ? found : default;
                var has = draft.ValueKind == JsonValueKind.Object;
                return new ExtRedirect(
                    Text(item, "id"), Text(item, "match"), Text(item, "target"), Flag(item, "enabled", true),
                    has ? Text(draft, "source") : "", has ? Text(draft, "ports") : "", has ? Text(draft, "network") : "any", has);
            })
            .ToList();

    public static ExtLanAuth ReadAuth(JsonElement answer) =>
        new(Flag(answer, "required", true), Text(answer, "username"), Text(answer, "password"));

    public static ExtLanShare ReadShare(JsonElement answer) =>
        new(Flag(answer, "enabled"), Flag(answer, "running"), (int)Number(answer, "port"), StringList(answer, "addresses"));

    /// <summary>
    /// The port the field holds, or null when it is not one the core accepts (1024 to 65535; 0 asks for a free one).
    /// The core checks it again: this only keeps the page from sending what it will refuse.
    /// </summary>
    public static int? ParsePort(string text) =>
        int.TryParse(text.Trim(), System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out var port)
            && (port == 0 || port is >= 1024 and <= 65535)
            ? port
            : null;

    /// <summary>The address a phone is pointed at: the first one the share answered, with its port.</summary>
    public static string? ShareAddress(ExtLanShare share) =>
        share.Running && share.Addresses.Count > 0 ? share.Addresses[0] + ":" + share.Port : null;

    public static bool CaptureOn(JsonElement answer) => Flag(answer, "enabled");

    // ---- derived

    /// <summary>The domains the core decrypts: enabled lines that are not exclusions.</summary>
    public static int DecryptedDomains(IEnumerable<ExtDomain> domains) => domains.Count(domain => domain.Enabled && !domain.Exclude);

    public const string SetupCommand = "decrypt_setup";

    /// <summary>
    /// What the core's <c>decrypt_setup</c> view is asked about: the state the page knows. Which steps are still to do
    /// is the core's to say (crates/client-view/src/decrypt.rs), not the page's.
    /// </summary>
    public static JsonElement SetupArgs(bool connected, bool? trusted, bool decrypting, int domains, bool capturing) =>
        Make(new Dictionary<string, object?>
        {
            ["connected"] = connected,
            ["trusted"] = trusted,
            ["decrypting"] = decrypting,
            ["domains"] = domains,
            ["capturing"] = capturing,
        });

    /// <summary>The steps the core says are still to do, in order.</summary>
    public static IReadOnlyList<string> ReadSteps(JsonElement answer)
    {
        var steps = new List<string>();
        if (answer.ValueKind == JsonValueKind.Object && answer.TryGetProperty("steps", out var list) && list.ValueKind == JsonValueKind.Array)
        {
            foreach (var step in list.EnumerateArray())
            {
                if (step.ValueKind == JsonValueKind.String && step.GetString() is { Length: > 0 } name)
                {
                    steps.Add(name);
                }
            }
        }
        return steps;
    }

    /// <summary>The wording id of the sentence for a setup step.</summary>
    public static string StepWording(string step) => "extensions.setup." + step;

    /// <summary>The wording id of a plugin's support level: full, partial or none.</summary>
    public static string LevelWording(string level) => level switch
    {
        "full" or "complete" => "extensions.level.full",
        "partial" => "extensions.level.partial",
        "none" or "unsupported" => "extensions.level.none",
        _ => "extensions.level.unknown",
    };

    /// <summary>What a plugin names for the domains column: the first name and how many more.</summary>
    public static string DomainsText(Strings strings, IReadOnlyList<string> hostnames) => hostnames.Count switch
    {
        0 => "—",
        1 => hostnames[0],
        _ => strings.Format("extensions.plugin.domains_more", hostnames[0], hostnames.Count - 1),
    };

    /// <summary>A domain pattern as the list shows its kind.</summary>
    public static string DomainKind(Strings strings, ExtDomain domain) =>
        strings[domain.Exclude ? "extensions.domain.exclude" : "extensions.domain.decrypt"];

    /// <summary>The count of a result row: decrypted connections, or a dash for a domain that is excluded.</summary>
    public static string ResultText(Strings strings, ExtHostResult result) =>
        result.Failed > 0
            ? strings.Format("extensions.result.failed", result.Decrypted, result.Failed)
            : strings.Format("extensions.result.ok", result.Decrypted);

    /// <summary>The credentials as one line for the clipboard.</summary>
    public static string AuthLine(ExtLanAuth auth) => auth.Username + ":" + auth.Password;
}
