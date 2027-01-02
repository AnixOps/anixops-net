//! What a managed mesh device keeps on this machine: the session of `client-mesh-device` (device token, device key,
//! accepted networks) and, per network of the native protocol, this device's two private keys, the plane the network
//! runs on and the directory the engine keeps the network graph and trust state in.
//!
//! Everything secret is one file, sealed as the saved networks are ([`super`]: Data Protection on Windows, the
//! Keystore-wrapped key on Android, owner-only on Linux), so that no part of it is lost alone. Apple keeps its own
//! (the Keychain, in the network extension), not this file.
//!
//! State that is there but cannot be read, or is missing although something written after it is there, is an error and
//! stays as it is: a new device, a new key, a graph accepted from zero or a return to the compatibility plane would
//! each be a silent downgrade. Only [`DeviceState::reset`], on the user's word, starts over.
//!
//! One owner at a time: every write reads the file and replaces it whole, so the caller serialises (the backend's lock).

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use client_mesh_device::{Effect, Session};
use serde::{Deserialize, Serialize};

/// The sealed file under the client's data folder.
#[cfg(windows)]
pub const FILE: &str = "mesh-device-state.dpapi";
#[cfg(target_os = "android")]
pub const FILE: &str = "mesh-device-state.sealed";
#[cfg(not(any(windows, target_os = "android")))]
pub const FILE: &str = "mesh-device-state.json";
/// Says [`FILE`] was written once; no content. Written after it and removed last.
pub const MARKER_FILE: &str = "mesh-device-state.present";
/// The folder of the networks' graph directories.
pub const NATIVE_DIR: &str = "mesh-native";

#[cfg(any(windows, target_os = "android"))]
const WHAT: &str = "mesh device state";
const VERSION: u32 = 1;

const DAMAGED: &str = "the saved mesh device state is damaged";
const LOST: &str = "the saved mesh device state is missing";
const GRAPH_LOST: &str = "the saved network graph state of this network is missing";

/// This device's two long-term keys in one network (mesh-native.md §2.1), for the engine only: never logged, shown or
/// synced. `dir` is where the engine keeps that network's graph, trust and replay state.
#[derive(Clone, PartialEq, Eq)]
pub struct NativeKeys {
    /// The X25519 private key, standard base64.
    pub static_key: String,
    /// The Ed25519 seed, standard base64.
    pub sign_seed: String,
    pub dir: PathBuf,
}

impl fmt::Debug for NativeKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NativeKeys")
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u32,
    /// The bytes of the last [`Effect::Save`], base64.
    session: String,
    networks: Vec<Network>,
    /// The compatibility protocol's static private key of each managed network.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    compat: Vec<CompatKey>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompatKey {
    control: String,
    id: String,
    private_key: String,
}

impl CompatKey {
    fn valid(&self) -> bool {
        valid_key(&self.private_key)
    }
}

fn valid_key(text: &str) -> bool {
    STANDARD.decode(text).is_ok_and(|bytes| bytes.len() == 32)
}

/// One network at one Control: the same id elsewhere is another network.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    control: String,
    id: String,
    static_key: String,
    sign_seed: String,
    /// The directory's name under [`NATIVE_DIR`].
    dir: String,
    /// The directory was made: from then on its absence is a loss.
    dir_made: bool,
    /// The native plane is active (§13.9): the network does not run on the compatibility plane.
    native: bool,
}

impl Network {
    fn valid(&self) -> bool {
        let name = self.dir.len() == 32 && self.dir.bytes().all(|byte| byte.is_ascii_hexdigit());
        valid_key(&self.static_key) && valid_key(&self.sign_seed) && name
    }
}

/// The managed device's state under one data folder.
pub struct DeviceState {
    dir: PathBuf,
}

impl DeviceState {
    pub fn new(data_dir: PathBuf) -> Self {
        Self { dir: data_dir }
    }

    /// The session as it was last saved, with the effects that restore the engine; a new one when nothing was ever
    /// saved. A state that cannot be read is an error, never a new session.
    pub fn open_session(
        &self,
        runtime_features: &[&str],
    ) -> Result<(Session, Vec<Effect>), String> {
        let Some(record) = self.load()? else {
            return Ok((Session::new(runtime_features), Vec::new()));
        };
        let bytes = STANDARD.decode(&record.session).map_err(|_| DAMAGED)?;
        Session::restore(runtime_features, &bytes).map_err(|error| error.to_string())
    }

