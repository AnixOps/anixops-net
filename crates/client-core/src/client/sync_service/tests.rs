use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use client_sync::DataKey;
use client_sync_host::service::{Commands, SyncService, SyncSetup, ACCOUNT_FILE};
use client_sync_webdav::{
    Condition, Entry, Fetched, HostError, MemoryStorage, RemotePath, Storage, StorageError,
};
use serde_json::{json, Value};

use crate::backend::sync::SyncKeys;
use crate::client::{Client, Config, Platform};

const PASSWORD: &str = "app-password-93417";
const PASSPHRASE: &str = "correct horse battery staple";

struct Plain;

impl Platform for Plain {}

#[derive(Default)]
struct Kept {
    keys: BTreeMap<String, Vec<u8>>,
    password: Option<String>,
    /// Makes the next `store_password` fail: `true` after the password was stored, `false` before.
    fail_store: Option<bool>,
}

struct Keys(Arc<Mutex<Kept>>);

impl SyncKeys for Keys {
    fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        let kept = self.0.lock().unwrap();
        let bytes = kept.keys.get(vault_id);
        Ok(bytes.and_then(|bytes| DataKey::from_bytes(bytes).ok()))
    }

    fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        let bytes = key.as_bytes().to_vec();
        self.0.lock().unwrap().keys.insert(vault_id.into(), bytes);
        Ok(())
    }

    fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.0.lock().unwrap().keys.remove(vault_id);
        Ok(())
    }

    fn load_password(&mut self) -> Result<Option<String>, HostError> {
        Ok(self.0.lock().unwrap().password.clone())
    }

    fn store_password(&mut self, password: &str) -> Result<(), HostError> {
        let mut kept = self.0.lock().unwrap();
        let failure = kept.fail_store.take();
        if failure != Some(false) {
            kept.password = Some(password.into());
        }
        match failure {
            Some(_) => Err(HostError("the password cannot be stored")),
            None => Ok(()),
        }
    }

    fn delete_password(&mut self) -> Result<(), HostError> {
        self.0.lock().unwrap().password = None;
        Ok(())
    }
}

/// The second field makes an upload of a device's file panic.
struct Server(Arc<MemoryStorage>, Arc<AtomicBool>);

impl Storage for Server {
    fn list(&self, dir: &RemotePath, max: usize) -> Result<Vec<Entry>, StorageError> {
        self.0.list(dir, max)
    }

    fn get(&self, file: &RemotePath, max_bytes: usize) -> Result<Fetched, StorageError> {
        self.0.get(file, max_bytes)
    }

    fn put(
        &self,
        file: &RemotePath,
        bytes: &[u8],
        condition: Condition<'_>,
    ) -> Result<(), StorageError> {
        let device_file = file.segments().iter().any(|part| part == "devices");
        if device_file && self.1.load(Ordering::Relaxed) {
            panic!("upload");
        }
        self.0.put(file, bytes, condition)
    }

    fn mkdir(&self, dir: &RemotePath) -> Result<(), StorageError> {
        self.0.mkdir(dir)
    }
}

struct Device {
    client: Arc<Client>,
    service: Arc<SyncService>,
    server: Arc<MemoryStorage>,
    kept: Arc<Mutex<Kept>>,
    /// How often a storage was asked for.
    connects: Arc<AtomicUsize>,
    /// While set, uploading this device's file panics.
    panics: Arc<AtomicBool>,
    dir: PathBuf,
}

fn device(name: &str) -> Device {
    let dir = std::env::temp_dir().join(format!("anixops-sync-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(Plain),
    );
    let server = Arc::new(MemoryStorage::new());
    let kept = Arc::new(Mutex::new(Kept::default()));
    let connects = Arc::new(AtomicUsize::new(0));
    let panics = Arc::new(AtomicBool::new(false));
    let (storage, asked, panicking) = (server.clone(), connects.clone(), panics.clone());
    let setup = SyncSetup::with_connect(
        Box::new(Keys(kept.clone())),
        Box::new(move |_, _, _| {
            asked.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(Server(storage.clone(), panicking.clone())))
        }),
    );
    let service = client.install_sync(setup).unwrap();
    Device {
        client,
        service,
        server,
        kept,
        connects,
        panics,
        dir,
    }
}

