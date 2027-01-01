//! One `open`: the service, the app behind it and the worker thread, kept under a handle until `stop`.

use std::collections::BTreeMap;
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::thread;

use client_sync_host::service::{Commands as _, Connect, Host, SyncService, SyncSetup};
use serde_json::Value;

use crate::exchange::{lock, Exchange, STOPPED};
use crate::files::{make_folder, Files};
use crate::host::{AppHost, Keychain};

pub(crate) struct Session {
    dir: PathBuf,
    pub(crate) host: Arc<AppHost>,
    pub(crate) service: Arc<SyncService>,
}

#[derive(Default)]
struct Sessions {
    last: u64,
    open: BTreeMap<u64, Arc<Session>>,
}

static SESSIONS: Mutex<Sessions> = Mutex::new(Sessions {
    last: 0,
    open: BTreeMap::new(),
});

/// Starts a session on `dir` and its worker. `connect` replaces WebDAV in tests.
pub(crate) fn open(
    dir: PathBuf,
    files: Files,
    connect: Option<Box<Connect>>,
) -> Result<u64, String> {
    // The folder itself, so that another spelling of its path does not open it twice.
    let canonical = make_folder(&dir)
        .and_then(|()| fs::canonicalize(&dir))
        .map_err(|_| "the data folder cannot be used".to_string())?;
    let mut sessions = lock(&SESSIONS);
    // Two engines on the same files would undo each other's saves.
    if sessions
        .open
        .values()
        .any(|session| session.dir == canonical)
    {
        return Err("sync is already open on this folder".to_string());
    }
    let exchange = Arc::new(Exchange::default());
    let keys = Box::new(Keychain(exchange.clone()));
    let setup = match connect {
        Some(connect) => SyncSetup::with_connect(keys, connect),
        None => SyncSetup::new(keys),
    };
    let host = Arc::new(AppHost::new(exchange, files));
    // Reads only files: the app cannot answer a request before it has the handle.
    let service = SyncService::new(setup, &*host);
    let (worker, worked) = (service.clone(), host.clone());
    thread::Builder::new()
        .name("anixops-sync".to_string())
        .spawn(move || work(&worker, worked))
        .map_err(|_| "the sync thread cannot be started".to_string())?;
    sessions.last += 1;
    let handle = sessions.last;
    let session = Arc::new(Session {
        dir: canonical,
        host,
        service,
    });
    sessions.open.insert(handle, session);
    Ok(handle)
}

/// The worker, started again after a panic.
fn work(service: &SyncService, host: Arc<AppHost>) {
    let host: Arc<dyn Host> = host;
    // A stop during `sync_enable` can leave the password stored. Asks the app, so it waits for the first requests
    // to be taken.
    let _ = catch_unwind(AssertUnwindSafe(|| service.finish_turning_off(&*host)));
    let weak: Weak<dyn Host> = Arc::downgrade(&host);
    while catch_unwind(AssertUnwindSafe(|| service.run(&weak))).is_err() {}
}

pub(crate) fn get(handle: u64) -> Result<Arc<Session>, String> {
    lock(&SESSIONS)
        .open
        .get(&handle)
        .cloned()
        .ok_or_else(|| STOPPED.to_string())
}

impl Session {
    pub(crate) fn command(&self, name: &str, args: Value) -> Result<Value, String> {
        self.service
            .invoke(&*self.host, name, args)
            .unwrap_or_else(|| Err("unknown command".to_string()))
    }
}

/// Ends the session of `handle`, if there is one. Does not wait for the worker or for a running command: they can
/// no longer change the folder or reach the app. A request already on the network is not cut off: an upload can
/// still reach the server after this returns, even after a later session has begun, and nothing of it is recorded
/// on this device.
pub(crate) fn stop(handle: u64) {
    let mut sessions = lock(&SESSIONS);
    let Some(session) = sessions.open.remove(&handle) else {
        return;
    };
    // Still under the registry's lock, so that a new session on this folder starts after the files are closed.
    session.host.files.close();
    session.host.exchange.stop();
    session.service.stop();
}
