//! The operations that choose, create or rewrap a vault. The passphrase is only used here.

use std::collections::BTreeSet;

use client_sync::{choose_vault, new_device_id, DataKey, Vault};

use super::remote::{FoundVault, Gathered, MAX_VAULTS};
use super::round::Round;
use super::{Deletions, Engine, Outcome, RefusedFile, Report, Warning};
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
    /// Smaller vaults the passphrase did not open. Ones that could not be read are not among them.
    dismissed: BTreeSet<String>,
}

fn choice(listing: &Listing, passphrase: &str, state: &SyncState) -> Result<Choice, Error> {
    let pinned = state.vault.as_deref();
    let chosen = choose_vault(&listing.vaults, passphrase, pinned, &state.abandoned)?;
    let id = chosen.vault.vault_id().to_string();
    let wrong = client_sync::Error::WrongPassphrase;
    let dismissed = chosen
        .unopened
        .iter()
        .filter(|(vault, error)| *error == wrong && vault.vault_id() < id.as_str())
        .map(|(vault, _)| vault.vault_id().to_string())
        .collect();
    Ok(Choice {
        generation: chosen.vault.generation(),
        key: chosen.key,
        merge_from: chosen
            .merge_from
            .into_iter()
            .map(|(vault, key)| (vault.vault_id().to_string(), key))
            .collect(),
        dismissed,
        id,
    })
}

/// The smallest vault other than `old` that the new passphrase of a reset opens: one another device's reset
/// made, or one left by a reset that was interrupted here.
fn successor(
    listing: &Listing,
    new: &str,
    state: &SyncState,
    old: &str,
) -> Result<Option<Choice>, Error> {
    let other = |v: &&Vault| v.vault_id() != old && !state.merged.contains(v.vault_id());
    for vault in listing.vaults.iter().filter(other) {
        let Ok(key) = vault.open(new) else {
            continue;
        };
        // An older vault of this passphrase may be one that leaked.
        if state.dismissed.contains(vault.vault_id()) {
            return Err(Error::SamePassphrase);
        }
        return Ok(Some(Choice {
            id: vault.vault_id().to_string(),
            generation: vault.generation(),
            key,
            merge_from: Vec::new(),
            dismissed: state.dismissed.clone(),
        }));
    }
    Ok(None)
}

/// Why a vault that is not read again was not read whole: the server answered with an error for a file. A file
/// that does not open is not such a reason.
fn refusal(vault: &str, warning: &Warning) -> Option<RefusedFile> {
    match warning {
        Warning::UnreadableFile {
            device,
            reason: Error::Storage(error),
        } => Some(RefusedFile {
            vault: vault.to_string(),
            device: device.clone(),
            error: *error,
        }),
        _ => None,
    }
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
        &mut self,
        state: &mut SyncState,
        choice: &Choice,
        warnings: &mut Vec<Warning>,
    ) -> Result<Gathered, Error> {
        self.refused.clear();
        let mut gathered = self.gather(state, &choice.id, &choice.key, warnings)?;
        for (vault, key) in &choice.merge_from {
            // Sequence numbers count per vault: those of the others are not kept.
            let mut other = state.clone();
            other.seen.clear();
            let mut skipped = Vec::new();
            let found = self.gather(&mut other, vault, key, &mut skipped)?;
            let unconfirmed = skipped
                .iter()
                .filter_map(|warning| refusal(vault, warning))
                .filter(|file| !self.leaving.contains(file));
            self.refused.extend(unconfirmed);
            warnings.append(&mut skipped);
            gathered.document.merge(&found.document);
        }
        // All vaults are read first, so that the user is asked about every file at once.
        match self.refused.first() {
            Some(file) => Err(Error::Storage(file.error)),
            None => Ok(gathered),
        }
    }

    fn pin(&mut self, state: &mut SyncState, choice: &Choice) -> Result<(), Error> {
        state.generation = if state.vault.as_deref() == Some(choice.id.as_str()) {
            state.generation.max(choice.generation)
        } else {
            choice.generation
        };
        state.vault = Some(choice.id.clone());
        state.dismissed = choice.dismissed.clone();
        let merged = choice.merge_from.iter().map(|(id, _)| id.clone());
        state.merged.extend(merged);
        self.host.store_key(&choice.id, &choice.key)?;
        Ok(self.host.save_state(state)?)
    }

    /// Turns sync on with the passphrase: joins the existing vault or creates one, then runs the first round.
    /// Nothing is deleted by it. An error means sync is still off; a first round that fails after it was turned
    /// on is [`Warning::FirstRoundFailed`].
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
        self.keep(&state.device_id, &gathered.document)?;
        self.pin(&mut state, &choice)?;
        let mut warnings = report.warnings.clone();
        let round = self.finish(Round {
            state,
            key: &choice.key,
            gathered,
            answers: &Deletions::default(),
            now_ms,
            report,
            first: true,
        });
        Ok(round.unwrap_or_else(|error| {
            warnings.push(Warning::FirstRoundFailed(error));
            Outcome::Done(Report {
                warnings,
                ..Report::default()
            })
        }))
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
        self.keep(&state.device_id, &gathered.document)?;
        self.pin(&mut state, &choice)?;
        let outcome = self.finish(Round {
            state,
            key: &choice.key,
            gathered,
            answers,
            now_ms,
            report,
            first: false,
        });
        // Last: what only this key opens has been saved by now.
        if changed {
            self.host.delete_key(&old)?;
        }
        outcome
    }

    /// That this storage holds the pinned vault and it can be read, for a change of the account. Writes nothing.
    pub fn check_pinned_vault(&mut self) -> Result<(), Error> {
        let (state, id) = self.enabled()?;
        let found = self
            .read_vault(&id)?
            .ok_or(client_sync::Error::VaultMissing)?;
        if found.vault?.is_rollback(state.generation) {
            return Err(Error::OldVault);
        }
        Ok(())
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

    /// For a leaked key or passphrase: a new vault with a new key under a new passphrase. The vault used until
    /// now, and every vault merged into it, is abandoned, not deleted. The next [`Engine::sync`] uploads; every other device turns sync off with
    /// `abandon` and on again, and the user deletes the old folder.
    ///
    /// When the new passphrase already opens another vault, another device has reset (or this call was
    /// interrupted): that vault is joined instead of making one. A reset elsewhere under a different passphrase
    /// cannot be told apart from any other vault; the device with the larger one gets
    /// [`Warning::SmallerVault`].
    pub fn reset(&mut self, new: &str) -> Result<(), Error> {
        let (mut state, old) = self.enabled()?;
        let listing = self.listing(&state.abandoned)?;
        // The passphrase of the current vault or of one merged into it may be the one that leaked.
        let leaving = |v: &&Vault| v.vault_id() == old || state.merged.contains(v.vault_id());
        let mut left = listing.vaults.iter().filter(leaving);
        if left.any(|vault| vault.open(new).is_ok()) {
            return Err(Error::SamePassphrase);
        }
        let choice = match successor(&listing, new, &state, &old)? {
            Some(choice) => choice,
            None => {
                let (vault, _) = Vault::create(new)?;
                self.write_vault(&vault)?;
                // Another device may have reset at the same time: all take the smallest.
                let listing = self.listing(&state.abandoned)?;
                successor(&listing, new, &state, &old)?.ok_or(client_sync::Error::VaultMissing)?
            }
        };
        state.abandoned.append(&mut state.merged);
        state.abandoned.insert(old.clone());
        state.seen.clear();
        self.pin(&mut state, &choice)?;
        Ok(self.host.delete_key(&old)?)
    }
}
