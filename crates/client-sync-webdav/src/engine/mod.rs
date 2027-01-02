//! The operations of sync. [`Engine`] holds nothing between calls: everything is read from the [`LocalStore`] and
//! the [`Storage`] and saved in the order the design requires.

mod remote;
mod round;
mod vaults;

use std::collections::BTreeSet;

use client_sync::{ClockWarning, KindDeletion};

use crate::{Error, LocalStore, Storage, StorageError, SyncState};
use round::Round;

/// The user's answers about mass deletions, taken from a [`Confirmation`]. An answer only covers the items it
/// names, and some may be confirmed and others declined: if more would be deleted by now, the user is asked
/// again. Pass them for one call.
#[derive(Debug, Clone, Default)]
pub struct Deletions {
    /// Delete these everywhere.
    pub confirmed: BTreeSet<String>,
    /// Keep these: they are put back from the replica and no tombstone is written. An identifier in both sets
    /// is kept.
    pub declined: BTreeSet<String>,
}

/// Local deletions that need the user's agreement. Nothing has been merged or applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    pub kinds: Vec<KindConfirmation>,
    /// Those of all kinds. Each goes back in [`Deletions::confirmed`] or [`Deletions::declined`].
    pub ids: BTreeSet<String>,
}

/// The deletions of one kind that need the user's agreement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindConfirmation {
    pub deletion: KindDeletion,
    pub ids: BTreeSet<String>,
}

/// Something to tell the user. None of it stops the round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// A device's file was skipped.
    UnreadableFile {
        device: String,
        reason: Error,
    },
    /// The server answered with an error for this device's own file, so it was not written: what changed here
    /// has not reached the other devices. It is written once the file can be read.
    OwnFileRefused(StorageError),
    /// The storage returned an older file of this device than seen before.
    Rollback {
        device: String,
    },
    /// The storage returned an older `vault.json` than seen before.
    OldVault,
    /// The pinned `vault.json` cannot be read, perhaps written by a newer version.
    UnreadableVault,
    /// A vault that should replace the pinned one: ask for the passphrase and call [`Engine::rechoose`].
    SmallerVault,
    /// There are vaults the passphrase does not open; devices using them do not sync with this one.
    OtherVaults,
    /// [`Engine::enable`] turned sync on, but this device's file could not be written yet: a later
    /// [`Engine::sync`] writes it.
    UploadFailed(Error),
    /// [`Engine::enable`] turned sync on, but its first round did not finish: a later [`Engine::sync`] does.
    FirstRoundFailed(Error),
    Clock(ClockWarning),
    /// Synced rules this device did not apply: it refuses them. The others are applied. They are tried again
    /// every round, and stay as they are on the other devices.
    RejectedRules {
        ids: Vec<String>,
    },
}

/// What a finished round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Items deleted elsewhere that this device still has and was not asked about. To delete one the host
    /// removes it locally; to keep it, call [`Engine::keep_lost`]. Then sync again.
    pub lost_to_deletion: Vec<String>,
    /// The records the configuration reflects after the round.
    pub applied: usize,
    /// Whether this device's file was written.
    pub uploaded: bool,
    pub warnings: Vec<Warning>,
}

/// A device file of a vault that is not read again for which the server answered with an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedFile {
    pub vault: String,
    pub device: String,
    pub error: StorageError,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done(Report),
    NeedsConfirmation(Confirmation),
}

pub struct Engine<'a> {
    storage: &'a dyn Storage,
    host: &'a mut dyn LocalStore,
    /// Files the user agreed to leave behind.
    leaving: Vec<RefusedFile>,
    /// Those that stopped the last operation.
    refused: Vec<RefusedFile>,
}

impl<'a> Engine<'a> {
    pub fn new(storage: &'a dyn Storage, host: &'a mut dyn LocalStore) -> Self {
        Engine {
            storage,
            host,
            leaving: Vec::new(),
            refused: Vec::new(),
        }
    }

    /// Lets [`Engine::enable`] and [`Engine::rechoose`] go on although the server answers with an error for
    /// these files of vaults that are not read again; what only they hold is left behind. Pass what
    /// [`Engine::refused_files`] listed, and only when the user says so, after the errors have turned out to be
    /// permanent. Only the same file with the same error is left: another file, or the same one failing in
    /// another way (a `429` or `5xx` where a `403` was confirmed), stops the operation and is listed again.
    pub fn leaving_refused_files(mut self, files: Vec<RefusedFile>) -> Self {
        self.leaving = files;
        self
    }

    /// The files that made the last [`Engine::enable`] or [`Engine::rechoose`] fail with their error.
    pub fn refused_files(&self) -> &[RefusedFile] {
        &self.refused
    }

    /// The state and pinned vault of a device with sync on.
    fn enabled(&mut self) -> Result<(SyncState, String), Error> {
        let state = self.host.load_state()?.unwrap_or_default();
        let vault = state.vault.clone().ok_or(Error::NotEnabled)?;
        Ok((state, vault))
    }

    /// One sync round. `now_ms` is the wall clock in milliseconds since 1970.
    pub fn sync(&mut self, answers: &Deletions, now_ms: u64) -> Result<Outcome, Error> {
        let (mut state, vault) = self.enabled()?;
        let key = self.host.load_key(&vault)?.ok_or(Error::KeyMissing)?;
        // Recorded before the network is used, so that the change keeps its time if the round fails.
        if let Some(pending) = self.record_local(&state, answers, now_ms)? {
            return Ok(Outcome::NeedsConfirmation(pending));
        }
        let mut report = Report::default();
        self.check_vaults(&state, &vault, &mut report.warnings)?;
        let gathered = self.gather(&mut state, &vault, &key, &mut report.warnings)?;
        self.finish(Round {
            state,
            key: &key,
            gathered,
            answers,
            now_ms,
            report,
            first: false,
        })
    }

    /// Records what the user changed, without using the network. Call it at startup and on every change.
    /// Declined deletions are put back right away.
    pub fn note_local_change(
        &mut self,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Option<Confirmation>, Error> {
        let (state, _) = self.enabled()?;
        self.record_local(&state, answers, now_ms)
    }

    /// The user keeps these items of [`Report::lost_to_deletion`]; the next round adds them again.
    pub fn keep_lost(&mut self, ids: &[String]) -> Result<(), Error> {
        self.enabled()?;
        let (Some((replica, _)), Some(mut base)) =
            (self.host.load_replica()?, self.host.load_base()?)
        else {
            return Ok(());
        };
        base.keep_lost(&replica, ids, &self.host.managed());
        Ok(self.host.save_base(&base)?)
    }

    /// Turns sync off on this device; the storage is not touched. `abandon` is for leaving a vault whose key or
    /// passphrase leaked, after a reset on another device: it is never used again.
    pub fn disable(&mut self, abandon: bool) -> Result<(), Error> {
        let (mut state, vault) = self.enabled()?;
        // The key first: if this is interrupted sync is still on, and turning it off again removes the rest.
        self.host.delete_key(&vault)?;
        state.vault = None;
        state.seen.clear();
        state.dismissed.clear();
        state.generation = 0;
        if abandon {
            state.abandoned.append(&mut state.merged);
            state.abandoned.insert(vault.clone());
        }
        self.host.save_state(&state)?;
        self.host.delete_base()?;
        Ok(self.host.delete_replica()?)
    }
}
