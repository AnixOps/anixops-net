//! The session against scripted Control answers (documentation addresses and fixture values only).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use client_mesh_device::{
    control_origin, Effect, EnrollFailure, Error, Link, NativeDeviceReportNetwork, Phase, Request,
    Response, Session, Unreachable, ENROLL_RETRY_WINDOW, INTERVAL,
};
use serde_json::{json, Value};

const FEATURES: [&str; 3] = ["mesh_native_keys", "mesh_region_info", "mesh_region_probe"];
const UNIX: u64 = 1_800_000_000;
const ORIGIN: &str = "https://control.example.com";
const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

fn network(address: &str) -> Value {
    json!({
        "id": "eu", "name": "mesh-eu", "kind": "managed", "native_keys": [KEY],
        "secret": "fixture-network-secret", "secure_mode": true, "address": address,
        "role": "access", "listen": [], "peers": [],
    })
}

fn ok(status: u16, body: Value) -> Result<Response, Unreachable> {
    Ok(Response {
        status,
        retry_after: None,
        graph_notice: None,
        body: body.to_string().into_bytes(),
    })
}

fn code(status: u16) -> Result<Response, Unreachable> {
    ok(status, json!({}))
}

fn config(address: &str) -> Result<Response, Unreachable> {
    ok(200, json!({"data": {"networks": [network(address)]}}))
}

fn enrolled() -> Result<Response, Unreachable> {
    ok(
        201,
        json!({"data": {"device_id": 5, "device_token": "msd_fixture",
            "config": {"networks": [network("10.150.128.9/16")]}}}),
    )
}

fn start(session: &mut Session, now: Instant) -> Request {
    let effects = session
        .enroll(ORIGIN, "mse_fixture", &BTreeMap::new(), [7; 32])
        .expect("accepted");
    assert!(matches!(effects.as_slice(), [Effect::Save(_)]));
    session.poll(now).expect("the enrollment")
}

/// An enrolled session whose first configuration the engine took, with the last saved bytes.
fn joined(now: Instant) -> (Session, Vec<u8>) {
    let mut session = Session::new(&FEATURES);
    let request = start(&mut session, now);
    let effects = session.answered(request.ticket, enrolled(), now);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Save(_), Effect::Apply(rows)] if rows.len() == 1 && rows[0].id == "eu"
    ));
    let saved = saved(&session.applied(true));
    (session, saved)
}

fn saved(effects: &[Effect]) -> Vec<u8> {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Save(secret) => Some(secret.expose().to_vec()),
            _ => None,
        })
        .expect("a save")
}

#[test]
fn enrollment_then_a_read_every_minute_and_a_report() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    assert_eq!(session.status().phase, Phase::Enrolled);
    assert_eq!(session.status().networks, ["eu"]);
    assert!(session.poll(now).is_none());

    session
        .set_report(
            Some("device-1".into()),
            vec![NativeDeviceReportNetwork {
                id: "eu".into(),
                running: true,
                address: None,
                static_key: Some(KEY.into()),
                native: None,
            }],
            now,
            UNIX,
        )
        .expect("valid");
    let report = session.poll(now).expect("reports at once");
    assert_eq!(report.url, format!("{ORIGIN}/api/v5/mesh/device/report"));
    assert_eq!(report.bearer.as_deref(), Some("msd_fixture"));
    assert!(session.answered(report.ticket, code(204), now).is_empty());

    let later = now + INTERVAL;
    let read = session.poll(later).expect("the next read");
    assert_eq!(
        read.url,
        format!("{ORIGIN}/api/v5/mesh/device/config?features=mesh_native_keys,mesh_region_info")
    );
    // The same networks again change nothing.
    let effects = session.answered(read.ticket, config("10.150.128.9/16"), later);
    assert!(effects.is_empty());
    assert_eq!(session.status().link, Link::Ok);
}

#[test]
fn a_new_configuration_is_kept_only_when_the_engine_takes_it() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    let mut at = now;
    for taken in [false, true] {
        at += INTERVAL * 2;
        let read = session.poll(at).expect("a read");
        let effects = session.answered(read.ticket, config("10.150.128.10/16"), at);
        assert!(matches!(effects.as_slice(), [Effect::Apply(_)]));
        let kept = session.applied(taken);
        assert_eq!(kept.len(), usize::from(taken));
        if !taken {
            assert_eq!(session.status().link, Link::ApplyFailed);
        }
    }
}

#[test]
fn new_address_evidence_is_applied_but_not_saved_again() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    let at = now + INTERVAL;
    let read = session.poll(at).expect("a read");
    let mut renewed = network("10.150.128.9/16");
    renewed["address_allocations"] =
        json!({"subnet": "10.150.0.0/16", "valid_until": 1, "entries": []});
    let answer = ok(200, json!({"data": {"networks": [renewed]}}));
    let effects = session.answered(read.ticket, answer, at);
    assert!(matches!(effects.as_slice(), [Effect::Apply(_)]));
    assert!(session.applied(true).is_empty());
}

