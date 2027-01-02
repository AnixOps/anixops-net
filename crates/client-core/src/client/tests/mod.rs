mod ai_and_files;
mod path_probe;
mod phone;

#[test]
fn the_mesh_gate_refusal_is_not_retried() {
    let gated = crate::refusal::coded(crate::backend::mesh::GATED_CODE, "gated");
    assert_eq!(super::on_demand_retry_wait(&gated, 1), None);
    assert!(super::on_demand_retry_wait("the VPN is not on", 1).is_some());
}

use super::*;

#[test]
fn the_mesh_alone_routes_only_the_mesh() {
    let tunnel = mesh::Tunnel {
        routes: vec!["10.144.144.0/24".to_string()],
        routes_version: 1,
        dns_servers: vec!["198.18.0.2".to_string()],
        match_domains: vec!["office.internal".to_string()],
        refused: Vec::new(),
        addresses: Vec::new(),
    };
    let interface = TunnelInterface::mesh(Some(&tunnel));
    let proxy = TunnelInterface::proxy();
    assert_eq!(interface.addresses, proxy.addresses);
    assert_eq!(interface.mtu, proxy.mtu);
    assert_eq!(interface.routes, ["10.144.144.0/24", "198.18.0.2/32"]);
    assert_eq!(interface.dns_servers, ["198.18.0.2"]);
    // Before the engine answers, nothing is routed and the device keeps its DNS.
    let empty = TunnelInterface::mesh(None);
    assert!(empty.routes.is_empty() && empty.dns_servers.is_empty());
}

#[test]
fn the_addresses_the_engine_chose_join_the_interface() {
    let chosen = |addresses: &[&str]| mesh::Tunnel {
        routes: vec!["10.144.144.0/24".to_string()],
        routes_version: 2,
        addresses: addresses.iter().map(|text| text.to_string()).collect(),
        ..mesh::Tunnel::default()
    };
    let proxy = TunnelInterface::proxy();
    let with = TunnelInterface::mesh(Some(&chosen(&["10.144.144.9/24", "fd00:4e43:1::7/64"])));
    assert_eq!(
        with.addresses,
        [
            proxy.addresses[0].as_str(),
            proxy.addresses[1].as_str(),
            "10.144.144.9/24",
            "fd00:4e43:1::7/64"
        ]
    );
    // Routes and DNS are not touched by them.
    assert_eq!(with.routes, ["10.144.144.0/24"]);
    // An address that changes, or goes, changes the interface (the route watch opens the tunnel again on that alone).
    let moved = TunnelInterface::mesh(Some(&chosen(&["10.144.144.12/24"])));
    assert_ne!(with, moved);
    assert_ne!(moved, TunnelInterface::mesh(Some(&chosen(&[]))));
    assert_eq!(
        TunnelInterface::mesh(Some(&chosen(&[]))).addresses,
        proxy.addresses
    );
    // Nothing is added twice: an address the proxy's own interface already has is left as it is.
    let same = TunnelInterface::mesh(Some(&chosen(&["198.18.0.1/24"])));
    assert_eq!(same.addresses, proxy.addresses);
    // Before the engine answers there are none.
    assert_eq!(TunnelInterface::mesh(None).addresses, proxy.addresses);
}

/// The shared cases of `view.interface_addresses` (the same file the shared layer and the Android JVM tests replay).
fn interface_address_cases() -> Vec<Value> {
    serde_json::from_str(include_str!(
        "../../../../client-view/fixtures/interface_addresses.json"
    ))
    .unwrap()
}

#[test]
fn the_vpn_carries_what_the_shared_cases_want() {
    let proxy = TunnelInterface::proxy();
    let mut checked = 0;
    for case in interface_address_cases() {
        let args = &case["args"];
        let status = &args["status"];
        let answer = &case["answer"];
        let tunnel = mesh::Tunnel::from_status(status);
        if answer["ready"] != true {
            // No `tunnel` section: nothing is read, so nothing is applied or taken away.
            assert!(tunnel.is_none(), "{case}");
            assert_eq!(impl_mesh::interface_to_apply(tunnel.as_ref(), &proxy), None);
            continue;
        }
        let own = status["self"].as_object();
        let asked_as_given = matches!(args["mode"].as_str(), None | Some("as_given"));
        // The cases about fixed addresses and other modes are for the desktop appliers.
        let has_own = own.is_some_and(|own| !own.is_empty());
        if !asked_as_given || args.get("fixed").is_some() || has_own {
            continue;
        }
        let tunnel = tunnel.expect("a ready case has a tunnel section");
        let interface = TunnelInterface::mesh(Some(&tunnel));
        let wanted: Vec<String> = answer["wanted"]
            .as_array()
            .unwrap()
            .iter()
            .map(|text| text.as_str().unwrap().to_string())
            .collect();
        // The proxy's own addresses first, then what the engine chose, with the prefix it gave.
        assert_eq!(interface.addresses[..2], proxy.addresses[..], "{case}");
        let mut chosen = interface.addresses[2..].to_vec();
        let mut expected = wanted.clone();
        chosen.sort();
        expected.sort();
        assert_eq!(chosen, expected, "{case}");
        checked += 1;
    }
    assert!(checked >= 10, "the shared cases were read: {checked}");
}

