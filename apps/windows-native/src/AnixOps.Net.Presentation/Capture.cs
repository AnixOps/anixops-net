using System.Globalization;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace AnixOps.Net.Presentation;

/// <summary>Reads what the core answers, member by member, without failing on what is missing.</summary>
public static class J
{
    public static JsonElement? Member(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var member) ? member : null;

    public static string Text(JsonElement value, string name, string fallback = "") =>
        Member(value, name) is { ValueKind: JsonValueKind.String } text ? text.GetString() ?? fallback : fallback;

    public static long Number(JsonElement value, string name, long fallback = 0) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetInt64(out var whole) ? whole : fallback;

    public static long? MaybeNumber(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Number } number && number.TryGetInt64(out var whole) ? whole : null;

    public static bool Flag(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.True };

    public static IEnumerable<JsonElement> Items(JsonElement value, string name) =>
        Member(value, name) is { ValueKind: JsonValueKind.Array } items ? items.EnumerateArray() : [];

    public static JsonElement ToElement(JsonNode node) => JsonSerializer.SerializeToElement(node);

    public static JsonNode? ToNode(JsonElement element) => element.ValueKind == JsonValueKind.Undefined ? null : JsonNode.Parse(element.GetRawText());

    /// <summary>Time in Unix milliseconds as the local clock shows it.</summary>
    public static string Clock(long milliseconds) =>
        DateTimeOffset.FromUnixTimeMilliseconds(milliseconds).ToLocalTime().ToString("HH:mm:ss", CultureInfo.InvariantCulture);

    public static string Stamp(long milliseconds) =>
        DateTimeOffset.FromUnixTimeMilliseconds(milliseconds).ToLocalTime().ToString("yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture);
}

/// <summary>The commands of the capture and the arguments they take. Window commands to the engine go through <c>runtime_control</c>.</summary>
public static class CaptureCommands
{
    public const string Control = "runtime_control";

    /// <summary>A <c>runtime_control</c> request: <c>{ "request": { "cmd": ..., ... } }</c>.</summary>
    public static JsonElement Request(string cmd, params (string Name, JsonNode? Value)[] fields)
    {
        var request = new JsonObject { ["cmd"] = cmd };
        foreach (var (name, value) in fields)
        {
            request[name] = value;
        }
        return J.ToElement(new JsonObject { ["request"] = request });
    }

    /// <summary>Arguments of a command that is not an engine request.</summary>
    public static JsonElement Args(params (string Name, JsonNode? Value)[] fields)
    {
        var args = new JsonObject();
        foreach (var (name, value) in fields)
        {
            args[name] = value;
        }
        return J.ToElement(args);
    }

    public static JsonNode? V(string? text) => text is null ? null : JsonValue.Create(text);

    public static JsonNode? V(long number) => JsonValue.Create(number);

    public static JsonNode? V(bool flag) => JsonValue.Create(flag);
}

/// <summary>The capture's state: <c>capture</c>, <c>set_capture</c> and <c>clear_capture</c> answer with it.</summary>
public sealed record CaptureStatus(bool Enabled, long Used, long Budget, long Connections)
{
    public static CaptureStatus Read(JsonElement answer) => new(
        J.Flag(answer, "enabled"),
        J.Number(answer, "used_bytes"),
        J.Number(answer, "max_total_bytes"),
        J.Number(answer, "connections"));
}

/// <summary>
/// What the capture row allows. Capture belongs to the running engine: while its status cannot be read (no engine, no service),
/// the switch and everything that needs captured traffic wait, and the caption says so.
/// </summary>
public sealed record CaptureControls(bool SwitchEnabled, bool ClearEnabled, bool ExportEnabled, bool SaveEnabled, string? CaptionKey)
{
    /// <summary>The key of the caption while the status cannot be read.</summary>
    public const string IdleKey = "activity.capture.idle";

