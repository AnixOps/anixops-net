//! The overview page's routing mode and TUN mode without GTK: what the core says, read into what the page shows.
//!
//! The core holds both (its `runtime_snapshot`: `routingMode` and `tunModeEnabled`) and decides what it accepts:
//! TUN mode connected or not (connected, it reconnects and goes back when the device cannot be made). This module reads the snapshot
//! ([`Network::read`]), names the commands that change them ([`Change`]) and turns what is known into the page's
//! sentences ([`shown`]). The Windows window does the same (`NetworkMode.cs`).

use client_strings::Language;
use serde_json::{json, Value};

/// How the core sends traffic: by the rules, all through the node, or directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routing {
    Rule,
    Global,
    Direct,
}

impl Routing {
    /// The modes in the order the page offers them.
    pub const ALL: [Routing; 3] = [Routing::Rule, Routing::Global, Routing::Direct];

    /// The name the core uses for the mode.
    pub fn name(self) -> &'static str {
        match self {
            Routing::Rule => "rule",
            Routing::Global => "global",
            Routing::Direct => "direct",
        }
    }

    /// The wording id of the mode's name.
    pub fn wording(self) -> &'static str {
        match self {
            Routing::Rule => "network.routing.rule",
            Routing::Global => "network.routing.global",
            Routing::Direct => "network.routing.direct",
        }
    }
}

/// The routing mode and TUN mode as the core holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    pub routing: Routing,
    /// Every application is carried through the TUN device (the next connection, or the running one).
    pub tun: bool,
    /// HTTPS decryption is on (`enable_https_mitm` / `disable_https_mitm`).
    pub decrypt: bool,
}

impl Network {
    /// The core's command that answers with its state. It takes no arguments.
    pub const COMMAND: &'static str = "runtime_snapshot";

    /// Reads the core's answer. A mode it does not name is the rule mode, as it is for the core; TUN mode is
    /// off until the core says it is on.
    pub fn read(answer: &Value) -> Self {
        Self {
            routing: match answer.get("routingMode").and_then(Value::as_str) {
                Some("global") => Routing::Global,
                Some("direct") => Routing::Direct,
                _ => Routing::Rule,
            },
            tun: answer.get("tunModeEnabled").and_then(Value::as_bool) == Some(true),
            decrypt: answer
                .get("httpsDecryptionEnabled")
                .and_then(Value::as_bool)
                == Some(true),
        }
    }
}

/// What the user asked to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Routing(Routing),
    Tun(bool),
    Decrypt(bool),
}

/// Whether the opt-in trace of the routing and TUN controls is on: `ANIXOPS_NET_TRACE` holds `network` (or
/// `all`, or `1`), read once. Off by default. The trace goes to stderr, one line per switch signal, ask,
/// queueing and flush, so a click that never reaches the daemon says where it stopped.
pub fn trace_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("ANIXOPS_NET_TRACE")
            .map(|value| trace_wanted(&value))
            .unwrap_or(false)
    })
}

/// Whether a value of `ANIXOPS_NET_TRACE` asks for this trace (a comma-separated list of topics).
pub fn trace_wanted(value: &str) -> bool {
    value
        .split(',')
        .any(|topic| matches!(topic.trim(), "network" | "all" | "1"))
}

/// Writes one line of the trace to stderr when it is on.
#[macro_export]
macro_rules! net_trace {
    ($($arg:tt)*) => {
        if $crate::network::trace_on() {
            eprintln!("[net-trace] {}", format_args!($($arg)*));
        }
    };
}

impl Change {
    /// Puts the change on what the window shows, as the user chose it.
    pub fn apply(self, network: &mut Network) {
        match self {
            Change::Routing(mode) => network.routing = mode,
            Change::Tun(on) => network.tun = on,
            Change::Decrypt(on) => network.decrypt = on,
        }
    }
}

/// Puts the changes that wait on what is shown, so a click that is kept stands on the controls until it is sent.
pub fn overlay(network: &mut Network, waiting: &[Change]) {
    for change in waiting {
        change.apply(network);
    }
}

/// Keeps a change the page could not take yet. A later change of the same control replaces the earlier one.
pub fn queue(waiting: &mut Vec<Change>, change: Change) {
    let same = |other: &Change| {
        matches!(
            (other, change),
            (Change::Routing(_), Change::Routing(_))
                | (Change::Tun(_), Change::Tun(_))
                | (Change::Decrypt(_), Change::Decrypt(_))
        )
    };
    waiting.retain(|other| !same(other));
    waiting.push(change);
}

impl Change {
    /// The core's command and its arguments.
    pub fn request(self) -> (&'static str, Value) {
        match self {
            Change::Routing(mode) => ("set_routing_mode", json!({ "mode": mode.name() })),
            Change::Tun(enabled) => ("set_tun_mode", json!({ "enabled": enabled })),
            Change::Decrypt(true) => ("enable_https_mitm", json!({})),
            Change::Decrypt(false) => ("disable_https_mitm", json!({})),
        }
    }
}

