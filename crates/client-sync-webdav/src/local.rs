//! What the host provides: its configuration, the persisted sync data and the system's key store.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use client_sync::{Base, Clock, DataKey, Document, LocalSet, Managed, Record};
use serde::{Deserialize, Serialize};

/// A failure of the host. The text is fixed, so that no data gets into errors and logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostError(pub &'static str);

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for HostError {}

/// What the engine keeps about this device apart from the replica, the base and the data key. It holds no secret.
///
/// The host stores it as it likes, and leaves it, the replica and the base out of system backups: a device
/// restored from a backup joins as a new one. It stays after sync is turned off, for the abandoned vaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncState {
    /// Made here, once.
    pub(crate) device_id: String,
    /// The pinned vault; `None` while sync is off.
    pub(crate) vault: Option<String>,
    /// Vaults left because of a reset: never chosen or merged from again.
    pub(crate) abandoned: BTreeSet<String>,
    /// Smaller vaults the passphrase did not open when the pinned one was chosen: not asked about again.
    pub(crate) dismissed: BTreeSet<String>,
    /// Other vaults whose content was merged into this device's: they share its passphrase or were left for
    /// it, so a reset abandons them too.
    pub(crate) merged: BTreeSet<String>,
    /// The highest generation of the pinned vault seen.
    pub(crate) generation: u64,
    /// The sequence number of this device's last write.
    pub(crate) sequence: u64,
    /// The highest sequence number seen of every other device in the pinned vault.
    pub(crate) seen: BTreeMap<String, u64>,
}

impl SyncState {
    /// Whether sync is turned on.
    pub fn is_enabled(&self) -> bool {
        self.vault.is_some()
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn vault_id(&self) -> Option<&str> {
        self.vault.as_deref()
    }
}

/// The device's side of the sync. A save that returns `Ok` has to be durable and whole (write a new file, then
/// rename): the engine relies on the order of its saves to survive being killed between any two of them.
pub trait LocalStore {
    /// The kinds and fields this version of the application represents.
    fn managed(&self) -> Managed;

    /// The configuration must not change from this call until [`LocalStore::thaw`]: the engine reads it,
    /// compares and applies in between, without any network access. An error stops the operation; `thaw` is
    /// then not called.
    fn freeze(&mut self) -> Result<(), HostError>;

    /// Called after every successful [`LocalStore::freeze`], also when the engine fails or panics in between.
    fn thaw(&mut self);

    /// The local configuration. A kind that cannot be read is marked with [`LocalSet::not_loaded`].
    fn read_local(&mut self) -> Result<LocalSet, HostError>;

    /// Makes the configuration reflect these records and returns the identifiers it now does: added or updated,
    /// already equal, and tombstones whose item is gone. A record that failed is left out and tried again.
    fn apply(&mut self, records: &[&Record]) -> BTreeSet<String>;

    /// The rule records the last [`LocalStore::apply`] left out because this device does not take them, for
    /// telling the user. They are not among the identifiers it returned, so later rounds offer them again.
    fn rejected(&mut self) -> Vec<String> {
        Vec::new()
    }

    fn load_state(&mut self) -> Result<Option<SyncState>, HostError>;

    fn save_state(&mut self, state: &SyncState) -> Result<(), HostError>;

    /// The replica and the clock; `None` when there is none or it cannot be parsed.
    fn load_replica(&mut self) -> Result<Option<(Document, Clock)>, HostError>;

    /// Saves both together.
    fn save_replica(&mut self, replica: &Document, clock: &Clock) -> Result<(), HostError>;

    /// The applied base; `None` when there is none or it cannot be parsed.
    fn load_base(&mut self) -> Result<Option<Base>, HostError>;

    fn save_base(&mut self, base: &Base) -> Result<(), HostError>;

    /// Removing what is not there succeeds.
    fn delete_base(&mut self) -> Result<(), HostError>;

    fn delete_replica(&mut self) -> Result<(), HostError>;

    /// The data key of a vault, from the system's key store (Keychain, DPAPI, Secret Service, AndroidKeyStore).
    fn load_key(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError>;

    /// Into the system's key store only, never into a plain file.
    fn store_key(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError>;

    /// Removing what is not there succeeds.
    fn delete_key(&mut self, vault_id: &str) -> Result<(), HostError>;
}