#[test]
fn a_poll_without_a_tunnel_section_leaves_the_vpn_as_it_is() {
    let chosen = mesh::Tunnel {
        routes: vec!["10.144.144.0/24".to_string()],
        routes_version: 4,
        addresses: vec!["10.144.144.9/24".to_string()],
        ..mesh::Tunnel::default()
    };
    let applied = TunnelInterface::mesh(Some(&chosen));
    // A failed `mesh_status` (no section) is skipped: neither the routes nor the address are dropped.
    assert_eq!(impl_mesh::interface_to_apply(None, &applied), None);
    // The same section again is nothing to apply.
    assert_eq!(impl_mesh::interface_to_apply(Some(&chosen), &applied), None);
    // A new address is applied with the routes the engine still names.
    let moved = mesh::Tunnel {
        routes_version: 5,
        addresses: vec!["10.144.144.12/24".to_string()],
        ..chosen.clone()
    };
    let next = impl_mesh::interface_to_apply(Some(&moved), &applied).expect("a changed address");
    assert!(next.addresses.contains(&"10.144.144.12/24".to_string()));
    assert_eq!(next.routes, applied.routes);
    // An answer that holds the section but no address withdraws it (the engine let it go), unlike a failed poll.
    let withdrawn = mesh::Tunnel {
        addresses: Vec::new(),
        ..chosen
    };
    let next =
        impl_mesh::interface_to_apply(Some(&withdrawn), &applied).expect("a withdrawn address");
    assert_eq!(next.addresses, TunnelInterface::proxy().addresses);
}

#[test]
fn the_root_file_is_named_after_its_fingerprint() {
    assert_eq!(
        root_download_name("ab:cd:01:23:45:67:89:EF:00"),
        "AnixOps-Net-HTTPS-root-ABCD0123.crt"
    );
    // A new root never takes an old root's name.
    assert_ne!(
        root_download_name("AB:CD:01:23:45:67:89:EF"),
        root_download_name("AB:CD:01:24:45:67:89:EF")
    );
    assert_eq!(root_download_name(""), "AnixOps-Net-HTTPS-root.crt");
}

#[test]
fn saved_file_answers_read_as_operation_results() {
    let plain = json(SavedFileResult {
        message: "Saved".to_string(),
        ..SavedFileResult::default()
    })
    .unwrap();
    assert_eq!(plain, serde_json::json!({"message": "Saved"}));
    let located = json(SavedFileResult {
        message: "Saved".to_string(),
        location: Some("Download/a.log".to_string()),
        save_error: Some("denied".to_string()),
        ..SavedFileResult::default()
    })
    .unwrap();
    assert_eq!(
        located,
        serde_json::json!({"message": "Saved", "location": "Download/a.log", "saveError": "denied"})
    );
}

#[test]
fn trace_gives_the_exit_address_and_country() {
    let body = "fl=1\nip=203.0.113.7\nts=1\nloc=JP\n";
    assert_eq!(
        parse_trace(body),
        (Some("203.0.113.7".to_string()), Some("JP".to_string()))
    );
    assert_eq!(parse_trace("ip=\n"), (None, None));
}

#[test]
fn batch_delays_keep_the_interface_shape() {
    let answer = json(node_delays(vec![
        ("a".to_string(), Ok(Duration::from_millis(42))),
        ("b".to_string(), Err("timed out".to_string())),
    ]))
    .unwrap();
    assert_eq!(
        answer,
        serde_json::json!([
            {"nodeId": "a", "delayMs": 42, "error": null},
            {"nodeId": "b", "delayMs": null, "error": "timed out"},
        ])
    );
}

