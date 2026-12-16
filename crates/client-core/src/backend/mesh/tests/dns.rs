use super::*;

use super::tests::{config, test_dir};

fn saved_of(dir: &Path, name: &str) -> Value {
    load(dir)
        .unwrap()
        .into_iter()
        .find(|network| network.name == name)
        .unwrap()
        .config
}

#[test]
fn a_dns_edit_needs_a_network_a_boolean_and_a_text_suffix() {
    let set = json!({ "cmd": "mesh_set_dns", "network": "a", "enabled": false, "suffix": "lab.internal" });
    assert_eq!(
        dns_edit(&set),
        Some(DnsEdit {
            network: "a".into(),
            enabled: false,
            suffix: Some("lab.internal".into())
        })
    );
    assert!(
        dns_edit(&json!({ "cmd": "mesh_set_dns", "network": "a", "enabled": true }))
            .is_some_and(|edit| edit.suffix.is_none())
    );
    for other in [
        // The device-wide override goes to the engine as it is.
        json!({ "cmd": "mesh_set_dns", "enabled": true, "suffix": "mesh.internal" }),
        json!({ "cmd": "mesh_set_dns", "network": "a" }),
        json!({ "cmd": "mesh_set_dns", "network": "a", "enabled": "yes" }),
        json!({ "cmd": "mesh_set_dns", "network": "a", "enabled": true, "suffix": 1 }),
        json!({ "cmd": "mesh_set_relay", "network": "a", "enabled": true }),
    ] {
        assert_eq!(dns_edit(&other), None, "{other}");
    }
}

