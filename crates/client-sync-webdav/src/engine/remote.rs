//! Reading the vaults and device files, and writing this device's file. Everything read is bounded.

use client_sync::{
    has_smaller_vault, is_rollback, open_device, seal_device, DataKey, Document, Opened, Vault,
};

use super::{Engine, Warning};
use crate::storage::{is_identifier, DEVICE_SUFFIX};
use crate::{Condition, Error, RemotePath, StorageError, SyncState};

pub(super) const MAX_VAULT_BYTES: usize = 64 * 1024;
pub(super) const MAX_DEVICE_BYTES: usize = 32 * 1024 * 1024;
/// Directories listed under `vaults/`, abandoned ones included.
const MAX_VAULT_ENTRIES: usize = 64;
/// Vaults that are read and tried with a passphrase: each costs a key derivation.
pub(super) const MAX_VAULTS: usize = 16;
pub(super) const MAX_DEVICE_FILES: usize = 256;

/// What the device files of a vault hold.
#[derive(Default)]
pub(super) struct Gathered {
    /// Their merge.
    pub(super) document: Document,
    /// This device's own file, when it is there and opens.
    pub(super) own: Option<Opened>,
    /// The server answered with this error for this device's own file: it must not be written over.
    pub(super) own_refused: Option<StorageError>,
}

/// A `vault.json` that was found.
pub(super) struct FoundVault {
    pub(super) vault: Result<Vault, client_sync::Error>,
    pub(super) etag: Option<String>,
}

/// Whether the server's answer is about the one file asked for.
fn of_one_file(error: StorageError) -> bool {
    matches!(
        error,
        StorageError::Forbidden
            | StorageError::Status(_)
            | StorageError::Redirect
            | StorageError::Conflict
            | StorageError::Precondition
    )
}

