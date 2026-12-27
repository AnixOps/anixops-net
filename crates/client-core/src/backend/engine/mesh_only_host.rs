use super::*;

#[cfg(any(target_os = "linux", windows))]
impl MeshOnly {
    /// Where the engine logs what happens to its adapter, routes and rules (`app.log`).
    pub fn set_log(&mut self, path: std::path::PathBuf) {
        self.log = Some(path);
    }

    /// The code of why the last start failed, for the page (`network.failure.code`).
    pub fn failure_code(&self) -> &'static str {
        self.failure.unwrap_or("other")
    }

    /// Rebuilds its connections after a network change or a wake, as the proxy's engine does
    /// ([`Engine::reset_network`]); nothing while it is stopped.
    pub fn reset_network(&self, reset: network_watch::Reset) {
        if let Some(tunnel) = self.running_tunnel() {
            let _ = tunnel.control_json(&reset.request());
        }
    }

    /// Whether it was started and has since ended by itself.
    pub fn ended(&self) -> bool {
        self.tunnel
            .as_ref()
            .is_some_and(|tunnel| !tunnel.is_running())
    }

    /// The routes left off the adapter because another adapter has the range, for the 组网 page
    /// ([`super::super::mesh_only::with_overlap_notes`]); empty while no engine runs.
    #[cfg(windows)]
    pub fn overlap_notes(&self) -> Vec<super::super::mesh_only::OverlapNote> {
        if self.running_tunnel().is_none() {
            return Vec::new();
        }
        self.adapter_snapshot().overlap_notes
    }

    /// What keeps the internal domain names from resolving while it runs, for the 组网 page
    /// ([`super::super::mesh_dns::issues`]).
    pub fn dns_issues(&self) -> Vec<serde_json::Value> {
        if self.running_tunnel().is_none() {
            return Vec::new();
        }
        let issues = self.dns.issues();
        // A write the adapter's host could not make (Linux: no `resolvectl`, systemd-resolved not running; Windows: the
        // name resolution rules).
        #[cfg(any(target_os = "linux", windows))]
        let issues = {
            let mut issues = issues;
            let fault = self
                .adapter
                .as_ref()
                .and_then(|adapter| adapter.snapshot().fault);
            if fault == Some(engine_embedded::mesh_coexist::FaultCode::DnsFailed) {
                issues.push(serde_json::json!({ "code": "write_failed", "detail": null }));
            }
            issues
        };
        issues
    }

    pub(super) fn remove_name_rules(&mut self) {
        self.left_out_routes.clear();
        // Adapter work worked out for the engine that stops is out of date now.
        self.generation = self.generation.wrapping_add(1);
        // The names go with the adapter: Linux, the link's settings in systemd-resolved go with the device; Windows,
        // the host takes its name resolution rules away before it removes the adapter, and what a crash leaves is
        // removed at the next start (`mesh_dns::clear_leftovers`).
        self.dns = Default::default();
    }

    /// Whether the inbound guard may be left (the daemon's start, after a crash): removed, once, before any engine
    /// starts. Nothing is there to remove on a clean machine.
    #[cfg(target_os = "linux")]
    pub fn clear_leftovers(log: &std::path::Path) {
        // Only root makes the guard, so only root has one to remove.
        // SAFETY: plain getter.
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        // Each table is a leftover only while none of its devices is there (`mesh_device::clear_leftover_guards`).
        for error in super::super::mesh_device::clear_leftover_guards() {
            let _ = app_log::append(log, app_log::Level::Warn, &error);
        }
    }

    /// What is wrong on this device besides the name resolution (Linux), for `network.local_dns`: the inbound guard that is
    /// not in place, as it words it for the Windows firewall (`inbound_unprotected`), and routes of the mesh left out
    /// because the machine already has one that equals or overlaps them (`route_overlap`, `detail` names them).
    #[cfg(target_os = "linux")]
    pub fn device_issues(&self) -> Vec<serde_json::Value> {
        if self.running_tunnel().is_none() {
            return Vec::new();
        }
        let seen = self
            .adapter
            .as_ref()
            .map(|adapter| adapter.snapshot())
            .unwrap_or_default();
        let mut issues = Vec::new();
        if seen.fault == Some(engine_embedded::mesh_coexist::FaultCode::FirewallFailed) {
            issues.push(serde_json::json!({ "code": "inbound_unprotected", "detail": "guard" }));
        }
        // The machine has no per-link resolver: the mesh's names cannot be split off its DNS. Not a fault, the mesh runs.
        if seen.split_dns_unavailable {
            issues.push(serde_json::json!({ "code": "split_dns_unavailable", "detail": null }));
        }
        if !seen.overlapping.is_empty() {
            issues.push(
                serde_json::json!({ "code": "route_overlap", "detail": seen.overlapping.join(", ") }),
            );
        }
        issues
    }

    /// Reads what the engine wants of the adapter now (`mesh_status`'s `tunnel`): the routes (order and repeats do not
    /// matter, host bits are cleared, only private ranges are carried: [`super::super::mesh_only::carried_routes`]), the
    /// names of the internal domains (the mesh's suffixes and the reverse zones the engine names go to the mesh's DNS
    /// server, every other name keeps the device's DNS, [`super::super::mesh_dns`]) and, on Linux, the mesh's own
    /// addresses. The adapter's controller applies them with the backend let go
    /// ([`super::super::mesh_adapter_drive::AdapterWork::run`]). What is left out is logged once per set. On Windows the
    /// mesh's own addresses are also put on the adapter here.
    pub(super) fn read_wanted(&mut self) -> Result<Wanted, String> {
        let Some(running) = self.running_tunnel() else {
            return Ok(Wanted::default());
        };
        let answer = running.control_json(br#"{"cmd":"mesh_status"}"#)?;
        let status: serde_json::Value =
            serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
        let tunnel = super::super::mesh::Tunnel::from_status(&status);
        let (routes, servers) = super::super::mesh::Tunnel::routes_and_dns(tunnel.as_ref());
        let domains = tunnel
            .as_ref()
            .map(|tunnel| tunnel.match_domains.clone())
            .unwrap_or_default();
        let own_domain = status
            .get("self")
            .and_then(|own| own.get("domain"))
            .and_then(serde_json::Value::as_str);
        let log = self.log.clone();
        let say = |message: &str| write_log(&log, app_log::Level::Warn, message);
        let (dns, dns_left_out) = super::super::mesh_dns::plan(&domains, &servers, own_domain);
        if dns_left_out != self.dns.left_out {
            if !dns_left_out.suffixes.is_empty() {
                say(&format!(
                    "internal domain names left out (neither a mesh's namespace under internal nor a reverse zone): {}",
                    dns_left_out.suffixes.join(", ")
                ));
            }
            if !dns_left_out.servers.is_empty() {
                say(&format!(
                    "DNS servers left out (neither a private address nor the tunnel's own): {}",
                    dns_left_out.servers.join(", ")
                ));
            }
            self.dns.left_out = dns_left_out;
        }
        let ipv6_unavailable = dns.as_ref().is_some_and(|plan| {
            super::super::mesh_dns::ipv6_only_unreachable(plan, super::super::mesh_dns::reachable)
        });
        if ipv6_unavailable && !self.dns.ipv6_unavailable {
            say("the mesh's DNS servers are IPv6 only and this device reaches none of them");
        }
        self.dns.ipv6_unavailable = ipv6_unavailable;
        let (routes, mut left_out) = mesh_routes(&routes, &servers);
        if let Some(tunnel) = &tunnel {
            left_out.extend(tunnel.refused.iter().cloned());
        }
        left_out.sort();
        left_out.dedup();
        if left_out != self.left_out_routes {
            if !left_out.is_empty() {
                say(&format!(
                    "routes left out (unreadable, or not wholly inside 10/8, 172.16/12, 192.168/16, 100.64/10 or fc00::/7): {}",
                    left_out.join(", ")
                ));
            }
            self.left_out_routes = left_out;
        }
        #[cfg(windows)]
        self.apply_own_addresses(&status);
        #[cfg(target_os = "linux")]
        let addresses = self.wanted_addresses(&status);
        Ok(Wanted {
            #[cfg(target_os = "linux")]
            addresses,
            desired: Some(super::super::mesh_adapter_drive::desired_of(
                &routes,
                dns.as_ref(),
            )),
        })
    }

    /// The mesh's own virtual addresses the device is to carry (Linux), as host addresses in the one text
    /// [`super::super::mesh_device::host_address`] takes: the ones the engine chose (`tunnel.addresses`) and each joined
    /// network's `self.address` and `self.addressV6`, by the shared rule ([`super::super::mesh_only::own_addresses`]).
    /// `None` while the answer has no `tunnel` (the engine is not up, or does not say) or another network's answer could
    /// not be read: a poll that fails never takes an address away.
    #[cfg(target_os = "linux")]
    fn wanted_addresses(&self, status: &serde_json::Value) -> Option<Vec<String>> {
        status.get("tunnel").filter(|tunnel| tunnel.is_object())?;
        let running = self.running_tunnel()?;
        let mut statuses = vec![status.clone()];
        for id in super::super::mesh_only::other_network_ids(status) {
            let request =
                serde_json::to_vec(&json!({ "cmd": "mesh_status", "network": id })).ok()?;
            let other = serde_json::from_slice(&running.control_json(&request).ok()?).ok()?;
            statuses.push(other);
        }
        Some(
            super::super::mesh_only::own_addresses(&statuses)
                .iter()
                .map(|(address, length)| format!("{address}/{length}"))
                .collect(),
        )
    }

    /// Puts the mesh's own virtual addresses (with their prefix lengths, of every joined network) on the adapter, so
    /// that Windows answers a ping to them itself and sources the mesh's traffic from them. The full set is given each
    /// time and the adapter reconciles it; nothing is done while it is the set the adapter carries. A failure is
    /// logged once and does not stop the tunnel.
    #[cfg(windows)]
    fn apply_own_addresses(&mut self, status: &serde_json::Value) {
        let Some(running) = self.running_tunnel() else {
            return;
        };
        // A poll that fails, or is refused, never takes an address away: the round is skipped.
        let Some(statuses) = statuses_of_networks(status, |id| {
            let request =
                serde_json::to_vec(&json!({ "cmd": "mesh_status", "network": id })).ok()?;
            serde_json::from_slice(&running.control_json(&request).ok()?).ok()
        }) else {
            return;
        };
        let wanted = super::super::mesh_only::own_addresses(&statuses);
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        if super::super::mesh_only::same_routes(&adapter.host.extra_addresses(), &wanted) {
            return;
        }
        // A set that failed is not tried again until it changes.
        if self
            .address_error
            .as_ref()
            .is_some_and(|(failed, _)| *failed == wanted)
        {
            return;
        }
        match adapter.host.set_extra_addresses(&wanted) {
            Ok(()) => {
                let listed: Vec<String> = wanted
                    .iter()
                    .map(|(address, length)| format!("{address}/{length}"))
                    .collect();
                write_log(
                    &self.log,
                    app_log::Level::Info,
                    &format!(
                        "mesh only: own addresses on the adapter: [{}]",
                        listed.join(", ")
                    ),
                );
                self.address_error = None;
            }
            Err(code) => {
                let detail = adapter.host.last_detail().unwrap_or_default();
                let error = format!(
                    "the mesh addresses could not be put on the adapter ({}): {detail}",
                    code.as_str()
                );
                write_log(&self.log, app_log::Level::Warn, &error);
                self.address_error = Some((wanted, error));
            }
        }
    }
}

