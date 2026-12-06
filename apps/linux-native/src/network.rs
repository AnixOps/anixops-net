//! The overview page's routing mode and TUN mode without GTK: what the core says, read into what the page shows.
//!
//! The core holds both (its `runtime_snapshot`: `routingMode` and `tunModeEnabled`) and decides what it accepts:
//! TUN mode only while disconnected, and only when the device can be made. This module reads the snapshot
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
    /// The next connection carries every application through the TUN device.
    pub tun: bool,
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
        }
    }
}

/// What the user asked to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Routing(Routing),
    Tun(bool),
}

impl Change {
    /// The core's command and its arguments.
    pub fn request(self) -> (&'static str, Value) {
        match self {
            Change::Routing(mode) => ("set_routing_mode", json!({ "mode": mode.name() })),
            Change::Tun(enabled) => ("set_tun_mode", json!({ "enabled": enabled })),
        }
    }
}

/// The section as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub routing_title: String,
    /// The three modes and their names, in the order they are offered.
    pub choices: Vec<(Routing, String)>,
    /// The mode the core uses; `None` while it has not said.
    pub routing: Option<Routing>,
    /// Whether the mode can be changed now.
    pub routing_enabled: bool,
    pub tun_title: String,
    pub tun_on: bool,
    /// Whether the switch can be turned now.
    pub tun_enabled: bool,
    /// What TUN mode does.
    pub tun_note: String,
    /// Why the switch cannot be turned while the core answers: it is connected.
    pub tun_hint: Option<String>,
    /// Why the user's last change did not work, in the core's words.
    pub error: Option<String>,
}

/// The section for what is known now. `network` is `None` while the core does not say; `connected` is whether
/// the engine runs (the core switches TUN mode only while it does not); `busy` is whether a change of this
/// section or the connect button is still out.
pub fn shown(
    language: Language,
    core_answers: bool,
    network: Option<&Network>,
    connected: bool,
    busy: bool,
    failure: Option<&str>,
) -> Shown {
    let text = |id: &str| client_strings::text(language, id).to_owned();
    let ready = core_answers && network.is_some() && !busy;
    Shown {
        routing_title: text("network.routing"),
        choices: Routing::ALL
            .into_iter()
            .map(|mode| (mode, text(mode.wording())))
            .collect(),
        routing: network.map(|network| network.routing),
        routing_enabled: ready,
        tun_title: text("network.tun"),
        tun_on: network.is_some_and(|network| network.tun),
        tun_enabled: ready && !connected,
        tun_note: text("network.tun.note"),
        tun_hint: (core_answers && network.is_some() && connected)
            .then(|| text("network.tun.connected")),
        error: failure.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(routing: Routing, tun: bool) -> Network {
        Network { routing, tun }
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
        let page = shown(Language::English, false, None, false, false, None);
        assert!(!page.routing_enabled && !page.tun_enabled);
        assert_eq!(page.routing, None);
        assert!(!page.tun_on);
        assert_eq!(page.tun_hint, None);

        // Answering, but the first answer has not come yet.
        let waiting = shown(Language::English, true, None, false, false, None);
        assert!(!waiting.routing_enabled && !waiting.tun_enabled);
    }

    #[test]
    fn while_a_change_is_out_nothing_else_can_be_changed() {
        let page = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, false)),
            false,
            true,
            None,
        );
        assert!(!page.routing_enabled && !page.tun_enabled);
    }

    #[test]
    fn tun_mode_is_switched_only_while_disconnected_but_the_routing_mode_always() {
        let idle = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, false)),
            false,
            false,
            None,
        );
        assert!(idle.routing_enabled && idle.tun_enabled);
        assert_eq!(idle.tun_hint, None);

        let connected = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, true)),
            true,
            false,
            None,
        );
        assert!(connected.routing_enabled);
        assert!(!connected.tun_enabled);
        assert_eq!(
            connected.tun_hint.as_deref(),
            Some("Disconnect first to switch TUN mode.")
        );
    }

    #[test]
    fn the_cores_refusal_is_shown_as_it_is() {
        let page = shown(
            Language::English,
            true,
            Some(&network(Routing::Rule, false)),
            false,
            false,
            Some("the helper was not allowed"),
        );
        assert_eq!(page.error.as_deref(), Some("the helper was not allowed"));
    }
}
