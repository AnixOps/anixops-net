//! 自行添加网络的虚拟地址与网段：留空地址即「自动分配」（1.4.0），以及「正在取得虚拟地址」的原因。
//!
//! 内核只对 `kind = legacy`（界面上的「标准」加密模式）的自行添加网络接受自动地址，自动网段只能与自动地址一起写，
//! 且必须落在私有地址白名单内（内核文档 `mesh-module.md` 的 `node.auto_network`，规范 §15.10.3）。

use serde_json::{json, Value};
use std::net::Ipv4Addr;

/// 私有地址白名单：10/8、172.16/12、192.168/16、100.64/10。
const PRIVATE: [(u32, u8); 4] = [
    (0x0A00_0000, 8),
    (0xAC10_0000, 12),
    (0xC0A8_0000, 16),
    (0x6440_0000, 10),
];

fn mask(prefix: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0)
}

/// 自动分配用的网段：规范化的 IPv4 CIDR（主机位为零，前缀 /8 至 /30），完全落在私有地址白名单内。返回去掉首尾空白的原文。
pub fn range(text: &str) -> Option<&str> {
    let text = text.trim();
    let (ip, prefix) = text.split_once('/')?;
    let ip = u32::from(ip.parse::<Ipv4Addr>().ok()?);
    if prefix.is_empty() || !prefix.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let prefix = prefix.parse::<u8>().ok().filter(|p| (8..=30).contains(p))?;
    if ip & !mask(prefix) != 0 {
        return None;
    }
    PRIVATE
        .iter()
        .any(|(base, wide)| prefix >= *wide && ip & mask(*wide) == *base)
        .then_some(text)
}

/// 表单里地址与网段两栏的读取结果。
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    /// 固定地址；`None` 表示自动分配。
    pub address: Option<String>,
    /// 自动分配的网段；只在自动分配时可有。
    pub range: Option<String>,
}

/// 读取地址与网段两栏。地址留空即自动分配；`standard` 是所选加密模式（`None` 为尚未选择，不在此处判断）。
/// 错误是问题代码：`address`（地址无效）、`range`（网段无效）、`range_with_address`（填了固定地址又填网段）、
/// `auto_needs_standard`（前向保密网络须填写固定地址）。
pub fn plan(address: &str, range_text: &str, standard: Option<bool>) -> Result<Plan, &'static str> {
    let address = address.trim();
    let range_text = range_text.trim();
    if address.is_empty() {
        if standard == Some(false) {
            return Err("auto_needs_standard");
        }
        let range = match range_text {
            "" => None,
            text => Some(range(text).ok_or("range")?.to_owned()),
        };
        return Ok(Plan {
            address: None,
            range,
        });
    }
    let address = super::mesh_form::address(address).ok_or("address")?;
    if !range_text.is_empty() {
        return Err("range_with_address");
    }
    Ok(Plan {
        address: Some(address.to_owned()),
        range: None,
    })
}

/// `view.address_plan`：`{ mode, address, range, problem }`。`mode` 为 `auto` 或 `fixed`；有问题时 `address` 与 `range`
/// 为 `null`，`problem` 是 [`plan`] 的问题代码。
pub fn address_plan(args: &Value) -> Value {
    let standard = args.get("standard").and_then(Value::as_bool);
    let address = super::text(args, "address");
    let result = plan(address, super::text(args, "range"), standard);
    let mode = if address.trim().is_empty() {
        "auto"
    } else {
        "fixed"
    };
    match result {
        Ok(plan) => json!({
            "mode": mode, "address": plan.address, "range": plan.range, "problem": null,
        }),
        Err(problem) => json!({
            "mode": mode, "address": null, "range": null, "problem": problem,
        }),
    }
}