/// The statuses the adapter's addresses are worked out from: `status` and the answer for each of its other networks
/// (`read` takes the network's id). `None` while `status`, or another network's answer, has no `tunnel` object (the
/// engine is not up, or refuses or does not say) or could not be read: the round is skipped, so a poll that fails never
/// withdraws an address. An answer with a `tunnel` whose address list is empty is a real answer and does withdraw.
#[cfg_attr(not(windows), allow(dead_code))]
fn statuses_of_networks(
    status: &serde_json::Value,
    mut read: impl FnMut(&str) -> Option<serde_json::Value>,
) -> Option<Vec<serde_json::Value>> {
    status.get("tunnel").filter(|tunnel| tunnel.is_object())?;
    let mut statuses = vec![status.clone()];
    for id in super::super::mesh_only::other_network_ids(status) {
        let other = read(&id)?;
        other.get("tunnel").filter(|tunnel| tunnel.is_object())?;
        statuses.push(other);
    }
    Some(statuses)
}

/// What [`MeshOnly::read_wanted`] found the engine to want of the adapter.
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, Default)]
pub(super) struct Wanted {
    /// The mesh's own addresses the device is to carry (Linux), `None` while the engine does not say; they go on with
    /// [`super::super::mesh_adapter_drive::AdapterWork::run_addresses`], after the adapter is open.
    #[cfg(target_os = "linux")]
    pub(super) addresses: Option<Vec<String>>,
    /// The routes and names for the adapter's controller ([`super::super::mesh_adapter_drive`]); `None` while no
    /// engine runs.
    pub(super) desired: Option<super::super::mesh_adapter_drive::Desired>,
}

