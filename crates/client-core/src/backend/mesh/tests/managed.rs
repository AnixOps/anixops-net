use super::*;

const FEATURES: [&str; 2] = ["mesh_native_keys", "mesh_native_protocol_v1"];

#[test]
fn a_device_that_never_enrolled_has_no_switch() {
    let session = Session::new(&FEATURES);
    assert_eq!(
        answer(&session, &FEATURES, &Value::Null),
        json!({ "ok": true, "networks": [] })
    );
    let dir = std::env::temp_dir().join(format!("mesh-managed-{}", std::process::id()));
    let mut state = DeviceState::new(dir.clone());
    assert!(choose(&mut state, &FEATURES, "eu", true).is_err());
    assert!(!dir.join(super::super::device_state::FILE).exists());
}

#[test]
fn the_engine_status_of_a_network_is_found_by_its_id() {
    let native = json!({ "state": "active" });
    let one = json!({ "network": { "id": "eu", "native": native.clone() } });
    let many = json!({ "networks": [{ "id": "cn" }, { "id": "eu", "native": native.clone() }] });
    assert_eq!(engine_native(&one, "eu"), native);
    assert_eq!(engine_native(&many, "eu"), native);
    assert_eq!(engine_native(&many, "cn"), Value::Null);
    assert_eq!(engine_native(&Value::Null, "eu"), Value::Null);
}
