//! Shared client backend: saved state, the embedded engine,
//! the desktop's proxy settings and the autostart entry. The window layer (`app.rs`) only moves values in and
//! out and does network fetches and delay tests outside the lock.

pub mod agent;
pub mod cli;
pub mod engine;
pub mod gateway;
#[cfg(target_os = "linux")]
pub mod gateway_linux;
#[cfg(windows)]
pub mod gateway_windows;
#[cfg(not(target_os = "android"))]
pub mod lan_share;
#[cfg(not(target_os = "android"))]
pub mod lan_share_auth;
pub mod legacy_windows;
pub mod mesh;
#[cfg(target_os = "linux")]
pub mod mesh_device;
pub mod mesh_dns;
pub mod mesh_firewall;
pub mod mesh_only;
#[cfg(not(any(target_os = "android", windows)))]
pub mod session_key;
#[cfg(windows)]
#[path = "session_key_windows.rs"]
pub mod session_key;
pub mod state;
#[cfg(windows)]
pub mod system_programs;
pub mod trust;
#[cfg(any(target_os = "android", target_os = "linux"))]
pub mod tun;
#[cfg(windows)]
#[path = "tun_windows.rs"]
pub mod tun;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod tun_helper;

mod impl_control;
mod impl_mesh;
mod impl_mitm;
mod impl_nodes;
mod impl_routing;
mod impl_subscriptions;
#[cfg(test)]
mod tests;

// What belongs to the signed-in user's session lives in `client-session`, so a window that only talks to a
// background core links it without the engine. The paths here stay as they were.
pub use client_session::{autostart, session, system_proxy};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The file in the data directory `dir` that lists the thumbprints of the roots users trusted in their own
/// stores ([`Backend::note_trusted_root`]).
pub fn trusted_roots_path(dir: &Path) -> PathBuf {
    dir.join("trusted-roots.txt")
}

/// The capture folder in the data directory `dir`: the key file (when there is one) and `sessions/`.
pub fn capture_dir(dir: &Path) -> PathBuf {
    dir.join("capture")
}

use app_log::{Entry as LogEntry, Level as LogLevel};
use app_notifications::{DisconnectWatch, Notice, Settings as NotificationSettings};
use control_domain::NodeDescriptor;
use engine_embedded::profile;
use node_edits::NodeEdits;
use on_demand::{
    Action as OnDemandAction, Network, Settings as OnDemandSettings, Watch as OnDemandWatch,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use traffic_stats::{Counter as TrafficCounter, TrafficStats};

pub use desktop_dns::DnsPreset;

use self::engine::{Engine, OtherSource};
use self::session::UserSession;
use self::state::{RoutingMode, SavedSource, SavedState, Store};
use crate::refusal;

/// The refusal codes several commands share (`refusal`).
const SUBSCRIPTION_MISSING: &str = "error.subscription_missing";
const NO_SUPPORTED_NODES: &str = "error.no_supported_nodes";

/// The node a command names is in no saved subscription.
pub(crate) fn node_missing() -> String {
    refusal::coded("error.node_missing", "the node is not in any subscription")
}

/// The source label for share links pasted into the import field.
/// Lines the log viewer shows.
const LOG_LINES: usize = 500;
/// Log lines the diagnostics report ends with.
const DIAGNOSTIC_LOG_LINES: usize = 80;

pub const PASTED_LOCATION: &str = "粘贴的链接";

/// The snapshot's `platform`: the interface hides what the platform does not have.
pub const PLATFORM: &str = if cfg!(target_os = "android") {
    "android"
} else {
    "linux"
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusFact {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub tone: &'static str,
}

impl StatusFact {
    fn new(label: &str, detail: Option<String>, tone: &'static str) -> Self {
        Self {
            label: label.to_string(),
            detail,
            tone,
        }
    }
}

/// The interface's `RuntimeSnapshot`; Windows-only facts get fixed values and `platform` lets the interface
/// hide what does not apply.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSnapshot {
    pub platform: &'static str,
    pub connection: String,
    pub connection_label: String,
    pub core: StatusFact,
    pub proxy: StatusFact,
    pub selected_node: Option<String>,
    pub subscription: Option<String>,
    pub subscription_last_updated: Option<String>,
    pub subscription_last_attempt: Option<String>,
    pub subscription_next_attempt: Option<String>,
    pub subscription_refresh_result: String,
    pub subscription_added_node_count: u32,
    pub subscription_removed_node_count: u32,
    pub subscription_changed_node_count: u32,
    pub subscription_refresh_error_code: Option<String>,
    pub subscription_error: Option<String>,
    pub last_error: Option<String>,
    pub configuration_error: Option<String>,
    pub start_after_login: bool,
    pub auto_connect: bool,
    pub auto_recover_core: bool,
    pub auto_subscription_refresh: bool,
    pub auto_select_fastest_node: bool,
    pub script_runtime_configured: bool,
    pub https_decryption_enabled: bool,
    pub dark_theme: bool,
    pub routing_mode: &'static str,
    pub dns_preset: &'static str,
    /// UDP to port 443 is refused so apps fall back from QUIC to TCP.
    pub block_quic: bool,
    /// Debug mode's direct egress is on: the engine runs with no node.
    pub direct_egress: bool,
    /// Desktop TUN mode (Linux, Windows) is on (`set_tun_mode`).
    pub tun_mode_enabled: bool,
    /// Always true: the interface then offers the subscription rules mode and explains the engine's DNS.
    pub embedded_engine: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSummary {
    pub id: String,
    pub label: String,
    pub protocol: String,
    pub selected: bool,
    /// The subscription the node comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// A node of the selected subscription, which can be edited and removed (`node_edits`).
    pub editable: bool,
    /// The id of the subscription the node comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The node came from share links pasted into the client, not from a subscription with a name of its
    /// own: `group` is then [`PASTED_LOCATION`], which a window replaces by its own wording.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pasted: bool,
}

/// What a window shows about one node: what it is called and where it is, whether that can be changed,
/// and how it is handed to someone else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDetails {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    /// A node of the selected subscription: its name, server and port can be changed.
    pub editable: bool,
    /// Why the node cannot be removed: `"other"` for a node of another subscription, `"last"` for the
    /// only node left, `"used"` for one the subscription's groups or rules name; `None` when it can.
    pub keep: Option<&'static str>,
    /// The node as a share link, if its protocol has one.
    pub link: Option<String>,
    /// That link as a QR code, if it fits in one: the code's rows from the top, one character per module
    /// (`#` dark, `.` light), without the quiet zone.
    pub qr: Option<Vec<String>>,
}

/// A policy group in the interface's `NativeGroupSummary` shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSummary {
    pub tag: String,
    /// `selector`, `urltest` or `fallback`, as the interface labels them.
    pub group_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    pub outbounds: Vec<String>,
    pub outbound_labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionSummary {
    pub id: String,
    pub location: String,
    pub selected: bool,
    pub last_successful_update: Option<String>,
    pub last_attempt: Option<String>,
    pub next_attempt: Option<String>,
    pub result: String,
    pub added_node_count: u32,
    pub removed_node_count: u32,
    pub changed_node_count: u32,
    pub error_code: Option<String>,
    pub last_update_error: Option<String>,
    pub name: String,
    pub node_count: Option<usize>,
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    /// Unix seconds.
    pub expire: Option<u64>,
    pub update_interval_hours: u32,
    pub refreshable: bool,
    /// Share links pasted into the client, under no name of their own: `name` is then
    /// [`PASTED_LOCATION`], which a window replaces by its own wording.
    pub pasted: bool,
}

/// What an operation did. A window words `code` itself, in its own language (the desktop UI's operation-text.ts),
/// with `params` filled in; `message` is the English for the log and for a window that does not know the code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OperationResult {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<&'static str, String>,
    /// A second code the window words after `code`, with no parameters: what the change did to the connection
    /// (`plugins.applied_running` after `mapping.saved`, say), or what is still to do (`mitm.root_untrusted`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<&'static str>,
    /// Already in the window's language (what a restart did with capture); shown after the coded text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl OperationResult {
    /// A result with no code: a window shows `message` as it is.
    pub fn plain(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
            params: BTreeMap::new(),
            follow: None,
            note: None,
        }
    }

    /// A result a window words itself, by `code`; `message` is the English.
    pub fn coded(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            ..Self::plain(message)
        }
    }

    /// Fills `{name}` of the coded text.
    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.params.insert(name, value.to_string());
        self
    }

    /// Has the window word `code` after this result's own code; `message` is its English, added to this one's.
    pub fn followed_by(mut self, code: &'static str, message: &str) -> Self {
        self.message = format!("{}. {message}", self.message.trim_end_matches('.'));
        self.follow = Some(code);
        self
    }

    /// Adds a note already in the window's language; an empty one is left out.
    pub fn noted(mut self, note: &str) -> Self {
        let note = note.trim();
        if !note.is_empty() {
            self.message = format!("{}. {note}", self.message);
            self.note = Some(note.to_string());
        }
        self
    }
}

