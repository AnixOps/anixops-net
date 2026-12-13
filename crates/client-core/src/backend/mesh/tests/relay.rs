use super::*;

use super::tests::{config, test_dir};

fn relay_of(dir: &Path, name: &str) -> Value {
    let network = load(dir)
        .unwrap()
        .into_iter()
        .find(|network| network.name == name)
        .unwrap();
    network.config["node"]["relay"].clone()
}

fn with_node(name: &str, node: Value) -> Value {
    let mut config = config(name, "s");
    for (key, value) in node.as_object().unwrap() {
        config["node"][key] = value.clone();
    }
    config
}

fn taken(_: Value) -> Option<Value> {
    Some(json!({ "ok": true }))
}

fn refused(detail: &str) -> Option<Value> {
    Some(json!({ "ok": false, "error": { "code": "invalid_argument", "detail": detail } }))
}

#[test]
fn a_relay_edit_is_read_from_the_engine_command() {
    let set = json!({ "cmd": "mesh_set_relay", "network": "a", "enabled": true });
    assert_eq!(
        relay_edit(&set),
        Some(RelayEdit {
            network: "a".into(),
            enabled: true
        })
    );
    for other in [
        json!({ "cmd": "mesh_set_host_mode", "network": "a", "enabled": true }),
        json!({ "cmd": "mesh_set_relay", "network": "a" }),
        json!({ "cmd": "mesh_set_relay", "network": "a", "enabled": "yes" }),
        json!({ "cmd": "mesh_set_relay", "enabled": true }),
    ] {
        assert_eq!(relay_edit(&other), None, "{other}");
    }
}

