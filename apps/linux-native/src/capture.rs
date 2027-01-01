//! The packet capture without GTK: what the core's capture, log and statistics answers say, read into what the
//! activity and requests pages show.
//!
//! The engine's answers are read member by member and what is missing reads as empty, so that a core that
//! knows less (an older kernel) never stops a page. The merging, ordering and filtering of the request list is
//! the core's own (`view.merge_requests`, `view.request_rows`, `view.combine_filter`): every window gets the
//! same list. What this module does is turn the rows and the details into words and numbers.

use serde_json::{json, Value};

use crate::overview::size;

/// The command that carries a request to the engine.
pub const CONTROL: &str = "runtime_control";

/// What capture keeps of each connection and direction: the saved choice and the change of it.
pub const LIMIT: &str = "capture_limit";
pub const SET_LIMIT: &str = "set_capture_limit";

/// The choices before the daemon has listed them.
pub const LIMITS: [u64; 4] = [64 * 1024, 256 * 1024, 1024 * 1024, 4 * 1024 * 1024];

/// `64 KiB`, `1 MiB`.
pub fn limit_label(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{} MiB", bytes / (1024 * 1024))
    } else {
        format!("{} KiB", bytes / 1024)
    }
}

/// The saved limit and the choices of a `capture_limit` answer.
pub fn read_limit(answer: &Value) -> (u64, Vec<u64>) {
    let options: Vec<u64> = items(answer, "options")
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    let options = if options.is_empty() {
        LIMITS.to_vec()
    } else {
        options
    };
    (number(answer, "bytes").max(0) as u64, options)
}

/// The quick filters, by the ids `view.combine_filter` knows.
pub const QUICK: [&str; 5] = ["errors", "json", "images", "h2", "large"];

/// The columns of the list that it can be ordered by, by the ids `view.request_rows` knows.
pub const COLUMNS: [&str; 6] = ["seq", "status", "host", "path", "size", "duration"];

/// The arguments of `runtime_control` for the engine request `cmd` with `fields`.
pub fn request(cmd: &str, fields: &[(&str, Value)]) -> Value {
    let mut request = json!({ "cmd": cmd });
    for (name, value) in fields {
        request[*name] = value.clone();
    }
    json!({ "request": request })
}

fn text(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn number(value: &Value, name: &str) -> i64 {
    value.get(name).and_then(Value::as_i64).unwrap_or(0)
}

fn maybe(value: &Value, name: &str) -> Option<i64> {
    value.get(name).and_then(Value::as_i64)
}

fn flag(value: &Value, name: &str) -> bool {
    value.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn items<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The capture's state: what `capture`, `set_capture` and `clear_capture` answer with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub enabled: bool,
    pub used: u64,
    pub budget: u64,
    pub connections: u64,
}

impl Status {
    pub fn read(answer: &Value) -> Self {
        Self {
            enabled: flag(answer, "enabled"),
            used: number(answer, "used_bytes").max(0) as u64,
            budget: number(answer, "max_total_bytes").max(0) as u64,
            connections: number(answer, "connections").max(0) as u64,
        }
    }
}

/// One line of the request list, from a row of `view.request_rows`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub connection: u64,
    pub index: u64,
    pub seq: u64,
    pub method: String,
    pub status: Option<i64>,
    pub host: String,
    pub path: String,
    pub url: String,
    pub kind: String,
    pub size: u64,
    pub duration_ms: Option<i64>,
    pub tone: String,
    pub version: String,
    pub started_ms: i64,
}

