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
        self.overlaps.found.clone()
    }

    /// `routes` (CIDR text, as the engine named them) without those that overlap a route or an address network of
    /// another adapter of the machine (Tailscale and the like, a LAN): the adapter for the mesh alone only ever adds
    /// exact prefixes to itself, and never one that would take traffic from another network (mesh-status.md, 与其他组网软件共存).
    /// The engine already keeps the subnets members advertise off the list; this also covers the mesh's own ranges and
    /// a read of the engine that is behind. The other adapters are read at most every [`OVERLAP_RECHECK`] while the
    /// routes stay the same; a read that fails leaves the routes alone (and the last answer stands). The adapter for the
    /// mesh alone is registered with the engine ([`TunEngine`]) and never counts. Logged once per change.
    #[cfg(windows)]
    pub(super) fn without_overlaps(&mut self, routes: Vec<String>) -> Vec<String> {
        let now = std::time::Instant::now();
        let stale = self.overlaps.asked != routes
            || self
                .overlaps
                .at
                .is_none_or(|at| now.duration_since(at) >= OVERLAP_RECHECK);
        if stale {
            let answer = engine_embedded::mesh_host::route_conflicts(&routes);
            if self.overlaps.asked != routes {
                // Once per change of the routes asked about: what was asked and whether the other adapters could be
                // read, so that a range left on (or off) the adapter can be traced in app.log.
                write_log(
                    &self.log,
                    app_log::Level::Info,
                    &match &answer {
                        Some(found) => format!(
                            "other adapters checked for [{}]: {} overlap(s)",
                            routes.join(", "),
                            found.len()
                        ),
                        None => format!(
                            "other adapters could not be read for [{}]; the routes are applied unchecked",
                            routes.join(", ")
                        ),
                    },
                );
            }
            if let Some(found) = answer {
                self.overlaps.found = found
                    .into_iter()
                    .map(|conflict| super::super::mesh_only::OverlapNote {
                        route: conflict.route,
                        kind: conflict.kind.to_string(),
                        interface: conflict.interface,
                        prefix: conflict.prefix,
                    })
                    .collect();
            }
            self.overlaps.asked = routes.clone();
            self.overlaps.at = Some(now);
        }
        if self.overlaps.found != self.overlaps.logged {
            if !self.overlaps.found.is_empty() {
                let list: Vec<String> = self
                    .overlaps
                    .found
                    .iter()
                    .map(|note| {
                        format!(
                            "{} (overlaps {} of {})",
                            note.route, note.prefix, note.interface
                        )
                    })
                    .collect();
                write_log(
                    &self.log,
                    app_log::Level::Warn,
                    &format!(
                        "routes kept off the adapter (another adapter of this machine has the range): {}",
                        list.join(", ")
                    ),
                );
            }
            self.overlaps.logged = self.overlaps.found.clone();
        }
        let found = &self.overlaps.found;
        routes
            .into_iter()
            .filter(|route| !found.iter().any(|note| note.route == *route))
            .collect()
    }

    /// What keeps the internal domain names from resolving while it runs, for the 组网 page
    /// ([`super::super::mesh_dns::issues`]).
    pub fn dns_issues(&self) -> Vec<serde_json::Value> {
        if self.running_tunnel().is_none() {
            return Vec::new();
        }
        let issues = self.dns.issues();
        // Linux: a write the adapter's host could not make (no `resolvectl`, systemd-resolved not running).
        #[cfg(target_os = "linux")]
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
        #[cfg(windows)]
        {
            self.overlaps = OverlapCheck::default();
        }
        // A write that runs outside the lock meanwhile is out of date now.
        self.generation = self.generation.wrapping_add(1);
        let dns = std::mem::take(&mut self.dns);
        // Linux: the link's settings in systemd-resolved go with the device when the engine stops; nothing is left to
        // remove.
        #[cfg(target_os = "linux")]
        let _ = dns;
        #[cfg(windows)]
        {
            if !dns.in_place() {
                return;
            }
            let interface = self.tunnel.as_ref().and_then(TunEngine::interface_index);
            if let Err(error) = super::super::mesh_dns::apply(None, interface) {
                write_log(&self.log, app_log::Level::Warn, &error);
                // What stays is a leftover for the next start of an engine on the adapter to remove.
                super::super::mesh_dns::leftovers_possible();
            }
        }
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

    /// Records what a [`RouteWork::routes`] job did (Linux) and logs what stands out: the routes left out for overlapping
    /// the machine's own (once per set), the IPv6 routes left out, and what failed, which is answered once and tried
    /// again after a growing wait.
    #[cfg(target_os = "linux")]
    pub fn finish_routes(
        &mut self,
        job: &super::super::mesh_device::RouteJob,
        outcome: &super::super::mesh_device::RouteOutcome,
    ) -> Result<(), String> {
        if let Some(tunnel) = self.tunnel.as_mut() {
            tunnel.record_routes(job, outcome);
        }
        let overlapping = self
            .tunnel
            .as_ref()
            .map(TunEngine::overlapping_routes)
            .unwrap_or_default();
        if overlapping != self.overlap_logged {
            if !overlapping.is_empty() {
                write_log(
                    &self.log,
                    app_log::Level::Warn,
                    &format!(
                        "routes left out or overridden (the machine has a route that equals or overlaps them): {}",
                        overlapping.join(", ")
                    ),
                );
            }
            self.overlap_logged = overlapping;
        }
        if !outcome.no_ipv6.is_empty() {
            write_log(
                &self.log,
                app_log::Level::Warn,
                &format!(
                    "IPv6 routes left out (the device has no IPv6): {}",
                    outcome.no_ipv6.join(", ")
                ),
            );
        }
        if !outcome.added.is_empty() || !outcome.removed.is_empty() {
            write_log(
                &self.log,
                app_log::Level::Info,
                &format!(
                    "{} routes added, {} removed",
                    outcome.added.len(),
                    outcome.removed.len()
                ),
            );
        }
        let now = std::time::Instant::now();
        if outcome.errors.is_empty() {
            if self.route_errors.recovered() {
                write_log(
                    &self.log,
                    app_log::Level::Info,
                    "the routes are applied again",
                );
            }
            return Ok(());
        }
        let error = format!(
            "the TUN routes could not be applied: {}",
            outcome.errors.join("; ")
        );
        if self.route_errors.failed(now, &error) {
            Err(error)
        } else {
            Ok(())
        }
    }

    /// Reads the mesh's routes from the engine (`mesh_status`'s `tunnel`) and puts them on its adapter when the set
    /// changed (order and repeats do not matter, host bits are cleared, only private ranges are carried:
    /// [`super::super::mesh_only::carried_routes`]). The name resolution rules for the internal domain names (the mesh's
    /// suffixes and the reverse zones the engine names go to the mesh's DNS server, every other name keeps the
    /// device's DNS, [`super::super::mesh_dns`]) are not written here, which takes a PowerShell: what is to be written is
    /// answered ([`RouteWork::dns`]) for the caller to write with the backend let go ([`DnsWork::apply`]) and record
    /// ([`MeshOnly::finish_dns`]). A failure is answered once and tried again after a growing wait.
    pub fn apply_routes(&mut self) -> Result<RouteWork, String> {
        if self.running_tunnel().is_none() {
            return Ok(RouteWork::default());
        }
        let now = std::time::Instant::now();
        if self.route_errors.waiting(now) {
            return Ok(RouteWork::default());
        }
        match self.read_and_apply_routes() {
            Ok(work) => {
                // Linux: the routes are done outside the lock, and [`MeshOnly::finish_routes`] says how it went.
                #[cfg(windows)]
                {
                    if self.route_errors.recovered() {
                        write_log(
                            &self.log,
                            app_log::Level::Info,
                            "the routes are applied again",
                        );
                    }
                }
                Ok(work)
            }
            Err(error) => {
                if self.route_errors.failed(now, &error) {
                    Err(error)
                } else {
                    Ok(RouteWork::default())
                }
            }
        }
    }

    pub(super) fn read_and_apply_routes(&mut self) -> Result<RouteWork, String> {
        let Some(running) = self.running_tunnel() else {
            return Ok(RouteWork::default());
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
        let interface = self.tunnel.as_ref().and_then(adapter_id);
        let ipv6_unavailable = dns.as_ref().is_some_and(|plan| {
            super::super::mesh_dns::ipv6_only_unreachable(plan, super::super::mesh_dns::reachable)
        });
        if ipv6_unavailable && !self.dns.ipv6_unavailable {
            say("the mesh's DNS servers are IPv6 only and this device reaches none of them");
        }
        self.dns.ipv6_unavailable = ipv6_unavailable;
        #[cfg(windows)]
        let routes = self.without_overlaps(routes);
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
        let applied = {
            let mut applied = None;
            if let Some(tun) = self.tunnel.as_mut() {
                if !super::super::mesh_only::same_routes(&tun.routes(), &routes) {
                    tun.set_routes(&routes)?;
                    applied = Some(routes.len());
                }
            }
            applied
        };
        #[cfg(windows)]
        self.apply_own_addresses(&status);
        // Linux: worked out here, done by the caller with the lock let go.
        #[cfg(target_os = "linux")]
        let (applied, job, desired) = (
            None,
            None,
            Some(super::super::mesh_adapter_drive::desired_of(
                &routes,
                dns.as_ref(),
            )),
        );
        // After the routes: the first lookup finds the way to the servers.
        let now = std::time::Instant::now();
        let dns = self.dns.due(&dns, now).then_some(DnsWork {
            generation: self.generation,
            plan: dns,
            interface,
        });
        Ok(RouteWork {
            applied,
            dns,
            #[cfg(target_os = "linux")]
            routes: job,
            #[cfg(target_os = "linux")]
            desired,
        })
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
        let mut statuses = vec![status.clone()];
        for id in super::super::mesh_only::other_network_ids(status) {
            let request = json!({ "cmd": "mesh_status", "network": id });
            let Ok(request) = serde_json::to_vec(&request) else {
                continue;
            };
            if let Some(other) = running
                .control_json(&request)
                .ok()
                .and_then(|answer| serde_json::from_slice(&answer).ok())
            {
                statuses.push(other);
            }
        }
        let wanted = super::super::mesh_only::own_addresses(&statuses);
        let Some(tun) = self.tunnel.as_mut() else {
            return;
        };
        if super::super::mesh_only::same_routes(&tun.extra_addresses(), &wanted) {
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
        match tun.set_extra_addresses(&wanted) {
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
            Err(error) => {
                write_log(&self.log, app_log::Level::Warn, &error);
                self.address_error = Some((wanted, error));
            }
        }
    }

    /// Records what writing the rules of `work` (written with [`DnsWork::apply`], the backend let go) came to. Answers
    /// whether the rules may be there although this engine is no longer: the write ran while the engine stopped or
    /// started again, so its rules are out of date, and the caller removes them
    /// ([`super::super::mesh_dns::remove_rules`]), before it writes any new ones.
    pub fn finish_dns(
        &mut self,
        work: DnsWork,
        result: Result<super::super::mesh_dns::Applied, String>,
    ) -> bool {
        if work.generation != self.generation {
            return work.plan.is_some();
        }
        let log = self.log.clone();
        let say = |message: &str| write_log(&log, app_log::Level::Warn, message);
        self.dns
            .record(work.plan, std::time::Instant::now(), result, &say);
        false
    }
}

/// What [`MeshOnly::apply_routes`] did and what it leaves to be done with the backend let go.
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, Default)]
pub struct RouteWork {
    /// How many routes the adapter carries after a change; `None` when the set did not change.
    pub applied: Option<usize>,
    /// The name resolution rules to write, when they are to change.
    pub dns: Option<DnsWork>,
    /// The routes to put on, and take off, the device (Linux); the caller does it with the backend let go
    /// ([`super::super::mesh_device::RouteJob::run`]) and records it ([`MeshOnly::finish_routes`]).
    #[cfg(target_os = "linux")]
    pub routes: Option<super::super::mesh_device::RouteJob>,
    /// What the engine wants of the adapter now (Linux): the adapter's controller takes it
    /// ([`super::super::mesh_adapter_drive`]); `routes` is no longer made.
    #[cfg(target_os = "linux")]
    pub desired: Option<super::super::mesh_adapter_drive::Desired>,
}

