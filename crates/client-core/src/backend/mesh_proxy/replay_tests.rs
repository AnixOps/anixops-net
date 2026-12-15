use super::super::tests::saved_mesh_network;
use super::tests::{
    applied, attempt, confirm, proxy, ready, ready_reply, reply, switching, unregistered_proxy,
};
use super::*;

#[test]
fn capable_proxy_requires_explicit_host_participation() {
    let (mut backend, dir) = unregistered_proxy("proxy-unregistered-host");
    saved_mesh_network(&backend, "orchard");
    assert!(!backend.mesh_supported());
    assert!(backend.staged_mesh_join().unwrap().is_none());
    assert!(backend
        .query_mesh_proxy_capabilities(|_| unreachable!())
        .is_none());
    let caps = ready();
    let path = backend.store.dir().to_owned();
    let answer = mesh::set_joined(&path, "orchard", false, |_| None);
    assert_eq!(answer.unwrap()["ok"], true);
    let answer = backend.set_mesh_joined_with_adapter("orchard", true, Some(&caps));
    assert_eq!(answer.unwrap(), unsupported());
    let saved = mesh::load(&path).unwrap().remove(0);
    assert!(!saved.joined);
    let answer = backend.save_mesh_network_with_adapter(saved.config, Some(&caps));
    assert_eq!(answer.unwrap(), unsupported());
    assert!(mesh::load(&path).unwrap()[0].joined);
    assert!(backend.load_staged_join().unwrap().is_none());
    backend.apply_staged_join(&caps, Instant::now(), |_, _| unreachable!());

    backend.enable_mesh_proxy_host();
    let candidate = attempt(&mut backend, "orchard");
    backend.enable_mesh_proxy_host();
    assert!(backend.load_staged_join().unwrap().is_some());
    let pending = backend.pending_mesh_join("orchard");
    let result = pending.finish(&candidate, Ok(&applied()), Instant::now(), || Ok(()));
    assert_eq!(result, Some(Ok(())));

    handover(&mut backend);
    let expected = json!({"cmd":"capabilities","include_mesh_adapter":true});
    let caps = backend
        .query_mesh_proxy_capabilities(|request| {
            assert_eq!(request, &expected);
            Some(ready_reply())
        })
        .unwrap();
    assert_eq!(caps.state(), State::Ready);
    confirm(&mut backend, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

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

fn handover(backend: &mut Backend) {
    // 仅模拟交接时发出的加入，测试无需真实网卡。
    backend.engine.mesh_proxy.mark_join_sent();
    let envelope = crate::backend::engine::direct_envelope();
    backend.engine.start(&envelope, "direct", 0).unwrap();
}

#[test]
fn cancelling_after_handover_reconciles_each_departure_before_replay() {
    let (mut backend, dir, ready) = switching("proxy-handover-departures");
    handover(&mut backend);
    let starting = Capabilities::parse(&reply("starting")).unwrap();
    let answer = backend.set_mesh_joined_with_adapter("grove", false, Some(&starting));
    assert_eq!(answer.unwrap()["ok"], true);
    handover(&mut backend);
    assert!(backend.mesh_join_cleanup_pending("orchard"));
    assert!(backend.mesh_join_cleanup_pending("grove"));

    let mut config = mesh::load(backend.store.dir()).unwrap().remove(0).config;
    config["network"]["name"] = json!("cedar");
    let answer = backend.save_mesh_network_with_adapter(config, Some(&starting));
    assert_eq!(answer.unwrap()["ok"], true);
    confirm(&mut backend, "cedar");
    let now = Instant::now();
    let mut names = Vec::new();
    backend.apply_staged_join(&ready, now, |_, request| {
        assert_eq!(request["cmd"], "mesh_leave");
        let name = request["network"].as_str().unwrap();
        names.push(name.to_owned());
        Ok(json!({"ok":name == "grove","error":{"code":"not_found"}}))
    });
    assert_eq!(names, ["grove", "orchard"]);
    assert!(backend.mesh_join_cleanup_pending("grove"));
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    backend.apply_staged_join(&ready, now, |_, _| unreachable!());

    let mut calls = Vec::new();
    let later = now + mesh_dns::retry_wait(0);
    backend.apply_staged_join(&ready, later, |_, request| {
        let command = request["cmd"].as_str().unwrap();
        calls.push(command.to_owned());
        match command {
            "mesh_leave" => assert_eq!(request["network"], "grove"),
            "mesh_save_network" => assert_eq!(request["config"]["network"]["name"], "cedar"),
            "mesh_join" => assert_eq!(request["network"], "cedar"),
            _ => unreachable!(),
        }
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls, ["mesh_leave", "mesh_save_network", "mesh_join"]);
    assert!(!backend.mesh_join_cleanup_pending("grove"));
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reselecting_source_after_handover_keeps_the_new_departure() {
    let (mut backend, dir, caps) = switching("proxy-handover-reselection");
    handover(&mut backend);
    let answer = backend.set_mesh_joined_with_adapter("orchard", true, Some(&caps));
    assert_eq!(answer.unwrap()["ok"], true);
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    assert!(backend.mesh_join_cleanup_pending("grove"));

    let mut leaves = 0;
    backend.apply_staged_join(&caps, Instant::now(), |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"grove"}));
        leaves += 1;
        Ok(json!({"ok":true}))
    });
    assert_eq!(leaves, 1);
    assert!(!backend.mesh_join_cleanup_pending("grove"));
    assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn departure_rechecks_selection_after_each_reply() {
    let (mut backend, dir, caps) = switching("proxy-handover-race");
    handover(&mut backend);
    let starting = Capabilities::parse(&reply("starting")).unwrap();
    let answer = backend.set_mesh_joined_with_adapter("grove", false, Some(&starting));
    assert_eq!(answer.unwrap()["ok"], true);
    let path = backend.store.dir().to_owned();
    let mut leaves = 0;
    backend.apply_staged_join(&caps, Instant::now(), |_, request| {
        assert_eq!(request, &json!({"cmd":"mesh_leave","network":"grove"}));
        let answer = mesh::set_joined(&path, "orchard", true, |_| None);
        assert_eq!(answer.unwrap()["ok"], true);
        leaves += 1;
        Ok(json!({"ok":true}))
    });
    assert_eq!(leaves, 1);
    assert!(!backend.mesh_join_cleanup_pending("orchard"));
    assert!(!backend.mesh_join_cleanup_pending("grove"));
    assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "orchard");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_departure_survives_rollback_of_a_replacement_for_that_name() {
    for rollback in [false, true] {
        let label = if rollback {
            "proxy-departure-overlap-rollback"
        } else {
            "proxy-departure-overlap-leave"
        };
        let (mut backend, dir) = proxy(label);
        saved_mesh_network(&backend, "grove");
        saved_mesh_network(&backend, "orchard");
        confirm(&mut backend, "orchard");
        let now = Instant::now();
        let caps = ready();
        backend.apply_staged_join(&caps, now, |_, request| {
            assert_eq!(request["cmd"], "mesh_save_network");
            Err("timeout".to_owned())
        });
        let receipt = backend.mesh_join_cleanup("orchard").unwrap();
        let answer = backend.set_mesh_joined_with_adapter("grove", true, Some(&caps));
        assert_eq!(answer.unwrap()["ok"], true);
        if rollback {
            assert!(backend.confirm_mesh_join_rollback(&receipt));
        }
        assert!(backend.mesh_join_cleanup_pending("orchard"));
        let mut calls = 0;
        backend.apply_staged_join(&caps, now, |_, request| {
            assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
            calls += 1;
            Ok(json!({"ok":false,"error":{"code":"not_allowed"}}))
        });
        assert_eq!(calls, 1);
        assert!(backend.mesh_join_cleanup_pending("orchard"));
        let mut left = false;
        let later = now + mesh_dns::retry_wait(0);
        backend.apply_staged_join(&caps, later, |_, request| {
            assert_eq!(request, &json!({"cmd":"mesh_leave","network":"orchard"}));
            assert!(!left);
            left = true;
            Ok(json!({"ok":true}))
        });
        assert!(left);
        assert!(!backend.mesh_join_cleanup_pending("orchard"));
        assert!(!backend.confirm_mesh_join_rollback(&receipt));
        backend.engine.stop();
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn edit_while_the_proxy_starts_is_staged_and_replayed_once_ready() {
    let (mut backend, dir) = proxy("proxy-edit-staged");
    saved_mesh_network(&backend, "orchard");
    confirm(&mut backend, "orchard");
    let now = Instant::now();
    backend.apply_staged_join(&ready(), now, |_, _| Ok(json!({"ok":true})));
    let starting = Capabilities::parse(&reply("starting")).unwrap();
    let status =
        json!({"network":{"id":"orchard","kind":"managed","savedHere":true,"canEdit":true}});
    let edit = serde_json::from_value(json!({"network":"orchard","address":"192.0.2.8/24"}));
    let answer = backend.edit_mesh_network_with_adapter(edit.unwrap(), &status, Some(&starting));
    assert_eq!(answer.unwrap()["ok"], true);
    let saved = mesh::load(backend.store.dir()).unwrap().remove(0);
    assert_eq!(saved.config["node"]["address"], "192.0.2.8/24");
    assert_eq!(
        backend.load_staged_join().unwrap().unwrap().config["node"]["address"],
        "192.0.2.8/24"
    );
    confirm(&mut backend, "orchard");
    let mut calls = Vec::new();
    backend.apply_staged_join(&ready(), now, |_, request| {
        calls.push(request.clone());
        Ok(json!({"ok":true}))
    });
    assert_eq!(calls[0]["cmd"], "mesh_save_network");
    assert_eq!(calls[0]["config"]["node"]["address"], "192.0.2.8/24");
    backend.engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}
