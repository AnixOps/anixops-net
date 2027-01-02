//! What the client keeps between runs: subscription sources and their cached content, the selected node,
//! preferences, the routing mode with policy group choices and the system proxy settings to restore. Everything lives under
//! `$XDG_CONFIG_HOME/anixops-net` (or `~/.config/anixops-net`); files that can hold node credentials are
//! written owner-only.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use engine_embedded::profile;
use serde::{Deserialize, Serialize};

use super::system_proxy::ProxyBackup;
use desktop_dns::DnsPreset;

pub const DEFAULT_LISTEN_PORT: u16 = 7890;

/// How traffic is split. Public builds ship no preset list modes
/// (docs/no-presets.md): a state saved with one of them loads as [`RoutingMode::Rule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum RoutingMode {
    /// The subscription's own rules and policy groups and the user's rules; a single-node profile sends
    /// everything through its node.
    #[default]
    Rule,
    /// Everything through the node the rule mode's `FINAL` takes (the engine's global mode).
    Global,
    /// Everything direct.
    Direct,
}

impl From<String> for RoutingMode {
    fn from(value: String) -> Self {
        Self::parse(&value).unwrap_or_default()
    }
}

impl RoutingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Global => "global",
            Self::Direct => "direct",
        }
    }

    /// Every mode, in the order clients list them.
    pub const ALL: [Self; 3] = [Self::Rule, Self::Global, Self::Direct];

    /// A mode a client asks for; the removed preset modes are refused.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "rule" => Some(Self::Rule),
            "global" => Some(Self::Global),
            "direct" => Some(Self::Direct),
            _ => None,
        }
    }

    /// The engine's name for this mode.
    pub fn profile_mode(self) -> profile::RoutingMode {
        match self {
            Self::Rule => profile::RoutingMode::Rule,
            Self::Global => profile::RoutingMode::Global,
            Self::Direct => profile::RoutingMode::Direct,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    pub sources: Vec<SavedSource>,
    pub selected_node: Option<String>,
    pub preferences: Preferences,
    pub listen_port: u16,
    pub routing_mode: RoutingMode,
    pub dns_preset: DnsPreset,
    /// Refuse UDP to port 443 so apps fall back from QUIC to TCP (the engine's `block_quic`).
    pub block_quic: bool,
    /// Debug mode's direct egress: the engine runs a profile with no node (the engine's `direct` outbound), so
    /// capture, HTTPS decryption and rewrites work before anything is imported.
    pub direct_egress: bool,
    /// Linux desktop TUN mode: a polkit helper creates the TUN device and its routes, and the engine carries
    /// every application through it instead of the local proxy.
    pub tun_mode: bool,
    /// The member picked in each select policy group of the selected source, by group id.
    pub group_choices: BTreeMap<String, String>,
    /// Set while the client has changed the desktop's proxy settings; cleared once they are restored.
    pub proxy_backup: Option<ProxyBackup>,
    /// What AI tools on this computer may read (设置 › 高级 › 外部工具访问, docs/mcp-desktop.md); off until the
    /// user turns it on.
    pub agent_access: AgentAccess,
    next_source: u32,
}

/// The user's settings for AI tools. Only a window changes them; an AI tool can read but never change them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentAccess {
    /// AI tools may read the client's state.
    pub read: bool,
    /// AI tools may ask for actions, each confirmed by the user in a window. Only together with `read`.
    pub act: bool,
    /// How much of a captured request they see: `summary`, `headers` or `bodies`, always masked. Kept as text so
    /// a level a later version adds reads back as the narrowest here instead of losing the saved state.
    pub content: String,
}

