//! The sync service (`docs/architecture/cloud-sync.md`, 客户端里的同步服务): owns the engine, the WebDAV account and
//! the background rounds, and answers the `sync_*` commands (`commands`).
//!
//! Nothing here exists until a platform calls [`Client::start_sync`]: without it the commands are unknown, no thread
//! runs, and the linker drops the engine, its transport and its cryptography. The Windows service and the Android
//! app call it; the Linux daemon does not yet, as it would exceed the size budget. The service and the daemon let only
//! an administrator, or root, send the commands (`apps/windows-service`, `guard`; `apps/linux-daemon`,
//! `polkit::Guarded`). No window shows sync. While sync is off the service sends nothing.

mod commands;
mod status;
#[cfg(test)]
mod tests;
mod worker;

use std::fs;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Instant;

use client_sync_webdav::{
    Credentials, Deletions, Engine, LocalStore, MemoryStorage, RefusedFile, Storage, StorageError,
    WebDav,
};
use desktop_mitm::capture::decode_base64;
use desktop_mitm::sessions::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{lock, Client};
use crate::backend::state::Store;
use crate::backend::sync::{Snapshot, SyncKeys};
use status::{Failure, Status};
use worker::Schedule;

/// The server's address and user name; the password is in the platform's key store.
const ACCOUNT_FILE: &str = "sync/account.json";

/// The commands of a started service. Behind a trait object, so that a program that never starts one links none
/// of it.
pub(super) trait SyncCommands: Send + Sync {
    /// `None` when `command` is not a sync command.
    fn invoke(&self, client: &Client, command: &str, args: Value) -> Option<Result<Value, String>>;

    fn stop(&self);
}

type Connect =
    dyn Fn(&str, Credentials, &[Vec<u8>]) -> Result<Box<dyn Storage>, StorageError> + Send + Sync;

/// What a platform gives the service.
pub struct SyncSetup {
    keys: Box<dyn SyncKeys + Send>,
    connect: Box<Connect>,
}

impl SyncSetup {
    /// Sync over WebDAV with the data key and the password in `keys`. The certificates of
    /// [`super::Platform::ca_roots`] are trusted besides the built-in and system ones.
    pub fn new(keys: Box<dyn SyncKeys + Send>) -> Self {
        SyncSetup {
            keys,
            connect: Box::new(|address, credentials, roots| {
                Ok(Box::new(WebDav::with_roots(address, credentials, roots)?))
            }),
        }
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

pub(super) struct SyncService {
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

impl Client {
    /// Starts the sync service: from now on the `sync_*` commands are answered, and while the user has sync on,
    /// it runs after local changes and periodically. A second call does nothing.
    pub fn start_sync(self: &Arc<Self>, setup: SyncSetup) {
        if let Some(service) = self.install_sync(setup) {
            let client = Arc::downgrade(self);
            thread::spawn(move || worker::run(&service, &client));
        }
    }

    /// [`Client::start_sync`] without the worker, so that a test drives it itself.
    fn install_sync(&self, setup: SyncSetup) -> Option<Arc<SyncService>> {
        let service = Arc::new(SyncService {
            keys: Mutex::new(setup.keys),
            connect: setup.connect,
            commands: Mutex::new(()),
            shared: Mutex::default(),
            wake: Condvar::new(),
            seen: Mutex::new(None),
        });
        service.load(self);
        let installed: Arc<dyn SyncCommands> = service.clone();
        self.sync.set(installed).ok().map(|()| service)
    }
}

impl SyncService {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    /// Whether the saved state has sync on. A state that cannot be read counts as on, so that the failure shows.
    fn load(&self, client: &Client) {
        let mut keys = lock(&self.keys);
        let state = client.sync_host(&mut **keys).load_state();
        drop(keys);
        let account = read_account(&client.backend().store());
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
        client: &Client,
        account: &Account,
        password: &str,
    ) -> Result<Box<dyn Storage>, StorageError> {
        let roots: Vec<Vec<u8>> = client
            .platform
            .ca_roots()
            .unwrap_or_default()
            .iter()
            .filter_map(|root| decode_base64(root).ok())
            .collect();
        let credentials = Credentials::new(account.username.clone(), password);
        (self.connect)(&account.url, credentials, &roots)
    }

    /// Runs one operation that uses the server.
    fn online<T>(
        &self,
        client: &Client,
        leaving: Vec<RefusedFile>,
        run: impl FnOnce(&mut Engine<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut keys = lock(&self.keys);
        let account = read_account(&client.backend().store())?.ok_or(Failure("account"))?;
        // A dismissed unlock prompt reads as no password: an error, and nothing is replaced or removed.
        let password = keys.load_password()?.ok_or(Failure("password"))?;
        let storage = self.storage(client, &account, &password)?;
        let mut host = client.sync_host(&mut **keys);
        let mut engine = Engine::new(storage.as_ref(), &mut host).leaving_refused_files(leaving);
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
        client: &Client,
        run: impl FnOnce(&mut Engine<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let unused = MemoryStorage::new();
        let mut keys = lock(&self.keys);
        let mut host = client.sync_host(&mut **keys);
        let mut engine = Engine::new(&unused, &mut host);
        run(&mut engine)
    }

    /// Runs `run`, which may change the configuration, also when it then fails (`FirstRoundFailed` reports
    /// nothing applied). The revision tells a window to read it again; the worker sees the change and follows up.
    fn tracking<T>(&self, client: &Client, run: impl FnOnce() -> T) -> T {
        let before = client.backend().sync_view();
        let result = run();
        let after = client.backend().sync_view();
        if before != after {
            self.shared().status.revision += 1;
        }
        *lock(&self.seen) = Some(before);
        result
    }

    /// One sync round, its result kept for `sync_status` and the schedule.
    fn round(&self, client: &Client, answers: &Deletions) -> Result<(), Failure> {
        let outcome = self.tracking(client, || {
            self.online(client, Vec::new(), |engine| {
                Ok(engine.sync(answers, now_ms())?)
            })
        });
        let result = self.shared().finish(outcome, Instant::now());
        if result.is_err() {
            self.recheck_pending(client);
        }
        result
    }

    /// A round that failed may have recorded the user's answers first: the question it answered is asked again only
    /// if it still stands. A second answer to a settled one would change nothing, also when it says "keep".
    fn recheck_pending(&self, client: &Client) {
        let asked = self.shared().status.pending.take().is_some();
        if asked {
            self.note(client);
        }
    }

    /// Records what the user changed, without using the network.
    fn note(&self, client: &Client) {
        let noted = self.offline(client, |engine| {
            Ok(engine.note_local_change(&Deletions::default(), now_ms())?)
        });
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
    fn tick(&self, client: &Client, now: Instant) {
        if !self.shared().status.enabled {
            return;
        }
        let view = client.backend().sync_view();
        let changed = lock(&self.seen).as_ref() != Some(&view);
        if changed {
            *lock(&self.seen) = Some(view);
            self.note(client);
            self.shared().schedule.changed(now);
        }
        if self.shared().schedule.due(now) {
            // Its result is in the status.
            let _ = self.round(client, &Deletions::default());
        }
    }
}

fn read_account(store: &Store) -> Result<Option<Account>, Failure> {
    match fs::read(store.dir().join(ACCOUNT_FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| Failure("host")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Failure("host")),
    }
}
