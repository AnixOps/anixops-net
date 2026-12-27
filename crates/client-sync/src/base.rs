//! The applied base: what the local configuration holds, record by record, and the fields this application
//! managed when it was recorded. Only [`crate::diff`] reads it. It is kept apart from the replica (the full
//! merge, which is uploaded): where the replica is ahead (an apply that is pending or failed) the base keeps
//! the local values, so that the difference is not taken for a change by the user.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Changes, Document, Managed, Record};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Applied {
    pub(crate) record: Record,
    /// The fields managed when this was recorded. A field outside them has not been compared yet.
    pub(crate) fields: BTreeSet<String>,
}

/// Persisted by the caller, never ahead of the replica: see the crate documentation.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Base {
    records: BTreeMap<String, Applied>,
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

    pub(crate) fn applied(&self, id: &str) -> Option<&Applied> {
        self.records.get(id)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Applied> {
        self.records.values()
    }

    /// Records what [`crate::diff`] or [`crate::join`] found the local configuration to hold. Call it after
    /// every comparison, also one with [`Changes::is_empty`], once the replica is persisted.
    pub fn record_local(&mut self, changes: &Changes, managed: &Managed) {
        for record in changes.reflected.iter().chain(&changes.tombstones) {
            self.insert(record, managed);
        }
    }

    /// The user keeps these items of [`Changes::lost_to_deletion`]: they count as deleted and then added again,
    /// which the next [`crate::diff`] writes. An identifier the replica no longer holds as deleted is skipped.
    pub fn keep_lost(&mut self, replica: &Document, ids: &[String], managed: &Managed) {
        let tombstones = ids.iter().filter_map(|id| replica.get(id));
        for record in tombstones.filter(|r| r.deleted) {
            self.insert(record, managed);
        }
    }

    /// The base after applying the replica to the local configuration.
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
            next.insert(record, managed);
        }
        next.records
            .retain(|_, applied| managed.covers(&applied.record));
        next
    }

    fn insert(&mut self, record: &Record, managed: &Managed) {
        let applied = Applied {
            record: record.clone(),
            fields: managed.fields(&record.kind),
        };
        self.records.insert(record.id.clone(), applied);
    }
}
