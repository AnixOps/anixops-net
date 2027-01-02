//! The configuration sync page (`docs/architecture/cloud-sync.md`): what the `sync_*` status and a failed command
//! mean for the user. Every `…Id` is a sentence in the catalogue; `action` is what a button does.

use serde_json::{json, Value};

/// The failure codes with a sentence of their own (`sync.error.<code>`), and what to do about each.
const ERRORS: [(&str, Option<&str>); 26] = [
    ("account", Some("reenable")),
    ("address", Some("account")),
    ("already_enabled", None),
    ("auth", Some("account")),
    ("certificate", Some("retry")),
    ("conflict", Some("retry")),
    ("forbidden", Some("account")),
    ("host", Some("retry")),
    ("key_missing", Some("reenable")),
    ("needs_confirmation", Some("confirm")),
    ("network", Some("retry")),
    ("not_authorized", None),
    ("not_enabled", None),
    ("old_vault", Some("retry")),
    ("password", Some("account")),
    ("passphrase_too_short", Some("passphrase")),
    ("redirect", Some("account")),
    ("same_passphrase", Some("passphrase")),
    ("storage", Some("retry")),
    ("timeout", Some("retry")),
    ("too_many_vaults", None),
    ("unreadable_files", Some("leave_unreadable")),
    ("unsupported_version", Some("update")),
    ("vault", Some("reenable")),
    ("vault_missing", Some("account")),
    ("wrong_passphrase", Some("passphrase")),
];

/// The warnings shown as a line of their own. Of the others, `upload_failed` and `first_round_failed` are the
/// error of the round, and `rejected_rules` is listed with its items.
const NOTICES: [(&str, Option<&str>); 8] = [
    ("clock", None),
    ("old_vault", None),
    ("other_vaults", None),
    ("own_file_refused", Some("retry")),
    ("rollback", None),
    ("smaller_vault", Some("rechoose")),
    ("unreadable_file", None),
    ("unreadable_vault", Some("update")),
];

const KINDS: [&str; 6] = [
    "node-edit",
    "pasted-source",
    "plugin",
    "rule",
    "setting",
    "source",
];

const SETTINGS: [&str; 5] = [
    "auto-select-fastest",
    "auto-update-subscriptions",
    "block-quic",
    "dns-custom",
    "dns-preset",
];

fn words(id: String, action: Option<&str>) -> Value {
    json!({ "messageId": id, "action": action })
}

