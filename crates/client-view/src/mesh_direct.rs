//! 成员的直连状态与本机 NAT 类型（`docs/mesh-ui.md`「直连与中转」）：从状态快照的 `members[].direct` 与
//! `self.nat.type` 得出各窗口要显示的状态、原因与 NAT 类型的编号。窗口只按编号选文案
//! （`mesh.direct.<state>`、`mesh.direct.reason.<reason>`、`mesh.nat.<nat>`），不再各自解析快照。

use serde_json::{json, Map, Value};

/// 有对应句子的原因。其余的原因（`all_candidates_failed`、`rpc_failed`、`connection_ended` 等）没有人可以据此操作，不显示。
const SHOWN_REASONS: [&str; 6] = [
    "peer_disable_p2p",
    "symmetric_nat",
    "punch_failed",
    "no_candidates",
    "nat_unknown",
    "on_demand_idle",
];

const NAT_TYPES: [&str; 4] = ["open", "cone", "symmetric", "unknown"];

fn text<'a>(object: &'a Value, name: &str) -> Option<&'a str> {
    object
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

/// 状态编号，也是目录键 `mesh.direct.<编号>` 的后缀；本版不认识的状态没有编号。
fn state_id(state: &str, method: Option<&str>, failures: u64) -> Option<&'static str> {
    Some(match state {
        "connected" => match method {
            Some("listener") => "connected_listener",
            Some("punch") => "connected_punch",
            _ => "connected",
        },
        "trying" => "trying",
        "backoff" if failures > 0 => "backoff",
        "backoff" => "backoff_wait",
        "disabled" => "disabled",
        "not_attempted" => "not_attempted",
        _ => return None,
    })
}

/// `members[].direct` 的答复；成员没有 `direct`（旧内核、刚出现尚未记录）、不是对象、没有 `state` 或 `state` 不认识时为 `None`。
fn direct(member: &Value) -> Option<Value> {
    let direct = member.get("direct").filter(|value| value.is_object())?;
    let state = text(direct, "state")?;
    // 缺失、非数字与负数都按 0。
    let failures = direct.get("failures").map_or(0, |value| {
        value
            .as_u64()
            .or_else(|| value.as_f64().map(|float| float.max(0.0) as u64))
            .unwrap_or(0)
    });
    let id = state_id(state, text(direct, "method"), failures)?;
    let mut shown = Map::new();
    shown.insert("state".into(), json!(id));
    if id == "backoff" {
        shown.insert("failures".into(), json!(failures));
    }
    let reason = text(direct, "reason")
        .filter(|_| matches!(state, "backoff" | "disabled" | "not_attempted"))
        .filter(|reason| SHOWN_REASONS.contains(reason));
    shown.insert("reason".into(), json!(reason));
    Some(Value::Object(shown))
}

/// `self.nat.type`；没有或不认识时为 `None`。
fn nat(status: &Value) -> Option<&str> {
    let kind = status
        .get("self")?
        .get("nat")
        .and_then(|nat| text(nat, "type"))?;
    NAT_TYPES.iter().copied().find(|known| *known == kind)
}

/// `view.mesh_direct`：`member` 是状态快照里的一个成员，`status` 是整个快照（读 `self.nat.type`），两者都可缺。
/// 答复 `{ direct, nat }`：`direct` 为 `null` 或 `{ state, failures?, reason }`，`nat` 为编号或 `null`。
pub fn mesh_direct(member: &Value, status: &Value) -> Value {
    json!({ "direct": direct(member), "nat": nat(status) })
}

