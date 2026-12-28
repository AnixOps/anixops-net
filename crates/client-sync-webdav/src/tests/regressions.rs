//! Failures found in review: each of these lost data, split devices or locked a user out.

use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;
use crate::{Condition, Entry, Fetched, RemotePath, StorageError, Warning};

const THIRD_PASS: &str = "a third long passphrase";

fn reset(storage: &MemoryStorage, device: &mut Device, passphrase: &str) -> Result<(), Error> {
    Engine::new(storage, device).reset(passphrase)
}

fn rechoose(
    storage: &MemoryStorage,
    device: &mut Device,
    passphrase: &str,
) -> Result<Outcome, Error> {
    device.now += 1_000;
    let now = device.now;
    Engine::new(storage, device).rechoose(passphrase, &Deletions::default(), now)
}

fn vault_files(storage: &MemoryStorage) -> Vec<String> {
    let mut files = storage.files();
    files.retain(|f| f.ends_with("/vault.json"));
    files
}

#[test]
fn a_second_reset_with_the_same_passphrase_joins_the_first() {
    let (storage, mut a, mut b) = pair(&["a"], &["b"]);
    b.sync(&storage);
    reset(&storage, &mut a, OTHER_PASS).unwrap();
    reset(&storage, &mut b, OTHER_PASS).unwrap();
    assert_eq!(a.state().vault_id(), b.state().vault_id());
    assert_eq!(vault_files(&storage).len(), 2);
    b.local.insert("c".into(), "c".into());
    b.sync(&storage);
    a.sync(&storage);
    assert_eq!(a.urls(), ["a", "b", "c"]);
}

#[test]
fn two_resets_with_different_passphrases_can_be_brought_together() {
    let (storage, mut a, mut b) = pair(&["a"], &["b"]);
    b.sync(&storage);
    reset(&storage, &mut a, OTHER_PASS).unwrap();
    reset(&storage, &mut b, THIRD_PASS).unwrap();
    a.local.insert("c".into(), "c".into());
    b.local.insert("d".into(), "d".into());
    let warned_a = a.sync(&storage).warnings.contains(&Warning::SmallerVault);
    let warned_b = b.sync(&storage).warnings.contains(&Warning::SmallerVault);
    assert!(
        warned_a != warned_b,
        "the device with the larger vault is told"
    );
    if warned_a {
        done(rechoose(&storage, &mut a, THIRD_PASS));
    } else {
        done(rechoose(&storage, &mut b, OTHER_PASS));
    }
    assert_eq!(a.state().vault_id(), b.state().vault_id());
    for _ in 0..2 {
        a.sync(&storage);
        b.sync(&storage);
    }
    assert_eq!(a.urls(), ["a", "b", "c", "d"]);
    assert_eq!(a.local, b.local);
}

#[test]
fn a_reset_interrupted_before_pinning_takes_the_vault_it_made() {
    let (storage, mut a, _) = pair(&["a"], &[]);
    a.saves_left = Some(0);
    assert!(reset(&storage, &mut a, OTHER_PASS).is_err());
    a.saves_left = None;
    reset(&storage, &mut a, OTHER_PASS).unwrap();
    assert_eq!(vault_files(&storage).len(), 2);
    assert_eq!(a.keys.len(), 1);
    assert!(a.sync(&storage).warnings.is_empty());
}

/// One storage with two vaults of one passphrase, as after two devices created one at once. `y` is in the
/// smaller one. `x` is pinned to the larger one and has not seen `c`, which only that one holds.
fn split() -> (MemoryStorage, Device, Device) {
    let mut made = [MemoryStorage::new(), MemoryStorage::new()].map(|storage| {
        let mut device = Device::with(&[]);
        done(device.enable(&storage, PASS));
        (storage, device)
    });
    made.sort_by_key(|(_, device)| device.state().vault_id().map(str::to_string));
    let [(low, mut y), (high, mut x)] = made;
    y.local.insert("y".into(), "y".into());
    y.sync(&low);
    x.local.insert("x".into(), "x".into());
    x.sync(&high);
    let mut c = Device::with(&["c"]);
    done(c.enable(&high, PASS));
    for file in high.files() {
        low.write(&file, high.read(&file).unwrap());
    }
    (low, x, y)
}

