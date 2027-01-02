//! The app as the sync service sees it ([`Host`], [`SyncKeys`], [`LocalStore`]): the files are read and written
//! here, the configuration and the keychain are asked of the app through the [`Exchange`].

use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use client_sync::{kind, Base, Clock, DataKey, Document, LocalSet, Managed, Record};
use client_sync_host::mapping::Snapshot;
use client_sync_host::service::{DeviceStore, Host};
use client_sync_host::SyncKeys;
use client_sync_webdav::{HostError, LocalStore, SyncState};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::exchange::{lock, Exchange};
use crate::files::Files;
use crate::records::{self, AppSnapshot, RuleEntry};

const STATE_FILE: &str = "sync/state.json";
/// The replica and the clock together, sealed.
const REPLICA_FILE: &str = "sync/replica.bin";
/// Sealed.
const BASE_FILE: &str = "sync/base.bin";
const PASSWORD: &str = "password";

const UNREADABLE: HostError = HostError("the sync data on this device cannot be read");
const UNSAVED: HostError = HostError("the sync data on this device cannot be saved");
const BAD_REPLY: HostError = HostError("the app's reply cannot be understood");

#[derive(Serialize)]
struct ReplicaRef<'a> {
    replica: &'a Document,
    clock: &'a Clock,
}

#[derive(Deserialize)]
struct ReplicaFile {
    replica: Document,
    clock: Clock,
}

/// The app's keychain, by name: `password`, and `key.<vault id>` for a data key in base64.
pub(crate) struct Keychain(pub(crate) Arc<Exchange>);

impl Keychain {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>, HostError> {
        let reply = self.0.ask(json!({ "type": "secret.load", "name": name }))?;
        match reply {
            Value::Null => Ok(None),
            Value::String(value) => Ok(Some(Zeroizing::new(value))),
            _ => Err(BAD_REPLY),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<(), HostError> {
        let request = json!({ "type": "secret.store", "name": name, "value": value });
        self.0.ask(request).map(drop)
    }

    fn remove(&self, name: &str) -> Result<(), HostError> {
        let request = json!({ "type": "secret.delete", "name": name });
        self.0.ask(request).map(drop)
    }
}

fn key_name(vault_id: &str) -> String {
    format!("key.{vault_id}")
}

impl SyncKeys for Keychain {
    fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        let Some(text) = self.get(&key_name(vault_id))? else {
            return Ok(None);
        };
        let bytes = STANDARD.decode(text.as_bytes()).map_err(|_| BAD_REPLY)?;
        let bytes = Zeroizing::new(bytes);
        DataKey::from_bytes(&bytes).map(Some).map_err(|_| BAD_REPLY)
    }

    fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        let text = Zeroizing::new(STANDARD.encode(key.as_bytes()));
        self.set(&key_name(vault_id), &text)
    }

    fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.remove(&key_name(vault_id))
    }

    fn load_password(&mut self) -> Result<Option<String>, HostError> {
        Ok(self.get(PASSWORD)?.map(|password| password.to_string()))
    }

    fn store_password(&mut self, password: &str) -> Result<(), HostError> {
        self.set(PASSWORD, password)
    }

    fn delete_password(&mut self) -> Result<(), HostError> {
        self.remove(PASSWORD)
    }
}

#[derive(Default)]
struct Cache {
    snapshot: Option<AppSnapshot>,
    /// The count of local changes when it was asked for.
    changes: u64,
}

pub(crate) struct AppHost {
    pub(crate) exchange: Arc<Exchange>,
    pub(crate) files: Files,
    /// How often the app said that its configuration changed.
    changes: AtomicU64,
    /// The last snapshot, so that the worker does not ask for one at every look.
    cache: Mutex<Cache>,
}

impl AppHost {
    pub(crate) fn new(exchange: Arc<Exchange>, files: Files) -> Self {
        AppHost {
            exchange,
            files,
            changes: AtomicU64::new(0),
            cache: Mutex::default(),
        }
    }

    pub(crate) fn local_changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    /// Asks the app for its configuration.
    fn fetch(&self) -> Result<AppSnapshot, HostError> {
        let changes = self.changes.load(Ordering::SeqCst);
        let reply = self.exchange.ask(json!({ "type": "snapshot" }))?;
        let snapshot: AppSnapshot = serde_json::from_value(reply).map_err(|_| BAD_REPLY)?;
        let mut cache = lock(&self.cache);
        // A reply that was overtaken by a newer one is not kept.
        let newest = cache
            .snapshot
            .as_ref()
            .is_none_or(|held| held.revision <= snapshot.revision);
        if newest {
            cache.snapshot = Some(snapshot.clone());
            cache.changes = changes;
        }
        Ok(snapshot)
    }