impl Default for AgentAccess {
    fn default() -> Self {
        Self {
            read: false,
            act: false,
            content: "summary".to_string(),
        }
    }
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            selected_node: None,
            preferences: Preferences::default(),
            listen_port: DEFAULT_LISTEN_PORT,
            routing_mode: RoutingMode::default(),
            dns_preset: DnsPreset::default(),
            block_quic: false,
            direct_egress: false,
            tun_mode: false,
            group_choices: BTreeMap::new(),
            proxy_backup: None,
            agent_access: AgentAccess::default(),
            next_source: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub start_after_login: bool,
    pub auto_connect: bool,
    /// Point the desktop's proxy settings at the local proxy while connected.
    pub system_proxy: bool,
    /// Decrypt the HTTPS hosts the enabled plugins name, with the root under `mitm/`.
    pub https_decryption: bool,
    /// Update the subscriptions by themselves, each by its own interval. Off, only the user's update button does.
    pub auto_update_subscriptions: bool,
    /// Connect again when the engine stops by itself while the user wanted it connected.
    pub auto_recover_core: bool,
    /// While connected, test the nodes every 30 minutes and switch to the fastest one.
    pub auto_select_fastest: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            start_after_login: false,
            auto_connect: false,
            system_proxy: true,
            https_decryption: false,
            auto_update_subscriptions: true,
            // Desktop: off. 1.0.4 had no such switch and never restarted the engine by itself, so a config saved
            // before the switch existed (the key is missing) must not start taking traffic back after an upgrade.
            // Android: on, with no switch (product decision `X-android-recover-default`, docs/platform-parity.md).
            auto_recover_core: cfg!(target_os = "android"),
            auto_select_fastest: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSource {
    pub id: String,
    /// The URL or file path, or "粘贴的节点" for links pasted directly.
    pub location: String,
    pub selected: bool,
    pub last_success: Option<u64>,
    pub last_attempt: Option<u64>,
    pub last_error: Option<String>,
    /// The user's name for it, else the server's title; shown as the host when unset.
    #[serde(default)]
    pub name: Option<String>,
    /// Traffic and expiry from the last download's `subscription-userinfo` header.
    #[serde(default)]
    pub user_info: Option<subscription_meta::UserInfo>,
    #[serde(default)]
    pub node_count: Option<usize>,
    /// Hours between automatic updates; 0 updates by hand only. Unset follows the server's
    /// `profile-update-interval`, else the default.
    #[serde(default)]
    pub update_interval_hours: Option<u32>,
    #[serde(default)]
    pub suggested_interval_hours: Option<u32>,
    /// Failed updates since the last successful one; automatic updates wait longer after each
    /// (`subscription_meta::UpdateSchedule`).
    #[serde(default)]
    pub failures: u32,
    /// For pasted links: the sync records of the links these took the place of, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
}

impl SavedSource {
    pub fn refreshable(&self) -> bool {
        self.location.starts_with("https://") || self.location.starts_with("http://")
    }

    pub fn effective_interval_hours(&self) -> u32 {
        self.update_interval_hours
            .or(self.suggested_interval_hours)
            .unwrap_or(subscription_meta::DEFAULT_UPDATE_INTERVAL_HOURS)
    }

    /// The times its automatic updates follow.
    pub fn schedule(&self) -> subscription_meta::UpdateSchedule {
        subscription_meta::UpdateSchedule {
            last_success: self.last_success,
            last_attempt: self.last_attempt,
            failures: self.failures,
            interval_hours: self.effective_interval_hours(),
        }
    }

    /// Whether an automatic update is due at `now` (Unix seconds); after a failure it waits for the retry time
    /// rather than coming up again at the updater's next check.
    pub fn update_due(&self, now: u64) -> bool {
        self.refreshable() && self.schedule().is_due(now)
    }

    /// Keeps what the server said: its title names the source until the user renames it, and traffic
    /// figures stay when a later download leaves the header out.
    pub fn record_response(&mut self, meta: subscription_meta::ResponseMeta) {
        if self.name.is_none() {
            self.name = meta.title;
        }
        if meta.user_info.is_some() {
            self.user_info = meta.user_info;
        }
        if meta.update_interval_hours.is_some() {
            self.suggested_interval_hours = meta.update_interval_hours;
        }
    }
}

impl SavedState {
    pub fn selected_source(&self) -> Option<&SavedSource> {
        self.sources.iter().find(|source| source.selected)
    }

    /// Makes sure new sources are numbered above `highest`, the largest number a file of an earlier source still
    /// carries (`Store::highest_source_number`): a new source never takes over another one's cached content or
    /// node edits, even when the index that knew them was lost.
    pub fn reserve_source_numbers(&mut self, highest: u32) {
        self.next_source = self.next_source.max(highest.saturating_add(1));
    }

    /// Adds a source and selects it. Returns its id.
    pub fn add_source(&mut self, location: &str, now: u64) -> String {
        let id = format!("s{}", self.next_source.max(1));
        self.next_source = self.next_source.max(1) + 1;
        for source in &mut self.sources {
            source.selected = false;
        }
        self.sources.push(SavedSource {
            id: id.clone(),
            location: location.to_string(),
            selected: true,
            last_success: Some(now),
            last_attempt: Some(now),
            last_error: None,
            name: None,
            user_info: None,
            node_count: None,
            update_interval_hours: None,
            suggested_interval_hours: None,
            failures: 0,
            replaces: Vec::new(),
        });
        id
    }

