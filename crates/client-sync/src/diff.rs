//! What the user changed in the local configuration: upserts and tombstones with new timestamps.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::base::Applied;
use crate::{kind, Base, Clock, Document, LocalRecord, LocalSet, Managed, Record, Timestamp};

/// The number of deletions of one kind below which no confirmation is asked, unless none would be left.
const GUARD_MINIMUM: usize = 3;

/// Records to merge into the replica and to record in the base.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub upserts: Vec<Record>,
    pub tombstones: Vec<Record>,
    /// On first join only: local items that the other devices have deleted. Applying the replica removes them,
    /// so the user is asked first. To remove one, delete it locally; to keep it, leave it. Either way pass its
    /// identifier to [`Base::next`]: a kept item then counts as added again.
    pub lost_to_deletion: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty() && self.tombstones.is_empty() && self.lost_to_deletion.is_empty()
    }

    pub fn apply_to(&self, replica: &mut Document) {
        for record in self.upserts.iter().chain(&self.tombstones) {
            replica.insert(record.clone());
        }
    }
}

/// How much of one kind a set of changes would delete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindDeletion {
    pub kind: String,
    pub deleted: usize,
    /// The records of the kind before the deletion.
    pub live: usize,
}

/// Changes that would delete much of a kind: the user has to agree first.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingDeletion {
    changes: Changes,
    kinds: Vec<KindDeletion>,
}

impl PendingDeletion {
    /// The identifiers that would be deleted.
    pub fn deleted_ids(&self) -> impl Iterator<Item = &str> {
        self.changes.tombstones.iter().map(|r| r.id.as_str())
    }

    /// The kinds that made this ask.
    pub fn kinds(&self) -> &[KindDeletion] {
        &self.kinds
    }

    /// The changes, deletions included. Call only after the user confirmed.
    pub fn confirm(self) -> Changes {
        self.changes
    }

    /// The changes without any deletion. The caller restores the items from the replica; otherwise the next
    /// diff asks again.
    pub fn decline(mut self) -> Changes {
        self.changes.tombstones.clear();
        self.changes
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiffOutcome {
    Changes(Changes),
    NeedsConfirmation(PendingDeletion),
}

/// What one comparison reads and the clock it stamps with.
struct Comparison<'a> {
    base: &'a Base,
    replica: &'a Document,
    managed: &'a Managed,
    clock: &'a mut Clock,
    now_ms: u64,
}

/// Compares the local configuration with the applied base. `replica` is the merge of everything known: fields
/// this version does not manage are carried from it, and a change it already holds is not written again.
///
/// Run it on every local change, not only when syncing, and persist the result at once (replica, base and
/// clock): the timestamps then say when the user made the change.
///
/// A record the base does not have, but the replica does, has never been applied here: the replica's version
/// wins. Without a base (first join, lost or damaged) nothing is deleted, and only items the replica does not
/// have are written, with the earliest timestamp.
pub fn diff(
    local: &LocalSet,
    base: Option<&Base>,
    replica: &Document,
    managed: &Managed,
    clock: &mut Clock,
    now_ms: u64,
) -> DiffOutcome {
    for record in replica.records() {
        clock.observe(&record.clock, now_ms);
    }
    let items = local.by_id();
    let Some(base) = base else {
        return DiffOutcome::Changes(baseline(&items, replica, clock.device()));
    };
    let mut comparison = Comparison {
        base,
        replica,
        managed,
        clock,
        now_ms,
    };
    let upserts = items
        .values()
        .filter_map(|i| comparison.upsert(i))
        .collect();
    let tombstones = comparison.tombstones(local, &items);
    let changes = Changes {
        upserts,
        tombstones,
        lost_to_deletion: Vec::new(),
    };
    let kinds = guarded(&changes, &comparison, &items);
    if kinds.is_empty() {
        DiffOutcome::Changes(changes)
    } else {
        DiffOutcome::NeedsConfirmation(PendingDeletion { changes, kinds })
    }
}

fn baseline(items: &BTreeMap<&str, &LocalRecord>, replica: &Document, device: &str) -> Changes {
    let earliest = Timestamp {
        ms: 0,
        counter: 0,
        device: device.to_string(),
    };
    let mut changes = Changes::default();
    for (id, item) in items {
        match replica.get(id) {
            None => changes.upserts.push(item.record(earliest.clone())),
            Some(held) if held.deleted => changes.lost_to_deletion.push(held.id.clone()),
            Some(_) => {}
        }
    }
    changes
}

impl Comparison<'_> {
    /// The new version of a local item, when the user added or changed it.
    fn upsert(&mut self, item: &LocalRecord) -> Option<Record> {
        let held = self.replica.get(item.id());
        let managed = self.managed.fields(item.kind());
        let Some(applied) = self.base.applied(item.id()) else {
            // Never applied here: what the replica holds wins.
            return held
                .is_none()
                .then(|| item.record(self.clock.tick(self.now_ms)));
        };
        let (payload, held) = if applied.record.deleted {
            (compose(item.payload(), held, &managed), held)
        } else {
            let owned: BTreeSet<String> = applied.fields.intersection(&managed).cloned().collect();
            if !changed(item.payload(), &applied.record.payload, &owned) {
                return None;
            }
            let held = held.or(Some(&applied.record));
            (compose(item.payload(), held, &owned), held)
        };
        if held.is_some_and(|h| !h.deleted && h.payload == payload) {
            return None;
        }
        let mut record = item.record(self.clock.tick_after(self.now_ms, held.map(|h| &h.clock)));
        record.payload = payload;
        record.extra = held.map(|h| h.extra.clone()).unwrap_or_default();
        Some(record)
    }

