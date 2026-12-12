//! 桌面组合模式的状态区。网卡就绪后，各网络的状态仍取自实时快照。

use serde_json::{json, Value};

/// 仅传递固定原因码，避免将系统错误详情当作文案或翻译键。
pub fn reason(code: &Value) -> &'static str {
    match code.as_str() {
        Some("permission_denied") => "permission_denied",
        Some("adapter_unavailable") => "adapter_unavailable",
        Some("firewall_failed") => "firewall_failed",
        Some("route_failed") => "route_failed",
        Some("dns_failed") => "dns_failed",
        Some("policy_override") => "policy_override",
        _ => "other",
    }
}

pub fn display(status: &Value) -> Value {
    let adapter = &status["meshAdapter"];
    let state = match adapter["state"].as_str() {
        Some("idle" | "starting") => "starting",
        Some("ready") => "ready",
        Some("failed") => "failed",
        _ => return Value::Null,
    };
    json!({
        "state": state,
        "reason": (state == "failed").then(|| reason(&adapter["errorCode"])),
        "canRetry": state == "failed",
        "canCancel": state != "ready",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_failures_have_a_reason_and_unknown_details_stay_hidden() {
        let mut status = json!({"meshAdapter":{"state":"failed","errorCode":"unknown"}});
        assert_eq!(display(&status)["reason"], "other");
        status["meshAdapter"]["state"] = json!("starting");
        assert!(display(&status)["reason"].is_null());
        status["meshAdapter"]["state"] = json!("unknown");
        assert!(display(&status).is_null());
    }
}
