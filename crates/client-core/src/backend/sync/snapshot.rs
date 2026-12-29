//! The local configuration as records. Only what is listed here ever enters a record.
//!
//! A part that cannot be read marks its kinds as not loaded, so that it is never taken for deleted. Payloads leave
//! out default values.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use client_sync::{
    assign_order, kind, record_id, Base, LocalRecord, LocalSet, Managed, ORDER_FIELD,
};
use desktop_dns::custom::DnsText;
use serde_json::{json, Map, Value};

use super::super::state::SavedSource;
use super::super::{Backend, DnsPreset, PASTED_LOCATION};
use super::rules::RulesText;

pub(super) const DNS_PRESET: &str = "dns-preset";
/// The custom servers, per-domain servers and hosts as one setting, since they name each other. Fake-IP stays
/// this device's own.
pub(super) const DNS_CUSTOM: &str = "dns-custom";
pub(super) const BLOCK_QUIC: &str = "block-quic";
pub(super) const AUTO_UPDATE: &str = "auto-update-subscriptions";
pub(super) const AUTO_SELECT: &str = "auto-select-fastest";
const SETTINGS: [&str; 5] = [DNS_PRESET, DNS_CUSTOM, BLOCK_QUIC, AUTO_UPDATE, AUTO_SELECT];

pub(super) const DNS_FILE: &str = "dns-settings.json";

/// The payload fields this version reads and writes, by record kind.
pub(super) fn fields(wanted: &str) -> &'static [&'static str] {
    match wanted {
        kind::SOURCE => &["url", "name", "intervalHours"],
        kind::PASTED_SOURCE => &["content", "name"],
        kind::NODE_EDIT => &["source", "node", "name", "server", "port", "removed"],
        kind::RULE => &["line", ORDER_FIELD],
        kind::SETTING => &["name", "value"],
        _ => &[],
    }
}