    public static CaptureControls For(CaptureStatus? status) => status is null
        ? new CaptureControls(false, false, false, false, IdleKey)
        : new CaptureControls(true, status.Connections > 0 || status.Used > 0, status.Connections > 0, status.Connections > 0, null);
}

/// <summary>One header line.</summary>
public sealed record Header(string Name, string Value);

/// <summary>The first bytes of a body and how long it was.</summary>
public sealed record BodyData(long Size, bool Truncated, byte[] Bytes);

/// <summary>One side of an exchange.</summary>
public sealed record Side(IReadOnlyList<Header> Headers, BodyData Body)
{
    public string? HeaderValue(string name) =>
        Headers.FirstOrDefault(header => string.Equals(header.Name, name, StringComparison.OrdinalIgnoreCase))?.Value;
}

/// <summary>One server-sent event or WebSocket message.</summary>
public sealed record StreamMessage(long Index, long AtMs, bool Up, string Kind, string? Label, long Size, string Text);

/// <summary>One decrypted HTTP request and its response, as <c>capture_exchange</c> answers.</summary>
public sealed record Exchange(
    long StartedMs,
    long? EndedMs,
    string Method,
    string Url,
    int? Status,
    string? Note,
    bool InProgress,
    Side Request,
    Side Response,
    long MessagesSeen,
    IReadOnlyList<StreamMessage> Messages);

/// <summary>One HTTP/2 frame header.</summary>
public sealed record H2Frame(long Index, long AtMs, string Link, bool Up, string Type, string Flags, long Stream, long Length, string? Error, long? Value);

/// <summary>Bytes of one connection in one direction.</summary>
public sealed record Chunk(bool Up, long AtMs, byte[] Data);

/// <summary>One of a connection's exchanges, in short.</summary>
public sealed record ExchangeLine(long Index, string Method, string Url, int? Status);

/// <summary>What the capture kept of one connection.</summary>
public sealed record ConnectionCapture(long Id, string Network, bool Decrypted, long UpSeen, long DownSeen, IReadOnlyList<Chunk> Chunks, IReadOnlyList<ExchangeLine> Http, bool Truncated = false);

/// <summary>What capture keeps of each connection and direction (<c>capture_limit</c>), and the choices.</summary>
public sealed record CaptureLimit(long Bytes, IReadOnlyList<long> Options)
{
    public const string Command = "capture_limit";
    public const string SetCommand = "set_capture_limit";

    public static CaptureLimit Read(JsonElement answer) => new(
        J.Number(answer, "bytes"),
        J.Items(answer, "options").Select(option => option.GetInt64()).ToList());

    /// <summary><c>64 KiB</c>, <c>1 MiB</c>.</summary>
    public static string Label(long bytes) =>
        bytes >= 1024 * 1024 ? $"{bytes / (1024 * 1024)} MiB" : $"{bytes / 1024} KiB";
}

/// <summary>One saved capture session.</summary>
public sealed record SavedSession(string Id, string? Name, long SavedAtMs, long Size, long? Requests, bool Unreadable);

/// <summary>One line of the app's log.</summary>
public sealed record LogLine(long TimeMs, string Module, string Level, string Message);

/// <summary>Reads the engine's capture answers.</summary>
public static class CaptureRead
{
    private static IReadOnlyList<Header> Headers(JsonElement message)
    {
        var found = new List<Header>();
        foreach (var line in J.Items(message, "headers"))
        {
            if (line.ValueKind == JsonValueKind.Array && line.GetArrayLength() >= 2)
            {
                found.Add(new Header(line[0].GetString() ?? "", line[1].GetString() ?? ""));
            }
        }
        return found;
    }

    private static byte[] Bytes(string? base64)
    {
        try
        {
            return string.IsNullOrEmpty(base64) ? [] : Convert.FromBase64String(base64);
        }
        catch (FormatException)
        {
            return [];
        }
    }

    private static Side ReadSide(JsonElement exchange, string name)
    {
        var message = J.Member(exchange, name) ?? default;
        var body = J.Member(message, "body") ?? default;
        return new Side(Headers(message), new BodyData(J.Number(body, "size"), J.Flag(body, "truncated"), Bytes(J.Text(body, "data_base64"))));
    }