impl Row {
    pub fn read(row: &Value) -> Self {
        let started = number(row, "started_at_ms");
        Self {
            connection: number(row, "connection_id").max(0) as u64,
            index: number(row, "index").max(0) as u64,
            seq: number(row, "seq").max(0) as u64,
            method: text(row, "method"),
            status: maybe(row, "status"),
            host: text(row, "host"),
            path: text(row, "path"),
            url: text(row, "url"),
            kind: kind(&text(row, "response_content_type")),
            size: number(row, "response_size").max(0) as u64,
            duration_ms: maybe(row, "ended_at_ms").map(|ended| (ended - started).max(0)),
            tone: {
                let tone = text(row, "tone");
                if tone.is_empty() {
                    "neutral".to_owned()
                } else {
                    tone
                }
            },
            version: text(row, "http_version"),
            started_ms: started,
        }
    }

    /// Whether the response is still on its way.
    pub fn pending(&self) -> bool {
        self.tone == "pending"
    }

    pub fn same_request(&self, other: &Row) -> bool {
        self.connection == other.connection && self.index == other.index
    }

    pub fn status_text(&self) -> String {
        self.status
            .map_or_else(|| "…".to_owned(), |status| status.to_string())
    }

    pub fn duration_text(&self) -> String {
        match self.duration_ms {
            Some(ms) => duration(ms),
            None => "…".to_owned(),
        }
    }

    pub fn size_text(&self) -> String {
        size(self.size)
    }

    /// The row as one sentence, for assistive technology.
    pub fn sentence(&self) -> String {
        format!(
            "{} {} {}{}",
            self.method,
            self.status_text(),
            self.host,
            self.path
        )
    }

    /// Whether the row belongs to a scope of the segmented control: `all`, `active`, `ended` or `failed`.
    pub fn in_scope(&self, scope: &str) -> bool {
        match scope {
            "active" => self.pending(),
            "ended" => !self.pending(),
            "failed" => self.tone == "danger",
            _ => true,
        }
    }
}

/// A short kind of a body from its Content-Type.
pub fn kind(content_type: &str) -> String {
    let media = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let kind = if media.is_empty() {
        ""
    } else if media.contains("json") {
        "json"
    } else if media.contains("html") {
        "html"
    } else if media.contains("xml") {
        "xml"
    } else if media.contains("javascript") {
        "js"
    } else if media == "text/css" {
        "css"
    } else if media.starts_with("image/") {
        "image"
    } else if media.starts_with("video/") || media.starts_with("audio/") {
        "media"
    } else if media.starts_with("text/") {
        "text"
    } else {
        "other"
    };
    kind.to_owned()
}

/// A duration: `85 ms`, `1.20 s`.
pub fn duration(milliseconds: i64) -> String {
    if milliseconds < 1000 {
        format!("{milliseconds} ms")
    } else {
        format!("{:.2} s", milliseconds as f64 / 1000.0)
    }
}

/// A time in Unix milliseconds as hours, minutes and seconds in UTC; the window shows the local clock with
/// [`clock_local`].
pub fn clock(ms: i64) -> String {
    let seconds = ms.div_euclid(1000).rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// A time in Unix milliseconds on the local clock, `HH:MM:SS`, by the offset in seconds east of UTC.
pub fn clock_local(ms: i64, offset: i64) -> String {
    clock(ms + offset * 1000)
}

/// The arguments of `view.combine_filter`.
pub fn combine_args(quick: &[&str], typed: &str) -> Value {
    json!({ "quick": quick, "typed": typed })
}

/// One header line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub value: String,
}

/// The first bytes of a body and how long it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub size: u64,
    pub truncated: bool,
    pub bytes: Vec<u8>,
}

/// One side of an exchange.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub headers: Vec<Header>,
    pub body: Body,
}

impl Side {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map(|header| header.value.as_str())
    }

    fn read(exchange: &Value, name: &str) -> Self {
        let message = exchange.get(name).cloned().unwrap_or(Value::Null);
        let headers = items(&message, "headers")
            .iter()
            .filter_map(|line| {
                let pair = line.as_array()?;
                Some(Header {
                    name: pair.first()?.as_str()?.to_owned(),
                    value: pair.get(1)?.as_str()?.to_owned(),
                })
            })
            .collect();
        let body = message.get("body").cloned().unwrap_or(Value::Null);
        Self {
            headers,
            body: Body {
                size: number(&body, "size").max(0) as u64,
                truncated: flag(&body, "truncated"),
                bytes: decode_base64(&text(&body, "data_base64")),
            },
        }
    }
}

