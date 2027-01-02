//! What `sync_status` answers: codes, identifiers and the names of the items asked about (`labels`); a window words
//! them (`view.sync_page`). No password, passphrase or key, and no address beyond what names a server or a host.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use client_sync::Error as SyncError;
use client_sync_webdav::{
    Confirmation, Error, HostError, Outcome, RefusedFile, StorageError, Warning,
};
use serde_json::{json, Value};

use super::labels::{shown_address, Label};
use super::{now_ms, Account, Shared};

/// Why a command or a round failed, as a fixed code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Failure(pub(super) &'static str);

impl From<StorageError> for Failure {
    fn from(error: StorageError) -> Self {
        Failure(match error {
            StorageError::Address => "address",
            StorageError::Auth => "auth",
            StorageError::Forbidden => "forbidden",
            StorageError::Certificate => "certificate",
            StorageError::Redirect => "redirect",
            StorageError::Network => "network",
            StorageError::Timeout => "timeout",
            _ => "storage",
        })
    }
}

impl From<HostError> for Failure {
    fn from(_: HostError) -> Self {
        Failure("host")
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Failure(match error {
            Error::Storage(error) => return error.into(),
            Error::Host(error) => return error.into(),
            Error::Sync(SyncError::WrongPassphrase) => "wrong_passphrase",
            Error::Sync(SyncError::PassphraseTooShort | SyncError::EmptyPassphrase) => {
                "passphrase_too_short"
            }
            Error::Sync(SyncError::VaultMissing) => "vault_missing",
            Error::Sync(SyncError::UnsupportedVersion) => "unsupported_version",
            Error::Sync(_) => "vault",
            Error::NotEnabled => "not_enabled",
            Error::AlreadyEnabled => "already_enabled",
            Error::KeyMissing => "key_missing",
            Error::OldVault => "old_vault",
            Error::Conflict => "conflict",
            Error::SamePassphrase => "same_passphrase",
            Error::TooManyVaults => "too_many_vaults",
        })
    }
}

#[derive(Default)]
pub(super) struct Status {
    pub(super) enabled: bool,
    pub(super) account: Option<Account>,
    pub(super) running: bool,
    pub(super) pending: Option<Confirmation>,
    pub(super) lost: Vec<String>,
    /// By identifier, those of `pending`, `lost` and rejected rules.
    pub(super) items: BTreeMap<String, Label>,
    pub(super) warnings: Vec<Warning>,
    pub(super) refused: Vec<RefusedFile>,
    pub(super) error: Option<&'static str>,
    pub(super) last_success_ms: Option<u64>,
    /// Goes up when sync changed the configuration.
    pub(super) revision: u64,
}

impl Status {
    /// The records the status asks or tells about.
    pub(super) fn named(&self) -> BTreeSet<String> {
        let pending = self.pending.iter().flat_map(|pending| &pending.ids);
        let rejected = self.warnings.iter().filter_map(|warning| match warning {
            Warning::RejectedRules { ids } => Some(ids),
            _ => None,
        });
        let ids = pending.chain(&self.lost).chain(rejected.flatten());
        ids.cloned().collect()
    }

    pub(super) fn json(&self) -> Value {
        let account = self.account.as_ref();
        let pending = self.pending.as_ref().map(confirmation);
        let refused: Vec<Value> = self.refused.iter().map(refused_file).collect();
        json!({
            "enabled": self.enabled,
            "url": account.map(|account| shown_address(&account.url)),
            "username": account.map(|account| &account.username),
            "running": self.running,
            "pendingDeletions": pending,
            "lost": self.lost,
            "items": self.items,
            "warnings": self.warnings.iter().map(warning).collect::<Vec<Value>>(),
            "refused": refused,
            "error": self.error,
            "lastSuccessMs": self.last_success_ms,
            "revision": self.revision,
        })
    }
}

fn confirmation(pending: &Confirmation) -> Value {
    let kinds: Vec<Value> = pending
        .kinds
        .iter()
        .map(|kind| {
            json!({
                "kind": kind.deletion.kind,
                "deleted": kind.deletion.deleted,
                "live": kind.deletion.live,
                "ids": kind.ids,
            })
        })
        .collect();
    json!({ "kinds": kinds })
}

fn refused_file(file: &RefusedFile) -> Value {
    json!({ "vault": file.vault, "device": file.device, "error": Failure::from(file.error).0 })
}

fn warning(warning: &Warning) -> Value {
    let code = |code: &str| json!({ "code": code });
    let failed = |code: &str, error: Failure| json!({ "code": code, "error": error.0 });
    match warning {
        Warning::UnreadableFile { device, reason } => {
            json!({ "code": "unreadable_file", "device": device, "error": Failure::from(*reason).0 })
        }
        Warning::OwnFileRefused(error) => failed("own_file_refused", (*error).into()),
        Warning::Rollback { device } => json!({ "code": "rollback", "device": device }),
        Warning::OldVault => code("old_vault"),
        Warning::UnreadableVault => code("unreadable_vault"),
        Warning::SmallerVault => code("smaller_vault"),
        Warning::OtherVaults => code("other_vaults"),
        Warning::UploadFailed(error) => failed("upload_failed", (*error).into()),
        Warning::FirstRoundFailed(error) => failed("first_round_failed", (*error).into()),
        Warning::RejectedRules { ids } => json!({ "code": "rejected_rules", "ids": ids }),
        Warning::Clock(clock) => {
            json!({ "code": "clock", "device": clock.device, "aheadMs": clock.ahead_ms })
        }
    }
}

impl Shared {
    /// Keeps what a round said and plans the next one. A round that did only part counts as failed.
    pub(super) fn finish(
        &mut self,
        outcome: Result<Outcome, Failure>,
        now: Instant,
    ) -> Result<(), Failure> {
        // Turned off while the round ran.
        if !self.status.enabled {
            return outcome.map(drop);
        }
        let failure = match outcome {
            Ok(Outcome::Done(report)) => {
                let partial = report.warnings.iter().find_map(|warning| match warning {
                    Warning::UploadFailed(error) | Warning::FirstRoundFailed(error) => {
                        Some(Failure::from(*error).0)
                    }
                    // This device's file was not written.
                    Warning::OwnFileRefused(error) => Some(Failure::from(*error).0),
                    _ => None,
                });
                self.status.pending = None;
                self.status.lost = report.lost_to_deletion;
                self.status.warnings = report.warnings;
                self.status.error = partial;
                if partial.is_none() {
                    self.status.last_success_ms = Some(now_ms());
                    self.schedule.succeeded(now);
                } else {
                    self.schedule.failed(now);
                }
                return Ok(());
            }
            // Nothing is sent until the user answers.
            Ok(Outcome::NeedsConfirmation(pending)) => {
                self.status.pending = Some(pending);
                self.status.error = None;
                self.schedule.succeeded(now);
                return Ok(());
            }
            Err(failure) => failure,
        };
        self.status.error = Some(failure.0);
        self.schedule.failed(now);
        Err(failure)
    }
}
