//! The applied base: for each record the local configuration reflects, the version it reflects and the fields
//! this application managed when it did. Only [`crate::diff`] reads it. It is kept apart from the replica (the
//! full merge, which is uploaded): a record that could not be applied stays here as it was, so that the
//! difference between the old local value and the replica is not taken for a change by the user.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Changes, Document, Managed, Record};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Applied {
    pub(crate) record: Record,
    /// The fields managed when the record was first recorded or last applied. A field outside them has not
    /// reached the local configuration yet.
    pub(crate) fields: BTreeSet<String>,
}

/// Persisted by the caller together with the replica and the clock.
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

    /// Records the changes [`crate::diff`] found: the local configuration already reflects them. A record that
    /// was here keeps its fields.
    pub fn record_local(&mut self, changes: &Changes, managed: &Managed) {
        for record in changes.upserts.iter().chain(&changes.tombstones) {
            let fields = match self.records.get(&record.id) {
                Some(held) if !held.record.deleted => held.fields.clone(),
                _ => managed.fields(&record.kind),
            };
            let applied = Applied {
                record: record.clone(),
                fields,
            };
            self.records.insert(record.id.clone(), applied);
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
        let mut records = self.records.clone();
        for record in applied_ids.iter().filter_map(|id| replica.get(id)) {
            let applied = Applied {
                record: record.clone(),
                fields: managed.fields(&record.kind),
            };
            records.insert(record.id.clone(), applied);
        }
        records.retain(|_, applied| managed.covers(&applied.record));
        Base { records }
    }
}
