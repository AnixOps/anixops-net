//! What the sync round needs from the storage, and the fixed layout below the user's folder:
//! `anixops-sync/vaults/<vault>/vault.json` and `.../devices/<device>.bin`.

use std::fmt;

const ROOT: &str = "anixops-sync";
const VAULTS: &str = "vaults";
const DEVICES: &str = "devices";
const VAULT_FILE: &str = "vault.json";
/// The suffix of a device file.
pub(crate) const DEVICE_SUFFIX: &str = ".bin";
const MAX_IDENTIFIER: usize = 64;

/// Whether a name may be a vault or device identifier. Names come from the storage, so nothing else is used to
/// build a path.
pub(crate) fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_IDENTIFIER
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

/// A path below the user's folder. Only the sync layout can be named.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RemotePath {
    segments: Vec<String>,
    directory: bool,
}

impl RemotePath {
    fn new(parts: &[&str], directory: bool) -> Self {
        let mut segments = vec![ROOT.to_string()];
        segments.extend(parts.iter().map(|part| (*part).to_string()));
        RemotePath {
            segments,
            directory,
        }
    }

    fn checked(id: &str) -> Result<&str, client_sync::Error> {
        if is_identifier(id) {
            Ok(id)
        } else {
            Err(client_sync::Error::BadIdentifier)
        }
    }

    pub(crate) fn root() -> Self {
        Self::new(&[], true)
    }

    pub(crate) fn vaults() -> Self {
        Self::new(&[VAULTS], true)
    }

    pub(crate) fn vault(vault: &str) -> Result<Self, client_sync::Error> {
        Ok(Self::new(&[VAULTS, Self::checked(vault)?], true))
    }

    pub(crate) fn vault_file(vault: &str) -> Result<Self, client_sync::Error> {
        let vault = Self::checked(vault)?;
        Ok(Self::new(&[VAULTS, vault, VAULT_FILE], false))
    }

    pub(crate) fn devices(vault: &str) -> Result<Self, client_sync::Error> {
        Ok(Self::new(&[VAULTS, Self::checked(vault)?, DEVICES], true))
    }

    pub(crate) fn device(vault: &str, device: &str) -> Result<Self, client_sync::Error> {
        let (vault, device) = (Self::checked(vault)?, Self::checked(device)?);
        let file = format!("{device}{DEVICE_SUFFIX}");
        Ok(Self::new(&[VAULTS, vault, DEVICES, &file], false))
    }

    /// The path's parts, each a plain file name.
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    pub fn is_directory(&self) -> bool {
        self.directory
    }
}

/// One entry of a listed directory. The name is as the storage gave it and is not trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

/// A downloaded file.
#[derive(Clone, PartialEq, Eq)]
pub struct Fetched {
    pub bytes: Vec<u8>,
    /// A strong entity tag, when the storage gives one.
    pub etag: Option<String>,
}

impl fmt::Debug for Fetched {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fetched")
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

/// When a write may happen. Some servers ignore both conditions, so a caller that depends on one reads back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition<'a> {
    Always,
    /// `If-None-Match: *`: only when there is no such file.
    IfAbsent,
    /// `If-Match`: only over the version with this entity tag.
    IfMatch(&'a str),
}

/// Why a storage call failed. No variant carries an address or content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    /// The address is not an https address without user information, query or fragment.
    Address,
    /// The server could not be reached, or the transfer broke off.
    Network,
    Timeout,
    /// The user name or password was refused.
    Auth,
    /// The server does not allow this request (`403`), although it may accept the account.
    Forbidden,
    /// The server's certificate is not trusted, has expired or is for another name.
    Certificate,
    /// The server answered with a redirect, which is not followed.
    Redirect,
    NotFound,
    /// A write's condition did not hold.
    Precondition,
    /// The parent directory of a write is missing.
    Conflict,
    /// More bytes than accepted.
    TooLarge,
    TooManyEntries,
    /// An answer that is not what WebDAV says it is.
    BadResponse,
    Status(u16),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            StorageError::Address => "the WebDAV address must be an https address",
            StorageError::Network => "the WebDAV server cannot be reached",
            StorageError::Timeout => "the WebDAV server did not answer in time",
            StorageError::Auth => "the WebDAV user name or password was refused",
            StorageError::Forbidden => "the WebDAV server does not allow this",
            StorageError::Certificate => "the WebDAV server's certificate is not trusted",
            StorageError::Redirect => "the WebDAV server redirects to another address",
            StorageError::NotFound => "not found on the WebDAV server",
            StorageError::Precondition => "the file on the WebDAV server has changed",
            StorageError::Conflict => "the folder on the WebDAV server is missing",
            StorageError::TooLarge => "the WebDAV server sent too much data",
            StorageError::TooManyEntries => "the WebDAV folder has too many entries",
            StorageError::BadResponse => "the WebDAV server's answer cannot be read",
            StorageError::Status(code) => return write!(f, "the WebDAV server answered {code}"),
        };
        f.write_str(text)
    }
}

impl std::error::Error for StorageError {}

/// The storage the user provides. Calls block.
pub trait Storage {
    /// The entries of a directory, at most `max` of them. A directory that is not there is
    /// [`StorageError::NotFound`]; any failure is an error and never an empty list.
    fn list(&self, dir: &RemotePath, max: usize) -> Result<Vec<Entry>, StorageError>;

    /// A file of at most `max_bytes`; receiving stops as soon as it is longer.
    fn get(&self, file: &RemotePath, max_bytes: usize) -> Result<Fetched, StorageError>;

    fn put(
        &self,
        file: &RemotePath,
        bytes: &[u8],
        condition: Condition<'_>,
    ) -> Result<(), StorageError>;

    /// Creates a directory whose parent is there. One that exists is not an error.
    fn mkdir(&self, dir: &RemotePath) -> Result<(), StorageError>;
}