#[test]
fn choosing_again_killed_at_any_save_keeps_what_the_left_vault_held() {
    for saves in 0.. {
        let (storage, mut x, mut y) = split();
        x.saves_left = Some(saves);
        let finished = rechoose(&storage, &mut x, PASS).is_ok();
        x.saves_left = None;
        if x.state().vault_id() != y.state().vault_id() {
            done(rechoose(&storage, &mut x, PASS));
        }
        x.sync(&storage);
        y.sync(&storage);
        assert_eq!(x.urls(), ["c", "x", "y"], "after {saves} saves");
        assert_eq!(x.local, y.local, "after {saves} saves");
        if finished {
            assert!(saves > 5);
            break;
        }
    }
}

#[test]
fn enabling_over_two_vaults_killed_at_any_save_keeps_both() {
    for saves in 0.. {
        let (storage, _, mut y) = split();
        let mut new = Device::with(&[]);
        new.saves_left = Some(saves);
        let finished = complete(&new.enable(&storage, PASS));
        new.saves_left = None;
        if !new.state().is_enabled() {
            done(new.enable(&storage, PASS));
        }
        new.sync(&storage);
        y.sync(&storage);
        assert_eq!(y.urls(), ["c", "x", "y"], "after {saves} saves");
        assert_eq!(new.local, y.local, "after {saves} saves");
        if finished {
            break;
        }
    }
}

#[test]
fn the_configuration_is_thawed_after_an_error_or_a_panic() {
    let (storage, mut a, mut b) = pair(&["a"], &[]);
    a.local.insert("c".into(), "c".into());
    a.sync(&storage);
    b.panic_on_apply = true;
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let _ = b.sync_with(&storage, &Deletions::default());
    }));
    assert!(outcome.is_err());
    assert_eq!(b.frozen, 0);
    b.panic_on_apply = false;
    b.saves_left = Some(0);
    assert!(b.sync_with(&storage, &Deletions::default()).is_err());
    assert_eq!(b.frozen, 0);
    b.saves_left = None;
    b.fail_freeze = true;
    b.local.remove("a");
    assert!(b.sync_with(&storage, &Deletions::default()).is_err());
    assert_eq!(b.frozen, 0);
}

#[test]
fn a_file_the_server_refuses_is_skipped_but_a_refused_login_is_not() {
    let (storage, mut a, mut b) = pair(&["a"], &["b"]);
    b.sync(&storage);
    let theirs = file_of(&b);
    for refusal in [StorageError::Forbidden, StorageError::Status(500)] {
        storage.refuse(&theirs, Some(refusal));
        let report = a.sync(&storage);
        assert!(report.warnings.contains(&Warning::UnreadableFile {
            device: b.state().device_id().to_string(),
            reason: Error::Storage(refusal),
        }));
    }
    for fatal in [
        StorageError::Auth,
        StorageError::Network,
        StorageError::Timeout,
    ] {
        storage.refuse(&theirs, Some(fatal));
        let outcome = a.sync_with(&storage, &Deletions::default());
        assert_eq!(outcome, Err(Error::Storage(fatal)));
    }
}

fn pending(outcome: Result<Outcome, Error>) -> crate::Confirmation {
    match outcome.unwrap() {
        Outcome::NeedsConfirmation(pending) => pending,
        Outcome::Done(report) => panic!("not asked: {report:?}"),
    }
}

fn mixed(pending: &crate::Confirmation) -> Deletions {
    let (confirmed, declined) = ["a", "b"]
        .into_iter()
        .zip(["c", "d"])
        .map(|(gone, kept)| (id(gone), id(kept)))
        .unzip();
    assert_eq!(pending.kinds.len(), 1);
    assert_eq!(pending.kinds[0].ids, pending.ids);
    assert_eq!(pending.ids.len(), 4);
    Deletions {
        confirmed,
        declined,
    }
}

