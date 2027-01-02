//! Test environments: named sets of destination rewrites ([`crate::redirects`]), at most one of them active. The
//! engine gets the active environment's enabled lines first, then the user's own redirects.
//!
//! They are kept in a file of their own ([`use_file`]), so that earlier versions and the handling of the redirects
//! file never drop them.

use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::redirects::{self, Draft, Entry, Network, Redirects, View, MAX_ENTRIES};

/// Longest environment name, in characters.
const MAX_NAME_CHARS: usize = 64;

/// One named set of rewrites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    pub name: String,
    /// Matching connections leave directly, past the node and the rules (the engine's `,direct` suffix).
    #[serde(default = "direct_by_default")]
    pub direct: bool,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

fn direct_by_default() -> bool {
    true
}

impl Environment {
    /// The lines the engine gets while this environment is active.
    fn lines(&self) -> impl Iterator<Item = String> + '_ {
        let suffix = if self.direct { ",direct" } else { "" };
        self.entries
            .iter()
            .filter(|entry| entry.enabled)
            .map(move |entry| format!("{}{suffix}", entry.line()))
    }

    fn redirects(&self) -> Redirects {
        Redirects {
            entries: self.entries.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environments {
    #[serde(default)]
    pub environments: Vec<Environment>,
    /// The id of the environment in use.
    #[serde(default)]
    pub active: Option<String>,
}

/// An environment as the window lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EnvironmentView {
    pub id: String,
    pub name: String,
    pub direct: bool,
    pub entries: Vec<EntryView>,
}

/// An entry as the window lists it, with what a connection test of it would use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryView {
    #[serde(flatten)]
    pub view: View,
    /// The entry takes UDP only, which cannot be tested.
    pub udp: bool,
    /// The TCP destination to test; `None` for UDP only, or when no host and port can be told.
    pub probe: Option<ProbeTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeTarget {
    pub host: String,
    pub port: u16,
}

/// The target's host and port; what it leaves open is taken from the matched address and single port.
fn entry_view(view: View) -> EntryView {
    let udp = view.draft.as_ref().map_or_else(
        || view.entry.matching.contains("PROTOCOL,UDP"),
        |draft| draft.network == Network::Udp,
    );
    let (host, port) = split_port(&view.entry.target);
    let draft = view.draft.as_ref();
    let host = Some(host)
        .filter(|host| !host.is_empty())
        .or_else(|| {
            draft
                .map(|draft| draft.source.as_str())
                .filter(|source| !source.is_empty() && !source.contains([',', '/']))
        })
        .map(str::to_string);
    let port = port.or_else(|| draft.and_then(|draft| draft.ports.parse().ok()));
    let probe = match (host, port) {
        (Some(host), Some(port)) if !udp && port > 0 => Some(ProbeTarget { host, port }),
        _ => None,
    };
    EntryView { view, udp, probe }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Listing {
    pub environments: Vec<EnvironmentView>,
    pub active: Option<String>,
}

/// What the line of one entry did since the engine started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryStatus {
    pub id: String,
    pub hits: u64,
    pub failures: u64,
    pub last_error: Option<String>,
    pub last_at_ms: Option<u64>,
}

impl Environments {
    pub fn active_environment(&self) -> Option<&Environment> {
        let active = self.active.as_deref()?;
        self.environments.iter().find(|one| one.id == active)
    }

    /// The engine's `redirects`: the active environment's enabled lines, then those of `standalone`.
    pub fn lines(&self, standalone: &Redirects) -> Vec<String> {
        let mut lines: Vec<String> = self
            .active_environment()
            .into_iter()
            .flat_map(Environment::lines)
            .collect();
        lines.extend(standalone.lines());
        lines
    }

    /// Refuses a state that would give the engine more than [`MAX_ENTRIES`] lines.
    pub fn room(&self, standalone: &Redirects) -> Result<(), String> {
        if self.lines(standalone).len() > MAX_ENTRIES {
            return Err(format!(
                "at most {MAX_ENTRIES} redirects can be on at once, counting the active environment"
            ));
        }
        Ok(())
    }

    /// With a new, empty environment; also its id.
    pub fn creating(&self, name: &str, direct: bool) -> Result<(Self, String), String> {
        let name = checked_name(name)?;
        let id = redirects::new_id();
        let mut copy = self.clone();
        copy.environments.push(Environment {
            id: id.clone(),
            name,
            direct,
            entries: Vec::new(),
        });
        Ok((copy, id))
    }

    pub fn renaming(&self, id: &str, name: &str) -> Result<Self, String> {
        let name = checked_name(name)?;
        self.changing(id, |environment| {
            environment.name = name;
            Ok(())
        })
    }

    /// Without the environment `id`; deleting the active one leaves none active.
    pub fn deleting(&self, id: &str) -> Result<Self, String> {
        self.find(id)?;
        let mut copy = self.clone();
        copy.environments.retain(|one| one.id != id);
        if copy.active.as_deref() == Some(id) {
            copy.active = None;
        }
        Ok(copy)
    }

    pub fn setting_direct(&self, id: &str, direct: bool) -> Result<Self, String> {
        self.changing(id, |environment| {
            environment.direct = direct;
            Ok(())
        })
    }

    /// Adds an entry from `draft`, or replaces the entry with id `replacing`, as [`Redirects::adding`] does.
    pub fn adding(&self, id: &str, draft: &Draft, replacing: Option<&str>) -> Result<Self, String> {
        self.changing(id, |environment| {
            environment.entries = environment.redirects().adding(draft, replacing)?.entries;
            Ok(())
        })
    }

    /// The entries of `id` as given by the window (switches, order, deletions), checked.
    pub fn saving(&self, id: &str, entries: Vec<Entry>) -> Result<Self, String> {
        self.changing(id, |environment| {
            environment.entries = Redirects { entries }.checked()?.entries;
            Ok(())
        })
    }

    /// With `draft` added to the environment `id`, or to a new one called `name` when `id` is `None`, and that
    /// environment in use; also its id. One value to save, so that a refusal leaves nothing half done.
    pub fn redirecting(
        &self,
        id: Option<&str>,
        name: &str,
        draft: &Draft,
    ) -> Result<(Self, String), String> {
        let (environments, id) = match id {
            Some(id) => (self.clone(), id.to_string()),
            None => self.creating(name, direct_by_default())?,
        };
        let next = environments
            .adding(&id, draft, None)?
            .activating(Some(&id))?;
        Ok((next, id))
    }

    /// With `id` in use, or none.
    pub fn activating(&self, id: Option<&str>) -> Result<Self, String> {
        if let Some(id) = id {
            self.find(id)?;
        }
        let mut copy = self.clone();
        copy.active = id.map(str::to_string);
        Ok(copy)
    }

    pub fn listing(&self) -> Listing {
        Listing {
            environments: self
                .environments
                .iter()
                .map(|one| EnvironmentView {
                    id: one.id.clone(),
                    name: one.name.clone(),
                    direct: one.direct,
                    entries: redirects::views(&one.redirects())
                        .into_iter()
                        .map(entry_view)
                        .collect(),
                })
                .collect(),
            active: self.active_environment().map(|one| one.id.clone()),
        }
    }

    /// The active environment's entries with what the engine counted, from its `redirects` answer. The user's
    /// lines (those without a `plugin`) come first and in the order given, so they are matched by position: the
    /// engine writes each line in its normal form, which may differ from the saved text. Empty when the engine
    /// does not run the saved lines.
    pub fn status(&self, standalone: &Redirects, answer: &Value) -> Vec<EntryStatus> {
        let Some(environment) = self.active_environment() else {
            return Vec::new();
        };
        let rows: Vec<&Value> = answer["redirects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["plugin"].is_null())
            .collect();
        if rows.len() != self.lines(standalone).len() {
            return Vec::new();
        }
        let entries = environment.entries.iter().filter(|entry| entry.enabled);
        entries
            .zip(rows)
            .map(|(entry, row)| EntryStatus {
                id: entry.id.clone(),
                hits: row["hits"].as_u64().unwrap_or(0),
                failures: row["failures"].as_u64().unwrap_or(0),
                last_error: row["last_error"].as_str().map(str::to_string),
                last_at_ms: row["last_at_ms"].as_u64(),
            })
            .collect()
    }

    fn find(&self, id: &str) -> Result<&Environment, String> {
        self.environments
            .iter()
            .find(|one| one.id == id)
            .ok_or_else(|| "this environment no longer exists".to_string())
    }

    fn changing(
        &self,
        id: &str,
        change: impl FnOnce(&mut Environment) -> Result<(), String>,
    ) -> Result<Self, String> {
        self.find(id)?;
        let mut copy = self.clone();
        if let Some(environment) = copy.environments.iter_mut().find(|one| one.id == id) {
            change(environment)?;
        }
        Ok(copy)
    }
}

fn checked_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "give the environment a name of at most {MAX_NAME_CHARS} characters"
        ));
    }
    Ok(name.to_string())
}