/// "我的规则" for the Rules page: the text as written and how many rules it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MyRules {
    pub text: String,
    pub count: usize,
}

/// Whether `source` is share links pasted into the client that the user gave no name.
fn is_pasted(source: &SavedSource) -> bool {
    source.location == PASTED_LOCATION
        && source
            .name
            .as_deref()
            .and_then(subscription_meta::clean_name)
            .is_none()
}

/// `before` with the lines of `pasted` it does not have yet, or `None` when it has them all.
fn join_links(before: &str, pasted: &str) -> Option<String> {
    let mut lines: Vec<&str> = before
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let had = lines.len();
    for line in pasted.lines().map(str::trim) {
        if !line.is_empty() && !lines.contains(&line) {
            lines.push(line);
        }
    }
    (lines.len() > had).then(|| lines.join("\n"))
}

fn done(code: &'static str, message: impl Into<String>) -> Result<OperationResult, String> {
    Ok(OperationResult::coded(code, message))
}

/// The refusal of DNS text: a server written with a host name while Fake-IP is on is coded
/// (`error.dns_fake_ip_hostname`, with its line and server name) for a window to word in its language; any other
/// stays the English `parse` wrote.
fn dns_refusal(text: &desktop_dns::custom::DnsText, english: String) -> String {
    match text.fake_ip_hostname() {
        Some((line, server)) => refusal::coded_with(
            "error.dns_fake_ip_hostname",
            english,
            &[&line.to_string(), &server],
        ),
        None => english,
    }
}

/// What saving the DNS settings says first when some of their `RULE-SET` lines name a rule set the profile lacks.
fn dns_rule_sets_missing(names: &[String]) -> OperationResult {
    let names = names.join(", ");
    OperationResult::coded(
        "dns.rule_sets_missing",
        format!("The current profile has no rule set named {names}; the lines that use them are left out."),
    )
    .with("names", names)
}

/// The preferences the interface saves; fields Linux does not use are ignored.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesInput {
    pub start_after_login: bool,
    pub auto_connect: bool,
    /// The three below are left as they are when a caller does not send them (the older windows send two fields).
    #[serde(default)]
    pub auto_subscription_refresh: Option<bool>,
    #[serde(default)]
    pub auto_recover_core: Option<bool>,
    #[serde(default)]
    pub auto_select_fastest_node: Option<bool>,
}

pub struct Backend {
    store: Store,
    state: SavedState,
    engine: Engine,
    /// The engine for the mesh alone, while the proxy is off (Android, `Client::close_tunnel`; Windows,
    /// [`Backend::settle_mesh_only`]).
    mesh_only: engine::MeshOnly,
    /// When the engine for the mesh alone is started again after a start failed or it ended by itself (Windows).
    #[cfg(any(target_os = "linux", windows))]
    mesh_retry: mesh_only::StartRetry,
    /// The service is stopping (Windows): set by [`Backend::shutdown`] under the hold that stops the engines, and read
    /// by [`Backend::settle_mesh_only`] under its own, so that no engine starts after the stop.
    #[cfg(any(target_os = "linux", windows))]
    mesh_ending: bool,
    /// What the saved mesh networks say that is asked for every two seconds (a joined one, the listen ports), kept
    /// while their file is unchanged ([`mesh_only::JoinedCache`]).
    mesh_joined: std::sync::Mutex<mesh_only::JoinedCache>,
    /// The networks the running engine refused to join or save, with the failure the page shows, until the cause goes
    /// away ([`mesh::with_refusals`]); the engine reports such a network as absent or joining.
    mesh_refused: std::sync::Mutex<mesh::Refused>,
    /// The saved networks could not be read the last time they were asked for, and it was logged (Windows).
    #[cfg(any(target_os = "linux", windows))]
    mesh_read_failed: std::sync::atomic::AtomicBool,
    /// Nodes of the selected source.
    nodes: Vec<NodeDescriptor>,
    /// The selected source's envelope with every node, rules and policy groups, when it has them, with the
    /// other sources linked in as policy groups.
    routed_profile: Option<String>,
    /// The other sources' runnable nodes, listed after the selected source's.
    others: Vec<OtherSource>,
    /// The system proxy and the login entry, which belong to the user's session.
    session: Arc<dyn UserSession>,
    last_error: Option<String>,
    configuration_error: Option<String>,
    /// Why the settings file must not be written this run: it could be neither read nor moved aside, and writing
    /// would replace it with the empty state the client started with.
    state_blocked: Option<String>,
    /// A backup of the desktop's proxy settings a previous run left and could not put back yet: no user session
    /// was there to ask when the client opened. The first session that arrives puts them back.
    proxy_restore_pending: bool,
    /// Seven days of traffic by hour, host and policy (`traffic_stats`).
    traffic: TrafficStats,
    traffic_counter: TrafficCounter,
    traffic_saved_at: u64,
    /// Traffic counted since the statistics were last written; kept until a write succeeds.
    traffic_unsaved: bool,
    /// The notification switches (`notification_settings`).
    notifications: NotificationSettings,
    disconnect_watch: DisconnectWatch,
    /// The engine stopped by itself and the user asked for it to be started again ([`Backend::take_recover`]).
    recover_pending: bool,
    /// Counts the user's disconnects. A recovery remembers the count it started at and gives up when it moved
    /// ([`Backend::recovery_allowed`]), so a retry never reconnects what the user switched off meanwhile.
    disconnects: u64,
    /// The Wi-Fi rules (`on_demand_settings`); the platform samples the network (Android only).
    on_demand: OnDemandSettings,
    on_demand_watch: OnDemandWatch,
    /// The key that seals saved capture sessions, handed over by the client when capture is turned on
    /// ([`Backend::remember_capture_key`]), so a restart or a disconnect can save what capture holds without
    /// asking the platform's key store while the backend is locked.
    capture_key: Option<desktop_mitm::sessions::SessionKey>,
    /// What the last restart said about capture (saved as a session, or why not), for the change's answer.
    capture_note: Option<String>,
}

