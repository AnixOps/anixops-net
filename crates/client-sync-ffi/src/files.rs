//! The files of the data folder. The replica and the base hold subscription addresses and node credentials, so
//! they are sealed (XChaCha20-Poly1305) with the key the app keeps in the keychain; the sync state and the account
//! (server address and user name) hold no secret. Every write is whole and durable: a temporary file, a flush, a
//! rename and a flush of the folder.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::exchange::{lock, STOPPED};

pub(crate) const KEY_LEN: usize = 32;
const MAGIC: &[u8] = b"AXSL\x01";
const NONCE_LEN: usize = 24;

pub(crate) struct Files {
    dir: PathBuf,
    key: Zeroizing<[u8; KEY_LEN]>,
    /// Held over every change. Once closed nothing is written or removed any more, so that a thread still busy
    /// after `stop` cannot change the folder behind a later session.
    closed: Mutex<bool>,
}

impl Files {
    pub(crate) fn new(dir: PathBuf, key: Zeroizing<[u8; KEY_LEN]>) -> Self {
        Files {
            dir,
            key,
            closed: Mutex::new(false),
        }
    }

    /// Returns once no change is under way.
    pub(crate) fn close(&self) {
        *lock(&self.closed) = true;
    }

    /// A file by its path below the data folder.
    pub(crate) fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.dir.join(name))
    }

    pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let closed = lock(&self.closed);
        if *closed {
            return Err(io::Error::other(STOPPED));
        }
        let path = self.dir.join(name);
        let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        make_folder(folder)?;
        let mut temporary = path.clone().into_os_string();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        let mut file = owner_only().open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)?;
        flush_folder(folder)
    }

    /// Removing what is not there succeeds.
    pub(crate) fn remove(&self, name: &str) -> io::Result<()> {
        let closed = lock(&self.closed);
        if *closed {
            return Err(io::Error::other(STOPPED));
        }
        let path = self.dir.join(name);
        match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(()) => path.parent().map_or(Ok(()), flush_folder),
        }
    }

    fn cipher(&self) -> io::Result<XChaCha20Poly1305> {
        XChaCha20Poly1305::new_from_slice(&self.key[..])
            .map_err(|_| io::ErrorKind::InvalidData.into())
    }

    /// [`Files::write`] of `plain` sealed for this name.
    pub(crate) fn write_sealed(&self, name: &str, plain: &[u8]) -> io::Result<()> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::getrandom(&mut nonce).map_err(|_| io::Error::other("no random numbers"))?;
        let aad = aad(name);
        let sealed = self
            .cipher()?
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plain,
                    aad: &aad,
                },
            )
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        let mut bytes = Vec::with_capacity(MAGIC.len() + NONCE_LEN + sealed.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&nonce);
        bytes.extend_from_slice(&sealed);
        self.write(name, &bytes)
    }

    /// The content of a sealed file. `None` when there is no file, or when it does not open with this key (the
    /// key was lost, or the file is damaged): the device then has no such data. A file that cannot be read now,
    /// as while the device is locked, is an error.
    pub(crate) fn read_sealed(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let bytes = match self.read(name) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let Some(rest) = bytes.strip_prefix(MAGIC) else {
            return Ok(None);
        };
        if rest.len() < NONCE_LEN {
            return Ok(None);
        }
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let Ok(nonce) = <[u8; NONCE_LEN]>::try_from(nonce) else {
            return Ok(None);
        };
        let aad = aad(name);
        let plain = self.cipher()?.decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: sealed,
                aad: &aad,
            },
        );
        Ok(plain.ok().map(Zeroizing::new))
    }
}

/// Binds a sealed file to its name, so that one cannot be read as another.
fn aad(name: &str) -> Vec<u8> {
    [MAGIC, name.as_bytes()].concat()
}

fn owner_only() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

pub(crate) fn make_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// Makes a rename or removal in `folder` durable.
#[cfg(unix)]
fn flush_folder(folder: &Path) -> io::Result<()> {
    fs::File::open(folder)?.sync_all()
}

/// Folders cannot be opened and flushed this way here.
#[cfg(not(unix))]
fn flush_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}
