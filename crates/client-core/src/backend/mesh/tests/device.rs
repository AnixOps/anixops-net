use super::*;

const FEATURES: [&str; 2] = ["mesh_native_keys", "mesh_native_protocol_v1"];

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mesh-device-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_device_that_never_enrolled_wants_nothing_and_writes_nothing() {
    let dir = dir("idle");
    let mut device = Device::default();
    device.load(&dir, &FEATURES).unwrap();
    assert!(!device.wants());
    assert!(device.choose(&dir, &FEATURES, "eu", true).is_err());
    assert!(!dir.join(super::super::device_state::FILE).exists());
}

#[test]
fn a_damaged_state_is_an_error_until_the_user_resets_it() {
    let dir = dir("damaged");
    let file = dir.join(super::super::device_state::FILE);
    std::fs::write(&file, b"{").unwrap();
    let mut device = Device::default();
    assert!(device.load(&dir, &FEATURES).is_err());
    assert!(device.leave(&dir, &FEATURES).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"{");
    device.reset(&dir).unwrap();
    assert!(device.load(&dir, &FEATURES).is_ok());
}

#[test]
fn an_enrollment_is_saved_before_it_is_sent() {
    let dir = dir("enroll");
    let mut device = Device::default();
    let credential = format!("mse_{}", "a".repeat(43));
    let latencies = BTreeMap::new();
    let plain = "http://control.example";
    let refused = device.enroll(&dir, &FEATURES, plain, &credential, &latencies);
    assert!(matches!(refused, Ok(Some(_))));
    let url = "https://control.example";
    device
        .enroll(&dir, &FEATURES, url, &credential, &latencies)
        .unwrap();
    assert!(dir.join(super::super::device_state::FILE).exists());
}

#[test]
fn networks_that_are_gone_are_withdrawn_also_from_the_next_engine() {
    let dir = dir("gone");
    let mut device = Device::default();
    let row = Row {
        id: "eu".into(),
        config: Map::new(),
    };
    device
        .perform(&dir, vec![Effect::Apply(vec![row])])
        .unwrap();
    assert!(device.wants() && !device.retire);
    device
        .perform(&dir, vec![Effect::Apply(Vec::new())])
        .unwrap();
    assert!(!device.wants() && device.retire);
}

#[test]
fn a_single_outbound_gets_a_routing_section_for_the_managed_networks() {
    let single = json!({
        "schema_version": 1,
        "profile_id": "p",
        "outbound": { "type": "direct" },
    });
    let routed = with_routing(single.to_string());
    let value: Value = serde_json::from_str(&routed).unwrap();
    assert!(value.get("outbound").is_none());
    assert_eq!(value["routing"]["rules"], json!(["FINAL,node"]));
    assert_eq!(with_routing(routed.clone()), routed);
    assert_eq!(with_routing("{".to_string()), "{");
}