#[test]
fn some_deletions_can_be_confirmed_and_others_declined() {
    let (storage, mut a, mut b) = pair(&["a", "b", "c", "d"], &[]);
    a.local.clear();
    let asked = pending(a.sync_with(&storage, &Deletions::default()));
    done(a.sync_with(&storage, &mixed(&asked)));
    assert_eq!(a.urls(), ["c", "d"]);
    b.sync(&storage);
    assert_eq!(b.urls(), ["c", "d"]);
}

#[test]
fn a_deletion_declined_without_the_network_is_put_back_at_once() {
    let (storage, mut a, mut b) = pair(&["a", "b", "c", "d", "e", "f"], &[]);
    a.local.retain(|url, _| url == "e" || url == "f");
    storage.fail_after(Some(0));
    let asked = pending(a.sync_with(&storage, &Deletions::default()));
    let answers = mixed(&asked);
    let now = a.now;
    let noted = Engine::new(&storage, &mut a).note_local_change(&answers, now);
    assert_eq!(noted, Ok(None));
    assert_eq!(a.urls(), ["c", "d", "e", "f"]);
    storage.fail_after(None);
    a.sync(&storage);
    b.sync(&storage);
    assert_eq!(b.urls(), ["c", "d", "e", "f"]);
}

/// Refuses to write device files.
struct NoUploads(MemoryStorage);

impl Storage for NoUploads {
    fn list(&self, dir: &RemotePath, max: usize) -> Result<Vec<Entry>, StorageError> {
        self.0.list(dir, max)
    }

    fn get(&self, file: &RemotePath, max: usize) -> Result<Fetched, StorageError> {
        self.0.get(file, max)
    }

    fn put(
        &self,
        file: &RemotePath,
        bytes: &[u8],
        when: Condition<'_>,
    ) -> Result<(), StorageError> {
        if file.segments().last().is_some_and(|f| f.ends_with(".bin")) {
            return Err(StorageError::Status(507));
        }
        self.0.put(file, bytes, when)
    }

    fn mkdir(&self, dir: &RemotePath) -> Result<(), StorageError> {
        self.0.mkdir(dir)
    }
}

#[test]
fn enabling_with_a_failed_upload_is_done_with_a_warning() {
    let storage = MemoryStorage::new();
    let mut a = Device::with(&["a"]);
    let report = done(a.enable(&NoUploads(storage.clone()), PASS));
    let failed = Warning::UploadFailed(Error::Storage(StorageError::Status(507)));
    assert!(report.warnings.contains(&failed));
    assert!(a.state().is_enabled());
    assert!(a.sync(&storage).uploaded);
}

#[test]
fn an_unauthenticated_generation_is_not_remembered() {
    let (storage, mut a, _) = pair(&["a"], &[]);
    let path = vault_files(&storage).remove(0);
    let original = storage.read(&path).unwrap();
    let mut forged: Value = serde_json::from_slice(&original).unwrap();
    forged["generation"] = json!(u64::MAX);
    storage.write(&path, encode(&forged));
    a.sync(&storage);
    storage.write(&path, original);
    assert!(a.sync(&storage).warnings.is_empty());
}

