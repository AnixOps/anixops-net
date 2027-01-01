using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>The two ways the app is used.</summary>
public enum AppMode
{
    /// <summary>Subscriptions, nodes and routing rules, for everyday browsing.</summary>
    Proxy,

    /// <summary>Capture, HTTPS decryption, rewrites and replay.</summary>
    Debug,
}

/// <summary>
/// How the app is used (proxy or network debugging) and what the first start settled (the user agreement, the mode),
/// without any window. The same two things the Apple apps keep and the Linux window keeps (apps/linux-native/src/app_mode.rs,
/// docs/debug-mode.md): the choice is the window's own and is kept in <c>app.json</c> beside <c>ui.json</c>, so a window that is
/// started again opens as it was left. The mode decides which pages the sidebar offers and where the window opens
/// (<see cref="Offers"/>, <see cref="Home"/>); the core does not know it, both modes use the same engine.
/// </summary>
/// <param name="Mode">The mode chosen; null until the user chose (or an earlier user of this account is recognised).</param>
/// <param name="Terms">The version of the user agreement that was agreed to.</param>
public sealed record AppPrefs(AppMode? Mode, int? Terms)
{
    /// <summary>The version of the user agreement the user agreed to; a newer text asks again.</summary>
    public const int TermsVersion = 1;

    /// <summary>The variable that names another file for these settings (tests, so that they leave the user's alone).</summary>
    public const string PathVariable = "ANIXOPS_NET_APP_PREFS";

    public static readonly AppPrefs Default = new(null, null);

    /// <summary>The modes in the order the pop-up offers them.</summary>
    public static readonly IReadOnlyList<AppMode> Modes = [AppMode.Proxy, AppMode.Debug];

    public static string Id(AppMode mode) => mode == AppMode.Debug ? "debug" : "proxy";

    public static AppMode? FromId(string? id) => id switch
    {
        "proxy" => AppMode.Proxy,
        "debug" => AppMode.Debug,
        _ => null,
    };

    /// <summary>The wording id of a mode's name.</summary>
    public static string Wording(AppMode mode) => mode == AppMode.Debug ? "settings.mode.debug" : "settings.mode.proxy";

    /// <summary>Whether the sidebar offers a section in a mode. The page that is open stays, so that a change of mode never
    /// leaves the window on a page without an entry.</summary>
    public static bool Offers(AppMode mode, string section, bool current) =>
        mode == AppMode.Proxy
        || current
        || section is Sections.Requests or Sections.Extensions or Sections.Proxies or Sections.Rules or Sections.Mesh;

    /// <summary>The wording id of a section's name in a mode: the extensions are "Rewrite" in debug mode.</summary>
    public static string Title(AppMode mode, Section section) =>
        mode == AppMode.Debug && section.Id == Sections.Extensions ? "nav.rewrite" : section.Title;

    /// <summary>The page the window opens on when the user did not ask for one.</summary>
    public static string Home(AppMode mode) => mode == AppMode.Debug ? Sections.Requests : Sections.Overview;

    /// <summary>
    /// Whether the window asks for the user agreement and the mode on this start: on a person's own start only. A window that is
    /// pointed at a core of its own (<c>--pipe</c>) is a test's and is not asked; <c>--first-run show</c> asks anyway.
    /// </summary>
    public static bool AsksOnStart(bool pipeGiven, bool? forced) => forced ?? !pipeGiven;

    /// <summary>The mode in use: the proxy until another is chosen.</summary>
    public AppMode ModeInUse => Mode ?? AppMode.Proxy;

    /// <summary>Whether the user agreement is still to be agreed to.</summary>
    public bool NeedsTerms => Terms is null || Terms < TermsVersion;

    /// <summary>Whether the mode is still to be chosen.</summary>
    public bool NeedsMode => Mode is null;

    /// <summary>Someone who used the app before there were modes keeps the proxy and is not asked which mode they want.</summary>
    public AppPrefs SettleExisting(bool usedBefore) => Mode is null && usedBefore ? this with { Mode = AppMode.Proxy } : this;

    /// <summary>%LOCALAPPDATA%\AnixOpsNet\app.json, or the file the variable names.</summary>
    public static string? DefaultPath()
    {
        if (Environment.GetEnvironmentVariable(PathVariable) is { Length: > 0 } named)
        {
            return named;
        }
        var folder = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return string.IsNullOrEmpty(folder) ? null : Path.Combine(folder, "AnixOpsNet", "app.json");
    }

    /// <summary>What was saved; nothing chosen when nothing was or the file does not read.</summary>
    public static AppPrefs Load(string? path)
    {
        try
        {
            return path is not null && File.Exists(path) ? Parse(File.ReadAllBytes(path)) : Default;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            return Default;
        }
    }

    public static AppPrefs Parse(ReadOnlySpan<byte> bytes)
    {
        try
        {
            using var document = JsonDocument.Parse(bytes.ToArray());
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
            {
                return Default;
            }
            var mode = root.TryGetProperty("mode", out var m) && m.ValueKind == JsonValueKind.String ? FromId(m.GetString()) : null;
            int? terms = root.TryGetProperty("terms", out var t) && t.ValueKind == JsonValueKind.Number && t.TryGetInt32(out var version) && version >= 0
                ? version
                : null;
            return new AppPrefs(mode, terms);
        }
        catch (JsonException)
        {
            return Default;
        }
    }

    public string ToJson() => new JsonObject
    {
        ["mode"] = Mode is { } mode ? Id(mode) : null,
        ["terms"] = Terms,
    }.ToJsonString();

    public void Save(string? path)
    {
        if (path is null)
        {
            return;
        }
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        File.WriteAllText(path, ToJson());
    }
}