/// The editor's fields for a connection to `host` (a domain or an address, which may carry `:port`), with the
/// target left to fill in. `port`, when given, wins over one in `host`.
pub fn draft_from_connection(
    host: &str,
    port: Option<u16>,
    network: &str,
) -> Result<Draft, String> {
    let (address, written) = split_port(host.trim());
    // A comma or a slash would be read as a typed rule or a network.
    if address.is_empty() || address.contains([',', '/']) {
        return Err(format!("\"{host}\" is not an address or a domain"));
    }
    let source = match address.parse::<IpAddr>() {
        Ok(ip) => ip.to_string(),
        Err(_) => address.trim_end_matches('.').to_ascii_lowercase(),
    };
    let ports = port
        .or(written)
        .filter(|port| *port > 0)
        .map_or_else(String::new, |port| port.to_string());
    let network = match network.to_ascii_lowercase().as_str() {
        "tcp" => Network::Tcp,
        "udp" => Network::Udp,
        _ => Network::Any,
    };
    redirects::matching(&source, &ports, network)?;
    Ok(Draft {
        source,
        ports,
        network,
        target: String::new(),
    })
}

/// `host`, `host:port`, `[v6]`, `[v6]:port` or a bare IPv6 address, taken apart.
fn split_port(text: &str) -> (&str, Option<u16>) {
    if let Some((address, after)) = text.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        let port = after.strip_prefix(':').and_then(|port| port.parse().ok());
        return (address, port);
    }
    match text.split_once(':') {
        Some((address, port)) if !port.contains(':') => (address, port.parse().ok()),
        _ => (text, None),
    }
}

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Where the app keeps the environments; set once at start. Until then there are none.
pub fn use_file(path: PathBuf) {
    let _ = FILE.set(path);
}

