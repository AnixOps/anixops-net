use super::super::tests::{backend, saved_mesh_network};
use super::*;

pub(super) fn reply(state: &str) -> Value {
    let mut answer = json!({"capabilities":{
        "mesh":false, "mesh_commands":[], "mesh_features":[],
        "mesh_local_proxy":true,
        "mesh_local_proxy_features":["mesh_region_info","future"],
        "mesh_adapter":{"state":state}
    }});
    if state == "failed" {
        answer["capabilities"]["mesh_adapter"]["error_code"] = json!("permission_denied");
    }
    answer
}

#[test]
fn staging_features_do_not_enable_runtime_commands() {
    let mut answer = reply("idle");
    let caps = Capabilities::parse(&answer).unwrap();
    assert!(caps.can_stage(&["mesh_region_info"]));
    assert!(!caps.can_stage(&["future"]));
    assert!(!caps.allows("mesh_status"));
    assert!(caps.live_capabilities(&Value::Null).is_none());
    answer["capabilities"]["mesh_local_proxy_features"] = json!([]);
    let caps = Capabilities::parse(&answer).unwrap();
    assert!(!caps.can_stage(&["mesh_region_info"]));
    assert!(caps.can_stage(&[]));
}

#[test]
fn old_refused_and_inconsistent_replies_grant_nothing() {
    let old = json!({"capabilities":{"mesh":false,"mesh_commands":[],"mesh_features":[]}});
    assert!(Capabilities::parse(&old).is_none());
    assert!(Capabilities::parse(&reply("future")).is_none());
    assert!(Capabilities::parse(&reply("ready")).is_none());
    let mut answer = reply("starting");
    answer["capabilities"]["mesh_local_proxy"] = json!(false);
    assert!(Capabilities::parse(&answer).is_none());
    answer["capabilities"]["mesh_local_proxy"] = json!(true);
    answer["capabilities"]["mesh_commands"] = json!(["mesh_status"]);
    assert!(Capabilities::parse(&answer).is_none());
    answer["capabilities"]["mesh"] = json!(true);
    assert!(Capabilities::parse(&answer).is_none());
    answer["capabilities"]["mesh_adapter"]["state"] = json!("ready");
    assert!(Capabilities::parse(&answer).is_none());
    answer["capabilities"]["mesh_commands"] = json!(["mesh_status", "mesh_leave"]);
    let caps = Capabilities::parse(&answer).unwrap();
    assert!(caps.allows("mesh_status"));
    assert!(caps.allows("mesh_leave"));
    assert!(!caps.allows("mesh_set_paths"));
    assert!(!live_status(&json!({"available":false})));
    assert!(!live_status(&json!({"ok":false})));
    assert!(live_status(
        &json!({"network":{"id":"orchard","state":"joined"}})
    ));
    answer["ok"] = json!(false);
    assert!(Capabilities::parse(&answer).is_none());
    answer["ok"] = json!(true);
    answer["capabilities"]["mesh_commands"] = json!(["mesh_status", "mesh_leave", 1]);
    assert!(Capabilities::parse(&answer).is_none());
}

#[test]
fn region_actions_require_their_own_proxy_command() {
    let mut answer = reply("ready");
    answer["capabilities"]["mesh"] = json!(true);
    answer["capabilities"]["mesh_features"] =
        json!(["mesh_region_requests", "mesh_region_request_state"]);
    let request = "mesh_request_region";
    let withdraw = "mesh_withdraw_region_request";
    for commands in [
        vec!["mesh_status", "mesh_leave"],
        vec!["mesh_status", "mesh_leave", request],
        vec!["mesh_status", "mesh_leave", withdraw],
        vec!["mesh_status", "mesh_leave", request, withdraw],
    ] {
        answer["capabilities"]["mesh_commands"] = json!(commands);
        let caps = Capabilities::parse(&answer).unwrap();
        let mut status = json!({
            "network":{"id":"orchard","state":"joined"}, "self":{"region":"east"},
            "regions":[{"code":"east","local":true},{"code":"west"}]
        });
        let panel = |status: &Value| {
            let live = caps.live_capabilities(status).unwrap();
            client_view::mesh::region_with_capabilities(status, Some(&live))
        };
        assert_eq!(panel(&status)["canRequest"], commands.contains(&request));
        status["self"]["regionRequest"] = json!({"state":"pending","region":"west"});
        assert_eq!(panel(&status)["canWithdraw"], commands.contains(&withdraw));
    }
}

