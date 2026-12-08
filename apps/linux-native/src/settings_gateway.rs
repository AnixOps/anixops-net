//! Settings › Network › Gateway mode (网关模式): what the page says, decided here and tested without a window. The
//! core answers `gateway_status` and takes `set_gateway {enabled}`; the gateway is never saved, so it is read every
//! time the window asks and is off after a disconnect.

use serde_json::Value;

use crate::Language;

pub const STATUS: &str = "gateway_status";
pub const SET: &str = "set_gateway";

fn text(language: Language, id: &str) -> &'static str {
    client_strings::text(language, id)
}

/// What `gateway_status` answers.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Gateway {
    pub on: bool,
    pub available: bool,
    pub reason: Option<String>,
    /// Why the core turned the gateway off by itself (`settings_changed`), when it did.
    pub ended: Option<String>,
    pub lan_addresses: Vec<String>,
    pub dns: String,
    pub forwarding_on: bool,
    pub firewall_blocks: bool,
    pub firewall_hint: Option<String>,
}

impl Gateway {
    /// Reads the answer; what is missing is read as off and unavailable.
    pub fn read(answer: &Value) -> Self {
        let flag = |key: &str| answer.get(key).and_then(Value::as_bool).unwrap_or(false);
        let words = |key: &str| answer.get(key).and_then(Value::as_str).map(str::to_owned);
        Self {
            on: flag("on"),
            available: flag("available"),
            reason: words("reason"),
            ended: words("ended"),
            lan_addresses: answer
                .get("lanAddresses")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            dns: words("dns").unwrap_or_default(),
            forwarding_on: answer.get("forwarding").and_then(Value::as_str) == Some("on"),
            firewall_blocks: answer.get("firewall").and_then(Value::as_str) == Some("may_block"),
            firewall_hint: words("firewallHint").filter(|hint| !hint.is_empty()),
        }
    }
}

/// The page as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub on: bool,
    /// The switch can be used: the gateway can be turned on, or it is on and can be turned off.
    pub sensitive: bool,
    /// Why it cannot be turned on, or empty.
    pub reason: String,
    /// Why the core turned the gateway off by itself, or empty; shown only while the switch is off.
    pub ended: String,
    /// The three rows (router, DNS, forwarding) are shown while the gateway is on.
    pub details: bool,
    pub router: String,
    pub dns: String,
    pub forwarding: String,
    /// The firewall warning and the command to copy, or empty.
    pub firewall: String,
    pub hint: String,
}

/// The addresses a device is to enter as its router, joined by "or" as the macOS page does.
fn join_addresses(language: Language, addresses: &[String]) -> String {
    let or = match language {
        Language::English => " or ",
        _ => "或",
    };
    addresses.join(or)
}

pub fn shown(language: Language, gateway: &Gateway) -> Shown {
    let reason = match gateway.reason.as_deref() {
        Some("not_connected") => text(language, "gateway.reason.not_connected"),
        Some("needs_tun") => text(language, "gateway.reason.needs_tun"),
        Some("no_privilege") => text(language, "gateway.reason.no_privilege"),
        _ => "",
    };
    let ended = match gateway.ended.as_deref() {
        Some("settings_changed") => text(language, "gateway.ended.settings_changed"),
        _ => "",
    };
    let router = if gateway.lan_addresses.is_empty() {
        text(language, "gateway.router.none").to_owned()
    } else {
        join_addresses(language, &gateway.lan_addresses)
    };
    let blocks = gateway.on && gateway.firewall_blocks;
    Shown {
        on: gateway.on,
        sensitive: gateway.available || gateway.on,
        reason: if gateway.on {
            String::new()
        } else {
            reason.to_owned()
        },
        ended: if gateway.on {
            String::new()
        } else {
            ended.to_owned()
        },
        details: gateway.on,
        router,
        dns: gateway.dns.clone(),
        forwarding: text(
            language,
            if gateway.forwarding_on {
                "gateway.forwarding.on"
            } else {
                "gateway.forwarding.off"
            },
        )
        .to_owned(),
        firewall: if blocks {
            text(language, "gateway.firewall").to_owned()
        } else {
            String::new()
        },
        hint: if blocks {
            gateway.firewall_hint.clone().unwrap_or_default()
        } else {
            String::new()
        },
    }
}

