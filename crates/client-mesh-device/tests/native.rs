//! The native protocol flow against scripted Control and engine answers.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use client_mesh_device::{
    Effect, NativeCall, NativeDeviceReportNetwork, Request, Response, Session,
};
use serde_json::{json, Value};

const FEATURES: [&str; 2] = ["mesh_native_keys", "mesh_native_protocol_v1"];
const ORIGIN: &str = "https://control.example.com";
const ID: &str = "0b8335b0359dc29cc2842ac14cd4d418";

fn network(state: &str) -> Value {
    let mut native = json!({ "state": state });
    if state != "off" {
        native["network_id"] = json!(ID);
        native["ca_key_hash"] = json!("ab".repeat(32));
        native["listen_port"] = json!(0);
    }
    json!({
        "id": "eu", "name": "mesh-eu", "kind": "managed", "native": native,
        "secret": "fixture-network-secret", "secure_mode": true,
        "address": "10.150.128.9/16", "role": "access",
    })
}

fn answer(status: u16, body: Vec<u8>) -> Response {
    Response {
        status,
        retry_after: None,
        graph_notice: None,
        body,
    }
}

/// An enrolled session whose engine took a network with this `native.state`.
fn joined(state: &str, now: Instant) -> (Session, Vec<Effect>) {
    let mut session = Session::new(&FEATURES);
    session
        .enroll(ORIGIN, "mse_fixture", &BTreeMap::new(), [7; 32])
        .expect("accepted");
    let request = session.poll(now).expect("the enrollment");
    let body = json!({"data": {"device_id": 5, "device_token": "msd_fixture",
        "config": {"networks": [network(state)]}}});
    let enrolled = answer(201, body.to_string().into_bytes());
    session.answered(request.ticket, Ok(enrolled), now);
    let effects = session.applied(true);
    (session, effects)
}

fn native_requests(session: &mut Session, now: Instant) -> Vec<Request> {
    std::iter::from_fn(|| session.poll(now))
        .filter(|request| request.url.contains("/mesh/device/native/"))
        .collect()
}

fn engine_call(effects: &[Effect]) -> NativeCall {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Native(call) => Some(call.clone()),
            _ => None,
        })
        .expect("an engine call")
}

#[test]
fn nothing_is_sent_without_consent() {
    let now = Instant::now();
    for state in ["preparing", "off"] {
        let (mut session, effects) = joined(state, now);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Native(_))));
        assert!(native_requests(&mut session, now).is_empty(), "{state}");
    }
}

#[test]
fn consent_leads_to_a_request_and_leaving_preparing_withdraws_it() {
    let now = Instant::now();
    let (mut session, _) = joined("preparing", now);
    assert_eq!(
        session.native_configured(),
        [("eu".to_owned(), "preparing".to_owned())]
    );
    let effects = session.set_native_choice("eu", true).expect("offered");
    assert!(matches!(
        effects.as_slice(),
        [Effect::Save(_), Effect::Apply(_)]
    ));
    let query = engine_call(&session.applied(true));
    assert_eq!(query.command, "mesh_native_graph_wanted");

    let read = native_requests(&mut session, now).remove(0);
    assert_eq!(read.method, "GET");
    assert_eq!(
        read.url,
        format!("{ORIGIN}/api/v5/mesh/device/native/{ID}/certificate")
    );
    session.answered(read.ticket, Ok(answer(204, Vec::new())), now);
    let parameters = native_requests(&mut session, now).remove(0);
    assert_eq!(parameters.method, "POST");
    assert!(parameters.body.is_none());

    session.set_native_choice("eu", false).expect("offered");
    let withdraw = native_requests(&mut session, now).remove(0);
    assert_eq!(withdraw.method, "DELETE");
    let effects = session.answered(withdraw.ticket, Ok(answer(204, Vec::new())), now);
    assert!(effects.contains(&Effect::ReplaceKeys(Some("eu".into()))));
}

#[test]
fn a_refused_parameter_read_waits_as_control_says() {
    let now = Instant::now();
    let (mut session, _) = joined("active", now);
    let read = native_requests(&mut session, now).remove(0);
    let held = Response {
        retry_after: Some(120),
        ..answer(503, Vec::new())
    };
    session.answered(read.ticket, Ok(held), now);
    assert!(native_requests(&mut session, now + Duration::from_secs(119)).is_empty());
    assert_eq!(
        native_requests(&mut session, now + Duration::from_secs(120)).len(),
        1
    );
}

