//! A set of records, one per identifier, and the merge of such sets.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::fmt;

use crate::{Record, Timestamp};
use serde::{Deserialize, Serialize};

/// How far ahead of this device a timestamp may be before the user is told about it.
pub const FUTURE_LIMIT_MS: u64 = 24 * 60 * 60 * 1000;

/// Records dated more than [`FUTURE_LIMIT_MS`] ahead, by the device that last wrote them. Its clock, or this
/// one's, is wrong, or it replaced a record from a device whose clock was: the named device is not necessarily
/// the one at fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockWarning {
    pub device: String,
    /// The furthest its records are ahead.
    pub ahead_ms: u64,
}

/// What a device file and the replica hold. Tombstones stay for good. Only records are kept: newer versions add
/// data as record kinds and fields, or raise the file format.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Wire", into = "Wire")]
pub struct Document {
    records: BTreeMap<String, Record>,
}

#[derive(Serialize, Deserialize)]
struct Wire {
    records: Vec<Record>,
}

impl From<Wire> for Document {
    fn from(wire: Wire) -> Self {
        let mut document = Document::default();
        for record in wire.records {
            document.insert(record);
        }
        document
    }
}

impl From<Document> for Wire {
    fn from(document: Document) -> Self {
        Wire {
            records: document.records.into_values().collect(),
        }
    }
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("records", &self.records.len())
            .finish_non_exhaustive()
    }
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a record, keeping the winner when there already is one with its identifier.
    pub fn insert(&mut self, record: Record) {
        match self.records.entry(record.id.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(record);
            }
            Entry::Occupied(mut slot) => {
                if record.supersedes(slot.get()) {
                    slot.insert(record);
                }
            }
        }
    }

    /// The union of both sets. Commutative, associative and idempotent.
    pub fn merge(&mut self, other: &Document) {
        for record in other.records.values() {
            self.insert(record.clone());
        }
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.records.get(id)
    }

    /// All records, tombstones included, by identifier.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.values()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The latest timestamp, for [`crate::Clock::observe`].
    pub fn max_timestamp(&self) -> Option<&Timestamp> {
        self.records.values().map(|record| &record.clock).max()
    }

    /// The devices with records dated too far ahead of `now_ms`. Their records merge like any other.
    pub fn clock_warnings(&self, now_ms: u64) -> Vec<ClockWarning> {
        let mut devices: BTreeMap<&str, u64> = BTreeMap::new();
        for record in self.records.values() {
            let ahead = record.clock.ms.saturating_sub(now_ms);
            if ahead > FUTURE_LIMIT_MS {
                let furthest = devices.entry(&record.clock.device).or_default();
                *furthest = ahead.max(*furthest);
            }
        }
        devices
            .into_iter()
            .map(|(device, ahead_ms)| ClockWarning {
                device: device.to_string(),
                ahead_ms,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Map};

    use super::*;

    fn record(id: &str, ms: u64, device: &str, deleted: bool, value: u32) -> Record {
        Record {
            id: id.to_string(),
            kind: "setting".to_string(),
            clock: Timestamp {
                ms,
                counter: 0,
                device: device.to_string(),
            },
            deleted,
            payload: json!({ "value": value }),
            known: Default::default(),
            extra: Map::new(),
        }
    }

    fn document(records: &[Record]) -> Document {
        let mut out = Document::new();
        for item in records {
            out.insert(item.clone());
        }
        out
    }

    fn merged(a: &Document, b: &Document) -> Document {
        let mut out = a.clone();
        out.merge(b);
        out
    }

    /// Sets with newer, older, deleted and same-clock-different-content versions of the same records.
    fn samples() -> Vec<Document> {
        vec![
            Document::new(),
            document(&[record("a", 1, "x", false, 1), record("b", 1, "y", false, 2)]),
            document(&[record("a", 2, "x", false, 3)]),
            document(&[record("a", 2, "x", true, 3)]),
            document(&[record("a", 2, "x", false, 9)]),
            document(&[record("b", 1, "y", true, 0)]),
        ]
    }

    #[test]
    fn merge_is_commutative_associative_and_idempotent() {
        let samples = samples();
        for a in &samples {
            assert_eq!(merged(a, a), *a);
            for b in &samples {
                assert_eq!(merged(a, b), merged(b, a));
                for c in &samples {
                    assert_eq!(merged(&merged(a, b), c), merged(a, &merged(b, c)));
                }
            }
        }
    }

    #[test]
    fn the_later_clock_wins_and_tombstones_stay() {
        let mut held = document(&[record("a", 1, "x", false, 1)]);
        held.merge(&document(&[record("a", 2, "y", true, 0)]));
        held.merge(&document(&[record("a", 1, "z", false, 1)]));
        assert!(held.get("a").is_some_and(|r| r.deleted));
        assert_eq!(held.len(), 1);
    }

    #[test]
    fn equal_clocks_with_different_content_pick_one_side() {
        let a = document(&[record("a", 1, "x", false, 1)]);
        let b = document(&[record("a", 1, "x", false, 2)]);
        assert_eq!(merged(&a, &b), b);
        assert_eq!(merged(&b, &a), b);
    }

    #[test]
    fn serialization_collapses_duplicates_and_drops_unknown_top_level_fields() {
        let older = serde_json::to_value(record("a", 1, "x", false, 1)).unwrap();
        let newer = serde_json::to_value(record("a", 2, "x", false, 2)).unwrap();
        let parsed: Document =
            serde_json::from_value(json!({ "records": [newer, older], "addedLater": [1] }))
                .unwrap();
        assert_eq!(parsed.len(), 1);
        let written = serde_json::to_value(&parsed).unwrap();
        assert_eq!(written, json!({ "records": [newer] }));
    }

    #[test]
    fn records_far_in_the_future_are_reported_by_device() {
        let now = 1_000;
        let held = document(&[
            record("a", now + FUTURE_LIMIT_MS, "ok", false, 1),
            record("b", now + FUTURE_LIMIT_MS + 1, "late", false, 1),
            record("c", u64::MAX, "late", false, 1),
        ]);
        assert_eq!(
            held.clock_warnings(now),
            vec![ClockWarning {
                device: "late".to_string(),
                ahead_ms: u64::MAX - now,
            }]
        );
    }
}