    /// Performs [`Effect::Save`]. The networks' keys stay.
    pub fn save_session(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut record = self.load()?.unwrap_or(Record {
            version: VERSION,
            session: String::new(),
            networks: Vec::new(),
            compat: Vec::new(),
        });
        record.session = STANDARD.encode(bytes);
        self.store(&record)
    }

    /// `node.private_key` of the network `id` of `control` (standard base64), for the engine only: made on first use
    /// after the session was saved, durable before it is returned, and then kept for good, so that the public key
    /// Control knows never changes by itself.
    pub fn compat_key(&mut self, control: &str, id: &str) -> Result<String, String> {
        let mut record = self.load()?.ok_or(LOST)?;
        let known = record
            .compat
            .iter()
            .find(|key| key.control == control && key.id == id);
        if let Some(key) = known {
            return Ok(key.private_key.clone());
        }
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes)
            .map_err(|_| "the network keys could not be generated".to_string())?;
        let private_key = STANDARD.encode(bytes);
        record.compat.push(CompatKey {
            control: control.to_string(),
            id: id.to_string(),
            private_key: private_key.clone(),
        });
        self.store(&record)?;
        Ok(private_key)
    }

    /// This device's keys and graph directory for the network `id` of `control`, made on first use after the session
    /// was saved. The keys are durable before this returns them, so before any request that carries their public half.
    pub fn native_keys(&mut self, control: &str, id: &str) -> Result<NativeKeys, String> {
        let mut record = self.load()?.ok_or(LOST)?;
        let index = match position(&record, control, id) {
            Some(index) => index,
            None => {
                record.networks.push(new_network(control, id)?);
                self.store(&record)?;
                record.networks.len() - 1
            }
        };
        let network = &mut record.networks[index];
        let dir = self.dir.join(NATIVE_DIR).join(&network.dir);
        let there = match fs::metadata(&dir) {
            Ok(found) => found.is_dir(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(unreadable(&error)),
        };
        let keys = NativeKeys {
            static_key: network.static_key.clone(),
            sign_seed: network.sign_seed.clone(),
            dir,
        };
        match (there, network.dir_made) {
            (true, true) => {}
            (false, true) => return Err(GRAPH_LOST.to_string()),
            (_, false) => {
                make_dir(&keys.dir).map_err(|error| unsaved(&error))?;
                network.dir_made = true;
                self.store(&record)?;
            }
        }
        Ok(keys)
    }

    /// Performs [`Effect::ReplaceKeys`]: new keys for the network `id` of `control`, or for all its networks, durable
    /// before the next request. Only where Control revoked or refuses the old ones; the graph directory and the plane
    /// stay. A network that has no keys yet needs nothing.
    pub fn replace_keys(&mut self, control: &str, id: Option<&str>) -> Result<(), String> {
        let Some(mut record) = self.load()? else {
            return Ok(());
        };
        let mut changed = false;
        for network in &mut record.networks {
            if network.control != control || id.is_some_and(|id| network.id != id) {
                continue;
            }
            let fresh = new_network(control, &network.id)?;
            network.static_key = fresh.static_key;
            network.sign_seed = fresh.sign_seed;
            changed = true;
        }
        if changed {
            self.store(&record)?;
        }
        Ok(())
    }

    /// Whether the network runs on the native plane. An error is not "no": the caller starts neither plane.
    pub fn is_native(&self, control: &str, id: &str) -> Result<bool, String> {
        Ok(self.load()?.is_some_and(|record| {
            position(&record, control, id).is_some_and(|index| record.networks[index].native)
        }))
    }

    /// Records the plane: `true` before the native plane first runs, `false` only when Control says so.
    pub fn set_native(&mut self, control: &str, id: &str, native: bool) -> Result<(), String> {
        let mut record = self.load()?.ok_or(LOST)?;
        let index = position(&record, control, id).ok_or(LOST)?;
        record.networks[index].native = native;
        self.store(&record)
    }

    /// Removes everything, readable or not: the device is new again and needs a new credential. Only on the user's
    /// explicit word. A reset that stops half way leaves an error, and is done again.
    pub fn reset(&mut self) -> Result<(), String> {
        let removed = |result: io::Result<()>| match result {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(unsaved(&error)),
            _ => Ok(()),
        };
        removed(fs::remove_dir_all(self.dir.join(NATIVE_DIR)))?;
        removed(fs::remove_file(self.dir.join(FILE)))?;
        removed(fs::remove_file(self.dir.join(MARKER_FILE)))?;
        sync_dir(&self.dir).map_err(|error| unsaved(&error))
    }

    /// `None` only when nothing was ever saved.
    fn load(&self) -> Result<Option<Record>, String> {
        let bytes = match fs::read(self.dir.join(FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return match self.written_before() {
                    Ok(false) => Ok(None),
                    Ok(true) => Err(LOST.to_string()),
                    Err(error) => Err(unreadable(&error)),
                };
            }
            Err(error) => return Err(unreadable(&error)),
        };
        let bytes = open(&bytes)?;
        // The parse error is left out: it could quote the file.
        let record: Record = serde_json::from_slice(&bytes).map_err(|_| DAMAGED)?;
        if record.version != VERSION
            || !record.networks.iter().all(Network::valid)
            || !record.compat.iter().all(CompatKey::valid)
        {
            return Err(DAMAGED.to_string());
        }
        Ok(Some(record))
    }

    fn written_before(&self) -> io::Result<bool> {
        Ok(self.dir.join(MARKER_FILE).try_exists()? || self.dir.join(NATIVE_DIR).try_exists()?)
    }

    /// Replaces the file whole and durably, then leaves the marker.
    fn store(&self, record: &Record) -> Result<(), String> {
        let bytes = serde_json::to_vec(record).map_err(|_| DAMAGED)?;
        let bytes = seal(&bytes)?;
        write_durable(&self.dir.join(FILE), &bytes)?;
        let marker = self.dir.join(MARKER_FILE);
        if !marker.try_exists().map_err(|error| unreadable(&error))? {
            write_durable(&marker, b"")?;
        }
        sync_dir(&self.dir).map_err(|error| unsaved(&error))
    }
}

