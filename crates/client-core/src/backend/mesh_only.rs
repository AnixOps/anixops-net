//! What decides, and what the page is told, while the engine runs for the mesh alone (组网 with the proxy off,
//! mesh-status.md 只开组网). None of it depends on the platform, so it is tested everywhere; what runs it (the
//! Windows service's adapter, the routes and name resolution rules on it, the firewall rules) is Windows only
//! (`engine::MeshOnly`, `mesh_dns`, `mesh_firewall`, `Backend::settle_mesh_only`).

use std::time::Instant;

use serde_json::{json, Value};

use super::mesh::SavedNetwork;
use super::mesh_dns::retry_wait;

/// What to do about the engine for the mesh alone, from whether one is wanted and whether one runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// What runs is what is wanted.
    Idle,
    /// A network is joined and the proxy is off: start it.
    Start,
    /// None is wanted (the proxy runs, or the last network was left or removed): stop it.
    Stop,
}

/// [`Step`] for `wants` (the proxy is off, mesh networks run here and a saved network is joined,
/// `Backend::wants_mesh_only`) and `running`.
pub fn step(wants: bool, running: bool) -> Step {
    match (wants, running) {
        (true, false) => Step::Start,
        (false, true) => Step::Stop,
        _ => Step::Idle,
    }
}

/// When a start that failed, or an engine that ended by itself, is tried again: after 5 s, 10 s, 20 s, 40 s, then
/// every 60 s ([`retry_wait`]). A start the user asks for (saving or joining a network) does not wait. What failed is
/// kept for the page, which shows the joined network as `failed` with that `failure.code` meanwhile
/// ([`with_failure`]).
#[derive(Debug, Default)]
pub struct StartRetry {
    attempt: u32,
    failure: Option<(&'static str, Instant)>,
}

impl StartRetry {
    /// Whether a start may be tried at `now`: none failed, or the wait for the last one is over.
    pub fn due(&self, now: Instant) -> bool {
        self.failure.is_none_or(|(_, at)| now >= at)
    }

    /// A start failed (or the engine ended) at `now` with `code` (`permission_denied`, `other`).
    pub fn failed(&mut self, now: Instant, code: &'static str) {
        self.failure = Some((code, now + retry_wait(self.attempt)));
        self.attempt = self.attempt.saturating_add(1);
    }

    /// The engine runs, or none is wanted any more: nothing failed.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The code of the failure the page shows, while one stands.
    pub fn failure(&self) -> Option<&'static str> {
        self.failure.map(|(code, _)| code)
    }
}

/// The saved networks' status with why the engine for the mesh alone does not run, on a joined network: `failed`
/// with that `failure` (`{ code, detail: null }`). Any other status stays as it is.
pub fn with_failure(mut status: Value, code: Option<&str>) -> Value {
    let Some(code) = code else {
        return status;
    };
    if let Some(network) = status.get_mut("network").and_then(Value::as_object_mut) {
        if network.get("state").and_then(Value::as_str) == Some("joining") {
            network.insert("state".into(), json!("failed"));
            network.insert("failure".into(), json!({ "code": code, "detail": null }));
        }
    }
    status
}

/// The engine's status with what is wrong on this device (`network.local_dns`), when anything is: what keeps the
/// internal domain names from resolving (`mesh_dns::issues`) and rules that keep inbound traffic from mesh members
/// off the program's other services missing (`mesh_firewall::issues`), appended to what the status already lists.
pub fn with_local_issues(mut status: Value, issues: Vec<Value>) -> Value {
    if issues.is_empty() {
        return status;
    }
    if let Some(network) = status.get_mut("network").and_then(Value::as_object_mut) {
        let mut all = match network.remove("local_dns") {
            Some(Value::Array(known)) => known,
            _ => Vec::new(),
        };
        all.extend(issues);
        network.insert("local_dns".into(), Value::Array(all));
    }
    status
}

