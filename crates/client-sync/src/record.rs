//! The record envelope. Kinds are strings and payloads are JSON values, so records of kinds and fields this
//! version does not know are kept and written back unchanged.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::util::{hex, push_field};
use crate::Timestamp;

/// The record kinds this version writes.
pub mod kind {
    /// A subscription; natural key: its address.
    pub const SOURCE: &str = "source";
    /// Pasted node content; natural key: the content.
    pub const PASTED_SOURCE: &str = "pasted-source";
    /// A change to a subscription's node; natural key: subscription identifier, the node's original identifier.
    pub const NODE_EDIT: &str = "node-edit";
    /// A user's rule or rule subscription; natural key: the rule's content or the address.
    pub const RULE: &str = "rule";
    /// An imported plugin or script; natural key: the address, or the name of a local import.
    pub const PLUGIN: &str = "plugin";
    /// A setting that means the same on every platform; natural key: its name.
    pub const SETTING: &str = "setting";
}

/// The identifier of the record of `kind` with this natural key, the same on every device.
pub fn record_id(kind: &str, natural_key: &[&str]) -> String {
    let mut input = b"anixops-sync-record-v1".to_vec();
    push_field(&mut input, kind.as_bytes());
    input.extend_from_slice(&(natural_key.len() as u64).to_be_bytes());
    for part in natural_key {
        push_field(&mut input, part.as_bytes());
    }
    hex(&Sha256::digest(input))
}

/// One synced item, or the tombstone of a deleted one.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub kind: String,
    pub clock: Timestamp,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub payload: Value,
    /// The payload fields the devices that wrote this record have synced. One of these that the payload lacks is
    /// at its default; only a field outside them may still be filled from a device's local value.
    #[serde(default, rename = "fields", skip_serializing_if = "BTreeSet::is_empty")]
    pub known: BTreeSet<String>,
    /// Envelope fields added by newer versions.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Payloads hold subscription addresses and node credentials, so they are not printed.
impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Record")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("clock", &self.clock)
            .field("deleted", &self.deleted)
            .finish_non_exhaustive()
    }
}

impl Record {
    /// Whether this version of a record replaces `other`: the later clock, and for equal clocks a tombstone,
    /// then the content, so that every device picks the same one.
    pub(crate) fn supersedes(&self, other: &Record) -> bool {
        let order = self
            .clock
            .cmp(&other.clock)
            .then_with(|| self.deleted.cmp(&other.deleted))
            .then_with(|| self.content().cmp(&other.content()));
        order == Ordering::Greater
    }

    fn content(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_field(&mut out, self.kind.as_bytes());
        canonical(&self.payload, &mut out);
        canonical_map(&self.extra, &mut out);
        for field in &self.known {
            push_field(&mut out, field.as_bytes());
        }
        out
    }
}

/// An encoding of a JSON value that does not depend on the order object keys are held in.
fn canonical(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(b'n'),
        Value::Bool(false) => out.push(b'f'),
        Value::Bool(true) => out.push(b't'),
        Value::Number(number) => {
            out.push(b'd');
            push_field(out, number.to_string().as_bytes());
        }
        Value::String(text) => {
            out.push(b's');
            push_field(out, text.as_bytes());
        }
        Value::Array(items) => {
            out.push(b'a');
            out.extend_from_slice(&(items.len() as u64).to_be_bytes());
            for item in items {
                canonical(item, out);
            }
        }
        Value::Object(map) => canonical_map(map, out),
    }
}

fn canonical_map(map: &Map<String, Value>, out: &mut Vec<u8>) {
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    out.push(b'o');
    out.extend_from_slice(&(entries.len() as u64).to_be_bytes());
    for (key, value) in entries {
        push_field(out, key.as_bytes());
        canonical(value, out);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn identifiers_are_deterministic_and_unambiguous() {
        let id = record_id(kind::NODE_EDIT, &["ab", "c"]);
        assert_eq!(id, record_id(kind::NODE_EDIT, &["ab", "c"]));
        assert_eq!(id.len(), 64);
        assert_ne!(id, record_id(kind::NODE_EDIT, &["a", "bc"]));
        assert_ne!(id, record_id(kind::NODE_EDIT, &["abc"]));
        assert_ne!(id, record_id(kind::NODE_EDIT, &["ab", "c", ""]));
        assert_ne!(record_id("ab", &["c"]), record_id("a", &["bc"]));
    }

    #[test]
    fn unknown_kinds_and_fields_round_trip() {
        let wire = json!({
            "id": "x",
            "kind": "from-the-future",
            "clock": {"ms": 5, "counter": 1, "device": "d"},
            "deleted": false,
            "payload": {"big": u64::MAX, "nested": [1, {"a": null}]},
            "addedLater": {"flag": true},
        });
        let record: Record = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(record.extra.len(), 1);
        assert_eq!(serde_json::to_value(&record).unwrap(), wire);
    }

    #[test]
    fn debug_output_leaves_out_the_payload() {
        let record: Record = serde_json::from_value(json!({
            "id": "x",
            "kind": kind::SOURCE,
            "clock": {"ms": 1, "counter": 0, "device": "d"},
            "payload": {"url": "https://secret.example"},
            "token": "hidden-value",
        }))
        .unwrap();
        let printed = format!("{record:?}");
        assert!(!printed.contains("secret") && !printed.contains("hidden-value"));
    }
}
