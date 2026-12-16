use super::*;

use super::tests::{config, test_dir};

const KEY_A: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
const KEY_B: &str = "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=";

fn with_node(name: &str, node: Value) -> Value {
    let mut config = config(name, "s");
    for (key, value) in node.as_object().unwrap() {
        config["node"][key] = value.clone();
    }
    config
}

// 10.144.x.x are mesh virtual addresses (the mesh network's own range), not addresses of a real host.
fn ready(name: &str) -> Value {
    with_node(
        name,
        json!({ "role": "full", "relay": true, "waypoint_relay": true, "address": "10.144.0.5/24" }),
    )
}

fn saved(dir: &Path, name: &str) -> Value {
    load(dir)
        .unwrap()
        .into_iter()
        .find(|network| network.name == name)
        .unwrap()
        .config
}

fn paths_of(dir: &Path, name: &str, paths: Value) {
    let mut config = saved(dir, name);
    config["routing"] = json!({ "paths": paths });
    store(
        dir,
        &[SavedNetwork {
            name: name.into(),
            joined: false,
            config,
        }],
    )
    .unwrap();
}

fn taken(_: Value) -> Option<Value> {
    Some(json!({ "ok": true }))
}

fn code(refusal: &Value) -> &str {
    refusal["error"]["code"].as_str().unwrap()
}

