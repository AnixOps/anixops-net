//! The `sync_*` commands. Each answers the status (`sync_status`), or `sync.<code>`; no answer and no error quotes
//! an argument.

use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

use client_sync_webdav::{Deletions, Engine, Outcome, RefusedFile, Warning};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use super::status::{Failure, Status};
use super::{lock, now_ms, read_account, Account, Commands, Host, SyncService, ACCOUNT_FILE};

type Command = fn(&SyncService, &dyn Host, Value) -> Result<(), Failure>;

impl Commands for SyncService {
    fn invoke(&self, host: &dyn Host, command: &str, args: Value) -> Option<Result<Value, String>> {
        let run: Command = match command {
            "sync_status" => return Some(Ok(self.shared().status.json())),
            "sync_enable" => Self::enable,
            "sync_now" => Self::sync_now,
            "sync_answer_deletions" => Self::answer_deletions,
            "sync_keep_lost" => Self::keep_lost,
            "sync_rechoose" => Self::rechoose,
            "sync_change_passphrase" => Self::change_passphrase,
            "sync_change_account" => Self::change_account,
            "sync_reset" => Self::reset,
            "sync_disable" => Self::disable,
            _ => return None,
        };
        let _one = lock(&self.commands);
        let result = run(self, host, args);
        // The worker waits while sync is off.
        self.wake.notify_all();
        Some(match result {
            Ok(()) => Ok(self.shared().status.json()),
            Err(failure) => Err(format!("sync.{}", failure.0)),
        })
    }

    fn stop(&self) {
        self.shared().stop = true;
        self.wake.notify_all();
    }
}

fn write_account(host: &dyn Host, account: &Account) -> Result<(), Failure> {
    let bytes = serde_json::to_vec(account).map_err(|_| Failure("host"))?;
    host.write_file(ACCOUNT_FILE, &bytes)
        .map_err(|_| Failure("host"))
}

