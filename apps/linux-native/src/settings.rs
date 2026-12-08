//! The settings window without GTK: what the core says, read into what the window shows, and the commands that
//! change it.
//!
//! The settings are a window of their own with six tabs ([`TABS`]), as the macOS Settings are. The core holds almost
//! all of them: the login entry, connecting on launch and blocking QUIC (its `runtime_snapshot`, changed by
//! `save_preferences` and `set_block_quic`), the notification switches (`notification_settings`), the Wi-Fi rules
//! (`on_demand_settings`), crash reports, the metrics endpoint and the install check (`health_status`,
//! `set_crash_reports`, `set_metrics`). The colour scheme and the language are the window's own ([`UiPrefs`]).
//! The Windows window does the same (`Settings.cs`).

use std::path::PathBuf;

use client_strings::{format, text, Language};
use serde_json::{json, Map, Value};

use crate::launch::Appearance;

/// The tabs, in order: the ids `--settings-tab` takes.
pub const TABS: [&str; 6] = [
    "general",
    "network",
    "appearance",
    "notifications",
    "privacy",
    "advanced",
];

/// The wording id of a tab's name.
pub fn tab_wording(tab: &str) -> &'static str {
    match tab {
        "network" => "settings.tab.network",
        "appearance" => "settings.tab.appearance",
        "notifications" => "settings.tab.notifications",
        "privacy" => "settings.tab.privacy",
        "advanced" => "settings.tab.advanced",
        _ => "settings.tab.general",
    }
}

/// The name of a symbolic icon of the icon theme for a tab.
pub fn tab_icon(tab: &str) -> &'static str {
    match tab {
        "network" => "network-wired-symbolic",
        "appearance" => "applications-graphics-symbolic",
        "notifications" => "preferences-system-notifications-symbolic",
        "privacy" => "security-high-symbolic",
        "advanced" => "emblem-system-symbolic",
        _ => "preferences-system-symbolic",
    }
}

/// The full text of the terms and of the privacy policy, in the public repository.
pub const TERMS_URL: &str = "https://github.com/AnixOps/anixops-net/blob/main/TERMS.md";
pub const PRIVACY_URL: &str = "https://github.com/AnixOps/anixops-net/blob/main/PRIVACY.md";

/// The core's commands that answer with the settings, and the ones that change them.
pub const SNAPSHOT: &str = "runtime_snapshot";
pub const HEALTH: &str = "health_status";
pub const NOTIFICATIONS: &str = "notification_settings";
pub const ON_DEMAND: &str = "on_demand_settings";
pub const SAVE_PREFERENCES: &str = "save_preferences";
pub const SET_BLOCK_QUIC: &str = "set_block_quic";
pub const SET_CRASH_REPORTS: &str = "set_crash_reports";
pub const SET_METRICS: &str = "set_metrics";
pub const VALIDATE: &str = "validate_configuration";
pub const RESTART: &str = "restart_service";
pub const RESTORE: &str = "restore_network_settings";
pub const AGENT_ACCESS: &str = "agent_access";
pub const SET_AGENT_ACCESS: &str = "set_agent_access";
pub const AGENT_ACCESS_LOG: &str = "agent_access_log";
pub const CLEAR_AGENT_ACCESS_LOG: &str = "clear_agent_access_log";

/// What the core says about itself and the preferences in its `runtime_snapshot`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Basics {
    pub start_after_login: bool,
    pub auto_connect: bool,
    pub block_quic: bool,
    /// TUN mode is on (the next connection, or the running one).
    pub tun: bool,
    /// Subscriptions update by themselves, the engine is started again after it stopped by itself, and the fastest
    /// node is picked every 30 minutes.
    pub auto_update_subscriptions: bool,
    pub auto_recover: bool,
    pub auto_fastest: bool,
    /// The core's own words for its state (`Running`, `Stopped`) and the address it listens on.
    pub core_label: String,
    pub core_detail: Option<String>,
    /// The system proxy's state (`Enabled`, `Disabled`, `Not used`, `Unavailable`).
    pub proxy_label: String,
}

