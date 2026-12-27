//! Core of configuration sync between a user's devices (`docs/architecture/cloud-sync.md`).
//!
//! Every device writes only its own encrypted file and reads the files of all devices; the configuration is the
//! merge of them. This crate does no I/O: the caller reads and writes `vault.json` and the device files, keeps the
//! data key in the system's key store, and passes in the current time.
//!
//! The caller persists three things: the replica (a [`Document`], the full merge, which is uploaded), the
//! applied [`Base`] (read only by [`diff`]) and the [`Clock`].
//!
//! - On every local change: [`diff`], then [`Changes::apply_to`] the replica and [`Base::record_local`], and
//!   persist all three.
//! - To sync: diff as above, open the device files with [`open_device`], [`Document::merge`] them into the
//!   replica, persist it, apply it to the local configuration, set the base to [`Base::next`] with the records
//!   that were applied, and write [`seal_device`] of the replica.

mod base;
mod choose;
mod clock;
mod diff;
mod document;
mod error;
mod managed;
mod order;
mod passphrase;
mod record;
mod seal;
mod util;
mod vault;

pub use base::Base;
pub use choose::{choose_vault, has_smaller_vault, Chosen};
pub use clock::{Clock, Timestamp, MAX_TIMESTAMP_MS};
pub use diff::{diff, Changes, DiffOutcome, KindDeletion, PendingDeletion};
pub use document::{ClockWarning, Document, FUTURE_LIMIT_MS};
pub use error::Error;
pub use managed::{LocalRecord, LocalSet, Managed};
pub use order::{assign_order, order_key, ORDER_FIELD};
pub use passphrase::MIN_PASSPHRASE_CHARS;
pub use record::{kind, record_id, Record};
pub use seal::{is_rollback, open_device, seal_device, Opened};
pub use util::new_device_id;
pub use vault::{DataKey, KdfParams, Vault};