/// The words for a refusal of the gateway: a coded one the window knows shows its own words with the core's English
/// below; any other is shown as the core wrote it.
pub fn failure_text(language: Language, refusal: &str) -> String {
    let Some((code, english)) = refusal.split_once(": ") else {
        return refusal.to_owned();
    };
    let id = match code {
        "error.gateway_not_authorized" => "gateway.failure.not_authorized",
        "error.gateway_failed" => "gateway.failure.failed",
        "error.gateway_no_lan" => "gateway.failure.no_lan",
        "error.gateway_not_connected" => "gateway.reason.not_connected",
        "error.gateway_needs_tun" => "gateway.reason.needs_tun",
        "error.gateway_no_privilege" => "gateway.reason.no_privilege",
        _ => return refusal.to_owned(),
    };
    format!("{}\n{english}", text(language, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(on: bool, available: bool, reason: Option<&str>) -> Value {
        json!({
            "on": on, "available": available, "reason": reason,
            "lanAddresses": ["192.168.1.10", "10.0.0.5"], "dns": "198.18.0.2",
            "forwarding": if on { "on" } else { "off" }, "firewall": "ok", "firewallHint": null,
        })
    }

    #[test]
    fn the_answer_is_read_and_a_missing_one_is_off_and_unavailable() {
        let read = Gateway::read(&answer(true, true, None));
        assert!(read.on && read.available && read.forwarding_on && !read.firewall_blocks);
        assert_eq!(read.lan_addresses, ["192.168.1.10", "10.0.0.5"]);
        assert_eq!(read.dns, "198.18.0.2");
        assert_eq!(Gateway::read(&Value::Null), Gateway::default());
    }

    #[test]
    fn off_and_disconnected_the_switch_waits_and_says_why() {
        let page = shown(
            Language::Chinese,
            &Gateway::read(&answer(false, false, Some("not_connected"))),
        );
        assert!(!page.sensitive && !page.on && !page.details);
        assert_eq!(page.reason, "请先连接。");
        let page = shown(
            Language::English,
            &Gateway::read(&answer(false, false, Some("needs_tun"))),
        );
        assert_eq!(page.reason, "Gateway mode needs TUN mode.");
        let page = shown(
            Language::TraditionalChinese,
            &Gateway::read(&answer(false, false, Some("no_privilege"))),
        );
        assert_eq!(page.reason, "沒有修改轉送設定的權限。");
    }

    #[test]
    fn the_core_turning_it_off_by_itself_is_said_only_while_off() {
        let mut off = answer(false, true, None);
        off["ended"] = json!("settings_changed");
        let read = Gateway::read(&off);
        assert_eq!(read.ended.as_deref(), Some("settings_changed"));
        assert_eq!(
            shown(Language::Chinese, &read).ended,
            "其他程序修改了转发设置，网关模式已关闭。"
        );
        assert_eq!(
            shown(Language::English, &read).ended,
            "Another program changed the forwarding settings. Gateway mode is off."
        );
        // On again, or a reason this window does not know, or no `ended` at all: nothing is said.
        let mut on = answer(true, true, None);
        on["ended"] = json!("settings_changed");
        assert!(shown(Language::Chinese, &Gateway::read(&on))
            .ended
            .is_empty());
        off["ended"] = json!("something_new");
        assert!(shown(Language::Chinese, &Gateway::read(&off))
            .ended
            .is_empty());
        off["ended"] = Value::Null;
        assert_eq!(Gateway::read(&off).ended, None);
        assert!(shown(
            Language::Chinese,
            &Gateway::read(&answer(false, true, None))
        )
        .ended
        .is_empty());
    }

    #[test]
    fn available_the_switch_works_with_no_reason() {
        let page = shown(
            Language::Chinese,
            &Gateway::read(&answer(false, true, None)),
        );
        assert!(page.sensitive && page.reason.is_empty() && !page.details);
    }

    #[test]
    fn on_it_shows_the_addresses_the_devices_enter() {
        let page = shown(Language::Chinese, &Gateway::read(&answer(true, true, None)));
        assert!(page.on && page.sensitive && page.details);
        assert_eq!(page.router, "192.168.1.10或10.0.0.5");
        assert_eq!(page.dns, "198.18.0.2");
        assert_eq!(page.forwarding, "已开启");
        let english = shown(Language::English, &Gateway::read(&answer(true, true, None)));
        assert_eq!(english.router, "192.168.1.10 or 10.0.0.5");
        assert_eq!(english.forwarding, "On");
    }

    #[test]
    fn a_gateway_that_is_on_can_still_be_turned_off_when_the_connection_went() {
        let page = shown(
            Language::Chinese,
            &Gateway::read(&answer(true, false, Some("not_connected"))),
        );
        assert!(page.sensitive, "it can be turned off");
        assert!(page.reason.is_empty());
    }

    #[test]
    fn no_local_network_is_said_in_words() {
        let mut gateway = Gateway::read(&answer(true, true, None));
        gateway.lan_addresses.clear();
        assert_eq!(shown(Language::Chinese, &gateway).router, "没有连上局域网");
    }

    #[test]
    fn the_firewall_warning_and_command_show_only_while_on() {
        let mut gateway = Gateway::read(&answer(true, true, None));
        gateway.firewall_blocks = true;
        gateway.firewall_hint = Some("sudo ufw route allow in on eth0 out on anxtun0".into());
        let page = shown(Language::Chinese, &gateway);
        assert!(page.firewall.contains("防火墙"));
        assert_eq!(page.hint, "sudo ufw route allow in on eth0 out on anxtun0");
        gateway.on = false;
        let page = shown(Language::Chinese, &gateway);
        assert!(page.firewall.is_empty() && page.hint.is_empty());
    }

    #[test]
    fn refusals_are_worded_in_the_interface_language_with_the_english_as_detail() {
        assert_eq!(
            failure_text(
                Language::Chinese,
                "error.gateway_not_authorized: the administrator did not allow it"
            ),
            "未获得管理员授权，网关模式未开启。\nthe administrator did not allow it"
        );
        assert_eq!(
            failure_text(
                Language::English,
                "error.gateway_needs_tun: gateway mode needs TUN mode"
            ),
            "Gateway mode needs TUN mode.\ngateway mode needs TUN mode"
        );
        assert_eq!(
            failure_text(Language::Chinese, "something else"),
            "something else"
        );
        assert_eq!(
            failure_text(Language::Chinese, "error.other: x"),
            "error.other: x"
        );
    }
}