#[test]
fn a_smaller_vault_that_cannot_be_read_is_not_dismissed() {
    let (storage, _, _) = pair(&["a"], &[]);
    let path = "anixops-sync/vaults/0/vault.json";
    storage.write(path, br#"{"format":2}"#.to_vec());
    let mut c = Device::with(&[]);
    done(c.enable(&storage, PASS));
    assert!(c.sync(&storage).warnings.contains(&Warning::SmallerVault));
}

#[test]
fn turning_off_killed_at_any_save_leaves_no_key() {
    for saves in 0.. {
        let (storage, mut a, _) = pair(&["a"], &[]);
        a.saves_left = Some(saves);
        let finished = Engine::new(&storage, &mut a).disable(false).is_ok();
        a.saves_left = None;
        if a.state().is_enabled() {
            Engine::new(&storage, &mut a).disable(false).unwrap();
        }
        assert!(a.keys.is_empty(), "after {saves} saves");
        if finished {
            break;
        }
    }
}

#[test]
fn a_refused_own_file_is_not_written_over() {
    for refusal in [StorageError::Forbidden, StorageError::Status(429)] {
        let storage = MemoryStorage::new();
        let mut a = Device::with(&["a"]);
        done(a.enable(&storage, PASS));
        let mine = file_of(&a);
        let held = storage.read(&mine).unwrap();
        Engine::new(&storage, &mut a).disable(false).unwrap();
        // Only the file holds `a` now.
        a.local.clear();
        storage.refuse(&mine, Some(refusal));
        let report = done(a.enable(&storage, PASS));
        assert!(!report.uploaded);
        assert!(report.warnings.contains(&Warning::UnreadableFile {
            device: a.state().device_id().to_string(),
            reason: Error::Storage(refusal),
        }));
        assert!(report.warnings.contains(&Warning::OwnFileRefused(refusal)));
        assert!(!a.sync(&storage).uploaded);
        assert_eq!(storage.read(&mine), Some(held));
        storage.refuse(&mine, None);
        a.sync(&storage);
        assert_eq!(a.urls(), ["a"]);
    }
}

#[test]
fn a_reset_never_returns_to_a_merged_vault() {
    let (storage, mut x, _) = split();
    let larger = x.state().vault_id().unwrap().to_string();
    done(rechoose(&storage, &mut x, PASS));
    let smaller = x.state().vault_id().unwrap().to_string();
    Engine::new(&storage, &mut x)
        .change_passphrase(PASS, OTHER_PASS)
        .unwrap();
    // The vault merged above still opens with the first passphrase.
    assert_eq!(reset(&storage, &mut x, PASS), Err(Error::SamePassphrase));
    reset(&storage, &mut x, THIRD_PASS).unwrap();
    assert!(x.state().abandoned.contains(&larger));
    assert!(x.state().abandoned.contains(&smaller));
    Engine::new(&storage, &mut x).disable(false).unwrap();
    let again = x.enable(&storage, PASS);
    assert_eq!(again, Err(Error::Sync(client_sync::Error::WrongPassphrase)));
}

#[test]
fn a_vault_is_not_left_while_the_server_refuses_one_of_its_files() {
    for refusal in [StorageError::Forbidden, StorageError::Status(503)] {
        let (storage, mut x, y) = split();
        let larger = x.state().vault_id().unwrap().to_string();
        storage.refuse(&file_of(&x), Some(refusal));
        let outcome = rechoose(&storage, &mut x, PASS);
        assert_eq!(outcome, Err(Error::Storage(refusal)));
        assert_eq!(x.state().vault_id(), Some(larger.as_str()));
        assert!(x.keys.contains_key(&larger));

        x.now += 1_000;
        let now = x.now;
        let mut engine = Engine::new(&storage, &mut x);
        let outcome = engine.rechoose(PASS, &Deletions::default(), now);
        assert_eq!(outcome, Err(Error::Storage(refusal)));
        let named = engine.refused_files().to_vec();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].error, refusal);
        // Agreeing to leave the file does not cover it failing in another way.
        storage.refuse(&file_of(&x), Some(StorageError::Status(429)));
        let mut engine = Engine::new(&storage, &mut x).leaving_refused_files(named.clone());
        let outcome = engine.rechoose(PASS, &Deletions::default(), now + 1);
        assert_eq!(outcome, Err(Error::Storage(StorageError::Status(429))));
        assert!(x.keys.contains_key(&larger));
        storage.refuse(&file_of(&x), Some(refusal));
        let mut engine = Engine::new(&storage, &mut x).leaving_refused_files(named);
        done(engine.rechoose(PASS, &Deletions::default(), now + 2));
        assert_eq!(x.state().vault_id(), y.state().vault_id());
        assert!(!x.keys.contains_key(&larger));
    }
}

#[test]
fn enabling_is_done_when_the_first_round_fails_with_sync_on() {
    let storage = MemoryStorage::new();
    let mut a = Device::with(&["a"]);
    a.fail_freeze = true;
    let report = done(a.enable(&storage, PASS));
    let failed = Warning::FirstRoundFailed(Error::Host(KILLED));
    assert!(report.warnings.contains(&failed));
    assert!(a.state().is_enabled());
    a.fail_freeze = false;
    assert!(a.sync(&storage).uploaded);
}