    /// `None` when there is no snapshot or the app has since reported a change.
    fn fresh(&self) -> Option<AppSnapshot> {
        let cache = lock(&self.cache);
        let current = cache.changes == self.changes.load(Ordering::SeqCst);
        cache.snapshot.clone().filter(|_| current)
    }

    fn read_parsed<T: DeserializeOwned>(&self, file: &str) -> Result<Option<T>, HostError> {
        let plain = self.files.read_sealed(file).map_err(|_| UNREADABLE)?;
        Ok(plain.and_then(|plain| serde_json::from_slice(&plain).ok()))
    }

    fn write_parsed<T: Serialize>(&self, file: &str, value: &T) -> Result<(), HostError> {
        let plain = Zeroizing::new(serde_json::to_vec(value).map_err(|_| UNSAVED)?);
        self.files.write_sealed(file, &plain).map_err(|_| UNSAVED)
    }

    /// The saved sync state's bytes; `None` when there are none.
    fn state_bytes(&self) -> Result<Option<Vec<u8>>, HostError> {
        match self.files.read(STATE_FILE) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(UNREADABLE),
        }
    }

    /// The applied base; `None` when there is none or it is damaged, as the engine then joins anew. A file that
    /// cannot be read now is an error.
    fn base(&self) -> Result<Option<Base>, HostError> {
        self.read_parsed(BASE_FILE)
    }

    /// The identifiers of the `rules` the app would not take: each is checked before the list is put together,
    /// so that one it refuses does not hold back the others. Without an answer none is taken.
    fn refused(&self, rules: Vec<(String, RuleEntry)>) -> BTreeSet<String> {
        if rules.is_empty() {
            return BTreeSet::new();
        }
        let (ids, rows): (Vec<String>, Vec<RuleEntry>) = rules.into_iter().unzip();
        let reply = self.exchange.ask(json!({ "type": "check", "rules": rows }));
        let reply = reply.ok().and_then(|reply| {
            let list = reply.get("refused")?.clone();
            serde_json::from_value::<Vec<usize>>(list).ok()
        });
        match reply {
            Some(refused) => refused
                .into_iter()
                .filter_map(|index| ids.get(index).cloned())
                .collect(),
            None => ids.into_iter().collect(),
        }
    }

    fn remove(&self, file: &str) -> Result<(), HostError> {
        self.files.remove(file).map_err(|_| UNSAVED)
    }
}

impl Host for AppHost {
    fn device<'a>(&'a self, keys: &'a mut dyn SyncKeys) -> Box<dyn DeviceStore + 'a> {
        Box::new(Device {
            host: self,
            keys,
            read: None,
            lost: BTreeSet::new(),
            forgotten: BTreeSet::new(),
            rejected: Vec::new(),
        })
    }

    /// When the app cannot be asked, the last answer stands.
    fn view(&self) -> Snapshot {
        let snapshot = self
            .fresh()
            .or_else(|| self.fetch().ok())
            .or_else(|| lock(&self.cache).snapshot.clone());
        let (Some(snapshot), Ok(base)) = (snapshot, self.base()) else {
            return records::unread();
        };
        let base = base.as_ref();
        snapshot.records(base, &snapshot.lost(base))
    }

    /// The system's certificate check is a later step (`cloud-sync-apple.md` §9, step 5).
    fn ca_roots(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn read_file(&self, name: &str) -> io::Result<Vec<u8>> {
        self.files.read(name)
    }

    fn write_file(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.files.write(name, bytes)
    }

    fn remove_file(&self, name: &str) -> io::Result<()> {
        self.files.remove(name)
    }
}

/// The app for one operation of the engine. The app is not held still while "frozen": an `apply` names the
/// revision of the snapshot it was made from, and the app refuses it when the configuration has changed since.
struct Device<'a> {
    host: &'a AppHost,
    keys: &'a mut dyn SyncKeys,
    /// The snapshot the engine compared last.
    read: Option<AppSnapshot>,
    /// The kinds of `read` that were lost ([`AppSnapshot::lost`]), for applying against it.
    lost: BTreeSet<&'static str>,
    /// What [`LocalStore::load_base`] took out of the base, which the engine saves only after reading.
    forgotten: BTreeSet<&'static str>,
    /// The rule records the last apply left out.
    rejected: Vec<String>,
}

fn apply_request(revision: u64, changes: &records::Changes) -> Option<Value> {
    let mut request = serde_json::to_value(changes).ok()?;
    let object = request.as_object_mut()?;
    object.insert("type".to_string(), json!("apply"));
    object.insert("revision".to_string(), json!(revision));
    Some(request)
}

