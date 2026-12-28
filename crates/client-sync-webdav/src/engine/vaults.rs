//! The operations that choose, create or rewrap a vault. The passphrase is only used here.

use std::collections::BTreeSet;

use client_sync::{choose_vault, new_device_id, DataKey, Vault};

use super::remote::{FoundVault, Gathered, MAX_VAULTS};
use super::{Deletions, Engine, Outcome, Report, Warning};
use crate::{Condition, Error, RemotePath, SyncState};

/// The vaults in the storage that are not abandoned.
struct Listing {
    vaults: Vec<Vault>,
    /// Why one of them could not be read.
    unreadable: Option<client_sync::Error>,
    ids: Vec<String>,
}

/// The vault to use, and what else to merge.
struct Choice {
    id: String,
    generation: u64,
    key: DataKey,
    merge_from: Vec<(String, DataKey)>,
    /// Smaller vaults the passphrase did not open.
    dismissed: BTreeSet<String>,
}

fn choice(listing: &Listing, passphrase: &str, state: &SyncState) -> Result<Choice, Error> {
    let pinned = state.vault.as_deref();
    let chosen = choose_vault(&listing.vaults, passphrase, pinned, &state.abandoned)?;
    let id = chosen.vault.vault_id().to_string();
    Ok(Choice {
        generation: chosen.vault.generation(),
        key: chosen.key,
        merge_from: chosen
            .merge_from
            .into_iter()
            .map(|(vault, key)| (vault.vault_id().to_string(), key))
            .collect(),
        // Every smaller one that is listed did not open, or the choice would be it.
        dismissed: listing.ids.iter().filter(|o| **o < id).cloned().collect(),
        id,
    })
}

