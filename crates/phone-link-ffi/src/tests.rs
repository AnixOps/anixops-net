//! The C interface over loopback, against the computer's real `Pairing` and `LinkBackend`.

use std::ffi::{c_char, CStr, CString};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::thread;
use std::time::{Duration, Instant};

use client_mcp::link::{Fingerprint, Identity, LinkBackend, PairedPhone, Pairing};
use client_mcp::{Action, Backend, BackendError, NO_ANSWER};
use serde_json::{json, Value};

use super::*;

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PATIENCE: Duration = Duration::from_secs(20);

fn c(text: &str) -> CString {
    CString::new(text).unwrap()
}

/// The envelope of a returned string, which is released.
fn envelope(answer: *mut c_char) -> Value {
    assert!(!answer.is_null());
    // SAFETY: A string of this library, read once and released once.
    unsafe {
        let value = serde_json::from_str(CStr::from_ptr(answer).to_str().unwrap()).unwrap();
        anixops_phone_free(answer);
        value
    }
}

fn ok(answer: *mut c_char) -> Value {
    let envelope = envelope(answer);
    assert!(envelope.get("error").is_none(), "{envelope}");
    envelope["ok"].clone()
}

fn refused(answer: *mut c_char) -> String {
    let envelope = envelope(answer);
    envelope["error"]
        .as_str()
        .unwrap_or_else(|| panic!("{envelope}"))
        .to_string()
}

fn new_identity() -> CString {
    c(&ok(anixops_phone_identity_generate()).to_string())
}

fn next(handle: u64) -> Value {
    let request = ok(anixops_phone_next_request(handle, 20_000));
    assert!(!request.is_null(), "no request came");
    request
}

fn reply(handle: u64, request: &Value, reply: Value) -> Value {
    let id = request["id"].as_u64().unwrap();
    let text = c(&reply.to_string());
    // SAFETY: A valid string.
    envelope(unsafe { anixops_phone_reply(handle, id, text.as_ptr()) })
}

fn set_content(handle: u64, level: &str) {
    let level = c(level);
    // SAFETY: A valid string.
    ok(unsafe { anixops_phone_set_content(handle, level.as_ptr()) });
}

struct Setup {
    handle: u64,
    port: u16,
    phone: Fingerprint,
    computer: Identity,
}

impl Setup {
    /// A listening phone that trusts one computer.
    fn new(timeouts: Timeouts) -> Self {
        let identity = new_identity();
        let computer = Identity::generate().unwrap();
        // SAFETY: A valid string.
        let identity = unsafe { super::identity(identity.as_ptr()) }.unwrap();
        let phone = identity.fingerprint();
        let started = started(identity, 0, vec![computer.fingerprint()], timeouts).unwrap();
        Self {
            handle: started["handle"].as_u64().unwrap(),
            port: u16::try_from(started["port"].as_u64().unwrap()).unwrap(),
            phone,
            computer,
        }
    }

    fn backend(&self, computer: &Identity) -> LinkBackend {
        let record = PairedPhone {
            name: "phone".to_string(),
            fingerprint: self.phone,
            addresses: vec![(LOOPBACK, self.port).into()],
        };
        LinkBackend::new(computer.clone(), "test", record)
    }

    /// Asks on the computer's thread, so that this one can answer as the app.
    fn ask<T: Send + 'static>(
        &self,
        call: impl FnOnce(&LinkBackend) -> T + Send + 'static,
    ) -> thread::JoinHandle<T> {
        let backend = self.backend(&self.computer);
        thread::spawn(move || call(&backend))
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        ok(anixops_phone_stop(self.handle));
    }
}

