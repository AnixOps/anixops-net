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
    assert!(device
        .enroll(&dir, &FEATURES, plain, &credential, &latencies)
        .is_err());
    let url = "https://control.example";
    device
        .enroll(&dir, &FEATURES, url, &credential, &latencies)
        .unwrap();
    assert!(dir.join(super::super::device_state::FILE).exists());
}