impl Basics {
    pub fn read(answer: &Value) -> Self {
        let flag = |name: &str| answer.get(name).and_then(Value::as_bool) == Some(true);
        let fact = |name: &str, key: &str| {
            answer
                .get(name)
                .and_then(|fact| fact.get(key))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        Self {
            start_after_login: flag("startAfterLogin"),
            auto_connect: flag("autoConnect"),
            block_quic: flag("blockQuic"),
            tun: flag("tunModeEnabled"),
            auto_update_subscriptions: flag("autoSubscriptionRefresh"),
            auto_recover: flag("autoRecoverCore"),
            auto_fastest: flag("autoSelectFastestNode"),
            core_label: fact("core", "label").unwrap_or_default(),
            core_detail: fact("core", "detail").filter(|detail| !detail.is_empty()),
            proxy_label: fact("proxy", "label").unwrap_or_default(),
        }
    }
}

/// The arguments of `save_preferences` for the five switches that command holds.
pub fn preference_args(
    start_after_login: bool,
    auto_connect: bool,
    auto_update_subscriptions: bool,
    auto_recover: bool,
    auto_fastest: bool,
) -> Value {
    json!({ "preferences": {
        "startAfterLogin": start_after_login,
        "autoConnect": auto_connect,
        "autoSubscriptionRefresh": auto_update_subscriptions,
        "autoRecoverCore": auto_recover,
        "autoSelectFastestNode": auto_fastest,
    } })
}

/// What the core says in its `health_status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    pub crash_reports: bool,
    pub metrics_enabled: bool,
    pub metrics_address: Option<String>,
    pub metrics_error: Option<String>,
    /// `verified`, `unverified`, `damaged`, `invalid` or `checking`.
    pub integrity: String,
    pub cold_start_ms: Option<u64>,
}

impl Health {
    pub fn read(answer: &Value) -> Self {
        let flag = |name: &str| answer.get(name).and_then(Value::as_bool) == Some(true);
        let line = |name: &str| {
            answer
                .get(name)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        Self {
            crash_reports: flag("crashReports"),
            metrics_enabled: flag("metricsEnabled"),
            metrics_address: line("metricsAddress"),
            metrics_error: line("metricsError"),
            integrity: line("integrity").unwrap_or_else(|| "checking".to_owned()),
            cold_start_ms: answer.get("coldStartMs").and_then(Value::as_u64),
        }
    }
}

/// The three notification switches of the core. The window has one switch for all three; the answer is kept whole so
/// that an update says everything the core holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Notifications {
    raw: Value,
}

impl Notifications {
    const KEYS: [&'static str; 3] = ["scripts", "connection", "subscriptions"];

    pub fn read(answer: &Value) -> Self {
        Self {
            raw: answer.clone(),
        }
    }

    /// On while any of the kinds is on; a kind the core does not name is on, as it is for the core.
    pub fn any(&self) -> bool {
        Self::KEYS
            .iter()
            .any(|key| self.raw.get(*key).and_then(Value::as_bool) != Some(false))
    }

    /// The arguments that turn every kind on or off, in the window's language.
    pub fn args(language: Language, on: bool) -> Value {
        json!({
            "update": {
                "scripts": on,
                "connection": on,
                "subscriptions": on,
                "language": language.id(),
            },
            "language": language.id(),
        })
    }

    /// The question that reads the switches without changing them.
    pub fn ask(language: Language) -> Value {
        json!({ "language": language.id() })
    }
}

/// What to do on a kind of network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Connect,
    Disconnect,
    Ignore,
}

impl Action {
    /// The actions in the order the pop-up offers them.
    pub const ALL: [Action; 3] = [Action::Connect, Action::Disconnect, Action::Ignore];

    pub fn name(self) -> &'static str {
        match self {
            Action::Connect => "connect",
            Action::Disconnect => "disconnect",
            Action::Ignore => "ignore",
        }
    }

    pub fn parse(name: &str) -> Action {
        match name {
            "disconnect" => Action::Disconnect,
            "ignore" => Action::Ignore,
            _ => Action::Connect,
        }
    }

    pub fn wording(self) -> &'static str {
        match self {
            Action::Connect => "overview.connect",
            Action::Disconnect => "overview.disconnect",
            Action::Ignore => "settings.on_demand.keep",
        }
    }
}

