//! What the tool prints: the text for people and the `--json` form.

use serde_json::{Map, Value};

use crate::args::Request;
use crate::exit::Exit;
use crate::text::Words;
use crate::wire::{ControlNode, ControlResponse, ControlStatus};

/// The commands and what each one's line in the help says; the words are `cli.usage.cmd.<name>`.
const COMMANDS: [(&str, &str); 9] = [
    ("status", "status"),
    ("connect", "connect"),
    ("disconnect", "disconnect"),
    ("mode", "mode [rule|global|direct]"),
    ("nodes", "nodes [--group <subscription>]"),
    ("select", "select <node> [--group <subscription>]"),
    ("test", "test [--group <subscription>]"),
    ("import", "import <link|file|->"),
    ("version", "version"),
];

const EXIT_CODES: [u8; 11] = [0, 1, 3, 64, 65, 66, 69, 70, 71, 75, 76];

/// `anixops --help`.
pub fn usage(words: Words) -> String {
    let mut lines = vec![
        words.t("cli.usage.title").to_string(),
        String::new(),
        words.t("cli.usage.commands").to_string(),
    ];
    let width = COMMANDS
        .iter()
        .map(|(_, form)| form.chars().count())
        .max()
        .unwrap_or(0);
    for (name, form) in COMMANDS {
        lines.push(format!(
            "  {form:width$}  {}",
            words.t(&format!("cli.usage.cmd.{name}"))
        ));
    }
    lines.push(String::new());
    lines.push(words.t("cli.usage.options").to_string());
    let options = [
        ("--json", "json"),
        ("-q, --quiet", "quiet"),
        ("--timeout <s>", "timeout"),
        ("-h, --help", "help"),
    ];
    let width = options
        .iter()
        .map(|(form, _)| form.len())
        .max()
        .unwrap_or(0);
    for (form, name) in options {
        lines.push(format!(
            "  {form:width$}  {}",
            words.t(&format!("cli.usage.opt.{name}"))
        ));
    }
    lines.push(String::new());
    lines.push(words.t("cli.usage.exit").to_string());
    for code in EXIT_CODES {
        lines.push(format!(
            "  {code:>2}  {}",
            words.t(&format!("cli.exit.{code}"))
        ));
    }
    lines.push(String::new());
    lines.push(words.t("cli.usage.footer").to_string());
    lines.join("\n")
}

/// The text of an answer, for people. Empty when there is nothing to say.
pub fn render(response: &ControlResponse, request: &Request, words: Words) -> String {
    if !response.ok {
        let reason = response
            .message
            .clone()
            .or_else(|| {
                response
                    .error
                    .and_then(|error| serde_json::to_value(error).ok())
                    .and_then(|value| value.as_str().map(str::to_string))
            })
            .unwrap_or_else(|| words.t("cli.error.unknown").to_string());
        return format!("{}: {reason}", words.t("cli.error.prefix"));
    }
    let mut lines: Vec<String> = Vec::new();
    match request {
        Request::Status => {
            if let Some(status) = &response.status {
                lines.extend(status_lines(status, words));
            }
        }
        Request::Mode(_) => {
            if let Some(status) = &response.status {
                lines.push(mode_line(status, words));
            }
        }
        Request::Nodes { .. } | Request::Test { .. } => {
            for group in response.groups.iter().flatten() {
                let name = &group.name;
                lines.push(if group.active {
                    format!("[{name}] {}", words.t("cli.nodes.active"))
                } else {
                    format!("[{name}]")
                });
                for node in &group.nodes {
                    let mark = if node.selected { "*" } else { " " };
                    let latency = latency_text(node, words)
                        .map(|text| format!("  {text}"))
                        .unwrap_or_default();
                    lines.push(format!(
                        "  {mark} {}  {}{latency}",
                        node.name, node.protocol
                    ));
                }
            }
            if lines.is_empty() {
                lines.push(words.t("cli.nodes.empty").to_string());
            }
        }
        Request::Connect
        | Request::Disconnect
        | Request::Select { .. }
        | Request::Import { .. } => {
            if let Some(message) = message(response, words) {
                lines.push(message);
            }
            if let Some(status) = &response.status {
                lines.extend(status_lines(status, words));
            }
        }
    }
    lines.join("\n")
}

