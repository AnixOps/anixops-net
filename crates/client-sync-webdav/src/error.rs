use std::fmt;

use crate::{HostError, StorageError};

/// Why an operation failed. No variant carries addresses, credentials or synced data, so an error can be logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Storage(StorageError),
    Host(HostError),
    /// Includes a wrong passphrase and a missing vault.
    Sync(client_sync::Error),
    /// Sync is not turned on for this device.
    NotEnabled,
    AlreadyEnabled,
    /// The key store no longer has the data key: sync has to be turned off and on again.
    KeyMissing,
    /// The storage returned an older `vault.json` than this device has seen.
    OldVault,
    /// `vault.json` was changed by someone else at the same time.
    Conflict,
    /// A reset needs a passphrase that is not the current one or that of an older vault.
    SamePassphrase,
    TooManyVaults,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Storage(error) => fmt::Display::fmt(error, f),
            Error::Host(error) => fmt::Display::fmt(error, f),
            Error::Sync(error) => fmt::Display::fmt(error, f),
            Error::NotEnabled => f.write_str("sync is not turned on"),
            Error::AlreadyEnabled => f.write_str("sync is already turned on"),
            Error::KeyMissing => f.write_str("the sync data key is missing"),
            Error::OldVault => f.write_str("the storage returned an old sync vault"),
            Error::Conflict => f.write_str("the sync vault was changed at the same time"),
            Error::SamePassphrase => f.write_str("the new sync passphrase is the current one"),
            Error::TooManyVaults => f.write_str("there are too many sync vaults in the storage"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StorageError> for Error {
    fn from(error: StorageError) -> Self {
        Error::Storage(error)
    }
}

impl From<HostError> for Error {
    fn from(error: HostError) -> Self {
        Error::Host(error)
    }
}

impl From<client_sync::Error> for Error {
    fn from(error: client_sync::Error) -> Self {
        Error::Sync(error)
    }
}
