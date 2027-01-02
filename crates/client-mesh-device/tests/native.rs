//! The native protocol flow against scripted Control and engine answers.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use client_mesh_device::{Effect, NativeCall, Request, Response, Session};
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