fn position(record: &Record, control: &str, id: &str) -> Option<usize> {
    record
        .networks
        .iter()
        .position(|network| network.control == control && network.id == id)
}

fn new_network(control: &str, id: &str) -> Result<Network, String> {
    let mut bytes = [0u8; 80];
    getrandom::getrandom(&mut bytes)
        .map_err(|_| "the network keys could not be generated".to_string())?;
    Ok(Network {
        control: control.to_string(),
        id: id.to_string(),
        static_key: STANDARD.encode(&bytes[..32]),
        sign_seed: STANDARD.encode(&bytes[32..64]),
        dir: bytes[64..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        dir_made: false,
        native: false,
    })
}

fn unreadable(error: &io::Error) -> String {
    format!("the mesh device state could not be read: {error}")
}

fn unsaved(error: &io::Error) -> String {
    format!("the mesh device state could not be saved: {error}")
}

/// Replaces an owner-only file. On Windows, where the folder cannot be flushed, the renamed file is flushed again,
/// which writes out its new name: losing it would lose keys whose public half Control already has.
fn write_durable(path: &Path, bytes: &[u8]) -> Result<(), String> {
    desktop_mitm::sessions::write_private(path, bytes)
        .map_err(|error| format!("the mesh device state could not be saved: {error}"))?;
    #[cfg(windows)]
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|error| unsaved(&error))?;
    Ok(())
}

/// Creates a graph directory, owner-only, and makes it durable. On Windows it takes the data folder's access list.
fn make_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    for parent in dir.ancestors().skip(1).take(2) {
        sync_dir(parent)?;
    }
    Ok(())
}

/// Makes a rename, creation or removal in `dir` durable.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    match fs::File::open(dir) {
        Ok(folder) => folder.sync_all(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Folders cannot be opened and flushed this way here; see [`write_durable`].
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn seal(bytes: &[u8]) -> Result<Vec<u8>, String> {
    crate::backend::session_key::crypt(bytes, true, WHAT)
}

#[cfg(windows)]
fn open(bytes: &[u8]) -> Result<Vec<u8>, String> {
    crate::backend::session_key::crypt(bytes, false, WHAT)
}

#[cfg(target_os = "android")]
fn seal(bytes: &[u8]) -> Result<Vec<u8>, String> {
    super::file_key()?.seal(bytes, WHAT)
}

#[cfg(target_os = "android")]
fn open(bytes: &[u8]) -> Result<Vec<u8>, String> {
    super::file_key()?.open(bytes, WHAT)
}

#[cfg(not(any(windows, target_os = "android")))]
fn seal(bytes: &[u8]) -> Result<Vec<u8>, String> {
    Ok(bytes.to_vec())
}

#[cfg(not(any(windows, target_os = "android")))]
fn open(bytes: &[u8]) -> Result<Vec<u8>, String> {
    Ok(bytes.to_vec())
}

#[cfg(test)]
#[path = "tests/device_state.rs"]
mod tests;