/// One server-sent event or WebSocket message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub at_ms: i64,
    pub up: bool,
    pub kind: String,
    pub label: Option<String>,
    pub size: u64,
    pub text: String,
}

/// One decrypted HTTP request and its response, as `capture_exchange` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exchange {
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    pub method: String,
    pub url: String,
    pub status: Option<i64>,
    pub note: Option<String>,
    pub in_progress: bool,
    pub request: Side,
    pub response: Side,
    pub messages: Vec<Message>,
}

impl Exchange {
    /// The exchange of a `capture_exchange` answer; `None` when it is no longer kept.
    pub fn read(answer: &Value) -> Option<Self> {
        let exchange = answer.get("exchange").filter(|value| value.is_object())?;
        let messages = exchange
            .get("messages")
            .map(|stream| {
                items(stream, "kept")
                    .iter()
                    .map(|item| Message {
                        at_ms: number(item, "at_ms"),
                        up: text(item, "dir") == "up",
                        kind: text(item, "kind"),
                        label: item.get("label").and_then(Value::as_str).map(str::to_owned),
                        size: number(item, "size").max(0) as u64,
                        text: text(item, "text"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            started_ms: number(exchange, "started_at_ms"),
            ended_ms: maybe(exchange, "ended_at_ms"),
            method: text(exchange, "method"),
            url: text(exchange, "url"),
            status: maybe(exchange, "status"),
            note: exchange
                .get("note")
                .and_then(Value::as_str)
                .map(str::to_owned),
            in_progress: text(exchange, "state") == "in_progress",
            request: Side::read(exchange, "request"),
            response: Side::read(exchange, "response"),
            messages,
        })
    }
}

/// One HTTP/2 frame header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub at_ms: i64,
    pub link: String,
    pub up: bool,
    pub kind: String,
    pub flags: String,
    pub stream: i64,
    pub length: i64,
    pub error: Option<String>,
}

/// The frames of a `capture_h2_frames` answer.
pub fn read_frames(answer: &Value) -> Vec<Frame> {
    let Some(block) = answer.get("h2_frames") else {
        return Vec::new();
    };
    items(block, "frames")
        .iter()
        .map(|item| Frame {
            at_ms: number(item, "at_ms"),
            link: text(item, "link"),
            up: text(item, "dir") == "up",
            kind: text(item, "type"),
            flags: items(item, "flag_names")
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("|"),
            stream: number(item, "stream"),
            length: number(item, "length"),
            error: item.get("error").and_then(Value::as_str).map(str::to_owned),
        })
        .collect()
}

/// Bytes of one connection in one direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub up: bool,
    pub at_ms: i64,
    pub data: Vec<u8>,
}

/// What the capture kept of one connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connection {
    pub up_seen: u64,
    pub down_seen: u64,
    /// Bytes were left out of one direction because of what is kept of each connection.
    pub truncated: bool,
    pub chunks: Vec<Chunk>,
    /// Its exchanges in short: method, status and URL, in the order of their places.
    pub http: Vec<(String, Option<i64>, String)>,
}

impl Connection {
    /// The connection of a `capture_connection` answer, or `None`.
    pub fn read(answer: &Value) -> Option<Self> {
        let capture = answer.get("capture").filter(|value| value.is_object())?;
        let totals = |name: &str| {
            capture
                .get(name)
                .map_or(0, |side| number(side, "seen").max(0) as u64)
        };
        let cut = |name: &str| {
            capture
                .get(name)
                .is_some_and(|side| flag(side, "truncated"))
        };
        Some(Self {
            // A decrypted connection keeps its requests instead of its bytes: nothing is cut off by the limit.
            truncated: !flag(capture, "decrypted") && (cut("upload") || cut("download")),
            up_seen: totals("upload"),
            down_seen: totals("download"),
            chunks: items(capture, "chunks")
                .iter()
                .map(|chunk| Chunk {
                    up: text(chunk, "dir") == "up",
                    at_ms: number(chunk, "at_ms"),
                    data: decode_base64(&text(chunk, "data_base64")),
                })
                .collect(),
            http: items(capture, "http")
                .iter()
                .map(|item| {
                    (
                        text(item, "method"),
                        maybe(item, "status"),
                        text(item, "url"),
                    )
                })
                .collect(),
        })
    }
}

