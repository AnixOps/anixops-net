//! The applied base: what the local configuration holds, record by record, the fields that were compared, and
//! which kinds and identifiers have been compared at all. Only [`crate::diff`] reads it. It is kept apart from the replica (the full
//! merge, which is uploaded): where the replica is ahead (an apply that is pending or failed) the base keeps
//! the local values, so that the difference is not taken for a change by the user.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::managed::{in_scope, Scope};
use crate::{Changes, Document, Managed, Record};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Applied {
    pub(crate) record: Record,
    /// The managed fields compared when this was recorded. A field outside them has not been compared yet.
    pub(crate) fields: BTreeSet<String>,
    /// A comparison found the item here: this device neither applied it nor wrote it as a change of the user's.
    /// A deletion from elsewhere, however old, is asked about before it removes the item.
    #[serde(default)]
    pub(crate) unconfirmed: bool,
}

/// Persisted by the caller, never ahead of the replica: see the crate documentation.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Base {
    records: BTreeMap<String, Applied>,
    /// What has been compared at least once. Outside it, a local item is not a change of the user's.
    #[serde(default)]
    compared: Scope,
}

impl fmt::Debug for Base {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Base")
            .field("records", &self.records.len())
            .finish()
    }
}

impl Base {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.records.get(id).map(|applied| &applied.record)
    }

    /// What the local configuration held at the last comparison or apply.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.values().map(|applied| &applied.record)
    }

    pub(crate) fn applied(&self, id: &str) -> Option<&Applied> {
        self.records.get(id)
    }

    pub(crate) fn has_compared(&self, kind: &str, id: &str) -> bool {
        in_scope(&self.compared, kind, id)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Applied> {
        self.records.values()
    }

    /// Records what [`crate::diff`], [`crate::merge_and_diff`] or [`crate::join`] found the local configuration
    /// to hold. Call it after every comparison, also one with [`Changes::is_empty`], once the replica is
    /// persisted.
    pub fn record_local(&mut self, changes: &Changes, managed: &Managed) {
        // A kind that is no longer managed counts as never compared if it comes back.
        self.compared.retain(|kind, _| managed.has_kind(kind));
        self.compared.extend(changes.compared.clone());
        for applied in &changes.reflected {
            self.insert(applied.clone());
        }
        for record in &changes.tombstones {
            self.insert(Self::confirmed(record, managed));
        }
    }

    /// The user keeps these items of [`Changes::lost_to_deletion`]: they count as deleted and then added again,
    /// which the next [`crate::diff`] writes. An identifier the replica no longer holds as deleted is skipped.
    pub fn keep_lost(&mut self, replica: &Document, ids: &[String], managed: &Managed) {
        let tombstones = ids.iter().filter_map(|id| replica.get(id));
        for record in tombstones.filter(|r| r.deleted) {
            self.insert(Self::confirmed(record, managed));
        }
    }

    /// Forgets that these items were applied, for deletions the user declined: their absence is then not a
    /// change of the user's, and applying brings the replica's version back.
    pub fn forget(&mut self, ids: &[String]) {
        for id in ids {
            self.records.remove(id);
        }
    }

    /// The base after applying the replica to the local configuration.
    ///
    /// Call [`crate::merge_and_diff`] (or [`crate::join`]) after merging and before applying, and apply only
    /// [`Changes::to_apply`].
    ///
    /// `applied_ids` lists every record the local configuration now reflects as the replica has it: additions
    /// and updates that succeeded, records that were already equal, and tombstones whose item is gone (deleted
    /// now, or never there). Those take the replica's version. All others keep what they had, or stay absent.
    /// Records this version does not manage are dropped.
    #[must_use]
    pub fn next(
        &self,
        replica: &Document,
        applied_ids: &BTreeSet<String>,
        managed: &Managed,
    ) -> Base {
        let mut next = self.clone();
        for record in applied_ids.iter().filter_map(|id| replica.get(id)) {
            let mut applied = Self::confirmed(record, managed);
            // Applying an update does not confirm an item; a deletion removes it.
            applied.unconfirmed =
                !record.deleted && self.applied(&record.id).is_some_and(|a| a.unconfirmed);
            next.insert(applied);
        }
        next.records
            .retain(|_, applied| managed.covers(&applied.record));
        next
    }

    fn confirmed(record: &Record, managed: &Managed) -> Applied {
        Applied {
            record: record.clone(),
            fields: managed.fields(&record.kind),
            unconfirmed: false,
        }
    }

    fn insert(&mut self, applied: Applied) {
        self.records.insert(applied.record.id.clone(), applied);
    }
}