/// Serde's message can quote a value, and these hold passwords.
fn arguments<T: DeserializeOwned>(args: Value) -> Result<T, Failure> {
    serde_json::from_value(args).map_err(|_| Failure("arguments"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Enable {
    url: String,
    username: String,
    password: String,
    passphrase: String,
    /// Go on without the files listed in `refused`.
    #[serde(default)]
    leave_refused: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answers {
    confirm: Vec<String>,
    decline: Vec<String>,
}

impl Answers {
    fn deletions(self) -> Deletions {
        Deletions {
            confirmed: self.confirm.into_iter().collect(),
            declined: self.decline.into_iter().collect(),
        }
    }
}

#[derive(Deserialize)]
struct KeepLost {
    ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rechoose {
    passphrase: String,
    #[serde(default)]
    confirm: Vec<String>,
    #[serde(default)]
    decline: Vec<String>,
    #[serde(default)]
    leave_refused: bool,
}

#[derive(Deserialize)]
struct ChangeAccount {
    /// Left out: the address as it is.
    url: Option<String>,
    /// Left out: the user name as it is.
    username: Option<String>,
    /// Always given, so that a saved password is never sent to another address.
    password: String,
}

#[derive(Deserialize)]
struct Passphrases {
    old: String,
    new: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reset {
    passphrase: String,
    /// Reset although some of the data on the server cannot be read and would be left behind.
    #[serde(default)]
    leave_unreadable: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Disable {
    /// The key or passphrase leaked: never use this vault again.
    abandon: bool,
}

impl SyncService {
    fn require_enabled(&self) -> Result<(), Failure> {
        if self.shared().status.enabled {
            Ok(())
        } else {
            Err(Failure("not_enabled"))
        }
    }

    fn leaving(&self, leave_refused: bool) -> Vec<RefusedFile> {
        if leave_refused {
            self.shared().status.refused.clone()
        } else {
            Vec::new()
        }
    }

    fn save_account(
        &self,
        host: &dyn Host,
        account: &Account,
        password: &str,
    ) -> Result<(), Failure> {
        // An address that is not accepted is refused before anything is saved.
        self.storage(host, account, password)?;
        // The account first: a password is never saved without the file that says to remove it.
        write_account(host, account)?;
        Ok(lock(&self.keys).store_password(password)?)
    }

    fn forget_account(&self, host: &dyn Host) -> Result<(), Failure> {
        lock(&self.keys).delete_password()?;
        match host.remove_file(ACCOUNT_FILE) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(Failure("host")),
            _ => Ok(()),
        }
    }

    /// Finishes what an interrupted turning on or off left behind: an account, and its password, while sync is off.
    /// When the password cannot be removed now, as with a locked key store, the account stays for the next time.
    pub fn finish_turning_off(&self, host: &dyn Host) {
        let _one = lock(&self.commands);
        let left = {
            let shared = self.shared();
            !shared.status.enabled && shared.status.account.is_some()
        };
        if left && self.forget_account(host).is_ok() {
            self.shared().status.account = None;
        }
    }

    fn enable(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let request: Enable = arguments(args)?;
        if self.shared().status.enabled {
            return Err(Failure("already_enabled"));
        }
        let account = Account {
            url: request.url,
            username: request.username,
        };
        let leaving = self.leaving(request.leave_refused);
        let mut panicked = false;
        let outcome = self
            .save_account(host, &account, &request.password)
            .and_then(|()| {
                self.tracking(host, || {
                    let enabling = catch_unwind(AssertUnwindSafe(|| {
                        self.online(host, leaving, |engine| {
                            Ok(engine.enable(&request.passphrase, now_ms())?)
                        })
                    }));
                    enabling.unwrap_or_else(|_| {
                        panicked = true;
                        self.shared().status.running = false;
                        Err(Failure("host"))
                    })
                })
            });
        match outcome {
            Ok(outcome) => {
                let mut shared = self.shared();
                shared.status.enabled = true;
                shared.status.account = Some(account);
                shared.status.refused.clear();
                // A failed first round is in the status; sync is on.
                let _ = shared.finish(Ok(outcome), Instant::now());
                drop(shared);
                self.describe(host);
                Ok(())
            }
            Err(failure) => {
                // A panic can come after the engine saved that sync is on: the saved state says which it is.
                if panicked {
                    self.load(host);
                    let mut shared = self.shared();
                    if shared.status.enabled {
                        return shared.finish(Err(failure), Instant::now());
                    }
                }
                // Sync is off.
                if self.forget_account(host).is_ok() {
                    self.shared().status.account = None;
                }
                Err(failure)
            }
        }
    }

    fn sync_now(&self, host: &dyn Host, _: Value) -> Result<(), Failure> {
        self.require_enabled()?;
        self.round(host, &Deletions::default())
    }

    fn answer_deletions(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let answers: Answers = arguments(args)?;
        self.require_enabled()?;
        self.round(host, &answers.deletions())
    }

    fn keep_lost(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let KeepLost { ids } = arguments(args)?;
        self.require_enabled()?;
        self.offline(host, |engine| Ok(engine.keep_lost(&ids)?))?;
        self.round(host, &Deletions::default())
    }

    fn rechoose(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let request: Rechoose = arguments(args)?;
        self.require_enabled()?;
        let answers = Answers {
            confirm: request.confirm,
            decline: request.decline,
        }
        .deletions();
        let leaving = self.leaving(request.leave_refused);
        // A wrong passphrase here says nothing about the background rounds, so a failure is only answered.
        let outcome: Result<Outcome, Failure> = self.tracking(host, || {
            self.online(host, leaving, |engine| {
                Ok(engine.rechoose(&request.passphrase, &answers, now_ms())?)
            })
        });
        let outcome = outcome.inspect_err(|_| self.recheck_pending(host))?;
        let mut shared = self.shared();
        shared.status.refused.clear();
        let result = shared.finish(Ok(outcome), Instant::now());
        drop(shared);
        self.describe(host);
        result
    }

    /// Takes a new WebDAV password, and optionally another address or user name, while sync stays on: the key,
    /// the replica and the base are kept. It is taken only when this device's vault is found with it.
    fn change_account(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let request: ChangeAccount = arguments(args)?;
        self.require_enabled()?;
        // Needed only for what the request leaves out, so a lost or damaged account file can be given whole.
        let old = read_account(host).ok().flatten();
        let url = request
            .url
            .or_else(|| old.as_ref().map(|old| old.url.clone()));
        let username = request
            .username
            .or_else(|| old.as_ref().map(|old| old.username.clone()));
        let (Some(url), Some(username)) = (url, username) else {
            return Err(Failure("account"));
        };
        let account = Account { url, username };
        self.replace_account(host, old.as_ref(), &account, &request.password)?;
        {
            let mut shared = self.shared();
            shared.status.account = Some(account);
            shared.status.refused.clear();
        }
        // The new account is saved; a failure shows in the status and is tried again.
        let _ = self.round(host, &Deletions::default());
        Ok(())
    }

    /// Holds the key store throughout, so that no round runs in between. The saved password is removed before the
    /// account file changes, so that even a killed process never leaves one password beside the other's address.
    fn replace_account(
        &self,
        host: &dyn Host,
        old: Option<&Account>,
        new: &Account,
        password: &str,
    ) -> Result<(), Failure> {
        let storage = self.storage(host, new, password)?;
        let mut keys = lock(&self.keys);
        {
            let mut device = host.device(&mut **keys);
            Engine::new(storage.as_ref(), device.local()).check_pinned_vault()?;
        }
        // `None` also for one that cannot be read: the new one replaces it, as the user asked.
        let previous = keys.load_password()?;
        keys.delete_password()?;
        let saved = write_account(host, new).and_then(|()| Ok(keys.store_password(password)?));
        if saved.is_err() {
            // Back to how it was. Where that cannot be done, without the account file nothing is sent.
            let restored = keys.delete_password().is_ok()
                && old.is_some_and(|old| write_account(host, old).is_ok());
            if !restored {
                let _ = host.remove_file(ACCOUNT_FILE);
            } else if let Some(previous) = previous {
                let _ = keys.store_password(&previous);
            }
        }
        saved
    }

    fn change_passphrase(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let Passphrases { old, new } = arguments(args)?;
        self.require_enabled()?;
        self.online(host, Vec::new(), |engine| {
            Ok(engine.change_passphrase(&old, &new)?)
        })
    }

    /// Syncs first, so that what only the old vault holds is here before it is abandoned.
    fn reset(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let request: Reset = arguments(args)?;
        self.require_enabled()?;
        let synced = self.round(host, &Deletions::default());
        {
            let shared = self.shared();
            if shared.status.pending.is_some() {
                return Err(Failure("needs_confirmation"));
            }
            synced?;
            if !request.leave_unreadable && unread(&shared.status) {
                return Err(Failure("unreadable_files"));
            }
        }
        self.online(host, Vec::new(), |engine| {
            Ok(engine.reset(&request.passphrase)?)
        })?;
        // What was refused is of the vault left behind.
        self.shared().status.refused.clear();
        // The new vault is filled; a failure shows in the status and is tried again.
        let _ = self.round(host, &Deletions::default());
        Ok(())
    }

    /// Removes a saved state that cannot be read, which no other command gets past; whether there was one.
    fn discard_damaged(&self, host: &dyn Host) -> Result<bool, Failure> {
        let mut keys = lock(&self.keys);
        let discarded = host.device(&mut **keys).discard_damaged_state()?;
        Ok(discarded)
    }

    /// Also finishes a turning off that could not remove the account.
    fn disable(&self, host: &dyn Host, args: Value) -> Result<(), Failure> {
        let Disable { abandon } = arguments(args)?;
        if self.shared().status.enabled {
            if !self.discard_damaged(host)? {
                match self.offline(host, |engine| Ok(engine.disable(abandon)?)) {
                    Err(failure) if failure.0 != "not_enabled" => return Err(failure),
                    _ => {}
                }
            }
            let mut shared = self.shared();
            shared.status = Status {
                revision: shared.status.revision,
                ..Status::default()
            };
            shared.schedule = Default::default();
        }
        *lock(&self.seen) = None;
        self.forget_account(host)?;
        // With sync already off, the status still named the account that was left behind.
        self.shared().status.account = None;
        Ok(())
    }
}

/// Whether the last round could not read something that a reset would leave behind.
fn unread(status: &Status) -> bool {
    status.warnings.iter().any(|warning| {
        matches!(
            warning,
            Warning::UnreadableFile { .. } | Warning::OwnFileRefused(_)
        )
    })
}
