use super::*;

const CONTROL: &str = "https://control.example.com";
const FEATURES: [&str; 1] = ["mesh_native_keys"];
const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "anixops-device-state-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// The saved bytes of a session that has an identity.
fn session_bytes() -> Vec<u8> {
    let mut session = Session::new(&FEATURES);
    let effects = session
        .enroll(CONTROL, "mse_fixture", &Default::default(), [7; 32])
        .unwrap();
    let [Effect::Save(secret)] = effects.as_slice() else {
        panic!("one save");
    };
    secret.expose().to_vec()
}

fn saved(name: &str) -> (PathBuf, DeviceState) {
    let dir = folder(name);
    let mut state = DeviceState::new(dir.clone());
    state.save_session(&session_bytes()).unwrap();
    (dir, state)
}

#[test]
fn keys_are_made_once_and_kept() {
    let (dir, mut state) = saved("kept");
    let keys = state.native_keys(CONTROL, "eu").unwrap();
    assert_ne!(keys.static_key, keys.sign_seed);
    assert_ne!(keys.static_key, KEY);
    assert!(keys.dir.is_dir());
    assert_eq!(format!("{keys:?}"), "NativeKeys");
    state.save_session(&session_bytes()).unwrap();
    let mut again = DeviceState::new(dir.clone());
    assert_eq!(again.native_keys(CONTROL, "eu").unwrap(), keys);
    assert_ne!(again.native_keys(CONTROL, "us").unwrap(), keys);
    assert_eq!(again.is_native(CONTROL, "eu"), Ok(false));
    again.set_native(CONTROL, "eu", true).unwrap();
    assert_eq!(state.is_native(CONTROL, "eu"), Ok(true));
    again.open_session(&FEATURES).unwrap();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_new_device_has_no_keys_before_its_session_is_saved() {
    let dir = folder("new");
    let mut state = DeviceState::new(dir.clone());
    assert!(state.open_session(&FEATURES).is_ok());
    assert_eq!(state.is_native(CONTROL, "eu"), Ok(false));
    assert!(state.native_keys(CONTROL, "eu").is_err());
    assert!(!dir.join(FILE).exists());
}

#[test]
fn a_damaged_or_lost_file_is_an_error_and_stays() {
    let (dir, mut state) = saved("damaged");
    state.native_keys(CONTROL, "eu").unwrap();
    fs::write(dir.join(FILE), b"damaged").unwrap();
    assert!(state.open_session(&FEATURES).is_err());
    assert!(state.is_native(CONTROL, "eu").is_err());
    assert!(state.native_keys(CONTROL, "eu").is_err());
    assert!(state.save_session(&session_bytes()).is_err());
    assert_eq!(fs::read(dir.join(FILE)).unwrap(), b"damaged");

    fs::remove_file(dir.join(FILE)).unwrap();
    assert!(state.open_session(&FEATURES).is_err());
    assert!(state.save_session(&session_bytes()).is_err());
    // The graph directories alone tell as much.
    fs::remove_file(dir.join(MARKER_FILE)).unwrap();
    assert!(state.native_keys(CONTROL, "eu").is_err());

    state.reset().unwrap();
    assert!(state.open_session(&FEATURES).is_ok());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_lost_graph_directory_is_not_made_again() {
    let (dir, mut state) = saved("graph");
    let keys = state.native_keys(CONTROL, "eu").unwrap();
    fs::remove_dir_all(&keys.dir).unwrap();
    assert_eq!(
        state.native_keys(CONTROL, "eu"),
        Err(GRAPH_LOST.to_string())
    );
    assert!(!keys.dir.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_session_that_cannot_be_restored_is_not_replaced() {
    let (dir, mut state) = saved("session");
    state.save_session(b"not a session").unwrap();
    assert!(state.open_session(&FEATURES).is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_compatibility_key_is_made_once_and_kept() {
    let (dir, mut state) = saved("compat");
    let key = state.compat_key(CONTROL, "eu").unwrap();
    assert_ne!(key, state.compat_key(CONTROL, "us").unwrap());
    state.save_session(&session_bytes()).unwrap();
    state.replace_keys(CONTROL, None).unwrap();
    let mut again = DeviceState::new(dir);
    assert_eq!(again.compat_key(CONTROL, "eu").unwrap(), key);
}