pub(super) fn managed() -> Managed {
    let kinds = [
        kind::SOURCE,
        kind::PASTED_SOURCE,
        kind::NODE_EDIT,
        kind::RULE,
        kind::SETTING,
    ];
    let settings = SETTINGS
        .iter()
        .map(|name| record_id(kind::SETTING, &[name]));
    kinds
        .iter()
        .fold(Managed::new(), |managed, kind| {
            managed.kind(kind, fields(kind))
        })
        .limit_to(kind::SETTING, settings)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Item {
    pub(super) kind: &'static str,
    key: Vec<String>,
    pub(super) payload: Value,
}

impl Item {
    fn new(kind: &'static str, key: &[&str], payload: Value) -> Self {
        Item {
            kind,
            key: key.iter().map(|part| (*part).to_string()).collect(),
            payload,
        }
    }

    fn natural_key(&self) -> Vec<&str> {
        self.key.iter().map(String::as_str).collect()
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Snapshot {
    /// By record identifier.
    pub(super) items: BTreeMap<String, Item>,
    pub(super) not_loaded: BTreeSet<&'static str>,
}

impl Snapshot {
    /// The first item of an identifier stays.
    fn add(&mut self, item: Item) {
        let id = record_id(item.kind, &item.natural_key());
        self.items.entry(id).or_insert(item);
    }

    pub(super) fn into_local_set(self) -> LocalSet {
        let records = self
            .items
            .values()
            .map(|item| LocalRecord::new(item.kind, &item.natural_key(), item.payload.clone()));
        let set = LocalSet::new(records.collect());
        self.not_loaded.into_iter().fold(set, LocalSet::not_loaded)
    }
}

/// The content of a file: `None` when there is no file, an error when it is there and cannot be read.
pub(super) fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// An object of the fields that have a value.
fn object(fields: impl IntoIterator<Item = (&'static str, Option<Value>)>) -> Value {
    let fields = fields
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_string(), value?)));
    Value::Object(fields.collect::<Map<String, Value>>())
}

impl Backend {
    /// The record of source `source`, if its kind is synced: links and pasted links are; a source read from a
    /// file is this device's own. `Err` names the kind whose content cannot be read.
    pub(super) fn synced_source(&self, source: &SavedSource) -> Result<Option<Item>, &'static str> {
        let name = source.name.clone().map(Value::from);
        if source.location == PASTED_LOCATION {
            let content = self
                .store
                .read_source(&source.id)
                .map_err(|_| kind::PASTED_SOURCE)?;
            let payload = object([("content", Some(json!(content))), ("name", name)]);
            return Ok(Some(Item::new(kind::PASTED_SOURCE, &[&content], payload)));
        }
        if !source.refreshable() {
            return Ok(None);
        }
        let payload = object([
            ("url", Some(json!(source.location))),
            ("name", name),
            (
                "intervalHours",
                source.update_interval_hours.map(Value::from),
            ),
        ]);
        Ok(Some(Item::new(kind::SOURCE, &[&source.location], payload)))
    }

    /// The configuration as it is now. `base` gives the positions the rules held, so that only moved rules get new
    /// ones.
    pub(super) fn sync_snapshot(&self, base: Option<&Base>) -> Snapshot {
        let mut snapshot = Snapshot::default();
        self.snapshot_sources(&mut snapshot);
        self.snapshot_rules(base, &mut snapshot);
        self.snapshot_settings(&mut snapshot);
        snapshot
    }

    fn snapshot_sources(&self, snapshot: &mut Snapshot) {
        let mut seen = BTreeSet::new();
        for source in &self.state.sources {
            let item = match self.synced_source(source) {
                Ok(Some(item)) => item,
                Ok(None) => continue,
                Err(unreadable) => {
                    // Which subscription its node edits belong to is unknown too.
                    snapshot.not_loaded.extend([unreadable, kind::NODE_EDIT]);
                    continue;
                }
            };
            let id = record_id(item.kind, &item.natural_key());
            if seen.insert(id.clone()) {
                self.snapshot_edits(&id, &source.id, snapshot);
                snapshot.add(item);
            }
        }
    }

    fn snapshot_edits(&self, source: &str, local_id: &str, snapshot: &mut Snapshot) {
        let Ok(edits) = self.saved_node_edits(local_id) else {
            snapshot.not_loaded.insert(kind::NODE_EDIT);
            return;
        };
        // Parked edits read as before the update that superseded them, so that it is not a change to sync.
        for (node, change) in edits.changed.iter().chain(&edits.superseded_changed) {
            let name = (!change.name.is_empty()).then(|| json!(change.name));
            let payload = object([
                ("source", Some(json!(source))),
                ("node", Some(json!(node))),
                ("name", name),
                ("server", Some(json!(change.server))),
                ("port", Some(json!(change.port))),
            ]);
            snapshot.add(Item::new(kind::NODE_EDIT, &[source, node], payload));
        }
        for node in edits.removed.iter().chain(&edits.superseded_removed) {
            let payload = json!({ "source": source, "node": node, "removed": true });
            snapshot.add(Item::new(kind::NODE_EDIT, &[source, node], payload));
        }
    }

    /// The user's rules; `None` when the file is damaged.
    pub(super) fn saved_rules(&self) -> Option<RulesText> {
        let text = read_optional(&self.my_rules_path()).ok()?;
        RulesText::parse(&text.unwrap_or_default())
    }

    fn snapshot_rules(&self, base: Option<&Base>, snapshot: &mut Snapshot) {
        let Some(rules) = self.saved_rules() else {
            snapshot.not_loaded.insert(kind::RULE);
            return;
        };
        let ids: Vec<String> = rules.lines.iter().map(|line| line.id()).collect();
        let held: Vec<(&str, Option<u64>)> = ids
            .iter()
            .map(|id| (id.as_str(), super::rules::held_position(base, id)))
            .collect();
        for (line, position) in rules.lines.iter().zip(assign_order(&held)) {
            let payload = json!({ "line": line.text, ORDER_FIELD: position });
            snapshot.add(Item::new(kind::RULE, &[&line.key], payload));
        }
    }

    /// The saved custom DNS text; an error when the file is damaged.
    pub(super) fn saved_dns_text(&self) -> io::Result<DnsText> {
        match read_optional(&self.store.dir().join(DNS_FILE))? {
            Some(text) => serde_json::from_str(&text).map_err(io::Error::other),
            None => Ok(DnsText::default()),
        }
    }

    fn snapshot_settings(&self, snapshot: &mut Snapshot) {
        let Ok(dns) = self.saved_dns_text() else {
            snapshot.not_loaded.insert(kind::SETTING);
            return;
        };
        let preset = self.state.dns_preset;
        let custom = !(dns.servers.is_empty() && dns.rules.is_empty() && dns.hosts.is_empty());
        let preferences = &self.state.preferences;
        let values = [
            (
                DNS_PRESET,
                (preset != DnsPreset::System).then(|| json!(preset.as_str())),
            ),
            (
                DNS_CUSTOM,
                custom.then(
                    || json!({ "servers": dns.servers, "rules": dns.rules, "hosts": dns.hosts }),
                ),
            ),
            (
                BLOCK_QUIC,
                self.state.block_quic.then_some(Value::Bool(true)),
            ),
            (
                AUTO_UPDATE,
                (!preferences.auto_update_subscriptions).then_some(Value::Bool(false)),
            ),
            (
                AUTO_SELECT,
                preferences.auto_select_fastest.then_some(Value::Bool(true)),
            ),
        ];
        for (name, value) in values {
            let payload = object([("name", Some(json!(name))), ("value", value)]);
            snapshot.add(Item::new(kind::SETTING, &[name], payload));
        }
    }
}