/// The words for a refusal of a network change. A coded refusal the window knows (`error.tun_on_failed: <English>`)
/// shows its own words with the core's English below as detail; any other refusal is shown as the core wrote it.
pub fn failure_text(language: Language, refusal: &str) -> String {
    let Some((code, english)) = refusal.split_once(": ") else {
        return refusal.to_owned();
    };
    let id = match code {
        "error.tun_on_failed" => "network.failure.tun_on_failed",
        "error.tun_off_failed" => "network.failure.tun_off_failed",
        "error.tun_switch_lost" => "network.failure.tun_switch_lost",
        _ => return refusal.to_owned(),
    };
    format!("{}\n{english}", client_strings::text(language, id))
}

/// The section as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub routing_title: String,
    /// The three modes and their names, in the order they are offered.
    pub choices: Vec<(Routing, String)>,
    /// The mode the core uses; `None` while it has not said.
    pub routing: Option<Routing>,
    /// Whether a change of the mode can be sent now (none is out). A click while it cannot is kept, not lost.
    pub routing_enabled: bool,
    /// Whether the control takes clicks. It does whenever the core answers and has said its state: a change
    /// that is out only makes later clicks wait, so the control is never greyed out under the user's hand (a
    /// click on a control that has just gone insensitive is swallowed by the toolkit).
    pub routing_sensitive: bool,
    pub tun_title: String,
    pub tun_on: bool,
    /// Whether a change of the switch can be sent now (none is out).
    pub tun_enabled: bool,
    /// Whether the switch takes clicks; see `routing_sensitive`.
    pub tun_sensitive: bool,
    /// What TUN mode does.
    pub tun_note: String,
    /// The name of the HTTPS decryption switch, and whether it is on.
    pub decrypt_title: String,
    pub decrypt_on: bool,
    /// Why the user's last change did not work, in the core's words.
    pub error: Option<String>,
}

