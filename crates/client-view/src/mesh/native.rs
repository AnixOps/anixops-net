//! 受管网络的原生协议开关（`docs/mesh-ui.md`「原生协议」）：是否显示、是否可用及原因、当前状态、所用协议、
//! 关闭前的确认和各对端的路径。约定见面板 `docs/design/mesh-regions/agent-contract.md` §7.8、§7.9 与内核
//! `docs/protocols/mesh-native.md` §13.9。
//!
//! 这里只给编号，窗口按编号选文案（`mesh.native.state.<state>`、`mesh.native.protocol.<protocol>`、
//! `mesh.native.path.<path>`、`mesh.native.failure.<code>`、`mesh.native.reason.<reason>`、
//! `mesh.native.note.<note>`、`mesh.native.confirm.<confirm>.title` 与 `.message`、`.accept`）。
//! 样例在 `fixtures/mesh_native.json`，各平台共用。
//!
//! 参数：
//! - `kind`：网络种类，只有 `managed` 有开关。
//! - `configured`：下发配置的 `native.state`（`preparing`、`active`、`off`，或没有）。
//! - `status`：状态快照该网络项的 `native`（§7.8），引擎未运行时没有。
//! - `features`：本机引擎列出的组网能力。
//! - `choice`：本机保存的用户选择，从未选过时没有。
//! - `control`：与面板的连接，`ok`、`offline` 或 `revoked`。

use serde_json::{json, Value};

/// 引擎编入并允许原生协议时列出的能力名。
pub const CAPABILITY: &str = "mesh_native_protocol_v1";

/// 有对应句子的失败码（§7.8）；其余按 `other`。
const FAILURES: [&str; 13] = [
    "certificate_pending",
    "certificate_expired",
    "certificate_refused",
    "identity_lost",
    "ca_mismatch",
    "graph_missing",
    "graph_expired",
    "graph_rejected",
    "version_gap",
    "clock_unreliable",
    "native_path_unavailable",
    "downgrade_refused",
    "native_port_in_use",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Preparing,
    Active,
}

/// 开关只对受管网络、`preparing` 或 `active`、且本机引擎有此能力时显示。
/// 引擎一旦进入 `active`，只有显式的 `off` 能使它离开（内核规范 §13.9），所以面板还原后下发 `preparing` 时，
/// 仍按引擎的实际状态算 `active`，不得显示成使用兼容协议。
fn stage(args: &Value) -> Option<Stage> {
    let listed = args["features"]
        .as_array()
        .is_some_and(|names| names.iter().any(|name| name.as_str() == Some(CAPABILITY)));
    if args["kind"].as_str() != Some("managed") || !listed {
        return None;
    }
    let entered = matches!(
        args["status"]["state"].as_str(),
        Some("active" | "failed" | "left")
    );
    match args["configured"].as_str() {
        Some("preparing") if !entered => Some(Stage::Preparing),
        Some("preparing") => Some(Stage::Active),
        Some("active") => Some(Stage::Active),
        _ => None,
    }
}

/// `preparing` 时须用户打开才算同意；`active` 时默认同意，除非用户关过或引擎报告本机已退出。
fn checked(stage: Stage, args: &Value) -> bool {
    let choice = args["choice"].as_bool();
    match stage {
        Stage::Preparing => choice == Some(true),
        Stage::Active => choice.unwrap_or(args["status"]["state"].as_str() != Some("left")),
    }
}

/// 开关点不动的原因。设备令牌失效时无法操作；`preparing` 时撤回同意须告知面板，离线时做不到。
fn reason(stage: Stage, on: bool, control: Option<&str>) -> Option<&'static str> {
    match control {
        Some("revoked") => Some("revoked"),
        Some("offline") if stage == Stage::Preparing && on => Some("offline"),
        _ => None,
    }
}

/// 证书与网络图都已到位且没有失败，只等管理员切换。
fn ready(status: &Value) -> bool {
    status["state"] == "preparing"
        && status["failure"].is_null()
        && status["certificate"].is_object()
        && status["graph"]["expired"] == false
}

/// 当前状态的编号。已切换的网络没有引擎状态（引擎未运行）时不给状态，以免一直显示「正在切换」。
fn state(stage: Stage, on: bool, status: &Value) -> Option<&'static str> {
    Some(match (stage, on, status["state"].as_str()) {
        (Stage::Preparing, false, _) => "not_joined",
        (Stage::Preparing, true, _) if ready(status) => "ready",
        (Stage::Preparing, true, _) => "preparing",
        // 已关闭开关而引擎仍在原生平面上，尚未退出。
        (Stage::Active, false, Some("active")) => "switching",
        (Stage::Active, false, _) => "left",
        (Stage::Active, true, None) => return None,
        (Stage::Active, true, Some("active")) => "active",
        (Stage::Active, true, Some("failed")) => "failed",
        (Stage::Active, true, Some(_)) => "switching",
    })
}

