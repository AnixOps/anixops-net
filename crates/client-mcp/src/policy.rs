//! The gate of the desktop core: which engine requests an AI tool may make, as `policy.json` lists them.
//!
//! The tools of this crate only make requests that fit the policy (`tests/privacy.rs` checks it), but the core
//! never trusts the program at the other end of its channel: any program of the same user can connect and call
//! itself an AI tool. So the core checks every engine request again with [`engine_request`] before the engine
//! sees it. The macOS app does the same in Swift (`AgentGate.swift`), from the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::backend::ContentLevel;
use crate::text::split_url;

/// The engine commands an AI tool may send, the fields each may carry and the values forced on it.
pub const POLICY_JSON: &str = include_str!("../policy.json");

#[derive(Debug, Deserialize)]
struct Policy {
    engine: BTreeMap<String, Rule>,
}

/// What one engine command may carry.
#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Rule {
    /// Fields the caller may set.
    pub fields: BTreeSet<String>,
    /// Fields set to these values whatever the caller sent: `redact` and `dry_run` are always `true`.
    pub forced: BTreeMap<String, bool>,
}

/// The engine commands of the policy, by name.
pub fn engine_rules() -> &'static BTreeMap<String, Rule> {
    static RULES: OnceLock<BTreeMap<String, Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str::<Policy>(POLICY_JSON)
            .expect("policy.json is valid")
            .engine
    })
}

/// Why a request was not let through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not an object with a `cmd` string, or a field of a type no command takes.
    Malformed,
    /// A command or a field the policy does not list.
    NotAllowed(String),
}

impl Refusal {
    /// The sentence the AI tool is given.
    pub fn message(&self) -> String {
        match self {
            Self::Malformed => "The request is not a valid engine request.".to_string(),
            Self::NotAllowed(name) => format!("{name} is not available to AI tools."),
        }
    }
}

/// The request the engine is sent for `request`: the command and the fields it may carry, with the forced
/// values set, or why it is refused. A field value is a string, a number, a boolean or a list of strings.
pub fn engine_request(request: &Value) -> Result<Value, Refusal> {
    let object = request.as_object().ok_or(Refusal::Malformed)?;
    let command = object
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or(Refusal::Malformed)?;
    let rule = engine_rules()
        .get(command)
        .ok_or_else(|| Refusal::NotAllowed(command.to_string()))?;
    let mut gated = Map::new();
    gated.insert("cmd".to_string(), Value::String(command.to_string()));
    for (name, value) in object {
        if name == "cmd" {
            continue;
        }
        if !rule.fields.contains(name) && !rule.forced.contains_key(name) {
            return Err(Refusal::NotAllowed(name.clone()));
        }
        let plain = match value {
            Value::String(_) | Value::Number(_) | Value::Bool(_) => true,
            Value::Array(items) => items.iter().all(Value::is_string),
            Value::Null | Value::Object(_) => false,
        };
        if !plain {
            return Err(Refusal::Malformed);
        }
        gated.insert(name.clone(), value.clone());
    }
    for (name, value) in &rule.forced {
        gated.insert(name.clone(), Value::Bool(*value));
    }
    Ok(Value::Object(gated))
}

/// Whether a request [`engine_request`] let through also fits the user's content level. A `capture_requests`
/// filter with a `header:` or `body:` term tells by what it matches what headers and bodies hold, so it needs the
/// level that shows them.
pub fn allowed_at(request: &Value, content: ContentLevel) -> Result<(), Refusal> {
    if request["cmd"] != "capture_requests" {
        return Ok(());
    }
    let filter = match request.get("filter") {
        None => return Ok(()),
        Some(filter) => filter.as_str().ok_or(Refusal::Malformed)?,
    };
    // The engine's tokens: split at white space outside quotes, the quotes removed.
    let mut tokens = vec![String::new()];
    let mut quoted = false;
    for character in filter.chars() {
        if character == '"' {
            quoted = !quoted;
        } else if character.is_whitespace() && !quoted {
            tokens.push(String::new());
        } else if let Some(token) = tokens.last_mut() {
            token.push(character);
        }
    }
    for token in &tokens {
        let term = token.strip_prefix('-').unwrap_or(token);
        let Some((field, _)) = term.split_once(':') else {
            continue;
        };
        if field.eq_ignore_ascii_case("header") && content == ContentLevel::Summary {
            return Err(Refusal::NotAllowed("A header: filter".to_string()));
        }
        if field.eq_ignore_ascii_case("body") && content != ContentLevel::Bodies {
            return Err(Refusal::NotAllowed("A body: filter".to_string()));
        }
    }
    Ok(())
}

