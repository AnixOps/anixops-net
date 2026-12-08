using System.Text.Json;
using AnixOps.Net.Ipc;

namespace AnixOps.Net.Presentation;

/// <summary>The persistent notice for a core service of another version than the window.</summary>
/// <param name="Title">What is wrong, in a line.</param>
/// <param name="Message">The two versions and how to fix it.</param>
public sealed record CoreNotice(string Title, string Message);

/// <summary>
/// Whether the core service is the version of this window, and how a failed command is worded. A window can reach a service
/// of another version (an installed service, a portable window next to it); what is left undone then must not be silent.
/// </summary>
public static class CoreCompat
{
    /// <summary>
    /// The core's version is not the window's. Compared exactly, a pre-release suffix included: the service reports its package
    /// version, so any difference means another build. An unknown core version (not connected) is no mismatch.
    /// </summary>
    public static bool Mismatch(string appVersion, string? coreVersion) =>
        !string.IsNullOrWhiteSpace(coreVersion) && !string.Equals(appVersion, coreVersion, StringComparison.Ordinal);

    /// <summary>The line of the status bar for a connected core, marked when its version is not the window's.</summary>
    public static string ConnectedText(Strings strings, string appVersion, string? coreVersion) =>
        Mismatch(appVersion, coreVersion)
            ? strings.Format("core.connected_mismatch", coreVersion!, appVersion)
            : strings.Format("core.connected", coreVersion ?? "");

    /// <summary>The notice for the Windows window, or null while the versions agree.</summary>
    public static CoreNotice? WindowsNotice(Strings strings, string appVersion, string? coreVersion) =>
        Mismatch(appVersion, coreVersion)
            ? new CoreNotice(strings["core.mismatch.title"], strings.Format("core.mismatch.body.windows", coreVersion!, appVersion))
            : null;

    /// <summary>
    /// Whether an exception is what a question to the core can end in: a refusal, a lost or slow channel, and an answer that
    /// does not have the shape this window reads (a core of another version). Anything else is a defect and is not caught.
    /// </summary>
    public static bool Caught(Exception error) =>
        error is RefusedException or IOException or TimeoutException or OperationCanceledException or ObjectDisposedException
            or JsonException or InvalidOperationException or KeyNotFoundException or FormatException;

    /// <summary>Whether the core did not know the command: it is older than the window, or built without the feature.</summary>
    public static bool IsUnknownCommand(Exception error) =>
        error is RefusedException refused && refused.Message.StartsWith("unknown command", StringComparison.Ordinal);

    /// <summary>
    /// Whether a failed question is worth telling: a refusal or an answer of another shape stands until the core changes, while a
    /// lost or slow channel is said by the link itself and asked again.
    /// </summary>
    public static bool Standing(Exception error) =>
        error is RefusedException or JsonException or InvalidOperationException or KeyNotFoundException or FormatException;

    /// <summary>
    /// Whether a failed question can only be a core of another version: it does not know the command, or its answer is not in the
    /// shape this window reads. Another refusal is the core's own reason (a feature it was built without) and is not this.
    /// </summary>
    public static bool Incompatible(Exception error) =>
        IsUnknownCommand(error) || (Standing(error) && error is not RefusedException);

    /// <summary>What a failed question says to the person, with nothing before it: for a line that has its own lead-in.</summary>
    public static string Reason(Strings strings, Exception error) => error switch
    {
        RefusedException refused when IsUnknownCommand(refused) => strings["core.failure.unsupported"],
        RefusedException refused => refused.Message,
        TimeoutException or OperationCanceledException => strings["core.failure.timeout"],
        IOException or ObjectDisposedException => strings["core.failure.closed"],
        _ => strings["core.failure.unreadable"],
    };

    /// <summary>What a failed question says to the person, for a failure line of its own.</summary>
    public static string Describe(Strings strings, Exception error)
    {
        if (error is RefusedException refused && !IsUnknownCommand(refused))
        {
            return strings.Format("core.failure", refused.Message);
        }
        return Reason(strings, error);
    }
}