/// `view.address_acquiring`：快照里 `self.addressAcquisition` 为 `acquiring` 时的「正在取得虚拟地址」及原因，其余为 `null`。
/// `{ id, reasonId, action }`：`id` 是标题句，`reasonId` 是原因句（原因缺失或不认识时为 `null`，只显示标题），
/// `action` 为 `network_settings`（须指定或更改网段）或 `null`。
pub fn acquiring(status: &Value) -> Value {
    let Some(acquisition) = status
        .get("self")
        .and_then(|own| own.get("addressAcquisition"))
        .filter(|value| value.is_object())
    else {
        return Value::Null;
    };
    if super::text(acquisition, "state") != "acquiring" {
        return Value::Null;
    }
    let (reason, action) = match super::text(acquisition, "reason") {
        "need_range" => (Some("mesh.acquire.need_range"), Some("network_settings")),
        "ambiguous_range" => (
            Some("mesh.acquire.ambiguous_range"),
            Some("network_settings"),
        ),
        "exhausted" => (Some("mesh.acquire.exhausted"), Some("network_settings")),
        "initial_sync" => (Some("mesh.acquire.initial_sync"), None),
        "conflict" => (Some("mesh.acquire.conflict"), None),
        "save_failed" => (Some("mesh.acquire.save_failed"), None),
        "unavailable" => (Some("mesh.acquire.unavailable"), None),
        _ => (None, None),
    };
    json!({
        "id": "mesh.joining.assigning_address",
        "reasonId": reason,
        "action": action,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_canonical_private_and_between_8_and_30() {
        for good in [
            "10.0.0.0/8",
            " 192.168.50.0/24 ",
            "172.16.0.0/12",
            "100.64.0.0/10",
            "100.127.255.252/30",
        ] {
            assert_eq!(range(good), Some(good.trim()), "{good}");
        }
        for bad in [
            "",
            "10.0.0.0",
            "10.0.0.1/24",
            "10.0.0.0/7",
            "10.0.0.0/31",
            "10.0.0.0/+24",
            "10.0.0.0/024x",
            "11.0.0.0/8",
            "172.15.0.0/16",
            "172.32.0.0/16",
            "192.0.2.0/24",
            "100.128.0.0/16",
            "172.16.0.0/11",
            "100.0.0.0/8",
            "2001:db8::/32",
            "fd00::/8",
        ] {
            assert_eq!(range(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_blank_address_is_automatic_and_the_range_belongs_to_it() {
        assert_eq!(
            plan(" ", "", Some(true)),
            Ok(Plan {
                address: None,
                range: None
            })
        );
        assert_eq!(
            plan("", " 10.9.0.0/24 ", None),
            Ok(Plan {
                address: None,
                range: Some("10.9.0.0/24".into())
            })
        );
        assert_eq!(
            plan(" 10.9.0.5/24 ", "", Some(false)),
            Ok(Plan {
                address: Some("10.9.0.5/24".into()),
                range: None
            })
        );
        assert_eq!(plan("", "10.9.0.1/24", Some(true)), Err("range"));
        assert_eq!(plan("", "192.0.2.0/24", None), Err("range"));
        assert_eq!(plan("10.9.0.5/31", "", None), Err("address"));
        assert_eq!(
            plan("10.9.0.5/24", "10.9.0.0/24", None),
            Err("range_with_address")
        );
        // The address is judged before the range.
        assert_eq!(plan("10.9.0.5/31", "10.9.0.0/24", None), Err("address"));
        // Only the standard mode (the kernel's legacy kind) is given an automatic address.
        assert_eq!(plan("", "", Some(false)), Err("auto_needs_standard"));
        assert_eq!(
            plan("", "10.9.0.0/24", Some(false)),
            Err("auto_needs_standard")
        );
    }

    #[test]
    fn acquisition_names_the_reason_only_while_acquiring() {
        let status = |state: &str, reason: Value| json!({"self": {"addressAcquisition": {"state": state, "reason": reason}}});
        assert_eq!(acquiring(&json!({})), Value::Null);
        assert_eq!(acquiring(&json!({"self": {}})), Value::Null);
        assert_eq!(
            acquiring(&json!({"self": {"addressAcquisition": 1}})),
            Value::Null
        );
        assert_eq!(acquiring(&status("ready", Value::Null)), Value::Null);
        assert_eq!(acquiring(&status("other", json!("conflict"))), Value::Null);
        let waiting = acquiring(&status("acquiring", json!("need_range")));
        assert_eq!(waiting["reasonId"], "mesh.acquire.need_range");
        assert_eq!(waiting["action"], "network_settings");
        let sync = acquiring(&status("acquiring", json!("initial_sync")));
        assert_eq!(sync["id"], "mesh.joining.assigning_address");
        assert_eq!(sync["action"], Value::Null);
        for reason in [json!(null), json!("later"), json!(3)] {
            let unknown = acquiring(&status("acquiring", reason));
            assert_eq!(unknown["reasonId"], Value::Null);
            assert_eq!(unknown["id"], "mesh.joining.assigning_address");
        }
    }
}