/// What `set_connection_details` adds to a connection row, for the windows' own pages: the program's path and id,
/// the source and remote addresses and the route decision. No AI tool is given any of it.
const CONNECTION_DETAILS: [&str; 6] = [
    "process_path",
    "pid",
    "source",
    "remote_ip",
    "remote_geo",
    "route_trace",
];

/// Takes [`CONNECTION_DETAILS`] out of every row of a `connections` answer.
fn without_connection_details(answer: &mut Value) {
    for list in ["active", "closed"] {
        let rows = answer.get_mut(list).and_then(Value::as_array_mut);
        for row in rows.into_iter().flatten() {
            if let Some(row) = row.as_object_mut() {
                for field in CONNECTION_DETAILS {
                    row.remove(field);
                }
            }
        }
    }
}

/// What an AI tool may see of the engine's answer to `command` at the user's content level. Connection rows lose
/// [`CONNECTION_DETAILS`]. Captured requests
/// lose their query values, user names and fragments at every level; a `capture_exchange` answer keeps only the
/// fields named here, its headers from [`ContentLevel::Headers`] on and its body data only at
/// [`ContentLevel::Bodies`].
pub fn engine_answer(command: &str, answer: &mut Value, content: ContentLevel) {
    match command {
        "connections" => without_connection_details(answer),
        "capture_requests" => {
            let rows = answer.get_mut("requests").and_then(Value::as_array_mut);
            for row in rows.into_iter().flatten() {
                if let Some(row) = row.as_object_mut() {
                    mask_url(row);
                    if let Some(host) = row.get_mut("host") {
                        *host = Value::String(split_url(host.as_str().unwrap_or("")).host);
                    }
                }
            }
        }
        "capture_exchange" => {
            if let Some(exchange) = answer.get_mut("exchange").and_then(Value::as_object_mut) {
                exchange_at(exchange, content);
            }
        }
        _ => {}
    }
}

fn exchange_at(exchange: &mut Map<String, Value>, content: ContentLevel) {
    keep(
        exchange,
        &[
            "connection_id",
            "index",
            "seq",
            "http_version",
            "started_at_ms",
            "ended_at_ms",
            "method",
            "url",
            "status",
            "note",
            "state",
            "rev",
            "rules_skipped",
            "redacted",
            "messages",
            "request",
            "response",
        ],
    );
    mask_url(exchange);
    if let Some(messages) = exchange.get_mut("messages").and_then(Value::as_object_mut) {
        if content == ContentLevel::Summary {
            keep(messages, &["seen", "dropped"]);
        }
    }
    for side in ["request", "response"] {
        let Some(side) = exchange.get_mut(side).and_then(Value::as_object_mut) else {
            continue;
        };
        if content == ContentLevel::Summary {
            keep(side, &["body"]);
        } else {
            keep(side, &["headers", "body"]);
        }
        if let Some(body) = side.get_mut("body").and_then(Value::as_object_mut) {
            if content == ContentLevel::Bodies {
                keep(body, &["size", "truncated", "data_base64"]);
            } else {
                keep(body, &["size", "truncated"]);
            }
        }
    }
}

fn keep(object: &mut Map<String, Value>, names: &[&str]) {
    object.retain(|name, _| names.contains(&name.as_str()));
}