impl Engine<'_> {
    /// The vault identifiers listed, sorted. A directory that is not there holds none; a failed listing is an
    /// error.
    pub(super) fn vault_ids(&self) -> Result<Vec<String>, Error> {
        let entries = match self.storage.list(&RemotePath::vaults(), MAX_VAULT_ENTRIES) {
            Err(StorageError::NotFound) => Vec::new(),
            other => other?,
        };
        let mut ids: Vec<String> = entries
            .into_iter()
            .filter(|entry| entry.is_dir && is_identifier(&entry.name))
            .map(|entry| entry.name)
            .collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    /// `None` for a directory without a `vault.json`: one being created, or left over.
    pub(super) fn read_vault(&self, id: &str) -> Result<Option<FoundVault>, Error> {
        let file = RemotePath::vault_file(id)?;
        let (vault, etag) = match self.storage.get(&file, MAX_VAULT_BYTES) {
            Err(StorageError::NotFound) => return Ok(None),
            Err(StorageError::TooLarge) => (Err(client_sync::Error::TooLarge), None),
            Err(error) => return Err(error.into()),
            Ok(fetched) => {
                let parsed = Vault::from_json(&fetched.bytes).and_then(|vault| {
                    // A vault copied into another vault's directory is not that vault.
                    if vault.vault_id() == id {
                        Ok(vault)
                    } else {
                        Err(client_sync::Error::BadVault)
                    }
                });
                (parsed, fetched.etag)
            }
        };
        Ok(Some(FoundVault { vault, etag }))
    }

    /// The checks of every round on the vaults themselves. Nothing here is authenticated without the
    /// passphrase, so the highest generation seen is not raised.
    pub(super) fn check_vaults(
        &self,
        state: &SyncState,
        pinned: &str,
        warnings: &mut Vec<Warning>,
    ) -> Result<(), Error> {
        let ids = self.vault_ids()?;
        let found = match ids.iter().any(|id| id == pinned) {
            true => self.read_vault(pinned)?,
            false => None,
        };
        match found.ok_or(client_sync::Error::VaultMissing)?.vault {
            Ok(vault) if vault.is_rollback(state.generation) => warnings.push(Warning::OldVault),
            Ok(_) => {}
            Err(_) => warnings.push(Warning::UnreadableVault),
        }
        let mut excluded = state.abandoned.clone();
        excluded.extend(state.dismissed.iter().cloned());
        let smaller = ids
            .iter()
            .filter(|id| id.as_str() < pinned && !excluded.contains(*id));
        for id in smaller.take(MAX_VAULTS) {
            let there = self.read_vault(id)?.is_some();
            if there && has_smaller_vault([id.as_str()], pinned, &excluded) {
                warnings.push(Warning::SmallerVault);
                break;
            }
        }
        Ok(())
    }

    /// Reads and merges every device file of a vault. A file that does not open, or that the server answers
    /// with an error status for, is skipped; a failure to reach the server or to log in is not. An error
    /// status for this device's own file is remembered in [`Gathered::own_refused`].
    pub(super) fn gather(
        &self,
        state: &mut SyncState,
        vault: &str,
        key: &DataKey,
        warnings: &mut Vec<Warning>,
    ) -> Result<Gathered, Error> {
        let mut gathered = Gathered::default();
        for device in self.device_ids(vault)? {
            let file = RemotePath::device(vault, &device)?;
            let opened = match self.storage.get(&file, MAX_DEVICE_BYTES) {
                Err(StorageError::NotFound) => continue,
                Err(StorageError::TooLarge) => Err(client_sync::Error::TooLarge.into()),
                Err(error) if of_one_file(error) => {
                    if device == state.device_id {
                        gathered.own_refused = Some(error);
                    }
                    Err(Error::Storage(error))
                }
                Err(error) => return Err(error.into()),
                Ok(fetched) => {
                    open_device(key, vault, &device, &fetched.bytes).map_err(Error::from)
                }
            };
            let opened = match opened {
                Ok(opened) => opened,
                Err(reason) => {
                    warnings.push(Warning::UnreadableFile { device, reason });
                    continue;
                }
            };
            gathered.document.merge(&opened.document);
            if device == state.device_id {
                gathered.own = Some(opened);
                continue;
            }
            let highest = state.seen.get(&device).copied();
            if is_rollback(highest, opened.sequence) {
                warnings.push(Warning::Rollback {
                    device: device.clone(),
                });
            }
            let highest = highest.unwrap_or(0).max(opened.sequence);
            state.seen.insert(device, highest);
        }
        Ok(gathered)
    }

    fn device_ids(&self, vault: &str) -> Result<Vec<String>, Error> {
        let dir = RemotePath::devices(vault)?;
        let entries = match self.storage.list(&dir, MAX_DEVICE_FILES) {
            Err(StorageError::NotFound) => Vec::new(),
            other => other?,
        };
        Ok(entries
            .into_iter()
            .filter(|entry| !entry.is_dir)
            .filter_map(|entry| entry.name.strip_suffix(DEVICE_SUFFIX).map(str::to_string))
            .filter(|id| is_identifier(id))
            .collect())
    }

    /// Creates the directories of a vault, one level at a time.
    pub(super) fn make_vault_directories(&self, vault: &str) -> Result<(), Error> {
        for dir in [
            RemotePath::root(),
            RemotePath::vaults(),
            RemotePath::vault(vault)?,
            RemotePath::devices(vault)?,
        ] {
            self.storage.mkdir(&dir)?;
        }
        Ok(())
    }

    /// Writes this device's file when the server's copy is missing, damaged, old or different.
    pub(super) fn upload(
        &mut self,
        state: &mut SyncState,
        key: &DataKey,
        replica: &Document,
        own: Option<&Opened>,
    ) -> Result<bool, Error> {
        let current =
            own.is_some_and(|own| own.sequence >= state.sequence && own.document == *replica);
        if current {
            return Ok(false);
        }
        let vault = state.vault.clone().ok_or(Error::NotEnabled)?;
        let server = own.map_or(0, |own| own.sequence);
        state.sequence = server.max(state.sequence).saturating_add(1);
        let bytes = seal_device(key, &vault, &state.device_id, state.sequence, replica)?;
        // Saved first: a number is never used twice.
        self.host.save_state(state)?;
        let file = RemotePath::device(&vault, &state.device_id)?;
        match self.storage.put(&file, &bytes, Condition::Always) {
            Err(StorageError::Conflict | StorageError::NotFound) => {
                self.storage.mkdir(&RemotePath::devices(&vault)?)?;
                self.storage.put(&file, &bytes, Condition::Always)?;
            }
            other => other?,
        }
        Ok(true)
    }
}
