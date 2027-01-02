//! What the user changed in the local configuration: upserts and tombstones with new timestamps.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::base::Applied;
use crate::managed::{in_scope, Scope};
use crate::PARKED_FIELD;
use crate::{kind, Base, Clock, Document, LocalRecord, LocalSet, Managed, Record, Timestamp};

/// The number of deletions of one kind below which no confirmation is asked, unless none would be left.
const GUARD_MINIMUM: usize = 3;

/// What a comparison found: records to merge into the replica and what the base takes over.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub upserts: Vec<Record>,
    pub tombstones: Vec<Record>,
    /// Local items that are deleted elsewhere and that this device did not get or change through sync: it had
    /// them at its first comparison (first join, a lost base, a kind that was newly managed or could now be
    /// read), or never applied them. Applying the replica would remove them, so the user is asked first, and
    /// until then their tombstones are not applied ([`Changes::to_apply`]). To remove one, delete it locally; to
    /// keep it, call [`Base::keep_lost`] and compare again. Unanswered ones are listed by every comparison.
    pub lost_to_deletion: Vec<String>,
    /// What the local configuration holds where the base does not say so yet, the upserts included.
    pub(crate) reflected: Vec<Applied>,
    /// What this comparison covered.
    pub(crate) compared: Scope,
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

    /// The records to apply to the local configuration: those of the kinds that were compared, without the
    /// deletions of [`Changes::lost_to_deletion`]. Take them from the comparison made after the last merge
    /// ([`merge_and_diff`] or [`join`]): an earlier one does not know what the merge deleted.
    pub fn to_apply<'a>(&'a self, replica: &'a Document) -> impl Iterator<Item = &'a Record> {
        let lost: BTreeSet<&str> = self.lost_to_deletion.iter().map(String::as_str).collect();
        replica.records().filter(move |record| {
            in_scope(&self.compared, &record.kind, &record.id)
                && !(record.deleted && lost.contains(record.id.as_str()))
        })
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

    /// The identifiers of one kind that would be deleted.
    pub fn deleted_ids_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a str> {
        let of_kind = self
            .changes
            .tombstones
            .iter()
            .filter(move |r| r.kind == kind);
        of_kind.map(|r| r.id.as_str())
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
    /// The replica has just been merged with the other devices' files: values no synced version has may be
    /// filled in.
    merged: bool,
}

/// Compares the local configuration with the applied base. `replica` is the merge of everything known: only the
/// fields the user changed are written over what it holds, and a change it already holds is not written again.
///
/// Run it on every local change, at startup and before every merge, then [`Changes::apply_to`] the replica and
/// [`Base::record_local`], and persist in the order the crate documentation gives. A device without a base calls
/// [`join`] instead, and a sync round merges with [`merge_and_diff`].
///
/// The first comparison of a kind or identifier is not a change by the user: items the replica does not have get
/// the earliest timestamp, so that whatever another device wrote or deleted wins when it is merged.
///
/// A record the base does not have, but the replica does, has never been applied here: the replica's values
/// win, and only fields no device has synced in it ([`Record::known`]) are taken from the local item.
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
        merged: false,
    };
    comparison.run(local)
}