    /// <summary>The exchange of a <c>capture_exchange</c> answer, or null when it is no longer kept.</summary>
    public static Exchange? ReadExchange(JsonElement answer)
    {
        if (J.Member(answer, "exchange") is not { ValueKind: JsonValueKind.Object } exchange)
        {
            return null;
        }
        return ReadExchangeBody(exchange);
    }

    public static Exchange ReadExchangeBody(JsonElement exchange)
    {
        var messages = new List<StreamMessage>();
        long seen = 0;
        if (J.Member(exchange, "messages") is { ValueKind: JsonValueKind.Object } stream)
        {
            seen = J.Number(stream, "seen");
            foreach (var item in J.Items(stream, "kept"))
            {
                messages.Add(new StreamMessage(
                    J.Number(item, "index"),
                    J.Number(item, "at_ms"),
                    J.Text(item, "dir") == "up",
                    J.Text(item, "kind"),
                    J.Member(item, "label") is { ValueKind: JsonValueKind.String } label ? label.GetString() : null,
                    J.Number(item, "size"),
                    J.Text(item, "text")));
            }
        }
        return new Exchange(
            J.Number(exchange, "started_at_ms"),
            J.MaybeNumber(exchange, "ended_at_ms"),
            J.Text(exchange, "method"),
            J.Text(exchange, "url"),
            J.MaybeNumber(exchange, "status") is { } status ? (int)status : null,
            J.Member(exchange, "note") is { ValueKind: JsonValueKind.String } note ? note.GetString() : null,
            J.Text(exchange, "state") == "in_progress",
            ReadSide(exchange, "request"),
            ReadSide(exchange, "response"),
            seen,
            messages);
    }

    public static IReadOnlyList<H2Frame> ReadFrames(JsonElement answer)
    {
        var frames = new List<H2Frame>();
        if (J.Member(answer, "h2_frames") is not { ValueKind: JsonValueKind.Object } block)
        {
            return frames;
        }
        foreach (var item in J.Items(block, "frames"))
        {
            var flags = string.Join('|', J.Items(item, "flag_names").Select(flag => flag.GetString() ?? ""));
            frames.Add(new H2Frame(
                J.Number(item, "index"),
                J.Number(item, "at_ms"),
                J.Text(item, "link"),
                J.Text(item, "dir") == "up",
                J.Text(item, "type"),
                flags,
                J.Number(item, "stream"),
                J.Number(item, "length"),
                J.Member(item, "error") is { ValueKind: JsonValueKind.String } error ? error.GetString() : null,
                J.MaybeNumber(item, "value")));
        }
        return frames;
    }

    public static ConnectionCapture? ReadConnection(JsonElement answer)
    {
        if (J.Member(answer, "capture") is not { ValueKind: JsonValueKind.Object } capture)
        {
            return null;
        }
        var chunks = J.Items(capture, "chunks")
            .Select(chunk => new Chunk(J.Text(chunk, "dir") == "up", J.Number(chunk, "at_ms"), Bytes(J.Text(chunk, "data_base64"))))
            .ToList();
        var http = new List<ExchangeLine>();
        var index = 0;
        foreach (var item in J.Items(capture, "http"))
        {
            http.Add(new ExchangeLine(index++, J.Text(item, "method"), J.Text(item, "url"), J.MaybeNumber(item, "status") is { } status ? (int)status : null));
        }
        var up = J.Member(capture, "upload") ?? default;
        var down = J.Member(capture, "download") ?? default;
        return new ConnectionCapture(
            J.Number(capture, "id"),
            J.Text(capture, "network"),
            J.Flag(capture, "decrypted"),
            J.Number(up, "seen"),
            J.Number(down, "seen"),
            chunks,
            http,
            // A decrypted connection keeps its requests instead of its bytes: nothing is cut off by the limit.
            !J.Flag(capture, "decrypted") && (J.Flag(up, "truncated") || J.Flag(down, "truncated")));
    }