#[test]
fn a_failed_adapter_preserves_intent_and_saved_configuration_errors() {
    let mut answer = reply("failed");
    answer["capabilities"]["mesh_adapter"]["error_code"] = json!("policy_override");
    let caps = Capabilities::parse(&answer).unwrap();
    let mut saved = [mesh::SavedNetwork {
        name: "orchard".into(),
        joined: false,
        config: json!({"node":{"address":"192.0.2.3"}}),
    }];
    assert!(caps.pending_status(&saved).get("meshAdapter").is_none());
    saved[0].joined = true;
    let status = caps.pending_status(&saved);
    assert_eq!(status["network"]["state"], "joining");
    assert_eq!(status["network"]["engineRunning"], false);
    let shown = client_view::mesh_adapter::display(&status);
    assert_eq!(shown["reason"], "policy_override");
    assert_eq!(shown["canRetry"], true);
    saved[0].config = json!({});
    let status = caps.pending_status(&saved);
    assert_eq!(status["network"]["failure"]["code"], "address_missing");
    assert!(caps.live_capabilities(&Value::Null).is_none());
}

fn empty() -> Settings {
    Settings::plan(&[], &[], &[]).unwrap()
}

#[test]
fn no_dns_without_domains_and_no_partial_plan() {
    let servers = ["192.0.2.9".into()];
    assert_eq!(Settings::plan(&[], &[], &servers), Ok(empty()));
    let domains = ["orchard.invalid".into()];
    assert_eq!(Settings::plan(&[], &domains, &servers), Err("dns_failed"));
    for route in ["192.0.2.0/0", "2001:db8::/0", "203.0.113.0/24"] {
        let result = Settings::plan(&[route.into()], &[], &[]);
        assert_eq!(result, Err("route_failed"));
    }
}

pub(super) fn applied() -> Applied {
    Applied {
        protected: true,
        adapter: true,
        inbound: true,
        routes: true,
        dns: None,
        dns_verified: true,
    }
}

#[test]
fn policy_override_and_incomplete_protection_prevent_commit() {
    let mut checks = applied();
    checks.protected = false;
    assert_eq!(checks.check(false), Err("firewall_failed"));
    checks.protected = true;
    checks.adapter = false;
    assert_eq!(checks.check(false), Err("adapter_unavailable"));
    checks.adapter = true;
    checks.inbound = false;
    assert_eq!(checks.check(false), Err("firewall_failed"));
    checks.inbound = true;
    checks.routes = false;
    assert_eq!(checks.check(false), Err("route_failed"));
    checks.routes = true;
    checks.dns = Some(mesh_dns::Applied {
        policy_override: true,
    });
    assert_eq!(checks.check(true), Err("policy_override"));
    checks.dns = Some(mesh_dns::Applied {
        policy_override: false,
    });
    checks.dns_verified = false;
    assert_eq!(checks.check(true), Err("dns_failed"));
    checks.dns_verified = true;
    assert_eq!(checks.check(true), Ok(()));
    assert_eq!(checks.check(false), Err("dns_failed"));
}

pub(super) fn proxy(label: &str) -> (Backend, std::path::PathBuf) {
    let (mut backend, dir) = unregistered_proxy(label);
    backend.enable_mesh_proxy_host();
    (backend, dir)
}

pub(super) fn unregistered_proxy(label: &str) -> (Backend, std::path::PathBuf) {
    let (mut backend, dir) = backend(label);
    backend.set_direct_egress(true).unwrap();
    backend.state.listen_port = 0;
    backend.connect().unwrap();
    (backend, dir)
}

pub(super) fn ready() -> Capabilities {
    Capabilities::parse(&ready_reply()).unwrap()
}

pub(super) fn ready_reply() -> Value {
    let mut answer = reply("ready");
    answer["capabilities"]["mesh"] = json!(true);
    answer["capabilities"]["mesh_commands"] = json!([
        "mesh_status",
        "mesh_leave",
        "mesh_save_network",
        "mesh_join"
    ]);
    answer
}

