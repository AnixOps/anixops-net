use std::fmt;

/// Why an operation failed. No variant carries input data, so an error can be logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The system's random number generator failed.
    Random,
    EmptyPassphrase,
    /// A new passphrase has fewer characters than required.
    PassphraseTooShort,
    /// The vault's data key is not the one this device holds.
    KeyMismatch,
    /// There is no vault to open.
    NoVault,
    /// The vault this device is pinned to is not there.
    VaultMissing,
    /// The passphrase does not open the vault, or the vault was changed or damaged.
    WrongPassphrase,
    /// `vault.json` cannot be read.
    BadVault,
    /// The vault or device file was written in a format this version does not know.
    UnsupportedVersion,
    /// The key derivation parameters in the vault are below the minimum or above the limit.
    KdfParams,
    BadDataKey,
    /// A vault or device identifier has characters or a length that are not allowed.
    BadIdentifier,
    /// The device file is truncated or is not a device file.
    BadDeviceFile,
    /// The device file does not decrypt with this key for this vault and device.
    Decrypt,
    /// The decrypted content is not a record document.
    BadDocument,
    TooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Random => "no random numbers from the system",
            Error::EmptyPassphrase => "the sync passphrase is empty",
            Error::PassphraseTooShort => "the sync passphrase is too short",
            Error::KeyMismatch => "the sync vault holds another key",
            Error::NoVault => "there is no sync vault",
            Error::VaultMissing => "the sync vault is missing",
            Error::WrongPassphrase => "wrong sync passphrase, or the vault is damaged",
            Error::BadVault => "the sync vault cannot be read",
            Error::UnsupportedVersion => "the sync data is from a newer version",
            Error::KdfParams => "the sync vault's key derivation parameters are not accepted",
            Error::BadDataKey => "the data key has the wrong length",
            Error::BadIdentifier => "invalid vault or device identifier",
            Error::BadDeviceFile => "not a sync device file",
            Error::Decrypt => "the device file cannot be decrypted",
            Error::BadDocument => "the device file's content cannot be read",
            Error::TooLarge => "the sync data is too large",
        })
    }
}

impl std::error::Error for Error {}
