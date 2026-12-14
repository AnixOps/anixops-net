use super::session::LocalSession;
use super::*;
use engine_embedded::config::RuntimeConfig;

const LINK: &str =
    "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.99:11111#HK";

pub(super) fn backend(name: &str) -> (Backend, PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("anixops-net-backend-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let backend = Backend::open(
        Store::new(dir.join("config")),
        Box::new(LocalSession::new(
            None,
            Some(dir.join("autostart")),
            PathBuf::from("/usr/bin/anixops-net"),
        )),
    );
    (backend, dir)
}

/// A host-name upstream with Fake-IP on is refused with a code, its line and its server name, so a window words it;
/// any other mistake in the text stays the English `parse` wrote.
#[test]
fn a_host_name_upstream_is_refused_with_a_code_while_fake_ip_is_on() {
    let (mut backend, dir) = backend("fake-ip-hostname");
    let text = desktop_dns::custom::DnsText {
        servers: "a = 1.1.1.1\nb = https://dns.google/dns-query".to_string(),
        fake_ip: true,
        ..Default::default()
    };
    let refusal = backend.save_custom_dns(&text).unwrap_err();
    let (code, english) = refusal::split(&refusal).expect("a coded refusal");
    assert_eq!(code, "error.dns_fake_ip_hostname");
    assert_eq!(english, text.parse().unwrap_err());
    assert_eq!(refusal::params(&refusal), ["2", "b"]);
    // Another mistake keeps the English alone.
    let broken = desktop_dns::custom::DnsText {
        hosts: "x.lan = 999.1.1.1".to_string(),
        fake_ip: true,
        ..Default::default()
    };
    let refusal = backend.save_custom_dns(&broken).unwrap_err();
    assert_eq!(refusal, broken.parse().unwrap_err());
    assert!(refusal::split(&refusal).is_none(), "{refusal}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Fake-IP is accepted on desktop, and the engine config then carries `dns.fake_ip` whatever the DNS choice.
#[cfg(not(target_os = "android"))]
#[test]
fn fake_ip_is_saved_on_desktop_and_reaches_the_engine_config() {
    let _lock = SHARED_DNS_FILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (mut backend, dir) = backend("fake-ip");
    let mut text = backend.custom_dns().unwrap();
    let original = text.clone();
    // Puts the process-wide setting back even when an assertion below panics.
    struct Restore<'a>(&'a mut Backend, desktop_dns::custom::DnsText);
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            let _ = self.0.save_custom_dns(&self.1);
        }
    }
    let backend = Restore(&mut backend, original);
    let backend = &mut *backend.0;
    text.fake_ip = true;
    backend.save_custom_dns(&text).expect("Fake-IP is accepted");
    assert!(backend.custom_dns().unwrap().fake_ip);
    let settings = desktop_dns::custom::current().unwrap();
    assert!(settings.fake_ip);
    for preset in [DnsPreset::System, DnsPreset::Custom] {
        let envelope = desktop_dns::apply_with("{}", preset, &settings).unwrap();
        let value: Value = serde_json::from_str(&envelope).unwrap();
        assert_eq!(value["dns"]["fake_ip"]["enabled"], true, "{preset:?}");
    }
    text.fake_ip = false;
    backend.save_custom_dns(&text).unwrap();
    assert!(!desktop_dns::custom::current().unwrap().fake_ip);
    let _ = std::fs::remove_dir_all(dir);
}

