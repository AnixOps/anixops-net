use super::*;

use super::tests::{config, saved_one, test_dir};

#[test]
fn the_closed_release_gate_keeps_mesh_out() {
    // Every release build has the gate open (client 1.2.0); the closed behaviour is what the value-taking
    // helpers do with `false`, which is what a closed build would have passed.
    const { assert!(ENABLED && V04_ENABLED) };
    assert!(gate_for(true).is_ok());
    assert!(gate_for(false).unwrap_err().starts_with("mesh.disabled"));
    let dir = std::env::temp_dir().join(format!("mesh-gate-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    store(
        &dir,
        &[SavedNetwork {
            name: "a".into(),
            joined: true,
            config: config("a", "s"),
        }],
    )
    .unwrap();
    let envelope = json!({ "schema_version": 1, "outbound": { "type": "direct" } }).to_string();
    assert_eq!(joined_into(&dir, envelope.clone(), false), (envelope, None));
    // Saving and joining are refused for every caller, without asking an engine; leaving and removing stay
    // open (the gate as a value is what a closed build passes the public functions).
    let mut asked = false;
    assert!(save_network_gated(&dir, config("b", "s"), false, |_| {
        asked = true;
        None
    })
    .unwrap_err()
    .starts_with("mesh.disabled"));
    assert!(set_joined_gated(&dir, "a", true, false, |_| {
        asked = true;
        None
    })
    .unwrap_err()
    .starts_with("mesh.disabled"));
    assert!(!asked);
    // Nothing was saved by the refused calls.
    assert_eq!(load(&dir).unwrap().len(), 1);
    assert_eq!(
        set_joined_gated(&dir, "a", false, false, |_| None).unwrap(),
        json!({ "ok": true })
    );
    assert_eq!(
        remove_network(&dir, "a", |_| None).unwrap(),
        json!({ "ok": true })
    );
    // The same calls with the gate open reach the engine.
    let mut open_asked = false;
    save_network_gated(&dir, config("b", "s"), true, |_| {
        open_asked = true;
        None
    })
    .unwrap();
    assert!(open_asked);
    fs::remove_dir_all(&dir).unwrap();
}

/// Opening the release gate only exposes the capability. A fresh client, or a saved network that the user
/// has not joined, must not acquire a mesh identity or put a mesh outbound into an ordinary proxy profile.
#[cfg(not(target_os = "android"))]
#[test]
fn enabling_mesh_does_not_enroll_a_fresh_or_unjoined_client() {
    let dir = test_dir("no-auto-enrollment");
    let envelope = super::super::engine::direct_envelope();
    assert_eq!(
        with_joined(&dir, envelope.clone()),
        (envelope.clone(), None)
    );
    assert!(
        !path(&dir).exists(),
        "a fresh client must not save a network"
    );
    assert!(!dir.join(INSTANCE_FILE).exists());

    let mut networks = saved_one();
    networks[0].joined = false;
    store(&dir, &networks).unwrap();
    assert_eq!(with_joined(&dir, envelope.clone()), (envelope, None));
    assert_eq!(load(&dir).unwrap(), networks);
    assert!(!dir.join(INSTANCE_FILE).exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn joined_networks_join_the_envelope() {
    let dir = std::env::temp_dir().join(format!("mesh-envelope-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let envelope = json!({ "schema_version": 1, "outbound": { "type": "direct" } }).to_string();
    // None joined: the envelope stays.
    assert_eq!(
        with_joined(&dir, envelope.clone()),
        (envelope.clone(), None)
    );
    fs::write(path(&dir), b"{").unwrap();
    let (kept, why) = with_joined(&dir, envelope.clone());
    assert_eq!(kept, envelope);
    assert!(why.is_some(), "an unreadable file is logged");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_mesh_only_profile_has_only_the_mesh_and_direct() {
    let networks = [SavedNetwork {
        name: "office".to_string(),
        joined: true,
        config: config("office", "s"),
    }];
    let profile = only_profile(&outbounds(&networks)).unwrap();
    assert!(profile.get("outbound").is_none());
    assert!(
        profile.get("mode").is_none(),
        "the rule mode is the default"
    );
    assert_eq!(profile["profile_id"], ONLY_PROFILE_ID);
    let routing = &profile["routing"];
    assert_eq!(
        routing["outbounds"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["mesh-office"]
    );
    assert_eq!(routing["rules"], json!(["FINAL,DIRECT"]));
    assert!(only_profile(&Map::new()).is_none());
}

fn with_address(mut config: Value, address: &str) -> Value {
    config["node"]["address"] = json!(address);
    config
}

/// The kernel needs `node.address` of a network the device joins on its own: without one the engine refuses the
/// configuration, and the page said "joining" for ever. A panel's `address_allocations` do not stand in for it.
#[test]
fn a_refused_network_stays_failed_until_the_engine_runs_it() {
    let networks = [SavedNetwork {
        name: "a".to_string(),
        joined: true,
        config: with_address(config("a", "s"), "10.0.0.2/24"),
    }];
    let refusal = json!({ "ok": false, "error": { "code": "mesh.join_failed" } });
    assert_eq!(refusal_code(&refusal).as_deref(), Some("config_rejected"));
    assert_eq!(
        refusal_code(&json!({ "ok": false, "error": { "code": "secret_mismatch" } })).as_deref(),
        Some("secret_mismatch")
    );
    assert_eq!(refusal_code(&json!({ "ok": true })), None);
    assert_eq!(
        refusal_code(&json!({ "ok": false, "error": { "code": "unsupported" } })),
        None
    );
    let mut refused = Refused::new();
    refused.insert("a".into(), "config_rejected".into());
    // Absent, or shown joining: failed with the reason, on every read.
    for status in [
        json!({}),
        json!({ "network": null }),
        json!({ "network": { "id": "a", "state": "joining", "failure": null } }),
        json!({ "network": { "id": "a", "state": "not_joined" } }),
    ] {
        for _ in 0..2 {
            let mut status = status.clone();
            with_refusals(&mut status, &networks, &mut refused);
            assert_eq!(status["network"]["id"], "a");
            assert_eq!(status["network"]["state"], "failed");
            assert_eq!(status["network"]["failure"]["code"], "config_rejected");
        }
    }
    // The engine's own failure is kept; another network on the page is left alone.
    let mut own = json!({ "network": { "id": "a", "state": "joining", "failure": { "code": "secret_mismatch" } } });
    with_refusals(&mut own, &networks, &mut refused);
    assert_eq!(own["network"]["failure"]["code"], "secret_mismatch");
    let mut other = json!({ "network": { "id": "b", "state": "joining" } });
    with_refusals(&mut other, &networks, &mut refused);
    assert_eq!(other["network"]["state"], "joining");
    // A missing address is the more specific reason.
    let mut no_address = json!({});
    with_refusals(
        &mut no_address,
        &[SavedNetwork {
            config: config("a", "s"),
            ..networks[0].clone()
        }],
        &mut refused,
    );
    assert_eq!(no_address["network"]["failure"]["code"], "address_missing");
    // The engine running it ends the refusal for good.
    let mut running = json!({ "network": { "id": "a", "state": "joined" } });
    with_refusals(&mut running, &networks, &mut refused);
    assert_eq!(running["network"]["state"], "joined");
    assert!(refused.is_empty());
    let mut later = json!({ "network": { "id": "a", "state": "joining" } });
    with_refusals(&mut later, &networks, &mut refused);
    assert_eq!(later["network"]["state"], "joining");
}

#[test]
fn a_joined_network_without_an_address_is_failed_with_its_reason() {
    let saved = |config: Value, joined: bool| {
        [SavedNetwork {
            name: "a".to_string(),
            joined,
            config,
        }]
    };
    let status = offline_status(&saved(config("a", "s"), true));
    assert_eq!(status["network"]["state"], "failed");
    assert_eq!(status["network"]["failure"]["code"], "address_missing");
    // A blank address is none.
    let blank = offline_status(&saved(with_address(config("a", "s"), "  "), true));
    assert_eq!(blank["network"]["failure"]["code"], "address_missing");
    // An address is not missing; allocations alone are; a network that is not joined has not failed.
    let fixed = offline_status(&saved(with_address(config("a", "s"), "10.0.0.2/24"), true));
    assert_eq!(fixed["network"]["state"], "joining");
    assert!(fixed["network"].get("failure").is_none());
    let mut allocated = config("a", "s");
    allocated["network"]["address_allocations"] =
        json!([{ "instance_id": "x", "address": "10.0.0.9/24" }]);
    assert!(address_missing(&allocated));
    let left = offline_status(&saved(config("a", "s"), false));
    assert_eq!(left["network"]["state"], "not_joined");
}

#[test]
fn the_offline_status_names_the_joined_network() {
    assert_eq!(offline_status(&[]), json!({}));
    let networks = [
        SavedNetwork {
            name: "a".to_string(),
            joined: false,
            config: config("a", "s"),
        },
        SavedNetwork {
            name: "b".to_string(),
            joined: true,
            config: with_address(config("b", "s"), "10.144.144.5/24"),
        },
    ];
    let status = offline_status(&networks);
    assert_eq!(status["network"]["id"], "b");
    assert_eq!(status["network"]["state"], "joining");
    assert_eq!(status["network"]["security"], "forward_secrecy");
    assert_eq!(status["network"]["engineRunning"], false);
    assert!(status.get("members").is_none());
    assert_eq!(
        offline_status(&networks[..1])["network"]["state"],
        "not_joined"
    );
}

#[test]
fn reads_the_tunnel_section_and_routes_only_the_mesh() {
    let status = json!({
        "statusVersion": 1,
        "tunnel": {
            "routes": ["10.144.144.0/24", "192.168.20.0/24"],
            "routesVersion": 3,
            "dns": { "servers": ["198.18.0.2"], "matchDomains": ["office.internal"] },
        },
    });
    let tunnel = Tunnel::from_status(&status).unwrap();
    assert_eq!(tunnel.routes_version, 3);
    assert_eq!(tunnel.match_domains, ["office.internal"]);
    let (routes, dns) = Tunnel::routes_and_dns(Some(&tunnel));
    assert_eq!(
        routes,
        ["10.144.144.0/24", "192.168.20.0/24", "198.18.0.2/32"]
    );
    assert_eq!(dns, ["198.18.0.2"]);
    assert!(!routes.iter().any(|route| route == "0.0.0.0/0"));

    // Without suffixes the device keeps its own DNS.
    let bare = Tunnel {
        match_domains: Vec::new(),
        ..tunnel
    };
    assert_eq!(
        Tunnel::routes_and_dns(Some(&bare)),
        (bare.routes.clone(), Vec::new())
    );

    let no_dns =
        Tunnel::from_status(&json!({"tunnel": {"routes": [], "routesVersion": 1, "dns": null}}));
    assert_eq!(no_dns.unwrap().dns_servers, Vec::<String>::new());
    assert!(Tunnel::from_status(&json!({"ok": false, "error": {"code": "unsupported"}})).is_none());
    // Before the engine answers, nothing is routed.
    assert_eq!(Tunnel::routes_and_dns(None), (Vec::new(), Vec::new()));
}

/// `tunnel.addresses` (mesh-status.md): the addresses the engine chose, read through the shared rule
/// (`view.interface_addresses`): a private range, a readable length, sorted, once each; none in an answer without them.
#[test]
fn the_tunnel_reads_the_addresses_the_engine_chose() {
    let read = |addresses: Value| {
        Tunnel::from_status(&json!({"tunnel": {
            "routes": [], "routesVersion": 4, "addresses": addresses
        }}))
        .unwrap()
        .addresses
    };
    assert_eq!(
        read(json!([
            "fd00:4e43:1::7/64",
            "10.144.0.9/24",
            "10.144.0.9/24"
        ])),
        ["10.144.0.9/24", "fd00:4e43:1::7/64"]
    );
    // Dropped: a public address, loopback, the placeholder, a length too wide or unreadable, a non-text entry.
    assert!(read(json!([
        "203.0.113.5/24",
        "127.0.0.1/8",
        "0.0.0.0/24",
        "10.0.0.1/4",
        "10.0.0.1/40",
        "nonsense",
        7
    ]))
    .is_empty());
    // An engine that never chooses one says nothing, or something that is not a list.
    assert!(read(Value::Null).is_empty());
    assert!(read(json!("10.144.0.9/24")).is_empty());
    let none = Tunnel::from_status(&json!({"tunnel": {"routes": [], "routesVersion": 1}})).unwrap();
    assert!(none.addresses.is_empty());
    // An address change alone is a change of the tunnel (the route watch compares whole sections).
    let before = Tunnel::from_status(
        &json!({"tunnel": {"routes": ["10.144.0.0/24"], "routesVersion": 2, "addresses": ["10.144.0.9/24"]}}),
    );
    let after = Tunnel::from_status(
        &json!({"tunnel": {"routes": ["10.144.0.0/24"], "routesVersion": 2, "addresses": ["10.144.0.10/24"]}}),
    );
    assert_ne!(before, after);
}

#[test]
fn the_tunnel_never_carries_a_route_wider_than_a_mesh() {
    let wide = [
        "0.0.0.0/0",
        "0.0.0.0/1",
        "128.0.0.0/1",
        "0.0.0.0/7",
        "::/0",
        "::/1",
        "8000::/1",
        "2000::/3",
        "fc00::/6",
    ];
    let narrow = [
        "10.0.0.0/8",
        "fc00::/7",
        "10.144.144.0/24",
        "198.18.0.2",
        "fd00::1",
    ];
    let routes: Vec<&str> = wide.iter().chain(narrow.iter()).copied().collect();
    let tunnel =
        Tunnel::from_status(&json!({ "tunnel": { "routes": routes, "routesVersion": 1 } }))
            .unwrap();
    assert_eq!(tunnel.routes, narrow);
    assert_eq!(tunnel.refused, wide);
    let (carried, _) = Tunnel::routes_and_dns(Some(&tunnel));
    assert!(!carried.iter().any(|route| too_wide(route)), "{carried:?}");
    assert!(!too_wide("not a route"));
    assert!(!too_wide("10.0.0.0/x"));
}

#[test]
fn strip_v04_leaves_the_kernel_0_3_fields() {
    let mut status = json!({
        "network": { "state": "joined" },
        "regions": [{ "code": "eu" }],
        "links": [],
        "regionRequests": [],
        "externalBridge": {},
        "refusedAdvertisements": 1,
        "self": {
            "id": "a", "region": "eu", "regionBasis": {}, "regionState": "auto", "regionRequest": null,
            "regionSuggestion": null, "backbone": null, "hostMode": true, "address": "10.0.0.1/24"
        },
        "members": [{ "id": "b", "region": "eu", "vms": [], "externalBridge": true, "bridgesExternal": true, "role": "host" }],
        "subnets": [{ "cidr": "10.1.0.0/24", "region": "eu", "kind": "lan", "hostGroup": null, "bridge": "b", "name": "x", "state": "ok" }],
    });
    strip_v04(&mut status);
    assert_eq!(
        status,
        json!({
            "network": { "state": "joined" },
            "refusedAdvertisements": 1,
            "self": { "id": "a", "address": "10.0.0.1/24" },
            "members": [{ "id": "b", "role": "host" }],
            "subnets": [{ "cidr": "10.1.0.0/24", "state": "ok" }],
        })
    );
    // A snapshot that is not an object is left alone.
    let mut other = json!(null);
    strip_v04(&mut other);
    assert_eq!(other, json!(null));
}

#[test]
fn the_0_4_gate_is_inside_the_mesh_gate() {
    let mut status = json!({ "regions": [], "members": [{ "id": "b", "vms": [] }] });
    gate_status(&mut status);
    assert_eq!(status.get("regions").is_some(), V04_ENABLED);
    // Closed, the page reads as it did on kernel 0.3 (the value-taking `strip_v04` is what `gate_status` calls).
    let mut closed = json!({ "regions": [], "members": [{ "id": "b", "vms": [] }] });
    strip_v04(&mut closed);
    assert!(closed.get("regions").is_none());
    assert!(closed["members"][0].get("vms").is_none());
}

#[test]
fn a_closed_gate_refuses_a_profile_with_a_mesh_outbound() {
    let object = json!({ "routing": { "outbounds": {
        "node": { "type": "ss" }, "mesh-x": { "type": "mesh" } }, "rules": ["FINAL,mesh-x"] } });
    let array = json!({ "routing": { "outbounds": [{ "type": "ss" }, { "type": "mesh" }] } });
    let top = json!({ "outbound": { "type": "mesh" } });
    let top_via = json!({ "outbound": { "type": "ss", "via": { "type": "mesh" } } });
    let entry_via = json!({ "routing": { "outbounds": {
        "a": { "type": "ss", "via": { "type": "ss", "via": { "type": "mesh" } } } } } });
    let array_via =
        json!({ "routing": { "outbounds": [{ "type": "ss", "via": { "type": "mesh" } }] } });
    for config in [&object, &array, &top, &top_via, &entry_via, &array_via] {
        let error = refuse_outbounds(false, config).unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
        assert!(error.starts_with("error.mesh_gated: "), "{error}");
        assert_eq!(refuse_outbounds(true, config), Ok(()));
    }
}

#[test]
fn a_closed_gate_lets_other_profiles_through() {
    let plain = json!({ "routing": { "outbounds": { "node": { "type": "ss" }, "Mesh": { "type": "Mesh" } } } });
    let plain_via = json!({ "outbound": { "type": "ss", "via": { "type": "ss", "via": "mesh" } } });
    for config in [
        &plain,
        &plain_via,
        &json!({ "outbound": { "type": "ss" } }),
        &json!({}),
        &json!({ "routing": { "outbounds": 1 } }),
    ] {
        assert_eq!(refuse_outbounds(false, config), Ok(()));
    }
    assert_eq!(refuse_gated_envelope("not json"), Ok(()));
}

/// Both starts refuse a mesh profile before anything runs, so that removing the call fails here (with the gate
/// value `false`, as a closed build passes it).
#[test]
fn engine_and_mesh_only_starts_are_gated() {
    let envelope = r#"{"outbound":{"type":"mesh"}}"#;
    #[cfg(not(target_os = "android"))]
    {
        let error = super::super::engine::Engine::default()
            .start_gated(envelope, "node", 0, false)
            .unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
    }
    // `MeshOnly::start` takes its envelope from `prepared_start`, which refuses the same way.
    let error = prepared_start(envelope, false).unwrap_err();
    assert!(is_gated_refusal(&error), "{error}");
}

/// A refused start stops the engine that ran before it (no stale engine behind the error). Moving the check back
/// before `stop_runtime` fails here. (`MeshOnly` needs a TUN descriptor to run at all, so only `Engine` can be
/// started in a test.)
#[cfg(not(target_os = "android"))]
#[test]
fn a_refused_start_stops_the_engine_that_ran() {
    let mut engine = super::super::engine::Engine::default();
    engine
        .start(&super::super::engine::direct_envelope(), "direct", 0)
        .unwrap();
    assert!(engine.is_running());
    let error = engine
        .start_gated(r#"{"outbound":{"type":"mesh"}}"#, "node", 0, false)
        .unwrap_err();
    assert!(is_gated_refusal(&error), "{error}");
    assert!(!engine.is_running());
    assert_eq!(engine.node_id(), None);
}

#[test]
fn a_via_chain_deeper_than_the_cap_counts_as_mesh() {
    fn chain(depth: usize, last: Value) -> Value {
        let mut entry = last;
        for _ in 0..depth {
            entry = json!({ "type": "ss", "via": entry });
        }
        json!({ "outbound": entry })
    }
    // Within the cap the answer follows the chain's end.
    assert!(!has_mesh_outbound(&chain(10, json!({ "type": "ss" }))));
    assert!(has_mesh_outbound(&chain(10, json!({ "type": "mesh" }))));
    // Past it the chain is refused whatever it ends in.
    let deep = chain(MAX_VIA_DEPTH + 2, json!({ "type": "ss" }));
    assert!(has_mesh_outbound(&deep));
    assert!(is_gated_refusal(
        &refuse_outbounds(false, &deep).unwrap_err()
    ));
    // The deep value is dropped with the stack as it is; nothing else walks it.
    assert_eq!(refuse_outbounds(true, &deep), Ok(()));
}

/// The final envelope carries the release gate in `allow_mesh`, and never more than the gate.
#[test]
fn the_final_envelope_carries_the_gate_in_allow_mesh() {
    let envelope = r#"{"schema_version":1,"profile_id":"p","outbound":{"type":"direct"}}"#;
    let closed: Value = serde_json::from_str(&allow_mesh_text(envelope, false).unwrap()).unwrap();
    assert_eq!(closed["allow_mesh"], json!(false));
    let open: Value = serde_json::from_str(&allow_mesh_text(envelope, true).unwrap()).unwrap();
    assert_eq!(open["allow_mesh"], json!(true));
    // A profile that opens the engine's gate itself is overwritten by a closed one.
    let forced = r#"{"allow_mesh":true,"outbound":{"type":"direct"}}"#;
    let closed: Value = serde_json::from_str(&allow_mesh_text(forced, false).unwrap()).unwrap();
    assert_eq!(closed["allow_mesh"], json!(false));
    let mut value = json!({ "allow_mesh": true });
    set_allow_mesh(&mut value, false);
    assert_eq!(value, json!({ "allow_mesh": false }));
    // The build's own gate.
    let mut value = json!({ "allow_mesh": !ENABLED });
    with_allow_mesh(&mut value);
    assert_eq!(value["allow_mesh"], json!(ENABLED));
    let text: Value = serde_json::from_str(&with_allow_mesh_text(envelope).unwrap()).unwrap();
    assert_eq!(text["allow_mesh"], json!(ENABLED));
    // Text that cannot be read is refused while the gate is closed if it names mesh, else left to the engine.
    let error = allow_mesh_text(r#"{"outbound":{"type":"mesh""#, false).unwrap_err();
    assert!(!is_gated_refusal(&error), "{error}");
    assert_eq!(error, UNREADABLE_PROFILE);
    assert_eq!(
        allow_mesh_text("not json", false),
        Ok("not json".to_string())
    );
    assert_eq!(
        allow_mesh_text(r#"{"outbound":{"type":"mesh""#, true),
        Ok(r#"{"outbound":{"type":"mesh""#.to_string())
    );
}

/// The kernel's own refusal is the client's gated one, in one wording.
#[test]
fn the_kernels_refusal_reads_as_the_gated_one() {
    let kernel = format!(
        "config_rejected: {}",
        engine_embedded::config::MESH_NOT_ALLOWED
    );
    assert!(is_gated_refusal(&map_kernel_refusal(kernel)));
    assert_eq!(map_kernel_refusal("bad port".to_string()), "bad port");
}

/// With the gate closed the engine itself refuses a mesh outbound, so a client that forgot its own check still
/// starts nothing: the envelope the client sends parses with the kernel's `MESH_NOT_ALLOWED` refusal.
#[test]
fn a_closed_gate_leaves_the_engine_to_refuse_mesh_too() {
    let envelope = r#"{"schema_version":1,"profile_id":"p","outbound":{"type":"mesh"}}"#;
    let sent = allow_mesh_text(envelope, false).unwrap();
    let Err(error) = engine_embedded::config::RuntimeConfig::from_json(sent.as_bytes()) else {
        panic!("the engine accepted a mesh outbound with allow_mesh false");
    };
    assert_eq!(error.message, engine_embedded::config::MESH_NOT_ALLOWED);
}

/// The probe the 组网 entry depends on: the engine builds a mesh-only profile with its gate open, and not with it
/// closed. Deleting the write in `runs_mesh` fails here.
#[test]
fn the_capability_probe_needs_the_engine_gate_open() {
    assert!(runs_mesh(true));
    assert!(!runs_mesh(false));
    assert_eq!(supported(), ENABLED);
}

/// With the gate open the joined networks reach the engine with `allow_mesh` true and the engine accepts the
/// result; closed, the envelope stays as it is.
#[cfg(not(target_os = "android"))]
#[test]
fn joined_networks_reach_the_engine_with_the_gate_open() {
    let dir = test_dir("joined-gate");
    store(&dir, &saved_one()).unwrap();
    let envelope = super::super::engine::direct_envelope();
    let (kept, why) = joined_into(&dir, envelope.clone(), false);
    assert_eq!((kept.as_str(), why), (envelope.as_str(), None));
    let (meshed, why) = joined_into(&dir, envelope.clone(), true);
    assert_eq!(why, None, "{meshed}");
    let sent: Value = serde_json::from_str(&meshed).unwrap();
    assert_eq!(sent["allow_mesh"], json!(true));
    assert!(has_mesh_outbound(&sent));
    assert!(engine_embedded::config::RuntimeConfig::from_json(meshed.as_bytes()).is_ok());
    let _ = fs::remove_dir_all(&dir);
}

/// `Engine::start` and `MeshOnly::start` take their envelope from [`prepared_start`]: with the gate open a mesh
/// profile gets `allow_mesh` true and the engine builds it; closed, it is refused as gated.
#[test]
fn the_start_envelope_carries_true_with_the_gate_open() {
    let profile = only_profile(&outbounds(&saved_one())).expect("a mesh-only profile");
    let text = profile.to_string();
    let sent: Value = serde_json::from_str(&prepared_start(&text, true).unwrap()).unwrap();
    assert_eq!(sent["allow_mesh"], json!(true));
    assert!(engine_embedded::config::RuntimeConfig::from_json(sent.to_string().as_bytes()).is_ok());
    let error = prepared_start(&text, false).unwrap_err();
    assert!(is_gated_refusal(&error), "{error}");
}

/// `mesh_state_dir` reaches the engine only when the engine lists `mesh_auto_address` (the pinned engine refuses any
/// key it does not know), only as an absolute readable path, and never from the profile.
#[test]
fn the_state_directory_is_written_only_for_an_engine_that_lists_the_feature() {
    // An absolute path on the platform the test runs on (Windows needs a drive).
    const ROOT: &str = if cfg!(windows) { "C:\\" } else { "/" };
    const SEP: char = std::path::MAIN_SEPARATOR;
    let state = format!("{ROOT}data{SEP}app{SEP}mesh-state");
    let dir = std::path::Path::new(&state);
    let text = only_profile(&outbounds(&saved_one()))
        .expect("a mesh-only profile")
        .to_string();
    let sent = |dir: Option<&std::path::Path>, listed: bool| -> Value {
        serde_json::from_str(&prepared_start_with(&text, true, dir, listed).unwrap()).unwrap()
    };
    assert_eq!(sent(Some(dir), true)["mesh_state_dir"], json!(state));
    // The capability absent: no key, so an engine that refuses unknown keys still starts.
    assert!(sent(Some(dir), false).get("mesh_state_dir").is_none());
    assert!(sent(None, true).get("mesh_state_dir").is_none());
    // Not an absolute path, too long, or with a NUL: no key.
    for bad in [
        std::path::PathBuf::from("mesh-state"),
        std::path::PathBuf::from("./mesh-state"),
        std::path::PathBuf::from(format!("{ROOT}{}", "a".repeat(4097 - ROOT.len()))),
        std::path::PathBuf::from(format!("{ROOT}data{SEP}mesh\0state")),
    ] {
        assert!(
            sent(Some(&bad), true).get("mesh_state_dir").is_none(),
            "{bad:?}"
        );
    }
    // The longest path allowed is written.
    let longest = format!("{ROOT}{}", "a".repeat(4096 - ROOT.len()));
    let longest = std::path::PathBuf::from(longest);
    assert!(sent(Some(&longest), true).get("mesh_state_dir").is_some());
    // A profile cannot name a directory of its own, whatever the capability says.
    let mut forced: Value = serde_json::from_str(&text).unwrap();
    forced["mesh_state_dir"] = json!("/tmp/elsewhere");
    let forced = forced.to_string();
    for (given, listed) in [(None, true), (Some(dir), false)] {
        let out: Value =
            serde_json::from_str(&prepared_start_with(&forced, true, given, listed).unwrap())
                .unwrap();
        assert!(out.get("mesh_state_dir").is_none());
    }
    // Text that is not JSON is left to the engine.
    assert_eq!(
        prepared_start_with("not json", true, Some(dir), true).unwrap(),
        "not json"
    );
    // The gate is still applied first.
    assert!(is_gated_refusal(
        &prepared_start_with(&text, false, Some(dir), true).unwrap_err()
    ));
}

/// What the build's engine lists decides what a real start gets, and the engine takes the result.
#[test]
fn the_start_envelope_follows_the_engines_capability() {
    let text = only_profile(&outbounds(&saved_one()))
        .expect("a mesh-only profile")
        .to_string();
    const ROOT: &str = if cfg!(windows) { "C:\\" } else { "/" };
    const SEP: char = std::path::MAIN_SEPARATOR;
    let state = format!("{ROOT}data{SEP}app{SEP}mesh-state");
    let dir = std::path::Path::new(&state);
    let sent: Value = serde_json::from_str(&start_envelope(&text, Some(dir)).unwrap()).unwrap();
    assert_eq!(
        sent.get("mesh_state_dir").is_some(),
        engine_lists_auto_address()
    );
    assert!(engine_embedded::config::RuntimeConfig::from_json(sent.to_string().as_bytes()).is_ok());
    let plain: Value = serde_json::from_str(&start_envelope(&text, None).unwrap()).unwrap();
    assert!(plain.get("mesh_state_dir").is_none());
}

/// The same through `Engine::start`'s own seam (the local proxy): open, the kernel is never asked to refuse mesh;
/// closed, it is refused before anything runs.
#[cfg(not(target_os = "android"))]
#[test]
fn engine_start_hands_the_open_gate_to_the_engine() {
    let text = only_profile(&outbounds(&saved_one()))
        .expect("a mesh-only profile")
        .to_string();
    let mut engine = super::super::engine::Engine::default();
    let error = engine.start_gated(&text, "mesh", 0, false).unwrap_err();
    assert!(is_gated_refusal(&error), "{error}");
    // Open, the kernel gets `allow_mesh: true`: whatever it then says about the test network (the local proxy
    // does not run one), it is never its mesh refusal.
    match engine.start_gated(&text, "mesh", 0, true) {
        Ok(_) => engine.stop(),
        Err(error) => assert!(
            !is_gated_refusal(&error) && !error.contains(engine_embedded::config::MESH_NOT_ALLOWED),
            "{error}"
        ),
    }
}

/// A profile's own `mesh_state_dir` never reaches the engine on any start path: `prepared_start` (the proxy and VPN
/// start, the mesh-only start) and `allow_mesh_text` (the exit probe) both drop it; only `start_envelope` writes the
/// client's own directory.
#[test]
fn a_profile_cannot_name_its_own_state_directory() {
    let profile = json!({
        "schema_version": 1,
        "profile_id": "direct",
        "outbound": { "type": "direct" },
        "mesh_state_dir": "/profile/chosen",
    })
    .to_string();
    for text in [
        prepared_start(&profile, true).unwrap(),
        allow_mesh_text(&profile, true).unwrap(),
        with_allow_mesh_text(&profile).unwrap(),
        start_envelope(&profile, None).unwrap(),
    ] {
        let sent: Value = serde_json::from_str(&text).unwrap();
        assert!(sent.get("mesh_state_dir").is_none(), "{text}");
    }
    // The client's own directory replaces it, never the profile's.
    let own = if cfg!(windows) { "C:\\own" } else { "/own" };
    let own_dir = std::path::Path::new(own);
    let text = start_envelope(&profile, Some(own_dir)).unwrap();
    let sent: Value = serde_json::from_str(&text).unwrap();
    if engine_lists_auto_address() {
        assert_eq!(sent["mesh_state_dir"], json!(own));
    } else {
        assert!(sent.get("mesh_state_dir").is_none());
    }
}

/// The engine seams themselves: a profile whose `mesh_state_dir` is not even text starts through `start_gated` and
/// `through_proxy_gated` (an engine that took the key as given would refuse it).
#[cfg(not(target_os = "android"))]
#[test]
fn the_start_and_the_probe_strip_a_profiles_state_directory() {
    let profile = json!({
        "schema_version": 1,
        "profile_id": "direct",
        "outbound": { "type": "direct" },
        "mesh_state_dir": 5,
    })
    .to_string();
    let mut engine = super::super::engine::Engine::default();
    engine.start_gated(&profile, "direct", 0, true).unwrap();
    engine.stop();
    super::super::engine::through_proxy_gated(&profile, true, |port| port).unwrap();
}

/// The exit probe's own engine: the running envelope (mesh outbounds inside, no `allow_mesh`) is never refused as
/// mesh with the gate open, and refused by the engine itself, as the gated refusal, with it closed.
#[cfg(not(target_os = "android"))]
#[test]
fn the_exit_probe_hands_the_open_gate_to_its_engine() {
    let text = only_profile(&outbounds(&saved_one()))
        .expect("a mesh-only profile")
        .to_string();
    if let Err(error) = super::super::engine::through_proxy_gated(&text, true, |port| port) {
        assert!(
            !is_gated_refusal(&error) && !error.contains(engine_embedded::config::MESH_NOT_ALLOWED),
            "{error}"
        );
    }
    let error = super::super::engine::through_proxy_gated(&text, false, |port| port).unwrap_err();
    assert!(is_gated_refusal(&error), "{error}");
}

#[test]
fn a_blank_address_is_missing_unless_the_engine_gives_a_legacy_network_an_automatic_one() {
    let blank = |kind: &str| {
        let mut network = with_address(config("a", "s"), " ");
        network["network"]["kind"] = json!(kind);
        network
    };
    // The answer is the engine's own capability list, the one every host reads (`mesh_features`), not a probe of
    // the engine's configuration check. The workspace builds the engine with `profile-auto-address`.
    assert_eq!(auto_address_accepted(), engine_lists_auto_address());
    assert!(auto_address_accepted());
    assert!(engine_embedded::MESH_CONFIG_FEATURES.contains(&"mesh_auto_address"));
    // A `legacy` network may leave its address blank (the engine chooses one); nothing else may.
    assert!(!address_missing(&blank("legacy")));
    // A forward-secrecy network never gets an automatic address.
    assert!(address_missing(&blank("managed")));
    assert!(address_missing(&blank("")));
    assert!(!address_missing(&with_address(
        blank("legacy"),
        "10.0.0.2/24"
    )));
}

#[test]
fn the_state_directory_goes_to_an_engine_that_lists_either_capability() {
    assert!(engine_takes_state_dir(&["mesh_auto_address"]));
    assert!(engine_takes_state_dir(&["mesh_native_protocol_v1"]));
    assert!(!engine_takes_state_dir(&["mesh_native_keys"]));
}