    public static IReadOnlyList<SavedSession> ReadSessions(JsonElement answer) =>
        J.Items(answer, "sessions")
            .Select(item => new SavedSession(
                J.Text(item, "session"),
                J.Member(item, "name") is { ValueKind: JsonValueKind.String } name ? name.GetString() : null,
                J.Number(item, "saved_at_ms"),
                J.Number(item, "size"),
                J.MaybeNumber(item, "requests"),
                J.Flag(item, "unreadable")))
            .Where(session => session.Id.Length > 0)
            .ToList();

    public static IReadOnlyList<LogLine> ReadLogs(JsonElement answer) =>
        (answer.ValueKind == JsonValueKind.Array ? answer.EnumerateArray() : [])
            .Select(item => new LogLine(J.Number(item, "timeMs"), J.Text(item, "module"), J.Text(item, "level"), J.Text(item, "message")))
            .ToList();
}

/// <summary>How a body is shown: bytes to text.</summary>
public static class BodyText
{
    public enum Mode
    {
        Pretty,
        Raw,
        Hex,
    }

    /// <summary>Whether the bytes read as text (valid UTF-8 without control characters but line breaks and tabs).</summary>
    public static bool IsText(byte[] bytes)
    {
        if (bytes.Length == 0)
        {
            return true;
        }
        string text;
        try
        {
            text = new UTF8Encoding(false, true).GetString(bytes, 0, Math.Min(bytes.Length, 4096));
        }
        catch (ArgumentException)
        {
            // A cut in the middle of a character at 4096 is not binary: only a whole body that fails counts.
            return bytes.Length > 4096 && IsText(bytes[..4090]);
        }
        return !text.Any(character => char.IsControl(character) && character is not ('\n' or '\r' or '\t'));
    }

    /// <summary>The text of the body, formatted when it is JSON.</summary>
    public static string Pretty(byte[] bytes)
    {
        var text = Encoding.UTF8.GetString(bytes);
        try
        {
            using var document = JsonDocument.Parse(text);
            return JsonSerializer.Serialize(document.RootElement, new JsonSerializerOptions { WriteIndented = true, Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping });
        }
        catch (JsonException)
        {
            return text;
        }
    }

    public static string Raw(byte[] bytes) => Encoding.UTF8.GetString(bytes);

    /// <summary>Sixteen bytes a line: offset, hex, text.</summary>
    public static string Hex(byte[] bytes, int most = 64 * 1024)
    {
        var shown = Math.Min(bytes.Length, most);
        var builder = new StringBuilder(shown * 4);
        for (var offset = 0; offset < shown; offset += 16)
        {
            builder.Append(offset.ToString("x8", CultureInfo.InvariantCulture)).Append("  ");
            var ascii = new StringBuilder(16);
            for (var index = 0; index < 16; index++)
            {
                if (offset + index < shown)
                {
                    var value = bytes[offset + index];
                    builder.Append(value.ToString("x2", CultureInfo.InvariantCulture)).Append(' ');
                    ascii.Append(value is >= 0x20 and < 0x7f ? (char)value : '.');
                }
                else
                {
                    builder.Append("   ");
                }
            }
            builder.Append(' ').Append(ascii).Append('\n');
        }
        return builder.ToString();
    }

    /// <summary>The body in a mode; a body that is not text is shown as hex whatever the mode.</summary>
    public static string Show(byte[] bytes, Mode mode) => mode switch
    {
        Mode.Hex => Hex(bytes),
        _ when !IsText(bytes) => Hex(bytes),
        Mode.Pretty => Pretty(bytes),
        _ => Raw(bytes),
    };
}

/// <summary>The sorting and quick filters of the request list, and the engine's filter text, by the core's own <c>view.</c> commands.</summary>
public static class RequestView
{
    public static readonly string[] QuickIds = ["errors", "json", "images", "h2", "large"];

    /// <summary>The sorting columns, as <c>view.request_rows</c> names them.</summary>
    public static readonly string[] Columns = ["seq", "status", "host", "path", "size", "duration"];

    public static JsonElement CombineArgs(IEnumerable<string> quick, string typed) => CaptureCommands.Args(
        ("quick", new JsonArray(quick.Select(id => (JsonNode?)JsonValue.Create(id)).ToArray())),
        ("typed", CaptureCommands.V(typed)));

