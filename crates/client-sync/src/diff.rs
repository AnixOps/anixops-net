//! What the user changed in the local configuration: upserts and tombstones with new timestamps.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::base::Applied;
use crate::{kind, Base, Clock, Document, LocalRecord, LocalSet, Managed, Record, Timestamp};

/// The number of deletions of one kind below which no confirmation is asked, unless none would be left.
const GUARD_MINIMUM: usize = 3;

/// What a comparison found: records to merge into the replica and what the base takes over.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub upserts: Vec<Record>,
    pub tombstones: Vec<Record>,
    /// Local items that the other devices have deleted and that were never applied here (first join, a lost
    /// base, a kind this version started to manage). Applying the replica would remove them, so the user is
    /// asked first, and until then their tombstones are not applied. To remove one, delete it locally; to keep
    /// it, call [`Base::keep_lost`] and compare again. Unanswered ones are listed by every [`diff`].
    pub lost_to_deletion: Vec<String>,
    /// What the local configuration holds where the base does not say so yet, the upserts included.
    pub(crate) reflected: Vec<Record>,
}

impl Changes {
    /// Whether nothing is to be written to the replica or asked. [`Base::record_local`] is called even then.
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
    /// New records get the earliest timestamp: any other device's version of them wins.
    joining: bool,
}

/// Compares the local configuration with the applied base. `replica` is the merge of everything known: only the
/// fields the user changed are written over what it holds, and a change it already holds is not written again.
///
/// Run it on every local change, at startup and before every merge, then [`Changes::apply_to`] the replica and
/// [`Base::record_local`], and persist in the order the crate documentation gives. A device without a base calls
/// [`join`] instead.
///
/// A record the base does not have, but the replica does, has never been applied here: the replica's values
/// win, and only fields it has no value for are taken from the local item.
pub fn diff(
    local: &LocalSet,
    base: &Base,
    replica: &Document,
    managed: &Managed,
    clock: &mut Clock,
    now_ms: u64,
) -> DiffOutcome {
    let comparison = Comparison {
        base,
        replica,
        managed,
        clock,
        now_ms,
        joining: false,
    };
    comparison.run(local)
}

/// The first comparison of a device that has no base (first join, or the base was lost or damaged). `remote`
/// holds the documents of every device file that could be read: they are merged into `replica` before anything
/// is compared, so that what was deleted elsewhere is known. Empty only when there is no other file.
///
/// Nothing is deleted. Items the replica does not have are written with the earliest timestamp. The result goes
/// to [`Changes::apply_to`] and to [`Base::record_local`] of a new base.
pub fn join(
    local: &LocalSet,
    replica: &mut Document,
    remote: &[Document],
    managed: &Managed,
    clock: &mut Clock,
    now_ms: u64,
) -> Changes {
    for document in remote {
        replica.merge(document);
    }
    let base = Base::new();
    let comparison = Comparison {
        base: &base,
        replica,
        managed,
        clock,
        now_ms,
        joining: true,
    };
    match comparison.run(local) {
        DiffOutcome::Changes(changes) => changes,
        // An empty base has nothing to delete.
        DiffOutcome::NeedsConfirmation(pending) => pending.decline(),
    }
}

impl Comparison<'_> {
    fn run(mut self, local: &LocalSet) -> DiffOutcome {
        for record in self.replica.records() {
            self.clock.observe(&record.clock, self.now_ms);
        }
        let items = local.by_id();
        let mut changes = Changes::default();
        for item in items.values() {
            self.item(item, &mut changes);
        }
        changes.tombstones = self.tombstones(local, &items);
        let gone = self.already_gone(local, &items);
        changes.reflected.extend(gone);
        let kinds = guarded(&changes, &self, &items);
        if kinds.is_empty() {
            DiffOutcome::Changes(changes)
        } else {
            DiffOutcome::NeedsConfirmation(PendingDeletion { changes, kinds })
        }
    }

    /// Compares one item that is there locally.
    fn item(&mut self, item: &LocalRecord, changes: &mut Changes) {
        let (base, replica) = (self.base, self.replica);
        let applied = base.applied(item.id());
        let held = replica.get(item.id()).or(applied.map(|a| &a.record));
        if applied.is_none() && held.is_some_and(|h| h.deleted) {
            changes.lost_to_deletion.push(item.id().to_string());
            return;
        }
        let fields = self.managed.fields(item.kind());
        let live = held.filter(|h| !h.deleted);
        let payload = to_write(item.payload(), applied, live, &fields)
            .map(|owned| compose(item.payload(), live, &owned))
            .filter(|payload| live.is_none_or(|h| h.payload != *payload));
        let current = match (payload, live) {
            (Some(payload), _) => {
                let record = self.stamp(item, payload, held);
                changes.upserts.push(record.clone());
                record
            }
            (None, Some(live)) => live.clone(),
            // Deleted elsewhere and unchanged here: the base stays until the deletion is applied.
            (None, None) => return,
        };
        let view = Record {
            payload: compose(item.payload(), Some(&current), &fields),
            ..current
        };
        if applied.is_none_or(|a| a.record != view || a.fields != fields) {
            changes.reflected.push(view);
        }
    }

    /// A new version of `item` that replaces `held`.
    fn stamp(&mut self, item: &LocalRecord, payload: Value, held: Option<&Record>) -> Record {
        let clock = if self.joining && held.is_none() {
            Timestamp {
                ms: 0,
                counter: 0,
                device: self.clock.device().to_string(),
            }
        } else {
            self.clock.tick_after(self.now_ms, held.map(|h| &h.clock))
        };
        let mut record = item.record(clock);
        record.payload = payload;
        record.extra = held.map(|h| h.extra.clone()).unwrap_or_default();
        record
    }

    /// Tombstones of items that are not there locally and that the base does not have yet: deleted now or never
    /// there.
    fn already_gone(&self, local: &LocalSet, items: &BTreeMap<&str, &LocalRecord>) -> Vec<Record> {
        self.replica
            .records()
            .filter(|r| r.deleted && local.is_loaded(&r.kind) && self.managed.covers(r))
            .filter(|r| !items.contains_key(r.id.as_str()) && self.base.get(&r.id) != Some(*r))
            .cloned()
            .collect()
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

/// The fields of a local item to write over `live`, what the replica holds; `None` when the user changed
/// nothing.
fn to_write(
    local: &Value,
    applied: Option<&Applied>,
    live: Option<&Record>,
    fields: &BTreeSet<String>,
) -> Option<BTreeSet<String>> {
    let Some(applied) = applied else {
        // Never applied here. Without a value in the replica, a local one would be reset on apply.
        let Some(live) = live else {
            return Some(fields.clone());
        };
        let gaps: BTreeSet<String> = fields
            .iter()
            .filter(|f| local.get(f.as_str()).is_some() && live.payload.get(f.as_str()).is_none())
            .cloned()
            .collect();
        return (!gaps.is_empty()).then_some(gaps);
    };
    let old = &applied.record.payload;
    if applied.record.deleted {
        return Some(fields.clone());
    }
    if !local.is_object() || !old.is_object() {
        return (local != old).then(|| fields.clone());
    }
    let edited: BTreeSet<String> = fields
        .iter()
        .filter(|f| {
            let name = f.as_str();
            let new = local.get(name);
            if applied.fields.contains(name) {
                return new != old.get(name);
            }
            // Newly managed: written only when no synced version has a value for it.
            new.is_some()
                && old.get(name).is_none()
                && live.is_some_and(|h| h.payload.get(name).is_none())
        })
        .cloned()
        .collect();
    (!edited.is_empty()).then_some(edited)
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