#[test]
fn leaving_an_active_network_takes_it_out_of_the_engine() {
    let now = Instant::now();
    let (mut session, _) = joined("active", now);
    let effects = session.set_native_choice("eu", false).expect("offered");
    assert!(matches!(
        effects.as_slice(),
        [Effect::Save(_), Effect::Apply(rows)] if rows.is_empty()
    ));
    session.applied(true);
    assert!(native_requests(&mut session, now).is_empty());
}

#[test]
fn consent_is_saved_before_the_first_request_so_that_it_can_be_withdrawn() {
    let now = Instant::now();
    let (mut session, _) = joined("preparing", now);
    let effects = session.set_native_choice("eu", true).expect("offered");
    let [Effect::Save(saved), ..] = effects.as_slice() else {
        panic!("a save first");
    };
    // The device stops here, with a request on its way.
    let (mut session, _) = Session::restore(&FEATURES, saved.expose()).expect("readable");
    session.set_native_choice("eu", false).expect("offered");
    let requests = native_requests(&mut session, now);
    assert_eq!(requests[0].method, "DELETE");
}

/// The answer of a parameter read; `credential` is all zero in a renewal.
fn parameters(credential: &str) -> Response {
    let body = json!({"data": {
        "network_id": ID, "ca_key_hash": "ab".repeat(32), "min_graph_version": 1,
        "ref_time": 1_800_000_000_u64, "credential_id": credential.repeat(16),
        "panel_nonce": "04".repeat(16),
    }});
    answer(200, body.to_string().into_bytes())
}

fn report_certificate(session: &mut Session, now: Instant) {
    let status = json!({"state": "active", "failure": null, "graph": null, "peers": [],
        "certificate": {"generation": 3, "not_after": 1_800_604_800_u64}});
    let network = NativeDeviceReportNetwork {
        id: "eu".into(),
        running: true,
        address: None,
        static_key: None,
        native: Some(serde_json::from_value(status).expect("a status")),
    };
    session
        .set_report(None, vec![network], now, 1_800_000_000)
        .expect("valid");
}

/// An active device whose engine reports a certificate, after Control answered that it has none and then these
/// parameters.
fn asked_with_a_certificate(credential: &str, now: Instant) -> (Session, Vec<Effect>) {
    let (mut session, _) = joined("active", now);
    report_certificate(&mut session, now);
    let read = native_requests(&mut session, now).remove(0);
    session.answered(read.ticket, Ok(answer(204, Vec::new())), now);
    let asked = native_requests(&mut session, now).remove(0);
    let effects = session.answered(asked.ticket, Ok(parameters(credential)), now);
    (session, effects)
}

#[test]
fn only_an_identity_control_reset_gets_new_keys_and_once() {
    let now = Instant::now();
    let (_, effects) = asked_with_a_certificate("00", now);
    assert_eq!(engine_call(&effects).command, "mesh_native_request");
    assert!(!effects.iter().any(|e| matches!(e, Effect::ReplaceKeys(_))));

    let (mut session, effects) = asked_with_a_certificate("03", now);
    assert!(matches!(
        effects.as_slice(),
        [Effect::ReplaceKeys(Some(network)), Effect::Save(_), Effect::Apply(_)] if network == "eu"
    ));
    session.applied(true);
    // The engine still names the certificate of the old keys.
    let later = now + Duration::from_secs(60);
    report_certificate(&mut session, later);
    let again = native_requests(&mut session, later).remove(0);
    let effects = session.answered(again.ticket, Ok(parameters("03")), later);
    assert_eq!(engine_call(&effects).command, "mesh_native_request");
    assert_eq!(effects.len(), 1);
}

#[test]
fn a_graph_the_engine_refuses_is_not_fetched_again_at_once() {
    let now = Instant::now();
    let (mut session, effects) = joined("active", now);
    let none =
        json!({"adopted": {"version": 0, "manifest_hash": null}, "pending": null, "wanted": []});
    session.native_engine_answered(engine_call(&effects).ticket, Ok(none.clone()), now);
    let graph_request = |session: &mut Session, at: Instant| {
        native_requests(session, at)
            .into_iter()
            .find(|request| !request.url.ends_with("/certificate"))
    };
    let head = graph_request(&mut session, now).expect("the head");
    assert!(head.url.ends_with("/head"));
    session.answered(head.ticket, Ok(answer(200, vec![1; 40])), now);
    let manifest = graph_request(&mut session, now).expect("the manifest");
    assert!(manifest.url.ends_with("/manifest"));
    let effects = session.answered(manifest.ticket, Ok(answer(200, vec![9])), now);
    session.native_engine_answered(engine_call(&effects).ticket, Ok(none), now);
    assert!(graph_request(&mut session, now + Duration::from_secs(599)).is_none());
    assert!(graph_request(&mut session, now + Duration::from_secs(600)).is_some());
}
