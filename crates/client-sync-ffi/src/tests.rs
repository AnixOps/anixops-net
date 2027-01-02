use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use client_sync_host::service::{Connect, Host as _};
use client_sync_webdav::{MemoryStorage, Storage};

use super::*;

const PASSPHRASE: &str = "correct horse battery staple";
const PASSWORD: &str = "app-password-93417";
const FILE_KEY: [u8; KEY_LEN] = [7; KEY_LEN];

fn envelope(text: *mut c_char) -> Value {
    // SAFETY: `text` is what a function of this library returned, released once.
    let value = unsafe { CStr::from_ptr(text) }
        .to_str()
        .unwrap()
        .to_string();
    // SAFETY: As above.
    unsafe { anixops_sync_free(text) };
    serde_json::from_str(&value).unwrap()
}

fn ok(text: *mut c_char) -> Value {
    let value = envelope(text);
    let answer = value.get("ok").cloned();
    answer.unwrap_or_else(|| panic!("{value}"))
}

fn error(text: *mut c_char) -> String {
    let value = envelope(text);
    let reason = value.get("error").and_then(Value::as_str);
    reason.unwrap_or_else(|| panic!("{value}")).to_string()
}

fn c(text: &str) -> CString {
    CString::new(text).unwrap()
}

fn command(handle: u64, name: &str, args: &Value) -> *mut c_char {
    let (name, args) = (c(name), c(&args.to_string()));
    // SAFETY: Both are NUL-terminated and outlive the call.
    unsafe { anixops_sync_command(handle, name.as_ptr(), args.as_ptr()) }
}

fn reply(handle: u64, request: u64, text: &str) -> *mut c_char {
    let text = c(text);
    // SAFETY: NUL-terminated and outlives the call.
    unsafe { anixops_sync_reply(handle, request, text.as_ptr()) }
}

fn enabling() -> Value {
    json!({
        "url": "https://dav.example/anixops/",
        "username": "user",
        "password": PASSWORD,
        "passphrase": PASSPHRASE,
    })
}

/// The app: its configuration and keychain, answering requests.
struct Fake {
    revision: u64,
    block_quic: bool,
    auto_update: bool,
    auto_select: bool,
    secrets: BTreeMap<String, String>,
    /// The switches cannot be read.
    unreadable: bool,
    /// The keychain cannot be used.
    locked: bool,
    /// The user changes a switch just before the next `apply` arrives.
    edit_before_apply: bool,
    applies: Vec<Value>,
    /// The other parts of the snapshot, as the app keeps them.
    parts: Value,
    /// Rule values the app's own check refuses.
    refuses: Vec<String>,
}

impl Default for Fake {
    fn default() -> Self {
        Fake {
            revision: 0,
            block_quic: false,
            auto_update: true,
            auto_select: false,
            secrets: BTreeMap::new(),
            unreadable: false,
            locked: false,
            edit_before_apply: false,
            applies: Vec::new(),
            parts: mapping::empty_parts(),
            refuses: Vec::new(),
        }
    }
}

impl Fake {
    fn answer(&mut self, request: &Value) -> Value {
        let kind = request["type"].as_str().unwrap();
        match kind {
            "snapshot" => json!({ "ok": self.snapshot() }),
            "apply" => self.apply(request),
            "check" => self.check(request),
            _ if self.locked => json!({ "error": "locked" }),
            _ => {
                let name = request["name"].as_str().unwrap().to_string();
                let value: Value = match kind {
                    "secret.load" => self.secrets.get(&name).cloned().into(),
                    "secret.store" => {
                        let value = request["value"].as_str().unwrap();
                        self.secrets.insert(name, value.to_string());
                        Value::Null
                    }
                    "secret.delete" => {
                        self.secrets.remove(&name);
                        Value::Null
                    }
                    other => panic!("unknown request {other}"),
                };
                json!({ "ok": value })
            }
        }
    }

    fn snapshot(&self) -> Value {
        if self.unreadable {
            return json!({ "revision": self.revision, "notLoaded": ["setting"] });
        }
        let mut snapshot = self.parts.clone();
        snapshot["revision"] = json!(self.revision);
        snapshot["switches"] = json!({
            "blockQuic": self.block_quic,
            "autoUpdate": self.auto_update,
            "autoSelectFastest": self.auto_select,
        });
        snapshot
    }

