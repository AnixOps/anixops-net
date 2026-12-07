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

/// What the core says about itself and the preferences in its `runtime_snapshot`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Basics {
    pub start_after_login: bool,
    pub auto_connect: bool,
    pub block_quic: bool,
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
            core_label: fact("core", "label").unwrap_or_default(),
            core_detail: fact("core", "detail").filter(|detail| !detail.is_empty()),
            proxy_label: fact("proxy", "label").unwrap_or_default(),
        }
    }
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

/// Everything the window shows that the core holds, as one answer of the four questions it asks.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub basics: Basics,
    pub health: Health,
    pub notifications: Notifications,
    pub on_demand: OnDemand,
    pub gateway: crate::settings_gateway::Gateway,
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
    fn the_snapshot_is_read() {
        let read = Basics::read(&json!({
            "startAfterLogin": true,
            "autoConnect": false,
            "blockQuic": true,
            "core": { "label": "Running", "detail": "127.0.0.1:7890", "tone": "success" },
            "proxy": { "label": "Disabled", "detail": "gnome" },
        }));
        assert!(read.start_after_login && read.block_quic && !read.auto_connect);
        assert_eq!(read.core_label, "Running");
        assert_eq!(read.core_detail.as_deref(), Some("127.0.0.1:7890"));
        assert_eq!(read.proxy_label, "Disabled");
        assert_eq!(Basics::read(&Value::Null), Basics::default());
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
