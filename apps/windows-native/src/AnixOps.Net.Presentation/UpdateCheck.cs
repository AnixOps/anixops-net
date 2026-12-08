using System.Text.Json;

namespace AnixOps.Net.Presentation;

/// <summary>What the update group of the settings shows.</summary>
public enum UpdateKind
{
    /// <summary>Nothing was checked yet: the group shows only the button.</summary>
    Idle,

    /// <summary>The core is reading the download page's information.</summary>
    Checking,

    /// <summary>The running version is the newest.</summary>
    Current,

    /// <summary>A newer version exists; <see cref="UpdateState.Page"/> is where to download it.</summary>
    Available,

    /// <summary>The check did not work; <see cref="UpdateState.Error"/> is the core's error.</summary>
    Failed,
}

/// <param name="Kind">Which of the states.</param>
/// <param name="Version">The newest version (<see cref="UpdateKind.Current"/>, <see cref="UpdateKind.Available"/>).</param>
/// <param name="Page">The download page, an address <see cref="UpdateCheck.AllowedPage"/> accepts.</param>
/// <param name="Error">The core's error, <c>update.&lt;kind&gt;: &lt;English&gt;</c>.</param>
public sealed record UpdateState(UpdateKind Kind, string Version = "", string Page = "", string Error = "");

/// <summary>
/// The settings window's group for the manual check for a newer version (设置 › 通用 › 关于), without a window: what the
/// core answers to <c>check_update</c> and the words for each state. The window checks only when the button is pressed
/// and never downloads: a newer version is shown with a button that opens the download page in the browser. The same as
/// the Linux window's apps/linux-native/src/settings_update.rs.
/// </summary>
public static class UpdateCheck
{
    /// <summary>The core's command.</summary>
    public const string Command = "check_update";

    private static readonly string[] Prefixes =
    [
        "https://github.com/AnixOps/anixops-net/releases/",
        "https://anixops.github.io/anixops-net/",
    ];

    /// <summary>Whether the window may open <paramref name="page"/>: the project's releases or its download page, as the core allows.</summary>
    public static bool AllowedPage(string? page) =>
        page is { Length: > 0 }
        && Prefixes.Any(prefix => page.StartsWith(prefix, StringComparison.Ordinal))
        && !page.Any(c => char.IsControl(c) || c == ' ' || c == '\\')
        && Uri.TryCreate(page, UriKind.Absolute, out var uri)
        && uri.Scheme == Uri.UriSchemeHttps;

    /// <summary>Reads the core's answer: the newest version and whether it is newer than the running one.</summary>
    public static UpdateState Read(JsonElement answer)
    {
        if (answer.ValueKind != JsonValueKind.Object
            || !answer.TryGetProperty("latest", out var latest) || latest.ValueKind != JsonValueKind.String
            || latest.GetString() is not { Length: > 0 } version
            || !answer.TryGetProperty("newer", out var newer)
            || newer.ValueKind is not (JsonValueKind.True or JsonValueKind.False))
        {
            return new UpdateState(UpdateKind.Failed, Error: "update.invalid");
        }
        if (newer.ValueKind == JsonValueKind.False)
        {
            return new UpdateState(UpdateKind.Current, version);
        }
        var page = answer.TryGetProperty("downloadPage", out var downloadPage) && downloadPage.ValueKind == JsonValueKind.String
            ? downloadPage.GetString()
            : null;
        return AllowedPage(page)
            ? new UpdateState(UpdateKind.Available, version, page!)
            : new UpdateState(UpdateKind.Failed, Error: "update.invalid");
    }

    /// <summary>The wording id of the reason in the core's error: the kind it names before the colon.</summary>
    public static string ReasonWording(string error) => error.Split(':')[0] switch
    {
        "update.timeout" => "settings.update.reason.timeout",
        "update.server" => "settings.update.reason.server",
        "update.invalid" => "settings.update.reason.invalid",
        "update.too_large" => "settings.update.reason.too_large",
        _ => "settings.update.reason.unreachable",
    };

    /// <summary>The line the update group shows for a state; empty while nothing was checked.</summary>
    public static string Words(Strings strings, UpdateState state) => state.Kind switch
    {
        UpdateKind.Checking => strings["settings.update.checking"],
        UpdateKind.Current => strings.Format("settings.update.current", state.Version),
        UpdateKind.Available => strings.Format("settings.update.available", state.Version),
        UpdateKind.Failed => strings.Format("settings.update.failed", strings[ReasonWording(state.Error)]),
        _ => "",
    };
}
