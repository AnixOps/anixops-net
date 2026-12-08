//! What the window asks the user when an AI tool wants to act (docs/mcp-desktop.md §6), without GTK: the action in
//! words, and the answer the core takes. The dialog that shows them is [`crate::agent_confirm_dialog`].
//!
//! The core sends `session.confirm_action` with `{ "action": { "action": "select_node", … } }` (a
//! `client_mcp::Action`) and takes `{ "answer": "allowed" | "denied" | "no_answer", "for_kind": bool }` back. An
//! action this window does not know is refused, never allowed unseen.

use client_strings::{format, text, Language};
use serde_json::{json, Value};

/// How long the question waits for the user before it counts as no answer.
pub const PATIENCE_SECONDS: u32 = 60;

/// The action in the confirmation's words, or `None` for one this window does not know.
pub fn describe(language: Language, action: &Value) -> Option<String> {
    let field = |name: &str| action.get(name).and_then(Value::as_str);
    let words = |id: &str| Some(text(language, id).to_owned());
    match field("action")? {
        "connect" => words("agent_confirm.action.connect"),
        "disconnect" => words("agent_confirm.action.disconnect"),
        "set_mode" => {
            let mode = match field("mode")? {
                "rule" => "network.routing.rule",
                "global" => "network.routing.global",
                "direct" => "network.routing.direct",
                _ => return None,
            };
            Some(format(
                language,
                "agent_confirm.action.set_mode",
                &[text(language, mode)],
            ))
        }
        "select_node" => {
            let node = field("node")?;
            Some(match field("group") {
                Some(group) => format(
                    language,
                    "agent_confirm.action.select_node_group",
                    &[group, node],
                ),
                None => format(language, "agent_confirm.action.select_node", &[node]),
            })
        }
        "test_node_delays" => words("agent_confirm.action.test_node_delays"),
        "set_capture" => match action.get("enabled")?.as_bool()? {
            true => words("agent_confirm.action.capture_start"),
            false => words("agent_confirm.action.capture_stop"),
        },
        "clear_capture" => words("agent_confirm.action.clear_capture"),
        "close_connection" => {
            let id = action.get("id")?.as_u64()?;
            Some(format(
                language,
                "agent_confirm.action.close_connection",
                &[&id.to_string()],
            ))
        }
        _ => None,
    }
}

/// What the user chose, as the core takes it. `for_kind` counts only with an allowance.
pub fn answer(allowed: bool, for_kind: bool) -> Value {
    json!({
        "answer": if allowed { "allowed" } else { "denied" },
        "for_kind": allowed && for_kind,
    })
}

/// No choice within [`PATIENCE_SECONDS`].
pub fn no_answer() -> Value {
    json!({ "answer": "no_answer", "for_kind": false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_the_core_sends_is_put_in_words_in_every_language() {
        let actions = [
            json!({ "action": "connect" }),
            json!({ "action": "disconnect" }),
            json!({ "action": "set_mode", "mode": "rule" }),
            json!({ "action": "set_mode", "mode": "global" }),
            json!({ "action": "set_mode", "mode": "direct" }),
            json!({ "action": "select_node", "node": "HK 01" }),
            json!({ "action": "select_node", "node": "HK 01", "group": "Home" }),
            json!({ "action": "test_node_delays" }),
            json!({ "action": "set_capture", "enabled": true }),
            json!({ "action": "set_capture", "enabled": false }),
            json!({ "action": "clear_capture" }),
            json!({ "action": "close_connection", "id": 42 }),
        ];
        for language in Language::ALL {
            for action in &actions {
                let words = describe(language, action).expect("a known action");
                assert!(
                    !words.is_empty() && !words.contains('{'),
                    "{action}: {words}"
                );
            }
        }
    }

    #[test]
    fn the_words_name_what_is_asked() {
        assert_eq!(
            describe(
                Language::English,
                &json!({ "action": "set_mode", "mode": "global" })
            )
            .as_deref(),
            Some("Switch to Global mode")
        );
        assert_eq!(
            describe(
                Language::Chinese,
                &json!({ "action": "set_mode", "mode": "direct" })
            )
            .as_deref(),
            Some("切换到“直连”模式")
        );
        assert_eq!(
            describe(
                Language::Chinese,
                &json!({ "action": "select_node", "node": "HK 01", "group": "Home" })
            )
            .as_deref(),
            Some("切换到订阅“Home”的节点“HK 01”")
        );
        assert_eq!(
            describe(
                Language::English,
                &json!({ "action": "close_connection", "id": 7 })
            )
            .as_deref(),
            Some("Close connection #7")
        );
    }

    #[test]
    fn an_action_the_window_does_not_know_is_not_described() {
        assert_eq!(
            describe(Language::English, &json!({ "action": "format_disk" })),
            None
        );
        assert_eq!(
            describe(
                Language::English,
                &json!({ "action": "set_mode", "mode": "x" })
            ),
            None
        );
        assert_eq!(
            describe(Language::English, &json!({ "action": "set_mode" })),
            None
        );
        assert_eq!(
            describe(Language::English, &json!({ "action": "set_capture" })),
            None
        );
        assert_eq!(describe(Language::English, &Value::Null), None);
    }

    #[test]
    fn the_answers_are_the_ones_the_core_takes() {
        assert_eq!(
            answer(true, true),
            json!({ "answer": "allowed", "for_kind": true })
        );
        assert_eq!(
            answer(true, false),
            json!({ "answer": "allowed", "for_kind": false })
        );
        // A refusal never carries a 15-minute allowance, whatever the box said.
        assert_eq!(
            answer(false, true),
            json!({ "answer": "denied", "for_kind": false })
        );
        assert_eq!(
            no_answer(),
            json!({ "answer": "no_answer", "for_kind": false })
        );
        assert_eq!(PATIENCE_SECONDS, 60);
    }
}
