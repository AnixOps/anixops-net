//! Core of configuration sync between a user's devices (`docs/architecture/cloud-sync.md`).
//!
//! Every device writes only its own encrypted file and reads the files of all devices; the configuration is the
//! merge of them. This crate does no I/O: the caller reads and writes `vault.json` and the device files, keeps the
//! data key in the system's key store, and passes in the current time.
//!
//! The caller persists three things: the replica (a [`Document`], the full merge, which is uploaded), the
//! applied [`Base`] (what the local configuration holds) and the [`Clock`].
//!
//! **Order of persistence**: all three atomically, or the replica and the clock first and the base last. A base
//! ahead of the replica loses changes; a base behind it is caught up by the next [`diff`].
//!
//! - A device without a base: [`join`] with the documents of every readable device file, then
//!   [`Changes::apply_to`] the replica and [`Base::record_local`] on a new base, persist, and apply
//!   [`Changes::to_apply`] as below.
//! - At startup, on every local change and before every merge: [`diff`], then [`Changes::apply_to`] and
//!   [`Base::record_local`], and persist.
//! - To sync: diff as above, open the device files with [`open_device`], pass them to [`merge_and_diff`], then
//!   [`Changes::apply_to`] and [`Base::record_local`] and persist. Apply [`Changes::to_apply`] of this second
//!   comparison to the local configuration, set the base to [`Base::next`] with the records that were applied,
//!   persist it, and write [`seal_device`] of the replica. No local change happens between the first diff and the
//!   apply. While a [`PendingDeletion`] is unanswered, nothing is merged or applied.
//!
//! The second comparison is required: a merge can delete an item this device never agreed to lose, which only a
//! comparison made after it lists in [`Changes::lost_to_deletion`].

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
#[cfg(test)]
mod sim_tests;
mod util;
mod vault;

pub use base::Base;
pub use choose::{choose_vault, has_smaller_vault, Chosen};
pub use clock::{Clock, Timestamp, MAX_TIMESTAMP_MS};
pub use diff::{diff, join, merge_and_diff, Changes, DiffOutcome, KindDeletion, PendingDeletion};
pub use document::{ClockWarning, Document, FUTURE_LIMIT_MS};
pub use error::Error;
pub use managed::{LocalRecord, LocalSet, Managed};
pub use order::{assign_order, order_key, ORDER_FIELD};

/// `true` in a node edit that a subscription update on the writing device took out of effect. Writing it is not
/// a change of the user's.
pub const PARKED_FIELD: &str = "parked";
pub use passphrase::MIN_PASSPHRASE_CHARS;
pub use record::{kind, record_id, Record};
pub use seal::{is_rollback, open_device, seal_device, Opened};
pub use util::{new_device_id, MAX_IDENTIFIER};
pub use vault::{DataKey, KdfParams, Vault};