#[test]
fn a_network_the_user_adds_resolves_internal_names_unless_the_form_says_otherwise() {
    let dir = test_dir("dns-default");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    assert_eq!(saved_of(&dir, "a")["dns"], json!({ "enabled": true }));
    assert!(saved_dns(&saved_of(&dir, "a")));
    let mut off = config("b", "s");
    off["dns"] = json!({ "enabled": false });
    save_network(&dir, off, |_| None).unwrap();
    assert_eq!(saved_of(&dir, "b")["dns"], json!({ "enabled": false }));
    // Saving a network again never turns a choice back on.
    save_dns(
        &dir,
        &DnsEdit {
            network: "b".into(),
            enabled: false,
            suffix: None,
        },
        |_| None,
    )
    .unwrap();
    let again = saved_of(&dir, "b");
    save_network(&dir, again, |_| None).unwrap();
    assert!(!saved_dns(&saved_of(&dir, "b")));
    let mut bare = saved_of(&dir, "b");
    bare.as_object_mut().unwrap().remove("dns");
    save_network(&dir, bare, |_| None).unwrap();
    assert!(
        !saved_dns(&saved_of(&dir, "b")),
        "an existing network is left as it was"
    );
    assert!(with_default_dns(json!({ "dns": {} }))["dns"]
        .get("enabled")
        .is_none());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_choice_goes_to_the_engine_first_and_is_then_saved_for_the_next_start() {
    let dir = test_dir("dns-saved");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let edit = DnsEdit {
        network: "a".into(),
        enabled: false,
        suffix: Some("lab.internal".into()),
    };
    let mut sent = Vec::new();
    let answer = save_dns(&dir, &edit, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer, json!({ "ok": true }));
    assert_eq!(
        sent,
        [
            json!({ "cmd": "mesh_set_dns", "network": "a", "enabled": false, "suffix": "lab.internal" })
        ]
    );
    let config = saved_of(&dir, "a");
    assert_eq!(
        config["dns"],
        json!({ "enabled": false, "suffix": "lab.internal" })
    );
    assert_eq!(config["network"]["secret"], "s");
    // The saved value is what a start injects into the profile.
    let entries = outbounds(&load(&dir).unwrap());
    assert_eq!(entries["mesh-a"]["dns"]["enabled"], json!(false));
    // With no engine only the file changes; a blank suffix keeps the saved one.
    let on = DnsEdit {
        network: "a".into(),
        enabled: true,
        suffix: Some(String::new()),
    };
    save_dns(&dir, &on, |_| None).unwrap();
    assert_eq!(
        saved_of(&dir, "a")["dns"],
        json!({ "enabled": true, "suffix": "lab.internal" })
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refusal_or_an_unknown_network_saves_nothing() {
    let dir = test_dir("dns-refused");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let before = saved_of(&dir, "a");
    let refusal =
        json!({ "ok": false, "error": { "code": "invalid_argument", "detail": "suffix" } });
    let edit = DnsEdit {
        network: "a".into(),
        enabled: false,
        suffix: Some("com".into()),
    };
    let answer = save_dns(&dir, &edit, |_| Some(refusal.clone())).unwrap();
    assert_eq!(answer, refusal);
    assert!(saved_of(&dir, "a") == before);
    let missing = DnsEdit {
        network: "zz".into(),
        enabled: true,
        suffix: None,
    };
    assert!(save_dns(&dir, &missing, |_| None).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_network_not_saved_here_goes_to_the_engine_unchanged() {
    let dir = test_dir("dns-unsaved");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let before = saved_of(&dir, "a");
    let edit = DnsEdit {
        network: "panel-net".into(),
        enabled: false,
        suffix: Some("lab.internal".into()),
    };
    let mut sent = Vec::new();
    let answer = save_dns(&dir, &edit, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer, json!({ "ok": true }));
    assert_eq!(
        sent,
        [
            json!({ "cmd": "mesh_set_dns", "network": "panel-net", "enabled": false, "suffix": "lab.internal" })
        ]
    );
    // The engine's refusal stands, and the saved networks are not touched either way.
    let refusal =
        json!({ "ok": false, "error": { "code": "invalid_argument", "detail": "suffix" } });
    assert_eq!(
        save_dns(&dir, &edit, |_| Some(refusal.clone())).unwrap(),
        refusal
    );
    assert!(saved_of(&dir, "a") == before);
    assert_eq!(load(&dir).unwrap().len(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_suffix_the_kernel_refuses_is_refused_with_no_engine_and_saves_nothing() {
    let dir = test_dir("dns-suffix");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let before = saved_of(&dir, "a");
    for bad in [
        "com",
        "internal",
        "home.arpa",
        "lab.local",
        "lab.example",
        "-lab.internal",
        "lab..internal",
        "lab_x.internal",
        "实验.internal",
    ] {
        let edit = DnsEdit {
            network: "a".into(),
            enabled: true,
            suffix: Some(bad.into()),
        };
        let answer = save_dns(&dir, &edit, |_| panic!("no request for {bad}")).unwrap();
        assert_eq!(answer["error"]["code"], "invalid_argument", "{bad}");
        assert!(saved_of(&dir, "a") == before, "{bad}");
    }
    // The kernel's own spelling rules: a final dot and capitals are taken; the saved text is what was sent.
    for good in ["lab.internal", "Lab.Internal.", "a.b.internal"] {
        let edit = DnsEdit {
            network: "a".into(),
            enabled: true,
            suffix: Some(good.into()),
        };
        assert_eq!(
            save_dns(&dir, &edit, |_| None).unwrap()["ok"],
            true,
            "{good}"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn a_choice_the_file_cannot_hold_is_sent_back_to_the_engine() {
    let dir = test_dir("dns-rollback");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let edit = DnsEdit {
        network: "a".into(),
        enabled: false,
        suffix: None,
    };
    let mut sent = Vec::new();
    let answer = save_dns(&dir, &edit, |request| {
        // The engine takes the value; then the file is gone and a folder is in its place.
        if sent.is_empty() {
            fs::remove_file(path(&dir)).unwrap();
            fs::create_dir(path(&dir)).unwrap();
        }
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "dns_not_saved");
    // The old value goes back as the network's own override.
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["enabled"], json!(true));
    assert_eq!(sent[1]["network"], "a");
    fs::remove_dir(path(&dir)).unwrap();
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    // An engine that does not take the old value back leaves the two disagreeing.
    let mut count = 0;
    let answer = save_dns(&dir, &edit, |_| {
        count += 1;
        if count > 1 {
            return Some(json!({ "ok": false, "error": { "code": "other" } }));
        }
        fs::remove_file(path(&dir)).unwrap();
        fs::create_dir(path(&dir)).unwrap();
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "dns_not_restored");
    fs::remove_dir_all(&dir).unwrap();
}