/// The joined networks by name with the TCP and UDP ports they listen on (`node.listen`), sorted and without
/// duplicates; a joined network that names no port is left out.
pub fn joined_listen_ports(networks: &[SavedNetwork]) -> Vec<(String, Vec<u16>)> {
    networks
        .iter()
        .filter(|network| network.joined)
        .filter_map(|network| {
            let mut ports: Vec<u16> = network
                .config
                .get("node")
                .and_then(|node| node.get("listen"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.get("port").and_then(Value::as_u64))
                .filter_map(|port| u16::try_from(port).ok())
                .filter(|port| *port != 0)
                .collect();
            ports.sort_unstable();
            ports.dedup();
            (!ports.is_empty()).then(|| (network.name.clone(), ports))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_engine_runs_exactly_while_the_proxy_is_off_and_a_network_is_joined() {
        assert_eq!(step(true, false), Step::Start);
        assert_eq!(step(true, true), Step::Idle);
        // The proxy started, or the last network was left or removed.
        assert_eq!(step(false, true), Step::Stop);
        assert_eq!(step(false, false), Step::Idle);
    }

    #[test]
    fn a_failed_start_waits_longer_each_time_and_a_success_starts_over() {
        let start = Instant::now();
        let mut retry = StartRetry::default();
        assert!(retry.due(start));
        assert_eq!(retry.failure(), None);
        let mut waits = Vec::new();
        let mut now = start;
        for _ in 0..6 {
            retry.failed(now, "other");
            assert!(!retry.due(now), "not at once");
            // The first instant it is due again.
            let wait = (1..=70)
                .map(Duration::from_secs)
                .find(|wait| retry.due(now + *wait))
                .expect("due within a minute");
            waits.push(wait.as_secs());
            now += wait;
            assert_eq!(retry.failure(), Some("other"));
        }
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
        retry.reset();
        assert!(retry.due(now));
        assert_eq!(retry.failure(), None);
        retry.failed(now, "permission_denied");
        assert_eq!(retry.failure(), Some("permission_denied"));
        assert!(retry.due(now + Duration::from_secs(5)), "5 s again");
    }

    #[test]
    fn a_failed_start_is_shown_on_a_joined_network() {
        let joining = json!({ "network": { "id": "office", "state": "joining" } });
        let failed = with_failure(joining.clone(), Some("other"));
        assert_eq!(failed["network"]["state"], "failed");
        assert_eq!(
            failed["network"]["failure"],
            json!({ "code": "other", "detail": null })
        );
        let denied = with_failure(joining.clone(), Some("permission_denied"));
        assert_eq!(denied["network"]["failure"]["code"], "permission_denied");
        assert_eq!(with_failure(joining.clone(), None), joining);
        // A network that is not joined has nothing to fail, and a status without a network stays as it is.
        let left = json!({ "network": { "id": "office", "state": "not_joined" } });
        assert_eq!(with_failure(left.clone(), Some("other")), left);
        assert_eq!(with_failure(json!({}), Some("other")), json!({}));
    }

    #[test]
    fn what_is_wrong_on_this_device_is_listed_on_the_network() {
        let running = json!({ "network": { "id": "office", "state": "running" } });
        assert_eq!(with_local_issues(running.clone(), Vec::new()), running);
        let issue = json!({ "code": "write_failed", "detail": null });
        let shown = with_local_issues(running, vec![issue.clone()]);
        assert_eq!(shown["network"]["local_dns"], json!([issue]));
        // What the status already listed stays, the device's own issues follow.
        let firewall = json!({ "code": "inbound_unprotected", "detail": "busy" });
        let both = with_local_issues(shown, vec![firewall.clone()]);
        assert_eq!(both["network"]["local_dns"], json!([issue, firewall]));
        // No network, nothing to attach them to.
        assert_eq!(
            with_local_issues(json!({}), vec![issue]),
            json!({}),
            "an empty snapshot stays empty"
        );
    }

    #[test]
    fn listen_ports_come_from_joined_networks_only() {
        let saved = |name: &str, joined: bool, config: Value| SavedNetwork {
            name: name.into(),
            joined,
            config,
        };
        let networks = [
            saved(
                "office",
                true,
                json!({ "node": { "listen": [
                    { "transport": "udp", "port": 11010 },
                    { "transport": "tcp", "port": 11010 },
                    { "transport": "tcp", "port": 70000 },
                    { "transport": "tcp", "port": 0 },
                ] } }),
            ),
            saved(
                "away",
                false,
                json!({ "node": { "listen": [{ "port": 1 }] } }),
            ),
            saved("silent", true, json!({ "node": { "role": "access" } })),
        ];
        assert_eq!(
            joined_listen_ports(&networks),
            [("office".to_string(), vec![11010])]
        );
    }
}
