//! The sync service (`docs/architecture/cloud-sync.md`, 客户端里的同步服务): owns the engine, the WebDAV account and
//! the background rounds, and answers the `sync_*` commands (`commands`). What it needs of the program it runs in
//! is [`Host`].
//!
//! Nothing here exists until a program makes a [`SyncService`]: without it no thread runs, and the linker drops the
//! engine, its transport and its cryptography. While sync is off the service sends nothing.

mod commands;
mod labels;
mod status;
mod worker;

use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use client_sync_webdav::{
    Confirmation, Credentials, Deletions, Engine, HostError, LocalStore, MemoryStorage,
    RefusedFile, Storage, StorageError, WebDav,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::mapping::Snapshot;
use crate::SyncKeys;
use status::{Failure, Status};
use worker::Schedule;

/// The server's address and user name; the password is in the platform's key store.
pub const ACCOUNT_FILE: &str = "sync/account.json";

/// The program the service runs in: how it keeps its configuration and its data folder.
pub trait Host: Send + Sync {
    /// This device as the engine sees it, for one operation. Waits while another one is alive.
    fn device<'a>(&'a self, keys: &'a mut dyn SyncKeys) -> Box<dyn DeviceStore + 'a>;

    /// The configuration as sync sees it, for telling whether it changed.
    fn view(&self) -> Snapshot;

    /// Certificate authorities (DER) trusted besides the built-in and system ones.
    fn ca_roots(&self) -> Vec<Vec<u8>>;

    /// A file of the data folder, by its path below it.
    fn read_file(&self, name: &str) -> io::Result<Vec<u8>>;

    /// Whole and owner-only: a temporary file and a rename.
    fn write_file(&self, name: &str, bytes: &[u8]) -> io::Result<()>;

    fn remove_file(&self, name: &str) -> io::Result<()>;
}

/// A device for one operation of the engine.
pub trait DeviceStore {
    fn local(&mut self) -> &mut dyn LocalStore;

    /// For turning sync off when the saved state cannot be parsed: removes it with the replica and the base, and
    /// answers whether it did.
    fn discard_damaged_state(&mut self) -> Result<bool, HostError>;
}

/// The commands of a started service. Behind a trait object, so that a program that never starts one links none
/// of it.
pub trait Commands: Send + Sync {
    /// `None` when `command` is not a sync command.
    fn invoke(&self, host: &dyn Host, command: &str, args: Value) -> Option<Result<Value, String>>;

    fn stop(&self);
}

pub type Connect =
    dyn Fn(&str, Credentials, &[Vec<u8>]) -> Result<Box<dyn Storage>, StorageError> + Send + Sync;

/// What a platform gives the service.
pub struct SyncSetup {
    keys: Box<dyn SyncKeys + Send>,
    connect: Box<Connect>,
}

impl SyncSetup {
    /// Sync over WebDAV with the data key and the password in `keys`. The certificates of [`Host::ca_roots`]
    /// are trusted besides the built-in and system ones.
    pub fn new(keys: Box<dyn SyncKeys + Send>) -> Self {
        Self::with_connect(
            keys,
            Box::new(|address, credentials, roots| {
                Ok(Box::new(WebDav::with_roots(address, credentials, roots)?))
            }),
        )
    }

    /// Sync over another transport, as tests do.
    #[doc(hidden)]
    pub fn with_connect(keys: Box<dyn SyncKeys + Send>, connect: Box<Connect>) -> Self {
        SyncSetup { keys, connect }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Account {
    url: String,
    username: String,
}

/// What the commands, the worker and `sync_status` share. Held only briefly, never across an operation.
#[derive(Default)]
struct Shared {
    status: Status,
    schedule: Schedule,
    stop: bool,
}

pub struct SyncService {
    /// Held for one engine operation, so also while it uses the network.
    keys: Mutex<Box<dyn SyncKeys + Send>>,
    connect: Box<Connect>,
    /// One command that changes something at a time.
    commands: Mutex<()>,
    shared: Mutex<Shared>,
    wake: Condvar,
    /// The configuration as the worker saw it last.
    seen: Mutex<Option<Snapshot>>,
}

impl SyncService {
    /// The service of `host`, with the saved state read. It does nothing until it is asked: by a command, or by
    /// [`SyncService::run`] on a thread of its own.
    pub fn new(setup: SyncSetup, host: &dyn Host) -> Arc<Self> {
        let service = Arc::new(SyncService {
            keys: Mutex::new(setup.keys),
            connect: setup.connect,
            commands: Mutex::new(()),
            shared: Mutex::default(),
            wake: Condvar::new(),
            seen: Mutex::new(None),
        });
        service.load(host);
        service
    }

    /// Forgets the time of the last whole round, so that a test can tell whether another one succeeded.
    #[doc(hidden)]
    pub fn forget_last_success(&self) {
        self.shared().status.last_success_ms = None;
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    /// Whether the saved state has sync on. A state that cannot be read counts as on, so that the failure shows.
    fn load(&self, host: &dyn Host) {
        let mut keys = lock(&self.keys);
        let state = host.device(&mut **keys).local().load_state();
        drop(keys);
        let account = read_account(host);
        let mut shared = self.shared();
        match state {
            Ok(state) => shared.status.enabled = state.is_some_and(|state| state.is_enabled()),
            Err(_) => {
                shared.status.enabled = true;
                shared.status.error = Some("host");
            }
        }
        shared.status.account = account.ok().flatten();
    }

    /// The server's storage with the saved account. Nothing is sent yet.
    fn storage(
        &self,
        host: &dyn Host,
        account: &Account,
        password: &str,
    ) -> Result<Box<dyn Storage>, StorageError> {
        let roots = host.ca_roots();
        let credentials = Credentials::new(account.username.clone(), password);
        (self.connect)(&account.url, credentials, &roots)
    }

    /// Runs one operation that uses the server.
    fn online<T>(
        &self,
        host: &dyn Host,
        leaving: Vec<RefusedFile>,
        run: impl FnOnce(&mut Engine<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut keys = lock(&self.keys);
        let account = read_account(host)?.ok_or(Failure("account"))?;
        // A dismissed unlock prompt reads as no password: an error, and nothing is replaced or removed.
        let password = keys.load_password()?.ok_or(Failure("password"))?;
        let storage = self.storage(host, &account, &password)?;
        let mut device = host.device(&mut **keys);
        let mut engine =
            Engine::new(storage.as_ref(), device.local()).leaving_refused_files(leaving);
        self.shared().status.running = true;
        let result = run(&mut engine);
        let mut shared = self.shared();
        shared.status.running = false;
        if !engine.refused_files().is_empty() {
            shared.status.refused = engine.refused_files().to_vec();
        }
        result
    }

    /// Runs one operation that only touches this device.
    fn offline<T>(
        &self,
        host: &dyn Host,
        run: impl FnOnce(&mut Engine<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let unused = MemoryStorage::new();
        let mut keys = lock(&self.keys);
        let mut device = host.device(&mut **keys);
        let mut engine = Engine::new(&unused, device.local());
        run(&mut engine)
    }

    /// Runs `run`, which may change the configuration, also when it then fails (`FirstRoundFailed` reports
    /// nothing applied). The revision tells a window to read it again; the worker sees the change and follows up.
    fn tracking<T>(&self, host: &dyn Host, run: impl FnOnce() -> T) -> T {
        let before = host.view();
        let result = run();
        let after = host.view();
        if before != after {
            self.shared().status.revision += 1;
        }
        *lock(&self.seen) = Some(before);
        result
    }

    /// One sync round, its result kept for `sync_status` and the schedule.
    fn round(&self, host: &dyn Host, answers: &Deletions) -> Result<(), Failure> {
        let outcome = self.tracking(host, || {
            // A panic is a failed round: unwound further, the round would stay due and run again at every look.
            let round = catch_unwind(AssertUnwindSafe(|| {
                self.online(host, Vec::new(), |engine| {
                    Ok(engine.sync(answers, now_ms())?)
                })
            }));
            round.unwrap_or_else(|_| {
                self.shared().status.running = false;
                Err(Failure("host"))
            })
        });
        let result = self.shared().finish(outcome, Instant::now());
        if result.is_err() {
            self.recheck_pending(host);
        }
        self.describe(host);
        result
    }

    /// A round that failed may have recorded the user's answers first: the question it answered is asked again only
    /// if it still stands. A second answer to a settled one would change nothing, also when it says "keep".
    fn recheck_pending(&self, host: &dyn Host) {
        let asked = self.shared().status.pending.take().is_some();
        if asked {
            self.note(host);
        }
    }

    /// Names the items the status asks or tells about, for a window to show. Called after whatever changed that list,
    /// holding no lock: it reads the configuration and the replica, without the network.
    fn describe(&self, host: &dyn Host) {
        let ids = self.shared().status.named();
        let items = if ids.is_empty() {
            Default::default()
        } else {
            let local = host.view();
            let mut keys = lock(&self.keys);
            let mut device = host.device(&mut **keys);
            let replica = device.local().load_replica().ok().flatten();
            let replica = replica.map(|(document, _)| document).unwrap_or_default();
            labels::labels(&ids, &local, &replica)
        };
        let mut shared = self.shared();
        // Unless what is asked about changed meanwhile: that change names its own.
        if shared.status.named() == ids {
            shared.status.items = items;
        }
    }

    /// Records what the user changed, without using the network.
    #[doc(hidden)]
    pub fn note(&self, host: &dyn Host) {
        let noted = self.offline(host, |engine| {
            Ok(engine.note_local_change(&Deletions::default(), now_ms())?)
        });
        self.keep_noted(noted);
        self.describe(host);
    }

    fn keep_noted(&self, noted: Result<Option<Confirmation>, Failure>) {
        let mut shared = self.shared();
        // Turned off meanwhile: what this look found, a failure too, is about nothing any more.
        if !shared.status.enabled {
            return;
        }
        match noted {
            Ok(pending) => shared.status.pending = pending,
            Err(failure) => shared.status.error = Some(failure.0),
        }
    }

    /// One look of the worker: a change of the configuration is recorded and a round scheduled; a due round runs.
    #[doc(hidden)]
    pub fn tick(&self, host: &dyn Host, now: Instant) {
        if !self.shared().status.enabled {
            return;
        }
        let view = host.view();
        let changed = lock(&self.seen).as_ref() != Some(&view);
        if changed {
            *lock(&self.seen) = Some(view);
            self.note(host);
            self.shared().schedule.changed(now);
        }
        if self.shared().schedule.due(now) {
            // Its result is in the status.
            let _ = self.round(host, &Deletions::default());
        }
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn read_account(host: &dyn Host) -> Result<Option<Account>, Failure> {
    match host.read_file(ACCOUNT_FILE) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| Failure("host")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Failure("host")),
    }
}
