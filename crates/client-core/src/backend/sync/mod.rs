//! Configuration sync (`docs/architecture/cloud-sync.md`): the [`LocalStore`] of the clients built on this crate
//! (the Windows and Linux services and the Android app).
//!
//! What is mapped to records: subscription links, pasted links, node edits, the user's own rules and the settings
//! that mean the same everywhere (`snapshot`). Everything else stays on the device: device keys, mesh networks and
//! keys, the decryption root, licences, and all runtime state. Imported plugins and scripts are not mapped yet, so
//! their records are carried along untouched.
//!
//! The replica, the base and the sync state are kept in `sync/` under the client's data folder, which a platform
//! leaves out of system backups. The data key goes to the platform's key store ([`SyncKeys`]).

mod apply;
mod keys;
mod recover;
mod rules;
mod snapshot;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};

use client_sync::{Base, Clock, DataKey, Document, LocalSet, Managed, Record};
use client_sync_webdav::{HostError, LocalStore, SyncState};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::state::Store;
use super::Backend;

#[cfg(windows)]
pub use keys::DpapiKeys;
#[cfg(target_os = "linux")]
pub use keys::{FileKeys, SecretServiceKeys};
pub(in crate::backend) use recover::ApplyMemory;
pub(crate) use snapshot::Snapshot;

const STATE_FILE: &str = "sync/state.json";
/// The replica and the clock together.
const REPLICA_FILE: &str = "sync/replica.json";
const BASE_FILE: &str = "sync/base.json";

const UNREADABLE: HostError = HostError("the sync data on this device cannot be read");
const UNSAVED: HostError = HostError("the sync data on this device cannot be saved");
const BLOCKED: HostError = HostError("the settings of this device cannot be saved");

/// The data keys and the WebDAV password in the platform's key store (DPAPI, Secret Service, AndroidKeyStore, or the
/// Linux daemon's root-only file).
/// The key methods are those of [`LocalStore`].
pub trait SyncKeys {
    fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError>;

    fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError>;

    /// Removing what is not there succeeds.
    fn delete(&mut self, vault_id: &str) -> Result<(), HostError>;

    /// The WebDAV password, kept as the data keys are. `None` can also mean that an unlock prompt was dismissed,
    /// so a caller that expects a password treats it as a failure and never replaces or removes anything.
    fn load_password(&mut self) -> Result<Option<String>, HostError>;

    fn store_password(&mut self, password: &str) -> Result<(), HostError>;

    /// Removing what is not there succeeds.
    fn delete_password(&mut self) -> Result<(), HostError>;
}

#[derive(Serialize)]
struct ReplicaRef<'a> {
    replica: &'a Document,
    clock: &'a Clock,
}

#[derive(Deserialize)]
struct ReplicaFile {
    replica: Document,
    clock: Clock,
}

/// The client as the sync engine sees it. While frozen it holds the backend's lock, so no command changes the
/// configuration between the engine's reading and applying it.
pub struct SyncHost<'a> {
    backend: &'a Mutex<Backend>,
    frozen: Option<MutexGuard<'a, Backend>>,
    store: Store,
    keys: &'a mut dyn SyncKeys,
    /// Calls for one device must not run at the same time: held as long as this host.
    _round: MutexGuard<'a, ()>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<'a> SyncHost<'a> {
    /// Waits for another host of the same `round` lock to be dropped. Do not call it holding the backend.
    pub(crate) fn new(
        backend: &'a Mutex<Backend>,
        round: &'a Mutex<()>,
        keys: &'a mut dyn SyncKeys,
    ) -> Self {
        let round = lock(round);
        let store = lock(backend).store();
        SyncHost {
            backend,
            frozen: None,
            store,
            keys,
            _round: round,
        }
    }

    /// For turning sync off when the saved state cannot be parsed: removes it with the replica and the base, and
    /// answers whether it did. The state named the vault, so its data key cannot be named any more and stays
    /// unused in the key store; which vaults were abandoned is forgotten, and turning sync on again makes a new
    /// device identity. The state goes last, so that an interrupted call can be repeated.
    pub(crate) fn discard_damaged_state(&mut self) -> Result<bool, HostError> {
        let damaged = self
            .read_bytes(STATE_FILE)?
            .is_some_and(|bytes| serde_json::from_slice::<SyncState>(&bytes).is_err());
        if damaged {
            self.remove(BASE_FILE)?;
            self.remove(REPLICA_FILE)?;
            self.remove(STATE_FILE)?;
        }
        Ok(damaged)
    }

    fn with_backend<R>(&mut self, f: impl FnOnce(&mut Backend) -> R) -> R {
        match &mut self.frozen {
            Some(backend) => f(backend),
            None => f(&mut lock(self.backend)),
        }
    }

    fn read_bytes(&self, file: &str) -> Result<Option<Vec<u8>>, HostError> {
        match fs::read(self.store.dir().join(file)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(UNREADABLE),
        }
    }

    /// `None` when the file is missing or cannot be parsed.
    fn read_parsed<T: DeserializeOwned>(&self, file: &str) -> Result<Option<T>, HostError> {
        let bytes = self.read_bytes(file)?;
        Ok(bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
    }

    /// Whole and durable: a temporary file and a rename, then the folder.
    fn write<T: Serialize>(&self, file: &str, value: &T) -> Result<(), HostError> {
        let bytes = serde_json::to_vec(value).map_err(|_| UNSAVED)?;
        self.store.write_file(file, &bytes).map_err(|_| UNSAVED)?;
        sync_folder(&self.store, file).map_err(|_| UNSAVED)
    }

    fn remove(&self, file: &str) -> Result<(), HostError> {
        match fs::remove_file(self.store.dir().join(file)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(UNSAVED),
            _ => sync_folder(&self.store, file).map_err(|_| UNSAVED),
        }
    }
}