impl Backend {
    /// Loads the saved state and first puts back proxy settings a previous run left changed.
    pub fn open(store: Store, session: Box<dyn UserSession>) -> Self {
        let (mut state, state_problem, state_blocked) = match store.load() {
            Ok(state) => (state, None, None),
            // The broken file is kept under another name; the client starts empty beside it.
            Err(error) => match store.set_aside_state(now()) {
                Ok(kept) => (
                    SavedState::default(),
                    Some(format!(
                        "{error}; it was kept as {} and the client started without it",
                        kept.display()
                    )),
                    None,
                ),
                Err(move_error) => {
                    let problem = format!(
                        "{error}, and it could not be moved aside ({move_error}); settings are not saved until it is fixed"
                    );
                    (SavedState::default(), Some(problem.clone()), Some(problem))
                }
            },
        };
        // Earlier versions saved the download error as reqwest wrote it, with the subscription's full URL and so its
        // token; it is shortened the way the log shortens links.
        for source in &mut state.sources {
            if let Some(error) = source.last_error.as_mut() {
                *error = app_log::redact(error);
            }
        }
        // The cached contents and node edits on disk name the numbers in use, whatever the index says.
        state.reserve_source_numbers(store.highest_source_number());
        #[cfg(test)]
        pin_shared_test_files();
        desktop_dns::custom::use_file(store.dir().join("dns-settings.json"));
        desktop_dns::redirects::use_file(store.dir().join("redirects.json"));
        desktop_dns::data_sources::use_file(store.dir().join("data-sources.json"));
        desktop_dns::devices::use_file(store.dir().join("devices.json"));
        // ANX device keys and licenses live with the rest of this client's data, wherever the client runs.
        engine::use_license_dir(store.dir());
        // The removed 国内外分流 DNS choice becomes the user's own settings (docs/no-presets.md). Until that
        // works it is applied as "自定义", never as a preset.
        if let Ok(adopted) = desktop_dns::adopt_legacy_split(state.dns_preset) {
            if adopted != state.dns_preset {
                state.dns_preset = adopted;
                let _ = store.save(&state);
            }
        }
        let mut backend = Self {
            store,
            state,
            engine: Engine::default(),
            mesh_only: engine::MeshOnly::default(),
            #[cfg(any(target_os = "linux", windows))]
            mesh_retry: mesh_only::StartRetry::default(),
            #[cfg(any(target_os = "linux", windows))]
            mesh_ending: false,
            mesh_joined: std::sync::Mutex::default(),
            mesh_refused: std::sync::Mutex::default(),
            #[cfg(any(target_os = "linux", windows))]
            mesh_read_failed: std::sync::atomic::AtomicBool::new(false),
            nodes: Vec::new(),
            routed_profile: None,
            others: Vec::new(),
            session: Arc::from(session),
            last_error: None,
            configuration_error: None,
            state_blocked,
            proxy_restore_pending: false,
            traffic: TrafficStats::default(),
            traffic_counter: TrafficCounter::default(),
            traffic_saved_at: now(),
            traffic_unsaved: false,
            notifications: NotificationSettings::default(),
            disconnect_watch: DisconnectWatch::default(),
            recover_pending: false,
            disconnects: 0,
            on_demand: OnDemandSettings::default(),
            on_demand_watch: OnDemandWatch::default(),
            capture_key: None,
            capture_note: None,
        };
        #[cfg(any(target_os = "linux", windows))]
        backend.mesh_only.set_log(backend.log_path());
        backend.traffic = TrafficStats::load(&backend.traffic_path());
        backend.notifications = NotificationSettings::load(&backend.notifications_path());
        backend.on_demand = OnDemandSettings::load(&backend.on_demand_path());
        if let Some(problem) = state_problem {
            backend.log(LogLevel::Error, &problem);
            backend.last_error = Some(problem);
        }
        // Without a user session yet (a service at boot) this cannot work; the first session that arrives does it.
        if backend.restore_proxy().is_err() && backend.state.proxy_backup.is_some() {
            backend.proxy_restore_pending = true;
        }
        backend.reload_nodes();
        backend
    }

    pub fn auto_connect(&self) -> bool {
        self.state.preferences.auto_connect
    }

    /// Writes the state. A failure reaches the caller as well as the last error: no command answers success over a
    /// change that is not on disk.
    fn save(&mut self) -> Result<(), String> {
        let written = match &self.state_blocked {
            Some(problem) => Err(problem.clone()),
            None => self
                .store
                .save(&self.state)
                .map_err(|error| error.to_string()),
        };
        written.map_err(|error| {
            let error = format!("settings could not be saved: {error}");
            self.last_error = Some(error.clone());
            error
        })
    }

    fn reload_nodes(&mut self) {
        self.nodes.clear();
        self.routed_profile = None;
        self.configuration_error = None;
        self.others = self
            .state
            .sources
            .iter()
            .filter(|source| !source.selected)
            .filter_map(|source| {
                let content = self.store.read_source(&source.id).ok()?;
                let mut nodes: Vec<NodeDescriptor> = engine::parse_nodes(&content)
                    .ok()?
                    .into_iter()
                    .filter(engine::is_supported)
                    .collect();
                engine::mark_license_origin(&mut nodes, &source.location);
                Some(OtherSource {
                    id: source.id.clone(),
                    name: subscription_meta::display_name(source.name.as_deref(), &source.location),
                    nodes,
                })
            })
            .filter(|other| !other.nodes.is_empty())
            .collect();
        let Some(source) = self.state.selected_source() else {
            return;
        };
        match self
            .store
            .read_source(&source.id)
            .map_err(|error| error.to_string())
            .and_then(|content| engine::parse_nodes(&content).map(|nodes| (content, nodes)))
        {
            Ok((content, mut nodes)) => {
                engine::mark_license_origin(&mut nodes, &source.location);
                let edited = NodeEdits::load(&self.node_edits_path(&source.id)).applied(&nodes);
                self.routed_profile = engine::subscription_routing(&content, &nodes, &edited)
                    .map(|profile| engine::link_sources(&profile, &self.others));
                self.nodes = edited;
            }
            Err(error) => self.configuration_error = Some(error),
        }
    }

    /// The other source and its node behind a listed id `{source}.{node}`.
    fn other_node(&self, id: &str) -> Option<(&OtherSource, &NodeDescriptor)> {
        self.others.iter().find_map(|other| {
            let node_id = id.strip_prefix(&other.id)?.strip_prefix('.')?;
            let node = other.nodes.iter().find(|node| node.id == node_id)?;
            Some((other, node))
        })
    }

    /// The selected source's routed profile with the saved group choices, if it has rules and groups.
    fn routed(&self) -> Option<Value> {
        let mut profile: Value = serde_json::from_str(self.routed_profile.as_deref()?).ok()?;
        for (group, member) in &self.state.group_choices {
            // A choice the subscription no longer offers is skipped.
            let _ = profile::set_group_default(&mut profile, group, member);
        }
        Some(profile)
    }

    /// The node traffic goes to: FINAL's node in a routed profile, else the chosen node.
    fn current_node_id(&self) -> Option<String> {
        match self.routed() {
            Some(profile) => profile::selected_node(&profile),
            None => engine::choose_node(&self.nodes, self.state.selected_node.as_deref())
                .map(|node| node.id.clone()),
        }
    }

    /// The envelope to run: the profile (routed, or the chosen node) in the routing mode.
    fn envelope(&self) -> Result<String, String> {
        let envelope =
            self.envelope_with_rules(&desktop_dns::rules::load_lines(&self.my_rules_path()))?;
        let envelope = desktop_dns::apply(&envelope, self.state.dns_preset)?;
        let envelope = desktop_dns::apply_block_quic(&envelope, self.state.block_quic)?;
        let envelope = desktop_dns::redirects::apply(&envelope)?;
        let envelope = self.with_mesh(envelope);
        let envelope =
            desktop_dns::rules::with_rule_set_cache(&envelope, &self.rule_set_cache_dir())?;
        if !self.state.preferences.https_decryption {
            return Ok(envelope);
        }
        // Linux has no built-in policy: only the hosts of the enabled plugins are decrypted.
        let envelope =
            self.mitm_root()
                .envelope(envelope.as_bytes(), "", Some(&self.plugins_dir()))?;
        String::from_utf8(envelope).map_err(|error| error.to_string())
    }

    /// The profile, or debug mode's node-less one, with the user's own rule lines first.
    fn envelope_with_rules(&self, lines: &[String]) -> Result<String, String> {
        let envelope = if self.state.direct_egress {
            engine::direct_envelope()
        } else {
            self.routed_envelope()?
        };
        desktop_dns::rules::apply(&envelope, lines)
    }