fn without_leave() -> Capabilities {
    let mut caps = ready();
    caps.mesh_commands.retain(|cmd| cmd != "mesh_leave");
    caps
}

#[test]
fn initial_join_stages_until_ready_and_replays_once() {
    let (mut backend, dir) = proxy("stage-join");
    saved_mesh_network(&backend, "orchard");
    let now = Instant::now();
    for state in ["idle", "starting", "failed"] {
        let caps = Capabilities::parse(&reply(state)).unwrap();
        let adapter = Some(&caps);
        backend
            .set_mesh_joined_with_adapter("orchard", false, adapter)
            .unwrap();
        let answer = backend
            .set_mesh_joined_with_adapter("orchard", true, adapter)
            .unwrap();
        assert_eq!(answer["ok"], true);
        assert!(mesh::load(backend.store.dir()).unwrap()[0].joined);
        assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "orchard");
        backend.apply_staged_join(&caps, now, |_, _| unreachable!());
        backend.apply_staged_join(&ready(), now, |_, _| unreachable!());
        confirm(&mut backend, "orchard");
        let mut limited = ready();
        limited.mesh_commands.retain(|cmd| cmd != "mesh_join");
        backend.apply_staged_join(&limited, now, |_, _| unreachable!());
        let mut calls = Vec::new();
        backend.apply_staged_join(&ready(), now, |_, request| {
            calls.push(request["cmd"].as_str().unwrap().to_owned());
            if request["cmd"] == "mesh_join" {
                assert_eq!(request["network"], "orchard");
            } else {
                assert_eq!(request["config"]["network"]["name"], "orchard");
            }
            Ok(json!({"ok":true}))
        });
        assert_eq!(calls, ["mesh_save_network", "mesh_join"]);
        backend.apply_staged_join(&ready(), now, |_, _| unreachable!());
    }
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn attempt(backend: &mut Backend, name: &str) -> Attempt {
    let staged = backend.prepare_staged_join().unwrap().unwrap();
    assert_eq!(staged.network().name, name);
    let prepared = staged.plan(&[], &[], &[]).unwrap();
    backend
        .pending_mesh_join(name)
        .begin(prepared, Instant::now())
        .unwrap()
}

fn stale(backend: &mut Backend, name: &str, old: &Attempt) {
    let pending = backend.pending_mesh_join(name);
    let result = pending.finish(old, Ok(&applied()), Instant::now(), || unreachable!());
    assert!(result.is_none());
}

pub(super) fn confirm(backend: &mut Backend, name: &str) {
    let candidate = attempt(backend, name);
    let pending = backend.pending_mesh_join(name);
    let result = pending.finish(&candidate, Ok(&applied()), Instant::now(), || Ok(()));
    assert_eq!(result, Some(Ok(())));
}

