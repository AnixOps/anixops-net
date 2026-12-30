//! The `sync_*` commands. Each answers the status (`sync_status`), or `sync.<code>`; no answer and no error quotes
//! an argument.

use std::fs;
use std::io;
use std::time::Instant;

use client_sync_webdav::{Deletions, Outcome, RefusedFile, Warning};
use desktop_mitm::sessions::now_ms;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use super::status::{Failure, Status};
use super::{lock, Account, Client, SyncCommands, SyncService, ACCOUNT_FILE};

type Command = fn(&SyncService, &Client, Value) -> Result<(), Failure>;

impl SyncCommands for SyncService {
    fn invoke(&self, client: &Client, command: &str, args: Value) -> Option<Result<Value, String>> {
        let run: Command = match command {
            "sync_status" => return Some(Ok(self.shared().status.json())),
            "sync_enable" => Self::enable,
            "sync_now" => Self::sync_now,
            "sync_answer_deletions" => Self::answer_deletions,
            "sync_keep_lost" => Self::keep_lost,
            "sync_rechoose" => Self::rechoose,
            "sync_change_passphrase" => Self::change_passphrase,
            "sync_reset" => Self::reset,
            "sync_disable" => Self::disable,
            _ => return None,
        };
        let _one = lock(&self.commands);
        let result = run(self, client, args);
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
        client: &Client,
        account: &Account,
        password: &str,
    ) -> Result<(), Failure> {
        // An address that is not accepted is refused before anything is saved.
        self.storage(client, account, password)?;
        lock(&self.keys).store_password(password)?;
        let store = client.backend().store();
        let bytes = serde_json::to_vec(account).map_err(|_| Failure("host"))?;
        store
            .write_file(ACCOUNT_FILE, &bytes)
            .map_err(|_| Failure("host"))
    }

    fn forget_account(&self, client: &Client) -> Result<(), Failure> {
        lock(&self.keys).delete_password()?;
        let store = client.backend().store();
        match fs::remove_file(store.dir().join(ACCOUNT_FILE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(Failure("host")),
            _ => Ok(()),
        }
    }

    fn enable(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let request: Enable = arguments(args)?;
        if self.shared().status.enabled {
            return Err(Failure("already_enabled"));
        }
        let account = Account {
            url: request.url,
            username: request.username,
        };
        let leaving = self.leaving(request.leave_refused);
        let outcome = self
            .save_account(client, &account, &request.password)
            .and_then(|()| {
                self.tracking(client, || {
                    self.online(client, leaving, |engine| {
                        Ok(engine.enable(&request.passphrase, now_ms())?)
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
                Ok(())
            }
            // An error means sync is still off.
            Err(failure) => {
                let _ = self.forget_account(client);
                Err(failure)
            }
        }
    }

    fn sync_now(&self, client: &Client, _: Value) -> Result<(), Failure> {
        self.require_enabled()?;
        self.round(client, &Deletions::default())
    }

    fn answer_deletions(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let answers: Answers = arguments(args)?;
        self.require_enabled()?;
        self.round(client, &answers.deletions())
    }

    fn keep_lost(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let KeepLost { ids } = arguments(args)?;
        self.require_enabled()?;
        self.offline(client, |engine| Ok(engine.keep_lost(&ids)?))?;
        self.round(client, &Deletions::default())
    }

    fn rechoose(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let request: Rechoose = arguments(args)?;
        self.require_enabled()?;
        let answers = Answers {
            confirm: request.confirm,
            decline: request.decline,
        }
        .deletions();
        let leaving = self.leaving(request.leave_refused);
        // A wrong passphrase here says nothing about the background rounds, so a failure is only answered.
        let outcome: Result<Outcome, Failure> = self.tracking(client, || {
            self.online(client, leaving, |engine| {
                Ok(engine.rechoose(&request.passphrase, &answers, now_ms())?)
            })
        });
        let outcome = outcome.inspect_err(|_| self.recheck_pending(client))?;
        let mut shared = self.shared();
        shared.status.refused.clear();
        shared.finish(Ok(outcome), Instant::now())
    }

    fn change_passphrase(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let Passphrases { old, new } = arguments(args)?;
        self.require_enabled()?;
        self.online(client, Vec::new(), |engine| {
            Ok(engine.change_passphrase(&old, &new)?)
        })
    }

    /// Syncs first, so that what only the old vault holds is here before it is abandoned.
    fn reset(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let request: Reset = arguments(args)?;
        self.require_enabled()?;
        let synced = self.round(client, &Deletions::default());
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
        self.online(client, Vec::new(), |engine| {
            Ok(engine.reset(&request.passphrase)?)
        })?;
        // The new vault is filled; a failure shows in the status and is tried again.
        let _ = self.round(client, &Deletions::default());
        Ok(())
    }

    /// Removes a saved state that cannot be read, which no other command gets past; whether there was one.
    fn discard_damaged(&self, client: &Client) -> Result<bool, Failure> {
        let mut keys = lock(&self.keys);
        let discarded = client.sync_host(&mut **keys).discard_damaged_state()?;
        Ok(discarded)
    }

    /// Also finishes a turning off that could not remove the account.
    fn disable(&self, client: &Client, args: Value) -> Result<(), Failure> {
        let Disable { abandon } = arguments(args)?;
        if self.shared().status.enabled {
            if !self.discard_damaged(client)? {
                match self.offline(client, |engine| Ok(engine.disable(abandon)?)) {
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
        self.forget_account(client)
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
