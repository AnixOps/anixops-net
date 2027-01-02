use super::*;

const FEATURES: [&str; 2] = ["mesh_native_keys", "mesh_native_protocol_v1"];

#[test]
fn a_device_that_never_enrolled_has_no_switch() {
    let session = Session::new(&FEATURES);
    assert_eq!(
        answer(&session, &FEATURES, &BTreeMap::new()),
        json!({ "ok": true, "networks": [] })
    );
}

#[test]
fn the_engine_status_is_taken_only_from_the_network_asked_for() {
    let native = json!({ "state": "active" });
    // The kernel's answer names the network `mesh-<region code>`; `networks` lists no status.
    let status = json!({
        "networks": [{ "id": "mesh-cn" }, { "id": "mesh-eu" }],
        "network": { "id": "mesh-eu", "native": native.clone() },
    });
    assert_eq!(engine_native(&status, "mesh-eu"), native);
    assert_eq!(engine_native(&status, "mesh-cn"), Value::Null);
    assert_eq!(engine_native(&Value::Null, "mesh-eu"), Value::Null);
}