/// One Wi-Fi network by name and what to do on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub ssid: String,
    pub action: Action,
}

/// The core's Wi-Fi rules. The answer is kept whole, so that a change keeps what the window does not show (the
/// cellular choice) and sends the whole thing back, as the core takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct OnDemand {
    raw: Value,
}

impl OnDemand {
    pub fn read(answer: &Value) -> Self {
        Self {
            raw: if answer.is_object() {
                answer.clone()
            } else {
                json!({})
            },
        }
    }

    pub fn enabled(&self) -> bool {
        self.raw.get("enabled").and_then(Value::as_bool) == Some(true)
    }

    pub fn other_wifi(&self) -> Action {
        self.action("otherWifi")
    }

    /// Ethernet and the networks that are not Wi-Fi.
    pub fn other(&self) -> Action {
        self.action("other")
    }

    fn action(&self, key: &str) -> Action {
        Action::parse(self.raw.get(key).and_then(Value::as_str).unwrap_or(""))
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.raw
            .get("wifi")
            .and_then(Value::as_array)
            .map(|rules| {
                rules
                    .iter()
                    .filter_map(|rule| {
                        Some(Rule {
                            ssid: rule.get("ssid")?.as_str()?.to_owned(),
                            action: Action::parse(
                                rule.get("action").and_then(Value::as_str).unwrap_or(""),
                            ),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The arguments of `on_demand_settings` that save these rules after a change.
    pub fn update(&self, change: Edit) -> Value {
        let mut next: Map<String, Value> = self.raw.as_object().cloned().unwrap_or_default();
        let mut rules = self.rules();
        match change {
            Edit::Enabled(on) => {
                next.insert("enabled".to_owned(), json!(on));
            }
            Edit::OtherWifi(action) => {
                next.insert("otherWifi".to_owned(), json!(action.name()));
            }
            Edit::Other(action) => {
                next.insert("other".to_owned(), json!(action.name()));
            }
            Edit::Add(ssid, action) => {
                // A name that is already there is changed, not added a second time.
                match rules.iter_mut().find(|rule| rule.ssid == ssid) {
                    Some(rule) => rule.action = action,
                    None => rules.push(Rule { ssid, action }),
                }
            }
            Edit::Set(ssid, action) => {
                if let Some(rule) = rules.iter_mut().find(|rule| rule.ssid == ssid) {
                    rule.action = action;
                }
            }
            Edit::Remove(ssid) => rules.retain(|rule| rule.ssid != ssid),
        }
        next.insert(
            "wifi".to_owned(),
            Value::Array(
                rules
                    .iter()
                    .map(|rule| json!({ "ssid": rule.ssid, "action": rule.action.name() }))
                    .collect(),
            ),
        );
        // The window always sends the enabled flag and the two choices it shows.
        next.entry("enabled".to_owned()).or_insert(json!(false));
        json!({ "update": Value::Object(next) })
    }
}

/// What the user changed in the Wi-Fi rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Enabled(bool),
    OtherWifi(Action),
    Other(Action),
    Add(String, Action),
    Set(String, Action),
    Remove(String),
}

/// A Wi-Fi name the core takes: 1 to 32 bytes, not only space.
pub fn ssid_valid(ssid: &str) -> bool {
    !ssid.trim().is_empty() && ssid.len() <= 32
}

/// Everything the window shows that the core holds, as one answer of the questions it asks.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub basics: Basics,
    pub health: Health,
    pub notifications: Notifications,
    pub on_demand: OnDemand,
    pub gateway: crate::settings_gateway::Gateway,
    pub agent: AgentAccess,
    pub agent_log: Vec<AgentLogEntry>,
}

/// What the user lets AI tools do, as the core holds it (`agent_access`, changed by `set_agent_access`). Off by
/// default. The core keeps one for the whole machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentAccess {
    /// AI tools may read the client's state.
    pub read: bool,
    /// AI tools may ask for actions, each confirmed by the user.
    pub act: bool,
    /// How much of a captured request they see: one of [`AgentAccess::LEVELS`].
    pub content: String,
}

impl Default for AgentAccess {
    /// Everything off, as the core starts.
    fn default() -> Self {
        Self {
            read: false,
            act: false,
            content: "summary".to_owned(),
        }
    }
}

impl AgentAccess {
    /// The levels in the order the pop-up offers them.
    pub const LEVELS: [&'static str; 3] = ["summary", "headers", "bodies"];

    pub fn read(answer: &Value) -> Self {
        let flag = |name: &str| answer.get(name).and_then(Value::as_bool) == Some(true);
        let content = answer
            .get("content")
            .and_then(Value::as_str)
            .filter(|level| Self::LEVELS.contains(level))
            .unwrap_or("summary");
        Self {
            read: flag("read"),
            act: flag("act"),
            content: content.to_owned(),
        }
    }

    /// The position of the level in the pop-up.
    pub fn level_index(&self) -> u32 {
        Self::LEVELS
            .iter()
            .position(|level| *level == self.content)
            .unwrap_or(0) as u32
    }

    /// The arguments of `set_agent_access`. The action switch is left out (the core keeps what it holds) unless
    /// it is given.
    pub fn args(read: bool, content: &str, act: Option<bool>) -> Value {
        let mut args = json!({ "read": read, "content": content });
        if let (Some(act), Some(map)) = (act, args.as_object_mut()) {
            map.insert("act".to_owned(), Value::Bool(act));
        }
        args
    }
}

/// One request of an AI tool and what came of it, from `agent_access_log`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLogEntry {
    /// Unix time in milliseconds.
    pub at_ms: u64,
    /// The request: `status`, `nodes`, `logs`, an engine command, or an action's kind.
    pub call: String,
    /// `allowed`, `granted`, `denied`, `no_answer` or `refused`.
    pub outcome: String,
}

impl AgentLogEntry {
    /// The entries of the core's log (oldest first), newest first, at most `most` of them; what cannot be read
    /// is left out.
    pub fn read_all(answer: &Value, most: usize) -> Vec<Self> {
        let Some(items) = answer.as_array() else {
            return Vec::new();
        };
        items
            .iter()
            .rev()
            .filter_map(|item| {
                Some(Self {
                    at_ms: item.get("at_ms")?.as_u64()?,
                    call: item
                        .get("call")?
                        .as_str()
                        .filter(|call| !call.is_empty())?
                        .to_owned(),
                    outcome: item
                        .get("outcome")
                        .and_then(Value::as_str)
                        .unwrap_or("refused")
                        .to_owned(),
                })
            })
            .take(most)
            .collect()
    }
}

/// The wording id of a level of request content; the narrowest for one that is not known.
pub fn agent_content_wording(level: &str) -> &'static str {
    match level {
        "headers" => "settings.agent_content.headers",
        "bodies" => "settings.agent_content.bodies",
        _ => "settings.agent_content.summary",
    }
}

/// The wording id of what came of one request of an AI tool.
pub fn agent_outcome_wording(outcome: &str) -> &'static str {
    match outcome {
        "allowed" => "settings.agent_log.outcome.allowed",
        "granted" => "settings.agent_log.outcome.granted",
        "denied" => "settings.agent_log.outcome.denied",
        "no_answer" => "settings.agent_log.outcome.no_answer",
        _ => "settings.agent_log.outcome.refused",
    }
}

/// The configuration to give an AI tool: the program that serves it, by its full path. It is made from the
/// window's own path alone, and the path is written as JSON text, so a quote or a backslash in it is escaped.
pub fn agent_configuration(tool: &str) -> String {
    let command = Value::String(tool.to_owned()).to_string();
    format!(
        "{{\n  \"mcpServers\": {{\n    \"anixops-net\": {{\n      \"command\": {command}\n    }}\n  }}\n}}"
    )
}

/// The program that serves AI tools, beside the window's own program (the package puts them in one folder); the
/// bare name, found by the AI tool's search path, when the window cannot tell where it is.
pub fn agent_tool_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join("anixops-mcp")))
        .map_or_else(
            || "anixops-mcp".to_owned(),
            |path| path.to_string_lossy().into_owned(),
        )
}