/// `failure` is a command's `sync.<code>` or a status code. While sync is off there is no account to change and
/// nothing to retry or turn off: the window's form for turning it on is what is there.
fn error(failure: &str, enabled: bool) -> Value {
    let code = failure.strip_prefix("sync.").unwrap_or(failure);
    let (code, action) = ERRORS
        .into_iter()
        .find(|(known, _)| *known == code)
        .unwrap_or(("other", Some("retry")));
    let needs_sync = matches!(action, Some("account" | "retry" | "reenable"));
    words(
        format!("sync.error.{code}"),
        action.filter(|_| enabled || !needs_sync),
    )
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn kind_id(kind: &Value) -> String {
    let known = KINDS.into_iter().find(|known| kind == known);
    format!("sync.kind.{}", known.unwrap_or("other").replace('-', "_"))
}

/// One item: a title to show as it is, or the id of the words for it.
fn item(status: &Value, id: &Value) -> Value {
    let id = id.as_str().unwrap_or_default();
    let label = &status["items"][id];
    let name = label["name"].as_str();
    let title_id = if label["kind"] == "setting" {
        let known = SETTINGS.into_iter().find(|known| name == Some(*known));
        known.map(|known| format!("sync.setting.{}", known.replace('-', "_")))
    } else {
        None
    };
    let title = name.filter(|_| title_id.is_none() && label["kind"] != "setting");
    let title_id = title_id.or_else(|| title.is_none().then(|| "sync.item.unnamed".to_string()));
    json!({
        "id": id,
        "kindId": kind_id(&label["kind"]),
        "title": title,
        "titleId": title_id,
        "detail": label["source"],
    })
}

fn items(status: &Value, ids: &Value) -> Vec<Value> {
    list(ids).iter().map(|id| item(status, id)).collect()
}

/// The deletions waiting for an answer, by kind.
fn deletions(status: &Value) -> Vec<Value> {
    let kinds = list(&status["pendingDeletions"]["kinds"]).iter();
    kinds
        .map(|kind| {
            json!({
                "kindId": kind_id(&kind["kind"]),
                "deleted": kind["deleted"],
                "live": kind["live"],
                "items": items(status, &kind["ids"]),
            })
        })
        .collect()
}

fn notices(status: &Value) -> Vec<Value> {
    let mut seen = Vec::new();
    for warning in list(&status["warnings"]) {
        let code = warning["code"].as_str();
        let known = NOTICES.into_iter().find(|(known, _)| code == Some(*known));
        if let Some(notice) = known.filter(|notice| !seen.contains(notice)) {
            seen.push(notice);
        }
    }
    // Files the server refused, which turning sync on or choosing the vault again can go on without.
    if !list(&status["refused"]).is_empty() {
        seen.push(("refused_files", Some("leave_refused")));
    }
    seen.into_iter()
        .map(|(code, action)| words(format!("sync.notice.{code}"), action))
        .collect()
}

fn rejected(status: &Value) -> Vec<Value> {
    let warnings = list(&status["warnings"]).iter();
    warnings
        .filter(|warning| warning["code"] == "rejected_rules")
        .flat_map(|warning| items(status, &warning["ids"]))
        .collect()
}

/// `off`, `settingUp` (being turned on), `syncing`, `needsConfirmation`, `error`, `waiting` (on, no round has
/// succeeded since the program started) or `ok`.
fn state(status: &Value) -> &'static str {
    let enabled = status["enabled"] == true;
    if status["running"] == true {
        return if enabled { "syncing" } else { "settingUp" };
    }
    if !enabled {
        "off"
    } else if !status["pendingDeletions"].is_null() {
        "needsConfirmation"
    } else if !status["error"].is_null() {
        "error"
    } else if !list(&status["lost"]).is_empty() {
        "needsConfirmation"
    } else if !status["lastSuccessMs"].is_null() {
        "ok"
    } else {
        "waiting"
    }
}