/// Whatever engine starts carrying the mesh joins what is saved as joined, and a refusal is only a warning.
#[test]
fn a_started_engine_is_told_to_join_the_saved_networks_and_a_refusal_only_warns() {
    let (backend, dir) = backend("rejoin-saved");
    let config = serde_json::json!({
        "config_version": 1,
        "network": { "name": "a", "secret": "s", "kind": "managed", "secure_mode": true },
        "node": { "role": "access" },
        "peers": [{ "server": "203.0.113.10", "port": 11010, "transport": "tcp" }],
    });
    mesh::save_network(backend.store.dir(), config, |_| None).unwrap();
    let networks = mesh::load(backend.store.dir()).unwrap();
    let mut sent = Vec::new();
    backend.rejoin_saved(&networks, "proxy", |request| {
        sent.push((request["cmd"].clone(), request["network"].clone()));
        Some(serde_json::json!({ "ok": false, "error": { "code": "mesh.join_failed" } }))
    });
    assert_eq!(
        sent,
        [(serde_json::json!("mesh_join"), serde_json::json!("a"))]
    );
    let logs = backend.logs(false).unwrap();
    assert!(
        logs.iter()
            .any(|entry| entry.message.contains("proxy: the engine did not join a")),
        "{logs:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn links_pasted_again_join_the_ones_pasted_before() {
    const SECOND: &str = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.98:11111#JP";
    let (mut backend, dir) = backend("pasted-again");
    backend.import(PASTED_LOCATION, LINK).unwrap();
    // The link that is there already and one that is not: one subscription, two nodes.
    backend
        .import(PASTED_LOCATION, &format!("{LINK}\n\n  {SECOND}\n"))
        .unwrap();
    let subscriptions = backend.subscriptions();
    assert_eq!(subscriptions.len(), 1);
    assert!(subscriptions[0].pasted);
    assert_eq!(subscriptions[0].node_count, Some(2));
    let labels: Vec<String> = backend.nodes().into_iter().map(|node| node.label).collect();
    assert_eq!(labels, ["HK", "JP"]);

    // Nothing new: nothing is added, and it is not an error.
    backend.import(PASTED_LOCATION, SECOND).unwrap();
    assert_eq!(backend.subscriptions().len(), 1);
    assert_eq!(backend.nodes().len(), 2);

    // Pasted links the user named are a subscription of their own; the next paste starts a new one.
    let id = backend.subscriptions()[0].id.clone();
    backend.rename_subscription(&id, "Work").unwrap();
    backend.import(PASTED_LOCATION, LINK).unwrap();
    let subscriptions = backend.subscriptions();
    assert_eq!(subscriptions.len(), 2);
    assert_eq!(
        subscriptions
            .iter()
            .map(|subscription| subscription.pasted)
            .collect::<Vec<_>>(),
        [false, true]
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn formats_utc_times() {
    assert_eq!(format_time(0), "1970-01-01 00:00 UTC");
    assert_eq!(format_time(1_761_300_000), "2025-10-24 10:00 UTC");
    assert_eq!(format_delay(Duration::from_millis(123)), "123 ms");
}

#[test]
fn my_rules_go_first_and_the_engine_accepts_them() {
    let (mut backend, dir) = backend("my-rules");
    // Without a profile the lines are only checked and kept.
    backend.save_my_rules("DOMAIN,kept.test,DIRECT").unwrap();
    assert!(backend.save_my_rules("RULE-SET,ads,DIRECT").is_err());
    assert_eq!(backend.my_rules().count, 1);

    backend.import(PASTED_LOCATION, LINK).unwrap();
    backend
        .save_my_rules(
            "DOMAIN-SUFFIX,ads.test,REJECT\nPROCESS-NAME,curl,DIRECT\nDOMAIN,a.test,PROXY",
        )
        .unwrap();
    assert_eq!(backend.my_rules().count, 3);
    let envelope = backend.envelope().unwrap();
    assert!(
        RuntimeConfig::from_json(envelope.as_bytes()).is_ok(),
        "{envelope}"
    );
    let rules = desktop_dns::rules::rules_of(&envelope).unwrap();
    assert_eq!(rules[0], "DOMAIN-SUFFIX,ads.test,REJECT");
    assert_eq!(rules[2], "DOMAIN,a.test,proxy");

    // Imported lists and the built-in cn categories become rule sets the engine downloads itself.
    backend
        .save_my_rules(
            "DOMAIN-SUFFIX,ads.test,REJECT\nPROCESS-NAME,curl,DIRECT\nDOMAIN,a.test,PROXY\n\
             RULE-SET,https://lists.test/ads.list,REJECT\nGEOIP,CN,DIRECT,no-resolve",
        )
        .unwrap();
    let routed = backend.envelope().unwrap();
    assert!(
        RuntimeConfig::from_json(routed.as_bytes()).is_ok(),
        "{routed}"
    );
    let value: serde_json::Value = serde_json::from_str(&routed).unwrap();
    assert_eq!(
        value["routing"]["rule_sets"]["local-1"]["url"],
        "https://lists.test/ads.list"
    );
    assert!(value["routing"]["rule_sets"]["geoip-cn"]["url"].is_string());
    backend
        .save_my_rules(
            "DOMAIN-SUFFIX,ads.test,REJECT\nPROCESS-NAME,curl,DIRECT\nDOMAIN,a.test,PROXY",
        )
        .unwrap();

    // Debug mode's direct egress has no node: PROXY lines go direct, the others still apply.
    backend.set_direct_egress(true).unwrap();
    let envelope = backend.envelope().unwrap();
    assert!(
        RuntimeConfig::from_json(envelope.as_bytes()).is_ok(),
        "{envelope}"
    );
    let rules = desktop_dns::rules::rules_of(&envelope).unwrap();
    assert_eq!(rules[0], "DOMAIN-SUFFIX,ads.test,REJECT");
    assert_eq!(rules[2], "DOMAIN,a.test,DIRECT");
    let _ = std::fs::remove_dir_all(dir);
}

/// The backend's own engine commands are not held to the window's command list: rules reload in place,
/// saved capture sessions work and the decryption results are read (client-core-ipc-01).
#[cfg(not(target_os = "android"))]
#[test]
fn backend_commands_reach_a_running_engine() {
    let (mut backend, dir) = backend("engine-commands");
    backend.set_direct_egress(true).unwrap();
    backend.save_my_rules("DOMAIN,kept.test,DIRECT").unwrap();
    let envelope = backend.envelope().unwrap();
    let address = backend.engine.start(&envelope, "direct", 0).unwrap();

    // `reload_rules`: the rules apply while the engine keeps running, with no restart.
    let saved = backend
        .save_my_rules("DOMAIN,kept.test,DIRECT\nDOMAIN-SUFFIX,ads.test,REJECT")
        .unwrap();
    assert!(
        saved.message.contains("open connections stay"),
        "{}",
        saved.message
    );
    assert_eq!(backend.engine.address(), Some(address));

    // Saved sessions: the storage and key first, then the session command.
    let sessions = dir.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let key = desktop_mitm::sessions::SessionKey::new(
        &[7u8; desktop_mitm::sessions::KEY_LEN],
        desktop_mitm::sessions::Protection::File,
    )
    .unwrap();
    let storage = desktop_mitm::sessions::storage_request(&sessions, &key);
    backend.engine_request(&storage).unwrap();
    let list = desktop_mitm::sessions::SessionAction::List
        .request()
        .unwrap();
    let answer = backend.engine_request(&list).unwrap();
    assert!(answer["sessions"].is_array(), "{answer}");
    // A window still cannot name the storage or the key, nor reload rules itself.
    assert!(backend.runtime_control(&storage).is_err());
    assert!(backend
        .runtime_control(&serde_json::json!({ "cmd": "reload_rules", "rules": [] }))
        .is_err());

    // The decryption results come from the engine, through the backend and through a window's request.
    let hosts = backend.mitm_hosts(true);
    assert!(hosts["hosts"].is_array(), "{hosts}");
    let asked = backend
        .runtime_control(&serde_json::json!({ "cmd": "mitm_hosts" }))
        .unwrap();
    assert!(asked["hosts"].is_array(), "{asked}");

    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

/// The ANX licenses follow the backend's data directory, not `$HOME` (client-core-ipc-07): a system
/// service, the Linux daemon and the Android app have no usable home.
#[test]
fn anx_licenses_live_in_the_data_directory() {
    let (_backend, dir) = backend("anx-license");
    let store = engine::license_store().expect("the backend names the license directory");
    // Whichever test's backend opened first, its directory is a temporary one, never the user's config.
    assert!(
        store.dir().starts_with(std::env::temp_dir()),
        "{}",
        store.dir().display()
    );
    assert!(store.dir().ends_with("anx-license"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn direct_egress_runs_without_any_node() {
    let (mut backend, dir) = backend("direct");
    assert!(backend.envelope().is_err());
    backend.set_direct_egress(true).unwrap();
    assert!(backend.snapshot().direct_egress);
    let envelope = backend.envelope().unwrap();
    assert!(envelope.contains("\"direct\""), "{envelope}");
    assert!(RuntimeConfig::from_json(envelope.as_bytes()).is_ok());

    backend.import(PASTED_LOCATION, LINK).unwrap();
    assert!(backend.envelope().unwrap().contains("\"direct\""));
    backend.set_direct_egress(false).unwrap();
    assert!(backend.envelope().unwrap().contains("82.47.34.99"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn https_decryption_adds_the_root_and_plugins_to_the_envelope() {
    const PLUGIN: &str = concat!(
        "#!name = ipleak test\n",
        "[Script]\n",
        "http-response ^https?:\\/\\/ipleak\\.net\\/ script-path=https://plugins.example/a.js, requires-body=true, tag=ipleak\n",
        "[MITM]\n",
        "hostname = ipleak.net\n",
    );
    let (mut backend, dir) = backend("mitm");
    backend.import(PASTED_LOCATION, LINK).unwrap();
    assert!(!backend.snapshot().https_decryption_enabled);
    assert!(!backend.envelope().unwrap().contains("\"mitm\""));
    let changed = backend.plugins_changed().unwrap();
    assert_eq!(changed.code, Some("plugins.need_decryption"));
    assert_eq!(
        changed.message,
        "turn on HTTPS decryption for it to take effect"
    );
    assert_eq!(changed.note, None);

    backend.set_https_decryption(true).unwrap();
    assert!(backend.mitm_root().exists());
    assert!(backend.snapshot().https_decryption_enabled);
    let imported = desktop_mitm::plugins::import(
        &backend.plugins_dir(),
        "https://plugins.example/a.plugin",
        |url, _| {
            Ok(if url.ends_with(".plugin") {
                PLUGIN.as_bytes().to_vec()
            } else {
                b"$done({});".to_vec()
            })
        },
    )
    .unwrap();
    // Imported off; nothing of it is in the envelope until the user turns it on after looking at it.
    assert!(!imported.enabled);
    assert!(!backend.envelope().unwrap().contains("script_assets"));
    desktop_mitm::plugins::set_enabled(&backend.plugins_dir(), &imported.id, true).unwrap();
    let changed = backend.plugins_changed().unwrap();
    assert_eq!(changed.code, Some("plugins.applied_next"));
    assert_eq!(changed.message, "it applies with the next connection");
    assert_eq!(changed.note, None);
    let envelope = backend.envelope().unwrap();
    let parsed: Value = serde_json::from_str(&envelope).unwrap();
    assert_eq!(parsed["mitm"]["plugins"], serde_json::json!([PLUGIN]));
    assert_eq!(
        parsed["mitm"]["script_assets"].as_object().unwrap().len(),
        1
    );
    assert!(
        RuntimeConfig::from_json(envelope.as_bytes()).is_ok(),
        "the engine accepts the envelope"
    );

    // The choice is saved, and turning it off leaves the root for the next time.
    let reopened = Backend::open(
        Store::new(dir.join("config")),
        Box::new(LocalSession::new(
            None,
            None,
            PathBuf::from("/usr/bin/anixops-net"),
        )),
    );
    assert!(reopened.https_decryption());
    backend.set_https_decryption(false).unwrap();
    assert!(!backend.envelope().unwrap().contains("\"mitm\""));
    assert!(backend.mitm_root().exists());
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn saved_mesh_network(backend: &Backend, name: &str) {
    let config = serde_json::json!({
        "config_version": 1,
        "network": { "name": name, "secret": "s", "kind": "managed", "secure_mode": true },
        "node": { "role": "access", "address": "192.0.2.5/24" },
        "peers": [{ "server": "203.0.113.10", "port": 11010, "transport": "tcp" }],
    });
    mesh::save_network(backend.store.dir(), config, |_| None).unwrap();
}

/// The window's `mesh_set_paths` and `mesh_set_policy` reach `mesh::save_routing` (the saved network changes), and
/// the `mesh_status` answer is marked with `network.savedHere`: take either hand-off out of `runtime_control` and
/// this fails.
#[test]
fn runtime_control_saves_routing_edits_and_marks_the_status() {
    use serde_json::json;

    if !mesh::ENABLED {
        return;
    }
    let (backend, dir) = backend("routing-wiring");
    saved_mesh_network(&backend, "a");
    let path = json!([{ "to_subnet": "192.168.20.0/24", "via": ["10.144.0.1"] }]);
    let answer = backend
        .runtime_control(&json!({ "cmd": "mesh_set_paths", "network": "a", "paths": path }))
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let answer = backend
        .runtime_control(&json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" }))
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let saved = mesh::load(backend.store.dir()).unwrap();
    assert_eq!(saved[0].config["routing"]["paths"], path);
    assert_eq!(saved[0].config["routing"]["policy"], "hops");
    // A network that is not saved here is the saving's refusal, not the engine's.
    let error = backend
        .runtime_control(&json!({ "cmd": "mesh_set_policy", "network": "b", "policy": "hops" }))
        .unwrap_err();
    assert!(error.contains("mesh.not_found"), "{error}");

    let mut status = json!({ "ok": true, "network": { "id": "a" } });
    mesh::mark_saved(backend.store.dir(), &mut status);
    assert_eq!(status["network"]["savedHere"], true);
    let _ = std::fs::remove_dir_all(dir);
}

/// `network.savedHere` is added to the `mesh_status` answer by `runtime_control` itself (no engine: the offline
/// status of the saved networks, whose network is the saved one).
#[test]
fn runtime_control_marks_the_mesh_status_saved_here() {
    use serde_json::json;

    if !mesh::ENABLED {
        return;
    }
    let (backend, dir) = backend("status-saved-here");
    saved_mesh_network(&backend, "a");
    if !backend.mesh_supported() {
        let _ = std::fs::remove_dir_all(dir);
        return;
    }
    let status = backend
        .runtime_control(&json!({ "cmd": "mesh_status" }))
        .unwrap();
    assert_eq!(status["network"]["savedHere"], true, "{status}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A running local proxy carries no mesh: `mesh_*` window requests get `unsupported` (the shortcut in
/// `runtime_control`), the mesh entry does not follow it, and other commands still reach the engine.
#[test]
fn a_running_local_proxy_answers_mesh_commands_unsupported() {
    use serde_json::json;

    let (mut backend, dir) = backend("proxy-mesh-unsupported");
    backend.set_direct_egress(true).unwrap();
    backend.state.listen_port = 0;
    backend
        .connect()
        .expect("the engine starts on the node-less profile");
    assert!(backend.engine.is_running());
    assert!(!backend.engine.carries_mesh());
    assert!(!backend.mesh_supported());
    for command in ["mesh_status", "mesh_join", "mesh_leave"] {
        let answer = backend.runtime_control(&json!({ "cmd": command })).unwrap();
        assert_eq!(answer["ok"], false, "{command}: {answer}");
        assert_eq!(
            answer["error"]["code"], "unsupported",
            "{command}: {answer}"
        );
    }
    let status = backend
        .runtime_control(&json!({ "cmd": "capture" }))
        .unwrap();
    assert!(status.get("enabled").is_some(), "{status}");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn legacy_proxy_keeps_the_paused_snapshot_on_both_status_paths() {
    let (mut backend, dir) = backend("proxy-paused-status");
    backend.set_direct_egress(true).unwrap();
    backend.state.listen_port = 0;
    backend.connect().unwrap();
    saved_mesh_network(&backend, "orchard");
    let mut saved = mesh::load(backend.store.dir()).unwrap();
    saved[0].config["node"]["address"] = serde_json::json!("192.0.2.6");
    mesh::store(backend.store.dir(), &saved).unwrap();
    let request = serde_json::json!({"cmd":"mesh_status"});
    let status = backend.runtime_control(&request).unwrap();
    let page = backend.mesh_status_with_capabilities().unwrap();
    assert_eq!(page.status, status);
    assert!(page.capabilities.is_none());
    if mesh::supported() {
        assert_eq!(status["network"]["failure"]["code"], "paused_local_proxy");
        assert_eq!(status["network"]["savedHere"], true);
    } else {
        assert_eq!(status, mesh_proxy::unsupported());
    }
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn contradictory_proxy_leave_cannot_clear_saved_membership() {
    use serde_json::json;

    let (mut backend, dir) = backend("proxy-leave-confirmation");
    backend.set_direct_egress(true).unwrap();
    backend.state.listen_port = 0;
    backend.connect().unwrap();
    saved_mesh_network(&backend, "orchard");
    let caps = mesh_proxy::Capabilities::parse(&json!({"capabilities":{
        "mesh":true, "mesh_commands":["mesh_status","mesh_leave"], "mesh_features":[],
        "mesh_local_proxy":true, "mesh_local_proxy_features":[],
        "mesh_adapter":{"state":"ready"}
    }}))
    .unwrap();
    let paused = backend
        .set_mesh_joined_with_proxy_request("orchard", false, Some(&caps), |_, _| unreachable!())
        .unwrap();
    assert_eq!(paused, mesh_proxy::unsupported());
    assert!(mesh::load(backend.store.dir()).unwrap()[0].joined);
    backend.enable_mesh_proxy_host();
    backend.engine.mesh_proxy.defer_leave("orchard");
    backend.engine.mesh_proxy.defer_leave("grove");
    for (ok, code, departed) in [
        (true, "not_allowed", false),
        (true, "not_found", false),
        (false, "not_allowed", false),
        (false, "not_found", true),
    ] {
        let reply = backend
            .set_mesh_joined_with_proxy_request("orchard", false, Some(&caps), |_, request| {
                assert_eq!(*request, json!({"cmd":"mesh_leave","network":"orchard"}));
                Ok(json!({"ok":ok,"error":{"code":code}}))
            })
            .unwrap();
        assert_eq!(reply["ok"], departed);
        assert_eq!(
            mesh::load(backend.store.dir()).unwrap()[0].joined,
            !departed
        );
        assert_eq!(backend.mesh_join_cleanup_pending("orchard"), !departed);
        assert!(backend.mesh_join_cleanup_pending("grove"));
    }
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_must_come_from_the_current_preparation() {
    let (mut backend, dir) = backend("proxy-old-settings");
    backend.set_direct_egress(true).unwrap();
    backend.state.listen_port = 0;
    backend.connect().unwrap();
    backend.enable_mesh_proxy_host();
    saved_mesh_network(&backend, "orchard");
    let now = std::time::Instant::now();
    let old = backend.prepare_staged_join().unwrap().unwrap();
    let prepared = old.plan(&[], &[], &[]).unwrap();
    let mut saved = mesh::load(backend.store.dir()).unwrap();
    saved[0].config["node"]["address"] = serde_json::json!("192.0.2.7/24");
    mesh::store(backend.store.dir(), &saved).unwrap();
    let replaced = backend.prepare_staged_join().unwrap().unwrap();
    let current = backend.prepare_staged_join().unwrap().unwrap();
    let pending = backend.pending_mesh_join("orchard");
    assert!(pending.begin(prepared, now).is_none());
    let late = replaced.plan(&[], &[], &[]).unwrap();
    assert!(pending.begin(late, now).is_none());
    let fresh = current.plan(&[], &[], &[]).unwrap();
    assert!(pending.begin(fresh, now).is_some());
    pending.cancel();
    let before_restart = backend.prepare_staged_join().unwrap().unwrap();
    backend.engine.stop();
    // 文档网段只用于暂存快照，不能作为内核的组网接口地址。
    let envelope = engine::direct_envelope();
    backend.engine.start(&envelope, "direct", 0).unwrap();
    let new = backend.prepare_staged_join().unwrap().unwrap();
    assert!(new.network() == before_restart.network());
    let pending = backend.pending_mesh_join("orchard");
    let stale = before_restart.plan(&[], &[], &[]).unwrap();
    assert!(pending.begin(stale, now).is_none());
    let fresh = new.plan(&[], &[], &[]).unwrap();
    assert!(pending.begin(fresh, now).is_some());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancelling_a_pending_join_persists_before_invalidating_only_its_attempt() {
    use super::mesh_proxy::{Capabilities, StagedJoin};
    use std::time::Instant;

    let caps = |state: &str| {
        let mut answer = serde_json::json!({"capabilities":{
            "mesh":false, "mesh_commands":[], "mesh_features":[],
            "mesh_local_proxy":true, "mesh_local_proxy_features":[],
            "mesh_adapter":{"state":state}
        }});
        if state == "failed" {
            answer["capabilities"]["mesh_adapter"]["error_code"] =
                serde_json::json!("route_failed");
        }
        Capabilities::parse(&answer).unwrap()
    };
    let (mut backend, dir) = backend("proxy-mesh-cancel");
    backend.set_direct_egress(true).unwrap();
    backend.state.listen_port = 0;
    backend.connect().unwrap();
    backend.enable_mesh_proxy_host();
    saved_mesh_network(&backend, "orchard");
    saved_mesh_network(&backend, "grove");
    let saved = mesh::load(backend.store.dir()).unwrap();
    let now = Instant::now();
    let settings = |s: &StagedJoin| s.plan(&[], &[], &[]).unwrap();
    let staged = backend.prepare_staged_join().unwrap().unwrap();
    let other = backend
        .pending_mesh_join("grove")
        .begin(settings(&staged), now)
        .unwrap();
    // 未找到保存记录时取消失败，不能提前丢弃候选。
    mesh::store(backend.store.dir(), &saved[..1]).unwrap();
    assert!(backend
        .set_mesh_joined_with_adapter("grove", false, Some(&caps("starting")))
        .is_err());
    mesh::store(backend.store.dir(), &saved).unwrap();
    backend
        .set_mesh_joined_with_adapter("orchard", false, Some(&caps("starting")))
        .unwrap();
    let pending = backend.pending_mesh_join("grove");
    let result = pending.finish(&other, Err("route_failed"), now, || unreachable!());
    assert_eq!(result, Some(Err("route_failed")));
    assert!(pending.begin(settings(&staged), now).is_none());
    backend
        .set_mesh_joined_with_adapter("grove", false, Some(&caps("failed")))
        .unwrap();
    let pending = backend.pending_mesh_join("grove");
    let cancelled = pending.begin(settings(&staged), now);
    assert!(cancelled.is_none());
    backend
        .set_mesh_joined_with_adapter("grove", true, Some(&caps("starting")))
        .unwrap();
    let staged = backend.prepare_staged_join().unwrap().unwrap();
    let pending = backend.pending_mesh_join("grove");
    let retry = pending.begin(settings(&staged), now);
    assert!(retry.is_some());
    for state in ["idle", "starting", "failed"] {
        backend
            .set_mesh_joined_with_adapter("orchard", true, Some(&caps(state)))
            .unwrap();
        let staged = backend.prepare_staged_join().unwrap().unwrap();
        let attempt = backend
            .pending_mesh_join("orchard")
            .begin(settings(&staged), now)
            .unwrap();
        // 当前固定的代理拒绝运行时退出。只有待加入路径可以在此保存取消操作。
        let result = backend
            .set_mesh_joined_with_adapter("orchard", false, Some(&caps(state)))
            .unwrap();
        assert_eq!(result["ok"], true);
        let networks = mesh::load(backend.store.dir()).unwrap();
        assert!(networks.iter().all(|n| !n.joined));
        let pending = backend.pending_mesh_join("orchard");
        let stale = pending.finish(&attempt, Err("route_failed"), now, || unreachable!());
        assert!(stale.is_none());
    }
    assert!(backend.engine.is_running());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

/// A changed setting restarts the engine, and a new engine starts with capture off and the small default
/// budget. Capture carries over: it is on again in the new engine with the budget it had.
#[test]
fn a_restart_keeps_capture_on_with_its_budget() {
    use desktop_mitm::sessions::{storage_request, Protection, SessionKey, DESKTOP_CAPTURE_BUDGET};
    use serde_json::json;

    let (mut backend, dir) = backend("capture-restart");
    backend.set_direct_egress(true).unwrap();
    // Any free port: tests run side by side.
    backend.state.listen_port = 0;
    backend
        .connect()
        .expect("the engine starts on the node-less profile");
    let status = backend
        .runtime_control(&json!({
            "cmd": "set_capture", "enabled": true, "max_total_bytes": DESKTOP_CAPTURE_BUDGET
        }))
        .unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["max_total_bytes"], DESKTOP_CAPTURE_BUDGET);
    backend.remember_capture_key(SessionKey::new(&[9u8; 32], Protection::File).unwrap());

    backend.set_https_decryption(true).unwrap();
    let status = backend
        .runtime_control(&json!({ "cmd": "capture" }))
        .unwrap();
    assert_eq!(
        status["enabled"], true,
        "capture is on again after the restart"
    );
    assert_eq!(status["max_total_bytes"], DESKTOP_CAPTURE_BUDGET);
    assert_eq!(status["connections"], 0, "a new engine holds nothing yet");

    // Session commands go through the backend's own path; the window's list refuses them.
    let key = SessionKey::new(&[9u8; 32], Protection::File).unwrap();
    let storage = storage_request(&backend.capture_dir().join("sessions"), &key);
    assert!(backend.runtime_control(&storage).is_err());
    backend.engine_request(&storage).unwrap();
    let sessions = backend
        .engine_request(&json!({ "cmd": "capture_sessions" }))
        .unwrap();
    assert!(sessions["sessions"].is_array(), "{sessions}");

    backend.disconnect().unwrap();
    assert!(!backend.engine.is_running());
    // Disconnected, the capture commands reach the kernel's capture viewer, so saved sessions still open; the
    // other commands still say there is no engine.
    let status = backend
        .runtime_control(&json!({ "cmd": "capture" }))
        .unwrap();
    assert_eq!(status["enabled"], false, "{status}");
    assert!(backend
        .runtime_control(&json!({ "cmd": "traffic" }))
        .is_err());
    let _ = std::fs::remove_dir_all(dir);
}

/// The backend alone does not move the device of a running engine; `Client::set_tun_mode` does.
#[test]
fn the_backend_refuses_a_tun_switch_while_the_engine_runs() {
    let (mut backend, dir) = backend("tun-running");
    backend.set_direct_egress(true).unwrap();
    backend.listen_on_any_port();
    backend.connect().expect("the engine starts");
    let refused = backend.set_tun_mode(true).unwrap_err();
    assert!(refused.starts_with("error.disconnect_first"), "{refused}");
    assert!(!backend.tun_mode());
    backend.disconnect().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_fresh_backend_is_disconnected_and_linux() {
    let (backend, dir) = backend("fresh");
    let snapshot = backend.snapshot();
    assert_eq!(snapshot.platform, "linux");
    assert_eq!(snapshot.connection, "Not connected");
    assert_eq!(snapshot.proxy.label, "Unavailable");
    assert!(backend.nodes().is_empty());
    let json = serde_json::to_value(&snapshot).unwrap();
    assert!(
        json.get("connectionLabel").is_some(),
        "fields use the interface's camelCase names"
    );
    let _ = std::fs::remove_dir_all(dir);
}

const CLASH: &str = r#"
proxies:
  - name: HK
    type: ss
    server: 82.47.34.99
    port: 11111
    cipher: aes-256-gcm
    password: f43c0eee-13b9-4f07-bec9-d4b744141503
  - name: JP
    type: ss
    server: 82.47.34.100
    port: 11112
    cipher: aes-256-gcm
    password: f43c0eee-13b9-4f07-bec9-d4b744141504
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - Auto
      - HK
      - DIRECT
  - name: Auto
    type: url-test
    proxies:
      - JP
      - HK
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - DOMAIN-SUFFIX,example.org,DIRECT
  - MATCH,Proxy
"#;

/// Each line of what the import left out carries the kernel's code, so a window names its kind in its own
/// language (finding feature-gap-07).
#[test]
fn routing_warnings_carry_the_kernel_code() {
    let content = CLASH.replace(
        "rules:\n",
        "  - name: Chain\n    type: relay\n    proxies:\n      - HK\n      - JP\nrules:\n",
    );
    let nodes = engine::parse_nodes(&content).unwrap();
    let warnings = engine::routing_warnings(&content, &nodes);
    assert!(!warnings.is_empty());
    for line in &warnings {
        let (code, english) = refusal::split(line).expect("a coded line");
        assert!(code.starts_with("config.core.routing_import."), "{line}");
        assert!(!english.is_empty());
    }
    assert!(
        warnings
            .iter()
            .any(|line| line
                .starts_with("config.core.routing_import.group_skipped: policy group Chain")),
        "{warnings:?}"
    );
}

#[test]
fn subscription_rules_route_and_policy_groups_switch() {
    let (mut backend, dir) = backend("routed");
    backend.import("https://example.com/sub", CLASH).unwrap();
    let groups = backend.groups();
    assert_eq!(
        groups
            .iter()
            .map(|group| group.tag.as_str())
            .collect::<Vec<_>>(),
        ["Proxy", "Auto"]
    );
    assert_eq!(groups[0].group_type, "selector");
    assert_eq!(groups[0].selected.as_deref(), Some("Auto"));
    assert_eq!(groups[1].group_type, "urltest");
    assert!(groups[1].outbound_labels.contains(&"JP".to_string()));
    let hk = backend
        .node_list()
        .into_iter()
        .find(|node| node.name == "HK")
        .unwrap()
        .id;
    let jp = groups[1].outbounds[0].clone();
    assert_eq!(
        backend.snapshot().selected_node.as_deref(),
        Some(jp.as_str())
    );

    // A node switch picks the node in the main select group, and the choice is saved.
    backend.switch_node(&hk).unwrap();
    assert_eq!(backend.groups()[0].selected.as_deref(), Some(hk.as_str()));
    assert_eq!(
        backend.snapshot().selected_node.as_deref(),
        Some(hk.as_str())
    );
    assert!(backend.select_group_member("Auto", &hk).is_err());
    backend.select_group_member("Proxy", "DIRECT").unwrap();
    assert_eq!(backend.snapshot().selected_node, None);
    let routed: serde_json::Value = serde_json::from_str(&backend.envelope().unwrap()).unwrap();
    assert_eq!(routed["routing"]["groups"][0]["default"], "DIRECT");

    // Rule, global and direct; public builds ship no preset list modes (docs/no-presets.md).
    assert_eq!(backend.snapshot().routing_mode, "rule");
    assert_eq!(
        RoutingMode::ALL.map(RoutingMode::as_str),
        ["rule", "global", "direct"]
    );
    for mode in RoutingMode::ALL {
        assert_eq!(RoutingMode::parse(mode.as_str()), Some(mode));
        assert_eq!(RoutingMode::from(mode.as_str().to_string()), mode);
    }
    backend.set_routing_mode(RoutingMode::Global).unwrap();
    assert_eq!(backend.snapshot().routing_mode, "global");
    let global: serde_json::Value = serde_json::from_str(&backend.envelope().unwrap()).unwrap();
    // Everything through the group FINAL takes; the rules stay for switching back.
    assert_eq!(global["mode"], "global");
    assert_eq!(global["routing"]["global"], "Proxy");
    assert_eq!(RoutingMode::parse("bypass_china"), None); // neutral-terms: allow (value saved by an earlier version)
    assert_eq!(RoutingMode::parse("gfw_list"), None); // neutral-terms: allow (value saved by an earlier version)
    assert_eq!(RoutingMode::parse("return_china"), None); // neutral-terms: allow (value saved by an earlier version)
    backend.set_routing_mode(RoutingMode::Direct).unwrap();
    assert_eq!(backend.snapshot().routing_mode, "direct");
    let direct: serde_json::Value = serde_json::from_str(&backend.envelope().unwrap()).unwrap();
    assert_eq!(
        direct["routing"]["rules"],
        serde_json::json!(["FINAL,DIRECT"])
    );
    // The engine starts in its direct mode, so DNS through a node (the default 1.1.1.1:53 among it) goes
    // direct too, and the remote rule sets keep their downloads in the client's folder.
    assert_eq!(direct["mode"], "direct");
    assert_eq!(
        direct["routing"]["rule_set_cache_dir"],
        serde_json::json!(backend.rule_set_cache_dir().to_str().unwrap())
    );
    backend.set_routing_mode(RoutingMode::Rule).unwrap();
    let rule: serde_json::Value = serde_json::from_str(&backend.envelope().unwrap()).unwrap();
    assert!(rule.get("mode").is_none());
    assert_eq!(
        rule["routing"]["rule_set_cache_dir"],
        serde_json::json!(backend.rule_set_cache_dir().to_str().unwrap())
    );

    // Choices belong to the subscription they were made in.
    let _ = backend.import(PASTED_LOCATION, LINK);
    assert!(backend.state.group_choices.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn other_subscriptions_are_listed_and_linked_as_policy_groups() {
    let (mut backend, dir) = backend("linked");
    backend.import("https://two.example/sub", LINK).unwrap();
    backend.import("https://example.com/sub", CLASH).unwrap();
    let nodes = backend.nodes();
    assert_eq!(
        nodes
            .iter()
            .map(|node| (node.label.as_str(), node.group.as_deref()))
            .collect::<Vec<_>>(),
        [
            ("HK", Some("example.com")),
            ("JP", Some("example.com")),
            ("HK", Some("two.example"))
        ]
    );
    let other = nodes[2].id.clone();
    assert!(other.starts_with("s1."), "{other}");

    // The other subscription joins the rules as a select group and every select group can pick it.
    let groups = backend.groups();
    let linked = groups.last().unwrap();
    assert_eq!(linked.tag, "订阅·two.example");
    assert_eq!(linked.outbounds, [other.as_str()]);
    assert_eq!(linked.outbound_labels, ["HK"]);
    assert!(groups[0].outbounds.contains(&linked.tag));
    assert!(!groups[1].outbounds.contains(&linked.tag));

    // Picking its node routes the main group through it.
    backend.switch_node(&other).unwrap();
    assert_eq!(
        backend.snapshot().selected_node.as_deref(),
        Some(other.as_str())
    );
    assert_eq!(
        backend.groups()[0].selected.as_deref(),
        Some("订阅·two.example")
    );
    let (delay_nodes, delay_id, name) = backend.delay_target(&other).unwrap();
    assert_eq!(name, "HK");
    assert!(delay_nodes.iter().any(|node| node.id == delay_id));
    assert!(backend.delay_target("s9.missing").is_none());
    let routed: serde_json::Value = serde_json::from_str(&backend.envelope().unwrap()).unwrap();
    assert!(routed["routing"]["outbounds"].get(&other).is_some());

    // From the plain subscription, a node of the routed one selects that subscription.
    backend.select_subscription("s1").unwrap();
    let nodes = backend.nodes();
    assert_eq!(nodes[0].group.as_deref(), Some("two.example"));
    assert!(nodes[0].selected);
    let hk = nodes
        .iter()
        .find(|node| node.label == "HK" && node.group.as_deref() == Some("example.com"))
        .unwrap()
        .id
        .clone();
    assert!(hk.starts_with("s2."), "{hk}");
    backend.switch_node(&hk).unwrap();
    assert_eq!(backend.state.selected_source().unwrap().id, "s2");
    let selected = backend.snapshot().selected_node.unwrap();
    assert_eq!(backend.node_name(&selected).as_deref(), Some("HK"));
    assert!(backend.switch_node("s9.missing").is_err());

    // Linked groups follow a rename.
    backend.rename_subscription("s1", "Two, B").unwrap();
    assert_eq!(backend.groups().last().unwrap().tag, "订阅·Two  B");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn node_edits_change_and_remove_nodes_until_the_subscription_is_updated() {
    let (mut backend, dir) = backend("node-edits");
    let two = format!("{LINK}\n{}", LINK.replace("11111#HK", "22222#JP"));
    backend.import("https://edit.example/sub", &two).unwrap();
    let nodes = backend.nodes();
    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().all(|node| node.editable));
    let (hk, jp) = (nodes[0].id.clone(), nodes[1].id.clone());

    let form = backend.node_form(&hk).unwrap();
    assert_eq!((form.server.as_str(), form.port), ("82.47.34.99", 11111));
    assert!(form.keep_reason.is_none());
    assert!(backend.edit_node(&hk, "香港", "hk.example", "0").is_err());
    let details = backend.node_details(&hk).unwrap();
    assert_eq!(
        (
            details.name.as_str(),
            details.server.as_str(),
            details.port,
            details.editable,
            details.keep
        ),
        ("HK", "82.47.34.99", 11111, true, None)
    );
    assert!(details
        .link
        .as_deref()
        .is_some_and(|link| link.starts_with("ss://")));
    assert!(details
        .qr
        .as_deref()
        .is_some_and(|qr| qr.len() >= 21 && qr[0].starts_with("#######.")));
    assert!(backend.node_details("no such node").is_err());
    backend
        .edit_node(&hk, "香港", "hk.example", "8443")
        .unwrap();
    assert_eq!(backend.nodes()[0].label, "香港");
    backend.switch_node(&hk).unwrap();
    let envelope = backend.envelope().unwrap();
    assert!(
        envelope.contains("hk.example") && envelope.contains("8443"),
        "{envelope}"
    );

    backend.remove_node(&jp).unwrap();
    assert_eq!(backend.nodes().len(), 1);
    assert!(backend.node_form(&hk).unwrap().keep_reason.is_some());
    assert_eq!(backend.node_details(&hk).unwrap().keep, Some("last"));
    assert!(backend.remove_node(&hk).is_err());

    // Edits survive a restart and go away with an update.
    let reopened = Backend::open(
        Store::new(dir.join("config")),
        Box::new(LocalSession::new(
            None,
            None,
            PathBuf::from("/usr/bin/anixops-net"),
        )),
    );
    assert_eq!(reopened.nodes().len(), 1);
    let id = backend.subscriptions()[0].id.clone();
    backend.finish_refresh(&id, Ok(two)).unwrap();
    assert_eq!(backend.nodes().len(), 2);
    assert_eq!(backend.nodes()[0].label, "HK");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn routed_nodes_its_groups_name_cannot_be_removed() {
    let (mut backend, dir) = backend("node-edits-routed");
    backend.import("https://example.com/sub", CLASH).unwrap();
    let hk = backend.nodes()[0].id.clone();
    assert!(backend.node_form(&hk).unwrap().keep_reason.is_some());
    assert!(backend.remove_node(&hk).is_err());
    backend.edit_node(&hk, "", "hk.example", "443").unwrap();
    let envelope = backend.envelope().unwrap();
    assert!(envelope.contains("hk.example"), "{envelope}");
    assert!(RuntimeConfig::from_json(envelope.as_bytes()).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn importing_selects_the_source_and_preferences_write_autostart() {
    let (mut backend, dir) = backend("import");
    assert!(backend.import(PASTED_LOCATION, "nothing useful").is_err());
    match backend.import(PASTED_LOCATION, LINK) {
        Ok(result) => {
            assert!(result.message.starts_with("Imported 1 of 1"));
            assert_eq!(backend.subscriptions().len(), 1);
            assert_eq!(backend.nodes().len(), 1);
            assert!(backend.nodes()[0].selected);
            assert!(backend.validate().is_ok());
            assert!(
                backend.refreshable_location().is_none(),
                "pasted links cannot be refetched"
            );
            let id = backend.subscriptions()[0].id.clone();
            assert!(backend.remove_subscription(&id).is_ok());
            assert!(backend.nodes().is_empty());
        }
        // Only when this build's engine lacks the node's cipher.
        Err(error) => assert!(error.contains("embedded engine")),
    }

    backend
        .save_preferences(&PreferencesInput {
            start_after_login: true,
            auto_connect: true,
            auto_subscription_refresh: Some(false),
            auto_recover_core: Some(false),
            auto_select_fastest_node: Some(true),
        })
        .unwrap();
    assert!(backend.snapshot().start_after_login);
    assert!(backend.auto_connect());
    let snapshot = backend.snapshot();
    assert!(!snapshot.auto_subscription_refresh);
    assert!(!snapshot.auto_recover_core);
    assert!(snapshot.auto_select_fastest_node);
    // A caller that sends only the two older fields leaves the three alone.
    backend
        .save_preferences(&PreferencesInput {
            start_after_login: true,
            auto_connect: true,
            auto_subscription_refresh: None,
            auto_recover_core: None,
            auto_select_fastest_node: None,
        })
        .unwrap();
    let snapshot = backend.snapshot();
    assert!(!snapshot.auto_subscription_refresh);
    assert!(snapshot.auto_select_fastest_node);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn logs_imports_and_failed_updates_without_url_queries() {
    let (mut backend, dir) = backend("logs");
    backend
        .import("https://a.example/sub?token=x", LINK)
        .unwrap();
    let id = backend.state.sources[0].id.clone();
    let _ = backend.finish_refresh(
        &id,
        Err("error sending request for url (https://a.example/sub?token=x)".to_string()),
    );
    let logs = backend.logs(false).unwrap();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].message, "Imported 1 of 1 nodes");
    assert_eq!(logs[1].level, LogLevel::Error);
    assert!(!logs[1].message.contains("token"));
    assert!(backend.logs(true).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_token_in_the_path_stays_out_of_the_log_the_state_and_the_notice() {
    let (mut backend, dir) = backend("logs-path-token");
    backend
        .import("https://a.example/link/SECRET?sub=3", LINK)
        .unwrap();
    let id = backend.state.sources[0].id.clone();
    let error = "error sending request for url (https://a.example/link/SECRET?sub=3)".to_string();
    let _ = backend.finish_refresh(&id, Err(error.clone()));
    let logs = backend.logs(false).unwrap();
    assert!(logs.iter().all(|entry| !entry.message.contains("SECRET")));
    let summary = &backend.subscriptions()[0];
    assert!(!summary
        .last_update_error
        .as_deref()
        .unwrap()
        .contains("SECRET"));
    let notice = backend.subscription_failed_notice(&id, &error).unwrap();
    assert!(!notice.body.contains("SECRET"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_name_with_a_link_after_chinese_text_updates_and_logs() {
    let (mut backend, dir) = backend("logs-multibyte");
    backend.import("https://a.example/sub", LINK).unwrap();
    let id = backend.state.sources[0].id.clone();
    backend.state.sources[0].name = Some("XX加速｜官网：https://xx.com".to_string());
    assert!(backend.finish_refresh(&id, Ok(LINK.to_string())).is_ok());
    let logs = backend.logs(false).unwrap();
    assert!(logs
        .iter()
        .any(|entry| entry.message.contains("官网：https://xx.com updated")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn keeps_notification_settings_and_notices_nothing_while_disconnected() {
    let (mut backend, dir) = backend("notifications");
    let settings = backend.notification_settings(None, "en").unwrap();
    assert!(settings.scripts && settings.connection && settings.subscriptions);
    assert_eq!(settings.language, "en");
    let off = NotificationSettings {
        scripts: false,
        ..settings
    };
    backend
        .notification_settings(Some(off.clone()), "")
        .unwrap();
    assert_eq!(
        NotificationSettings::load(&backend.notifications_path()),
        off
    );
    assert!(backend.take_notices().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn keeps_wifi_rules_and_connects_only_when_disconnected() {
    let (mut backend, dir) = backend("on-demand");
    assert!(!backend.on_demand_settings(None).unwrap().enabled);
    assert_eq!(backend.on_demand_action(Network::Cellular), None);
    let rules = OnDemandSettings {
        enabled: true,
        wifi: vec![on_demand::Rule {
            ssid: " Home ".to_string(),
            action: OnDemandAction::Disconnect,
        }],
        ..OnDemandSettings::default()
    };
    let saved = backend.on_demand_settings(Some(rules)).unwrap();
    assert_eq!(saved.wifi[0].ssid, "Home");
    assert_eq!(OnDemandSettings::load(&backend.on_demand_path()), saved);
    // Not connected: "Home" wants a disconnect, which there is nothing to do for; cellular connects once.
    assert_eq!(
        backend.on_demand_action(Network::Wifi(Some("Home".into()))),
        None
    );
    assert_eq!(
        backend.on_demand_action(Network::Cellular),
        Some(OnDemandAction::Connect)
    );
    assert_eq!(backend.on_demand_action(Network::Cellular), None);
    let refused = OnDemandSettings {
        wifi: vec![on_demand::Rule {
            ssid: String::new(),
            action: OnDemandAction::Connect,
        }],
        ..saved.clone()
    };
    assert!(backend.on_demand_settings(Some(refused)).is_err());
    assert_eq!(backend.on_demand_settings(None).unwrap(), saved);
    let _ = std::fs::remove_dir_all(dir);
}

const SUBSCRIPTION: &str = "https://sub.example/link";

#[test]
fn a_refresh_of_a_removed_subscription_writes_nothing_back() {
    let (mut backend, dir) = backend("refresh-removed");
    backend.import(SUBSCRIPTION, LINK).unwrap();
    let id = backend.subscriptions()[0].id.clone();
    // The download was under way when the subscription was removed.
    backend.remove_subscription(&id).unwrap();
    assert!(backend.finish_refresh(&id, Ok(LINK.to_string())).is_err());
    assert!(backend.subscriptions().is_empty());
    assert!(
        backend.store.read_source(&id).is_err(),
        "no cache is left behind"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failed_refresh_keeps_the_old_content_and_its_node_edits() {
    let (mut backend, dir) = backend("refresh-keeps-edits");
    backend.import(SUBSCRIPTION, LINK).unwrap();
    let id = backend.subscriptions()[0].id.clone();
    let node = backend.nodes()[0].id.clone();
    backend
        .edit_node(&node, "Mine", "82.47.34.99", "11111")
        .unwrap();
    let edits = backend.node_edits_path(&id);
    let edited = std::fs::read(&edits).unwrap();

    // Content that does not parse.
    assert!(backend
        .finish_refresh(&id, Ok("not a subscription".to_string()))
        .is_err());
    assert_eq!(std::fs::read(&edits).unwrap(), edited);

    // Content that parses but cannot be written: a folder stands where the cache goes.
    let cache = backend
        .store
        .dir()
        .join("sources")
        .join(format!("{id}.txt"));
    std::fs::remove_file(&cache).unwrap();
    std::fs::create_dir_all(cache.join("blocked")).unwrap();
    assert!(backend.finish_refresh(&id, Ok(LINK.to_string())).is_err());
    assert_eq!(std::fs::read(&edits).unwrap(), edited);

    // Once the new content is saved, the edits of the old one go.
    std::fs::remove_dir_all(&cache).unwrap();
    backend.finish_refresh(&id, Ok(LINK.to_string())).unwrap();
    assert_eq!(NodeEdits::load(&edits), NodeEdits::default());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_automatic_updates_wait_and_are_notified_once() {
    let (mut backend, dir) = backend("update-backoff");
    backend.import(SUBSCRIPTION, LINK).unwrap();
    let id = backend.subscriptions()[0].id.clone();
    backend.set_subscription_interval(&id, 1).unwrap();
    // Long overdue.
    backend.state.sources[0].last_success = Some(1000);
    assert_eq!(backend.due_sources().len(), 1);

    let _ = backend.finish_refresh(&id, Err("timed out".to_string()));
    assert_eq!(backend.state.sources[0].failures, 1);
    assert!(
        backend.due_sources().is_empty(),
        "the next one-minute check does not download again"
    );
    assert!(backend
        .subscription_failed_notice(&id, "timed out")
        .is_some());

    let _ = backend.finish_refresh(&id, Err("timed out".to_string()));
    assert_eq!(backend.state.sources[0].failures, 2);
    assert!(backend
        .subscription_failed_notice(&id, "timed out")
        .is_none());

    backend.finish_refresh(&id, Ok(LINK.to_string())).unwrap();
    assert_eq!(backend.state.sources[0].failures, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_save_that_fails_reaches_the_command() {
    let (mut backend, dir) = backend("save-fails");
    backend.import(SUBSCRIPTION, LINK).unwrap();
    let id = backend.subscriptions()[0].id.clone();
    backend.state_blocked = Some("blocked for the test".to_string());
    assert!(backend.rename_subscription(&id, "Other").is_err());
    assert!(backend.set_subscription_interval(&id, 6).is_err());
    assert!(backend.set_tun_mode(true).is_err());
    assert!(backend.last_error.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unreadable_settings_file_is_kept_and_its_numbers_skipped() {
    let dir = std::env::temp_dir().join(format!(
        "anixops-net-backend-unreadable-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let config = dir.join("config");
    let store = Store::new(config.clone());
    store.write_source("s1", "ss://old").unwrap();
    std::fs::write(config.join("state.json"), b"{ broken").unwrap();
    let mut backend = Backend::open(
        store,
        Box::new(LocalSession::new(
            None,
            None,
            PathBuf::from("/usr/bin/anixops-net"),
        )),
    );
    assert!(backend.last_error.as_deref().unwrap().contains("not valid"));
    let kept: Vec<_> = std::fs::read_dir(&config)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("state.unreadable-")
        })
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read(kept[0].path()).unwrap(), b"{ broken");

    backend.import(SUBSCRIPTION, LINK).unwrap();
    assert_eq!(backend.subscriptions()[0].id, "s2");
    assert_eq!(backend.store.read_source("s1").unwrap(), "ss://old");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn traffic_counted_before_a_quiet_minute_is_still_saved() {
    let (mut backend, dir) = backend("traffic-dirty");
    backend.traffic_unsaved = true;
    backend.traffic_saved_at = 0;
    // Nothing runs, so this round adds nothing; the earlier traffic is written all the same.
    backend.save_traffic();
    assert!(!backend.traffic_unsaved);
    assert!(backend.traffic_path().exists());

    // A write that fails keeps the mark and the old time, so the next round tries again.
    let path = backend.traffic_path();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(path.join("blocked")).unwrap();
    backend.traffic_unsaved = true;
    let before = backend.traffic_saved_at;
    backend.save_traffic();
    assert!(backend.traffic_unsaved);
    assert_eq!(backend.traffic_saved_at, before);
    let _ = std::fs::remove_dir_all(dir);
}

/// A user session whose window can come and go, recording what it was asked to put back.
#[cfg(target_os = "linux")]
struct WindowSession {
    window: std::sync::Arc<std::sync::atomic::AtomicBool>,
    restored: std::sync::Arc<std::sync::Mutex<Vec<system_proxy::ProxyBackup>>>,
}

#[cfg(target_os = "linux")]
impl UserSession for WindowSession {
    fn proxy_settings(&self) -> Option<&'static str> {
        self.window
            .load(std::sync::atomic::Ordering::SeqCst)
            .then_some("GNOME")
    }
    fn apply_proxy(&self, _port: u16) -> Result<system_proxy::ProxyBackup, String> {
        Ok(old_backup())
    }
    fn restore_proxy(&self, backup: &system_proxy::ProxyBackup) -> Result<(), String> {
        if !self.window.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("no window".to_string());
        }
        self.restored.lock().unwrap().push(backup.clone());
        Ok(())
    }
    fn starts_after_login(&self) -> bool {
        false
    }
    fn set_start_after_login(&self, _enabled: bool) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn old_backup() -> system_proxy::ProxyBackup {
    system_proxy::ProxyBackup {
        desktop: system_proxy::Desktop::Gnome,
        previous_mode: "manual".to_string(),
        previous_keys: Vec::new(),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_backup_left_by_an_earlier_run_is_put_back_when_the_first_window_arrives() {
    let dir = std::env::temp_dir().join(format!(
        "anixops-net-backend-pending-restore-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::new(dir.join("config"));
    let mut state = SavedState::default();
    state.proxy_backup = Some(old_backup());
    store.save(&state).unwrap();
    let window = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let restored = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // A service at boot: no window yet, so the backup cannot go back when the client opens.
    let mut backend = Backend::open(
        store.clone(),
        Box::new(WindowSession {
            window: window.clone(),
            restored: restored.clone(),
        }),
    );
    assert!(backend.proxy_restore_pending);
    assert!(restored.lock().unwrap().is_empty());

    // The engine is not running (auto-connect off); the window's arrival alone puts the settings back.
    window.store(true, std::sync::atomic::Ordering::SeqCst);
    backend.session_arrived();
    assert_eq!(*restored.lock().unwrap(), vec![old_backup()]);
    assert!(!backend.proxy_restore_pending);
    assert_eq!(store.load().unwrap().proxy_backup, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "linux")]
#[test]
fn a_proxy_whose_backup_cannot_be_saved_is_undone() {
    let (mut backend, dir) = backend("proxy-unsaved");
    let window = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let restored = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    backend.session = Arc::new(WindowSession {
        window,
        restored: restored.clone(),
    });
    backend.state_blocked = Some("blocked for the test".to_string());
    let error = backend.take_over_proxy(7890).unwrap_err();
    assert!(error.contains("was not changed"), "{error}");
    assert_eq!(*restored.lock().unwrap(), vec![old_backup()]);
    assert_eq!(backend.state.proxy_backup, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_winhttp_check_is_off_until_the_service_turns_it_on() {
    let (mut backend, dir) = backend("winhttp-off");
    assert_eq!(backend.winhttp_request(), None);
    let result = backend.restore_network_settings().unwrap();
    assert_eq!(result.code, Some("proxy.not_managed"));
    backend.watch_winhttp(Some(dir.join("old")));
    let (legacy, engine_running) = backend.winhttp_request().unwrap();
    assert_eq!(legacy, Some(dir.join("old")));
    assert!(!engine_running);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_reset_winhttp_proxy_is_told_once_a_window_is_there() {
    use winhttp_leftover::Outcome;

    let (mut backend, dir) = backend("winhttp-notice");
    let reset = Outcome::Reset {
        from: "127.0.0.1:7890".to_string(),
    };
    // At the service's start no window is connected: the notice waits for the first one.
    backend
        .winhttp_settled(Ok(Some(reset.clone())), true)
        .unwrap();
    assert!(backend.take_notices().is_empty());
    backend.session_arrived();
    let notices = backend.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].body.contains("127.0.0.1:7890"));
    assert!(backend.take_notices().is_empty());

    // With a window there, it is told at once; "restore network settings" answers for itself and tells nothing.
    backend
        .winhttp_settled(Ok(Some(reset.clone())), true)
        .unwrap();
    assert_eq!(backend.take_notices().len(), 1);
    backend.winhttp_settled(Ok(Some(reset)), false).unwrap();
    backend.winhttp_settled(Ok(None), true).unwrap();
    assert!(backend.winhttp_settled(Err("x".to_string()), true).is_err());
    assert!(backend.take_notices().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