/// Rewrites the `url` of `object` as scheme, host, path and the names of the query parameters.
fn mask_url(object: &mut Map<String, Value>) {
    let Some(value) = object.get_mut("url") else {
        return;
    };
    let url = value.as_str().unwrap_or("");
    let scheme = url
        .split_once("://")
        .map_or(String::new(), |(scheme, _)| format!("{scheme}://"));
    let parts = split_url(url);
    let mut masked = format!("{scheme}{}{}", parts.host, parts.path);
    if !parts.query_names.is_empty() {
        masked.push('?');
        masked.push_str(&parts.query_names.join("&"));
    }
    *value = Value::String(masked);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redaction_and_dry_runs_are_forced() {
        let requests = engine_request(
            &json!({ "cmd": "capture_requests", "filter": "status:200", "limit": 5, "redact": false }),
        )
        .unwrap();
        assert_eq!(
            requests,
            json!({ "cmd": "capture_requests", "filter": "status:200", "limit": 5, "redact": true })
        );
        let exchange =
            engine_request(&json!({ "cmd": "capture_exchange", "id": 3, "index": 0 })).unwrap();
        assert_eq!(exchange["redact"], true);
        let rules = engine_request(
            &json!({ "cmd": "reload_rules", "rules": ["FINAL,DIRECT"], "dry_run": false }),
        )
        .unwrap();
        assert_eq!(
            rules,
            json!({ "cmd": "reload_rules", "rules": ["FINAL,DIRECT"], "dry_run": true })
        );
        assert_eq!(
            engine_request(&json!({ "cmd": "traffic" })).unwrap(),
            json!({ "cmd": "traffic" })
        );
    }

    #[test]
    fn anything_else_is_refused() {
        for command in [
            "set_mode",
            "set_capture",
            "export_capture",
            "start_lan_share",
            "close_all",
        ] {
            assert_eq!(
                engine_request(&json!({ "cmd": command })),
                Err(Refusal::NotAllowed(command.to_string()))
            );
        }
        assert_eq!(
            engine_request(&json!({ "cmd": "traffic", "extra": 1 })),
            Err(Refusal::NotAllowed("extra".to_string()))
        );
        assert_eq!(
            engine_request(&json!({ "cmd": "capture_requests", "since_rev": 1 })),
            Err(Refusal::NotAllowed("since_rev".to_string()))
        );
        assert_eq!(
            engine_request(&json!({ "cmd": "test_route", "host": { "a": 1 } })),
            Err(Refusal::Malformed)
        );
        assert_eq!(
            engine_request(&json!({ "cmd": "test_route", "host": null })),
            Err(Refusal::Malformed)
        );
        assert_eq!(
            engine_request(&json!({ "cmd": "reload_rules", "rules": [1] })),
            Err(Refusal::Malformed)
        );
        assert_eq!(engine_request(&json!([])), Err(Refusal::Malformed));
        assert_eq!(
            engine_request(&json!({ "host": "a" })),
            Err(Refusal::Malformed)
        );
        assert_eq!(
            engine_request(&json!({ "cmd": 1 })),
            Err(Refusal::Malformed)
        );
    }

    fn exchange() -> Value {
        let side = json!({
            "headers": [["X-Id", "h"]],
            "body": { "size": 4, "truncated": false, "data_base64": "Ym9keQ==", "extra": 1 },
            "extra": 1,
        });
        json!({ "exchange": {
            "connection_id": 1, "index": 0, "method": "GET", "redacted": true, "extra": 1,
            "url": "https://user:pw@a.test/p?page=secret&page=2&flag#part",
            "messages": { "seen": 1, "dropped": 0, "kept": [{ "size": 3 }] },
            "request": side.clone(), "response": side,
        }})
    }

    #[test]
    fn an_exchange_follows_the_content_level() {
        let at = |content| {
            let mut answer = exchange();
            engine_answer("capture_exchange", &mut answer, content);
            answer["exchange"].clone()
        };
        let summary = at(ContentLevel::Summary);
        assert_eq!(summary["url"], "https://a.test/p?page&flag");
        assert_eq!(summary["redacted"], true);
        assert_eq!(summary["messages"], json!({ "seen": 1, "dropped": 0 }));
        assert!(summary.get("extra").is_none());
        let headers = at(ContentLevel::Headers);
        let bodies = at(ContentLevel::Bodies);
        for side in ["request", "response"] {
            assert_eq!(
                summary[side],
                json!({ "body": { "size": 4, "truncated": false } })
            );
            assert_eq!(
                headers[side],
                json!({ "headers": [["X-Id", "h"]], "body": { "size": 4, "truncated": false } })
            );
            assert_eq!(
                bodies[side],
                json!({
                    "headers": [["X-Id", "h"]],
                    "body": { "size": 4, "truncated": false, "data_base64": "Ym9keQ==" },
                })
            );
        }
        let mut gone = json!({ "exchange": null });
        engine_answer("capture_exchange", &mut gone, ContentLevel::Summary);
        assert_eq!(gone, json!({ "exchange": null }));
    }

    #[test]
    fn request_rows_have_no_query_values() {
        for content in [
            ContentLevel::Summary,
            ContentLevel::Headers,
            ContentLevel::Bodies,
        ] {
            let mut answer = json!({ "requests": [
                { "url": "http://u:pw@a.test?k=secret#secret", "host": "u:pw@a.test" },
            ]});
            engine_answer("capture_requests", &mut answer, content);
            assert_eq!(
                answer,
                json!({ "requests": [{ "url": "http://a.test/?k", "host": "a.test" }] })
            );
        }
    }

    #[test]
    fn filters_on_content_need_the_level_that_shows_it() {
        use ContentLevel::{Bodies, Headers, Summary};
        let filter = |filter: &str, content| {
            allowed_at(
                &json!({ "cmd": "capture_requests", "filter": filter }),
                content,
            )
            .is_ok()
        };
        for text in [
            "header:x-id=a",
            "host:a OR -HEADER:cookie",
            "\"header:x=a b\"",
            "he\"ad\"er:x",
        ] {
            assert!(!filter(text, Summary), "{text}");
            assert!(filter(text, Headers), "{text}");
            assert!(filter(text, Bodies), "{text}");
        }
        for text in ["body:a", "status:200 -Body:token", "\"body\":a"] {
            assert!(!filter(text, Summary), "{text}");
            assert!(!filter(text, Headers), "{text}");
            assert!(filter(text, Bodies), "{text}");
        }
        assert!(filter("status:200 host:body.test \"a body: b\"", Summary));
        assert_eq!(
            allowed_at(&json!({ "cmd": "capture_requests", "filter": 1 }), Bodies),
            Err(Refusal::Malformed)
        );
    }

    #[test]
    fn an_ai_tool_gets_no_connection_details() {
        let row = json!({
            "id": 1, "host": "example.com", "process": "browser",
            "process_path": "/usr/bin/browser", "pid": 7, "source": "192.168.1.9:1",
            "remote_ip": "203.0.113.7", "remote_geo": { "country": "CN" },
            "route_trace": { "checked": [] },
        });
        let mut answer = json!({ "active": [row.clone()], "closed": [row] });
        engine_answer("connections", &mut answer, ContentLevel::Bodies);
        let kept = json!({ "id": 1, "host": "example.com", "process": "browser" });
        assert_eq!(
            answer,
            json!({ "active": [kept.clone()], "closed": [kept] })
        );
    }

    #[test]
    fn only_safe_values_are_forced() {
        for (command, rule) in engine_rules() {
            for (name, value) in &rule.forced {
                assert!(
                    matches!(name.as_str(), "redact" | "dry_run") && *value,
                    "{command}.{name}"
                );
            }
        }
    }
}