/// `status` is what a `sync_*` command answered; `failure` the error of the last command, which is shown before
/// the status's own.
pub fn sync_page(status: &Value, failure: Option<&str>) -> Value {
    let state = state(status);
    let state_id = match state {
        "settingUp" => "setting_up",
        "needsConfirmation" => "needs_confirmation",
        other => other,
    };
    json!({
        "state": state,
        "stateId": format!("sync.state.{state_id}"),
        "lastSuccessMs": status["lastSuccessMs"],
        "error": failure
            .or_else(|| status["error"].as_str())
            .map(|failure| error(failure, status["enabled"] == true)),
        "notices": notices(status),
        "deletions": deletions(status),
        "lost": items(status, &status["lost"]),
        "rejected": rejected(status),
        "url": status["url"],
        "username": status["username"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOGUE: &str = include_str!("../../client-strings/catalogue.json");

    fn status() -> Value {
        json!({
            "enabled": true, "running": false, "pendingDeletions": null, "lost": [], "warnings": [],
            "refused": [], "error": null, "lastSuccessMs": 5, "items": {},
            "url": "https://dav.example/", "username": "me",
        })
    }

    fn with(changes: Value) -> Value {
        let mut status = status();
        for (name, value) in changes.as_object().unwrap() {
            status[name] = value.clone();
        }
        status
    }

    #[test]
    fn the_state_follows_the_status() {
        let pending = json!({ "kinds": [] });
        for (changes, expected) in [
            (json!({}), "ok"),
            (json!({ "enabled": false }), "off"),
            (json!({ "enabled": false, "running": true }), "settingUp"),
            (json!({ "running": true, "error": "network" }), "syncing"),
            (json!({ "pendingDeletions": pending }), "needsConfirmation"),
            (json!({ "lost": ["a"] }), "needsConfirmation"),
            (json!({ "lost": ["a"], "error": "auth" }), "error"),
            (json!({ "lastSuccessMs": null }), "waiting"),
        ] {
            let page = sync_page(&with(changes.clone()), None);
            assert_eq!(page["state"], expected, "{changes}");
        }
    }

    #[test]
    fn errors_say_what_to_do() {
        let page = sync_page(&with(json!({ "error": "auth" })), None);
        assert_eq!(
            page["error"],
            words("sync.error.auth".into(), Some("account"))
        );
        let page = sync_page(&status(), Some("sync.wrong_passphrase"));
        assert_eq!(page["error"]["action"], "passphrase");
        assert_eq!(page["state"], "ok");
        let page = sync_page(&status(), Some("something else"));
        assert_eq!(page["error"]["messageId"], "sync.error.other");
    }

    #[test]
    fn nothing_is_offered_that_needs_sync_on_while_it_is_off() {
        let off = with(json!({ "enabled": false }));
        for code in ["sync.auth", "sync.network", "sync.vault"] {
            assert_eq!(sync_page(&off, Some(code))["error"]["action"], Value::Null);
        }
        let page = sync_page(&off, Some("sync.wrong_passphrase"));
        assert_eq!(page["error"]["action"], "passphrase");
    }

    /// Every code `sync_status` can put in `warnings`, read from its source, so that a new one is not forgotten.
    #[test]
    fn every_warning_is_shown_or_left_out_on_purpose() {
        const STATUS: &str = include_str!("../../client-sync-host/src/service/status.rs");
        const ELSEWHERE: [&str; 3] = ["first_round_failed", "rejected_rules", "upload_failed"];
        let body = STATUS.split("fn warning(").nth(1).unwrap();
        let body = body.split("\nimpl ").next().unwrap();
        let codes: Vec<&str> = ["code(\"", "failed(\"", "\"code\": \""]
            .iter()
            .flat_map(|mark| body.split(mark).skip(1))
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert!(codes.len() >= 11, "{codes:?}");
        for code in codes {
            let shown = NOTICES.iter().any(|(known, _)| *known == code);
            assert!(shown != ELSEWHERE.contains(&code), "{code}");
        }
    }

    #[test]
    fn items_and_notices_are_listed() {
        let status = with(json!({
            "pendingDeletions": { "kinds": [
                { "kind": "setting", "deleted": 1, "live": 2, "ids": ["s"] },
            ] },
            "lost": ["n", "gone"],
            "warnings": [
                { "code": "clock" }, { "code": "clock" }, { "code": "upload_failed" },
                { "code": "rejected_rules", "ids": ["r"] },
            ],
            "items": {
                "s": { "kind": "setting", "name": "block-quic", "source": null },
                "n": { "kind": "node-edit", "name": "HK", "source": "sub.example" },
                "r": { "kind": "rule", "name": "DOMAIN,a.example,DIRECT", "source": null },
            },
        }));
        let page = sync_page(&status, None);
        let setting = &page["deletions"][0]["items"][0];
        assert_eq!(setting["titleId"], "sync.setting.block_quic");
        assert_eq!(setting["title"], Value::Null);
        assert_eq!(page["lost"][0]["kindId"], "sync.kind.node_edit");
        assert_eq!(page["lost"][0]["title"], "HK");
        assert_eq!(page["lost"][0]["detail"], "sub.example");
        assert_eq!(page["lost"][1]["titleId"], "sync.item.unnamed");
        assert_eq!(page["rejected"][0]["title"], "DOMAIN,a.example,DIRECT");
        assert_eq!(
            page["notices"],
            json!([words("sync.notice.clock".into(), None)])
        );
    }

    #[test]
    fn every_sentence_named_here_is_in_the_catalogue() {
        let catalogue: Value = serde_json::from_str(CATALOGUE).unwrap();
        let states = "off setting_up syncing needs_confirmation error waiting ok".split(' ');
        let mut ids: Vec<String> = states.map(|s| format!("sync.state.{s}")).collect();
        let errors = ERRORS.into_iter().chain([("other", Some("retry"))]);
        let notices = NOTICES
            .into_iter()
            .chain([("refused_files", Some("leave_refused"))]);
        for (prefix, (code, action)) in errors
            .map(|entry| ("sync.error.", entry))
            .chain(notices.map(|entry| ("sync.notice.", entry)))
        {
            ids.push(format!("{prefix}{code}"));
            ids.extend(action.map(|action| format!("sync.action.{action}")));
        }
        ids.extend(
            KINDS
                .into_iter()
                .chain(["other"])
                .map(|k| kind_id(&json!(k))),
        );
        ids.extend(SETTINGS.map(|s| format!("sync.setting.{}", s.replace('-', "_"))));
        ids.push("sync.item.unnamed".into());
        for id in ids {
            assert!(catalogue.get(&id).is_some(), "{id}");
        }
    }
}
