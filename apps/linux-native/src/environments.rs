//! The test environments without GTK: named sets of redirects, at most one in use. This reads what the core says
//! about them and builds the arguments of its commands; what they do is the core's.

use serde_json::{json, Value};

use crate::extensions::{self as ext, Redirect};
use crate::Language;

pub const LIST: &str = "redirect_environments";
pub const CREATE: &str = "create_redirect_environment";
pub const RENAME: &str = "rename_redirect_environment";
pub const DELETE: &str = "delete_redirect_environment";
pub const SET_DIRECT: &str = "set_redirect_environment_direct";
pub const ADD_ENTRY: &str = "add_redirect_environment_entry";
pub const SAVE_ENTRIES: &str = "save_redirect_environment_entries";
pub const ACTIVATE: &str = "activate_redirect_environment";
pub const DRAFT: &str = "redirect_draft_from_connection";
pub const STATUS: &str = "redirect_environment_status";
pub const PROBE: &str = "probe_redirect_target";

/// How long a connection test waits for the target.
const PROBE_TIMEOUT_MS: u64 = 5_000;

/// One entry of an environment, with what a connection test of it would use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub redirect: Redirect,
    pub udp: bool,
    /// Host and port, `None` when the entry cannot be tested.
    pub probe: Option<(String, u16)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub direct: bool,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Environments {
    pub list: Vec<Environment>,
    /// The id of the environment in use.
    pub active: Option<String>,
}

impl Environments {
    pub fn active_environment(&self) -> Option<&Environment> {
        let active = self.active.as_deref()?;
        self.list.iter().find(|one| one.id == active)
    }

    /// The position of the environment in use in a choice whose first item is "none".
    pub fn selected(&self) -> u32 {
        self.list
            .iter()
            .position(|one| Some(&one.id) == self.active.as_ref())
            .map_or(0, |index| u32::try_from(index + 1).unwrap_or(0))
    }

    /// The id the item at `selected` of that choice stands for.
    pub fn id_at(&self, selected: u32) -> Option<&str> {
        let index = usize::try_from(selected).ok()?.checked_sub(1)?;
        self.list.get(index).map(|one| one.id.as_str())
    }
}

/// What one entry did since the engine started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryStatus {
    pub id: String,
    pub hits: u64,
    pub failures: u64,
    pub last_error: Option<String>,
    pub last_at_ms: Option<u64>,
}

/// `supported` is false without a running engine and with one that does not count or test.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub supported: bool,
    pub entries: Vec<EntryStatus>,
}

fn text(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub fn read(answer: &Value) -> Environments {
    Environments {
        list: list(answer, "environments")
            .iter()
            .map(read_environment)
            .collect(),
        active: answer
            .get("active")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn read_environment(value: &Value) -> Environment {
    let entries = list(value, "entries");
    let redirects = ext::read_redirects(&Value::Array(entries.to_vec()));
    Environment {
        id: text(value, "id"),
        name: text(value, "name"),
        direct: value.get("direct").and_then(Value::as_bool).unwrap_or(true),
        entries: redirects
            .into_iter()
            .zip(entries)
            .map(|(redirect, value)| Entry {
                redirect,
                udp: value.get("udp").and_then(Value::as_bool).unwrap_or(false),
                probe: value.get("probe").and_then(|probe| {
                    let port = u16::try_from(probe.get("port")?.as_u64()?).ok()?;
                    Some((probe.get("host")?.as_str()?.to_owned(), port))
                }),
            })
            .collect(),
    }
}

pub fn read_status(answer: &Value) -> Status {
    Status {
        supported: answer.get("supported").and_then(Value::as_bool) == Some(true),
        entries: list(answer, "entries")
            .iter()
            .map(|value| EntryStatus {
                id: text(value, "id"),
                hits: value.get("hits").and_then(Value::as_u64).unwrap_or(0),
                failures: value.get("failures").and_then(Value::as_u64).unwrap_or(0),
                last_error: value
                    .get("lastError")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                last_at_ms: value.get("lastAtMs").and_then(Value::as_u64),
            })
            .collect(),
    }
}

/// The hits of an entry and how its latest connection went.
pub fn status_sentence(language: Language, status: &EntryStatus) -> String {
    let counted = client_strings::format(
        language,
        "environment.stats",
        &[&status.hits.to_string(), &status.failures.to_string()],
    );
    let last = match (&status.last_at_ms, &status.last_error) {
        (None, _) => client_strings::text(language, "environment.no_traffic").to_owned(),
        (Some(_), None) => client_strings::text(language, "environment.last_ok").to_owned(),
        (Some(_), Some(error)) => {
            client_strings::format(language, "environment.last_failed", &[error])
        }
    };
    format!("{counted} · {last}")
}

/// What a test of a target answered, or `None` when the engine cannot test.
pub fn probe_sentence(language: Language, answer: &Value) -> Option<String> {
    if answer.get("supported").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    Some(if answer.get("ok").and_then(Value::as_bool) == Some(true) {
        let elapsed = answer.get("elapsedMs").and_then(Value::as_u64).unwrap_or(0);
        client_strings::format(language, "environment.probe_ok", &[&elapsed.to_string()])
    } else {
        client_strings::format(
            language,
            "environment.probe_failed",
            &[&text(answer, "error")],
        )
    })
}

// ---- arguments

pub fn create(name: &str) -> Value {
    json!({ "name": name, "direct": true })
}

pub fn rename(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name })
}

pub fn set_direct(id: &str, direct: bool) -> Value {
    json!({ "id": id, "direct": direct })
}

pub fn activate(id: Option<&str>) -> Value {
    json!({ "id": id })
}

/// The arguments of `add_redirect_environment_entry`: those of a redirect, for the environment `id`.
pub fn add_entry(
    id: &str,
    source: &str,
    ports: &str,
    network: &str,
    target: &str,
    replacing: Option<&str>,
) -> Value {
    let mut args = ext::add_redirect(source, ports, network, target, replacing);
    args["id"] = json!(id);
    args
}

pub fn save_entries(id: &str, entries: &[Entry]) -> Value {
    let redirects: Vec<Redirect> = entries.iter().map(|entry| entry.redirect.clone()).collect();
    let mut args = ext::save_redirects(&redirects);
    args["id"] = json!(id);
    args
}

pub fn draft(target: &str, network: &str) -> Value {
    json!({ "host": target, "network": network })
}

pub fn probe(host: &str, port: u16, direct: bool) -> Value {
    json!({ "host": host, "port": port, "direct": direct, "timeoutMs": PROBE_TIMEOUT_MS })
}

// ---- several commands in one

/// The core's matching fields of a connection, with the target still to be given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matching {
    pub source: String,
    pub ports: String,
    pub network: String,
}

