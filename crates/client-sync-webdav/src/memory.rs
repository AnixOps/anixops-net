//! A storage in memory with the faults real ones have, for tests here and in the hosts.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::{Condition, Entry, Fetched, RemotePath, Storage, StorageError};

#[derive(Default)]
struct Server {
    /// Path to content and version.
    files: BTreeMap<String, (Vec<u8>, u64)>,
    directories: BTreeSet<String>,
    version: u64,
    /// The calls that still succeed; `None` for all.
    calls_left: Option<usize>,
    /// Files that cannot be downloaded.
    refused: BTreeMap<String, StorageError>,
    no_etags: bool,
    ignore_conditions: bool,
}

/// Clones share the same content, like devices sharing one server.
#[derive(Clone, Default)]
pub struct MemoryStorage {
    server: Arc<Mutex<Server>>,
}

fn key(path: &RemotePath) -> String {
    path.segments().join("/")
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

impl MemoryStorage {
    pub fn new() -> Self {
        Self::default()
    }

    fn server(&self) -> MutexGuard<'_, Server> {
        self.server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The server, if this call reaches it.
    fn call(&self) -> Result<MutexGuard<'_, Server>, StorageError> {
        let mut server = self.server();
        match server.calls_left {
            Some(0) => return Err(StorageError::Network),
            Some(left) => server.calls_left = Some(left - 1),
            None => {}
        }
        Ok(server)
    }

    /// After `calls` more calls every one fails, until this is set to `None`.
    pub fn fail_after(&self, calls: Option<usize>) {
        self.server().calls_left = calls;
    }

    /// Downloading this file fails with `error`; `None` to serve it again.
    pub fn refuse(&self, path: &str, error: Option<StorageError>) {
        let mut server = self.server();
        match error {
            Some(error) => server.refused.insert(path.to_string(), error),
            None => server.refused.remove(path),
        };
    }

    /// Behaves like a server without entity tags.
    pub fn without_etags(&self) {
        self.server().no_etags = true;
    }

    /// Behaves like a server that ignores `If-Match` and `If-None-Match`.
    pub fn ignoring_conditions(&self) {
        self.server().ignore_conditions = true;
    }

    /// The paths of all files, `/` separated.
    pub fn files(&self) -> Vec<String> {
        self.server().files.keys().cloned().collect()
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.server()
            .files
            .get(path)
            .map(|(bytes, _)| bytes.clone())
    }

    /// Puts a file there as the provider could, parents included.
    pub fn write(&self, path: &str, bytes: Vec<u8>) {
        let mut server = self.server();
        let mut below = path;
        while let Some(directory) = parent(below) {
            server.directories.insert(directory.to_string());
            below = directory;
        }
        server.version += 1;
        let version = server.version;
        server.files.insert(path.to_string(), (bytes, version));
    }

    /// Removes a file, or a directory with all that is in it.
    pub fn remove(&self, path: &str) {
        let below = format!("{path}/");
        let mut server = self.server();
        server
            .files
            .retain(|name, _| name != path && !name.starts_with(&below));
        server
            .directories
            .retain(|name| name != path && !name.starts_with(&below));
    }
}

impl Storage for MemoryStorage {
    fn list(&self, dir: &RemotePath, max: usize) -> Result<Vec<Entry>, StorageError> {
        let server = self.call()?;
        let dir = key(dir);
        if !server.directories.contains(&dir) {
            return Err(StorageError::NotFound);
        }
        let child = |path: &String, is_dir: bool| {
            (parent(path) == Some(dir.as_str())).then(|| Entry {
                name: path[dir.len() + 1..].to_string(),
                is_dir,
            })
        };
        let directories = server.directories.iter().filter_map(|p| child(p, true));
        let files = server.files.keys().filter_map(|p| child(p, false));
        let entries: Vec<Entry> = directories.chain(files).collect();
        if entries.len() > max {
            return Err(StorageError::TooManyEntries);
        }
        Ok(entries)
    }

    fn get(&self, file: &RemotePath, max_bytes: usize) -> Result<Fetched, StorageError> {
        let server = self.call()?;
        if let Some(error) = server.refused.get(&key(file)) {
            return Err(*error);
        }
        let (bytes, version) = server.files.get(&key(file)).ok_or(StorageError::NotFound)?;
        if bytes.len() > max_bytes {
            return Err(StorageError::TooLarge);
        }
        Ok(Fetched {
            bytes: bytes.clone(),
            etag: (!server.no_etags).then(|| format!("\"{version}\"")),
        })
    }

    fn put(
        &self,
        file: &RemotePath,
        bytes: &[u8],
        condition: Condition<'_>,
    ) -> Result<(), StorageError> {
        let mut server = self.call()?;
        let path = key(file);
        if !parent(&path).is_some_and(|p| server.directories.contains(p)) {
            return Err(StorageError::Conflict);
        }
        let held = server.files.get(&path).map(|(_, v)| format!("\"{v}\""));
        let holds = match condition {
            Condition::Always => true,
            Condition::IfAbsent => held.is_none(),
            Condition::IfMatch(tag) => held.as_deref() == Some(tag),
        };
        if !holds && !server.ignore_conditions {
            return Err(StorageError::Precondition);
        }
        server.version += 1;
        let version = server.version;
        server.files.insert(path, (bytes.to_vec(), version));
        Ok(())
    }

    fn mkdir(&self, dir: &RemotePath) -> Result<(), StorageError> {
        let mut server = self.call()?;
        let path = key(dir);
        if let Some(parent) = parent(&path) {
            if !server.directories.contains(parent) {
                return Err(StorageError::Conflict);
            }
        }
        server.directories.insert(path);
        Ok(())
    }
}