/// Writes one line to the app log, if there is one.
#[cfg(any(target_os = "linux", windows))]
pub(super) fn write_log(path: &Option<std::path::PathBuf>, level: app_log::Level, message: &str) {
    if let Some(path) = path {
        let _ = app_log::append(path, level, &format!("mesh only: {message}"));
    }
}

#[cfg(test)]
mod fixture_tests {
    use std::collections::BTreeSet;
    use std::net::IpAddr;

    use serde_json::Value;

    use super::super::super::mesh_only::own_addresses;
    use super::statuses_of_networks;

    /// What the adapter carries for each shared `view.interface_addresses` sample (`host` mode): the sample's own
    /// answer with every length cut to a host length, whatever the sample's mode. A sample that adds the user's
    /// configured addresses (`fixed`) is the shared function's own; the Windows applier reads the statuses only.
    #[test]
    fn the_adapters_addresses_follow_the_shared_samples() {
        let samples: Vec<Value> = serde_json::from_str(include_str!(
            "../../../../client-view/fixtures/interface_addresses.json"
        ))
        .unwrap();
        let mut replayed = 0;
        for sample in &samples {
            let args = &sample["args"];
            if args.get("fixed").is_some() {
                continue;
            }
            let mut statuses = vec![args["status"].clone()];
            if let Some(others) = args.get("networks").and_then(Value::as_array) {
                statuses.extend(others.iter().cloned());
            }
            let wanted: BTreeSet<(IpAddr, u8)> = sample["answer"]["wanted"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| {
                    let ip: IpAddr = entry
                        .as_str()
                        .unwrap()
                        .split('/')
                        .next()
                        .unwrap()
                        .parse()
                        .unwrap();
                    (ip, if ip.is_ipv4() { 32 } else { 128 })
                })
                .collect();
            let found: BTreeSet<(IpAddr, u8)> = own_addresses(&statuses).into_iter().collect();
            assert_eq!(found, wanted, "sample {}", args["status"]);
            replayed += 1;
        }
        assert!(replayed >= 20, "the samples were replayed: {replayed}");
    }