    /// Adds a source another client knew, without selecting it and without a download time: the caller fills
    /// in what that client recorded.
    pub(crate) fn adopt_source(&mut self, location: &str) -> &mut SavedSource {
        let id = format!("s{}", self.next_source.max(1));
        self.next_source = self.next_source.max(1) + 1;
        self.sources.push(SavedSource {
            id,
            location: location.to_string(),
            selected: false,
            last_success: None,
            last_attempt: None,
            last_error: None,
            name: None,
            user_info: None,
            node_count: None,
            update_interval_hours: None,
            suggested_interval_hours: None,
            failures: 0,
            replaces: Vec::new(),
        });
        let last = self.sources.len() - 1;
        &mut self.sources[last]
    }

    /// Selects `id`; returns false when there is no such source.
    pub fn select_source(&mut self, id: &str) -> bool {
        if !self.sources.iter().any(|source| source.id == id) {
            return false;
        }
        for source in &mut self.sources {
            source.selected = source.id == id;
        }
        true
    }

    /// Removes `id`; the first remaining source becomes selected if the removed one was.
    pub fn remove_source(&mut self, id: &str) -> bool {
        let Some(index) = self.sources.iter().position(|source| source.id == id) else {
            return false;
        };
        let removed = self.sources.remove(index);
        if removed.selected {
            if let Some(first) = self.sources.first_mut() {
                first.selected = true;
            }
        }
        true
    }
}

/// Reads and writes the state file and the cached subscription contents.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `$XDG_CONFIG_HOME/anixops-net`, else `~/.config/anixops-net`.
    pub fn default_dir() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(config.join("anixops-net"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The saved state, or the default when nothing was saved yet. A state file that cannot be read or understood
    /// is an error, never the default: starting empty over it would hand its subscriptions' ids out again and
    /// replace it at the next save.
    pub fn load(&self) -> Result<SavedState, String> {
        let bytes = match fs::read(self.state_path()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(SavedState::default())
            }
            Err(error) => return Err(format!("the settings file could not be read: {error}")),
        };
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("the settings file is not valid: {error}"))
    }

    /// Moves a state file [`Store::load`] refused out of the way, under a name of its own next to it, so the client
    /// can start empty without overwriting it. Returns where it went.
    pub fn set_aside_state(&self, now: u64) -> io::Result<PathBuf> {
        let mut kept = self.dir.join(format!("state.unreadable-{now}.json"));
        let mut attempt = 1;
        while kept.exists() {
            kept = self
                .dir
                .join(format!("state.unreadable-{now}-{attempt}.json"));
            attempt += 1;
        }
        fs::rename(self.state_path(), &kept)?;
        Ok(kept)
    }