/// The sentence for what was done: the tool's own wording for a code it knows, else the core's English.
fn message(response: &ControlResponse, words: Words) -> Option<String> {
    if let Some(code) = &response.code {
        let id = format!("cli.msg.{code}");
        if client_strings::find(words.0, &id).is_some() {
            return Some(words.t(&id).to_string());
        }
    }
    response.message.clone()
}

fn status_lines(status: &ControlStatus, words: Words) -> Vec<String> {
    let mut lines = vec![format!(
        "{}: {} ({})",
        words.t("cli.label.status"),
        connection_name(&status.connection, words),
        status.connection
    )];
    if let Some(node) = &status.node {
        lines.push(format!("{}: {node}", words.t("cli.label.node")));
    }
    if let Some(group) = &status.group {
        lines.push(format!("{}: {group}", words.t("cli.label.group")));
    }
    lines.push(mode_line(status, words));
    if let Some(since) = status
        .connected_since
        .as_ref()
        .filter(|_| status.is_connected())
    {
        lines.push(format!("{}: {since}", words.t("cli.label.since")));
    }
    lines
}

fn mode_line(status: &ControlStatus, words: Words) -> String {
    let id = format!("cli.mode.{}", status.mode);
    let name = if client_strings::find(words.0, &id).is_some() {
        words.t(&id)
    } else {
        status.mode.as_str()
    };
    format!("{}: {name} ({})", words.t("cli.label.mode"), status.mode)
}

fn connection_name(connection: &str, words: Words) -> &'static str {
    match connection {
        "connected" | "connecting" | "reasserting" | "disconnecting" | "unconfigured" => {
            words.t(&format!("cli.connection.{connection}"))
        }
        _ => words.t("cli.connection.disconnected"),
    }
}

fn latency_text(node: &ControlNode, words: Words) -> Option<String> {
    if let Some(millis) = node.latency_ms {
        return Some(format!("{millis} ms"));
    }
    match node.latency.as_deref() {
        Some(kind @ ("timeout" | "failed" | "unsupported" | "measuring")) => {
            Some(words.t(&format!("cli.latency.{kind}")).to_string())
        }
        _ => None,
    }
}