/// One saved capture session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub name: Option<String>,
    pub saved_ms: i64,
    pub size: u64,
    pub requests: Option<i64>,
    pub unreadable: bool,
}

/// The sessions of a `capture_session` list answer.
pub fn read_sessions(answer: &Value) -> Vec<Session> {
    items(answer, "sessions")
        .iter()
        .map(|item| Session {
            id: text(item, "session"),
            name: item.get("name").and_then(Value::as_str).map(str::to_owned),
            saved_ms: number(item, "saved_at_ms"),
            size: number(item, "size").max(0) as u64,
            requests: maybe(item, "requests"),
            unreadable: flag(item, "unreadable"),
        })
        .filter(|session| !session.id.is_empty())
        .collect()
}

/// The arguments of `capture_session`: `action` is `list`, `save`, `load` or `delete`.
pub fn session_action(action: &str, session: Option<&str>) -> Value {
    let mut body = json!({ "action": action });
    if let Some(session) = session {
        body["session"] = json!(session);
    }
    json!({ "action": body })
}

/// A time in Unix milliseconds as a date and time in UTC, `2026-12-07 09:30`.
pub fn stamp(ms: i64, offset: i64) -> String {
    let seconds = ms.div_euclid(1000) + offset;
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        of_day / 3600,
        of_day % 3600 / 60
    )
}

/// A time the core wrote as `2026-12-07 20:36 UTC` on the local clock, `2026-12-07 22:36`, by the offset in seconds
/// east of UTC; `None` for anything else.
pub fn local_from_core(text: &str, offset: i64) -> Option<String> {
    let text = text.trim().strip_suffix("UTC")?.trim_end();
    let (date, time) = text.split_once(' ')?;
    let mut date = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let mut time = time.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute) = (time.next()??, time.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Days since 1970-01-01 from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60;
    Some(stamp(seconds * 1000, offset))
}

// ---- bodies

/// How a body is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pretty,
    Raw,
    Hex,
}

/// Whether the bytes read as text: valid UTF-8 without control characters but line breaks and tabs.
pub fn is_text(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let text = match std::str::from_utf8(head) {
        Ok(text) => text,
        // A cut in the middle of a character at the end of the head is not binary.
        Err(error) if error.error_len().is_none() && bytes.len() > head.len() => {
            match std::str::from_utf8(&head[..error.valid_up_to()]) {
                Ok(text) => text,
                Err(_) => return false,
            }
        }
        Err(_) => return false,
    };
    !text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
}

/// The text of the body, formatted when it is JSON.
pub fn pretty(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).into_owned();
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or(text),
        Err(_) => text,
    }
}

/// Sixteen bytes a line: offset, hex, text; at most `most` bytes.
pub fn hex(bytes: &[u8], most: usize) -> String {
    let shown = &bytes[..bytes.len().min(most)];
    let mut out = String::with_capacity(shown.len() * 4);
    for (line, chunk) in shown.chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", line * 16));
        for index in 0..16 {
            match chunk.get(index) {
                Some(byte) => out.push_str(&format!("{byte:02x} ")),
                None => out.push_str("   "),
            }
        }
        out.push(' ');
        for byte in chunk {
            out.push(if (0x20..0x7f).contains(byte) {
                char::from(*byte)
            } else {
                '.'
            });
        }
        out.push('\n');
    }
    out
}

