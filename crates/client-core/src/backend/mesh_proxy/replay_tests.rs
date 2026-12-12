use super::super::tests::saved_mesh_network;
use super::tests::{applied, attempt, confirm, proxy, ready, reply};
use super::*;

#[test]
fn cancelling_first_join_before_replay_needs_no_live_leave() {
    let (mut backend, dir) = proxy("proxy-unsent-first-join");
    saved_mesh_network(&backend, "orchard");
    mesh::set_joined(backend.store.dir(), "orchard", false, |_| None).unwrap();
    let caps = ready();
    let joined = backend.set_mesh_joined_with_adapter("orchard", true, Some(&caps));
    assert_eq!(joined.unwrap()["ok"], true);
    let candidate = attempt(&mut backend, "orchard");
    let cancelled = backend.set_mesh_joined_with_adapter("orchard", false, Some(&caps));
    assert_eq!(cancelled.unwrap()["ok"], true);
    assert!(!mesh::load(backend.store.dir()).unwrap()[0].joined);
    let now = Instant::now();
    let pending = backend.pending_mesh_join("orchard");
    let result = pending.finish(&candidate, Ok(&applied()), now, || unreachable!());
    assert!(result.is_none());
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_late_save_success_requires_leave_even_without_an_explicit_join() {
    let (mut backend, dir) = proxy("proxy-late-save");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let path = backend.store.dir().to_owned();
    let now = Instant::now();
    backend.apply_staged_join(&ready(), now, |_, request| {
        assert_eq!(request["cmd"], "mesh_save_network");
        assert!(mesh::set_joined(&path, "orchard", false, |_| None).is_ok());
        Ok(json!({"ok":true}))
    });
    assert!(backend.mesh_join_cleanup_pending("orchard"));
    let mut left = false;
    let later = now + mesh_dns::retry_wait(0);
    backend.apply_staged_join(&ready(), later, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        left = true;
        Ok(json!({"ok":true}))
    });
    assert!(left);
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    backend.apply_staged_join(&ready(), later, |_, _| unreachable!());
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancelling_or_removing_after_a_lost_save_reply_retains_cleanup_on_restart() {
    for remove in [false, true] {
        let label = if remove {
            "proxy-lost-remove"
        } else {
            "proxy-lost-cancel"
        };
        let (mut backend, dir) = proxy(label);
        saved_mesh_network(&backend, "orchard");
        confirm(&mut backend, "orchard");
        let now = Instant::now();
        backend.apply_staged_join(&ready(), now, |_, request| {
            assert_eq!(request["cmd"], "mesh_save_network");
            Err("timeout".to_owned())
        });
        assert!(backend.mesh_join_cleanup_pending("orchard"));
        let answer = if remove {
            backend.remove_mesh_network_with_adapter("orchard", Some(&ready()))
        } else {
            backend.set_mesh_joined_with_adapter("orchard", false, None)
        };
        assert_eq!(answer.unwrap()["ok"], true);
        let saved = mesh::load(backend.store.dir()).unwrap();
        assert_eq!(saved.is_empty(), remove);
        assert!(saved.iter().all(|network| !network.joined));
        let envelope = crate::backend::engine::direct_envelope();
        backend.engine.start(&envelope, "direct", 0).unwrap();
        assert!(backend.mesh_join_cleanup_pending("orchard"));
        let mut left = false;
        backend.apply_staged_join(&ready(), now, |_, request| {
            assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
            left = true;
            Ok(json!({"ok":false,"error":{"code":"not_found"}}))
        });
        assert!(left);
        assert!(!backend.mesh_join_cleanup_pending("orchard"));
        backend.apply_staged_join(&ready(), now, |_, _| unreachable!());
        backend.engine.stop();
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn same_name_replacement_waits_for_cleanup_and_keeps_the_new_confirmation() {
    let (mut backend, dir) = proxy("proxy-replace-unacknowledged-save");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let now = Instant::now();
    backend.apply_staged_join(&ready(), now, |_, request| {
        assert_eq!(request["cmd"], "mesh_save_network");
        Err("timeout".to_owned())
    });
    let stale = backend.mesh_join_cleanup("orchard").unwrap();
    let mut config = mesh::load(backend.store.dir()).unwrap().remove(0).config;
    config["node"]["address"] = json!("192.0.2.8/24");
    let caps = ready();
    let answer = backend.save_mesh_network_with_adapter(config, Some(&caps));
    assert_eq!(answer.unwrap()["ok"], true);
    confirm(&mut backend, "orchard");
    let due = now + mesh_dns::retry_wait(0);
    backend.apply_staged_join(&caps, due, |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
        Ok(json!({"ok":false,"error":{"code":"not_allowed"}}))
    });
    let saved = mesh::load(backend.store.dir()).unwrap().remove(0);
    assert!(saved.joined);
    assert_eq!(saved.config["node"]["address"], "192.0.2.8/24");
    assert!(backend.mesh_join_cleanup_pending("orchard"));
    backend.apply_staged_join(&caps, due, |_, _| unreachable!());
    let mut calls = Vec::new();
    backend.apply_staged_join(&caps, due + mesh_dns::retry_wait(1), |_, request| {
        let command = request["cmd"].as_str().unwrap();
        calls.push(command.to_owned());
        if command == "mesh_save_network" {
            assert_eq!(request["config"]["node"]["address"], "192.0.2.8/24");
            return Err("timeout".to_owned());
        }
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls, ["mesh_leave", "mesh_save_network"]);
    let current = backend.mesh_join_cleanup("orchard").unwrap();
    assert!(!backend.confirm_mesh_join_rollback(&stale));
    assert!(backend.mesh_join_cleanup_pending("orchard"));
    assert!(backend.confirm_mesh_join_rollback(&current));
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    assert!(mesh::load(backend.store.dir()).unwrap()[0].joined);
    let later = due + mesh_dns::retry_wait(1) + mesh_dns::retry_wait(2);
    backend.apply_staged_join(&caps, later, |_, _| unreachable!());
    confirm(&mut backend, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn expansion_failure_preserves_ready_status_and_leave() {
    let (mut backend, dir) = proxy("proxy-expand-failed");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let caps = ready();
    let now = Instant::now();
    backend.apply_staged_join(&caps, now, |_, _| Ok(json!({"ok":true})));
    let mut config = mesh::load(backend.store.dir()).unwrap().remove(0).config;
    config["node"]["address"] = json!("192.0.2.8/24");
    let answer = backend.save_mesh_network_with_adapter(config, Some(&caps));
    assert_eq!(answer.unwrap()["ok"], true);
    let candidate = attempt(&mut backend, "orchard");
    let pending = backend.pending_mesh_join("orchard");
    let mut checks = applied();
    checks.routes = false;
    assert_eq!(
        pending.finish(&candidate, Ok(&checks), now, || unreachable!()),
        Some(Err("route_failed"))
    );
    backend.apply_staged_join(&caps, now, |_, _| unreachable!());
    let status = caps.attach_live(json!({"network":{"id":"orchard","state":"joined"}}));
    assert_eq!(status["meshAdapter"], json!({"state":"ready"}));
    assert!(caps.live_capabilities(&status).is_some());
    assert!(caps.allows("mesh_status"));
    assert!(caps.allows("mesh_leave"));
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn c1_adapter_failure_requires_a_fixed_reason_and_no_runtime_commands() {
    let mut failed = reply("failed");
    let caps = Capabilities::parse(&failed).unwrap();
    assert_eq!(caps.state(), State::Failed);
    assert!(!caps.allows("mesh_leave"));
    failed["capabilities"]["mesh_commands"] = json!(["mesh_leave"]);
    assert!(Capabilities::parse(&failed).is_none());
    failed["capabilities"]["mesh_commands"] = json!([]);
    for invalid in [Value::Null, json!("other"), json!("unknown")] {
        failed["capabilities"]["mesh_adapter"]["error_code"] = invalid;
        assert!(Capabilities::parse(&failed).is_none());
    }
    failed["capabilities"]["mesh_adapter"] = json!({"state":"failed"});
    assert!(Capabilities::parse(&failed).is_none());
    let mut ready = reply("ready");
    ready["capabilities"]["mesh"] = json!(true);
    ready["capabilities"]["mesh_commands"] = json!(["mesh_status", "mesh_leave"]);
    assert!(Capabilities::parse(&ready).is_some());
    for invalid in [Value::Null, json!("route_failed")] {
        ready["capabilities"]["mesh_adapter"]["error_code"] = invalid;
        assert!(Capabilities::parse(&ready).is_none());
    }
}