/// A write of the name resolution rules, for the engine of one generation ([`MeshOnly::finish_dns`]).
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug)]
pub struct DnsWork {
    generation: u64,
    plan: Option<super::super::mesh_dns::Plan>,
    interface: Option<AdapterId>,
}

/// How the engine's adapter is named to the name resolution: the interface index on Windows, the device's name on Linux.
#[cfg(windows)]
type AdapterId = u32;
#[cfg(target_os = "linux")]
type AdapterId = (String, u32);

#[cfg(windows)]
fn adapter_id(tunnel: &TunEngine) -> Option<AdapterId> {
    tunnel.interface_index()
}

#[cfg(target_os = "linux")]
fn adapter_id(tunnel: &TunEngine) -> Option<AdapterId> {
    tunnel.interface_name()
}

#[cfg(any(target_os = "linux", windows))]
impl DnsWork {
    /// Writes the rules (Windows: PowerShell, [`super::super::mesh_dns::apply`]; Linux: `resolvectl`,
    /// [`super::super::mesh_device::apply_dns`]; both bounded). Holds nothing of the backend.
    #[cfg(windows)]
    pub fn apply(&self) -> Result<super::super::mesh_dns::Applied, String> {
        super::super::mesh_dns::apply(self.plan.as_ref(), self.interface)
    }

    /// The link is the device's own: without a device there is no link to put them on.
    #[cfg(target_os = "linux")]
    pub fn apply(&self) -> Result<super::super::mesh_dns::Applied, String> {
        match &self.interface {
            Some((name, index)) => {
                super::super::mesh_device::apply_dns(name, *index, self.plan.as_ref())
            }
            None => Err("the TUN device is closed".to_string()),
        }
    }
}

/// Writes one line to the app log, if there is one.
#[cfg(any(target_os = "linux", windows))]
pub(super) fn write_log(path: &Option<std::path::PathBuf>, level: app_log::Level, message: &str) {
    if let Some(path) = path {
        let _ = app_log::append(path, level, &format!("mesh only: {message}"));
    }
}