/// The body in a mode; a body that is not text is shown as hex whatever the mode.
pub fn show(bytes: &[u8], mode: Mode) -> String {
    match mode {
        Mode::Hex => hex(bytes, 64 * 1024),
        _ if !is_text(bytes) => hex(bytes, 64 * 1024),
        Mode::Pretty => pretty(bytes),
        Mode::Raw => String::from_utf8_lossy(bytes).into_owned(),
    }
}

// ---- base64

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = u32::from(chunk[0]);
        let b = u32::from(*chunk.get(1).unwrap_or(&0));
        let c = u32::from(*chunk.get(2).unwrap_or(&0));
        let word = (a << 16) | (b << 8) | c;
        out.push(char::from(ALPHABET[(word >> 18) as usize & 63]));
        out.push(char::from(ALPHABET[(word >> 12) as usize & 63]));
        out.push(if chunk.len() > 1 {
            char::from(ALPHABET[(word >> 6) as usize & 63])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(ALPHABET[word as usize & 63])
        } else {
            '='
        });
    }
    out
}

/// Standard base64 read leniently: anything that is not in the alphabet is skipped; empty for no input.
pub fn decode_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut word = 0u32;
    let mut bits = 0;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        word = (word << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((word >> bits) as u8);
            word &= (1 << bits) - 1;
        }
    }
    out
}

// ---- the log

/// One line of the app's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub time_ms: i64,
    pub module: String,
    pub level: String,
    pub message: String,
}

impl LogLine {
    pub fn read(line: &Value) -> Self {
        Self {
            time_ms: number(line, "timeMs"),
            module: text(line, "module"),
            level: text(line, "level"),
            message: text(line, "message"),
        }
    }

    pub fn text(&self, offset: i64) -> String {
        let time = if self.time_ms > 0 {
            clock_local(self.time_ms, offset)
        } else {
            "-".to_owned()
        };
        format!(
            "{time}  {}  [{}]  {}",
            self.level.to_uppercase(),
            self.module,
            self.message
        )
    }
}

/// The arguments of `view.logs`.
pub fn logs_args(entries: &Value, level: &str, module: &str, query: &str) -> Value {
    json!({ "entries": entries, "level": level, "module": module, "query": query })
}