    /// <summary>Whether a row belongs to a scope of the segmented control: all, active, ended or failed.</summary>
    public static bool InScope(RequestRow row, string scope) => scope switch
    {
        "active" => row.Pending,
        "ended" => !row.Pending,
        "failed" => row.Tone == "danger",
        _ => true,
    };
}

/// <summary>
/// The request list kept in step with the engine. Each poll asks <c>capture_requests</c> for what changed, has the core's
/// <c>view.merge_requests</c> fold it into the rows kept here, and <c>view.request_rows</c> puts them in the order of the
/// column and adds each row's path and tone.
/// </summary>
public sealed class RequestFeed
{
    private const int Page = 500;
    private JsonArray rows = [];
    private ulong? nextRev;
    private ulong nextSeq;

    /// <summary>The 0-based place the engine's filter parser stopped at, or null.</summary>
    public int? InvalidAt { get; private set; }

    /// <summary>Forgets what was read, as a new filter does.</summary>
    public void Reset()
    {
        rows = [];
        nextRev = null;
        nextSeq = 0;
        InvalidAt = null;
    }

    /// <summary>One poll. Returns the rows to show when something changed (or <paramref name="force"/>), else null.</summary>
    public async Task<IReadOnlyList<RequestRow>?> PollAsync(
        Func<string, JsonElement, Task<JsonElement>> ask,
        string filter,
        string by,
        bool descending,
        bool force)
    {
        var fields = new List<(string, JsonNode?)>
        {
            ("since_seq", CaptureCommands.V((long)nextSeq)),
            ("limit", CaptureCommands.V(Page)),
        };
        if (nextRev is { } rev)
        {
            fields.Add(("since_rev", CaptureCommands.V((long)rev)));
        }
        if (filter.Length > 0)
        {
            fields.Add(("filter", CaptureCommands.V(filter)));
        }
        var answer = await ask(CaptureCommands.Control, CaptureCommands.Request("capture_requests", [.. fields]));
        var error = J.Member(answer, "error");
        if (error is { ValueKind: JsonValueKind.Object } failure)
        {
            InvalidAt = (int)J.Number(failure, "at");
            return null;
        }
        InvalidAt = null;
        var fresh = J.Member(answer, "requests") is { ValueKind: JsonValueKind.Array } list && list.GetArrayLength() > 0;
        var dropped = J.Number(answer, "dropped_before_seq") > 0;
        var changed = fresh || dropped || force;
        if (fresh || dropped)
        {
            var merged = await ask("view.merge_requests", CaptureCommands.Args(("rows", rows.DeepClone()), ("answer", J.ToNode(answer))));
            rows = JsonNode.Parse(merged.GetRawText())?.AsArray() ?? [];
        }
        // The next read starts after the newest change (kernels with revisions) or the newest request (older ones).
        var lastRev = J.MaybeNumber(answer, "last_rev");
        if (lastRev is not null)
        {
            var next = await ask("view.next_rev", CaptureCommands.Args(
                ("current", nextRev is { } known ? CaptureCommands.V((long)known) : null),
                ("answer", J.ToNode(answer)),
                ("page", CaptureCommands.V(Page))));
            nextRev = next.ValueKind == JsonValueKind.Number && next.TryGetUInt64(out var value) ? value : nextRev;
        }
        else
        {
            var next = await ask("view.next_since", CaptureCommands.Args(
                ("rows", rows.DeepClone()),
                ("lastSeq", CaptureCommands.V(J.Number(answer, "last_seq")))));
            nextSeq = next.ValueKind == JsonValueKind.Number && next.TryGetUInt64(out var value) ? value : nextSeq;
        }
        if (!changed)
        {
            return null;
        }
        var sorted = await ask("view.request_rows", CaptureCommands.Args(
            ("rows", rows.DeepClone()),
            ("by", CaptureCommands.V(by)),
            ("descending", CaptureCommands.V(descending))));
        return sorted.ValueKind == JsonValueKind.Array
            ? sorted.EnumerateArray().Select(RequestRow.FromJson).ToList()
            : [];
    }
}