pub fn read_matching(answer: &Value) -> Matching {
    Matching {
        source: text(answer, "source"),
        ports: text(answer, "ports"),
        network: text(answer, "network"),
    }
}

/// The environment a connection is sent to: a saved one, or a new one with this name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Saved(String),
    New(String),
}

/// The id a `create_redirect_environment` answer names.
pub fn created_id(answer: &Value) -> Result<String, String> {
    answer["params"]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "the new environment has no id".to_owned())
}

/// Creates an environment and puts it in use.
pub fn create_in_use(
    ask: impl Fn(&'static str, Value) -> Result<Value, String>,
    name: &str,
) -> Result<(), String> {
    let id = created_id(&ask(CREATE, create(name))?)?;
    ask(ACTIVATE, activate(Some(&id))).map(drop)
}

/// Adds `matching` with `target` to the chosen environment and puts that environment in use. A new environment
/// whose entry is refused is removed again.
pub fn redirect_connection(
    ask: impl Fn(&'static str, Value) -> Result<Value, String>,
    choice: &Choice,
    active: Option<&str>,
    matching: &Matching,
    target: &str,
) -> Result<(), String> {
    let id = match choice {
        Choice::Saved(id) => id.clone(),
        Choice::New(name) => created_id(&ask(CREATE, create(name))?)?,
    };
    let added = ask(
        ADD_ENTRY,
        add_entry(
            &id,
            &matching.source,
            &matching.ports,
            &matching.network,
            target,
            None,
        ),
    );
    if let Err(error) = added {
        if matches!(choice, Choice::New(_)) {
            // The refusal of the entry is what the person is told, whatever removing answers.
            let _ = ask(DELETE, ext::id(&id));
        }
        return Err(error);
    }
    if active != Some(id.as_str()) {
        ask(ACTIVATE, activate(Some(&id)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({
            "active": "e2",
            "environments": [
                { "id": "e1", "name": "dev", "direct": false, "entries": [] },
                { "id": "e2", "name": "test", "entries": [{
                    "id": "r1", "match": "IP-CIDR,203.0.113.10/32", "target": "10.0.0.5:7001", "enabled": true,
                    "draft": { "source": "203.0.113.10", "ports": "", "network": "any", "target": "10.0.0.5:7001" },
                    "udp": false, "probe": { "host": "10.0.0.5", "port": 7001 }
                }] }
            ]
        })
    }

    #[test]
    fn environments_are_read_with_the_one_in_use() {
        let read = read(&answer());
        assert_eq!(read.selected(), 2);
        assert_eq!(read.id_at(0), None);
        assert_eq!(read.id_at(1), Some("e1"));
        let active = read.active_environment().unwrap();
        assert!(active.direct);
        assert_eq!(active.entries[0].probe, Some(("10.0.0.5".to_owned(), 7001)));
        assert_eq!(
            save_entries("e2", &active.entries)["entries"][0]["target"],
            "10.0.0.5:7001"
        );
    }

    #[test]
    fn a_status_says_the_latest_result_and_a_test_without_support_says_nothing() {
        let status = read_status(&json!({
            "supported": true,
            "entries": [{ "id": "r1", "hits": 3, "failures": 1, "lastError": "timed out", "lastAtMs": 5 }]
        }));
        assert_eq!(
            status_sentence(Language::English, &status.entries[0]),
            "Hits: 3, failures: 1 · Last connection failed: timed out"
        );
        assert_eq!(
            probe_sentence(Language::English, &json!({ "supported": false })),
            None
        );
        assert_eq!(
            probe_sentence(
                Language::English,
                &json!({ "supported": true, "ok": true, "elapsedMs": 12 })
            )
            .as_deref(),
            Some("Connection test succeeded (12 ms)")
        );
    }

    #[test]
    fn a_refused_entry_removes_the_environment_made_for_it() {
        let asked = std::cell::RefCell::new(Vec::new());
        let ask = |command: &'static str, _: Value| {
            asked.borrow_mut().push(command);
            match command {
                CREATE => Ok(json!({ "params": { "id": "e9" } })),
                ADD_ENTRY => Err("refused".to_owned()),
                _ => Ok(Value::Null),
            }
        };
        let matching =
            read_matching(&json!({ "source": "a.example", "ports": "443", "network": "tcp" }));
        let choice = Choice::New("test".to_owned());
        assert!(redirect_connection(ask, &choice, None, &matching, "bad target").is_err());
        assert_eq!(*asked.borrow(), vec![CREATE, ADD_ENTRY, DELETE]);
    }
}