impl Device {
    fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        self.client.invoke(command, args)
    }

    fn enable(&self) -> Result<Value, String> {
        self.invoke(
            "sync_enable",
            json!({
                "url": "https://dav.example/me/",
                "username": "me",
                "password": PASSWORD,
                "passphrase": PASSPHRASE,
            }),
        )
    }
}

/// Whether any file below `dir` holds `text`.
fn written(dir: &Path, text: &str) -> bool {
    fs::read_dir(dir).unwrap().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return written(&path, text);
        }
        let bytes = fs::read(path).unwrap_or_default();
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    })
}

#[test]
fn a_service_that_was_not_started_has_no_commands() {
    let dir = std::env::temp_dir().join(format!("anixops-sync-unstarted-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(Plain),
    );
    assert!(client.invoke("sync_status", Value::Null).is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn while_off_nothing_is_connected_or_written() {
    let device = device("off");
    let status = device.invoke("sync_status", Value::Null).unwrap();
    assert_eq!(status["enabled"], false);
    device
        .service
        .tick(&*device.client, Instant::now() + Duration::from_secs(3600));
    assert_eq!(
        device.invoke("sync_now", Value::Null),
        Err("sync.not_enabled".to_string())
    );
    assert_eq!(device.connects.load(Ordering::Relaxed), 0);
    assert!(!device.dir.join("sync").exists());
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn enabling_keeps_the_password_in_the_key_store_and_disabling_removes_it() {
    let device = device("enable");
    let status = device.enable().unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["error"], Value::Null);
    assert!(!device.server.files().is_empty());
    assert!(!written(&device.dir, PASSWORD));
    assert!(!written(&device.dir, PASSPHRASE));
    assert!(!status.to_string().contains(PASSWORD));

    let status = device.invoke("sync_disable", Value::Null).unwrap();
    assert_eq!(status["enabled"], false);
    assert!(device.kept.lock().unwrap().password.is_none());
    assert!(device.kept.lock().unwrap().keys.is_empty());
    assert!(!device.dir.join(ACCOUNT_FILE).exists());
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn an_enable_that_fails_leaves_nothing_behind() {
    let device = device("enable-fails");
    device.server.fail_after(Some(0));
    assert!(device.enable().is_err());
    assert!(device.kept.lock().unwrap().password.is_none());
    assert!(!device.dir.join(ACCOUNT_FILE).exists());
    let status = device.invoke("sync_status", Value::Null).unwrap();
    assert_eq!(status["enabled"], false);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_panic_after_sync_was_saved_as_on_keeps_the_account_and_password() {
    let device = device("enable-panics");
    device.panics.store(true, Ordering::Relaxed);
    assert_eq!(device.enable(), Err("sync.host".to_string()));
    let status = device.invoke("sync_status", Value::Null).unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["running"], false);
    assert_eq!(status["error"], "host");
    assert_eq!(status["username"], "me");

    // A retry must not remove what the saved state needs.
    assert_eq!(device.enable(), Err("sync.already_enabled".to_string()));
    assert!(device.kept.lock().unwrap().password.is_some());
    assert!(device.dir.join(ACCOUNT_FILE).exists());
    device.panics.store(false, Ordering::Relaxed);
    let status = device.invoke("sync_now", Value::Null).unwrap();
    assert_eq!(status["error"], Value::Null);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn disabling_while_off_removes_a_left_account_from_the_status_too() {
    let device = device("left-account");
    device.enable().unwrap();
    let account = fs::read(device.dir.join(ACCOUNT_FILE)).unwrap();
    device.invoke("sync_disable", Value::Null).unwrap();
    // As an interrupted turning off leaves it, read by a service that starts again.
    fs::write(device.dir.join(ACCOUNT_FILE), account).unwrap();
    let service = SyncService::new(
        SyncSetup::new(Box::new(Keys(device.kept.clone()))),
        &*device.client,
    );
    let invoke = |command| {
        service
            .invoke(&*device.client, command, serde_json::json!({}))
            .unwrap()
            .unwrap()
    };
    assert_eq!(invoke("sync_status")["username"], "me");
    assert_eq!(invoke("sync_disable")["username"], Value::Null);
    assert!(!device.dir.join(ACCOUNT_FILE).exists());
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_password_that_cannot_be_read_is_an_error_and_changes_nothing() {
    let device = device("no-password");
    device.enable().unwrap();
    device.kept.lock().unwrap().password = None;
    assert_eq!(
        device.invoke("sync_now", Value::Null),
        Err("sync.password".to_string())
    );
    let status = device.invoke("sync_status", Value::Null).unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["error"], "password");
    assert!(device.dir.join(ACCOUNT_FILE).exists());
    assert!(!device.kept.lock().unwrap().keys.is_empty());
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_local_change_is_synced_after_a_quiet_moment() {
    let device = device("change");
    device.enable().unwrap();
    let start = Instant::now();
    device.service.tick(&*device.client, start);
    device.client.backend().set_block_quic(true).unwrap();
    device.service.tick(&*device.client, start);
    let before = device.connects.load(Ordering::Relaxed);
    device
        .service
        .tick(&*device.client, start + Duration::from_secs(11));
    assert_eq!(device.connects.load(Ordering::Relaxed), before + 1);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn an_argument_error_does_not_quote_the_arguments() {
    let device = device("arguments");
    assert_eq!(
        device.invoke("sync_enable", json!({ "password": 93417 })),
        Err("sync.arguments".to_string())
    );
    let _ = fs::remove_dir_all(&device.dir);
}

const RULES: &str = "DOMAIN,a.example,DIRECT\nDOMAIN,b.example,DIRECT\n";

#[test]
fn an_answered_question_does_not_come_back_after_a_round_that_failed() {
    let device = device("answered");
    device.client.backend().save_my_rules(RULES).unwrap();
    device.enable().unwrap();
    device.client.backend().save_my_rules("").unwrap();
    let status = device.invoke("sync_now", Value::Null).unwrap();
    let ids = status["pendingDeletions"]["kinds"][0]["ids"].clone();
    assert!(ids.is_array(), "{status}");

    // The answer is recorded before the server is asked for anything.
    device.server.fail_after(Some(0));
    assert_eq!(
        device.invoke("sync_answer_deletions", json!({ "confirm": ids })),
        Err("sync.network".to_string())
    );
    let status = device.invoke("sync_status", Value::Null).unwrap();
    assert_eq!(status["pendingDeletions"], Value::Null);
    let _ = fs::remove_dir_all(&device.dir);
}

/// The path of this device's own file on the server, when it is the only device.
fn own_file(device: &Device) -> String {
    let files = device.server.files();
    let own = files.into_iter().find(|path| path.contains("/devices/"));
    own.unwrap()
}

#[test]
fn a_reset_that_leaves_unreadable_files_still_needs_the_sync_before_it() {
    let device = device("reset-after-failure");
    device.enable().unwrap();
    let before = device.server.files();
    // The round fails on this file; a reset would not read it.
    device
        .server
        .refuse(&own_file(&device), Some(StorageError::Network));
    assert_eq!(
        device.invoke(
            "sync_reset",
            json!({ "passphrase": "another long passphrase", "leaveUnreadable": true }),
        ),
        Err("sync.network".to_string())
    );
    assert_eq!(device.server.files(), before);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_damaged_state_can_be_turned_off_and_sync_turned_on_again() {
    let device = device("damaged-state");
    device.enable().unwrap();
    fs::write(device.dir.join("sync/state.json"), b"damaged").unwrap();
    assert_eq!(device.enable(), Err("sync.already_enabled".to_string()));
    let status = device.invoke("sync_disable", Value::Null).unwrap();
    assert_eq!(status["enabled"], false);
    assert!(!device.dir.join("sync/state.json").exists());
    assert!(!device.dir.join(ACCOUNT_FILE).exists());
    assert_eq!(device.enable().unwrap()["enabled"], true);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_round_that_could_not_write_this_devices_file_is_no_success() {
    let device = device("own-refused");
    device.enable().unwrap();
    device.service.forget_last_success();
    device
        .server
        .refuse(&own_file(&device), Some(StorageError::Forbidden));
    let status = device.invoke("sync_now", Value::Null).unwrap();
    assert_eq!(status["error"], "forbidden");
    assert_eq!(status["lastSuccessMs"], Value::Null);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_look_that_ends_after_sync_was_turned_off_leaves_no_error() {
    let device = device("late-note");
    device.enable().unwrap();
    device.invoke("sync_disable", Value::Null).unwrap();
    // As the worker does when its tick began before the disable.
    device.service.note(&*device.client);
    let status = device.invoke("sync_status", Value::Null).unwrap();
    assert_eq!(status["error"], Value::Null);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn the_webdav_password_changes_while_sync_stays_on() {
    let device = device("change-account");
    device.client.backend().save_my_rules(RULES).unwrap();
    device.enable().unwrap();
    let keys = device.kept.lock().unwrap().keys.clone();
    let state = fs::read(device.dir.join("sync/state.json")).unwrap();

    let status = device
        .invoke(
            "sync_change_account",
            json!({ "password": "new-password-55102" }),
        )
        .unwrap();
    assert_eq!(status["error"], Value::Null);
    assert_eq!(status["url"], "https://dav.example/me/");
    assert_eq!(status["username"], "me");
    assert!(!status.to_string().contains("55102"));
    assert!(!written(&device.dir, "new-password-55102"));
    let kept = device.kept.lock().unwrap();
    assert_eq!(kept.password.as_deref(), Some("new-password-55102"));
    assert_eq!(kept.keys, keys);
    drop(kept);
    let after: Value =
        serde_json::from_slice(&fs::read(device.dir.join("sync/state.json")).unwrap()).unwrap();
    let before: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(after["vault"], before["vault"]);
    assert_eq!(after["device_id"], before["device_id"]);
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn an_account_without_the_vault_or_refused_is_not_taken() {
    let device = device("change-refused");
    device.enable().unwrap();
    let account = fs::read(device.dir.join(ACCOUNT_FILE)).unwrap();
    let change = json!({ "url": "https://other.example/", "password": "new-password-55102" });
    let files = device.server.files();
    let vault = files
        .iter()
        .find(|path| path.ends_with("vault.json"))
        .unwrap();
    for (error, code) in [
        (StorageError::Auth, "sync.auth"),
        (StorageError::NotFound, "sync.vault_missing"),
    ] {
        device.server.refuse(vault, Some(error));
        assert_eq!(
            device.invoke("sync_change_account", change.clone()),
            Err(code.to_string())
        );
    }
    assert_eq!(fs::read(device.dir.join(ACCOUNT_FILE)).unwrap(), account);
    assert_eq!(
        device.kept.lock().unwrap().password.as_deref(),
        Some(PASSWORD)
    );
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn a_password_that_cannot_be_stored_leaves_the_old_account() {
    for stored_first in [false, true] {
        let device = device(&format!("change-unsaved-{stored_first}"));
        device.enable().unwrap();
        let account = fs::read(device.dir.join(ACCOUNT_FILE)).unwrap();
        device.kept.lock().unwrap().fail_store = Some(stored_first);
        assert_eq!(
            device.invoke(
                "sync_change_account",
                json!({ "url": "https://other.example/", "password": "new-password-55102" }),
            ),
            Err("sync.host".to_string())
        );
        assert_eq!(fs::read(device.dir.join(ACCOUNT_FILE)).unwrap(), account);
        let password = device.kept.lock().unwrap().password.clone();
        assert_eq!(password.as_deref(), Some(PASSWORD));
        let _ = fs::remove_dir_all(&device.dir);
    }
}

#[test]
fn a_lost_account_file_can_be_given_whole() {
    let device = device("change-lost");
    device.enable().unwrap();
    fs::remove_file(device.dir.join(ACCOUNT_FILE)).unwrap();
    assert_eq!(
        device.invoke("sync_change_account", json!({ "password": PASSWORD })),
        Err("sync.account".to_string())
    );
    let whole = json!({ "url": "https://dav.example/me/", "username": "me", "password": PASSWORD });
    let status = device.invoke("sync_change_account", whole).unwrap();
    assert_eq!(status["error"], Value::Null);
    assert!(device.dir.join(ACCOUNT_FILE).exists());
    let _ = fs::remove_dir_all(&device.dir);
}

#[test]
fn the_status_names_what_it_asks_about() {
    let device = device("names");
    device.client.backend().save_my_rules(RULES).unwrap();
    device.enable().unwrap();
    device.client.backend().save_my_rules("").unwrap();
    let status = device.invoke("sync_now", Value::Null).unwrap();
    let id = status["pendingDeletions"]["kinds"][0]["ids"][0]
        .as_str()
        .unwrap();
    assert_eq!(status["items"][id]["kind"], "rule");
    let name = status["items"][id]["name"].as_str().unwrap();
    assert!(RULES.contains(name), "{status}");
    let _ = fs::remove_dir_all(&device.dir);
}