#[test]
fn a_change_during_a_report_is_reported_early() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    session
        .set_report(None, Vec::new(), now, UNIX)
        .expect("valid");
    let first = session.poll(now).expect("a report");
    session
        .set_report(Some("device-1".into()), Vec::new(), now, UNIX)
        .expect("valid");
    session.answered(first.ticket, code(204), now);
    assert!(session.poll(now).is_none());
    let second = session
        .poll(now + Duration::from_secs(10))
        .expect("the change");
    assert_ne!(second.body, first.body);
}

#[test]
fn offline_held_and_invalid_answers_keep_the_networks() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    let mut unknown = network("10.150.128.9/16");
    unknown["takeover"] = json!({});
    let cases = [
        (Err(Unreachable), Link::Offline),
        (code(503), Link::Held),
        (code(429), Link::RateLimited),
        (code(409), Link::Unexpected),
        (
            ok(200, json!({"data": {"networks": [unknown]}})),
            Link::Invalid,
        ),
    ];
    let mut at = now;
    for (answer, link) in cases {
        at += Duration::from_secs(3600);
        let read = session.poll(at).expect("a read");
        assert!(session.answered(read.ticket, answer, at).is_empty());
        assert_eq!(session.status().link, link);
        assert_eq!(session.status().networks, ["eu"]);
    }
}

#[test]
fn a_401_withdraws_the_networks_and_keeps_the_identity() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    let at = now + INTERVAL;
    let read = session.poll(at).expect("a read");
    let effects = session.answered(read.ticket, code(401), at);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Withdraw, Effect::Save(_)]
    ));
    assert_eq!(session.status().phase, Phase::Revoked);
    assert!(session.status().networks.is_empty());
    assert!(session.poll(at + INTERVAL).is_none());

    let bytes = saved(&effects);
    assert!(!String::from_utf8_lossy(&bytes).contains("msd_fixture"));
    let (mut restored, effects) = Session::restore(&FEATURES, &bytes).expect("readable");
    assert!(effects.is_empty());
    assert_eq!(restored.status().phase, Phase::Revoked);
    // A new credential sends the same device key.
    let request = start_again(&mut restored, [9; 32], at);
    let body: Value = serde_json::from_slice(&request).expect("json");
    assert_ne!(body["device_key"], json!(null));
    assert_eq!(body["device_key"], key_of(&bytes));
}

fn start_again(session: &mut Session, key: [u8; 32], now: Instant) -> Vec<u8> {
    session
        .enroll(ORIGIN, "mse_other", &BTreeMap::new(), key)
        .expect("accepted");
    session.poll(now).expect("sent").body.expect("a body")
}

fn key_of(bytes: &[u8]) -> Value {
    serde_json::from_slice::<Value>(bytes).expect("json")["device_key"].clone()
}

#[test]
fn enrollment_refusals_are_told_apart() {
    for (status, failure) in [
        (401, EnrollFailure::Credential),
        (409, EnrollFailure::Conflict),
        (400, EnrollFailure::Refused),
        (201, EnrollFailure::InvalidAnswer),
    ] {
        let now = Instant::now();
        let mut session = Session::new(&FEATURES);
        let request = start(&mut session, now);
        assert!(session
            .answered(request.ticket, code(status), now)
            .is_empty());
        assert_eq!(session.status().phase, Phase::EnrollFailed(failure));
        assert!(session.poll(now + INTERVAL).is_none());
    }
}

#[test]
fn a_lost_enrollment_answer_is_retried_within_the_window() {
    let now = Instant::now();
    let mut session = Session::new(&FEATURES);
    let first = start(&mut session, now);
    session.answered(first.ticket, Err(Unreachable), now);
    assert!(session.poll(now).is_none());
    let second = session.poll(now + INTERVAL).expect("retried");
    assert_eq!(second.body, first.body);
    session.answered(second.ticket, Err(Unreachable), now + INTERVAL);
    assert!(session.poll(now + ENROLL_RETRY_WINDOW).is_none());
    assert_eq!(
        session.status().phase,
        Phase::EnrollFailed(EnrollFailure::Unreachable)
    );
}

#[test]
fn leaving_ignores_the_answer_in_flight() {
    let now = Instant::now();
    let (mut session, _) = joined(now);
    let at = now + INTERVAL;
    let read = session.poll(at).expect("a read");
    let effects = session.leave();
    assert!(matches!(
        effects.as_slice(),
        [Effect::Withdraw, Effect::Save(_)]
    ));
    assert!(session
        .answered(read.ticket, config("10.150.128.10/16"), at)
        .is_empty());
    assert_eq!(session.status().phase, Phase::Idle);
    assert!(session.poll(at + INTERVAL).is_none());
}