/// The section for what is known now. `network` is `None` while the core does not say; `busy` is whether a
/// change of this section or the connect button is still out. Both switches work while connected: a TUN change
/// reconnects at once, and a refusal comes back in `failure`.
pub fn shown(
    language: Language,
    core_answers: bool,
    network: Option<&Network>,
    busy: bool,
    failure: Option<&str>,
) -> Shown {
    let text = |id: &str| client_strings::text(language, id).to_owned();
    let known = core_answers && network.is_some();
    let ready = known && !busy;
    Shown {
        routing_title: text("network.routing"),
        choices: Routing::ALL
            .into_iter()
            .map(|mode| (mode, text(mode.wording())))
            .collect(),
        routing: network.map(|network| network.routing),
        routing_enabled: ready,
        routing_sensitive: known,
        tun_title: text("network.tun"),
        tun_on: network.is_some_and(|network| network.tun),
        tun_enabled: ready,
        tun_sensitive: known,
        tun_note: text("network.tun.note"),
        decrypt_title: text("overview.decrypt"),
        decrypt_on: network.is_some_and(|network| network.decrypt),
        error: failure.map(|refusal| failure_text(language, refusal)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(routing: Routing, tun: bool) -> Network {
        Network {
            routing,
            tun,
            decrypt: false,
        }
    }

    #[test]
    fn a_change_that_waits_is_kept_and_the_latest_of_each_control_wins() {
        let mut waiting = Vec::new();
        queue(&mut waiting, Change::Tun(true));
        queue(&mut waiting, Change::Routing(Routing::Global));
        queue(&mut waiting, Change::Tun(false));
        assert_eq!(
            waiting,
            vec![Change::Routing(Routing::Global), Change::Tun(false)]
        );
    }

    #[test]
    fn waiting_changes_stand_on_what_is_shown() {
        let mut shown = network(Routing::Rule, true);
        overlay(
            &mut shown,
            &[Change::Routing(Routing::Direct), Change::Tun(false)],
        );
        assert_eq!(shown, network(Routing::Direct, false));
        overlay(&mut shown, &[]);
        assert_eq!(shown, network(Routing::Direct, false));
    }

    #[test]
    fn the_trace_is_asked_for_by_name() {
        assert!(trace_wanted("network"));
        assert!(trace_wanted("mesh, network"));
        assert!(trace_wanted("all") && trace_wanted("1"));
        assert!(!trace_wanted("") && !trace_wanted("mesh") && !trace_wanted("0"));
    }

    #[test]
    fn the_controls_take_clicks_while_a_change_is_out() {
        // Busy: nothing is sent now, but the control stays operable and the click waits.
        let busy = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, false)),
            true,
            None,
        );
        assert!(!busy.routing_enabled && !busy.tun_enabled);
        assert!(busy.routing_sensitive && busy.tun_sensitive);
        // Without an answer from the core there is nothing to click.
        let silent = shown(Language::English, false, None, false, None);
        assert!(!silent.routing_sensitive && !silent.tun_sensitive);
        let unknown = shown(Language::English, true, None, false, None);
        assert!(!unknown.routing_sensitive && !unknown.tun_sensitive);
    }

    #[test]
    fn the_core_snapshot_is_read() {
        let read = Network::read(
            &json!({ "routingMode": "global", "tunModeEnabled": true, "platform": "linux" }),
        );
        assert_eq!(read, network(Routing::Global, true));
        assert_eq!(
            Network::read(&json!({ "routingMode": "direct", "tunModeEnabled": false })),
            network(Routing::Direct, false)
        );
    }

    #[test]
    fn what_is_missing_reads_as_the_defaults() {
        let defaults = network(Routing::Rule, false);
        assert_eq!(Network::read(&json!({})), defaults);
        assert_eq!(Network::read(&Value::Null), defaults);
        assert_eq!(
            Network::read(&json!({ "routingMode": "whatever", "tunModeEnabled": "yes" })),
            defaults
        );
    }

    #[test]
    fn the_commands_carry_the_names_the_core_accepts() {
        assert_eq!(Network::COMMAND, "runtime_snapshot");
        for (mode, name) in [
            (Routing::Rule, "rule"),
            (Routing::Global, "global"),
            (Routing::Direct, "direct"),
        ] {
            assert_eq!(
                Change::Routing(mode).request(),
                ("set_routing_mode", json!({ "mode": name }))
            );
        }
        assert_eq!(
            Change::Tun(true).request(),
            ("set_tun_mode", json!({ "enabled": true }))
        );
        assert_eq!(
            Change::Tun(false).request(),
            ("set_tun_mode", json!({ "enabled": false }))
        );
    }

    #[test]
    fn the_modes_are_offered_in_order_in_the_interface_language() {
        let page = shown(
            Language::Chinese,
            true,
            Some(&network(Routing::Global, false)),
            false,
            None,
        );
        assert_eq!(page.routing_title, "分流模式");
        let names: Vec<&str> = page.choices.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(names, ["规则", "全局", "直连"]);
        let modes: Vec<Routing> = page.choices.iter().map(|(mode, _)| *mode).collect();
        assert_eq!(modes, Routing::ALL);
        assert_eq!(page.routing, Some(Routing::Global));
        assert_eq!(page.tun_title, "TUN 模式");
        assert_eq!(
            page.tun_note,
            "TUN 模式接管所有应用的流量；关闭时只设置系统代理。"
        );

        let english = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, true)),
            false,
            None,
        );
        let names: Vec<&str> = english
            .choices
            .iter()
            .map(|(_, name)| name.as_str())
            .collect();
        assert_eq!(names, ["Rule", "Global", "Direct"]);
        assert!(english.tun_on);
    }

    #[test]
    fn without_the_core_nothing_can_be_changed() {
        let page = shown(Language::English, false, None, false, None);
        assert!(!page.routing_enabled && !page.tun_enabled);
        assert_eq!(page.routing, None);
        assert!(!page.tun_on);

        // Answering, but the first answer has not come yet.
        let waiting = shown(Language::English, true, None, false, None);
        assert!(!waiting.routing_enabled && !waiting.tun_enabled);
    }

    #[test]
    fn while_a_change_is_out_nothing_else_can_be_changed() {
        let page = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, false)),
            true,
            None,
        );
        assert!(!page.routing_enabled && !page.tun_enabled);
    }

    #[test]
    fn tun_mode_and_the_routing_mode_are_switched_connected_or_not() {
        // The page no longer knows whether the engine runs: the core reconnects for a TUN change itself.
        let idle = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, true)),
            false,
            None,
        );
        assert!(idle.routing_enabled && idle.tun_enabled);
        assert!(idle.tun_on);
    }

    #[test]
    fn the_cores_refusal_is_shown_as_it_is() {
        let page = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, false)),
            false,
            Some("the helper was not allowed"),
        );
        assert_eq!(page.error.as_deref(), Some("the helper was not allowed"));
    }

    #[test]
    fn the_tun_refusal_codes_are_shown_in_the_interface_language_with_the_english_as_detail() {
        let english = "TUN mode could not be turned on, the connection is as before: no device";
        let refusal = format!("error.tun_on_failed: {english}");
        assert_eq!(
            failure_text(Language::Chinese, &refusal),
            format!("TUN 模式开启失败，连接保持原状。\n{english}")
        );
        assert_eq!(
            failure_text(Language::TraditionalChinese, "error.tun_off_failed: x"),
            "TUN 模式關閉失敗，連線保持原狀。\nx"
        );
        assert_eq!(
            failure_text(Language::English, "error.tun_switch_lost: x"),
            "TUN mode could not be switched and the connection did not come back. Connect again.\nx"
        );
        let page = shown(
            Language::Chinese,
            true,
            Some(&network(Routing::Rule, false)),
            false,
            Some(&refusal),
        );
        assert!(page
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with("TUN 模式开启失败")));
        // A code the window does not know, and a plain refusal, stay as the core wrote them.
        assert_eq!(
            failure_text(Language::Chinese, "error.other: x"),
            "error.other: x"
        );
        assert_eq!(failure_text(Language::Chinese, "no device"), "no device");
    }
}