impl Engine<'_> {
    fn listing(&self, abandoned: &BTreeSet<String>) -> Result<Listing, Error> {
        let mut ids = self.vault_ids()?;
        ids.retain(|id| !abandoned.contains(id));
        if ids.len() > MAX_VAULTS {
            return Err(Error::TooManyVaults);
        }
        let mut listing = Listing {
            vaults: Vec::new(),
            unreadable: None,
            ids: Vec::new(),
        };
        for id in ids {
            match self.read_vault(&id)? {
                None => continue,
                Some(FoundVault {
                    vault: Ok(vault), ..
                }) => listing.vaults.push(vault),
                Some(FoundVault {
                    vault: Err(error), ..
                }) => listing.unreadable = Some(error),
            }
            listing.ids.push(id);
        }
        Ok(listing)
    }

    fn write_vault(&self, vault: &Vault) -> Result<(), Error> {
        self.make_vault_directories(vault.vault_id())?;
        let file = RemotePath::vault_file(vault.vault_id())?;
        let bytes = vault.to_json()?;
        Ok(self.storage.put(&file, &bytes, Condition::IfAbsent)?)
    }

    /// Joins the vault the passphrase opens, or creates one when there is none at all.
    fn join_or_create(&self, passphrase: &str, state: &SyncState) -> Result<Choice, Error> {
        let listing = self.listing(&state.abandoned)?;
        match choice(&listing, passphrase, state) {
            Err(Error::Sync(client_sync::Error::NoVault)) => {}
            other => return other,
        }
        // Something that cannot be read is not nothing.
        if let Some(error) = listing.unreadable {
            return Err(error.into());
        }
        let (vault, _) = Vault::create(passphrase)?;
        self.write_vault(&vault)?;
        // Another device may have created one at the same time: all take the smallest.
        let listing = self.listing(&state.abandoned)?;
        if !listing.ids.iter().any(|id| id == vault.vault_id()) {
            return Err(client_sync::Error::VaultMissing.into());
        }
        choice(&listing, passphrase, state)
    }

    /// The documents of the chosen vault and of the others the passphrase opens.
    fn gather_choice(
        &self,
        state: &mut SyncState,
        choice: &Choice,
        warnings: &mut Vec<Warning>,
    ) -> Result<Gathered, Error> {
        let mut gathered = self.gather(state, &choice.id, &choice.key, warnings)?;
        for (vault, key) in &choice.merge_from {
            // Sequence numbers count per vault: those of the others are not kept.
            let mut other = state.clone();
            other.seen.clear();
            let found = self.gather(&mut other, vault, key, warnings)?;
            gathered.document.merge(&found.document);
        }
        Ok(gathered)
    }

    fn pin(&mut self, state: &mut SyncState, choice: &Choice) -> Result<(), Error> {
        state.vault = Some(choice.id.clone());
        state.generation = choice.generation;
        state.dismissed = choice.dismissed.clone();
        self.host.store_key(&choice.id, &choice.key)?;
        Ok(self.host.save_state(state)?)
    }

    /// Turns sync on with the passphrase: joins the existing vault or creates one, then runs the first round.
    /// Nothing is deleted by it.
    pub fn enable(&mut self, passphrase: &str, now_ms: u64) -> Result<Outcome, Error> {
        let mut state = self.host.load_state()?.unwrap_or_default();
        if state.is_enabled() {
            return Err(Error::AlreadyEnabled);
        }
        if state.device_id.is_empty() {
            state.device_id = new_device_id()?;
        }
        let choice = self.join_or_create(passphrase, &state)?;
        let mut report = Report::default();
        if !choice.dismissed.is_empty() {
            report.warnings.push(Warning::OtherVaults);
        }
        state.seen.clear();
        // Everything is downloaded before anything is saved, so that a failure leaves sync off.
        let gathered = self.gather_choice(&mut state, &choice, &mut report.warnings)?;
        // Left over from an earlier time: the first round joins without a base.
        self.host.delete_base()?;
        self.host.delete_replica()?;
        self.pin(&mut state, &choice)?;
        let answers = Deletions::default();
        self.finish(state, &choice.key, gathered, &answers, now_ms, report)
    }

    /// Chooses the vault again, after [`Warning::SmallerVault`].
    pub fn rechoose(
        &mut self,
        passphrase: &str,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Outcome, Error> {
        let (mut state, old) = self.enabled()?;
        let old_key = self.host.load_key(&old)?.ok_or(Error::KeyMissing)?;
        if let Some(pending) = self.record_local(&state, answers, now_ms)? {
            return Ok(Outcome::NeedsConfirmation(pending));
        }
        let listing = self.listing(&state.abandoned)?;
        let mut choice = choice(&listing, passphrase, &state)?;
        let changed = choice.id != old;
        if changed {
            state.seen.clear();
            // What is in the vault being left is merged even if the passphrase no longer opens it.
            if !choice.merge_from.iter().any(|(id, _)| *id == old) {
                choice.merge_from.push((old.clone(), old_key));
            }
        }
        let mut report = Report::default();
        let gathered = self.gather_choice(&mut state, &choice, &mut report.warnings)?;
        self.pin(&mut state, &choice)?;
        if changed {
            self.host.delete_key(&old)?;
        }
        self.finish(state, &choice.key, gathered, answers, now_ms, report)
    }

    /// Wraps the data key under a new passphrase. This does not revoke anyone's access; see [`Engine::reset`].
    pub fn change_passphrase(&mut self, old: &str, new: &str) -> Result<(), Error> {
        let (mut state, id) = self.enabled()?;
        let key = self.host.load_key(&id)?.ok_or(Error::KeyMissing)?;
        let found = self
            .read_vault(&id)?
            .ok_or(client_sync::Error::VaultMissing)?;
        let vault = found.vault?;
        if vault.is_rollback(state.generation) {
            return Err(Error::OldVault);
        }
        let next = vault.change_passphrase(old, new, &key)?;
        let bytes = next.to_json()?;
        let file = RemotePath::vault_file(&id)?;
        let condition = match &found.etag {
            Some(tag) => Condition::IfMatch(tag),
            None => Condition::Always,
        };
        match self.storage.put(&file, &bytes, condition) {
            Err(crate::StorageError::Precondition) => return Err(Error::Conflict),
            other => other?,
        }
        // The server may ignore the condition.
        let written = self.storage.get(&file, super::remote::MAX_VAULT_BYTES)?;
        if written.bytes != bytes {
            return Err(Error::Conflict);
        }
        state.generation = next.generation();
        Ok(self.host.save_state(&state)?)
    }

    /// For a leaked key or passphrase: a new vault with a new key under a new passphrase. The vaults there are
    /// abandoned, not deleted. The next [`Engine::sync`] uploads; every other device turns sync off with
    /// `abandon` and on again, and the user deletes the old folder.
    pub fn reset(&mut self, new: &str) -> Result<(), Error> {
        let (mut state, old) = self.enabled()?;
        let mut left: BTreeSet<String> = self.vault_ids()?.into_iter().collect();
        left.insert(old.clone());
        if let Some(Ok(vault)) = self.read_vault(&old)?.map(|found| found.vault) {
            if vault.open(new).is_ok() {
                return Err(Error::SamePassphrase);
            }
        }
        let (vault, key) = Vault::create(new)?;
        self.write_vault(&vault)?;
        state.abandoned.append(&mut left);
        state.seen.clear();
        let choice = Choice {
            id: vault.vault_id().to_string(),
            generation: vault.generation(),
            key,
            merge_from: Vec::new(),
            dismissed: BTreeSet::new(),
        };
        self.pin(&mut state, &choice)?;
        Ok(self.host.delete_key(&old)?)
    }
}