    /// The largest `N` of the cached contents (`sources/sN.txt`) and node edits (`node-edits/sN.json`) on disk; 0
    /// when there are none.
    pub fn highest_source_number(&self) -> u32 {
        let numbers = |folder: &str, extension: &str| -> Vec<u32> {
            let Ok(entries) = fs::read_dir(self.dir.join(folder)) else {
                return Vec::new();
            };
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    name.strip_suffix(extension)?
                        .strip_prefix('s')?
                        .parse::<u32>()
                        .ok()
                })
                .collect()
        };
        numbers("sources", ".txt")
            .into_iter()
            .chain(numbers("node-edits", ".json"))
            .max()
            .unwrap_or(0)
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    pub fn save(&self, state: &SavedState) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(state).map_err(io::Error::other)?;
        self.write_private("state.json", &bytes)
    }

    pub fn read_source(&self, id: &str) -> io::Result<String> {
        fs::read_to_string(self.source_path(id))
    }

    pub fn write_source(&self, id: &str, content: &str) -> io::Result<()> {
        self.write_private(&format!("sources/{id}.txt"), content.as_bytes())
    }

    pub fn remove_source(&self, id: &str) {
        let _ = fs::remove_file(self.source_path(id));
    }

    pub fn write_report(&self, name: &str, content: &str) -> io::Result<PathBuf> {
        self.write_private(name, content.as_bytes())?;
        Ok(self.dir.join(name))
    }

    fn source_path(&self, id: &str) -> PathBuf {
        self.dir.join("sources").join(format!("{id}.txt"))
    }

    /// Writes a file under the store's folder, by its `/`-separated path there.
    pub(crate) fn write_file(&self, relative: &str, bytes: &[u8]) -> io::Result<()> {
        self.write_private(relative, bytes)
    }

    /// Writes through a temporary file and a rename, owner-only.
    fn write_private(&self, relative: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.dir.join(relative);
        let parent = path.parent().unwrap_or(&self.dir);
        fs::create_dir_all(parent)?;
        let temporary = path.with_extension("tmp");
        {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        fs::rename(&temporary, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("anixops-net-state-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn sources_keep_one_selection() {
        let mut state = SavedState::default();
        let first = state.add_source("https://example.com/a", 1);
        let second = state.add_source("https://example.com/b", 2);
        assert_eq!(
            state.selected_source().map(|source| source.id.as_str()),
            Some(second.as_str())
        );
        assert!(state.select_source(&first));
        assert_eq!(
            state
                .sources
                .iter()
                .filter(|source| source.selected)
                .count(),
            1
        );
        assert!(state.remove_source(&first));
        assert_eq!(
            state.selected_source().map(|source| source.id.as_str()),
            Some(second.as_str())
        );
        assert!(!state.select_source("missing"));
        let third = state.add_source("ss://example", 3);
        assert_ne!(third, first, "ids are never reused");
    }

    #[test]
    fn sources_keep_server_meta_and_update_on_their_interval() {
        let mut state = SavedState::default();
        let id = state.add_source("https://example.com/sub", 1000);
        let source = state
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .unwrap();
        assert_eq!(
            source.effective_interval_hours(),
            subscription_meta::DEFAULT_UPDATE_INTERVAL_HOURS
        );
        source.record_response(subscription_meta::ResponseMeta {
            user_info: subscription_meta::UserInfo::parse("upload=1; download=2; total=10"),
            update_interval_hours: Some(6),
            title: Some("Example".to_string()),
        });
        assert_eq!(source.name.as_deref(), Some("Example"));
        assert_eq!(source.user_info.and_then(|info| info.used()), Some(3));
        assert_eq!(source.effective_interval_hours(), 6);
        assert!(!source.update_due(1000 + 6 * 3600 - 1));
        assert!(source.update_due(1000 + 6 * 3600));

        // A rename and the last known traffic survive a download without those headers.
        source.name = Some("Mine".to_string());
        source.record_response(subscription_meta::ResponseMeta {
            title: Some("Other".to_string()),
            ..Default::default()
        });
        assert_eq!(source.name.as_deref(), Some("Mine"));
        assert_eq!(source.user_info.and_then(|info| info.total), Some(10));

        source.update_interval_hours = Some(0);
        assert!(!source.update_due(u64::MAX));
        let pasted = state.add_source("ss://example", 1);
        assert!(!state
            .sources
            .iter()
            .find(|source| source.id == pasted)
            .unwrap()
            .update_due(u64::MAX));
    }

    #[test]
    fn state_round_trips_and_defaults_missing_fields() {
        let dir = temp_dir("roundtrip");
        let store = Store::new(dir.clone());
        assert_eq!(store.load().unwrap(), SavedState::default());

        let mut state = SavedState::default();
        state.add_source("https://example.com/sub", 10);
        state.selected_node = Some("node-1".to_string());
        store.save(&state).unwrap();
        store.write_source("s1", "ss://secret").unwrap();
        assert_eq!(store.load().unwrap(), state);
        assert_eq!(store.read_source("s1").unwrap(), "ss://secret");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("sources/s1.txt"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "cached subscriptions are owner-only");
        }

        fs::write(dir.join("state.json"), br#"{"listen_port": 1080}"#).unwrap();
        let partial = store.load().unwrap();
        assert_eq!(partial.listen_port, 1080);
        assert!(partial.preferences.system_proxy);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_state_is_an_error_and_its_ids_are_not_handed_out_again() {
        let dir = temp_dir("unreadable");
        let store = Store::new(dir.clone());
        let mut state = SavedState::default();
        let first = state.add_source("https://example.com/a", 10);
        store.save(&state).unwrap();
        store.write_source(&first, "ss://old").unwrap();
        fs::create_dir_all(dir.join("node-edits")).unwrap();
        fs::write(dir.join("node-edits/s4.json"), b"{}").unwrap();

        fs::write(dir.join("state.json"), b"{ not json").unwrap();
        assert!(store.load().is_err(), "a broken index is not a first start");

        let kept = store.set_aside_state(99).unwrap();
        assert_eq!(fs::read(&kept).unwrap(), b"{ not json");
        assert!(!dir.join("state.json").exists());
        assert_eq!(store.load().unwrap(), SavedState::default());

        // Starting empty, the next import skips every number a file still carries.
        assert_eq!(store.highest_source_number(), 4);
        let mut fresh = SavedState::default();
        fresh.reserve_source_numbers(store.highest_source_number());
        let id = fresh.add_source("https://example.com/b", 20);
        assert_eq!(id, "s5");
        assert_eq!(store.read_source(&first).unwrap(), "ss://old");
        // A second unreadable file the same second gets a name of its own.
        fs::write(dir.join("state.json"), b"[]").unwrap();
        let again = store.set_aside_state(99).unwrap();
        assert_ne!(again, kept);
        let _ = fs::remove_dir_all(dir);
    }
}
