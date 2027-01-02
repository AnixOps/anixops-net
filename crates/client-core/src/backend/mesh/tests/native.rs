use std::fs;
use std::path::PathBuf;

use client_mesh_device::{Effect, Session};
use serde_json::json;

use super::*;

const CONTROL: &str = "https://control.example.com";

fn saved(name: &str) -> (PathBuf, DeviceState) {
    let dir =
        std::env::temp_dir().join(format!("anixops-native-rows-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mut state = DeviceState::new(dir.clone());
    let mut session = Session::new(&["mesh_native_keys"]);
    let effects = session
        .enroll(CONTROL, "mse_fixture", &Default::default(), [7; 32])
        .unwrap();
    let [Effect::Save(secret)] = effects.as_slice() else {
        panic!("one save");
    };
    state.save_session(secret.expose()).unwrap();
    (dir, state)
}

fn row(native: Option<&str>) -> Row {
    let mut config = serde_json::Map::new();
    if let Some(state) = native {
        config.insert("native".into(), json!({ "state": state }));
    }
    Row {
        id: "eu".into(),
        config,
    }
}

#[test]
fn an_active_network_gets_its_keys_and_stays_native_until_off() {
    let (dir, mut state) = saved("active");
    let rows = prepare_rows(&mut state, CONTROL, vec![row(Some("active"))]).unwrap();
    let keys = state.native_keys(CONTROL, "eu").unwrap();
    assert_eq!(
        rows[0].config["native"]["static_private_key"],
        json!(keys.static_key)
    );
    assert_eq!(state.is_native(CONTROL, "eu"), Ok(true));
    assert!(prepare_rows(&mut state, CONTROL, vec![row(None)]).is_err());

    let off = prepare_rows(&mut state, CONTROL, vec![row(Some("off"))]).unwrap();
    assert!(off[0].config["native"].get("static_private_key").is_none());
    assert_eq!(state.is_native(CONTROL, "eu"), Ok(true));
    confirm_rows(&mut state, CONTROL, &off).unwrap();
    assert_eq!(state.is_native(CONTROL, "eu"), Ok(false));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn replaced_keys_are_new_and_keep_the_plane() {
    let (dir, mut state) = saved("replaced");
    let old = state.native_keys(CONTROL, "eu").unwrap();
    state.set_native(CONTROL, "eu", true).unwrap();
    state.replace_keys(CONTROL, Some("us")).unwrap();
    assert_eq!(state.native_keys(CONTROL, "eu").unwrap(), old);
    state.replace_keys(CONTROL, None).unwrap();
    let new = state.native_keys(CONTROL, "eu").unwrap();
    assert_ne!(new.static_key, old.static_key);
    assert_ne!(new.sign_seed, old.sign_seed);
    assert_eq!(new.dir, old.dir);
    assert_eq!(state.is_native(CONTROL, "eu"), Ok(true));
    let _ = fs::remove_dir_all(dir);
}