/// The saved environments; none when nothing was saved or the file cannot be read. A change starts from [`saved`],
/// so that a file that cannot be read is never taken for an empty one and overwritten.
pub fn current() -> Environments {
    saved().unwrap_or_default()
}

/// The saved environments; none when nothing was saved, an error when the file cannot be read or understood.
pub fn saved() -> Result<Environments, String> {
    FILE.get().map_or_else(
        || Ok(Environments::default()),
        |path| redirects::read_saved(path),
    )
}

/// Saves `environments` once `check` succeeds, as [`redirects::replace`] does for the redirects.
pub fn replace<T>(
    environments: &Environments,
    check: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let path = FILE.get().ok_or("the environments have no file yet")?;
    environments.room(&redirects::current())?;
    redirects::replace_checked(path, environments, check)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn draft(source: &str, target: &str) -> Draft {
        Draft {
            source: source.to_string(),
            target: target.to_string(),
            ..Draft::default()
        }
    }

    fn one(direct: bool) -> (Environments, String) {
        let (environments, id) = Environments::default().creating(" 联调 ", direct).unwrap();
        let environments = environments
            .adding(&id, &draft("203.0.113.10", "10.0.0.5"), None)
            .unwrap()
            .adding(&id, &draft("login.example.com", "10.0.0.6"), None)
            .unwrap();
        (environments, id)
    }

    fn standalone() -> Redirects {
        Redirects::default()
            .adding(&draft("1.2.3.4", "5.6.7.8"), None)
            .unwrap()
    }

    #[test]
    fn a_listed_entry_says_what_a_test_would_use() {
        let (environments, id) = Environments::default().creating("a", true).unwrap();
        let udp = Draft {
            network: Network::Udp,
            ..draft("203.0.113.10", "10.0.0.5:7001")
        };
        let ports = Draft {
            ports: "443".to_string(),
            ..draft("login.example.com", "10.0.0.6")
        };
        let environments = environments
            .adding(&id, &draft("203.0.113.11", ":7001"), None)
            .unwrap()
            .adding(&id, &udp, None)
            .unwrap()
            .adding(&id, &ports, None)
            .unwrap()
            .adding(&id, &draft("203.0.113.12", "10.0.0.7"), None)
            .unwrap();
        let entries = environments.listing().environments.remove(0).entries;
        let probes: Vec<_> = entries
            .iter()
            .map(|entry| {
                entry
                    .probe
                    .as_ref()
                    .map(|probe| (probe.host.as_str(), probe.port))
            })
            .collect();
        assert_eq!(
            probes,
            vec![
                Some(("203.0.113.11", 7001)),
                None,
                Some(("10.0.0.6", 443)),
                None
            ]
        );
        assert!(entries[1].udp);
    }

    #[test]
    fn the_active_environment_comes_first_with_its_suffix() {
        let (environments, id) = one(true);
        assert_eq!(environments.environments[0].name, "联调");
        assert_eq!(
            environments.lines(&standalone()),
            vec!["IP-CIDR,1.2.3.4/32,5.6.7.8"]
        );
        let active = environments.activating(Some(&id)).unwrap();
        assert_eq!(
            active.lines(&standalone()),
            vec![
                "IP-CIDR,203.0.113.10/32,10.0.0.5,direct",
                "DOMAIN-SUFFIX,login.example.com,10.0.0.6,direct",
                "IP-CIDR,1.2.3.4/32,5.6.7.8",
            ]
        );
        let ruled = active.setting_direct(&id, false).unwrap();
        assert_eq!(
            ruled.lines(&Redirects::default())[0],
            "IP-CIDR,203.0.113.10/32,10.0.0.5"
        );
        assert_eq!(active.deleting(&id).unwrap(), Environments::default());
        assert!(environments.activating(Some("missing")).is_err());
        assert!(environments.renaming(&id, "  ").is_err());
    }

    #[test]
    fn the_cap_counts_both_lists() {
        let (environments, id) = one(false);
        let full = Redirects {
            entries: vec![standalone().entries[0].clone(); MAX_ENTRIES - 1],
        };
        assert!(environments.room(&full).is_ok());
        let active = environments.activating(Some(&id)).unwrap();
        assert!(active.room(&full).is_err());
        assert!(active.room(&standalone()).is_ok());
    }

    #[test]
    fn status_follows_positions_and_skips_plugin_lines() {
        let (environments, id) = one(true);
        let mut active = environments.activating(Some(&id)).unwrap();
        let answer = json!({ "redirects": [
            { "line": "a", "hits": 3, "failures": 1, "last_error": "timeout", "last_at_ms": 7 },
            { "line": "b", "hits": 0, "failures": 0, "last_error": null, "last_at_ms": null },
            { "line": "c", "hits": 9, "failures": 0 },
            { "line": "d", "plugin": "p", "hits": 1, "failures": 0 },
        ]});
        let status = active.status(&standalone(), &answer);
        assert_eq!(status.len(), 2);
        assert_eq!(status[0].id, active.environments[0].entries[0].id);
        assert_eq!((status[0].hits, status[0].failures), (3, 1));
        assert_eq!(status[0].last_error.as_deref(), Some("timeout"));
        assert_eq!(status[1].last_at_ms, None);
        // An engine running other lines says nothing about these.
        active.environments[0].entries[0].enabled = false;
        assert!(active.status(&standalone(), &answer).is_empty());
    }

    #[test]
    fn a_draft_is_made_from_a_connection() {
        let made = draft_from_connection("Game.Example.com:7000", None, "udp").unwrap();
        assert_eq!(
            (made.source.as_str(), made.ports.as_str(), made.network),
            ("game.example.com", "7000", Network::Udp)
        );
        assert_eq!(made.target, "");
        let made = draft_from_connection("[2001:db8::1]:443", Some(8443), "tcp").unwrap();
        assert_eq!(
            (made.source.as_str(), made.ports.as_str()),
            ("2001:db8::1", "8443")
        );
        assert_eq!(
            draft_from_connection("2001:db8::1", None, "")
                .unwrap()
                .ports,
            ""
        );
        for host in ["", "DOMAIN,a.com", "10.0.0.0/8", "bad host"] {
            assert!(draft_from_connection(host, None, "tcp").is_err(), "{host}");
        }
    }

    #[test]
    fn a_connection_is_redirected_in_one_value() {
        let (environments, id) = one(true);
        let to = draft("198.51.100.1", "10.0.0.9");
        let (next, made) = environments.redirecting(None, "联调二", &to).unwrap();
        assert_eq!(next.active.as_deref(), Some(made.as_str()));
        assert_eq!(next.active_environment().unwrap().entries.len(), 1);
        let (next, same) = environments.redirecting(Some(&id), "", &to).unwrap();
        assert_eq!(same, id);
        assert_eq!(next.environments.len(), 1);
        assert_eq!(next.active_environment().unwrap().entries.len(), 3);
        let bad = draft("198.51.100.1", "bad target");
        assert!(environments.redirecting(None, "a", &bad).is_err());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("environments-bad-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("redirect-environments.json");
        assert_eq!(
            redirects::read_saved::<Environments>(&path).unwrap(),
            Environments::default()
        );
        fs::write(&path, b"{ not json").unwrap();
        assert!(redirects::read_saved::<Environments>(&path).is_err());
        let (next, _) = one(true);
        assert!(redirects::replace_checked(&path, &next, || Ok(())).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{ not json");
        // A folder in the file's place is a read error too.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(redirects::replace_checked(&path, &next, || Ok(())).is_err());
        assert!(path.is_dir());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_the_file_only_when_the_check_passes() {
        let dir = std::env::temp_dir().join(format!("environments-{}", std::process::id()));
        use_file(dir.join("redirect-environments.json"));
        let (first, _) = one(true);
        replace(&first, || Ok(())).unwrap();
        assert_eq!(current(), first);
        assert!(replace(&Environments::default(), || Err::<(), _>("no".to_string())).is_err());
        assert_eq!(current(), first);
        let _ = fs::remove_dir_all(dir);
    }
}
