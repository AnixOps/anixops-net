//! The configuration as records: what each kind holds, and what a device takes from one. Only what is listed here
//! ever enters a record. Payloads leave out default values.

use std::collections::{BTreeMap, BTreeSet};

use client_sync::{
    kind, record_id, LocalRecord, LocalSet, Managed, Record, ORDER_FIELD, PARKED_FIELD,
};
use desktop_dns::custom::DnsText;
use desktop_dns::DnsPreset;
use serde_json::{json, Map, Value};

use crate::rules::ENABLED_FIELD;

pub const DNS_PRESET: &str = "dns-preset";
/// The custom servers, per-domain servers and hosts as one setting, since they name each other. Fake-IP stays
/// this device's own.
pub const DNS_CUSTOM: &str = "dns-custom";
pub const BLOCK_QUIC: &str = "block-quic";
pub const AUTO_UPDATE: &str = "auto-update-subscriptions";
pub const AUTO_SELECT: &str = "auto-select-fastest";
/// In a pasted-link record: the identifiers of the records whose links these took the place of, newest first.
pub const REPLACES_FIELD: &str = "replaces";
/// How many of them are kept, so that a device that missed some rounds still finds the one it has.
pub const REPLACES_LIMIT: usize = 8;
const SETTINGS: [&str; 5] = [DNS_PRESET, DNS_CUSTOM, BLOCK_QUIC, AUTO_UPDATE, AUTO_SELECT];

/// The payload fields this version reads and writes, by record kind.
pub fn fields(wanted: &str) -> &'static [&'static str] {
    match wanted {
        kind::SOURCE => &["url", "name", "intervalHours"],
        kind::PASTED_SOURCE => &["content", "name", REPLACES_FIELD],
        kind::NODE_EDIT => &[
            "source",
            "node",
            "name",
            "server",
            "port",
            "removed",
            PARKED_FIELD,
        ],
        kind::RULE => &["line", ORDER_FIELD, ENABLED_FIELD],
        kind::SETTING => &["name", "value"],
        // The address alone: content, the switch and approvals are each device's own.
        kind::PLUGIN => &["url"],
        _ => &[],
    }
}

pub fn managed() -> Managed {
    let kinds = [
        kind::SOURCE,
        kind::PASTED_SOURCE,
        kind::NODE_EDIT,
        kind::RULE,
        kind::SETTING,
        kind::PLUGIN,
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
        // A rule record without the field is on, whatever a joining device has.
        .defaulted(kind::RULE, ENABLED_FIELD, Value::Bool(true))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: &'static str,
    key: Vec<String>,
    pub payload: Value,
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

    /// The identifier of the record this item is.
    pub fn id(&self) -> String {
        record_id(self.kind, &self.natural_key())
    }

    pub fn pasted_source(content: &str, name: Option<&str>, replaces: &[String]) -> Self {
        let payload = object([
            ("content", Some(json!(content))),
            ("name", name.map(Value::from)),
            (
                REPLACES_FIELD,
                (!replaces.is_empty()).then(|| json!(replaces)),
            ),
        ]);
        Item::new(kind::PASTED_SOURCE, &[content], payload)
    }

    pub fn source(url: &str, name: Option<&str>, interval_hours: Option<u32>) -> Self {
        let payload = object([
            ("url", Some(json!(url))),
            ("name", name.map(Value::from)),
            ("intervalHours", interval_hours.map(Value::from)),
        ]);
        Item::new(kind::SOURCE, &[url], payload)
    }

    /// A plugin imported from `url`.
    pub fn plugin(url: &str) -> Self {
        Item::new(kind::PLUGIN, &[url], json!({ "url": url }))
    }

    /// A changed node of the subscription whose record is `source`. An empty name is the default.
    pub fn node_edit(source: &str, node: &str, name: &str, server: &str, port: u16) -> Self {
        let name = (!name.is_empty()).then(|| json!(name));
        let payload = object([
            ("source", Some(json!(source))),
            ("node", Some(json!(node))),
            ("name", name),
            ("server", Some(json!(server))),
            ("port", Some(json!(port))),
        ]);
        Item::new(kind::NODE_EDIT, &[source, node], payload)
    }

    pub fn node_removal(source: &str, node: &str) -> Self {
        let payload = json!({ "source": source, "node": node, "removed": true });
        Item::new(kind::NODE_EDIT, &[source, node], payload)
    }

    /// Marks a node edit that is kept but not applied, when `parked`.
    pub fn parked(mut self, parked: bool) -> Self {
        if let (true, Value::Object(payload)) = (parked, &mut self.payload) {
            payload.insert(PARKED_FIELD.to_string(), Value::Bool(true));
        }
        self
    }

    pub(crate) fn rule(key: &str, line: &str, position: u64, disabled: bool) -> Self {
        let payload = object([
            ("line", Some(json!(line))),
            (ORDER_FIELD, Some(json!(position))),
            (ENABLED_FIELD, disabled.then_some(Value::Bool(false))),
        ]);
        Item::new(kind::RULE, &[key], payload)
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Snapshot {
    /// By record identifier.
    pub items: BTreeMap<String, Item>,
    pub not_loaded: BTreeSet<&'static str>,
}

impl Snapshot {
    /// The first item of an identifier stays.
    pub fn add(&mut self, item: Item) {
        let id = item.id();
        self.items.entry(id).or_insert(item);
    }

    pub fn into_local_set(self) -> LocalSet {
        let records = self
            .items
            .values()
            .map(|item| LocalRecord::new(item.kind, &item.natural_key(), item.payload.clone()));
        let set = LocalSet::new(records.collect());
        self.not_loaded.into_iter().fold(set, LocalSet::not_loaded)
    }

    /// The identifiers of the `records` this snapshot holds: what was applied is told by reading the
    /// configuration back.
    pub fn reflected(&self, records: &[&Record]) -> BTreeSet<String> {
        let holds = |record: &&&Record| {
            if self.not_loaded.contains(record.kind.as_str()) {
                return false;
            }
            match self.items.get(&record.id) {
                None => record.deleted,
                Some(item) => {
                    !record.deleted
                        && fields(item.kind)
                            .iter()
                            .filter(|field| **field != ORDER_FIELD)
                            .all(|field| {
                                let synced = record.payload.get(field).filter(|value| {
                                    *field != ENABLED_FIELD || **value != Value::Bool(true)
                                });
                                item.payload.get(field) == synced
                            })
                }
            }
        };
        records.iter().filter(holds).map(|r| r.id.clone()).collect()
    }
}

/// The name and update interval of a source record, only when this device would keep them as they are: an altered
/// value would be written back to every device as the user's change.
pub fn kept_fields(record: &Record) -> Option<(Option<String>, Option<u32>)> {
    let name = match record.payload.get("name") {
        None => None,
        Some(value) => {
            let value = value.as_str()?;
            let cleaned = subscription_meta::clean_name(value)?;
            if cleaned != value {
                return None;
            }
            Some(cleaned)
        }
    };
    let hours = match record.payload.get("intervalHours") {
        None => None,
        Some(value) => {
            let hours = u32::try_from(value.as_u64()?).ok()?;
            if hours > subscription_meta::MAX_UPDATE_INTERVAL_HOURS {
                return None;
            }
            Some(hours)
        }
    };
    Some((name, hours))
}

pub fn text<'a>(record: &'a Record, field: &str) -> Option<&'a str> {
    record.payload.get(field).and_then(Value::as_str)
}

/// The records a pasted-link record says its links took the place of.
pub fn replaced(record: &Record) -> impl Iterator<Item = &str> {
    let list = record.payload.get(REPLACES_FIELD).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_str)
}