#[test]
fn a_phone_pairs_with_a_code_and_answers_the_computer() {
    let computer = Identity::generate().unwrap();
    let listener = TcpListener::bind((LOOPBACK, 0)).unwrap();
    let pairing = Pairing::new(listener, computer.clone(), vec![LOOPBACK]).unwrap();
    let code = pairing.code().to_string();
    let waiting = thread::spawn(move || pairing.wait("com\u{200b}puter", PATIENCE));

    let identity = new_identity();
    let none = c("[]");
    // SAFETY: Valid strings.
    let started = ok(unsafe { anixops_phone_start(identity.as_ptr(), 0, none.as_ptr()) });
    let handle = started["handle"].as_u64().unwrap();
    let port = u16::try_from(started["port"].as_u64().unwrap()).unwrap();
    let request = c(&json!({ "code": code, "name": "phone", "port": port }).to_string());
    // SAFETY: Valid strings.
    let joined = ok(unsafe { anixops_phone_join(identity.as_ptr(), request.as_ptr()) });
    assert_eq!(joined["name"], "computer");
    assert_eq!(joined["id"], computer.fingerprint().to_string());
    let paired = waiting.join().unwrap().unwrap();
    assert_eq!(paired.addresses[0].port(), port);

    let ids = c(&json!([joined["id"]]).to_string());
    // SAFETY: A valid string.
    ok(unsafe { anixops_phone_set_paired(handle, ids.as_ptr()) });
    let backend = LinkBackend::new(computer, "test", paired);
    let asked = thread::spawn(move || backend.status());
    let request = next(handle);
    assert_eq!(request["call"], "agent.status");
    let sent = reply(
        handle,
        &request,
        json!({ "ok": { "connection": "connected", "node": "a", "server": "203.0.113.7" } }),
    );
    assert_eq!(sent, json!({ "ok": null }));
    let status = asked.join().unwrap().unwrap();
    assert_eq!(status.node.as_deref(), Some("a"));
    assert!(reply(handle, &request, json!({ "ok": {} }))["error"].is_string());
    ok(anixops_phone_stop(handle));
    assert!(refused(anixops_phone_next_request(handle, 0)).contains("stopped"));
}

#[test]
fn engine_requests_and_answers_pass_the_policy() {
    let setup = Setup::new(Timeouts::default());
    let handle = setup.handle;

    let asked = setup.ask(|backend| backend.engine(&json!({ "cmd": "set_mode" })));
    let notice = next(handle);
    assert_eq!(notice["name"], "set_mode");
    assert!(notice["refused"].is_string() && notice.get("args").is_none());
    assert!(asked.join().unwrap().is_err());

    let asked = setup.ask(|backend| backend.engine(&json!({ "cmd": "connections" })));
    let request = next(handle);
    let row = json!({ "id": 1, "host": "a.test", "pid": 7, "source": "s", "remote_ip": "r",
        "process_path": "p", "remote_geo": {}, "route_trace": {} });
    reply(
        handle,
        &request,
        json!({ "ok": { "active": [row], "closed": [] } }),
    );
    assert_eq!(
        asked.join().unwrap().unwrap(),
        json!({ "active": [{ "id": 1, "host": "a.test" }], "closed": [] })
    );

    let filtered = json!({ "cmd": "capture_requests", "filter": "header:cookie", "redact": false });
    let same = filtered.clone();
    let asked = setup.ask(move |backend| backend.engine(&same));
    assert!(next(handle)["refused"].is_string());
    assert!(asked.join().unwrap().is_err());

    set_content(handle, "headers");
    let asked = setup.ask(move |backend| backend.engine(&filtered));
    let request = next(handle);
    assert_eq!(request["args"]["request"]["redact"], true);
    // Lowered before the answer: the level at the reply counts.
    set_content(handle, "summary");
    assert!(reply(handle, &request, json!({ "ok": { "requests": [] } }))["error"].is_string());
    assert!(asked.join().unwrap().is_err());

    let asked = setup
        .ask(|backend| backend.engine(&json!({ "cmd": "capture_exchange", "id": 1, "index": 0 })));
    let request = next(handle);
    let side = json!({ "headers": [["a", "b"]], "body": { "size": 1, "data_base64": "eA==" } });
    let exchange = json!({ "url": "http://u:p@a.test/?k=secret", "request": side });
    reply(handle, &request, json!({ "ok": { "exchange": exchange } }));
    assert_eq!(
        asked.join().unwrap().unwrap(),
        json!({ "exchange": { "url": "http://a.test/?k", "request": { "body": { "size": 1 } } } })
    );
}

#[test]
fn an_answer_of_another_shape_is_not_passed_on() {
    let setup = Setup::new(Timeouts::default());
    let asked = setup.ask(|backend| backend.engine(&json!({ "cmd": "connections" })));
    let request = next(setup.handle);
    let wrapped = json!({ "ok": { "ok": { "active": [{ "remote_ip": "secret" }] } } });
    assert!(reply(setup.handle, &request, wrapped)["error"].is_string());
    let error = asked.join().unwrap().unwrap_err().message();
    assert!(!error.contains("secret"), "{error}");
}