/// The sentence for the core's own words for its state; words it does not know are shown as they are.
pub fn core_state(language: Language, label: &str) -> String {
    match label {
        "Running" => text(language, "settings.state.running").to_owned(),
        "Stopped" => text(language, "settings.state.stopped").to_owned(),
        other => other.to_owned(),
    }
}

/// The sentence for the system proxy's state.
pub fn proxy_state(language: Language, label: &str) -> String {
    let id = match label {
        "Enabled" => "settings.state.enabled",
        "Disabled" => "settings.state.disabled",
        "Not used" => "settings.state.not_used",
        "Unavailable" => "settings.state.unavailable",
        other => return other.to_owned(),
    };
    text(language, id).to_owned()
}

/// The sentence for the install check. A damaged install says what it is; the core's detail names the files.
pub fn integrity_state(language: Language, state: &str) -> String {
    let id = match state {
        "verified" => "settings.integrity.verified",
        "unverified" => "settings.integrity.unverified",
        "damaged" => "settings.integrity.damaged",
        "invalid" => "settings.integrity.invalid",
        _ => "settings.integrity.checking",
    };
    text(language, id).to_owned()
}

/// The startup time as a sentence, or a dash while the core has not measured it.
pub fn cold_start(language: Language, milliseconds: Option<u64>) -> String {
    match milliseconds {
        Some(value) => format(language, "settings.cold_start.value", &[&value.to_string()]),
        None => "\u{2013}".to_owned(),
    }
}

