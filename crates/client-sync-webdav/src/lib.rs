//! Configuration sync between a user's devices over their own WebDAV storage (`docs/architecture/cloud-sync.md`).
//!
//! [`client_sync`] holds the records, the merge and the encryption and does no I/O. This crate adds the two ends:
//! a [`Storage`] (the [`WebDav`] one, or [`MemoryStorage`] for tests) and the [`Engine`] that runs enable, the sync
//! round and the other operations in the order the design requires. The host implements [`LocalStore`]: its own
//! configuration, the persisted sync data and the system's key store.
//!
//! Every call blocks and the engine keeps nothing between calls, so a call that fails or a process that is killed
//! is simply repeated. Calls for one [`LocalStore`] must not run at the same time. Nothing is logged.

mod engine;
mod error;
mod local;
mod memory;
mod storage;
#[cfg(test)]
mod tests;
mod webdav;

pub use engine::{
    Confirmation, Deletions, Engine, KindConfirmation, Outcome, RefusedFile, Report, Warning,
};
pub use error::Error;
pub use local::{HostError, LocalStore, SyncState};
pub use memory::MemoryStorage;
pub use storage::{Condition, Entry, Fetched, RemotePath, Storage, StorageError};
pub use webdav::{Credentials, WebDav};

/// The data model and encryption this crate syncs.
pub use client_sync;