/// `view.mesh_mark_saved`：给快照里的 `network` 写 `savedHere`，即该网络的编号是否在 `saved_names` 里。
/// 快照没有 `network` 或 `network.id` 不是文字时原样返回。
pub fn mark_saved(status: &Value, saved_names: &[&str]) -> Value {
    let mut marked = status.clone();
    let id = status
        .get("network")
        .and_then(|network| network.get("id"))
        .and_then(Value::as_str);
    if let (Some(id), Some(network)) = (id, marked.get_mut("network")) {
        network["savedHere"] = json!(saved_names.contains(&id));
    }
    marked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(direct: Value) -> Value {
        json!({ "id": "m1", "direct": direct })
    }

    fn of(direct_value: Value) -> Value {
        mesh_direct(&member(direct_value), &Value::Null)["direct"].clone()
    }

    #[test]
    fn every_sample_gets_the_answer_it_lists() {
        let samples: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/mesh_direct.json")).unwrap();
        assert!(samples.len() >= 20, "the samples are missing");
        for sample in &samples {
            let args = &sample["args"];
            let answer = match sample["command"].as_str().unwrap() {
                "view.mesh_direct" => mesh_direct(
                    args.get("member").unwrap_or(&Value::Null),
                    args.get("status").unwrap_or(&Value::Null),
                ),
                "view.mesh_mark_saved" => {
                    let names: Vec<&str> = args["savedNames"]
                        .as_array()
                        .map(|names| names.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    mark_saved(&args["status"], &names)
                }
                other => panic!("{other} is not in this file"),
            };
            assert_eq!(answer, sample["answer"], "{sample}");
        }
    }

    #[test]
    fn the_samples_cover_every_state_reason_and_nat_type() {
        let samples: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/mesh_direct.json")).unwrap();
        let listed = |pointer: &str, wanted: &str| {
            samples
                .iter()
                .any(|sample| sample["answer"].pointer(pointer) == Some(&json!(wanted)))
        };
        for state in [
            "connected",
            "connected_listener",
            "connected_punch",
            "trying",
            "backoff",
            "backoff_wait",
            "disabled",
            "not_attempted",
        ] {
            assert!(listed("/direct/state", state), "no sample for {state}");
        }
        for reason in SHOWN_REASONS {
            assert!(listed("/direct/reason", reason), "no sample for {reason}");
        }
        for kind in NAT_TYPES {
            assert!(listed("/nat", kind), "no sample for {kind}");
        }
    }

    #[test]
    fn a_reason_is_shown_only_while_waiting_or_refused() {
        let connected = of(json!({"state": "connected", "reason": "symmetric_nat"}));
        assert_eq!(connected["reason"], Value::Null);
        let trying = of(json!({"state": "trying", "reason": "punch_failed"}));
        assert_eq!(trying["reason"], Value::Null);
        let waiting = of(json!({"state": "backoff", "failures": 2, "reason": "punch_failed"}));
        assert_eq!(waiting["reason"], "punch_failed");
    }

    #[test]
    fn a_reason_without_a_sentence_is_left_out() {
        for reason in [
            "all_candidates_failed",
            "rpc_failed",
            "connection_ended",
            "",
        ] {
            let shown = of(json!({"state": "backoff", "reason": reason}));
            assert_eq!(shown["reason"], Value::Null, "{reason}");
        }
    }

    #[test]
    fn missing_or_unknown_direct_shows_nothing() {
        assert_eq!(
            mesh_direct(&json!({"id": "m1"}), &Value::Null)["direct"],
            Value::Null
        );
        assert_eq!(
            mesh_direct(&Value::Null, &Value::Null)["direct"],
            Value::Null
        );
        for direct in [
            json!("connected"),
            json!([]),
            json!({}),
            json!({"state": ""}),
            json!({"state": 3}),
            json!({"state": "teleporting"}),
        ] {
            assert_eq!(of(direct.clone()), Value::Null, "{direct}");
        }
    }

    #[test]
    fn failures_count_only_for_a_waiting_state() {
        assert_eq!(
            of(json!({"state": "backoff", "failures": 3}))["failures"],
            3
        );
        for failures in [json!(0), json!(-4), json!("3"), json!(null)] {
            let shown = of(json!({"state": "backoff", "failures": failures}));
            assert_eq!(shown["state"], "backoff_wait", "{failures}");
            assert!(shown.get("failures").is_none());
        }
        assert!(of(json!({"state": "trying", "failures": 5}))
            .get("failures")
            .is_none());
    }

    #[test]
    fn a_method_matters_only_once_connected() {
        assert_eq!(
            of(json!({"state": "connected", "method": "other"}))["state"],
            "connected"
        );
        assert_eq!(
            of(json!({"state": "trying", "method": "punch"}))["state"],
            "trying"
        );
    }

    #[test]
    fn nat_needs_a_known_type() {
        let status = |kind: Value| json!({"self": {"nat": {"type": kind}}});
        assert_eq!(
            mesh_direct(&Value::Null, &status(json!("cone")))["nat"],
            "cone"
        );
        for kind in [json!("full"), json!(""), json!(1), json!(null)] {
            assert_eq!(mesh_direct(&Value::Null, &status(kind))["nat"], Value::Null);
        }
        for status in [
            json!({}),
            json!({"self": {}}),
            json!({"self": {"nat": "cone"}}),
        ] {
            assert_eq!(mesh_direct(&Value::Null, &status)["nat"], Value::Null);
        }
    }

    #[test]
    fn marking_leaves_the_rest_of_the_snapshot_alone() {
        let status = json!({"network": {"id": "office", "canEdit": true}, "members": [1]});
        let saved = mark_saved(&status, &["office", "home"]);
        assert_eq!(saved["network"]["savedHere"], true);
        assert_eq!(saved["network"]["canEdit"], true);
        assert_eq!(saved["members"], json!([1]));
        assert_eq!(
            mark_saved(&status, &["home"])["network"]["savedHere"],
            false
        );
        assert_eq!(mark_saved(&status, &[])["network"]["savedHere"], false);
        // 没有网络或编号不是文字时不加标记。
        let bare = json!({"members": []});
        assert_eq!(mark_saved(&bare, &["office"]), bare);
        let unnamed = json!({"network": {"id": 7}});
        assert_eq!(mark_saved(&unnamed, &["7"]), unnamed);
    }
}