/// Makes a rename or removal in the folder of `file` durable.
#[cfg(unix)]
fn sync_folder(store: &Store, file: &str) -> io::Result<()> {
    let path = store.dir().join(file);
    match path.parent().map(fs::File::open) {
        Some(Ok(folder)) => folder.sync_all(),
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Folders cannot be opened and flushed this way here.
#[cfg(not(unix))]
fn sync_folder(_store: &Store, _file: &str) -> io::Result<()> {
    Ok(())
}

/// Whether a base is kept: sync has recorded this device's configuration.
pub(super) fn has_base(store: &Store) -> io::Result<bool> {
    store.dir().join(BASE_FILE).try_exists()
}

/// Without a settings file (lost, or set aside as unreadable) the client starts empty. A base kept from before
/// would make that look like the user deleting everything, so it goes: the next round joins again without one.
pub(super) fn drop_orphaned_base(store: &Store) -> io::Result<()> {
    if store.dir().join("state.json").try_exists()? {
        return Ok(());
    }
    match fs::remove_file(store.dir().join(BASE_FILE)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl LocalStore for SyncHost<'_> {
    fn managed(&self) -> Managed {
        snapshot::managed()
    }

    fn freeze(&mut self) -> Result<(), HostError> {
        let mut backend = lock(self.backend);
        // What the engine compares and applies must be what is on disk, and a base is only ever kept beside a
        // settings file ([`drop_orphaned_base`]). This also fails while settings are blocked.
        backend.save().map_err(|_| BLOCKED)?;
        self.frozen = Some(backend);
        Ok(())
    }

    fn thaw(&mut self) {
        self.frozen = None;
    }

    fn read_local(&mut self) -> Result<LocalSet, HostError> {
        let base: Option<Base> = self.read_parsed(BASE_FILE)?;
        Ok(self
            .with_backend(|backend| backend.sync_snapshot(base.as_ref()))
            .into_local_set())
    }

    fn apply(&mut self, records: &[&Record]) -> BTreeSet<String> {
        // A base that cannot be read from disk changes nothing, and the round tries again. A damaged one counts
        // as none, as in `load_base`: the engine joins again and has saved a new one before it applies.
        let Ok(base) = self.read_parsed::<Base>(BASE_FILE) else {
            return BTreeSet::new();
        };
        self.with_backend(|backend| backend.apply_synced(records, base.as_ref()))
    }

    fn load_state(&mut self) -> Result<Option<SyncState>, HostError> {
        // A damaged state is not "never turned on": that would give the device a new identity.
        match self.read_bytes(STATE_FILE)? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| UNREADABLE),
            None => Ok(None),
        }
    }

    fn save_state(&mut self, state: &SyncState) -> Result<(), HostError> {
        self.write(STATE_FILE, state)
    }

    fn load_replica(&mut self) -> Result<Option<(Document, Clock)>, HostError> {
        let file: Option<ReplicaFile> = self.read_parsed(REPLICA_FILE)?;
        Ok(file.map(|file| (file.replica, file.clock)))
    }

    fn save_replica(&mut self, replica: &Document, clock: &Clock) -> Result<(), HostError> {
        self.write(REPLICA_FILE, &ReplicaRef { replica, clock })
    }

    fn load_base(&mut self) -> Result<Option<Base>, HostError> {
        self.read_parsed(BASE_FILE)
    }

    fn save_base(&mut self, base: &Base) -> Result<(), HostError> {
        self.write(BASE_FILE, base)
    }

    fn delete_base(&mut self) -> Result<(), HostError> {
        self.remove(BASE_FILE)
    }

    fn delete_replica(&mut self) -> Result<(), HostError> {
        self.remove(REPLICA_FILE)
    }

    fn load_key(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        self.keys.load(vault_id)
    }

    fn store_key(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        self.keys.store(vault_id, key)
    }

    fn delete_key(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.keys.delete(vault_id)
    }
}
