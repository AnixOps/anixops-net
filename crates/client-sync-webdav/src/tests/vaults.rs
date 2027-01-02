use std::cell::RefCell;

use super::*;
use crate::{Condition, Entry, Fetched, RemotePath, StorageError, Warning};

fn vault_files(storage: &MemoryStorage) -> usize {
    let files = storage.files();
    files.iter().filter(|f| f.ends_with("/vault.json")).count()
}

#[test]
fn nothing_is_created_on_a_wrong_passphrase_or_a_failed_listing() {
    let (storage, _, _) = pair(&[], &[]);
    let mut c = Device::with(&[]);
    let wrong = c.enable(&storage, OTHER_PASS);
    assert_eq!(wrong, Err(Error::Sync(client_sync::Error::WrongPassphrase)));
    storage.fail_after(Some(0));
    assert!(c.enable(&storage, PASS).is_err());
    storage.fail_after(None);
    assert_eq!(vault_files(&storage), 1);
    assert!(!c.state().is_enabled());

    let empty = MemoryStorage::new();
    let short = c.enable(&empty, "short");
    assert_eq!(
        short,
        Err(Error::Sync(client_sync::Error::PassphraseTooShort))
    );
    assert!(empty.files().is_empty());
}

/// Lets another device enable right before the first `vault.json` is written.
struct Racing {
    storage: MemoryStorage,
    other: RefCell<Option<Device>>,
    after: RefCell<Option<Device>>,
}

impl Storage for Racing {
    fn list(&self, dir: &RemotePath, max: usize) -> Result<Vec<Entry>, StorageError> {
        self.storage.list(dir, max)
    }

    fn get(&self, file: &RemotePath, max: usize) -> Result<Fetched, StorageError> {
        self.storage.get(file, max)
    }

    fn put(
        &self,
        file: &RemotePath,
        bytes: &[u8],
        when: Condition<'_>,
    ) -> Result<(), StorageError> {
        let first = self.other.borrow_mut().take();
        if let Some(mut other) = first {
            done(other.enable(&self.storage, PASS));
            *self.after.borrow_mut() = Some(other);
        }
        self.storage.put(file, bytes, when)
    }

    fn mkdir(&self, dir: &RemotePath) -> Result<(), StorageError> {
        self.storage.mkdir(dir)
    }
}

#[test]
fn two_devices_creating_at_once_settle_on_the_smaller_vault() {
    for _ in 0..4 {
        let racing = Racing {
            storage: MemoryStorage::new(),
            other: RefCell::new(Some(Device::with(&["b"]))),
            after: RefCell::default(),
        };
        let mut a = Device::with(&["a"]);
        done(a.enable(&racing, PASS));
        let storage = racing.storage.clone();
        let mut b = racing.after.into_inner().unwrap();
        assert_eq!(vault_files(&storage), 2);
        for _ in 0..2 {
            for device in [&mut a, &mut b] {
                let report = device.sync(&storage);
                if report.warnings.contains(&Warning::SmallerVault) {
                    device.now += 1_000;
                    let now = device.now;
                    let mut engine = Engine::new(&storage, device);
                    done(engine.rechoose(PASS, &Deletions::default(), now));
                }
            }
        }
        assert_eq!(a.state().vault_id(), b.state().vault_id());
        a.sync(&storage);
        b.sync(&storage);
        assert_eq!(a.urls(), ["a", "b"]);
        assert_eq!(b.urls(), ["a", "b"]);
    }
}

fn change_passphrase(storage: &MemoryStorage, device: &mut Device) -> Result<(), Error> {
    Engine::new(storage, device).change_passphrase(PASS, OTHER_PASS)
}

#[test]
fn a_new_passphrase_keeps_the_key_and_an_old_vault_file_is_reported() {
    for no_etags in [false, true] {
        let (storage, mut a, mut b) = pair(&["a"], &[]);
        if no_etags {
            storage.without_etags();
        }
        let files = storage.files();
        let path = files.iter().find(|f| f.ends_with("/vault.json")).unwrap();
        let old = storage.read(path).unwrap();
        change_passphrase(&storage, &mut a).unwrap();
        assert!(b.sync(&storage).warnings.is_empty());
        let mut c = Device::with(&[]);
        done(c.enable(&storage, OTHER_PASS));
        assert_eq!(c.urls(), ["a"]);

        storage.write(path, old);
        assert!(a.sync(&storage).warnings.contains(&Warning::OldVault));
        // `b` never opened the newer file with a passphrase, so it has nothing to hold it to.
        assert!(b.sync(&storage).warnings.is_empty());
        assert_eq!(change_passphrase(&storage, &mut a), Err(Error::OldVault));
        let checked = Engine::new(&storage, &mut a).check_pinned_vault();
        assert_eq!(checked, Err(Error::OldVault));
    }
}

#[test]
fn a_reset_abandons_the_vault_for_good() {
    let (storage, mut a, mut b) = pair(&["a"], &["b"]);
    b.sync(&storage);
    let old = a.state().vault_id().unwrap().to_string();
    let same = Engine::new(&storage, &mut a).reset(PASS);
    assert_eq!(same, Err(Error::SamePassphrase));
    Engine::new(&storage, &mut a).reset(OTHER_PASS).unwrap();
    assert_ne!(a.state().vault_id(), Some(old.as_str()));
    assert!(!a.keys.contains_key(&old));
    assert!(
        a.sync(&storage).warnings.is_empty(),
        "the old folder is ignored"
    );

    Engine::new(&storage, &mut b).disable(true).unwrap();
    assert!(!b.state().is_enabled());
    assert!(b.keys.is_empty());
    done(b.enable(&storage, OTHER_PASS));
    assert_eq!(b.state().vault_id(), a.state().vault_id());
    assert!(!b.sync(&storage).warnings.contains(&Warning::SmallerVault));

    // A new device is told once, and not asked about the old folder afterwards.
    let mut c = Device::with(&[]);
    done(c.enable(&storage, OTHER_PASS));
    assert!(!c.sync(&storage).warnings.contains(&Warning::SmallerVault));
    assert_eq!(c.urls(), ["a", "b"]);
}

#[test]
fn a_missing_vault_is_an_error_and_not_recreated() {
    let (storage, mut a, _) = pair(&["a"], &[]);
    let vault = a.state().vault_id().unwrap().to_string();
    storage.remove(&format!("anixops-sync/vaults/{vault}"));
    let outcome = a.sync_with(&storage, &Deletions::default());
    assert_eq!(outcome, Err(Error::Sync(client_sync::Error::VaultMissing)));
    assert!(storage.files().is_empty());
}

#[test]
fn a_server_ignoring_conditions_still_works() {
    let storage = MemoryStorage::new();
    storage.ignoring_conditions();
    storage.without_etags();
    let (mut a, mut b) = (Device::with(&["a"]), Device::with(&["b"]));
    done(a.enable(&storage, PASS));
    done(b.enable(&storage, PASS));
    a.sync(&storage);
    assert_eq!(a.local, b.local);
    change_passphrase(&storage, &mut a).unwrap();
}
