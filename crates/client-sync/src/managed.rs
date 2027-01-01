//! What this version of the application can represent, and the local configuration in those terms.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value};

use crate::{record_id, Record, Timestamp};

/// One item of the local configuration.
#[derive(Clone, PartialEq)]
pub struct LocalRecord {
    id: String,
    kind: String,
    payload: Value,
}

impl LocalRecord {
    /// `natural_key` as listed in [`crate::kind`]. A payload leaves out fields that have their default value, so
    /// that a default is never written over another device's choice.
    pub fn new(kind: &str, natural_key: &[&str], payload: Value) -> Self {
        LocalRecord {
            id: record_id(kind, natural_key),
            kind: kind.to_string(),
            payload,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub(crate) fn payload(&self) -> &Value {
        &self.payload
    }

    pub(crate) fn record(&self, clock: Timestamp) -> Record {
        Record {
            id: self.id.clone(),
            kind: self.kind.clone(),
            clock,
            deleted: false,
            payload: self.payload.clone(),
            known: Default::default(),
            extra: Map::new(),
        }
    }
}

impl fmt::Debug for LocalRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalRecord")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// The local configuration as far as it could be read.
#[derive(Debug, Clone, Default)]
pub struct LocalSet {
    records: Vec<LocalRecord>,
    not_loaded: BTreeSet<String>,
}

impl LocalSet {
    pub fn new(records: Vec<LocalRecord>) -> Self {
        LocalSet {
            records,
            not_loaded: BTreeSet::new(),
        }
    }

    /// Marks a kind whose local data could not be read: nothing of it is compared, changed or deleted.
    #[must_use]
    pub fn not_loaded(mut self, kind: &str) -> Self {
        self.not_loaded.insert(kind.to_string());
        self
    }

    pub(crate) fn is_loaded(&self, kind: &str) -> bool {
        !self.not_loaded.contains(kind)
    }

    /// The records of the loaded kinds, one per identifier.
    pub(crate) fn by_id(&self) -> BTreeMap<&str, &LocalRecord> {
        self.records
            .iter()
            .filter(|r| self.is_loaded(&r.kind))
            .map(|r| (r.id.as_str(), r))
            .collect()
    }
}

/// Kinds, each with all identifiers (`None`) or a fixed set of them.
pub(crate) type Scope = BTreeMap<String, Option<BTreeSet<String>>>;

pub(crate) fn in_scope(scope: &Scope, kind: &str, id: &str) -> bool {
    scope
        .get(kind)
        .is_some_and(|ids| ids.as_ref().is_none_or(|ids| ids.contains(id)))
}

#[derive(Debug, Clone, Default)]
struct ManagedKind {
    fields: BTreeSet<String>,
    ids: Option<BTreeSet<String>>,
    defaults: BTreeMap<String, Value>,
}

/// What this version can represent: kinds, the payload fields it reads and writes, and for kinds with a fixed
/// set of keys the identifiers. Only these are recorded in the [`crate::Base`].
#[derive(Debug, Clone, Default)]
pub struct Managed {
    kinds: BTreeMap<String, ManagedKind>,
}

impl Managed {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares a kind and all the fields its local payloads are built from. Other fields of a synced payload
    /// are carried over when the record changes.
    #[must_use]
    pub fn kind(mut self, kind: &str, fields: &[&str]) -> Self {
        let entry = self.kinds.entry(kind.to_string()).or_default();
        entry.fields = fields.iter().map(|field| (*field).to_string()).collect();
        self
    }

    /// A field whose absence in a synced record is this value, chosen like any other: a device never fills it
    /// from its local value, and the value written out is the same as leaving it out.
    #[must_use]
    pub fn defaulted(mut self, kind: &str, field: &str, value: Value) -> Self {
        let entry = self.kinds.entry(kind.to_string()).or_default();
        entry.defaults.insert(field.to_string(), value);
        self
    }

    /// Restricts a kind to these identifiers, for kinds with a fixed set of keys such as settings.
    #[must_use]
    pub fn limit_to(mut self, kind: &str, ids: impl IntoIterator<Item = String>) -> Self {
        let entry = self.kinds.entry(kind.to_string()).or_default();
        entry.ids = Some(ids.into_iter().collect());
        self
    }

    pub(crate) fn covers(&self, record: &Record) -> bool {
        self.kinds.get(&record.kind).is_some_and(|managed| {
            managed
                .ids
                .as_ref()
                .is_none_or(|ids| ids.contains(&record.id))
        })
    }

    pub(crate) fn has_kind(&self, kind: &str) -> bool {
        self.kinds.contains_key(kind)
    }

    /// What a comparison of `local` covers: the managed kinds that could be read.
    pub(crate) fn scope(&self, local: &LocalSet) -> Scope {
        self.kinds
            .iter()
            .filter(|(kind, _)| local.is_loaded(kind))
            .map(|(kind, managed)| (kind.clone(), managed.ids.clone()))
            .collect()
    }

    pub(crate) fn defaults(&self, kind: &str) -> BTreeMap<String, Value> {
        self.kinds
            .get(kind)
            .map(|managed| managed.defaults.clone())
            .unwrap_or_default()
    }

    pub(crate) fn fields(&self, kind: &str) -> BTreeSet<String> {
        self.kinds
            .get(kind)
            .map(|managed| managed.fields.clone())
            .unwrap_or_default()
    }
}