/// Merges the documents of the other devices' files into `replica` and compares again, before anything is
/// applied: the local configuration must not have changed since the [`diff`] of this round. The result goes to
/// [`Changes::apply_to`] and [`Base::record_local`], and [`Changes::to_apply`] says what to apply.
pub fn merge_and_diff(
    local: &LocalSet,
    base: &Base,
    replica: &mut Document,
    remote: &[Document],
    managed: &Managed,
    clock: &mut Clock,
    now_ms: u64,
) -> DiffOutcome {
    for document in remote {
        replica.merge(document);
    }
    let comparison = Comparison {
        base,
        replica,
        managed,
        clock,
        now_ms,
        merged: true,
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
    let base = Base::new();
    match merge_and_diff(local, &base, replica, remote, managed, clock, now_ms) {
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
        let mut changes = Changes {
            compared: self.managed.scope(local),
            ..Changes::default()
        };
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
        let fields = self.managed.fields(item.kind());
        let live = held.filter(|h| !h.deleted);
        let defaults = self.managed.defaults(item.kind());
        let Owned { edited, mut fills } =
            Owned::of(item.payload(), applied, live, &fields, &defaults);
        // Parking alone: it marks the very version it parked and loses to any later one.
        let parking = item.payload().get(PARKED_FIELD).is_some()
            && edited
                .as_ref()
                .is_some_and(|e| e.len() == 1 && e.contains(PARKED_FIELD));
        let by_user = edited.is_some() && !parking;
        let unasked = applied.is_none_or(|a| a.unconfirmed && !by_user);
        if unasked && held.is_some_and(|h| h.deleted) {
            changes.lost_to_deletion.push(item.id().to_string());
            return;
        }
        let only = BTreeSet::from([PARKED_FIELD.to_string()]);
        let same = live.is_some_and(|h| compose(item.payload(), Some(h), &only) == *item.payload());
        if !same {
            fills.remove(PARKED_FIELD);
        }
        let mut owned = edited;
        if let Some(set) = owned.as_mut() {
            let parked = live.is_some_and(|h| h.payload.get(PARKED_FIELD).is_some());
            if parking && !same {
                owned = None;
            } else if by_user && parked {
                // An edit by the user ends the parking.
                set.insert(PARKED_FIELD.to_string());
            }
        }
        // Filled with a change of the user's, or on their own once the other devices' files are merged.
        if by_user || self.merged && !fills.is_empty() {
            owned.get_or_insert_with(BTreeSet::new).append(&mut fills);
        }
        let first = applied.is_none() && !base.has_compared(item.kind(), item.id());
        let payload = owned
            .map(|owned| {
                let payload = compose(item.payload(), live, &owned);
                let mut known = held.map(|h| h.known.clone()).unwrap_or_default();
                // On a first comparison an omitted default is not a choice: another device may fill it.
                let unchosen = held.is_none() && first;
                let chosen = |f: &&String| !unchosen || payload.get(f.as_str()).is_some();
                known.extend(owned.iter().filter(chosen).cloned());
                (payload, known)
            })
            .filter(|(payload, _)| live.is_none_or(|h| h.payload != *payload));
        let mut confirmed = false;
        let current = match (payload, live) {
            (Some((payload, known)), _) => {
                confirmed = by_user && !first;
                let clock = match held {
                    None if first => self.earliest(),
                    Some(held) if !by_user => self.clock.follow(&held.clock),
                    _ => self.clock.tick_after(self.now_ms, held.map(|h| &h.clock)),
                };
                let mut record = replacement(item, clock, payload, held);
                record.known = known;
                changes.upserts.push(record.clone());
                record
            }
            (None, Some(live)) => live.clone(),
            // Deleted elsewhere and unchanged here: the base stays until the deletion is applied.
            (None, None) => return,
        };
        // Fields still to be filled stay uncompared.
        let compared: BTreeSet<String> = fields.difference(&fills).cloned().collect();
        let view = Applied {
            record: Record {
                payload: compose(item.payload(), Some(&current), &compared),
                ..current
            },
            fields: compared,
            unconfirmed: !confirmed && applied.is_none_or(|a| a.unconfirmed),
        };
        if applied != Some(&view) {
            changes.reflected.push(view);
        }
    }

    /// Before every timestamp a clock issues: any other version of the record wins.
    fn earliest(&self) -> Timestamp {
        Timestamp {
            ms: 0,
            counter: 0,
            device: self.clock.device().to_string(),
        }
    }

    /// Tombstones of items that are not there locally and that the base does not have yet: deleted now or never
    /// there.
    fn already_gone(&self, local: &LocalSet, items: &BTreeMap<&str, &LocalRecord>) -> Vec<Applied> {
        self.replica
            .records()
            .filter(|r| r.deleted && local.is_loaded(&r.kind) && self.managed.covers(r))
            .filter(|r| !items.contains_key(r.id.as_str()) && self.base.get(&r.id) != Some(*r))
            .map(|r| Applied {
                record: r.clone(),
                fields: self.managed.fields(&r.kind),
                unconfirmed: false,
            })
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

/// A new version of `item` that replaces `held`.
fn replacement(
    item: &LocalRecord,
    clock: Timestamp,
    payload: Value,
    held: Option<&Record>,
) -> Record {
    let mut record = item.record(clock);
    record.payload = payload;
    record.extra = held.map(|h| h.extra.clone()).unwrap_or_default();
    record
}

/// The fields of a local item to write over `live`, what the replica holds.
struct Owned {
    /// What the user changed or added; `None` when nothing.
    edited: Option<BTreeSet<String>>,
    /// Unedited local fields that no device has synced in this record. Without filling them a local value
    /// would be reset on apply, but writing it is not a change of the user's.
    fills: BTreeSet<String>,
}

impl Owned {
    fn of(
        local: &Value,
        applied: Option<&Applied>,
        live: Option<&Record>,
        fields: &BTreeSet<String>,
        defaults: &BTreeMap<String, Value>,
    ) -> Owned {
        let all = |edited: bool| Owned {
            edited: edited.then(|| fields.clone()),
            fills: BTreeSet::new(),
        };
        let unsynced = |name: &str| {
            local.get(name).is_some()
                && !defaults.contains_key(name)
                && live.is_some_and(|h| h.payload.get(name).is_none() && !h.known.contains(name))
        };
        let Some(applied) = applied else {
            // Never recorded here: the replica's values win.
            if live.is_none() {
                return all(true);
            }
            let fills = fields.iter().filter(|f| unsynced(f)).cloned().collect();
            return Owned {
                edited: None,
                fills,
            };
        };
        let old = &applied.record.payload;
        if applied.record.deleted {
            return all(true);
        }
        if !local.is_object() || !old.is_object() {
            return all(local != old);
        }
        let compared = |f: &String| applied.fields.contains(f.as_str());
        let edited: BTreeSet<String> = fields
            .iter()
            .filter(|f| {
                let default = defaults.get(f.as_str());
                let value = |of: &Value| of.get(f.as_str()).or(default).cloned();
                compared(f) && value(local) != value(old)
            })
            .cloned()
            .collect();
        // Also a compared value that the winning version, from a device that never synced the field, lacks.
        let fills = fields
            .iter()
            .filter(|f| !edited.contains(f.as_str()) && unsynced(f))
            .filter(|f| compared(f) || old.get(f.as_str()).is_none())
            .cloned()
            .collect();
        Owned {
            edited: (!edited.is_empty()).then_some(edited),
            fills,
        }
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