/// A client whose engine can run without a node or a device: direct connections on any free port.
fn direct_client(name: &str) -> (Arc<Client>, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "anixops-net-client-tun-{name}-{}-{}",
        std::process::id(),
        unix_seconds()
    ));
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    {
        let mut backend = client.backend();
        backend.set_direct_egress(true).unwrap();
        backend.listen_on_any_port();
    }
    (client, dir)
}

fn code_of(result: &Result<OperationResult, String>) -> String {
    match result {
        Ok(done) => done.code.unwrap_or_default().to_string(),
        Err(refusal) => refusal::split(refusal)
            .map(|(code, _)| code.to_string())
            .unwrap_or_default(),
    }
}

#[test]
fn tun_mode_switched_while_disconnected_is_kept_for_the_next_connection() {
    let (client, dir) = direct_client("off");
    let never = |_: &Client| -> Result<(), String> { Err("no device".to_string()) };
    let result = client.switch_tun_mode(true, &never);
    assert!(code_of(&result).starts_with("tun.on_next"), "{result:?}");
    assert!(client.backend().tun_mode());
    assert!(!client.backend().engine_running());
    let result = client.switch_tun_mode(false, &never);
    assert_eq!(code_of(&result), "tun.off_next");
    assert!(!client.backend().tun_mode());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_gateway_is_off_and_refused_while_disconnected() {
    let (client, dir) = direct_client("gateway");
    let status = client.invoke("gateway_status", Value::Null);
    if cfg!(any(target_os = "linux", windows)) {
        let status = status.unwrap();
        assert_eq!(status["on"], false);
        assert_eq!(status["available"], false);
        assert_eq!(status["reason"], "not_connected");
        assert_eq!(status["dns"], "198.18.0.2");
        let refused = client
            .invoke("set_gateway", serde_json::json!({ "enabled": true }))
            .unwrap_err();
        assert!(
            refused.starts_with("error.gateway_not_connected: "),
            "{refused}"
        );
        // Off is always allowed, and changes nothing.
        let off = client
            .invoke("set_gateway", serde_json::json!({ "enabled": false }))
            .unwrap();
        assert_eq!(off["on"], false);
    } else {
        assert!(status.is_err());
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn tun_mode_switched_while_connected_reconnects_in_one_step() {
    let (client, dir) = direct_client("live");
    client.backend().connect().unwrap();
    assert!(client.backend().engine_running());
    let opened = std::cell::Cell::new(0);
    let open = |_: &Client| -> Result<(), String> {
        opened.set(opened.get() + 1);
        Ok(())
    };
    let result = client.switch_tun_mode(true, &open);
    assert_eq!(code_of(&result), "tun.on", "{result:?}");
    assert!(client.backend().tun_mode());
    assert!(client.backend().engine_running());
    assert_eq!(opened.get(), 1);
    // The same value again changes nothing and does not reconnect.
    assert_eq!(code_of(&client.switch_tun_mode(true, &open)), "tun.on");
    assert_eq!(opened.get(), 1);
    let result = client.switch_tun_mode(false, &open);
    assert_eq!(code_of(&result), "tun.off", "{result:?}");
    assert!(!client.backend().tun_mode());
    assert!(client.backend().engine_running());
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}

fn auto_recover(on: bool) -> crate::backend::PreferencesInput {
    crate::backend::PreferencesInput {
        start_after_login: false,
        auto_connect: false,
        auto_subscription_refresh: None,
        auto_recover_core: Some(on),
        auto_select_fastest_node: None,
    }
}

#[test]
fn recovery_starts_the_engine_when_nothing_changed() {
    let (client, dir) = direct_client("recover-ok");
    client
        .backend()
        .save_preferences(&auto_recover(true))
        .unwrap();
    let since = client.backend().disconnect_count();
    assert_eq!(client.recover_once(since, &|_| Ok(())), Recovery::Done);
    assert!(client.backend().engine_running());
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_disconnect_in_the_retry_window_stops_the_recovery() {
    let (client, dir) = direct_client("recover-disconnect");
    client
        .backend()
        .save_preferences(&auto_recover(true))
        .unwrap();
    let since = client.backend().disconnect_count();
    // The first try fails; the user disconnects before the retry.
    assert_eq!(
        client.recover_once(since, &|_| Err("no device".to_string())),
        Recovery::Failed
    );
    let _ = client.backend().disconnect();
    let opened = std::cell::Cell::new(0);
    let open = |_: &Client| {
        opened.set(opened.get() + 1);
        Ok(())
    };
    assert_eq!(client.recover_once(since, &open), Recovery::Abandoned);
    assert_eq!(opened.get(), 0, "the tunnel must not be opened again");
    assert!(!client.backend().engine_running());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_disconnect_while_the_tunnel_opens_stops_the_recovery() {
    let (client, dir) = direct_client("recover-during-open");
    client
        .backend()
        .save_preferences(&auto_recover(true))
        .unwrap();
    let since = client.backend().disconnect_count();
    let open = |client: &Client| {
        let _ = client.backend().disconnect();
        Ok(())
    };
    assert_eq!(client.recover_once(since, &open), Recovery::Abandoned);
    assert!(!client.backend().engine_running());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn turning_the_setting_off_in_the_retry_window_stops_the_recovery() {
    let (client, dir) = direct_client("recover-off");
    client
        .backend()
        .save_preferences(&auto_recover(true))
        .unwrap();
    let since = client.backend().disconnect_count();
    assert_eq!(
        client.recover_once(since, &|_| Err("no device".to_string())),
        Recovery::Failed
    );
    client
        .backend()
        .save_preferences(&auto_recover(false))
        .unwrap();
    assert_eq!(client.recover_once(since, &|_| Ok(())), Recovery::Abandoned);
    assert!(!client.backend().engine_running());
    // Switched off while the tunnel opens: nothing is started either.
    client
        .backend()
        .save_preferences(&auto_recover(true))
        .unwrap();
    let open = |client: &Client| {
        client
            .backend()
            .save_preferences(&auto_recover(false))
            .unwrap();
        Ok(())
    };
    assert_eq!(client.recover_once(since, &open), Recovery::Abandoned);
    assert!(!client.backend().engine_running());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn recovery_is_off_for_a_config_without_the_key() {
    let preferences: crate::backend::state::Preferences =
        serde_json::from_str(r#"{"auto_connect":true}"#).unwrap();
    assert!(!preferences.auto_recover_core);
    assert!(preferences.auto_connect);
}

#[test]
fn snapshot_and_overview_wait_for_a_tun_switch_to_finish() {
    let (client, dir) = direct_client("settled");
    client.backend().connect().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let shared = Arc::clone(&client);
    let open = move |_: &Client| -> Result<(), String> {
        // Readers ask while the engine is stopped and the switch already saved: they must not answer yet.
        for command in ["runtime_snapshot", "overview"] {
            let (sender, client) = (sender.clone(), Arc::clone(&shared));
            std::thread::spawn(move || {
                let _ = sender.send((command, client.invoke(command, Value::Null)));
            });
        }
        Ok(())
    };
    // `open` ends inside the switch; the readers are let through when it has connected again.
    let result = client.switch_tun_mode(true, &open);
    assert_eq!(code_of(&result), "tun.on", "{result:?}");
    let mut answered = 0;
    while let Ok((command, answer)) = receiver.recv_timeout(Duration::from_secs(10)) {
        let answer = answer.unwrap();
        if command == "runtime_snapshot" {
            assert_eq!(answer["tunModeEnabled"], true, "{answer}");
        } else {
            assert_eq!(answer["state"], "connected", "{answer}");
        }
        answered += 1;
        if answered == 2 {
            break;
        }
    }
    assert_eq!(answered, 2);
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn tun_mode_that_cannot_open_goes_back_and_the_connection_runs_on() {
    let (client, dir) = direct_client("rollback");
    client.backend().connect().unwrap();
    // The device cannot be made whenever TUN mode is asked for.
    let open = |client: &Client| -> Result<(), String> {
        if client.backend().tun_mode() {
            Err("wintun.dll could not be loaded".to_string())
        } else {
            Ok(())
        }
    };
    let result = client.switch_tun_mode(true, &open);
    assert_eq!(code_of(&result), "error.tun_on_failed", "{result:?}");
    let message = result.unwrap_err();
    assert!(
        message.contains("wintun.dll could not be loaded"),
        "{message}"
    );
    assert!(!client.backend().tun_mode(), "the switch went back");
    assert!(
        client.backend().engine_running(),
        "the engine runs as before"
    );
    // What is saved is the old value as well.
    let saved = client.backend().snapshot();
    assert!(!saved.tun_mode_enabled);
    assert_eq!(saved.connection, "Connected");
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn arguments_are_read_as_the_interface_sends_them() {
    let NodeDelaysArgs { node_ids, url } =
        parse(serde_json::json!({"nodeIds": ["a", "b"], "url": "https://x"})).unwrap();
    assert_eq!(node_ids, ["a", "b"]);
    assert_eq!(url, "https://x");
    let ExportCapture { id, options, .. } =
        parse(serde_json::json!({"format": "har", "id": null})).unwrap();
    assert_eq!(id, None);
    assert!(options.is_none());
    let OnDemandUpdate { update } = parse(serde_json::json!({})).unwrap();
    assert!(update.is_none());
    assert!(parse::<NodeId>(serde_json::json!({"node_id": "a"})).is_err());
}

struct NoPlatform;

impl Platform for NoPlatform {}

/// A platform with a system VPN, as Android's.
struct Vpn;

impl Platform for Vpn {
    fn has_system_vpn(&self) -> bool {
        true
    }
}

/// A platform that makes the adapter for the mesh alone itself, as the Windows service does.
struct OwnAdapter;

impl Platform for OwnAdapter {
    fn mesh_only_host(&self) -> MeshOnlyHost {
        MeshOnlyHost::OwnAdapter
    }
}

#[test]
fn the_platform_says_how_the_mesh_alone_runs() {
    // The VPN is the platform's own: Android runs the mesh alone in it, and nothing else changes for it.
    assert_eq!(Vpn.mesh_only_host(), MeshOnlyHost::SystemVpn);
    // Windows makes the adapter itself, without having a system VPN, where its platform says so; no other desktop
    // runs the mesh alone yet.
    assert!(!NoPlatform.has_system_vpn());
    // Windows' platform in the service says `OwnAdapter` itself (client-service `WindowPlatform`): a platform that
    // says nothing never makes an adapter.
    assert_eq!(NoPlatform.mesh_only_host(), MeshOnlyHost::None);
    // Having an adapter of its own does not make traffic go through a system VPN: the proxy, the Wi-Fi rules and
    // the diagnostics report keep asking [`Platform::has_system_vpn`].
    assert!(!OwnAdapter.has_system_vpn());
}

/// A network saved, joined, left or removed answers what the engine answered, whatever the platform does about
/// the mesh alone; with no network joined there is nothing to start or to stop.
#[test]
fn a_mesh_change_answers_what_the_engine_answered() {
    let answer = serde_json::json!({ "ok": true });
    for (number, platform) in [
        Arc::new(NoPlatform) as Arc<dyn Platform>,
        Arc::new(OwnAdapter),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-mesh-change-{}-{}-{number}",
            std::process::id(),
            unix_seconds()
        ));
        let client = Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            platform,
        );
        assert_eq!(client.mesh_changed(answer.clone()), answer);
        assert!(!client.backend().mesh_only_running());
        let _ = fs::remove_dir_all(dir);
    }
}

/// The bug this replaced: a saved network with the proxy off showed "joining" for ever on Linux, because nothing
/// ever started the engine for the mesh alone. Where the daemon cannot make its TUN device (not root, no
/// `/dev/net/tun`) the page now says the network failed and why; where it can (root), the engine runs and leaving
/// the network stops it again.
#[cfg(target_os = "linux")]
#[test]
fn a_joined_network_with_the_proxy_off_runs_or_fails_visibly() {
    let dir = std::env::temp_dir().join(format!(
        "anixops-net-mesh-linux-{}-{}",
        std::process::id(),
        unix_seconds()
    ));
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(OwnAdapter),
    );
    assert!(!client.backend().mesh_adapter_ready());
    let config = serde_json::json!({ "config": {
        "config_version": 1,
        "network": { "name": "linux-mesh-only", "secret": "linux-mesh-only-secret", "kind": "legacy" },
        "node": { "role": "access", "address": "10.144.144.5/24" },
        "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }]
    } });
    // A start asked before the supervisor ran sets the adapter's controller up itself: the refusal then comes from
    // the system (the device), not from an adapter that is "not set up".
    client.invoke("save_mesh_network", config).unwrap();
    assert!(client.backend().mesh_adapter_ready());
    let status = client
        .backend()
        .runtime_control(&serde_json::json!({ "cmd": "mesh_status" }))
        .unwrap();
    // SAFETY: plain getter.
    let root = unsafe { libc::geteuid() } == 0;
    if client.backend().mesh_only_running() {
        // Root with the device: the engine answers (so the placeholder's marker is not there) and its device is up.
        assert!(root, "a process that is not root made a TUN device");
        assert!(status["network"].get("engineRunning").is_none(), "{status}");
        assert_eq!(crate::backend::mesh_device::devices().len(), 1);
    } else {
        let network = &status["network"];
        assert_eq!(network["state"], "failed", "{status}");
        assert_eq!(network["engineRunning"], false, "{status}");
        let code = network["failure"]["code"].as_str().unwrap_or_default();
        // Not root: the system refuses the device, and says so by its error code, not by anything that went wrong
        // otherwise. Without /dev/net/tun at all (a container) it is `other`.
        let expected = if root || !Path::new("/dev/net/tun").exists() {
            "other"
        } else {
            "permission_denied"
        };
        assert_eq!(code, expected, "{status}");
    }
    client
        .invoke(
            "remove_mesh_network",
            serde_json::json!({ "network": "linux-mesh-only" }),
        )
        .unwrap();
    assert!(!client.backend().mesh_only_running());
    assert!(crate::backend::mesh_device::devices().is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn commands_answer_by_name() {
    let dir = std::env::temp_dir().join(format!(
        "anixops-net-client-test-{}-{}",
        std::process::id(),
        unix_seconds()
    ));
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    let snapshot = client.invoke("runtime_snapshot", Value::Null).unwrap();
    assert!(snapshot.get("connection").is_some());
    // The overview page's answer: a client that was never given anything is not connected.
    let overview = client.invoke("overview", Value::Null).unwrap();
    assert_eq!(overview["state"], "disconnected");
    assert_eq!(overview["node"], Value::Null);
    assert_eq!(overview["error"], Value::Null);
    assert_eq!(overview["traffic"], Value::Null);
    assert!(overview["canConnect"].is_boolean());
    // The proxies page's answer: no subscription, so no node, searched or not.
    for args in [
        serde_json::json!({}),
        serde_json::json!({ "query": "tokyo" }),
    ] {
        let proxies = client.invoke("proxies", args).unwrap();
        assert_eq!(
            proxies,
            serde_json::json!({ "total": 0, "shown": 0, "sections": [] })
        );
    }
    assert_eq!(
        client
            .invoke("subscriptions", serde_json::json!({}))
            .unwrap(),
        serde_json::json!({ "subscriptions": [] })
    );
    assert_eq!(
        client.invoke("groups", serde_json::json!({})).unwrap(),
        serde_json::json!({ "groups": [] })
    );
    // No engine runs: there is nothing to list, searched or not, and nothing to close.
    for args in [Value::Null, serde_json::json!({ "query": "google" })] {
        assert_eq!(
            client.invoke("connections", args).unwrap(),
            serde_json::json!({ "running": false, "total": 0, "connections": [] })
        );
    }
    assert!(client
        .invoke("close_connection", serde_json::json!({ "id": 1 }))
        .is_err());
    assert!(client
        .invoke("close_connection", serde_json::json!({}))
        .is_err());
    assert!(client.invoke("close_connections", Value::Null).is_err());
    for (server, port, problem) in [
        ("hk.example", "443", None),
        ("", "443", Some("server.empty")),
        ("hk example", "443", Some("server.invalid")),
        ("hk.example", "0", Some("port.invalid")),
    ] {
        assert_eq!(
            client
                .invoke(
                    "check_node",
                    serde_json::json!({ "name": "HK", "server": server, "port": port })
                )
                .unwrap(),
            serde_json::json!({ "problem": problem })
        );
    }
    assert_eq!(
        client
            .invoke("test_proxies", serde_json::json!({}))
            .unwrap(),
        serde_json::json!({ "tested": 0, "answered": 0 })
    );
    // The windows' shared logic answers through the same door.
    assert_eq!(
        client.invoke(
            "view.parse_app_link",
            serde_json::json!({ "link": "anixops://connect" })
        ),
        Ok(serde_json::json!({ "action": "connect" }))
    );
    assert_eq!(
        client
            .invoke("list_subscriptions", serde_json::json!({}))
            .unwrap(),
        serde_json::json!([])
    );
    assert_eq!(
        client.invoke("install_driver", Value::Null),
        Err(UNAVAILABLE.to_string())
    );
    assert_eq!(
        client.invoke("no_such_command", Value::Null),
        Err("unknown command no_such_command".to_string())
    );
    assert!(client
        .invoke("switch_node", serde_json::json!({}))
        .unwrap_err()
        .starts_with("invalid arguments"));
    // Node checkup: unknown nodes and unknown options are refused before anything is sent.
    assert_eq!(
        client.invoke("node_checkup", serde_json::json!({ "nodeId": "gone" })),
        Err("error.node_missing: the node is not in any subscription".to_string())
    );
    assert!(client
        .invoke(
            "node_checkup",
            serde_json::json!({ "nodeId": "gone", "options": { "rounds": 3 } })
        )
        .unwrap_err()
        .starts_with("invalid arguments"));
    // A change to the decryption list says what was changed, then what that did to the connection.
    assert_eq!(
        client
            .invoke(
                "add_decrypt_host",
                serde_json::json!({ "host": "-ads.example.com" })
            )
            .unwrap(),
        serde_json::json!({
            "message": "Excluding ads.example.com; turn on HTTPS decryption for it to take effect",
            "code": "decrypt.excluding",
            "params": { "host": "ads.example.com" },
            "follow": "plugins.need_decryption",
        })
    );
    assert!(!client.receive_app_links(vec!["https://example.com".to_string()]));
    assert!(client.receive_app_links(vec!["anixops://connect".to_string()]));
    assert_eq!(
        client.invoke("take_app_links", Value::Null).unwrap(),
        serde_json::json!(["anixops://connect"])
    );
    assert_eq!(
        client.invoke("take_app_links", Value::Null).unwrap(),
        serde_json::json!([])
    );
    // The program the system starts for a link hands it over by the command.
    assert_eq!(
        client
            .invoke(
                "receive_app_links",
                serde_json::json!({ "urls": ["anixops://toggle", "https://example.com"] })
            )
            .unwrap(),
        serde_json::json!({ "accepted": true })
    );
    assert_eq!(
        client.invoke("take_app_links", Value::Null).unwrap(),
        serde_json::json!(["anixops://toggle"])
    );
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

/// The LAN share commands answer the kept credentials and change them. Linux keeps them in a file here (one is
/// already there, so the test never reaches the runner's keyring).
#[cfg(all(not(windows), not(target_os = "android")))]
#[test]
fn lan_share_credentials_are_kept_shown_and_changed() {
    let dir = scratch("lan-share");
    let kept = desktop_mitm::phone::LanShareAuth {
        required: true,
        username: "anx-abcdef".to_string(),
        password: "abcdefghjkmnpqrstuvw".to_string(),
    };
    desktop_mitm::sessions::write_private(
        &dir.join("lan-share-auth.json"),
        &kept.to_bytes().unwrap(),
    )
    .unwrap();
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    assert_eq!(
        client.invoke("lan_share_auth", Value::Null).unwrap(),
        serde_json::json!({
            "required": true,
            "username": "anx-abcdef",
            "password": "abcdefghjkmnpqrstuvw",
        })
    );
    let off = client
        .invoke(
            "set_lan_share_auth_required",
            serde_json::json!({ "required": false }),
        )
        .unwrap();
    assert_eq!(off["required"], false);
    assert_eq!(off["password"], kept.password);
    let fresh = client
        .invoke("regenerate_lan_share_auth", Value::Null)
        .unwrap();
    assert_eq!(fresh["required"], false);
    assert_ne!(fresh["password"], kept.password);
    assert_eq!(client.invoke("lan_share_auth", Value::Null).unwrap(), fresh);
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

/// The share's switch is the user's setting: kept without an engine, refused on bad ports, never counted as
/// running without the engine, and put back to off by stop. Linux keeps the credentials in a file here (one is
/// already there, so the test never reaches the runner's keyring).
#[cfg(all(not(windows), not(target_os = "android")))]
#[test]
fn lan_share_is_a_kept_setting_that_runs_only_with_the_engine() {
    let dir = scratch("lan-share-start");
    let kept = desktop_mitm::phone::LanShareAuth {
        required: true,
        username: "anx-abcdef".to_string(),
        password: "abcdefghjkmnpqrstuvw".to_string(),
    };
    desktop_mitm::sessions::write_private(
        &dir.join("lan-share-auth.json"),
        &kept.to_bytes().unwrap(),
    )
    .unwrap();
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    for port in [80, 1023, 65536] {
        let error = client
            .invoke("start_lan_share", serde_json::json!({ "port": port }))
            .unwrap_err();
        assert!(error.contains("between 1024 and 65535"), "{error}");
    }
    let off = client.invoke("lan_share", Value::Null).unwrap();
    assert_eq!(off["enabled"], false);
    assert_eq!(off["running"], false);
    assert_eq!(off["port"], 8899);
    // Switched on without an engine: kept, but nothing runs and no address is offered.
    let on = client
        .invoke("start_lan_share", serde_json::json!({ "port": 9000 }))
        .unwrap();
    assert_eq!(on["enabled"], true);
    assert_eq!(on["running"], false);
    assert_eq!(on["port"], 9000);
    assert_eq!(on["addresses"], serde_json::json!([]));
    let kept = crate::backend::lan_share::load(&dir);
    assert!(kept.enabled);
    assert_eq!(kept.port, 9000);
    let off = client.invoke("stop_lan_share", Value::Null).unwrap();
    assert_eq!(off["enabled"], false);
    assert!(!crate::backend::lan_share::load(&dir).enabled);
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

/// A user session that keeps a certificate store of its own, in memory.
struct StoreSession {
    trusted: Arc<Mutex<Vec<String>>>,
}

impl UserSession for StoreSession {
    fn proxy_settings(&self) -> Option<&'static str> {
        None
    }
    fn apply_proxy(&self, _port: u16) -> Result<crate::backend::system_proxy::ProxyBackup, String> {
        Err("no proxy".to_string())
    }
    fn restore_proxy(
        &self,
        _backup: &crate::backend::system_proxy::ProxyBackup,
    ) -> Result<(), String> {
        Ok(())
    }
    fn starts_after_login(&self) -> bool {
        false
    }
    fn set_start_after_login(&self, _enabled: bool) -> Result<(), String> {
        Ok(())
    }
    fn trusts_root(&self, pem: &str) -> Option<bool> {
        Some(self.trusted.lock().unwrap().iter().any(|held| held == pem))
    }
    fn trust_root(&self, pem: &str) -> Result<(), String> {
        self.trusted.lock().unwrap().push(pem.to_string());
        Ok(())
    }
    fn untrust_root(&self, pem: &str) -> Result<(), String> {
        self.trusted.lock().unwrap().retain(|held| held != pem);
        Ok(())
    }
}

/// Install puts the app's own root into the user's store; removal names it by thumbprint and refuses any other.
#[cfg(not(target_os = "android"))]
#[test]
fn certificate_install_and_removal_touch_only_the_apps_root_in_the_users_store() {
    let dir = scratch("certificate");
    let trusted = Arc::new(Mutex::new(Vec::new()));
    let client = Client::open_with_session(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
        Box::new(StoreSession {
            trusted: trusted.clone(),
        }),
    );
    let root = client.backend().ensure_mitm_root().unwrap();
    let pem = fs::read_to_string(&root.certificate_path).unwrap();
    let thumbprint = desktop_mitm::thumbprint(&pem).unwrap();
    // A thumbprint that is not the app's root is refused and nothing changes.
    assert!(client.remove_certificate(&"AB".repeat(20)).is_err());
    client.install_certificate().unwrap();
    assert_eq!(*trusted.lock().unwrap(), vec![pem.clone()]);
    // Installing again asks nothing more.
    client.install_certificate().unwrap();
    assert_eq!(trusted.lock().unwrap().len(), 1);
    assert!(client.remove_certificate(&"AB".repeat(20)).is_err());
    assert_eq!(trusted.lock().unwrap().len(), 1);
    // Colons and lower case, as the Windows certificate window shows them, name the same root.
    let shown: Vec<String> = thumbprint
        .as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).to_lowercase())
        .collect();
    client.remove_certificate(&shown.join(":")).unwrap();
    assert!(trusted.lock().unwrap().is_empty());
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

/// With no store of the user's own (the session of the process itself), the certificate commands refuse.
#[cfg(not(target_os = "android"))]
#[test]
fn certificate_commands_refuse_without_a_user_store() {
    let dir = scratch("certificate-none");
    let client = Client::open_with_session(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
        Box::new(LocalSession::new(None, None, dir.join("anixops-net"))),
    );
    let error = client.install_certificate().unwrap_err();
    assert!(error.contains("no certificate store"), "{error}");
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_capture_limit_is_a_kept_setting_and_plugins_start_without_redirects() {
    let dir = scratch("capture-limit");
    let open = || {
        Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
        )
    };
    let client = open();
    assert_eq!(
        client.invoke("capture_limit", Value::Null).unwrap()["bytes"],
        65_536
    );
    assert!(client
        .invoke("set_capture_limit", serde_json::json!({ "bytes": 1000 }))
        .is_err());
    let saved = client
        .invoke(
            "set_capture_limit",
            serde_json::json!({ "bytes": 1_048_576 }),
        )
        .unwrap();
    assert_eq!(saved["bytes"], 1_048_576);
    assert_eq!(
        client.invoke("plugin_redirects", Value::Null).unwrap(),
        serde_json::json!([])
    );
    client.shutdown();
    let client = open();
    assert_eq!(
        client.invoke("capture_limit", Value::Null).unwrap()["bytes"],
        1_048_576
    );
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "anixops-net-client-{name}-{}-{}",
        std::process::id(),
        unix_seconds()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