    /// Where the engine keeps the remote rule sets' last good downloads between runs
    /// (`routing.rule_set_cache_dir`), beside the rest of this client's data.
    fn rule_set_cache_dir(&self) -> PathBuf {
        self.store
            .dir()
            .join(desktop_dns::rules::RULE_SET_CACHE_DIR)
    }

    /// Where "我的规则" are kept, as the text the user wrote.
    fn my_rules_path(&self) -> PathBuf {
        self.store.dir().join("my-rules.txt")
    }

    /// The user's own rule lines as written, and how many rules they hold.
    pub fn my_rules(&self) -> MyRules {
        let text = desktop_dns::rules::load(&self.my_rules_path());
        let count = desktop_dns::rules::parse(&text).map_or(0, |lines| lines.len());
        MyRules { text, count }
    }

    /// Checks and saves the user's own rule lines. A running engine takes them in place (`reload_rules`), so open
    /// connections stay; when it cannot (the profile had no rules before), it restarts with them.
    pub fn save_my_rules(&mut self, text: &str) -> Result<OperationResult, String> {
        let lines = desktop_dns::rules::parse(text).map_err(|error| error.message())?;
        // Without a profile there is nothing to check the lines against yet; they are kept for later.
        let envelope = match self.envelope_with_rules(&[]) {
            Ok(_) => {
                let envelope = self.envelope_with_rules(&lines)?;
                let envelope = desktop_dns::apply(&envelope, self.state.dns_preset)?;
                let envelope = desktop_dns::apply_block_quic(&envelope, self.state.block_quic)?;
                let envelope = desktop_dns::redirects::apply(&envelope)?;
                mesh::check_envelope(&envelope, |error| {
                    refusal::coded(
                        "error.rules_rejected",
                        format!("the engine rejected the rules: {error}"),
                    )
                })?;
                Some(envelope)
            }
            Err(_) => None,
        };
        desktop_dns::rules::save(&self.my_rules_path(), text)?;
        if !self.engine.is_running() {
            return Ok(OperationResult::coded(
                "rules.saved_next",
                format!("{} rules saved", lines.len()),
            )
            .with("count", lines.len()));
        }
        let reloaded = envelope
            .as_deref()
            .and_then(desktop_dns::rules::rules_of)
            .and_then(|rules| {
                self.engine
                    .request(&serde_json::json!({ "cmd": "reload_rules", "rules": rules }))
                    .ok()
            })
            .is_some_and(|answer| answer.get("reloaded") == Some(&serde_json::Value::Bool(true)));
        if reloaded {
            return Ok(OperationResult::coded(
                "rules.applied",
                format!(
                    "{} rules saved and applied; open connections stay",
                    lines.len()
                ),
            )
            .with("count", lines.len()));
        }
        self.restart_if_running()?;
        Ok(OperationResult::coded(
            "rules.saved_restarted",
            format!(
                "{} rules saved; the engine restarted with them",
                lines.len()
            ),
        )
        .with("count", lines.len()))
    }

    /// The profile (routed, or the chosen node) in the routing mode.
    fn routed_envelope(&self) -> Result<String, String> {
        let profile = match self.routed() {
            Some(profile) => profile.to_string(),
            None => {
                let node = engine::choose_node(&self.nodes, self.state.selected_node.as_deref())
                    .ok_or(
                        "import a subscription with a node the embedded engine supports first",
                    )?;
                engine::envelope(&self.nodes, &node.id)?
            }
        };
        profile::envelope_for_mode(&profile, self.state.routing_mode.profile_mode())
    }

    pub fn store(&self) -> Store {
        self.store.clone()
    }

    pub fn routing_mode(&self) -> RoutingMode {
        self.state.routing_mode
    }

    /// Starts (or restarts) the engine on the current envelope and returns what it routes through.
    fn launch(&mut self) -> Result<(String, std::net::SocketAddr), String> {
        let envelope = self.envelope()?;
        let node_id = self.current_node_id().unwrap_or_default();
        let address = self
            .engine
            .start(&envelope, &node_id, self.state.listen_port)?;
        self.apply_lan_share();
        // An engine on a TUN interface carries the joined networks; it may be the process's earlier one, which
        // remembers a network the user left while it ran (the same as the engine for the mesh alone).
        if mesh::supported() && self.engine.carries_mesh() {
            match mesh::load(self.store.dir()) {
                Ok(networks) => self.rejoin_saved(&networks, "proxy", |request| {
                    Some(self.engine.request(&request).unwrap_or_else(|error| {
                        serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
                    }))
                }),
                Err(error) => self.log(
                    LogLevel::Warn,
                    &format!("proxy: the saved mesh networks could not be read to join them: {error}"),
                ),
            }
        }
        let label = if self.state.direct_egress {
            "direct connections (debug mode)".to_string()
        } else if self.routed_profile.is_some() && self.state.routing_mode != RoutingMode::Direct {
            "the subscription's policy groups".to_string()
        } else if self.state.routing_mode == RoutingMode::Direct {
            "direct connections".to_string()
        } else {
            self.node_name(&node_id).unwrap_or(node_id)
        };
        Ok((label, address))
    }

    /// Restarts a running engine so a changed choice takes effect. Returns whether it was running.
    /// Capture only lives as long as the engine: what it holds is saved as a session first, and it is turned on
    /// again, with the same budget, in the new engine.
    fn restart_if_running(&mut self) -> Result<bool, String> {
        if !self.engine.is_running() {
            return Ok(false);
        }
        let capture = self.preserve_capture(desktop_mitm::sessions::AutoSave::Reconnect);
        self.launch()?;
        self.resume_capture(&capture);
        Ok(true)
    }

    fn proxy_fact(&self) -> StatusFact {
        let address = self.engine.address().map(|address| address.to_string());
        if !self.state.preferences.system_proxy {
            return StatusFact::new("Not used", address, "neutral");
        }
        match (self.session.proxy_settings(), &self.state.proxy_backup) {
            (None, _) => StatusFact::new(
                "Unavailable",
                Some(address.map_or_else(
                    || {
                        "this desktop is not supported; set applications to the local proxy by hand"
                            .to_string()
                    },
                    |address| format!("set applications to {address} by hand"),
                )),
                "warning",
            ),
            (Some(settings), Some(_)) => {
                StatusFact::new("Enabled", Some(settings.to_string()), "success")
            }
            (Some(settings), None) => {
                StatusFact::new("Disabled", Some(settings.to_string()), "neutral")
            }
        }
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        let running = self.engine.is_running();
        let crashed = !running && self.engine.node_id().is_some();
        let connection = if running {
            "Connected"
        } else if crashed {
            "Core error"
        } else if self.last_error.is_some() {
            "Connection failed"
        } else {
            "Not connected"
        };
        let source = self.state.selected_source();
        RuntimeSnapshot {
            platform: PLATFORM,
            connection: connection.to_string(),
            connection_label: connection.to_string(),
            core: if running {
                StatusFact::new(
                    "Running",
                    self.engine.address().map(|address| address.to_string()),
                    "success",
                )
            } else {
                StatusFact::new("Stopped", None, if crashed { "danger" } else { "neutral" })
            },
            proxy: self.proxy_fact(),
            selected_node: self.current_node_id(),
            subscription: source.map(|source| source.location.clone()),
            subscription_last_updated: source
                .and_then(|source| source.last_success)
                .map(format_time),
            subscription_last_attempt: source
                .and_then(|source| source.last_attempt)
                .map(format_time),
            subscription_next_attempt: None,
            subscription_refresh_result: String::new(),
            subscription_added_node_count: 0,
            subscription_removed_node_count: 0,
            subscription_changed_node_count: 0,
            subscription_refresh_error_code: None,
            subscription_error: source.and_then(|source| source.last_error.clone()),
            last_error: self.last_error.clone(),
            configuration_error: self.configuration_error.clone(),
            start_after_login: self.login_entry_wanted(),
            auto_connect: self.state.preferences.auto_connect,
            auto_recover_core: self.state.preferences.auto_recover_core,
            auto_subscription_refresh: self.state.preferences.auto_update_subscriptions,
            auto_select_fastest_node: self.state.preferences.auto_select_fastest,
            script_runtime_configured: false,
            https_decryption_enabled: self.state.preferences.https_decryption,
            dark_theme: false,
            routing_mode: self.state.routing_mode.as_str(),
            dns_preset: self.state.dns_preset.as_str(),
            block_quic: self.state.block_quic,
            direct_egress: self.state.direct_egress,
            tun_mode_enabled: self.state.tun_mode,
            embedded_engine: true,
        }
    }

