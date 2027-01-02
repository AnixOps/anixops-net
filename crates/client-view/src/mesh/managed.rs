//! 组网页的「受管接入」（`docs/mesh-ui.md`「受管接入」）：加入与退出，以及各受管网络的原生协议开关。
//!
//! 参数：`device` 为 `mesh_device` 的答复，`native` 为 `mesh_native` 的答复；命令出错时传 `null`。
//! 答复只给编号和文案键，窗口按键取文案。`visible` 为 false 时不显示入口：服务没有这些命令、出错或引擎没有该能力。
//! 单个网络出错或 `view.mesh_native` 的 `visible` 为 false 时不列出，即不显示开关。
//! 被拒绝的 `mesh_device_*` 命令回答 `error.code`，文案键为 `mesh.managed.error.<code>`。
//! 样例在 `fixtures/mesh_managed.json`，各平台共用。

use serde_json::{json, Value};

const PHASES: [&str; 6] = [
    "idle",
    "enrolling",
    "enrolled",
    "revoked",
    "enroll_failed",
    "unreadable",
];
const FAILURES: [&str; 5] = [
    "credential",
    "conflict",
    "refused",
    "invalid_answer",
    "unreachable",
];
/// 与面板的连接出了问题、需要说明的取值；`ok` 与 `pending` 不说明。
const LINKS: [&str; 6] = [
    "offline",
    "rate_limited",
    "held",
    "unexpected",
    "invalid",
    "apply_failed",
];

fn known<'a>(names: &[&'a str], value: &Value) -> Option<&'a str> {
    let value = value.as_str()?;
    names.iter().find(|name| **name == value).copied()
}

fn key(group: &str, value: &Value) -> Option<String> {
    value
        .as_str()
        .map(|value| format!("mesh.native.{group}.{value}"))
}

/// 一个网络的开关。开关下的说明行依次为：所用协议、状态、不可用原因、失败原因、说明。
fn network(entry: &Value) -> Option<Value> {
    let view = &entry["view"];
    if view["visible"] != true {
        return None;
    }
    let lines: Vec<String> = [
        key("protocol", &view["protocol"]),
        key("state", &view["state"]),
        key("reason", &view["reason"]),
        key("failure", &view["failure"]["code"]),
        key("note", &view["note"]),
    ]
    .into_iter()
    .flatten()
    .collect();
    let peers: Vec<Value> = view["peers"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|peer| {
            Some(json!({
                "address": peer["address"].as_str()?,
                "path": key("path", &peer["path"])?,
            }))
        })
        .collect();
    Some(json!({
        "id": entry["id"].as_str()?,
        "checked": view["checked"] == true,
        "available": view["available"] == true,
        // 有值时关闭前须先确认（`mesh.native.confirm.<confirm>.title`、`.message`、`.accept`）。
        "confirm": view["confirm"].as_str(),
        "lines": lines,
        "peers": peers,
    }))
}

/// `view.mesh_managed` 的答复。
pub fn view(args: &Value) -> Value {
    let device = &args["device"];
    let phase = known(&PHASES, &device["phase"])
        .filter(|_| device["ok"] == true && device["supported"] == true);
    let Some(phase) = phase else {
        return json!({
            "visible": false, "phase": null, "status": null, "failure": null, "notices": [],
            "control": null, "canJoin": false, "canLeave": false, "canReset": false, "networks": [],
        });
    };
    let failure = (phase == "enroll_failed").then(|| {
        let code = known(&FAILURES, &device["failure"]).unwrap_or("refused");
        format!("mesh.managed.failure.{code}")
    });
    let mut notices = Vec::new();
    if phase == "enrolled" {
        if let Some(link) = known(&LINKS, &device["link"]) {
            notices.push(format!("mesh.managed.link.{link}"));
        }
    }
    let fault = !device["fault"].is_null();
    if fault {
        notices.push("mesh.managed.fault".to_string());
    }
    let native = &args["native"];
    let networks: Vec<Value> = if phase == "enrolled" && native["ok"] == true {
        native["networks"]
            .as_array()
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(network)
            .collect()
    } else {
        Vec::new()
    };
    json!({
        "visible": true,
        "phase": phase,
        "status": format!("mesh.managed.phase.{phase}"),
        "failure": failure,
        "notices": notices,
        "control": device["control"].as_str(),
        "canJoin": matches!(phase, "idle" | "enroll_failed" | "revoked"),
        "canLeave": matches!(phase, "enrolling" | "enrolled" | "revoked"),
        "canReset": phase == "unreadable" || fault,
        "networks": networks,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    #[test]
    fn every_sample_gets_the_answer_it_lists() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../fixtures/mesh_managed.json")).unwrap();
        assert!(cases.len() > 5, "the samples are missing");
        for case in &cases {
            assert_eq!(case["command"], "view.mesh_managed");
            let answer = crate::invoke("view.mesh_managed", &case["args"]);
            assert_eq!(answer, Some(Ok(case["answer"].clone())), "{case}");
        }
    }

    #[test]
    fn every_key_has_its_wording() {
        let catalogue: Value =
            serde_json::from_str(include_str!("../../../client-strings/catalogue.json")).unwrap();
        let groups = [
            ("phase", &super::PHASES[..]),
            ("failure", &super::FAILURES[..]),
            ("link", &super::LINKS[..]),
        ];
        for (group, names) in groups {
            for name in names {
                let id = format!("mesh.managed.{group}.{name}");
                assert!(catalogue.get(&id).is_some(), "{id} has no wording");
            }
        }
        for code in [
            "control_url",
            "credential",
            "enrolled",
            "unsupported",
            "other",
        ] {
            let id = format!("mesh.managed.error.{code}");
            assert!(catalogue.get(&id).is_some(), "{id} has no wording");
        }
    }
}