/// The arguments of `view.traffic_stats`.
pub fn traffic_args(hours: &Value, period: &str, now: i64, offset: i64) -> Value {
    json!({ "hours": hours, "period": period, "now": now, "offset": offset })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_connection_limit_and_cut_connections_are_read() {
        let (bytes, options) =
            read_limit(&json!({ "bytes": 262_144, "options": [65_536, 262_144] }));
        assert_eq!((bytes, options.len()), (262_144, 2));
        assert_eq!(limit_label(bytes), "256 KiB");
        assert_eq!(limit_label(4 * 1024 * 1024), "4 MiB");
        let cut = |decrypted| {
            Connection::read(&json!({ "capture": {
                "decrypted": decrypted, "upload": { "seen": 9, "truncated": true } } }))
            .unwrap()
            .truncated
        };
        assert!(cut(false) && !cut(true));
    }

    #[test]
    fn base64_round_trips() {
        for sample in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0, 255, 128, 7, 9]] {
            assert_eq!(decode_base64(&encode_base64(sample)), sample);
        }
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(encode_base64(b"Ma"), "TWE=");
    }

    #[test]
    fn a_row_reads_what_the_core_says() {
        let row = Row::read(&json!({
            "seq": 3, "connection_id": 7, "index": 1, "method": "GET", "status": 404, "host": "a.example",
            "path": "/x?y=1", "url": "https://a.example/x?y=1", "response_content_type": "application/json; charset=utf-8",
            "response_size": 1500, "started_at_ms": 1000, "ended_at_ms": 1085, "tone": "danger", "http_version": "HTTP/2",
        }));
        assert_eq!(row.kind, "json");
        assert_eq!(row.duration_text(), "85 ms");
        assert_eq!(row.status_text(), "404");
        assert!(row.in_scope("failed") && row.in_scope("ended") && !row.in_scope("active"));
        assert_eq!(row.sentence(), "GET 404 a.example/x?y=1");
        let waiting = Row::read(&json!({ "tone": "pending", "started_at_ms": 5 }));
        assert!(waiting.pending());
        assert_eq!(waiting.status_text(), "…");
        assert_eq!(waiting.duration_text(), "…");
    }

    #[test]
    fn an_exchange_reads_headers_bodies_and_messages() {
        let answer = json!({ "exchange": {
            "started_at_ms": 10, "method": "POST", "url": "https://a.example/", "status": 200, "state": "in_progress",
            "request": { "headers": [["Content-Type", "text/plain"]], "body": { "size": 2, "data_base64": "aGk=" } },
            "response": { "headers": [], "body": { "size": 0, "truncated": true, "data_base64": "" } },
            "messages": { "seen": 1, "dropped": 0, "kept": [{ "index": 0, "at_ms": 11, "dir": "up", "kind": "text", "size": 2, "text": "hi" }] },
        }});
        let exchange = Exchange::read(&answer).unwrap();
        assert!(exchange.in_progress);
        assert_eq!(exchange.request.header("content-type"), Some("text/plain"));
        assert_eq!(exchange.request.body.bytes, b"hi");
        assert!(exchange.response.body.truncated);
        assert_eq!(exchange.messages.len(), 1);
        assert!(exchange.messages[0].up);
        assert!(Exchange::read(&json!({ "exchange": null })).is_none());
    }

    #[test]
    fn bodies_are_shown_as_text_or_hex() {
        assert!(is_text(b"{\"a\":1}"));
        assert!(!is_text(&[0, 1, 2, 3]));
        assert_eq!(show(b"{\"a\":1}", Mode::Pretty), "{\n  \"a\": 1\n}");
        assert_eq!(show(b"{\"a\":1}", Mode::Raw), "{\"a\":1}");
        assert!(show(&[0, 1], Mode::Raw).starts_with("00000000  00 01"));
        assert_eq!(
            hex(b"AB", 16).trim_end(),
            format!("00000000  41 42 {} AB", "   ".repeat(14))
        );
    }

    #[test]
    fn times_are_written_as_clocks_and_dates() {
        assert_eq!(clock(3_723_000), "01:02:03");
        assert_eq!(clock_local(0, 3600), "01:00:00");
        assert_eq!(stamp(0, 0), "1970-01-01 00:00");
        assert_eq!(stamp(1_796_635_800_000, 0), "2026-12-07 09:30");
        assert_eq!(duration(1200), "1.20 s");
    }

    #[test]
    fn a_time_of_the_core_moves_to_the_local_clock() {
        assert_eq!(
            local_from_core("2026-12-07 20:36 UTC", 8 * 3600).as_deref(),
            Some("2026-12-08 04:36")
        );
        assert_eq!(
            local_from_core("1970-01-01 00:00 UTC", 0).as_deref(),
            Some("1970-01-01 00:00")
        );
        assert_eq!(local_from_core("yesterday", 0), None);
    }

    #[test]
    fn sessions_and_actions() {
        let sessions = read_sessions(&json!({ "sessions": [
            { "session": "1700000000000-ab", "name": "n", "saved_at_ms": 1, "size": 9, "requests": 3 },
            { "name": "no id" },
        ]}));
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].requests, Some(3));
        assert_eq!(
            session_action("load", Some("x")),
            json!({ "action": { "action": "load", "session": "x" } })
        );
    }

    #[test]
    fn requests_are_wrapped_for_the_engine() {
        assert_eq!(
            request("capture_exchange", &[("id", json!(4)), ("index", json!(0))]),
            json!({ "request": { "cmd": "capture_exchange", "id": 4, "index": 0 } })
        );
    }
}