    /// The selected source's nodes, then every other source's, each with its subscription's name.
    pub fn nodes(&self) -> Vec<NodeSummary> {
        let selected = self.current_node_id();
        let own_source = self.state.selected_source();
        let group = own_source.map(|source| {
            subscription_meta::display_name(source.name.as_deref(), &source.location)
        });
        let own_id = own_source.map(|source| source.id.clone());
        let own_pasted = own_source.is_some_and(is_pasted);
        let summary = |id: String,
                       node: &NodeDescriptor,
                       group: &Option<String>,
                       source: &Option<String>,
                       pasted: bool,
                       editable: bool| NodeSummary {
            selected: selected.as_deref() == Some(id.as_str()),
            id,
            label: node.name.clone(),
            protocol: engine::protocol_name(&node.protocol),
            group: group.clone(),
            editable,
            source: source.clone(),
            pasted,
        };
        let own = self
            .nodes
            .iter()
            .filter(|node| engine::is_supported(node))
            .map(|node| summary(node.id.clone(), node, &group, &own_id, own_pasted, true));
        let others = self.others.iter().flat_map(|other| {
            let group = Some(other.name.clone());
            let source = Some(other.id.clone());
            let pasted = self
                .state
                .sources
                .iter()
                .find(|source| source.id == other.id)
                .is_some_and(is_pasted);
            other
                .nodes
                .iter()
                .map(|node| {
                    summary(
                        other.outbound_id(&node.id),
                        node,
                        &group,
                        &source,
                        pasted,
                        false,
                    )
                })
                .collect::<Vec<_>>()
        });
        own.chain(others).collect()
    }

    /// The routed profile's policy groups, members labelled with node names.
    pub fn groups(&self) -> Vec<GroupSummary> {
        let Some(profile) = self.routed() else {
            return Vec::new();
        };
        profile::groups(&profile)
            .into_iter()
            .map(|group| GroupSummary {
                tag: group.id,
                group_type: match group.kind.as_str() {
                    "select" => "selector".to_string(),
                    "url-test" => "urltest".to_string(),
                    other => other.to_string(),
                },
                selected: group.choice,
                outbound_labels: group
                    .members
                    .iter()
                    .map(|member| self.node_name(member).unwrap_or_else(|| member.clone()))
                    .collect(),
                outbounds: group.members,
            })
            .collect()
    }

    /// Picks `member` for the select group `group`; a running engine restarts on it.
    pub fn select_group_member(
        &mut self,
        group: &str,
        member: &str,
    ) -> Result<OperationResult, String> {
        let mut profile = self.routed().ok_or_else(|| {
            refusal::coded(
                "error.no_policy_groups",
                "the current subscription has no policy groups",
            )
        })?;
        profile::set_group_default(&mut profile, group, member)?;
        self.state
            .group_choices
            .insert(group.to_string(), member.to_string());
        self.save()?;
        let label = self.node_name(member).unwrap_or_else(|| member.to_string());
        if self.restart_if_running()? {
            Ok(OperationResult::coded(
                "group.member_reconnected",
                format!("Policy group {group} now uses {label}; reconnected"),
            )
            .with("group", group)
            .with("member", label))
        } else {
            Ok(OperationResult::coded(
                "group.member_set",
                format!("Policy group {group} now uses {label}"),
            )
            .with("group", group)
            .with("member", label))
        }
    }

    /// Where a replayed request goes in (the running engine's local proxy) and the HTTPS decryption root it has
    /// to trust while decryption is on.
    /// Where a replayed request goes: the local proxy on the desktop; on Android, whose own traffic stays out of
    /// the VPN, the engine's replay proxy (127.0.0.1, fresh port and credentials each start), started on first use.
    pub fn replay_target(&self) -> Result<desktop_mitm::replay::Target, String> {
        if !self.engine.is_running() {
            return Err(
                "connect first: replayed requests go through the running engine".to_string(),
            );
        }
        let decrypt = self.state.preferences.https_decryption;
        let root = if decrypt {
            std::fs::read_to_string(&self.mitm_root().certificate_path).ok()
        } else {
            None
        };
        if cfg!(target_os = "android") {
            let running = self.engine.replay_proxy(None)?;
            let answer =
                if running.get("running").and_then(serde_json::Value::as_bool) == Some(true) {
                    running
                } else {
                    self.engine.replay_proxy(Some(decrypt))?
                };
            return desktop_mitm::replay::Target::from_replay_proxy(&answer, root);
        }
        let proxy = self.engine.address().ok_or_else(|| {
            refusal::coded(
                "error.connect_first_replay",
                "connect first: replayed requests go through the running engine",
            )
        })?;
        Ok(desktop_mitm::replay::Target {
            proxy,
            credentials: None,
            root_pem: root,
        })
    }

    pub fn subscriptions(&self) -> Vec<SubscriptionSummary> {
        self.state
            .sources
            .iter()
            .map(|source| SubscriptionSummary {
                id: source.id.clone(),
                location: source.location.clone(),
                selected: source.selected,
                last_successful_update: source.last_success.map(format_time),
                last_attempt: source.last_attempt.map(format_time),
                next_attempt: None,
                result: if source.last_error.is_some() {
                    "failed"
                } else {
                    "succeeded"
                }
                .to_string(),
                added_node_count: 0,
                removed_node_count: 0,
                changed_node_count: 0,
                error_code: None,
                last_update_error: source.last_error.clone(),
                name: subscription_meta::display_name(source.name.as_deref(), &source.location),
                node_count: source.node_count,
                upload: source.user_info.and_then(|info| info.upload),
                download: source.user_info.and_then(|info| info.download),
                total: source.user_info.and_then(|info| info.total),
                expire: source.user_info.and_then(|info| info.expire),
                update_interval_hours: source.effective_interval_hours(),
                refreshable: source.refreshable(),
                pasted: is_pasted(source),
            })
            .collect()
    }

    /// Records what the server's headers said about source `id` (the selected one when `None`).
    pub fn record_response(
        &mut self,
        id: Option<&str>,
        meta: subscription_meta::ResponseMeta,
    ) -> Result<(), String> {
        let id = id
            .map(str::to_string)
            .or_else(|| self.state.selected_source().map(|source| source.id.clone()));
        if let Some(source) = self
            .state
            .sources
            .iter_mut()
            .find(|source| Some(&source.id) == id.as_ref())
        {
            source.record_response(meta);
            self.save()?;
        }
        Ok(())
    }

    pub fn rename_subscription(&mut self, id: &str, name: &str) -> Result<OperationResult, String> {
        let name = subscription_meta::clean_name(name)
            .ok_or_else(|| refusal::coded("error.name_required", "enter a name"))?;
        self.source_mut(id)?.name = Some(name);
        self.save()?;
        // Linked policy groups are named after their subscriptions.
        self.reload_nodes();
        done("subscription.renamed", "Subscription renamed")
    }

    pub fn set_subscription_interval(
        &mut self,
        id: &str,
        hours: u32,
    ) -> Result<OperationResult, String> {
        let hours = hours.min(subscription_meta::MAX_UPDATE_INTERVAL_HOURS);
        self.source_mut(id)?.update_interval_hours = Some(hours);
        self.save()?;
        if hours == 0 {
            done(
                "subscription.interval_off",
                "Automatic updates are off for this subscription",
            )
        } else {
            Ok(OperationResult::coded(
                "subscription.interval",
                format!("This subscription updates every {hours} hours"),
            )
            .with("hours", hours))
        }
    }