    fn apply(&mut self, request: &Value) -> Value {
        self.applies.push(request.clone());
        if std::mem::take(&mut self.edit_before_apply) {
            self.auto_select = true;
            self.revision += 1;
        }
        if request["revision"].as_u64() != Some(self.revision) {
            return json!({ "error": "stale" });
        }
        let switches = &request["switches"];
        let set = |name: &str, now: &mut bool| {
            if let Some(value) = switches[name].as_bool() {
                *now = value;
            }
        };
        set("blockQuic", &mut self.block_quic);
        set("autoUpdate", &mut self.auto_update);
        set("autoSelectFastest", &mut self.auto_select);
        self.apply_parts(request);
        self.revision += 1;
        json!({ "ok": null })
    }
}

fn serve(handle: u64, fake: Arc<Mutex<Fake>>) -> JoinHandle<()> {
    thread::spawn(move || {
        // A panic here would leave the test waiting for a reply for ever.
        let _stop = StopOnDrop(handle);
        loop {
            let next = envelope(anixops_sync_next_request(handle, 100));
            if next.get("error").is_some() {
                return;
            }
            let request = &next["ok"];
            if request.is_null() {
                continue;
            }
            let answer = fake.lock().unwrap().answer(request).to_string();
            // An error here means the session was stopped meanwhile.
            envelope(reply(handle, request["id"].as_u64().unwrap(), &answer));
        }
    })
}

struct StopOnDrop(u64);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        session::stop(self.0);
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("anixops-sync-ffi-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn files(dir: &std::path::Path) -> Files {
    Files::new(dir.to_path_buf(), Zeroizing::new(FILE_KEY))
}

/// A session whose requests nothing takes.
fn unserved(dir: &std::path::Path, server: &MemoryStorage) -> u64 {
    let server = server.clone();
    let connect: Box<Connect> =
        Box::new(move |_, _, _| Ok(Box::new(server.clone()) as Box<dyn Storage>));
    session::open(dir.to_path_buf(), files(dir), Some(connect)).unwrap()
}

struct Device {
    handle: u64,
    fake: Arc<Mutex<Fake>>,
    dir: PathBuf,
    app: Option<JoinHandle<()>>,
}

fn device(name: &str, server: &MemoryStorage) -> Device {
    let dir = folder(name);
    let handle = unserved(&dir, server);
    let fake = Arc::new(Mutex::new(Fake::default()));
    let app = Some(serve(handle, fake.clone()));
    Device {
        handle,
        fake,
        dir,
        app,
    }
}