#[test]
fn a_path_list_without_bidirectional_entries_goes_through_without_asking_the_engine() {
    let dir = test_dir("bidi-plain");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let list = json!([{ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"] }]);
    let got = prepare_paths(&dir, "a", list.clone(), || panic!("asked")).unwrap();
    assert_eq!(got, list);
    // An explicit false is a plain entry too.
    let off =
        json!([{ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": false }]);
    assert_eq!(
        prepare_paths(&dir, "a", off.clone(), || panic!("asked")).unwrap(),
        off
    );
    // Not a list, or a network that is not saved: the save answers that itself.
    assert_eq!(
        prepare_paths(&dir, "a", json!("x"), || panic!()).unwrap(),
        json!("x")
    );
    assert_eq!(
        prepare_paths(&dir, "zz", off.clone(), || panic!()).unwrap(),
        off
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_bidirectional_entry_needs_the_capability_and_is_otherwise_not_sent() {
    let dir = test_dir("bidi-capable");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let list =
        json!([{ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": true }]);
    let refusal = prepare_paths(&dir, "a", list.clone(), || false).unwrap_err();
    assert_eq!(code(&refusal), BIDIRECTIONAL_UNSUPPORTED);
    // An empty saved list does not change it: creating the first path is checked too.
    assert_eq!(
        prepare_paths(&dir, "a", list.clone(), || true).unwrap(),
        list
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_saved_bidirectional_path_cannot_be_dropped_by_an_engine_that_cannot_keep_it() {
    let dir = test_dir("bidi-keep");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    paths_of(
        &dir,
        "a",
        json!([{ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": true }]),
    );
    let other = json!([{ "to_subnet": "198.51.100.0/24", "via": ["10.144.0.1"] }]);
    let refusal = prepare_paths(&dir, "a", other.clone(), || false).unwrap_err();
    assert_eq!(code(&refusal), BIDIRECTIONAL_UNSUPPORTED);
    // Turning it off explicitly is an edit as well, and needs the capability too.
    let off =
        json!([{ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": false }]);
    assert!(prepare_paths(&dir, "a", off.clone(), || false).is_err());
    assert_eq!(prepare_paths(&dir, "a", off.clone(), || true).unwrap(), off);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_entry_that_says_nothing_keeps_the_saved_flag_of_its_target() {
    let dir = test_dir("bidi-carry");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    paths_of(
        &dir,
        "a",
        json!([
            { "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": true },
            { "to_peer": "10.144.0.9", "via": ["10.144.0.1"] },
        ]),
    );
    // A window that cannot show the option rebuilds the list without it.
    let sent = json!([
        { "to_subnet": "192.0.2.0/24", "via": ["10.144.0.2"] },
        { "to_peer": "10.144.0.9", "via": ["10.144.0.1"] },
        { "to_subnet": "198.51.100.0/24", "via": ["10.144.0.1"] },
    ]);
    let got = prepare_paths(&dir, "a", sent, || true).unwrap();
    assert_eq!(got[0]["bidirectional"], json!(true));
    assert!(got[1].get("bidirectional").is_none());
    assert!(got[2].get("bidirectional").is_none());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_malformed_flag_or_a_bidirectional_entry_without_waypoints_is_refused() {
    let dir = test_dir("bidi-invalid");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    for entry in [
        json!({ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": "yes" }),
        json!({ "to_subnet": "192.0.2.0/24", "via": ["10.144.0.1"], "bidirectional": null }),
        json!({ "to_subnet": "192.0.2.0/24", "via": [], "bidirectional": true }),
        json!({ "to_subnet": "192.0.2.0/24", "bidirectional": true }),
    ] {
        let refusal = prepare_paths(&dir, "a", json!([entry]), || true).unwrap_err();
        assert_eq!(code(&refusal), "bidirectional_invalid", "{entry}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_waypoint_edit_is_read_from_the_engine_command() {
    let setting = json!({ "enabled": false, "grants": [] });
    let set = json!({ "cmd": "mesh_set_bidirectional_waypoint", "network": "a", "bidirectional_waypoint": setting });
    assert_eq!(
        waypoint_edit(&set),
        Some(WaypointEdit {
            network: "a".into(),
            setting: setting.clone()
        })
    );
    for other in [
        json!({ "cmd": "mesh_set_relay", "network": "a", "enabled": true }),
        json!({ "cmd": "mesh_set_bidirectional_waypoint", "network": "a" }),
        json!({ "cmd": "mesh_set_bidirectional_waypoint", "bidirectional_waypoint": setting }),
    ] {
        assert_eq!(waypoint_edit(&other), None, "{other}");
    }
}

#[test]
fn the_setting_is_stored_as_the_engine_took_it_and_nothing_else_changes() {
    let dir = test_dir("bidi-wp-stored");
    save_network(&dir, ready("a"), |_| None).unwrap();
    let before = saved(&dir, "a");
    assert_eq!(
        super::bidirectional::summary(load(&dir).unwrap().first())["enabled"],
        json!(false)
    );
    let setting = json!({ "enabled": true, "grants": [
        { "member_key": KEY_A, "to_subnet": "192.0.2.0/24" },
        { "member_key": KEY_B, "to_peer": "10.144.0.9" },
        { "member_key": KEY_A, "to_subnet": "192.0.2.0/24" },
    ]});
    let mut sent = Vec::new();
    let answer = save_waypoint(&dir, "a", &setting, true, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer, json!({ "ok": true }));
    let stored = json!({ "enabled": true, "grants": [
        { "member_key": KEY_A, "to_subnet": "192.0.2.0/24" },
        { "member_key": KEY_B, "to_peer": "10.144.0.9" },
    ]});
    assert_eq!(
        sent,
        [
            json!({ "cmd": "mesh_set_bidirectional_waypoint", "network": "a", "bidirectional_waypoint": stored })
        ]
    );
    let config = saved(&dir, "a");
    assert_eq!(config["node"]["bidirectional_waypoint"], stored);
    // The two switches it depends on are not touched.
    assert_eq!(config["node"]["relay"], before["node"]["relay"]);
    assert_eq!(
        config["node"]["waypoint_relay"],
        before["node"]["waypoint_relay"]
    );
    assert_eq!(config["network"]["secret"], "s");
    let shown = super::bidirectional::summary(load(&dir).unwrap().first());
    assert_eq!(shown["enabled"], json!(true));
    assert_eq!(
        shown["grants"][1],
        json!({ "memberKey": KEY_B, "kind": "peer", "target": "10.144.0.9" })
    );
    assert_eq!(shown["secure"], json!(true));
    // Removing a grant and turning it off replaces the whole setting; with no engine only the file changes.
    let off = json!({ "enabled": false, "grants": [] });
    save_waypoint(&dir, "a", &off, true, |_| None).unwrap();
    assert_eq!(saved(&dir, "a")["node"]["bidirectional_waypoint"], off);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn turning_it_on_needs_a_secure_full_node_that_relays_and_forwards_for_waypoints() {
    let on = json!({ "enabled": true, "grants": [] });
    let cases = [
        (
            "not_full",
            json!({ "role": "access", "listen": [], "relay": false }),
            "waypoint_not_full",
        ),
        (
            "relay",
            json!({ "role": "full", "relay": false, "waypoint_relay": false }),
            "waypoint_relay_off",
        ),
        (
            "forward",
            json!({ "role": "full", "relay": true, "waypoint_relay": false }),
            "waypoint_forward_off",
        ),
    ];
    for (name, node, expected) in cases {
        let dir = test_dir(&format!("bidi-wp-{name}"));
        save_network(&dir, with_node("a", node), |_| None).unwrap();
        let mut asked = false;
        let answer = save_waypoint(&dir, "a", &on, true, |_| {
            asked = true;
            None
        })
        .unwrap();
        assert_eq!(code(&answer), expected);
        assert!(!asked, "{name}");
        // Turning it off is never blocked by a prerequisite.
        let off = json!({ "enabled": false, "grants": [] });
        assert_eq!(
            save_waypoint(&dir, "a", &off, true, |_| None).unwrap(),
            json!({ "ok": true })
        );
        fs::remove_dir_all(&dir).unwrap();
    }
    let dir = test_dir("bidi-wp-secure");
    let mut legacy = ready("a");
    legacy["network"]["kind"] = json!("legacy");
    legacy["network"]
        .as_object_mut()
        .unwrap()
        .remove("secure_mode");
    save_network(&dir, legacy, |_| None).unwrap();
    let answer = save_waypoint(&dir, "a", &on, true, |_| None).unwrap();
    assert_eq!(code(&answer), "waypoint_not_secure");
    assert_eq!(
        super::bidirectional::summary(load(&dir).unwrap().first())["secure"],
        json!(false)
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_grant_that_is_not_one_verified_key_and_one_target_is_refused() {
    let dir = test_dir("bidi-wp-grants");
    save_network(&dir, ready("a"), |_| None).unwrap();
    let bad = [
        json!({ "to_subnet": "192.0.2.0/24" }),
        json!({ "member_key": "fra-gw", "to_subnet": "192.0.2.0/24" }),
        json!({ "member_key": "AQEB", "to_subnet": "192.0.2.0/24" }),
        json!({ "member_key": KEY_A }),
        json!({ "member_key": KEY_A, "to_peer": "10.144.0.9", "to_subnet": "192.0.2.0/24" }),
        json!({ "member_key": KEY_A, "to_peer": "host" }),
        json!({ "member_key": KEY_A, "to_peer": "10.144.0.5" }),
        json!({ "member_key": KEY_A, "to_subnet": "192.0.2.5/24" }),
        json!({ "member_key": KEY_A, "to_subnet": "192.0.2.0" }),
        json!({ "member_key": KEY_A, "to_subnet": "192.0.2.0/33" }),
        json!({ "member_key": KEY_A, "to_subnet": "10.144.0.0/16" }),
        json!({ "member_key": KEY_A, "to_subnet": "10.144.0.128/25" }),
        json!({ "member_key": KEY_A, "to_subnet": "192.0.2.0/24", "name": "fra-gw" }),
        json!("grant"),
    ];
    for grant in bad {
        let setting = json!({ "enabled": false, "grants": [grant] });
        let answer = save_waypoint(&dir, "a", &setting, true, |_| panic!("asked")).unwrap();
        assert_eq!(code(&answer), "waypoint_invalid", "{grant}");
    }
    for setting in [
        json!("on"),
        json!({ "enabled": "yes" }),
        json!({ "grants": "none" }),
        json!({ "enabled": false, "extra": 1 }),
    ] {
        let answer = save_waypoint(&dir, "a", &setting, true, |_| panic!("asked")).unwrap();
        assert_eq!(code(&answer), "waypoint_invalid", "{setting}");
    }
    // Grants can be prepared while it is off, and an IPv6 target is written canonically.
    let ok = json!({ "enabled": false, "grants": [{ "member_key": KEY_A, "to_subnet": "2001:db8::/32" }] });
    save_waypoint(&dir, "a", &ok, true, |_| None).unwrap();
    assert_eq!(saved(&dir, "a")["node"]["bidirectional_waypoint"], ok);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_engine_without_the_capability_takes_nothing_but_the_default() {
    let dir = test_dir("bidi-wp-incapable");
    save_network(&dir, ready("a"), |_| None).unwrap();
    let on = json!({ "enabled": true, "grants": [] });
    let answer = save_waypoint(&dir, "a", &on, false, |_| panic!("asked")).unwrap();
    assert_eq!(code(&answer), "waypoint_unsupported");
    let off = json!({ "enabled": false, "grants": [] });
    assert_eq!(
        save_waypoint(&dir, "a", &off, false, |_| panic!("asked")).unwrap(),
        json!({ "ok": true })
    );
    assert!(saved(&dir, "a")["node"]
        .get("bidirectional_waypoint")
        .is_none());
    // A saved setting cannot be cleared through an engine that cannot take it.
    save_waypoint(&dir, "a", &on, true, |_| None).unwrap();
    let answer = save_waypoint(&dir, "a", &off, false, |_| panic!("asked")).unwrap();
    assert_eq!(code(&answer), "waypoint_unsupported");
    assert_eq!(
        saved(&dir, "a")["node"]["bidirectional_waypoint"]["enabled"],
        json!(true)
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refusal_of_the_engine_is_answered_and_saves_nothing() {
    let dir = test_dir("bidi-wp-refused");
    save_network(&dir, ready("a"), |_| None).unwrap();
    let on = json!({ "enabled": true, "grants": [] });
    let refused = json!({ "ok": false, "error": { "code": "managed_owner_conflict" } });
    let answer = save_waypoint(&dir, "a", &on, true, |_| Some(refused.clone())).unwrap();
    assert_eq!(answer, refused);
    assert!(saved(&dir, "a")["node"]
        .get("bidirectional_waypoint")
        .is_none());
    assert!(save_waypoint(&dir, "missing", &on, true, taken)
        .unwrap_err()
        .starts_with("mesh.not_found"));
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn a_setting_the_file_cannot_hold_is_sent_back_to_the_engine() {
    let dir = test_dir("bidi-wp-rollback");
    save_network(&dir, ready("a"), |_| None).unwrap();
    let on = json!({ "enabled": true, "grants": [] });
    let mut sent = Vec::new();
    let answer = save_waypoint(&dir, "a", &on, true, |request| {
        if sent.is_empty() {
            fs::remove_file(path(&dir)).unwrap();
            fs::create_dir(path(&dir)).unwrap();
        }
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(code(&answer), "waypoint_not_saved");
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1]["bidirectional_waypoint"],
        json!({ "enabled": false, "grants": [] })
    );
    fs::remove_dir(path(&dir)).unwrap();
    save_network(&dir, ready("a"), |_| None).unwrap();
    let mut count = 0;
    let answer = save_waypoint(&dir, "a", &on, true, |_| {
        count += 1;
        if count > 1 {
            return Some(json!({ "ok": false, "error": { "code": "other" } }));
        }
        fs::remove_file(path(&dir)).unwrap();
        fs::create_dir(path(&dir)).unwrap();
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(code(&answer), "waypoint_not_restored");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_snapshot_summary_is_null_for_a_network_that_is_not_saved_here() {
    assert!(super::bidirectional::summary(None).is_null());
}