    fn source_mut(&mut self, id: &str) -> Result<&mut SavedSource, String> {
        self.state
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or_else(|| refusal::coded(SUBSCRIPTION_MISSING, "the subscription was not found"))
    }

    /// Source `id`'s URL when it can be fetched again.
    pub fn source_location(&self, id: &str) -> Option<String> {
        self.state
            .sources
            .iter()
            .find(|source| source.id == id && source.refreshable())
            .map(|source| source.location.clone())
    }

    /// Whether the engine is to be started again when it stops by itself (`auto_recover_core`).
    pub fn auto_recover_core(&self) -> bool {
        self.state.preferences.auto_recover_core
    }

    /// Whether the nodes are tested every 30 minutes while connected and the fastest one is chosen.
    pub fn auto_select_fastest(&self) -> bool {
        self.state.preferences.auto_select_fastest
    }

    /// Whether the engine stopped by itself since the last call and is to be started again; the answer is given once.
    pub fn take_recover(&mut self) -> bool {
        std::mem::take(&mut self.recover_pending) && self.state.preferences.auto_recover_core
    }

    /// How many times the user (or the Wi-Fi rules) disconnected; read together with [`Backend::take_recover`].
    pub fn disconnect_count(&self) -> u64 {
        self.disconnects
    }

    /// Whether a recovery that started at disconnect count `since` may still start the engine: the setting is
    /// still on and nobody disconnected meanwhile.
    pub fn recovery_allowed(&self, since: u64) -> bool {
        self.state.preferences.auto_recover_core && self.disconnects == since
    }

    /// Connects as a recovery step: `None`, with the engine left alone, when [`Backend::recovery_allowed`] no
    /// longer holds. The check and the start are one step under the backend's lock, so a disconnect is either
    /// before it (and stops it) or after it (and stops the engine).
    pub fn connect_for_recovery(&mut self, since: u64) -> Option<Result<OperationResult, String>> {
        if !self.recovery_allowed(since) {
            return None;
        }
        Some(self.connect())
    }

    /// Sources whose automatic update is due now, as (id, URL). None while automatic updates are switched off.
    pub fn due_sources(&self) -> Vec<(String, String)> {
        if !self.state.preferences.auto_update_subscriptions {
            return Vec::new();
        }
        let time = now();
        self.state
            .sources
            .iter()
            .filter(|source| source.update_due(time))
            .map(|source| (source.id.clone(), source.location.clone()))
            .collect()
    }

    /// Records why a connection could not start before the engine was reached.
    pub fn record_error(&mut self, error: &str) {
        self.log(LogLevel::Error, &format!("connect failed: {error}"));
        self.last_error = Some(error.to_string());
    }

    pub fn connect(&mut self) -> Result<OperationResult, String> {
        let result = self.start();
        self.last_error = result.as_ref().err().cloned();
        match &result {
            Ok(done) => {
                self.disconnect_watch.connected();
                self.log(LogLevel::Info, &done.message);
            }
            Err(error) => self.log(LogLevel::Error, &format!("connect failed: {error}")),
        }
        result
    }

    fn notifications_path(&self) -> PathBuf {
        self.store.dir().join("notifications.json")
    }

    /// The notification switches, changed to `update` first when given; `language` (the window's) sets the
    /// language of the texts.
    pub fn notification_settings(
        &mut self,
        update: Option<NotificationSettings>,
        language: &str,
    ) -> Result<NotificationSettings, String> {
        let mut next = update.unwrap_or_else(|| self.notifications.clone());
        if !language.is_empty() {
            next.language = language.to_string();
        }
        if next != self.notifications {
            next.save(&self.notifications_path()).map_err(|error| {
                format!("the notification settings could not be saved: {error}")
            })?;
            self.notifications = next;
        }
        Ok(self.notifications.clone())
    }

