//! The host side of configuration sync (`docs/architecture/cloud-sync.md`) that does not depend on how a client
//! keeps its configuration: what the records hold and how they compare ([`mapping`], [`rules`]), the key store a
//! platform provides ([`SyncKeys`]), and the service that answers the `sync_*` commands and runs the rounds
//! ([`service`]). It depends on no engine or kernel crate, so that the Apple apps can build on it too.

mod keys;
pub mod mapping;
pub mod rules;
pub mod service;

pub use keys::SyncKeys;