/// 该网络现在走哪个协议：以引擎的实际状态为准。没有状态时，已切换的网络仍算原生协议（不回落）。
fn protocol(args: &Value) -> &'static str {
    match args["status"]["state"].as_str() {
        Some("active" | "failed") => "native",
        Some("left") => "none",
        Some("preparing" | "off") => "compatible",
        _ if args["configured"] != "active" => "compatible",
        _ if args["choice"] == false => "none",
        _ => "native",
    }
}

fn failure(status: &Value) -> Value {
    let Some(code) = status["failure"]["code"].as_str() else {
        return Value::Null;
    };
    let code = FAILURES.iter().find(|known| **known == code);
    json!({
        "code": code.copied().unwrap_or("other"),
        "detail": status["failure"]["detail"].as_str(),
    })
}

/// 原生路径：有会话时为 `udp`、`tcp` 或 `relay`，否则 `none`。不得显示成兼容协议的路径。
fn path(peer: &Value) -> &'static str {
    match (peer["session"].as_bool(), peer["path"].as_str()) {
        (Some(true), Some("udp")) => "udp",
        (Some(true), Some("tcp")) => "tcp",
        (Some(true), Some("relay")) => "relay",
        _ => "none",
    }
}

fn peers(status: &Value) -> Vec<Value> {
    let list = status["peers"].as_array().map_or(&[][..], Vec::as_slice);
    list.iter()
        .filter_map(|peer| {
            let address = peer["address"].as_str()?;
            Some(json!({ "address": address, "path": path(peer) }))
        })
        .collect()
}

/// `view.mesh_native` 的答复。开关不显示时 `protocol`、`failure`、`peers` 照常给出，供关闭过程中的显示。
pub fn view(args: &Value) -> Value {
    let status = &args["status"];
    let stage = stage(args);
    let on = stage.is_some_and(|stage| checked(stage, args));
    let reason = stage.and_then(|stage| reason(stage, on, args["control"].as_str()));
    let protocol = protocol(args);
    json!({
        "visible": stage.is_some(),
        "checked": on,
        "available": stage.is_some() && reason.is_none(),
        "reason": reason,
        "state": stage.and_then(|stage| state(stage, on, status)),
        "note": stage.map(|stage| match stage {
            Stage::Preparing => "preparing",
            Stage::Active => "active",
        }),
        // 只有 `active` 时关闭会使本机退出网络，须先确认。
        "confirm": (stage == Some(Stage::Active) && on).then_some("leave"),
        "protocol": protocol,
        // 未参加或已退出的设备不等待证书或网络图，不显示引擎的失败。
        "failure": if stage.is_some() && !on { Value::Null } else { failure(status) },
        "peers": if protocol == "native" { peers(status) } else { Vec::new() },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    #[test]
    fn every_sample_gets_the_answer_it_lists() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../fixtures/mesh_native.json")).unwrap();
        assert!(cases.len() > 10, "the samples are missing");
        for case in &cases {
            assert_eq!(case["command"], "view.mesh_native");
            let answer = crate::invoke("view.mesh_native", &case["args"]);
            assert_eq!(answer, Some(Ok(case["answer"].clone())), "{case}");
        }
    }

    #[test]
    fn every_failure_code_and_id_has_its_wording() {
        let catalogue: Value =
            serde_json::from_str(include_str!("../../../client-strings/catalogue.json")).unwrap();
        let mut ids: Vec<String> = super::FAILURES
            .iter()
            .chain(&["other"])
            .map(|code| format!("mesh.native.failure.{code}"))
            .collect();
        for (group, names) in [
            (
                "state",
                "not_joined preparing ready switching active failed left",
            ),
            ("protocol", "native compatible none"),
            ("path", "udp tcp relay none"),
            ("reason", "revoked offline"),
            ("note", "preparing active"),
            ("confirm.leave", "title message accept"),
        ] {
            ids.extend(
                names
                    .split(' ')
                    .map(|name| format!("mesh.native.{group}.{name}")),
            );
        }
        for id in ids {
            assert!(catalogue.get(&id).is_some(), "{id} has no wording");
        }
    }
}