    /// What to notify since the last call: an unexpected stop of the engine, and what scripts posted. Called
    /// every few seconds.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        let running = self.engine.is_running();
        if self.disconnect_watch.stopped_unexpectedly(running) {
            self.log(LogLevel::Error, "the connection stopped unexpectedly");
            self.recover_pending = self.state.preferences.auto_recover_core;
            return self.notifications.disconnected(false).into_iter().collect();
        }
        if !running {
            return Vec::new();
        }
        self.engine
            .script_notifications()
            .map(|answer| self.notifications.script_notices(&answer))
            .unwrap_or_default()
    }

    fn on_demand_path(&self) -> PathBuf {
        self.store.dir().join("on-demand.json")
    }

    /// The Wi-Fi rules, changed to `update` first when given; changed rules apply to the current network at
    /// the next sample.
    pub fn on_demand_settings(
        &mut self,
        update: Option<OnDemandSettings>,
    ) -> Result<OnDemandSettings, String> {
        if let Some(update) = update {
            let next = update
                .checked()
                .map_err(|name| format!("\"{name}\" is not a Wi-Fi name (1 to 32 bytes)"))?;
            if next != self.on_demand {
                next.save(&self.on_demand_path())
                    .map_err(|error| format!("the Wi-Fi rules could not be saved: {error}"))?;
                self.on_demand = next;
                self.on_demand_watch.reset();
            }
        }
        Ok(self.on_demand.clone())
    }

    pub fn on_demand_enabled(&self) -> bool {
        self.on_demand.enabled
    }

    /// Whether the proxy's engine runs on a TUN device: the gateway's precondition.
    #[cfg(any(target_os = "linux", windows))]
    pub fn tun_engine_up(&self) -> bool {
        self.engine.is_running() && self.state.tun_mode && engine::tunnel_attached()
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub fn tun_engine_up(&self) -> bool {
        false
    }

    /// Whether the engine runs, for the Wi-Fi rules to tell that a failed connect no longer needs a retry.
    pub fn engine_running(&self) -> bool {
        self.engine.is_running()
    }

    /// Forgets the network the Wi-Fi rules acted on last, so that a connect they started and that failed is tried
    /// again on the same network at the next sample.
    pub fn retry_on_demand(&mut self) {
        self.on_demand_watch.reset();
    }

    /// The notice when a connect the Wi-Fi rules started failed with `error`; logged too.
    pub fn on_demand_failed_notice(&self, error: &str) -> Option<Notice> {
        self.log(
            LogLevel::Error,
            &format!("Wi-Fi rules: connecting failed: {error}"),
        );
        self.notifications.on_demand_failed(error)
    }

    /// The notice when the Wi-Fi rules stopped trying to connect on this network after `failures` failed connects
    /// in a row (`on_demand::retry`), the last with `error`; logged too.
    pub fn on_demand_stopped_notice(&self, error: &str, failures: u32) -> Option<Notice> {
        self.log(
            LogLevel::Error,
            &format!(
                "Wi-Fi rules: connecting failed {failures} times in a row, stopped trying on this network: {error}"
            ),
        );
        self.notifications.on_demand_stopped(error, failures)
    }

    /// What the rules want on `network` when it is new and the connection is not already that way.
    pub fn on_demand_action(&mut self, network: Network) -> Option<OnDemandAction> {
        let running = self.engine.is_running();
        match self.on_demand_watch.observe(&self.on_demand, network)? {
            OnDemandAction::Connect if !running => {
                self.log(LogLevel::Info, "Wi-Fi rules: connecting");
                Some(OnDemandAction::Connect)
            }
            OnDemandAction::Disconnect if running => {
                self.log(LogLevel::Info, "Wi-Fi rules: disconnecting");
                Some(OnDemandAction::Disconnect)
            }
            _ => None,
        }
    }

    /// The notice for a failed automatic update of source `id`.
    /// The notice for a failed automatic update of source `id`: only the first failure since its last success,
    /// so a subscription that keeps failing is reported once rather than at every retry.
    pub fn subscription_failed_notice(&self, id: &str, error: &str) -> Option<Notice> {
        let failures = self
            .state
            .sources
            .iter()
            .find(|source| source.id == id)?
            .failures;
        if !subscription_meta::notify_failure(failures) {
            return None;
        }
        self.notifications
            .subscription_failed(&self.source_name(id), error)
    }

    fn source_name(&self, id: &str) -> String {
        self.state
            .sources
            .iter()
            .find(|source| source.id == id)
            .map(|source| subscription_meta::display_name(source.name.as_deref(), &source.location))
            .unwrap_or_default()
    }

    pub(crate) fn log_path(&self) -> PathBuf {
        self.store.dir().join("logs").join("app.log")
    }

    /// Records an event in the app's log (the log viewer, `logs`).
    pub fn log(&self, level: LogLevel, message: &str) {
        let _ = app_log::append(&self.log_path(), level, message);
    }

    /// The last lines of the app's log, oldest first; emptied first with `clear`.
    pub fn logs(&self, clear: bool) -> Result<Vec<LogEntry>, String> {
        let files = [("app", self.log_path())];
        if clear {
            app_log::clear(&files)
                .map_err(|error| format!("the log could not be cleared: {error}"))?;
        }
        Ok(app_log::read(&files, LOG_LINES))
    }

    fn start(&mut self) -> Result<OperationResult, String> {
        // What an earlier run left changed goes back first, so its backup is not mistaken for this connection's.
        self.settle_pending_restore();
        // The proxy's engine carries the joined networks itself in TUN mode, on the adapter the one for the mesh
        // alone holds, and the local proxy carries none: either way the one for the mesh alone gives way.
        #[cfg(any(target_os = "linux", windows))]
        self.stop_mesh_only();
        let (label, address) = self.launch()?;
        // Through the TUN device every application is carried already; the system proxy stays as it is.
        if self.engine.address().is_none() {
            return Ok(OperationResult::coded(
                "connect.connected_via",
                format!("Connected through {label}"),
            )
            .with("node", &label));
        }
        if self.state.preferences.system_proxy
            && self.state.proxy_backup.is_none()
            && self.session.proxy_settings().is_some()
        {
            if let Err(error) = self.take_over_proxy(address.port()) {
                self.engine.stop();
                return Err(error);
            }
        }
        Ok(OperationResult::coded(
            "connect.connected_via_at",
            format!("Connected through {label} on {address}"),
        )
        .with("node", &label)
        .with("address", address))
    }

    /// Points the desktop's proxy at `port` and keeps the backup on disk. A backup that cannot be saved undoes the
    /// change: a proxy setting whose way back is lost when the process ends is never left in place.
    fn take_over_proxy(&mut self, port: u16) -> Result<(), String> {
        let backup = self
            .session
            .apply_proxy(port)
            .map_err(|error| format!("the system proxy could not be set: {error}"))?;
        self.state.proxy_backup = Some(backup.clone());
        if let Err(error) = self.save() {
            self.state.proxy_backup = None;
            return Err(match self.session.restore_proxy(&backup) {
                Ok(()) => format!("the system proxy was not changed: {error}"),
                Err(restore) => {
                    // Kept in memory so "restore network settings" can still try while this run lasts.
                    self.state.proxy_backup = Some(backup);
                    format!(
                        "the system proxy is set but its backup could not be saved ({error}), and undoing it failed: {restore}"
                    )
                }
            });
        }
        Ok(())
    }

    /// Puts back what an earlier run left changed when this run could not reach the user's session at start.
    fn settle_pending_restore(&mut self) {
        if self.proxy_restore_pending
            && self.session.proxy_settings().is_some()
            && self.restore_proxy().is_ok()
        {
            self.proxy_restore_pending = false;
        }
    }

    /// Sets the system proxy now when the engine already runs and the user's session could not be reached
    /// when it started: a service that connects at boot has no window to ask until the user signs in.
    /// Also puts back proxy settings an earlier run left changed, when no session was there to do it at start.
    pub fn session_arrived(&mut self) {
        self.settle_pending_restore();
        self.apply_saved_login_entry();
        let Some(address) = self.engine.address() else {
            return;
        };
        if !self.state.preferences.system_proxy
            || self.state.proxy_backup.is_some()
            || self.session.proxy_settings().is_none()
        {
            return;
        }
        if let Err(error) = self.take_over_proxy(address.port()) {
            self.log(LogLevel::Error, &error);
            self.last_error = Some(error);
        }
    }

    /// Windows: the login entry belongs to the user's session, not to the service that keeps the choice, and another
    /// window (a window started again, another user's) may answer for it than the one that was asked to set it. A
    /// window that arrives is given the saved choice when its own entry differs, so that the choice is kept by the
    /// core and not by whichever window was asked last. Elsewhere the window's own entry (the autostart file the
    /// user may have taken out by hand) stays as the user left it.
    /// What the login switch shows: on Windows the core's saved choice (see above), elsewhere the entry itself.
    fn login_entry_wanted(&self) -> bool {
        if cfg!(windows) {
            self.state.preferences.start_after_login
        } else {
            self.session.starts_after_login()
        }
    }

    fn apply_saved_login_entry(&mut self) {
        if !cfg!(windows) {
            return;
        }
        let wanted = self.state.preferences.start_after_login;
        if self.session.starts_after_login() != wanted {
            if let Err(error) = self.session.set_start_after_login(wanted) {
                self.log(
                    LogLevel::Error,
                    &format!("the login entry could not be put as it was saved: {error}"),
                );
            }
        }
    }

    /// Stops the engine without touching the saved state or the last error; on Android this also lets go of
    /// the VPN's TUN descriptor.
    pub fn stop_engine(&mut self) {
        // Android's VPN went away (revoked, or another VPN took over): what capture holds is kept as a session.
        let carry = self.preserve_capture(desktop_mitm::sessions::AutoSave::Disconnect);
        self.engine.stop();
        self.view_saved_capture(&carry);
    }

    pub fn disconnect(&mut self) -> Result<OperationResult, String> {
        // Capture lives only as long as the engine: what it holds is kept as a session, as on iOS and macOS, and
        // stays on screen from the capture viewer.
        let carry = self.preserve_capture(desktop_mitm::sessions::AutoSave::Disconnect);
        self.engine.stop();
        self.view_saved_capture(&carry);
        self.disconnect_watch.disconnected();
        self.disconnects = self.disconnects.wrapping_add(1);
        self.recover_pending = false;
        self.last_error = None;
        self.log(LogLevel::Info, "Disconnected");
        // A failure stays the last error, which the window shows; the engine is stopped either way.
        let _ = self.restore_proxy();
        let note = self.take_capture_note();
        Ok(OperationResult::coded("disconnect.done", "Disconnected").noted(&note))
    }

    /// Puts the desktop's proxy settings back from the backup and forgets it once that is on disk. A failure is
    /// logged, kept as the last error and returned.
    fn restore_proxy(&mut self) -> Result<(), String> {
        let Some(backup) = self.state.proxy_backup.clone() else {
            return Ok(());
        };
        let restored = self
            .session
            .restore_proxy(&backup)
            .map_err(|error| format!("the system proxy could not be restored: {error}"))
            .and_then(|()| {
                self.state.proxy_backup = None;
                // The settings are back; a backup still on disk is only applied once more, which changes nothing.
                self.save()
            });
        if let Err(error) = &restored {
            self.log(LogLevel::Error, error);
            self.last_error = Some(error.clone());
        }
        restored
    }

    pub fn restore_network_settings(&mut self) -> Result<OperationResult, String> {
        if self.state.proxy_backup.is_none() {
            return done(
                "proxy.not_managed",
                "The system proxy settings are not changed by this app",
            );
        }
        self.restore_proxy()?;
        self.proxy_restore_pending = false;
        done("proxy.restored", "System proxy settings restored")
    }

    fn traffic_path(&self) -> PathBuf {
        self.store.dir().join("traffic-stats.json")
    }

    /// Counts what the running engine's connections moved since the last call; the statistics are saved at most
    /// once a minute and when the app closes.
    pub fn count_traffic(&mut self) {
        if !self.engine.is_running() {
            self.traffic_counter.reset();
            return;
        }
        let Ok(list) = self
            .engine
            .control(&serde_json::json!({ "cmd": "connections" }))
        else {
            return;
        };
        let now = now();
        if self.traffic_counter.ingest(&list, &mut self.traffic, now) {
            self.traffic_unsaved = true;
        }
        // Traffic counted earlier is written even when this round added nothing: a connection that went quiet
        // before the minute was up is not left in memory only.
        if self.traffic_unsaved && now >= self.traffic_saved_at + 60 {
            self.save_traffic();
        }
    }

    /// Writes the statistics. Only a successful write clears the unsaved mark and starts the next minute; a failed
    /// one is tried again at the next count.
    fn save_traffic(&mut self) {
        if self.traffic.save(&self.traffic_path()).is_ok() {
            self.traffic_unsaved = false;
            self.traffic_saved_at = now();
        }
    }

    /// The traffic statistics, emptied first with `clear`.
    pub fn traffic_stats(&mut self, clear: bool) -> TrafficStats {
        if clear {
            self.traffic.clear();
            self.save_traffic();
        }
        self.traffic.prune(now());
        self.traffic.clone()
    }

    /// The engine's metrics text while it runs, and whether the client is connected.
    pub fn metrics(&self) -> (Option<String>, bool) {
        (self.engine.metrics(), self.engine.is_running())
    }

    /// Rebuilds the engine's connections after a network change or a wake; nothing while it is stopped.
    /// Tells the running engine which network it is on, for `subnet` policy groups; nothing while it is stopped.
    pub fn set_network(&self, network: &engine::NetworkFacts) {
        if self.engine.is_running() {
            let _ = self.engine.set_network(network);
        }
    }

    pub fn reset_network(&self, reset: network_watch::Reset) {
        if self.engine.is_running() {
            self.log(LogLevel::Info, "network changed: connections rebuilt");
        }
        // The engine for the mesh alone runs on the adapter of whichever network the machine is on.
        #[cfg(any(target_os = "linux", windows))]
        self.mesh_only.reset_network(reset);
        let _ = self.engine.reset_network(reset);
    }

    /// Stops the engine and puts the proxy settings back; called when the window closes.
    pub fn shutdown(&mut self) {
        // Under the hold that stops the engines: a settle that comes after finds it set and starts nothing.
        #[cfg(any(target_os = "linux", windows))]
        {
            self.mesh_ending = true;
        }
        self.save_traffic();
        let _ = self.preserve_capture(desktop_mitm::sessions::AutoSave::Disconnect);
        self.engine.stop();
        // Its adapter, routes and name resolution rules go with the service, not with the process.
        self.mesh_only.stop();
        let _ = self.restore_proxy();
    }

    pub fn save_preferences(
        &mut self,
        input: &PreferencesInput,
    ) -> Result<OperationResult, String> {
        if self.session.starts_after_login() != input.start_after_login {
            self.session
                .set_start_after_login(input.start_after_login)?;
        }
        // Kept here as well, so that a window that is started again (or another user's) finds the choice: see
        // [`Backend::session_arrived`].
        self.state.preferences.start_after_login = input.start_after_login;
        self.state.preferences.auto_connect = input.auto_connect;
        if let Some(on) = input.auto_subscription_refresh {
            self.state.preferences.auto_update_subscriptions = on;
        }
        if let Some(on) = input.auto_recover_core {
            self.state.preferences.auto_recover_core = on;
        }
        if let Some(on) = input.auto_select_fastest_node {
            self.state.preferences.auto_select_fastest = on;
        }
        self.save()?;
        done("preferences.saved", "Settings saved")
    }

    pub fn validate(&self) -> Result<OperationResult, String> {
        if let Some(error) = &self.configuration_error {
            return Err(error.clone());
        }
        let supported = self
            .nodes
            .iter()
            .filter(|node| engine::is_supported(node))
            .count();
        if supported == 0 {
            return Err(refusal::coded(
                NO_SUPPORTED_NODES,
                "no node the embedded engine can run",
            ));
        }
        Ok(OperationResult::coded(
            "validate.supported",
            format!(
                "{supported} of {} nodes can run on the embedded engine",
                self.nodes.len()
            ),
        )
        .with("supported", supported)
        .with("total", self.nodes.len()))
    }

    /// Writes a report without node addresses, names or credentials. `health` is the client health section
    /// (integrity, cold start, redacted crash reports), appended as it is.
    pub fn diagnostics(&self, health: &str) -> Result<OperationResult, String> {
        let report = self.diagnostics_report(health);
        let path = self
            .store
            .write_report(&format!("diagnostics-{}.log", now()), &report)
            .map_err(|error| format!("the report could not be written: {error}"))?;
        Ok(OperationResult::coded(
            "diagnostics.saved",
            format!("Diagnostics report saved to {}", path.display()),
        )
        .with("path", path.display()))
    }

    /// The diagnostics report: the client's state, `health`, and the last lines of the app's log.
    pub fn diagnostics_report(&self, health: &str) -> String {
        let snapshot = self.snapshot();
        let mut protocols: Vec<String> = self
            .nodes
            .iter()
            .map(|node| engine::protocol_name(&node.protocol))
            .collect();
        protocols.sort();
        protocols.dedup();
        let report = format!(
            "AnixOps Net (Linux) {}\nconnection: {}\ncore: {}\nsystem proxy: {} ({})\ndesktop: {}\nsources: {}\nnodes: {} ({} supported)\nprotocols: {}\nlast error: {}\nconfiguration error: {}\n",
            env!("CARGO_PKG_VERSION"),
            snapshot.connection,
            snapshot.core.label,
            snapshot.proxy.label,
            snapshot.proxy.detail.as_deref().unwrap_or("-"),
            self.session.proxy_settings().unwrap_or("unsupported"),
            self.state.sources.len(),
            self.nodes.len(),
            self.nodes.iter().filter(|node| engine::is_supported(node)).count(),
            protocols.join(", "),
            snapshot.last_error.as_deref().unwrap_or("none"),
            snapshot.configuration_error.as_deref().unwrap_or("none"),
        );
        let log = self
            .logs(false)
            .unwrap_or_default()
            .iter()
            .rev()
            .take(DIAGNOSTIC_LOG_LINES)
            .rev()
            .map(|entry| format!("{} {:?} {}", entry.time_ms, entry.level, entry.message))
            .collect::<Vec<_>>()
            .join("\n");
        format!("{report}\n{health}\n\n--- app log ---\n{log}\n")
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `YYYY-MM-DD HH:MM UTC` from Unix seconds.
pub fn format_time(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let minutes = (seconds % 86_400) / 60;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
    )
}

/// How long a delay result reads in a message.
pub fn format_delay(delay: Duration) -> String {
    format!("{} ms", delay.as_millis())
}

/// Tests open many backends in one process, each in a folder of its own that it removes when done, but the DNS
/// files are process-wide and set only once. They go to one folder that no test removes, so a test never writes
/// into a folder another test is removing (on Windows that fails with "Access is denied").
#[cfg(test)]
pub(crate) static SHARED_DNS_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn pin_shared_test_files() {
    let dir =
        std::env::temp_dir().join(format!("anixops-net-backend-shared-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    desktop_dns::custom::use_file(dir.join("dns-settings.json"));
    desktop_dns::redirects::use_file(dir.join("redirects.json"));
    desktop_dns::data_sources::use_file(dir.join("data-sources.json"));
    desktop_dns::devices::use_file(dir.join("devices.json"));
}