    /// The applied records this version manages, not deleted anywhere. Settings have a value or their default,
    /// never a deletion.
    fn deletable<'b>(&'b self) -> impl Iterator<Item = &'b Applied> {
        let base: &'b Base = self.base;
        let replica: &'b Document = self.replica;
        let managed: &'b Managed = self.managed;
        base.all().filter(move |applied| {
            let record = &applied.record;
            !record.deleted
                && record.kind != kind::SETTING
                && managed.covers(record)
                && !replica.get(&record.id).is_some_and(|h| h.deleted)
        })
    }

    fn tombstones(
        &mut self,
        local: &LocalSet,
        items: &BTreeMap<&str, &LocalRecord>,
    ) -> Vec<Record> {
        let gone: Vec<Record> = self
            .deletable()
            .map(|applied| &applied.record)
            .filter(|r| local.is_loaded(&r.kind) && !items.contains_key(r.id.as_str()))
            .map(|r| self.replica.get(&r.id).unwrap_or(r).clone())
            .collect();
        gone.into_iter()
            .map(|held| Record {
                clock: self.clock.tick_after(self.now_ms, Some(&held.clock)),
                deleted: true,
                payload: Value::Null,
                ..held
            })
            .collect()
    }
}

/// Whether any of the fields differs; payloads that are not objects are compared whole.
fn changed(local: &Value, applied: &Value, fields: &BTreeSet<String>) -> bool {
    match (local, applied) {
        (Value::Object(new), Value::Object(old)) => fields.iter().any(|f| new.get(f) != old.get(f)),
        _ => local != applied,
    }
}

/// The local payload's `owned` fields over everything else the held record has.
fn compose(local: &Value, held: Option<&Record>, owned: &BTreeSet<String>) -> Value {
    let held = held.filter(|h| !h.deleted).map(|h| &h.payload);
    let (Value::Object(new), Some(Value::Object(old))) = (local, held) else {
        return local.clone();
    };
    let mut out = old.clone();
    for field in owned {
        match new.get(field) {
            Some(value) => out.insert(field.clone(), value.clone()),
            None => out.remove(field),
        };
    }
    Value::Object(out)
}

/// The kinds whose deletions need the user's agreement: at least [`GUARD_MINIMUM`] and more than half of the
/// kind, or all of it with nothing left.
fn guarded(
    changes: &Changes,
    comparison: &Comparison<'_>,
    items: &BTreeMap<&str, &LocalRecord>,
) -> Vec<KindDeletion> {
    let mut deleted: BTreeMap<&str, usize> = BTreeMap::new();
    for record in &changes.tombstones {
        *deleted.entry(&record.kind).or_default() += 1;
    }
    deleted
        .into_iter()
        .filter_map(|(kind, deleted)| {
            let live = comparison
                .deletable()
                .filter(|a| a.record.kind == kind)
                .count();
            let most = deleted >= GUARD_MINIMUM && deleted > live / 2;
            let emptied = deleted == live && !items.values().any(|i| i.kind() == kind);
            (most || emptied).then(|| KindDeletion {
                kind: kind.to_string(),
                deleted,
                live,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "diff_tests.rs"]
mod tests;