/// The payload field holding the natural key of a source record of `wanted` kind.
pub fn key_field(wanted: &str) -> &'static str {
    if wanted == kind::SOURCE {
        "url"
    } else {
        "content"
    }
}

/// The natural key a live source record names, only when it is the record's.
pub fn source_key(record: &Record) -> Option<&str> {
    text(record, key_field(&record.kind)).filter(|key| record_id(&record.kind, &[key]) == record.id)
}

/// The address a live plugin record names, only when it is the record's.
pub fn plugin_address(record: &Record) -> Option<&str> {
    text(record, "url").filter(|url| record_id(kind::PLUGIN, &[url]) == record.id)
}

/// The synced settings as a device holds them.
pub struct Settings<'a> {
    pub preset: DnsPreset,
    pub dns: &'a DnsText,
    pub block_quic: bool,
    pub auto_update: bool,
    pub auto_select: bool,
}

/// One item per setting; a default value is left out of its payload.
pub fn setting_items(settings: &Settings<'_>) -> Vec<Item> {
    let dns = settings.dns;
    let preset = settings.preset;
    let custom = !(dns.servers.is_empty() && dns.rules.is_empty() && dns.hosts.is_empty());
    let values = [
        (
            DNS_PRESET,
            (preset != DnsPreset::System).then(|| json!(preset.as_str())),
        ),
        (
            DNS_CUSTOM,
            custom
                .then(|| json!({ "servers": dns.servers, "rules": dns.rules, "hosts": dns.hosts })),
        ),
        (BLOCK_QUIC, settings.block_quic.then_some(Value::Bool(true))),
        (
            AUTO_UPDATE,
            (!settings.auto_update).then_some(Value::Bool(false)),
        ),
        (
            AUTO_SELECT,
            settings.auto_select.then_some(Value::Bool(true)),
        ),
    ];
    values
        .into_iter()
        .map(|(name, value)| {
            let payload = object([("name", Some(json!(name))), ("value", value)]);
            Item::new(kind::SETTING, &[name], payload)
        })
        .collect()
}

/// An object of the fields that have a value.
fn object(fields: impl IntoIterator<Item = (&'static str, Option<Value>)>) -> Value {
    let fields = fields
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_string(), value?)));
    Value::Object(fields.collect::<Map<String, Value>>())
}