    /// A withdrawn automatic address leaves the adapter's set, and a changed one replaces the old (the applier hands the
    /// full set each time): the sequence a host sees as the engine installs, re-picks and withdraws.
    #[test]
    fn an_automatic_address_appears_changes_and_is_withdrawn() {
        let status = |address: Option<&str>, version: u32| {
            serde_json::json!({
                "network": {"id": "net-a", "state": "joined"},
                "self": {"address": address.map(|a| a.split('/').next().unwrap()).unwrap_or("")},
                "tunnel": {
                    "routes": ["10.144.0.0/24"],
                    "routesVersion": version,
                    "addresses": address.into_iter().collect::<Vec<_>>(),
                },
            })
        };
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        assert!(own_addresses(&[status(None, 1)]).is_empty());
        assert_eq!(
            own_addresses(&[status(Some("10.144.0.9/24"), 2)]),
            vec![(ip("10.144.0.9"), 32)]
        );
        assert_eq!(
            own_addresses(&[status(Some("10.144.0.12/24"), 3)]),
            vec![(ip("10.144.0.12"), 32)]
        );
        assert!(own_addresses(&[status(None, 4)]).is_empty());
    }

    /// A refused or failed poll skips the round (`None`) instead of handing the adapter an empty set; an answer with a
    /// `tunnel` and no addresses is a real one.
    #[test]
    fn a_poll_that_fails_or_is_refused_skips_the_round() {
        let joined = |id: &str, address: &str| {
            serde_json::json!({
                "network": {"id": id, "state": "joined"},
                "self": {"address": address},
                "tunnel": {"routes": [], "addresses": []},
            })
        };
        // Refused, or unsupported: no `tunnel`.
        let refused = serde_json::json!({"ok": false, "error": "unsupported"});
        assert!(statuses_of_networks(&refused, |_| None).is_none());
        let no_tunnel = serde_json::json!({"network": {"id": "net-a", "state": "joined"}});
        assert!(statuses_of_networks(&no_tunnel, |_| None).is_none());
        // A real answer with an empty list withdraws.
        let empty = joined("net-a", "");
        let statuses = statuses_of_networks(&empty, |_| None).unwrap();
        assert!(own_addresses(&statuses).is_empty());
        // Another network that cannot be read skips the round; one that can is part of it.
        let first = serde_json::json!({
            "network": {"id": "net-a", "state": "joined"},
            "self": {"address": "198.51.100.5"},
            "tunnel": {"routes": [], "addresses": []},
            "networks": [{"id": "net-a"}, {"id": "net-b"}],
        });
        let ids = super::super::super::mesh_only::other_network_ids(&first);
        assert_eq!(ids, vec!["net-b".to_string()]);
        assert!(statuses_of_networks(&first, |_| None).is_none());
        assert!(statuses_of_networks(&first, |_| Some(refused.clone())).is_none());
        let statuses =
            statuses_of_networks(&first, |_| Some(joined("net-b", "203.0.113.7"))).unwrap();
        assert_eq!(statuses.len(), 2);
    }
}