impl Device {
    fn fake(&self) -> MutexGuard<'_, Fake> {
        self.fake.lock().unwrap()
    }

    fn enable(&self) -> Value {
        ok(command(self.handle, "sync_enable", &enabling()))
    }

    fn sync(&self) -> Value {
        ok(command(self.handle, "sync_now", &json!({})))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        envelope(anixops_sync_stop(self.handle));
        if let Some(app) = self.app.take() {
            let _ = app.join();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

mod mapping;

#[test]
fn the_header_declares_exactly_the_exported_functions() {
    let header = include_str!("../include/anixops_sync.h");
    let source = include_str!("lib.rs");
    let name = |line: &str| {
        let from = &line[line.find("anixops_sync_")?..];
        Some(from[..from.find('(')?].to_string())
    };
    let declared: BTreeSet<String> = header
        .lines()
        .filter(|line| {
            ["uint32_t ", "char *", "void "]
                .iter()
                .any(|kind| line.starts_with(kind))
        })
        .filter_map(name)
        .collect();
    let exported: BTreeSet<String> = source
        .lines()
        .filter(|line| line.contains("extern \"C\" fn anixops_sync_"))
        .filter_map(name)
        .collect();
    assert_eq!(declared.len(), 8);
    assert_eq!(declared, exported);
    let version = format!("#define ANIXOPS_SYNC_ABI_VERSION {ABI_VERSION}u");
    assert!(header.contains(&version));
    assert_eq!(anixops_sync_abi_version(), ABI_VERSION);
}

#[test]
fn bad_input_is_answered_with_an_error() {
    // SAFETY: A null text is accepted and refused.
    let missing = error(unsafe { anixops_sync_open(std::ptr::null()) });
    assert_eq!(missing, "a required text is missing");
    let key = STANDARD.encode(FILE_KEY);
    for config in [
        "not json".to_string(),
        "{}".to_string(),
        json!({ "dir": "relative", "fileKey": key }).to_string(),
        json!({ "dir": std::env::temp_dir(), "fileKey": "c2hvcnQ=" }).to_string(),
    ] {
        let text = c(&config);
        // SAFETY: NUL-terminated and outlives the call.
        let reason = error(unsafe { anixops_sync_open(text.as_ptr()) });
        assert!(!reason.contains(&key), "{reason}");
    }
    assert_eq!(error(anixops_sync_next_request(0, 0)), "sync is stopped");
    assert_eq!(error(anixops_sync_local_changed(0)), "sync is stopped");
    assert_eq!(
        error(command(0, "sync_status", &json!({}))),
        "sync is stopped"
    );
    // SAFETY: Null is accepted.
    unsafe { anixops_sync_free(std::ptr::null_mut()) };
}

#[test]
fn a_folder_opens_through_the_interface_once_at_a_time() {
    let dir = folder("open");
    let config = c(&json!({ "dir": dir, "fileKey": STANDARD.encode(FILE_KEY) }).to_string());
    // SAFETY: NUL-terminated and outlives the calls.
    let opened = ok(unsafe { anixops_sync_open(config.as_ptr()) });
    let handle = opened["handle"].as_u64().unwrap();
    // SAFETY: As above.
    let again = error(unsafe { anixops_sync_open(config.as_ptr()) });
    assert_eq!(again, "sync is already open on this folder");
    // Another spelling of the same folder.
    let spelled = dir.join("..").join(dir.file_name().unwrap());
    let spelled = c(&json!({ "dir": spelled, "fileKey": STANDARD.encode(FILE_KEY) }).to_string());
    // SAFETY: As above.
    let again = error(unsafe { anixops_sync_open(spelled.as_ptr()) });
    assert_eq!(again, "sync is already open on this folder");
    let status = ok(command(handle, "sync_status", &json!({})));
    assert_eq!(status["enabled"], false);
    assert_eq!(
        error(command(handle, "connect", &json!({}))),
        "unknown command"
    );
    ok(anixops_sync_stop(handle));
    // SAFETY: As above.
    let reopened = ok(unsafe { anixops_sync_open(config.as_ptr()) });
    ok(anixops_sync_stop(reopened["handle"].as_u64().unwrap()));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn switches_reach_another_device_and_the_data_is_sealed() {
    let server = MemoryStorage::new();
    let a = device("switches-a", &server);
    a.fake().block_quic = true;
    let status = a.enable();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["error"], Value::Null);
    assert_eq!(a.fake().secrets["password"], PASSWORD);
    assert!(a.fake().secrets.keys().any(|name| name.starts_with("key.")));

    for file in ["sync/replica.bin", "sync/base.bin"] {
        let bytes = fs::read(a.dir.join(file)).unwrap();
        assert!(!bytes.windows(10).any(|window| window == b"block-quic"));
    }
    assert!(a.dir.join("sync/state.json").exists());

    let b = device("switches-b", &server);
    b.enable();
    assert!(b.fake().block_quic);
    let applies = b.fake().applies.clone();
    assert_eq!(applies.len(), 1);
    assert_eq!(applies[0]["revision"], 0);
    assert_eq!(applies[0]["switches"], json!({ "blockQuic": true }));

    {
        let mut app = b.fake();
        app.auto_select = true;
        app.revision += 1;
    }
    ok(anixops_sync_local_changed(b.handle));
    b.sync();
    a.sync();
    assert!(a.fake().auto_select);
}

#[test]
fn an_apply_from_a_stale_revision_changes_nothing_and_is_tried_again() {
    let server = MemoryStorage::new();
    let a = device("stale-a", &server);
    a.fake().block_quic = true;
    a.enable();
    let b = device("stale-b", &server);
    b.fake().edit_before_apply = true;
    b.enable();
    assert!(!b.fake().block_quic);
    b.sync();
    // The synced switch arrived, and the user's change made meanwhile stayed.
    assert!(b.fake().block_quic);
    assert!(b.fake().auto_select);
    a.sync();
    assert!(a.fake().auto_select);
}

#[test]
fn what_cannot_be_read_is_neither_applied_nor_deleted() {
    let server = MemoryStorage::new();
    let a = device("unread-a", &server);
    a.fake().block_quic = true;
    a.enable();
    let b = device("unread-b", &server);
    b.fake().unreadable = true;
    b.enable();
    assert!(b.fake().applies.is_empty());
    a.sync();
    assert!(a.fake().block_quic);

    b.fake().unreadable = false;
    b.sync();
    assert!(b.fake().block_quic);
}

#[test]
fn a_locked_keychain_fails_the_round_and_keeps_everything() {
    let server = MemoryStorage::new();
    let a = device("locked", &server);
    a.enable();
    let secrets = a.fake().secrets.clone();
    a.fake().locked = true;
    let failed = error(command(a.handle, "sync_now", &json!({})));
    assert_eq!(failed, "sync.host");
    assert_eq!(a.fake().secrets, secrets);
    a.fake().locked = false;
    assert_eq!(a.sync()["error"], Value::Null);
}

#[test]
fn a_change_the_app_reports_is_asked_for_again() {
    let a = device("changed", &MemoryStorage::new());
    let session = session::get(a.handle).unwrap();
    let first = session.host.view();
    a.fake().block_quic = true;
    a.fake().revision += 1;
    assert_eq!(session.host.view(), first);
    ok(anixops_sync_local_changed(a.handle));
    assert_ne!(session.host.view(), first);
}

#[test]
fn only_a_taken_request_can_be_replied_to_once() {
    let dir = folder("replies");
    let handle = unserved(&dir, &MemoryStorage::new());
    // Turning sync off also removes the saved password, which asks the app.
    let disabling = thread::spawn(move || ok(command(handle, "sync_disable", &json!({}))));
    let request = ok(anixops_sync_next_request(handle, 60_000));
    assert_eq!(request["type"], "secret.delete");
    let id = request["id"].as_u64().unwrap();
    let unknown = error(reply(handle, id + 1, r#"{"ok":null}"#));
    assert_eq!(unknown, "the request is unknown or finished");
    for bad in ["{}", "[]", r#"{"ok":1,"error":"x"}"#, r#"{"error":2}"#] {
        assert_eq!(error(reply(handle, id, bad)), "not a reply");
    }
    ok(reply(handle, id, r#"{"ok":null}"#));
    let twice = reply(handle, id, r#"{"ok":null}"#);
    assert_eq!(error(twice), "the request is unknown or finished");
    assert_eq!(disabling.join().unwrap()["enabled"], false);
    ok(anixops_sync_stop(handle));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stop_releases_what_waits_for_an_app_that_never_replies() {
    let dir = folder("stop");
    let handle = unserved(&dir, &MemoryStorage::new());
    let disabling = thread::spawn(move || error(command(handle, "sync_disable", &json!({}))));
    let request = ok(anixops_sync_next_request(handle, 60_000));
    let id = request["id"].as_u64().unwrap();
    let waiting = thread::spawn(move || error(anixops_sync_next_request(handle, 60_000)));
    ok(anixops_sync_stop(handle));
    assert_eq!(disabling.join().unwrap(), "sync.host");
    assert_eq!(waiting.join().unwrap(), "sync is stopped");
    let late = reply(handle, id, r#"{"ok":null}"#);
    assert_eq!(error(late), "sync is stopped");
    ok(anixops_sync_stop(handle));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_panic_does_not_cross_the_interface() {
    assert_eq!(error(answered(|| panic!("boom"))), "internal error");

    let dir = folder("panic");
    let connect: Box<Connect> = Box::new(|_, _, _| panic!("boom"));
    let handle = session::open(dir.clone(), files(&dir), Some(connect)).unwrap();
    let failed = error(command(handle, "sync_enable", &enabling()));
    assert_eq!(failed, "internal error");
    let status = ok(command(handle, "sync_status", &json!({})));
    assert_eq!(status["enabled"], false);
    ok(anixops_sync_stop(handle));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_panic_in_a_background_round_backs_off() {
    let dir = folder("background-panic");
    let server = MemoryStorage::new();
    let broken = Arc::new(AtomicBool::new(false));
    let panics = Arc::new(AtomicUsize::new(0));
    let connect: Box<Connect> = {
        let (broken, panics) = (broken.clone(), panics.clone());
        Box::new(move |_, _, _| {
            if broken.load(Ordering::SeqCst) {
                panics.fetch_add(1, Ordering::SeqCst);
                panic!("boom");
            }
            Ok(Box::new(server.clone()) as Box<dyn Storage>)
        })
    };
    let handle = session::open(dir.clone(), files(&dir), Some(connect)).unwrap();
    let app = serve(handle, Arc::default());
    ok(command(handle, "sync_enable", &enabling()));
    broken.store(true, Ordering::SeqCst);

    let session = session::get(handle).unwrap();
    // The periodic round is due.
    let due = Instant::now() + Duration::from_secs(16 * 60);
    session.service.tick(&*session.host, due);
    let status = ok(command(handle, "sync_status", &json!({})));
    assert_eq!(status["error"], "host");
    assert_eq!(status["running"], false);
    // The retry waits a minute from the real time of the failure, not from `due`: the next look runs nothing.
    let soon = Instant::now() + Duration::from_secs(5);
    session.service.tick(&*session.host, soon);
    assert_eq!(panics.load(Ordering::SeqCst), 1);

    ok(anixops_sync_stop(handle));
    app.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_password_left_by_a_stop_during_enable_is_removed_later() {
    let dir = folder("left-password");
    let server = MemoryStorage::new();
    let account = dir.join("sync/account.json");
    let next = |handle| ok(anixops_sync_next_request(handle, 60_000));

    let handle = unserved(&dir, &server);
    let enable = thread::spawn(move || error(command(handle, "sync_enable", &enabling())));
    // The app stores the password, and sync is stopped before its reply arrives.
    assert_eq!(next(handle)["type"], "secret.store");
    ok(anixops_sync_stop(handle));
    assert_eq!(enable.join().unwrap(), "sync.host");
    assert!(account.exists());

    // With the keychain locked the account stays, for the next time.
    let handle = unserved(&dir, &server);
    let request = next(handle);
    assert_eq!(request["type"], "secret.delete");
    assert_eq!(request["name"], "password");
    let id = request["id"].as_u64().unwrap();
    ok(reply(handle, id, r#"{"error":"locked"}"#));
    // Waits until that is over: turning off takes its turn after it, and asks again.
    let disable = thread::spawn(move || error(command(handle, "sync_disable", &json!({}))));
    assert_eq!(next(handle)["type"], "secret.delete");
    ok(anixops_sync_stop(handle));
    assert_eq!(disable.join().unwrap(), "sync.host");
    assert!(account.exists());

    let handle = unserved(&dir, &server);
    let id = next(handle)["id"].as_u64().unwrap();
    ok(reply(handle, id, r#"{"ok":null}"#));
    let disable = thread::spawn(move || ok(command(handle, "sync_disable", &json!({}))));
    let id = next(handle)["id"].as_u64().unwrap();
    assert!(!account.exists());
    ok(reply(handle, id, r#"{"ok":null}"#));
    assert_eq!(disable.join().unwrap()["url"], Value::Null);
    ok(anixops_sync_stop(handle));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sealed_files_open_only_with_their_key_and_name() {
    let dir = folder("sealed");
    let held = files(&dir);
    assert!(held.read_sealed("sync/replica.bin").unwrap().is_none());
    held.write_sealed("sync/replica.bin", b"secret").unwrap();
    let read = held.read_sealed("sync/replica.bin").unwrap().unwrap();
    assert_eq!(read.as_slice(), b"secret");

    let other = Files::new(dir.clone(), Zeroizing::new([8; KEY_LEN]));
    assert!(other.read_sealed("sync/replica.bin").unwrap().is_none());
    fs::copy(dir.join("sync/replica.bin"), dir.join("sync/base.bin")).unwrap();
    assert!(held.read_sealed("sync/base.bin").unwrap().is_none());
    held.write("sync/base.bin", b"AXSL\x01short").unwrap();
    assert!(held.read_sealed("sync/base.bin").unwrap().is_none());

    held.close();
    assert!(held.write("sync/state.json", b"{}").is_err());
    assert!(held.remove("sync/replica.bin").is_err());
    assert!(dir.join("sync/replica.bin").exists());
    let _ = fs::remove_dir_all(&dir);
}