/// `--json`: the answer with sorted keys, indented, and without the tool-only `code`.
pub fn json(response: &ControlResponse) -> String {
    let Ok(mut value) = serde_json::to_value(response) else {
        return "{}".to_string();
    };
    if let Some(object) = value.as_object_mut() {
        object.remove("code");
    }
    serde_json::to_string_pretty(&sorted(value)).unwrap_or_else(|_| "{}".to_string())
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<String> = object.keys().cloned().collect();
            keys.sort();
            let mut map = Map::new();
            let mut object = object;
            for key in keys {
                if let Some(entry) = object.remove(&key) {
                    map.insert(key, sorted(entry));
                }
            }
            Value::Object(map)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// The exit code of an answer that came: its error, or 3 for `status --quiet` while not connected.
pub fn exit_of(response: &ControlResponse, request: &Request, quiet: bool) -> Exit {
    if !response.ok {
        return response.error.map_or(Exit::Failure, Exit::from);
    }
    if quiet
        && matches!(request, Request::Status)
        && !response
            .status
            .as_ref()
            .is_some_and(ControlStatus::is_connected)
    {
        return Exit::NotConnected;
    }
    Exit::Ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{ControlGroup, ErrorCode};
    use client_strings::Language;

    const ZH: Words = Words(Language::Chinese);
    const EN: Words = Words(Language::English);

    fn status(connection: &str) -> ControlStatus {
        ControlStatus {
            connection: connection.into(),
            node: Some("HK 01".into()),
            group: Some("Provider".into()),
            mode: "rule".into(),
            connected_since: None,
            app_version: "1.2.0".into(),
        }
    }

    fn node(name: &str, selected: bool, ms: Option<u64>, latency: Option<&str>) -> ControlNode {
        ControlNode {
            id: name.into(),
            name: name.into(),
            protocol: "vless".into(),
            selected,
            latency_ms: ms,
            latency: latency.map(str::to_string),
        }
    }

    #[test]
    fn status_text_is_the_mac_text() {
        let response = ControlResponse {
            ok: true,
            status: Some(status("connected")),
            ..ControlResponse::default()
        };
        assert_eq!(
            render(&response, &Request::Status, ZH),
            "状态: 已连接 (connected)\n节点: HK 01\n订阅: Provider\n模式: 规则 (rule)"
        );
        assert_eq!(
            render(&response, &Request::Status, EN),
            "State: Connected (connected)\nNode: HK 01\nSubscription: Provider\nMode: Rule (rule)"
        );
    }

    #[test]
    fn nodes_text_marks_the_current_node_and_shows_latency() {
        let response = ControlResponse {
            ok: true,
            groups: Some(vec![ControlGroup {
                id: "a".into(),
                name: "Provider".into(),
                active: true,
                nodes: vec![
                    node("HK 01", true, Some(42), None),
                    node("JP 01", false, None, Some("timeout")),
                    node("US 01", false, None, None),
                ],
            }]),
            ..ControlResponse::default()
        };
        assert_eq!(
            render(&response, &Request::Nodes { group: None }, ZH),
            "[Provider] 当前使用\n  * HK 01  vless  42 ms\n    JP 01  vless  超时\n    US 01  vless"
        );
        let empty = ControlResponse {
            ok: true,
            groups: Some(Vec::new()),
            ..ControlResponse::default()
        };
        assert_eq!(
            render(&empty, &Request::Test { group: None }, ZH),
            "未导入节点"
        );
    }

    #[test]
    fn a_done_message_is_in_the_tools_language_when_it_has_the_code() {
        let response = ControlResponse::done("connected", "Connected", Some(status("connected")));
        let text = render(&response, &Request::Connect, ZH);
        assert!(text.starts_with("已连接\n状态: 已连接"), "{text}");
        let unknown = ControlResponse::done("something_new", "The core's English", None);
        assert_eq!(
            render(&unknown, &Request::Connect, ZH),
            "The core's English"
        );
    }

    #[test]
    fn an_error_is_prefixed() {
        let response = ControlResponse::failure(ErrorCode::NotFound, "No node is named \"x\".");
        assert_eq!(
            render(
                &response,
                &Request::Select {
                    node: "x".into(),
                    group: None
                },
                ZH
            ),
            "错误: No node is named \"x\"."
        );
    }

    #[test]
    fn json_has_sorted_keys_and_no_code() {
        let response = ControlResponse::done("connected", "Connected", Some(status("connected")));
        let text = json(&response);
        let value: Value = serde_json::from_str(&text).unwrap();
        assert!(value.get("code").is_none());
        assert_eq!(value["status"]["appVersion"], "1.2.0");
        let ok = text.find("\"message\"").unwrap();
        let status_at = text.find("\"status\"").unwrap();
        assert!(ok < status_at, "keys are sorted: {text}");
    }

    #[test]
    fn quiet_status_answers_with_the_exit_code() {
        let connected = ControlResponse {
            ok: true,
            status: Some(status("connected")),
            ..ControlResponse::default()
        };
        let idle = ControlResponse {
            ok: true,
            status: Some(status("disconnected")),
            ..ControlResponse::default()
        };
        assert_eq!(exit_of(&connected, &Request::Status, true), Exit::Ok);
        assert_eq!(exit_of(&idle, &Request::Status, true), Exit::NotConnected);
        assert_eq!(exit_of(&idle, &Request::Status, false), Exit::Ok);
        // Only status asks for the 3.
        assert_eq!(exit_of(&idle, &Request::Mode(None), true), Exit::Ok);
        let refused = ControlResponse::failure(ErrorCode::Usage, "x");
        assert_eq!(exit_of(&refused, &Request::Status, false), Exit::Usage);
    }

    #[test]
    fn help_lists_every_command_and_exit_code_in_every_language() {
        for language in Language::ALL {
            let text = usage(Words(language));
            for (name, _) in COMMANDS {
                assert!(text.contains(name), "{name} in {}", language.id());
            }
            for code in EXIT_CODES {
                assert!(text.contains(&format!("{code:>2}  ")), "{code}");
            }
        }
    }
}