#[test]
fn the_choice_is_stored_as_the_engine_took_it_and_nothing_else_changes() {
    let dir = test_dir("relay-stored");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    // Off until the user chooses.
    assert_eq!(relay_of(&dir, "a"), json!(false));
    let mut sent = Vec::new();
    let answer = save_relay(&dir, "a", true, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer, json!({ "ok": true }));
    assert_eq!(
        sent,
        [json!({ "cmd": "mesh_set_relay", "network": "a", "enabled": true })]
    );
    assert_eq!(relay_of(&dir, "a"), json!(true));
    let config = load(&dir).unwrap().remove(0).config;
    assert!(saved_relay(&config));
    assert_eq!(config["network"]["secret"], "s");
    assert_eq!(config["peers"].as_array().unwrap().len(), 1);
    // With no engine only the file changes.
    save_relay(&dir, "a", false, |_| None).unwrap();
    assert_eq!(relay_of(&dir, "a"), json!(false));
    // The saved value is what a start injects into the profile.
    save_relay(&dir, "a", true, |_| None).unwrap();
    let entries = outbounds(&load(&dir).unwrap());
    assert_eq!(entries["mesh-a"]["node"]["relay"], json!(true));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refusal_of_the_engine_is_worded_and_saves_nothing() {
    let dir = test_dir("relay-refused");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    save_relay(&dir, "a", true, |_| None).unwrap();
    let answer = save_relay(&dir, "a", false, |_| {
        refused("mesh node.waypoint_relay is on, turn it off first")
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "relay_waypoint_on");
    let answer = save_relay(&dir, "a", false, |_| {
        refused("mesh access nodes do not relay")
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "relay_not_full");
    // Any other refusal stays as the engine gave it.
    let other = json!({ "ok": false, "error": { "code": "managed_owner_conflict" } });
    let answer = save_relay(&dir, "a", false, |_| Some(other.clone())).unwrap();
    assert_eq!(answer, other);
    let answer = save_relay(&dir, "a", false, |_| refused("something else")).unwrap();
    assert_eq!(answer["error"]["code"], "invalid_argument");
    assert_eq!(relay_of(&dir, "a"), json!(true));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn turning_off_is_refused_before_the_engine_while_the_configuration_relays_for_waypoints() {
    let dir = test_dir("relay-waypoint");
    let waypoint = with_node("a", json!({ "waypoint_relay": true, "relay": true }));
    save_network(&dir, waypoint, |_| None).unwrap();
    let mut asked = false;
    let answer = save_relay(&dir, "a", false, |_| {
        asked = true;
        None
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "relay_waypoint_on");
    assert!(!asked);
    assert_eq!(relay_of(&dir, "a"), json!(true));
    // Turning on is allowed, and leaves `waypoint_relay` as it was.
    assert_eq!(
        save_relay(&dir, "a", true, taken).unwrap(),
        json!({ "ok": true })
    );
    let config = load(&dir).unwrap().remove(0).config;
    assert_eq!(config["node"]["waypoint_relay"], json!(true));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_access_node_or_an_unknown_network_has_no_switch() {
    let dir = test_dir("relay-access");
    let phone = with_node("phone", json!({ "role": "access", "listen": [] }));
    save_network(&dir, phone, |_| None).unwrap();
    let mut asked = false;
    let answer = save_relay(&dir, "phone", true, |_| {
        asked = true;
        None
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "relay_not_full");
    assert!(!asked);
    assert!(save_relay(&dir, "missing", true, taken)
        .unwrap_err()
        .starts_with("mesh.not_found"));
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn a_choice_the_file_cannot_hold_is_sent_back_to_the_engine() {
    let dir = test_dir("relay-rollback");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let mut sent = Vec::new();
    let answer = save_relay(&dir, "a", true, |request| {
        // The engine takes the value; then the file is gone and a folder is in its place.
        if sent.is_empty() {
            fs::remove_file(path(&dir)).unwrap();
            fs::create_dir(path(&dir)).unwrap();
        }
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "relay_not_saved");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["enabled"], json!(false));
    // An engine that does not take the old value back leaves the two disagreeing.
    fs::remove_dir(path(&dir)).unwrap();
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let mut count = 0;
    let answer = save_relay(&dir, "a", true, |_| {
        count += 1;
        if count > 1 {
            return Some(json!({ "ok": false, "error": { "code": "other" } }));
        }
        fs::remove_file(path(&dir)).unwrap();
        fs::create_dir(path(&dir)).unwrap();
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "relay_not_restored");
    fs::remove_dir_all(&dir).unwrap();
}

/// What the engine is sent after a join, in order.
fn commands(sent: &[Value]) -> Vec<(String, Option<bool>)> {
    sent.iter()
        .map(|request| {
            (
                request["cmd"].as_str().unwrap().to_string(),
                request["enabled"].as_bool(),
            )
        })
        .collect()
}

#[test]
fn the_saved_choice_is_sent_again_after_every_join() {
    let dir = test_dir("relay-reapply");
    let mut sent = Vec::new();
    // Saving a network joins it: the default (off) is sent after the join.
    save_network(&dir, config("a", "s"), |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    let last = commands(&sent).pop().unwrap();
    assert_eq!(last, ("mesh_set_relay".to_string(), Some(false)));
    let join = commands(&sent)
        .iter()
        .position(|(cmd, _)| cmd == "mesh_join")
        .unwrap();
    assert_eq!(join + 2, sent.len());
    save_relay(&dir, "a", true, |_| None).unwrap();
    // Leaving and joining again, and the start of an engine that joins what is saved.
    set_joined(&dir, "a", false, taken).unwrap();
    let mut sent = Vec::new();
    set_joined(&dir, "a", true, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(
        commands(&sent),
        [
            ("mesh_join".to_string(), None),
            ("mesh_set_relay".to_string(), Some(true))
        ]
    );
    let mut sent = Vec::new();
    let refusals = join_saved(&load(&dir).unwrap(), |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    });
    assert!(refusals.is_empty());
    assert_eq!(
        commands(&sent),
        [
            ("mesh_join".to_string(), None),
            ("mesh_set_relay".to_string(), Some(true))
        ]
    );
    assert_eq!(sent[1]["network"], "a");
    // Leaving sends nothing about relaying.
    let mut sent = Vec::new();
    set_joined(&dir, "a", false, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(commands(&sent), [("mesh_leave".to_string(), None)]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_sent_for_an_access_node_or_a_refused_join_and_a_refusal_never_fails_the_join() {
    let dir = test_dir("relay-reapply-skipped");
    let mut sent = Vec::new();
    let phone = with_node("p", json!({ "role": "access", "listen": [] }));
    save_network(&dir, phone, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert!(!commands(&sent)
        .iter()
        .any(|(cmd, _)| cmd == "mesh_set_relay"));
    // A join the engine refused is not followed by the switch.
    let mut sent = Vec::new();
    let refused_join = join_saved(&load(&dir).unwrap(), |request| {
        sent.push(request);
        Some(json!({ "ok": false, "error": { "code": "mesh.join_failed" } }))
    });
    assert_eq!(refused_join.len(), 1);
    assert_eq!(sent.len(), 1);
    fs::remove_dir_all(&dir).unwrap();
    // An engine without the command is left alone; any other refusal is reported by the rejoin, not the join.
    let dir = test_dir("relay-reapply-refusal");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let answer_with = |reply: Value| {
        join_saved(&load(&dir).unwrap(), |request| {
            Some(if request["cmd"] == "mesh_set_relay" {
                reply.clone()
            } else {
                json!({ "ok": true })
            })
        })
    };
    assert!(answer_with(json!({ "ok": false, "error": { "code": "unsupported" } })).is_empty());
    let other = answer_with(json!({ "ok": false, "error": { "code": "not_found" } }));
    assert_eq!(other.len(), 1);
    let answer = set_joined(&dir, "a", true, |request| {
        Some(if request["cmd"] == "mesh_set_relay" {
            json!({ "ok": false, "error": { "code": "not_found" } })
        } else {
            json!({ "ok": true })
        })
    })
    .unwrap();
    assert_eq!(answer, json!({ "ok": true }));
    // The kernel keeps relaying on for a waypoint: an off value is not sent.
    let waypoint = with_node("w", json!({ "waypoint_relay": true }));
    save_network(&dir, waypoint, |_| None).unwrap();
    let mut sent = Vec::new();
    join_saved(&load(&dir).unwrap(), |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    });
    assert!(!commands(&sent)
        .iter()
        .any(|(cmd, _)| cmd == "mesh_set_relay"));
    fs::remove_dir_all(&dir).unwrap();
}