impl DeviceStore for Device<'_> {
    fn local(&mut self) -> &mut dyn LocalStore {
        self
    }

    /// The state goes last, so that an interrupted call can be repeated.
    fn discard_damaged_state(&mut self) -> Result<bool, HostError> {
        let damaged = self
            .host
            .state_bytes()?
            .is_some_and(|bytes| serde_json::from_slice::<SyncState>(&bytes).is_err());
        if damaged {
            self.host.remove(BASE_FILE)?;
            self.host.remove(REPLICA_FILE)?;
            self.host.remove(STATE_FILE)?;
        }
        Ok(damaged)
    }
}

impl LocalStore for Device<'_> {
    fn managed(&self) -> Managed {
        records::managed()
    }

    fn freeze(&mut self) -> Result<(), HostError> {
        Ok(())
    }

    fn thaw(&mut self) {}

    fn read_local(&mut self) -> Result<LocalSet, HostError> {
        let snapshot = self.host.fetch()?;
        let mut base = self.host.base()?;
        if let Some(base) = &mut base {
            records::forget(base, &self.forgotten);
        }
        self.lost = snapshot.lost(base.as_ref());
        let local = snapshot.records(base.as_ref(), &self.lost).into_local_set();
        self.read = Some(snapshot);
        Ok(local)
    }

    /// What was applied is told by reading the configuration back, also after the app refused or failed in part.
    fn apply(&mut self, records: &[&Record]) -> BTreeSet<String> {
        self.rejected.clear();
        // A base that cannot be read now changes nothing, and the round tries again.
        let (Some(read), Ok(base)) = (&self.read, self.host.base()) else {
            return BTreeSet::new();
        };
        let base = base.as_ref();
        let to_check = read.rules_to_check(records, base, &self.lost);
        let refused = self.host.refused(to_check);
        let changes = read.changes(records, base, &refused, &self.lost);
        let now = if changes.nothing() {
            read.clone()
        } else {
            let Some(request) = apply_request(read.revision, &changes) else {
                return BTreeSet::new();
            };
            // A refusal shows in what is read back.
            let _ = self.host.exchange.ask(request);
            let Ok(now) = self.host.fetch() else {
                return BTreeSet::new();
            };
            now
        };
        let mut applied = now.records(base, &self.lost).reflected(records);
        if !now.rules_held(&changes) {
            for record in records.iter().filter(|record| record.kind == kind::RULE) {
                applied.remove(&record.id);
            }
        }
        let left_out = changes.rules_left_out().iter();
        self.rejected = left_out
            .filter(|id| !applied.contains(*id))
            .cloned()
            .collect();
        applied
    }

    fn rejected(&mut self) -> Vec<String> {
        std::mem::take(&mut self.rejected)
    }

    fn load_state(&mut self) -> Result<Option<SyncState>, HostError> {
        match self.host.state_bytes()? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| UNREADABLE),
            None => Ok(None),
        }
    }

    fn save_state(&mut self, state: &SyncState) -> Result<(), HostError> {
        let bytes = serde_json::to_vec(state).map_err(|_| UNSAVED)?;
        self.host
            .files
            .write(STATE_FILE, &bytes)
            .map_err(|_| UNSAVED)
    }

    fn load_replica(&mut self) -> Result<Option<(Document, Clock)>, HostError> {
        let file: Option<ReplicaFile> = self.host.read_parsed(REPLICA_FILE)?;
        Ok(file.map(|file| (file.replica, file.clock)))
    }

    fn save_replica(&mut self, replica: &Document, clock: &Clock) -> Result<(), HostError> {
        self.host
            .write_parsed(REPLICA_FILE, &ReplicaRef { replica, clock })
    }

    /// Without what the app lost: it is restored by the next apply, and its absence is no deletion.
    fn load_base(&mut self) -> Result<Option<Base>, HostError> {
        self.forgotten.clear();
        let Some(mut base) = self.host.base()? else {
            return Ok(None);
        };
        self.forgotten = self.host.fetch()?.lost(Some(&base));
        records::forget(&mut base, &self.forgotten);
        Ok(Some(base))
    }

    fn save_base(&mut self, base: &Base) -> Result<(), HostError> {
        self.host.write_parsed(BASE_FILE, base)
    }

    fn delete_base(&mut self) -> Result<(), HostError> {
        self.host.remove(BASE_FILE)
    }

    fn delete_replica(&mut self) -> Result<(), HostError> {
        self.host.remove(REPLICA_FILE)
    }

    fn load_key(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        self.keys.load(vault_id)
    }

    fn store_key(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        self.keys.store(vault_id, key)
    }

    fn delete_key(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.keys.delete(vault_id)
    }
}