#[test]
fn an_action_is_begun_once_and_its_refusals_are_told_apart() {
    let setup = Setup::new(Timeouts::default());
    let handle = setup.handle;
    let asked = setup.ask(|backend| backend.act(&Action::Disconnect));
    let request = next(handle);
    assert_eq!(
        request["args"],
        json!({ "action": { "action": "disconnect" } })
    );
    let id = request["id"].as_u64().unwrap();
    assert!(anixops_phone_begin_action(handle, id));
    assert!(!anixops_phone_begin_action(handle, id));
    reply(handle, &request, json!({ "ok": {} }));
    // Stopping at once still delivers the answer of the action.
    ok(anixops_phone_stop(handle));
    assert_eq!(asked.join().unwrap(), Ok(()));

    let setup = Setup::new(Timeouts::default());
    for (code, error) in [
        ("denied", BackendError::Denied),
        ("act_off", BackendError::ActOff),
    ] {
        let asked = setup.ask(|backend| backend.act(&Action::Connect));
        let request = next(setup.handle);
        reply(setup.handle, &request, json!({ "error": code }));
        assert_eq!(asked.join().unwrap(), Err(error));
    }
}

#[test]
fn a_request_nobody_answers_times_out() {
    let short = Duration::from_millis(300);
    let setup = Setup::new(Timeouts {
        read: short,
        confirm: short,
        slack: short,
        act: PATIENCE,
    });
    let asked = setup.ask(|backend| backend.status());
    let request = next(setup.handle);
    let error = asked.join().unwrap().unwrap_err().message();
    assert!(error.contains("in time"), "{error}");
    assert!(reply(setup.handle, &request, json!({ "ok": {} }))["error"].is_string());

    let asked = setup.ask(|backend| backend.act(&Action::Connect));
    let request = next(setup.handle);
    thread::sleep(short);
    assert!(!anixops_phone_begin_action(
        setup.handle,
        request["id"].as_u64().unwrap()
    ));
    assert_eq!(asked.join().unwrap().unwrap_err().message(), NO_ANSWER);
}

#[test]
fn an_unpaired_or_removed_computer_is_refused() {
    let setup = Setup::new(Timeouts::default());
    let stranger = Identity::generate().unwrap();
    assert!(setup.backend(&stranger).status().is_err());
    assert_eq!(
        ok(anixops_phone_next_request(setup.handle, 100)),
        Value::Null
    );

    let asked = setup.ask(|backend| backend.act(&Action::Connect));
    let request = next(setup.handle);
    let none = c("[]");
    // SAFETY: A valid string.
    ok(unsafe { anixops_phone_set_paired(setup.handle, none.as_ptr()) });
    assert!(!anixops_phone_begin_action(
        setup.handle,
        request["id"].as_u64().unwrap()
    ));
    assert!(asked.join().unwrap().is_err());
    assert!(setup.backend(&setup.computer).status().is_err());
}

#[test]
fn stop_releases_the_app_and_the_computer_and_frees_the_port() {
    let setup = Setup::new(Timeouts::default());
    let handle = setup.handle;
    let asked = setup.ask(|backend| backend.status());
    next(handle);
    let waiting = thread::spawn(move || refused(anixops_phone_next_request(handle, 60_000)));
    thread::sleep(Duration::from_millis(200));
    let started_at = Instant::now();
    ok(anixops_phone_stop(handle));
    assert!(asked.join().unwrap().is_err());
    waiting.join().unwrap();
    assert!(started_at.elapsed() < PATIENCE);
    ok(anixops_phone_stop(handle));

    let identity = new_identity();
    let none = c("[]");
    // SAFETY: Valid strings.
    let again = ok(unsafe { anixops_phone_start(identity.as_ptr(), setup.port, none.as_ptr()) });
    assert_eq!(again["port"], setup.port);
    ok(anixops_phone_stop(again["handle"].as_u64().unwrap()));
}

#[test]
fn bad_input_is_an_error() {
    let null = std::ptr::null();
    let junk = c("junk");
    let not_utf8 = CString::new(vec![0xff, 0xfe]).unwrap();
    let damaged = c(r#"{"certificate":"AAAA","key":"AAAA"}"#);
    let none = c("[]");
    // SAFETY: Null or valid strings.
    unsafe {
        for text in [null, junk.as_ptr(), not_utf8.as_ptr(), damaged.as_ptr()] {
            refused(anixops_phone_start(text, 0, none.as_ptr()));
            refused(anixops_phone_join(text, junk.as_ptr()));
            refused(anixops_phone_reply(u64::MAX, 1, text));
            refused(anixops_phone_set_content(u64::MAX, text));
            refused(anixops_phone_set_paired(u64::MAX, text));
            refused(anixops_phone_disconnect(u64::MAX, text));
        }
        anixops_phone_free(std::ptr::null_mut());
    }
    assert!(!anixops_phone_begin_action(u64::MAX, 1));
    refused(anixops_phone_next_request(u64::MAX, u32::MAX));
    ok(anixops_phone_stop(u64::MAX));
    assert_eq!(anixops_phone_abi_version(), ABI_VERSION);
}