/// What the core said to a check of the configuration, in the window's language. The core's code is
/// `validate.supported`, with how many nodes can run; any other answer is shown as the core worded it.
pub fn validate_result(language: Language, answer: &Value) -> String {
    let count = |name: &str| {
        answer
            .get("params")
            .and_then(|params| params.get(name))
            .and_then(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| value.as_u64().map(|n| n.to_string()))
            })
    };
    match (
        answer.get("code").and_then(Value::as_str),
        count("supported"),
        count("total"),
    ) {
        (Some("validate.supported"), Some(supported), Some(total)) => {
            format(language, "settings.validate.result", &[&supported, &total])
        }
        _ => answer
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    }
}

/// The window's own settings: the colour scheme and the language, which no core holds. They are kept in the user's
/// configuration folder, so that the window opens as it was left. What the command line names (`--theme`,
/// `--language`) wins over them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiPrefs {
    pub appearance: Appearance,
    /// `None` follows the desktop.
    pub language: Option<Language>,
}

impl UiPrefs {
    /// `$XDG_CONFIG_HOME/anixops-net/ui.json`, else `~/.config/anixops-net/ui.json`.
    pub fn path() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(config.join("anixops-net").join("ui.json"))
    }

    /// What was saved; the defaults when nothing was or the file does not read.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read(path).ok())
            .map(|bytes| Self::parse(&bytes))
            .unwrap_or_default()
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
            return Self::default();
        };
        Self {
            appearance: match value.get("appearance").and_then(Value::as_str) {
                Some("light") => Appearance::Light,
                Some("dark") => Appearance::Dark,
                _ => Appearance::System,
            },
            language: value
                .get("language")
                .and_then(Value::as_str)
                .and_then(Language::from_id),
        }
    }

    pub fn to_json(self) -> Value {
        json!({
            "appearance": match self.appearance {
                Appearance::System => "system",
                Appearance::Light => "light",
                Appearance::Dark => "dark",
            },
            "language": self.language.map(Language::id),
        })
    }

    pub fn save(self) -> Result<(), String> {
        let path = Self::path().ok_or("no configuration folder")?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec(&self.to_json()).map_err(|error| error.to_string())?;
        std::fs::write(path, bytes).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tabs_are_the_six_of_the_mac_settings_and_all_have_wording() {
        assert_eq!(TABS.len(), 6);
        for tab in TABS {
            for language in Language::ALL {
                assert!(!text(language, tab_wording(tab)).is_empty(), "{tab}");
            }
            assert!(tab_icon(tab).ends_with("-symbolic"));
        }
        let names: Vec<&str> = TABS
            .iter()
            .map(|tab| text(Language::English, tab_wording(tab)))
            .collect();
        assert_eq!(
            names,
            [
                "General",
                "Network",
                "Appearance",
                "Notifications",
                "Privacy",
                "Advanced"
            ]
        );
    }

    #[test]
    fn the_agent_access_is_read_with_everything_off_by_default() {
        let read = AgentAccess::read(&json!({ "read": true, "act": false, "content": "headers" }));
        assert_eq!(
            read,
            AgentAccess {
                read: true,
                act: false,
                content: "headers".to_owned()
            }
        );
        assert_eq!(read.level_index(), 1);
        assert_eq!(AgentAccess::read(&Value::Null), AgentAccess::default());
        assert_eq!(AgentAccess::read(&json!({})), AgentAccess::default());
        // A level that does not exist is the narrowest.
        let odd = AgentAccess::read(&json!({ "read": true, "content": "everything" }));
        assert_eq!((odd.content.as_str(), odd.level_index()), ("summary", 0));
        assert_eq!(
            AgentAccess::read(&json!({ "content": "bodies" })).level_index(),
            2
        );
    }

    #[test]
    fn changing_the_agent_access_sends_read_and_content_and_leaves_the_action_switch_to_the_core() {
        assert_eq!(
            AgentAccess::args(true, "headers", None),
            json!({ "read": true, "content": "headers" })
        );
        assert_eq!(
            AgentAccess::args(false, "summary", Some(true)),
            json!({ "read": false, "content": "summary", "act": true })
        );
        assert_eq!(SET_AGENT_ACCESS, "set_agent_access");
        assert_eq!(AGENT_ACCESS, "agent_access");
    }

    #[test]
    fn the_access_log_is_listed_newest_first_and_skips_what_it_cannot_read() {
        let entries = AgentLogEntry::read_all(
            &json!([
                { "at_ms": 1000, "call": "status", "outcome": "allowed" },
                { "at_ms": 2000, "call": "connect", "outcome": "denied" },
                { "call": "broken" },
                { "at_ms": 3000, "call": "nodes", "outcome": "refused" },
            ]),
            50,
        );
        let calls: Vec<&str> = entries.iter().map(|entry| entry.call.as_str()).collect();
        assert_eq!(calls, ["nodes", "connect", "status"]);
        assert_eq!(entries[1].outcome, "denied");
        assert_eq!(
            AgentLogEntry::read_all(
                &json!([
                    { "at_ms": 1, "call": "a", "outcome": "allowed" },
                    { "at_ms": 2, "call": "b", "outcome": "allowed" },
                ]),
                1
            )
            .len(),
            1
        );
        assert!(AgentLogEntry::read_all(&Value::Null, 50).is_empty());
    }

    #[test]
    fn every_level_and_outcome_has_wording_in_every_language() {
        for language in Language::ALL {
            for level in AgentAccess::LEVELS {
                assert!(!text(language, agent_content_wording(level)).is_empty());
            }
            for outcome in ["allowed", "granted", "denied", "no_answer", "refused"] {
                assert!(!text(language, agent_outcome_wording(outcome)).is_empty());
            }
        }
        // Words the core does not use fall back to the narrowest level and to "not permitted".
        assert_eq!(agent_content_wording("x"), "settings.agent_content.summary");
        assert_eq!(
            agent_outcome_wording("x"),
            "settings.agent_log.outcome.refused"
        );
    }

    #[test]
    fn the_agent_configuration_names_the_program_by_its_full_path_escaped_as_json() {
        let plain = agent_configuration("/usr/bin/anixops-mcp");
        assert_eq!(
            plain,
            "{\n  \"mcpServers\": {\n    \"anixops-net\": {\n      \"command\": \"/usr/bin/anixops-mcp\"\n    }\n  }\n}"
        );
        // A space, a quote or a backslash in the path still gives a configuration that reads back as the path.
        for path in [
            "/opt/Anix Ops/bin/anixops-mcp",
            "/home/z\"o\\e/anixops-mcp",
            "/home/zoë/anixops-mcp",
        ] {
            let parsed: Value = serde_json::from_str(&agent_configuration(path)).expect("JSON");
            assert_eq!(
                parsed["mcpServers"]["anixops-net"]["command"].as_str(),
                Some(path)
            );
        }
        assert!(agent_tool_path().ends_with("anixops-mcp"));
    }

    #[test]
    fn the_snapshot_is_read() {
        let read = Basics::read(&json!({
            "startAfterLogin": true,
            "autoConnect": false,
            "blockQuic": true,
            "tunModeEnabled": true,
            "autoSubscriptionRefresh": true,
            "autoRecoverCore": false,
            "autoSelectFastestNode": true,
            "core": { "label": "Running", "detail": "127.0.0.1:7890", "tone": "success" },
            "proxy": { "label": "Disabled", "detail": "gnome" },
        }));
        assert!(read.start_after_login && read.block_quic && !read.auto_connect);
        assert!(
            read.tun && read.auto_update_subscriptions && !read.auto_recover && read.auto_fastest
        );
        assert_eq!(read.core_label, "Running");
        assert_eq!(read.core_detail.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(read.proxy_label, "Disabled");
        assert_eq!(Basics::read(&Value::Null), Basics::default());
    }

    #[test]
    fn the_five_preferences_are_sent_together() {
        let args = preference_args(true, false, true, true, false);
        assert_eq!(args["preferences"]["autoRecoverCore"], true);
        assert_eq!(args["preferences"]["autoSelectFastestNode"], false);
        assert_eq!(
            args["preferences"].as_object().map(|map| map.len()),
            Some(5)
        );
    }

    #[test]
    fn the_cores_states_are_worded_in_the_interface_language() {
        assert_eq!(core_state(Language::Chinese, "Running"), "运行中");
        assert_eq!(core_state(Language::English, "Stopped"), "Stopped");
        assert_eq!(core_state(Language::English, "Something"), "Something");
        assert_eq!(proxy_state(Language::Chinese, "Enabled"), "已启用");
        assert_eq!(proxy_state(Language::Chinese, "Not used"), "未使用");
        assert_eq!(proxy_state(Language::English, "Unavailable"), "Unavailable");
        assert_eq!(integrity_state(Language::English, "verified"), "Verified");
        assert_eq!(integrity_state(Language::English, "whatever"), "Checking");
        assert_eq!(cold_start(Language::English, Some(840)), "840 ms");
        assert_eq!(cold_start(Language::English, None), "\u{2013}");
    }

    #[test]
    fn the_health_status_is_read() {
        let read = Health::read(&json!({
            "crashReports": true,
            "metricsEnabled": true,
            "metricsAddress": "http://127.0.0.1:9090/metrics",
            "metricsError": null,
            "integrity": "verified",
            "coldStartMs": 420,
        }));
        assert!(read.crash_reports && read.metrics_enabled);
        assert_eq!(
            read.metrics_address.as_deref(),
            Some("http://127.0.0.1:9090/metrics")
        );
        assert_eq!(read.metrics_error, None);
        assert_eq!(read.integrity, "verified");
        assert_eq!(read.cold_start_ms, Some(420));
        let nothing = Health::read(&Value::Null);
        assert_eq!(nothing.integrity, "checking");
        assert!(!nothing.crash_reports && nothing.cold_start_ms.is_none());
    }

    #[test]
    fn notifications_are_on_while_any_kind_is() {
        assert!(Notifications::read(&json!({})).any());
        assert!(Notifications::read(&json!({ "scripts": false, "connection": true })).any());
        assert!(!Notifications::read(
            &json!({ "scripts": false, "connection": false, "subscriptions": false })
        )
        .any());
        let off = Notifications::args(Language::Chinese, false);
        assert_eq!(off["update"]["connection"], json!(false));
        assert_eq!(off["update"]["language"], json!("zh"));
        assert_eq!(off["language"], json!("zh"));
        assert_eq!(
            Notifications::ask(Language::English),
            json!({ "language": "en" })
        );
    }

    fn rules() -> OnDemand {
        OnDemand::read(&json!({
            "enabled": true,
            "wifi": [{ "ssid": "Home", "action": "disconnect" }],
            "otherWifi": "connect",
            "cellular": "ignore",
            "other": "ignore",
        }))
    }

    #[test]
    fn the_wifi_rules_are_read() {
        let read = rules();
        assert!(read.enabled());
        assert_eq!(read.other_wifi(), Action::Connect);
        assert_eq!(read.other(), Action::Ignore);
        assert_eq!(
            read.rules(),
            vec![Rule {
                ssid: "Home".into(),
                action: Action::Disconnect
            }]
        );
        let empty = OnDemand::read(&Value::Null);
        assert!(!empty.enabled() && empty.rules().is_empty());
        assert_eq!(empty.other(), Action::Connect);
    }

    #[test]
    fn a_change_of_the_rules_sends_all_of_them_and_keeps_what_the_window_does_not_show() {
        let sent = rules().update(Edit::Enabled(false));
        assert_eq!(sent["update"]["enabled"], json!(false));
        assert_eq!(sent["update"]["cellular"], json!("ignore"));
        assert_eq!(sent["update"]["wifi"][0]["ssid"], json!("Home"));

        let sent = rules().update(Edit::Add("Office".into(), Action::Connect));
        assert_eq!(sent["update"]["wifi"].as_array().map(Vec::len), Some(2));
        assert_eq!(sent["update"]["wifi"][1]["action"], json!("connect"));

        // The same name is changed, not repeated.
        let sent = rules().update(Edit::Add("Home".into(), Action::Ignore));
        assert_eq!(sent["update"]["wifi"].as_array().map(Vec::len), Some(1));
        assert_eq!(sent["update"]["wifi"][0]["action"], json!("ignore"));

        let sent = rules().update(Edit::Set("Home".into(), Action::Connect));
        assert_eq!(sent["update"]["wifi"][0]["action"], json!("connect"));

        let sent = rules().update(Edit::Remove("Home".into()));
        assert_eq!(sent["update"]["wifi"].as_array().map(Vec::len), Some(0));

        let sent = rules().update(Edit::OtherWifi(Action::Disconnect));
        assert_eq!(sent["update"]["otherWifi"], json!("disconnect"));
        let sent = rules().update(Edit::Other(Action::Connect));
        assert_eq!(sent["update"]["other"], json!("connect"));
    }

    #[test]
    fn a_wifi_name_is_one_to_thirty_two_bytes() {
        assert!(ssid_valid("Home"));
        assert!(!ssid_valid(""));
        assert!(!ssid_valid("   "));
        assert!(ssid_valid(&"a".repeat(32)));
        assert!(!ssid_valid(&"a".repeat(33)));
    }

    #[test]
    fn the_result_of_a_check_is_worded_by_the_window() {
        let answer = json!({
            "message": "2 of 3 nodes can run on the embedded engine",
            "code": "validate.supported",
            "params": { "supported": "2", "total": "3" },
        });
        assert_eq!(
            validate_result(Language::Chinese, &answer),
            "2 / 3 个节点可运行"
        );
        assert_eq!(
            validate_result(Language::English, &answer),
            "2 of 3 nodes can run"
        );
        let other = json!({ "message": "something else" });
        assert_eq!(validate_result(Language::English, &other), "something else");
    }

    #[test]
    fn the_window_keeps_its_colour_scheme_and_language() {
        let kept = UiPrefs {
            appearance: Appearance::Dark,
            language: Some(Language::TraditionalChinese),
        };
        assert_eq!(
            UiPrefs::parse(&serde_json::to_vec(&kept.to_json()).unwrap()),
            kept
        );
        let system = UiPrefs::default();
        assert_eq!(
            UiPrefs::parse(&serde_json::to_vec(&system.to_json()).unwrap()),
            system
        );
        // Nothing, or nonsense, is the defaults.
        assert_eq!(UiPrefs::parse(b""), system);
        assert_eq!(
            UiPrefs::parse(b"{\"appearance\": 3, \"language\": \"fr\"}"),
            system
        );
    }

    #[test]
    fn the_links_name_the_public_texts() {
        assert!(TERMS_URL.ends_with("/TERMS.md") && PRIVACY_URL.ends_with("/PRIVACY.md"));
    }
}
