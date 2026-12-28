//! Devices syncing through one storage in memory, with the storage failing and the process dying.

mod faults;
mod flows;
mod regressions;
mod vaults;

use std::collections::{BTreeMap, BTreeSet};

use client_sync::{
    kind, record_id, Base, Clock, DataKey, Document, LocalRecord, LocalSet, Managed, Record,
};
use serde_json::{json, Value};

use crate::{
    Deletions, Engine, Error, HostError, LocalStore, MemoryStorage, Outcome, Report, Storage,
    SyncState, Warning,
};

pub(crate) const PASS: &str = "correct horse battery";
pub(crate) const OTHER_PASS: &str = "another long passphrase";
const KILLED: HostError = HostError("killed");

/// A device: its configuration (address to name) and what it persisted, as bytes, so that every load is a
/// restart.
#[derive(Default, Clone)]
pub(crate) struct Device {
    pub(crate) local: BTreeMap<String, String>,
    state: Option<Vec<u8>>,
    replica: Option<(Vec<u8>, Vec<u8>)>,
    base: Option<Vec<u8>>,
    pub(crate) keys: BTreeMap<String, Vec<u8>>,
    /// The saves that still succeed before the process is killed; `None` for all.
    pub(crate) saves_left: Option<usize>,
    pub(crate) now: u64,
    /// The freezes not yet thawed.
    pub(crate) frozen: usize,
    pub(crate) fail_freeze: bool,
    pub(crate) panic_on_apply: bool,
}

fn encode<T: serde::Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> T {
    serde_json::from_slice(bytes).unwrap()
}

pub(crate) fn id(url: &str) -> String {
    record_id(kind::SOURCE, &[url])
}

impl Device {
    pub(crate) fn with(urls: &[&str]) -> Device {
        let mut device = Device {
            now: 1_000_000,
            ..Device::default()
        };
        for url in urls {
            device.local.insert((*url).to_string(), (*url).to_string());
        }
        device
    }

    pub(crate) fn state(&self) -> SyncState {
        self.state.as_deref().map(decode).unwrap_or_default()
    }

    pub(crate) fn urls(&self) -> Vec<&str> {
        self.local.keys().map(String::as_str).collect()
    }

    fn save(&mut self) -> Result<(), HostError> {
        match self.saves_left {
            Some(0) => Err(KILLED),
            Some(left) => {
                self.saves_left = Some(left - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub(crate) fn enable(
        &mut self,
        storage: &dyn Storage,
        passphrase: &str,
    ) -> Result<Outcome, Error> {
        self.now += 1_000;
        let now = self.now;
        Engine::new(storage, self).enable(passphrase, now)
    }

    pub(crate) fn sync_with(
        &mut self,
        storage: &dyn Storage,
        answers: &Deletions,
    ) -> Result<Outcome, Error> {
        self.now += 1_000;
        let now = self.now;
        Engine::new(storage, self).sync(answers, now)
    }

    /// A round that must finish.
    pub(crate) fn sync(&mut self, storage: &MemoryStorage) -> Report {
        done(self.sync_with(storage, &Deletions::default()))
    }
}

pub(crate) fn done(outcome: Result<Outcome, Error>) -> Report {
    match outcome.unwrap() {
        Outcome::Done(report) => report,
        Outcome::NeedsConfirmation(pending) => panic!("asked about {pending:?}"),
    }
}

/// Whether an operation got through with nothing left for later.
pub(crate) fn complete(outcome: &Result<Outcome, Error>) -> bool {
    let left = |w: &Warning| matches!(w, Warning::FirstRoundFailed(_) | Warning::UploadFailed(_));
    matches!(outcome, Ok(Outcome::Done(report)) if !report.warnings.iter().any(left))
}

impl LocalStore for Device {
    fn managed(&self) -> Managed {
        Managed::new().kind(kind::SOURCE, &["url", "name"])
    }

    fn freeze(&mut self) -> Result<(), HostError> {
        if self.fail_freeze {
            return Err(KILLED);
        }
        self.frozen += 1;
        Ok(())
    }

    fn thaw(&mut self) {
        self.frozen -= 1;
    }

    fn read_local(&mut self) -> Result<LocalSet, HostError> {
        let records = self.local.iter().map(|(url, name)| {
            let payload = json!({ "url": url, "name": name });
            LocalRecord::new(kind::SOURCE, &[url], payload)
        });
        Ok(LocalSet::new(records.collect()))
    }

    fn apply(&mut self, records: &[&Record]) -> BTreeSet<String> {
        assert!(!self.panic_on_apply, "told to panic");
        assert_eq!(self.frozen, 1, "applied while not frozen");
        let mut applied = BTreeSet::new();
        for record in records {
            if record.deleted {
                self.local.retain(|url, _| id(url) != record.id);
            } else {
                let text = |name: &str| record.payload.get(name).and_then(Value::as_str);
                let (Some(url), Some(name)) = (text("url"), text("name")) else {
                    continue;
                };
                self.local.insert(url.to_string(), name.to_string());
            }
            applied.insert(record.id.clone());
        }
        applied
    }

    fn load_state(&mut self) -> Result<Option<SyncState>, HostError> {
        Ok(self.state.as_deref().map(decode))
    }

    fn save_state(&mut self, state: &SyncState) -> Result<(), HostError> {
        self.save()?;
        self.state = Some(encode(state));
        Ok(())
    }

    fn load_replica(&mut self) -> Result<Option<(Document, Clock)>, HostError> {
        let held = self.replica.as_ref();
        Ok(held.map(|(replica, clock)| (decode(replica), decode(clock))))
    }

    fn save_replica(&mut self, replica: &Document, clock: &Clock) -> Result<(), HostError> {
        self.save()?;
        self.replica = Some((encode(replica), encode(clock)));
        Ok(())
    }

    fn load_base(&mut self) -> Result<Option<Base>, HostError> {
        Ok(self.base.as_deref().map(decode))
    }

    fn save_base(&mut self, base: &Base) -> Result<(), HostError> {
        self.save()?;
        self.base = Some(encode(base));
        Ok(())
    }

    fn delete_base(&mut self) -> Result<(), HostError> {
        self.save()?;
        self.base = None;
        Ok(())
    }

    fn delete_replica(&mut self) -> Result<(), HostError> {
        self.save()?;
        self.replica = None;
        Ok(())
    }

    fn load_key(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        let bytes = self.keys.get(vault_id);
        Ok(bytes.map(|bytes| DataKey::from_bytes(bytes).unwrap()))
    }

    fn store_key(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        self.save()?;
        self.keys
            .insert(vault_id.to_string(), key.as_bytes().to_vec());
        Ok(())
    }

    fn delete_key(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.save()?;
        self.keys.remove(vault_id);
        Ok(())
    }
}

/// Two devices syncing the same vault, the first with `a`, the second with `b`.
pub(crate) fn pair(a: &[&str], b: &[&str]) -> (MemoryStorage, Device, Device) {
    let storage = MemoryStorage::new();
    let (mut first, mut second) = (Device::with(a), Device::with(b));
    done(first.enable(&storage, PASS));
    done(second.enable(&storage, PASS));
    first.sync(&storage);
    (storage, first, second)
}

/// The path of a device's file in its pinned vault.
pub(crate) fn file_of(device: &Device) -> String {
    let state = device.state();
    format!(
        "anixops-sync/vaults/{}/devices/{}.bin",
        state.vault_id().unwrap(),
        state.device_id()
    )
}