#[test]
fn an_enrolled_device_leaves_before_it_enrolls_again() {
    let (mut session, _) = joined(Instant::now());
    let latencies = BTreeMap::new();
    assert_eq!(
        session.enroll(ORIGIN, "mse_other", &latencies, [9; 32]),
        Err(Error::Enrolled)
    );
    session.leave();
    assert!(session
        .enroll(ORIGIN, "mse_other", &latencies, [9; 32])
        .is_ok());
}

#[test]
fn networks_the_engine_refused_are_offered_again() {
    let now = Instant::now();
    let (_, bytes) = joined(now);
    let (mut session, _) = Session::restore(&FEATURES, &bytes).expect("readable");
    session.applied(false);
    let read = session.poll(now).expect("a read at once");
    let effects = session.answered(read.ticket, config("10.150.128.9/16"), now);
    assert!(matches!(effects.as_slice(), [Effect::Apply(_)]));
}

#[test]
fn restore_reapplies_and_never_replaces_unreadable_state() {
    let (_, bytes) = joined(Instant::now());
    let (session, effects) = Session::restore(&FEATURES, &bytes).expect("readable");
    assert!(matches!(effects.as_slice(), [Effect::Apply(_)]));
    assert_eq!(session.status().device_id, Some(5));
    assert!(matches!(
        Session::restore(&FEATURES, b"{}"),
        Err(Error::SavedState)
    ));
}

#[test]
fn the_identity_outlives_networks_that_cannot_be_read() {
    let now = Instant::now();
    let (_, bytes) = joined(now);
    let mut file: Value = serde_json::from_slice(&bytes).expect("json");
    file["config"] = json!("{}");
    let (mut session, effects) =
        Session::restore(&FEATURES, file.to_string().as_bytes()).expect("readable");
    assert!(effects.is_empty());
    assert_eq!(session.status().phase, Phase::Enrolled);
    let read = session.poll(now).expect("a read at once");
    let effects = session.answered(read.ticket, config("10.150.128.9/16"), now);
    assert!(matches!(effects.as_slice(), [Effect::Apply(_)]));

    file["control"] = json!("http://control.example.com");
    assert!(matches!(
        Session::restore(&FEATURES, file.to_string().as_bytes()),
        Err(Error::SavedState)
    ));
}

#[test]
fn another_control_does_not_cost_the_device_its_key() {
    let (mut session, bytes) = joined(Instant::now());
    session.leave();
    let mut enroll = |control: &str, key: [u8; 32]| {
        let effects = session
            .enroll(control, "mse_other", &BTreeMap::new(), key)
            .expect("accepted");
        saved(&effects)
    };
    let other = enroll("https://other.example.com", [8; 32]);
    assert_ne!(key_of(&other), key_of(&bytes));
    let back = enroll(ORIGIN, [9; 32]);
    assert_eq!(key_of(&back), key_of(&bytes));
    let again = enroll("https://other.example.com", [9; 32]);
    assert_eq!(key_of(&again), key_of(&other));
    assert!(Session::restore(&FEATURES, &again).is_ok());
}

#[test]
fn a_latency_that_was_not_measured_is_refused() {
    for milliseconds in [f64::NAN, f64::INFINITY, -1.0, 600_001.0] {
        let mut session = Session::new(&FEATURES);
        let latencies = BTreeMap::from([("eu".to_owned(), milliseconds)]);
        assert_eq!(
            session.enroll(ORIGIN, "mse_fixture", &latencies, [7; 32]),
            Err(Error::Latencies)
        );
    }
}

#[test]
fn nothing_is_sent_without_native_key_admission() {
    let mut session = Session::new(&["mesh_region_info"]);
    assert_eq!(
        session.enroll(ORIGIN, "mse_fixture", &BTreeMap::new(), [7; 32]),
        Err(Error::Unsupported)
    );
    assert!(!session.status().supported);
    let (_, bytes) = joined(Instant::now());
    let (mut session, effects) = Session::restore(&[], &bytes).expect("readable");
    assert!(effects.is_empty());
    assert!(session.poll(Instant::now()).is_none());
}

#[test]
fn only_an_https_origin_is_a_control_address() {
    assert_eq!(
        control_origin(" https://control.example.com/ "),
        Ok(ORIGIN.into())
    );
    for refused in [
        "http://control.example.com",
        "https://user@control.example.com",
        "https://control.example.com/api",
        "https://control.example.com/?a=1",
        "control.example.com",
    ] {
        assert_eq!(control_origin(refused), Err(Error::ControlUrl), "{refused}");
    }
}

#[test]
fn debug_output_holds_no_credential() {
    let now = Instant::now();
    let mut session = Session::new(&FEATURES);
    let request = start(&mut session, now);
    let effects = session.answered(request.ticket, enrolled(), now);
    let text = format!("{request:?}{effects:?}{:?}", session.status());
    for secret in ["mse_fixture", "msd_fixture", "fixture-network-secret"] {
        assert!(!text.contains(secret), "{secret}");
    }
}