#[test]
fn activity_commands_cannot_bypass_proxy_coordination() {
    let (mut backend, dir) = proxy("proxy-activity");
    let mut caps = ready();
    caps.mesh_commands.push("mesh_join_credential".into());
    for command in ["mesh_join", "mesh_join_credential", "mesh_leave"] {
        assert!(membership_command(Some(command)));
        let request = json!({"cmd":command,"network":"orchard"});
        assert!(crate::backend::engine::activity_request(&request).is_ok());
        assert!(caps.allows(command));
        let answer = caps.dispatch(&request, |r| backend.engine.control(r));
        assert_eq!(answer.unwrap(), unsupported());
        assert_eq!(backend.runtime_control(&request).unwrap(), unsupported());
    }
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn begin_and_commit_require_the_current_saved_join() {
    let (mut backend, dir) = proxy("proxy-live-snapshot");
    let now = Instant::now();
    saved_mesh_network(&backend, "orchard");
    let saved = mesh::load(backend.store.dir()).unwrap();
    let unbound = Prepared {
        settings: empty(),
        token: Weak::new(),
    };
    let pending = backend.pending_mesh_join("orchard");
    assert!(pending.begin(unbound, now).is_none());
    let staged = backend.prepare_staged_join().unwrap().unwrap();
    mesh::store(backend.store.dir(), &[]).unwrap();
    let pending = backend.pending_mesh_join("orchard");
    let settings = staged.plan(&[], &[], &[]).unwrap();
    assert!(pending.begin(settings, now).is_none());
    for change in ["replace", "leave", "rename", "remove"] {
        mesh::store(backend.store.dir(), &saved).unwrap();
        let old = attempt(&mut backend, "orchard");
        let mut changed = saved.clone();
        match change {
            "replace" => changed[0].config["node"]["address"] = json!("192.0.2.6"),
            "leave" => changed[0].joined = false,
            "rename" => changed[0].name = "grove".into(),
            _ => changed.clear(),
        }
        mesh::store(backend.store.dir(), &changed).unwrap();
        stale(&mut backend, "orchard", &old);
        mesh::store(backend.store.dir(), &saved).unwrap();
        stale(&mut backend, "orchard", &old);
        backend.apply_staged_join(&ready(), now, |_, _| unreachable!());
    }
    confirm(&mut backend, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn switching(label: &str) -> (Backend, std::path::PathBuf, Capabilities) {
    let (mut backend, dir) = proxy(label);
    saved_mesh_network(&backend, "grove");
    saved_mesh_network(&backend, "orchard");
    let caps = ready();
    let selected = backend.set_mesh_joined_with_adapter("grove", true, Some(&caps));
    assert_eq!(selected.unwrap()["ok"], true);
    (backend, dir, caps)
}

#[test]
fn cancelling_or_removing_the_target_keeps_the_original_leave() {
    for action in ["cancel", "remove"] {
        let (mut backend, dir, caps) = switching(action);
        let candidate = attempt(&mut backend, "grove");
        let answer = if action == "remove" {
            backend.remove_mesh_network_with_adapter("grove", Some(&ready()))
        } else {
            backend.set_mesh_joined_with_adapter("grove", false, Some(&ready()))
        };
        assert_eq!(answer.unwrap()["ok"], true);
        stale(&mut backend, "grove", &candidate);
        let saved = mesh::load(backend.store.dir()).unwrap();
        assert!(saved.iter().all(|n| !n.joined));
        assert_eq!(saved.iter().any(|n| n.name == "grove"), action == "cancel");
        assert!(backend.load_staged_join().unwrap().is_none());
        let now = Instant::now();
        let mut calls = 0;
        let mut leave = |_: &super::super::Engine, request: &Value| {
            assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
            calls += 1;
            Ok(json!({"ok":calls == 2}))
        };
        backend.apply_staged_join(&caps, now, &mut leave);
        backend.apply_staged_join(&caps, now, |_, _| unreachable!());
        let later = now + mesh_dns::retry_wait(0);
        backend.apply_staged_join(&caps, later, &mut leave);
        assert_eq!(calls, 2);
        backend.apply_staged_join(&caps, later, |_, _| unreachable!());
        backend.engine.stop();
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn restart_reconciles_leave_before_the_new_candidate_is_confirmed() {
    let (mut backend, dir, caps) = switching("proxy-switch-restart");
    confirm(&mut backend, "grove");
    let envelope = crate::backend::engine::direct_envelope();
    backend.engine.start(&envelope, "direct", 0).unwrap();
    let now = Instant::now();
    backend.apply_staged_join(&without_leave(), now, |_, _| unreachable!());
    let later = now + mesh_dns::retry_wait(0);
    let mut left = false;
    backend.apply_staged_join(&caps, later, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        left = true;
        Ok(json!({"ok":false,"error":{"code":"not_found"}}))
    });
    assert!(left);
    backend.apply_staged_join(&caps, later, |_, _| unreachable!());
    confirm(&mut backend, "grove");
    let mut joined = false;
    backend.apply_staged_join(&caps, later, |_, request| {
        assert_ne!(request["cmd"], "mesh_leave");
        if request["cmd"] == "mesh_join" {
            assert_eq!(request["network"], "grove");
            joined = true;
        }
        Ok(json!({"ok":true}))
    });
    assert!(joined);
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reselecting_the_original_network_revokes_the_queued_leave() {
    let (mut backend, dir, caps) = switching("proxy-switch-back");
    let candidate = attempt(&mut backend, "grove");
    let original = backend.set_mesh_joined_with_adapter("orchard", true, Some(&caps));
    assert_eq!(original.unwrap()["ok"], true);
    stale(&mut backend, "grove", &candidate);
    let now = Instant::now();
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    confirm(&mut backend, "orchard");
    backend.apply_staged_join(&caps, now, |_, request| {
        assert_ne!(request["cmd"], "mesh_leave");
        Ok(json!({"ok":true}))
    });
    assert!(backend.load_staged_join().unwrap().is_none());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn changing_the_saved_intent_during_replay_prevents_join() {
    let (mut backend, dir) = proxy("proxy-replay-change");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let path = backend.store.dir().to_owned();
    let mut saved = mesh::load(&path).unwrap();
    let now = Instant::now();
    backend.apply_staged_join(&ready(), now, |_, request| {
        assert_eq!(request["cmd"], "mesh_save_network");
        saved[0].joined = false;
        mesh::store(&path, &saved).unwrap();
        Ok(json!({"ok":true}))
    });
    assert!(!saved[0].joined);
    assert!(backend.mesh_join_cleanup_pending("orchard"));
    saved[0].joined = true;
    mesh::store(&path, &saved).unwrap();
    let later = now + mesh_dns::retry_wait(0);
    let mut left = false;
    backend.apply_staged_join(&ready(), later, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        left = true;
        Ok(json!({"ok":true}))
    });
    assert!(left);
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    confirm(&mut backend, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn late_join_success_also_requires_cleanup() {
    let (mut backend, dir) = proxy("proxy-late-join");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let path = backend.store.dir().to_owned();
    let mut saved = mesh::load(&path).unwrap();
    let now = Instant::now();
    let mut caps = ready();
    caps.mesh_commands.retain(|cmd| cmd != "mesh_save_network");
    backend.apply_staged_join(&caps, now, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_join","network":"orchard"}));
        saved[0].config["node"]["address"] = json!("192.0.2.8/24");
        mesh::store(&path, &saved).unwrap();
        Ok(json!({"ok":true}))
    });
    assert!(backend.mesh_join_cleanup_pending("orchard"));
    let later = now + mesh_dns::retry_wait(0);
    backend.apply_staged_join(&caps, later, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        Ok(json!({"ok":true}))
    });
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    assert!(mesh::load(&path).unwrap() == saved);
    confirm(&mut backend, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn handover_to_a_joining_runtime_ends_local_cancellation() {
    let (mut backend, dir, _) = switching("proxy-handover");
    backend.engine.mesh_proxy.mark_join_sent();
    backend.engine.mesh_proxy.restart();
    assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "grove");
    let cancel = backend.set_mesh_joined_with_adapter("grove", false, Some(&without_leave()));
    assert_eq!(cancel.unwrap(), unsupported());
    assert!(backend.load_staged_join().unwrap().is_some());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn switching_again_after_leave_does_not_leave_an_unsent_target() {
    let (mut backend, dir, caps) = switching("proxy-switch-twice");
    let now = Instant::now();
    let mut calls = 0;
    backend.apply_staged_join(&caps, now, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        calls += 1;
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls, 1);
    let mut config = backend.load_staged_join().unwrap().unwrap().config;
    config["network"]["name"] = json!("meadow");
    let starting = Capabilities::parse(&reply("starting")).unwrap();
    let answer = backend.save_mesh_network_with_adapter(config, Some(&starting));
    assert_eq!(answer.unwrap()["ok"], true);
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    confirm(&mut backend, "meadow");
    backend.apply_staged_join(&ready(), now, |_, request| {
        assert_ne!(request["cmd"], "mesh_leave");
        Ok(json!({"ok":true}))
    });
    assert!(backend.load_staged_join().unwrap().is_none());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn missing_capabilities_preserve_departure_and_staged_replacement() {
    let (mut backend, dir) = proxy("proxy-query-failure");
    saved_mesh_network(&backend, "orchard");
    let mut config = mesh::load(backend.store.dir()).unwrap().remove(0).config;
    config["network"]["name"] = json!("grove");
    let answer = backend.save_mesh_network_with_adapter(config, None);
    assert_eq!(answer.unwrap(), unsupported());
    let now = Instant::now();
    backend.apply_staged_join(&without_leave(), now, |_, _| unreachable!());
    confirm(&mut backend, "grove");
    let caps = ready();
    let mut calls = Vec::new();
    let later = now + mesh_dns::retry_wait(0);
    backend.apply_staged_join(&caps, later, |_, request| {
        calls.push(request["cmd"].as_str().unwrap().to_owned());
        if request["cmd"] == "mesh_leave" {
            assert_eq!(request["network"], "orchard");
        }
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls, ["mesh_leave", "mesh_save_network", "mesh_join"]);
    let remove = backend.remove_mesh_network_with_adapter("grove", None);
    assert_eq!(remove.unwrap(), unsupported());
    backend.apply_staged_join(&caps, later, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"grove"}));
        calls.push("removed".into());
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls.len(), 4);
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unsent_switch_needs_no_second_leave_grant() {
    let (mut backend, dir, caps) = switching("proxy-preflight");
    let mut config = backend.load_staged_join().unwrap().unwrap().config;
    config["network"]["name"] = json!("meadow");
    let answer = backend.save_mesh_network_with_adapter(config, Some(&without_leave()));
    assert_eq!(answer.unwrap()["ok"], true);
    let mut left = false;
    backend.apply_staged_join(&caps, Instant::now(), |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        left = true;
        Ok(json!({"ok":true}))
    });
    assert!(left);
    confirm(&mut backend, "meadow");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn invalid_status_never_grants_ready_or_commands() {
    let caps = ready();
    for status in [
        json!({}),
        json!({"error":{"code":"unsupported"}}),
        json!({"network":{}}),
        json!({"network":{"id":"orchard"}}),
        json!({"network":{"state":"joined"}}),
        json!({"network":{"id":" ","state":"joined"}}),
        json!({"network":{"id":"orchard","state":"unknown"}}),
        json!({"network":{"id":"orchard","state":"joining","engineRunning":false}}),
        json!({"network":{"id":"orchard","state":"joined"},"error":"failed"}),
        json!({"meshAdapter":{"state":"ready"},"available":false}),
    ] {
        let shown = caps.attach_live(status);
        assert!(shown.get("meshAdapter").is_none());
        assert!(caps.live_capabilities(&shown).is_none());
    }
    let status = caps.attach_live(json!({"network":{"id":"orchard","state":"partial"}}));
    assert_eq!(status["meshAdapter"]["state"], "ready");
    assert!(caps.live_capabilities(&status).is_some());
}

#[test]
fn every_proxy_command_needs_an_explicit_grant() {
    let mut caps = ready();
    caps.mesh_commands = vec!["mesh_status".into()];
    for command in [
        "mesh_save_network",
        "mesh_join",
        "mesh_leave",
        "mesh_remove_network",
    ] {
        let request = json!({"cmd":command});
        let result = caps.dispatch(&request, |_| unreachable!()).unwrap();
        assert_eq!(result, unsupported());
        caps.mesh_commands.push(command.into());
        let echo = caps.dispatch(&request, |value| Ok(value.clone())).unwrap();
        assert_eq!(echo, request);
    }
}

#[test]
fn missing_command_blocks_ready_edits_before_writing() {
    let (mut backend, dir) = proxy("proxy-command-table");
    saved_mesh_network(&backend, "orchard");
    saved_mesh_network(&backend, "grove");
    let original = mesh::load(backend.store.dir()).unwrap();
    let mut config = original[1].config.clone();
    config["node"]["address"] = json!("192.0.2.7");
    let mut caps = ready();
    caps.mesh_commands.retain(|cmd| cmd != "mesh_save_network");
    let save = backend.save_mesh_network_with_adapter(config.clone(), Some(&caps));
    assert_eq!(save.unwrap(), unsupported());
    let caps = without_leave();
    let leave = backend.set_mesh_joined_with_adapter("grove", false, Some(&caps));
    assert_eq!(leave.unwrap(), unsupported());
    let remove = backend.remove_mesh_network_with_adapter("grove", Some(&caps));
    assert_eq!(remove.unwrap(), unsupported());
    let switch = backend.set_mesh_joined_with_adapter("orchard", true, Some(&caps));
    assert_eq!(switch.unwrap(), unsupported());
    config["network"]["name"] = json!("orchard");
    let save = backend.save_mesh_network_with_adapter(config, Some(&caps));
    assert_eq!(save.unwrap(), unsupported());
    assert!(mesh::load(backend.store.dir()).unwrap() == original);
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn switch_rechecks_implicit_leave_before_replay() {
    let (mut backend, dir) = proxy("proxy-switch");
    saved_mesh_network(&backend, "orchard");
    saved_mesh_network(&backend, "grove");
    let caps = ready();
    let selected = backend.set_mesh_joined_with_adapter("orchard", true, Some(&caps));
    assert_eq!(selected.unwrap()["ok"], true);
    confirm(&mut backend, "orchard");
    let now = Instant::now();
    backend.apply_staged_join(&without_leave(), now, |_, _| unreachable!());
    let later = now + mesh_dns::retry_wait(0);
    let mut calls = Vec::new();
    backend.apply_staged_join(&caps, later, |_, request| {
        calls.push(request["cmd"].as_str().unwrap().to_owned());
        if request["cmd"] == "mesh_leave" {
            assert_eq!(request["network"], "grove");
        }
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls, ["mesh_leave", "mesh_save_network", "mesh_join"]);
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn replacement_needs_its_own_successful_confirmation() {
    let (mut backend, dir) = proxy("proxy-confirm-replacement");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let mut config = backend.load_staged_join().unwrap().unwrap().config;
    config["node"]["address"] = json!("192.0.2.8");
    let caps = ready();
    let saved = backend.save_mesh_network_with_adapter(config, Some(&caps));
    assert_eq!(saved.unwrap()["ok"], true);
    let now = Instant::now();
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    let candidate = attempt(&mut backend, "orchard");
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    let pending = backend.pending_mesh_join("orchard");
    let checks = applied();
    let failure = pending.finish(&candidate, Ok(&checks), now, || Err("route_failed"));
    assert_eq!(failure, Some(Err("route_failed")));
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    backend.pending_mesh_join("orchard").cancel();
    confirm(&mut backend, "orchard");
    let mut changed = mesh::load(backend.store.dir()).unwrap();
    changed[0].config["node"]["address"] = json!("192.0.2.9");
    mesh::store(backend.store.dir(), &changed).unwrap();
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    confirm(&mut backend, "orchard");
    let mut calls = 0;
    backend.apply_staged_join(&caps, now, |_, request| {
        if request["cmd"] == "mesh_save_network" {
            assert_eq!(request["config"]["node"]["address"], "192.0.2.9");
        }
        calls += 1;
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls, 2);
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn persisted_replacement_implicit_leave_and_removal_revoke_attempts() {
    let (mut backend, dir) = proxy("replace-join");
    saved_mesh_network(&backend, "orchard");
    let mut config = mesh::load(backend.store.dir()).unwrap().remove(0).config;
    let old = attempt(&mut backend, "orchard");
    assert!(backend.save_mesh_network(Value::Null).is_err());
    assert!(backend.pending_mesh_join("orchard").current.is_some());
    config["node"]["address"] = json!("192.0.2.7");
    let caps = Capabilities::parse(&reply("starting")).unwrap();
    let adapter = Some(&caps);
    backend
        .save_mesh_network_with_adapter(config.clone(), adapter)
        .unwrap();
    stale(&mut backend, "orchard", &old);
    let replaced = attempt(&mut backend, "orchard");
    config["network"]["name"] = json!("grove");
    backend
        .save_mesh_network_with_adapter(config, adapter)
        .unwrap();
    stale(&mut backend, "orchard", &replaced);
    assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "grove");
    let replaced = attempt(&mut backend, "grove");
    // 旧代理拒绝命令，已写盘的替换和删除仍应作废旧候选。
    let config = backend.load_staged_join().unwrap().unwrap().config;
    let answer = backend.save_mesh_network(config).unwrap();
    assert_eq!(answer["ok"], false);
    stale(&mut backend, "grove", &replaced);
    let envelope = crate::backend::engine::direct_envelope();
    backend.engine.start(&envelope, "direct", 0).unwrap();
    let removed = attempt(&mut backend, "grove");
    let answer = backend.remove_mesh_network("grove").unwrap();
    assert_eq!(answer["ok"], false);
    stale(&mut backend, "grove", &removed);
    assert!(backend.load_staged_join().unwrap().is_none());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stop_and_restart_revoke_receipts_and_restore_only_saved_intent() {
    let (mut backend, dir) = proxy("restart-join");
    saved_mesh_network(&backend, "orchard");
    let saved = backend.load_staged_join().unwrap().unwrap();
    let before_stop = attempt(&mut backend, "orchard");
    backend.engine.stop();
    stale(&mut backend, "orchard", &before_stop);
    // 两次启动均只加载代理配置，组网候选须从原保存记录恢复。
    let envelope = crate::backend::engine::direct_envelope();
    backend.engine.start(&envelope, "direct", 0).unwrap();
    assert!(backend.load_staged_join().unwrap().unwrap() == saved);
    let before_restart = attempt(&mut backend, "orchard");
    backend.engine.start(&envelope, "direct", 0).unwrap();
    assert!(before_restart.generation.upgrade().is_none());
    let staged = backend.load_staged_join().unwrap().unwrap();
    assert_eq!(staged.name, "orchard");
    assert!(staged == saved);
    let fresh = attempt(&mut backend, "orchard");
    stale(&mut backend, "orchard", &before_restart);
    let pending = backend.pending_mesh_join("orchard");
    let result = pending.finish(&fresh, Ok(&applied()), Instant::now(), || Ok(()));
    assert_eq!(result, Some(Ok(())));
    let mut caps = ready();
    caps.mesh_commands.retain(|cmd| cmd != "mesh_save_network");
    let now = Instant::now();
    backend.apply_staged_join(&caps, now, |_, request| {
        assert_eq!(request["cmd"], "mesh_join");
        Ok(json!({"ok":false}))
    });
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    let later = now + mesh_dns::retry_wait(0);
    let mut commands = Vec::new();
    backend.apply_staged_join(&caps, later, |_, request| {
        assert_eq!(request["network"], "orchard");
        commands.push(request["cmd"].as_str().unwrap().to_owned());
        Ok(json!({"ok":true}))
    });
    assert_eq!(commands, ["mesh_leave", "mesh_join"]);
    assert!(backend.load_staged_join().unwrap().is_none());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_current_attempt_commits_once_and_failures_back_off() {
    let (mut backend, dir) = proxy("attempt-backoff");
    saved_mesh_network(&backend, "orchard");
    let plan = |s: &StagedJoin| s.plan(&[], &[], &[]).unwrap();
    let staged = backend.prepare_staged_join().unwrap().unwrap();
    let pending = backend.pending_mesh_join("orchard");
    let now = Instant::now();
    let first = pending.begin(plan(&staged), now).unwrap();
    assert!(pending.begin(plan(&staged), now).is_none());
    pending.cancel();
    let next = backend.prepare_staged_join().unwrap().unwrap();
    let pending = backend.pending_mesh_join("orchard");
    assert!(pending.begin(plan(&staged), now).is_none());
    let second = pending.begin(plan(&next), now).unwrap();
    let checks = applied();
    let stale = pending.finish(&first, Ok(&checks), now, || unreachable!());
    assert!(stale.is_none());
    let denied = Err("permission_denied");
    let failure = pending.finish(&second, denied, now, || unreachable!());
    assert_eq!(failure, Some(Err("permission_denied")));
    let retry = backend.prepare_staged_join().unwrap().unwrap();
    let pending = backend.pending_mesh_join("orchard");
    assert!(pending.begin(plan(&retry), now).is_none());
    let later = now + mesh_dns::retry_wait(0);
    assert!(pending.begin(plan(&next), later).is_none());
    let third = pending.begin(plan(&retry), later).unwrap();
    let success = pending.finish(&third, Ok(&checks), later, || Ok(()));
    assert_eq!(success, Some(Ok(())));
    let repeated = pending.finish(&third, Ok(&checks), later, || unreachable!());
    assert!(repeated.is_none());
    assert!(pending.begin(plan(&retry), later).is_none());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}
