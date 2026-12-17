//! What decides, and what the page is told, while the engine runs for the mesh alone (组网 with the proxy off,
//! mesh-status.md 只开组网). None of it depends on the platform, so it is tested everywhere; what runs it is the Windows
//! service's adapter, the routes and name resolution rules on it and the firewall rules (`mesh_dns`, `mesh_firewall`), or
//! the Linux daemon's TUN device, routes, systemd-resolved settings and nftables guard (`mesh_device`), both through
//! `engine::MeshOnly` and `Backend::settle_mesh_only`.

use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};

use super::mesh::{offline_status, SavedNetwork};
use super::mesh_dns::{dns_server_allowed, private_prefix, retry_wait};

/// How long an engine must have run for its start not to count as part of a crash loop: a start that fails or an
/// engine that ends sooner makes the next wait longer, one that ran this long starts the waits over.
pub const STABLE_AFTER: Duration = Duration::from_secs(60);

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
/// every 60 s ([`retry_wait`]). A start the user asks for (saving or joining a network) does not wait and starts the
/// waits over. A start that works does not: an engine that runs only a moment and ends again (a crash loop) keeps
/// growing the wait, and only one that ran for [`STABLE_AFTER`] starts it over. What failed is kept for the page,
/// which shows the joined network as `failed` with that `failure.code` meanwhile ([`with_failure`]).
#[derive(Debug, Default)]
pub struct StartRetry {
    attempt: u32,
    failure: Option<(&'static str, Instant)>,
    /// When the engine that runs now started.
    started_at: Option<Instant>,
}

impl StartRetry {
    /// Whether a start may be tried at `now`: none failed, or the wait for the last one is over.
    pub fn due(&self, now: Instant) -> bool {
        self.failure.is_none_or(|(_, at)| now >= at)
    }

    /// A start failed, or the engine ended, at `now` with `code` (`permission_denied`, `other`).
    pub fn failed(&mut self, now: Instant, code: &'static str) {
        self.note_stable(now);
        self.started_at = None;
        self.failure = Some((code, now + retry_wait(self.attempt)));
        self.attempt = self.attempt.saturating_add(1);
    }

    /// The engine started at `now`. The waits are not cleared: that takes [`STABLE_AFTER`] of running.
    pub fn started(&mut self, now: Instant) {
        self.failure = None;
        self.started_at = Some(now);
    }

    /// The engine runs at `now`: once it has run [`STABLE_AFTER`], the waits start over.
    pub fn running(&mut self, now: Instant) {
        self.note_stable(now);
    }

    fn note_stable(&mut self, now: Instant) {
        if self
            .started_at
            .is_some_and(|at| now.saturating_duration_since(at) >= STABLE_AFTER)
        {
            self.attempt = 0;
        }
    }

    /// The user acted (saved, joined, left or removed a network), or none is wanted any more: nothing failed.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The code of the failure the page shows, while one stands.
    pub fn failure(&self) -> Option<&'static str> {
        self.failure.map(|(code, _)| code)
    }
}

/// What went wrong the last time something was tried again and again (applying the routes): the same error is
/// reported once, the next try waits longer each time ([`retry_wait`]: 5 s up to 60 s), and a try that works after
/// failures is reported once as well.
#[derive(Debug, Default)]
pub struct ErrorBackoff {
    last: Option<String>,
    attempt: u32,
    retry_at: Option<Instant>,
}

impl ErrorBackoff {
    /// Whether the next try is still to wait.
    pub fn waiting(&self, now: Instant) -> bool {
        self.retry_at.is_some_and(|at| now < at)
    }

    /// A try failed with `error` at `now`; answers whether this is to be reported (a different error than the last).
    pub fn failed(&mut self, now: Instant, error: &str) -> bool {
        let new = self.last.as_deref() != Some(error);
        self.attempt = if new {
            0
        } else {
            self.attempt.saturating_add(1)
        };
        self.last = Some(error.to_string());
        self.retry_at = Some(now + retry_wait(self.attempt));
        new
    }

    /// A try worked; answers whether it failed before.
    pub fn recovered(&mut self) -> bool {
        let failed = self.last.is_some();
        *self = Self::default();
        failed
    }
}

/// What [`settle`] decides from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Situation {
    /// The service is stopping: nothing starts, whatever else is asked.
    pub ending: bool,
    /// The user acted: try a start now, not after the wait of an earlier failure.
    pub force: bool,
    /// An engine for the mesh alone is wanted ([`step`]'s `wants`).
    pub wants: bool,
    /// One runs.
    pub running: bool,
}

/// What to do about the engine for the mesh alone now, keeping the waits of [`StartRetry`]. The caller does what is
/// answered and tells `retry` how a start went ([`StartRetry::started`], [`StartRetry::failed`]); an engine that
/// ended by itself it has stopped and told `retry` already ([`StartRetry::failed`]). Called with the backend held, so
/// that `ending` is the value at the moment of the decision: a stop that began meanwhile has the backend, not this.
pub fn settle(retry: &mut StartRetry, now: Instant, situation: Situation) -> Step {
    let Situation {
        ending,
        force,
        wants,
        running,
    } = situation;
    if ending {
        return Step::Idle;
    }
    if !wants {
        // Nothing to fail any more: the page stops showing a failed start.
        retry.reset();
        return step(false, running);
    }
    if running {
        retry.running(now);
        return Step::Idle;
    }
    if force {
        retry.reset();
        return Step::Start;
    }
    if retry.due(now) {
        Step::Start
    } else {
        Step::Idle
    }
}

/// What one pass of `Backend::settle_mesh_only` ended with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Settled {
    /// The pass did what there was to do.
    Done,
    /// A start is due (Windows) but the firewall rules of an engine that stopped may still be removed by the kernel,
    /// which takes up to 30 s on a loaded machine: nothing was started. The caller waits for the removals with the
    /// backend let go and then settles again with the wait over.
    AwaitFirewall,
}

/// Settles the engine for the mesh alone without holding the backend through the slow wait: `pass(firewall_settled)`
/// takes the backend, decides and acts; when it asks for the firewall removals to be awaited, `wait` runs with the
/// backend let go (every window's request waits for the backend; it also does the slow opening of the adapter that
/// the first pass prepared, Windows) and `pass(true)` decides again from the state it
/// finds then, so that nothing decided before the wait is trusted after it.
pub fn settle_outside_lock(pass: impl Fn(bool) -> Settled, wait: impl FnOnce()) {
    if pass(false) == Settled::AwaitFirewall {
        wait();
        let _ = pass(true);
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

/// The failure code of a joined network while the proxy runs in local proxy mode (no TUN): that engine carries no
/// mesh, so the mesh waits for the proxy to disconnect or for TUN mode. The page words it
/// (`mesh.failure.paused_local_proxy`); it is not a failure of the network.
pub const PAUSED_LOCAL_PROXY: &str = "paused_local_proxy";

/// The feature the Linux daemon and the Windows service declare in `capabilities.mesh_features`: the engine for the
/// mesh alone runs beside a local proxy (1.4 coexistence), so the mesh is not paused by it.
pub const LOCAL_PROXY_FEATURE: &str = "mesh_local_proxy";

/// `reply` (the engine's answer to `capabilities`) with [`LOCAL_PROXY_FEATURE`] listed, when the engine runs the mesh.
pub fn with_local_proxy_feature(reply: Option<Value>) -> Option<Value> {
    let mut reply = reply?;
    if let Some(capabilities) = reply
        .get_mut("capabilities")
        .and_then(Value::as_object_mut)
        .filter(|capabilities| capabilities.get("mesh").and_then(Value::as_bool) == Some(true))
    {
        let features = capabilities
            .entry("mesh_features")
            .or_insert_with(|| json!([]));
        if let Some(features) = features.as_array_mut() {
            if !features
                .iter()
                .any(|feature| feature.as_str() == Some(LOCAL_PROXY_FEATURE))
            {
                features.push(json!(LOCAL_PROXY_FEATURE));
            }
        }
    }
    Some(reply)
}

/// The status with why the adapter does not carry the mesh (`code` is the controller's fixed fault code: `block_failed`,
/// `route_failed`, `dns_failed`, `firewall_failed`, `permission_denied`, `adapter_unavailable`) as the network's
/// `failure`: the mesh's traffic does not go through it whatever the engine says of its peers, so it replaces the
/// engine's own failure.
pub fn with_adapter_fault(mut status: Value, code: Option<&str>) -> Value {
    let Some(code) = code else {
        return status;
    };
    if let Some(network) = status.get_mut("network").and_then(Value::as_object_mut) {
        network.insert("failure".into(), json!({ "code": code, "detail": null }));
    }
    status
}

/// The `mesh_status` answer while the local proxy runs and a saved network is joined: the placeholder snapshot of
/// [`offline_status`] (`engineRunning: false`, the network still `joining` so the join switch stays on) with
/// `failure.code` [`PAUSED_LOCAL_PROXY`]. `None` when no network is joined (the answer stays `unsupported`) or the
/// network could not start anyway (`failed`, e.g. `address_missing`), whose own reason is the one to show.
pub fn paused_status(networks: &[SavedNetwork]) -> Option<Value> {
    if !networks.iter().any(|network| network.joined) {
        return None;
    }
    let mut status = offline_status(networks);
    let network = status.get_mut("network").and_then(Value::as_object_mut)?;
    if network.get("state").and_then(Value::as_str) != Some("joining") {
        return None;
    }
    network.insert(
        "failure".into(),
        json!({ "code": PAUSED_LOCAL_PROXY, "detail": null }),
    );
    Some(status)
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

/// The local issue for the proxy's TUN device without an inbound guard (`failure` is `tun_helper::guard_failure()`),
/// worded as for the mesh alone's device (`inbound_unprotected`, `detail` `guard`); nothing when it has one.
pub fn tun_guard_issues(failure: Option<&str>) -> Vec<Value> {
    failure
        .map(|_| json!({ "code": "inbound_unprotected", "detail": "guard" }))
        .into_iter()
        .collect()
}

/// A route the client did not put on the adapter because another adapter of the machine already has the range (a route
/// of another mesh program, Tailscale and the like, or the network of another interface's address): the machine's own
/// networks are never taken into the mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlapNote {
    /// The route as the engine named it.
    pub route: String,
    /// `route` or `interface_address` (mesh-status.md `subnets[].overlapSource`).
    pub kind: String,
    /// The other adapter, as Windows names it.
    pub interface: String,
    /// The range of the other adapter that the route overlaps.
    pub prefix: String,
}

/// The status with `notes` told on the subnets they are about: such a subnet stays on this machine (`route` `local`),
/// is no longer listed among the tunnel's routes and, when the kernel named no source for it, names the one found
/// (`overlapSource`). Subnets and routes are compared as networks (host bits cleared). The notes of a range the status
/// does not list as a subnet (a mesh's own range) are only for the log.
pub fn with_overlap_notes(mut status: Value, notes: &[OverlapNote]) -> Value {
    if notes.is_empty() {
        return status;
    }
    let same = |left: &str, right: &str| matches!((normal_route(left), normal_route(right)), (Some(a), Some(b)) if a == b);
    let note_of = |cidr: &str| notes.iter().find(|note| same(&note.route, cidr));
    if let Some(subnets) = status.get_mut("subnets").and_then(Value::as_array_mut) {
        for subnet in subnets {
            let Some(note) = subnet.get("cidr").and_then(Value::as_str).and_then(note_of) else {
                continue;
            };
            subnet["route"] = json!("local");
            if subnet.get("overlapSource").is_none_or(Value::is_null) {
                subnet["overlapSource"] = json!({
                    "kind": note.kind,
                    "interface": note.interface,
                    "prefix": note.prefix,
                });
                subnet["localOverlap"] = json!(note.kind == "interface_address");
            }
        }
    }
    if let Some(routes) = status
        .get_mut("tunnel")
        .and_then(|tunnel| tunnel.get_mut("routes"))
        .and_then(Value::as_array_mut)
    {
        routes.retain(|route| {
            route
                .as_str()
                .is_none_or(|route| !notes.iter().any(|note| same(&note.route, route)))
        });
    }
    status
}

/// The kernel's default listen port, for an entry of `node.listen` that names none (`outbound-mesh` `DEFAULT_PORT`).
pub const DEFAULT_LISTEN_PORT: u16 = 11010;

/// The joined networks by name with the TCP and UDP ports they listen on (`node.listen`), sorted and without
/// duplicates. An entry that names no port listens on the kernel's default ([`DEFAULT_LISTEN_PORT`]), as the engine
/// does. A network without `node.listen` (an access node, or a full node that does not listen: the kernel's
/// `listen` is empty then, nothing is reachable) has no port and is left out, so no rule opens anything for it.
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
                .filter_map(|entry| match entry.get("port") {
                    None | Some(Value::Null) => Some(u64::from(DEFAULT_LISTEN_PORT)),
                    Some(port) => port.as_u64(),
                })
                .filter_map(|port| u16::try_from(port).ok())
                .filter(|port| *port != 0)
                .collect();
            ports.sort_unstable();
            ports.dedup();
            (!ports.is_empty()).then(|| (network.name.clone(), ports))
        })
        .collect()
}

/// The engine's mesh routes as the adapter for the mesh alone carries them: each as `network/length` with the host
/// bits cleared (`10.144.144.5/24` is `10.144.144.0/24`; a bare address is a host route), sorted and without
/// duplicates, so that the same set always reads the same ([`same_routes`]) and nothing is applied or logged twice;
/// and those left out, as the engine wrote them. Only routes wholly inside the private ranges ([`private_prefix`]:
/// 10/8, 172.16/12, 192.168/16, 100.64/10, fc00::/7) are carried, which also leaves out a default route, its halves
/// and anything wider than a mesh: the adapter works for the whole machine, so a network's configuration must not be
/// able to pull public addresses or the LAN into the mesh. The one exception is the host route of one of
/// `dns_servers` that [`dns_server_allowed`] accepts (the engine's own tunnel DNS, `198.18.0.2`).
pub fn carried_routes(routes: &[String], dns_servers: &[String]) -> (Vec<String>, Vec<String>) {
    let servers: Vec<IpAddr> = dns_servers
        .iter()
        .filter_map(|server| server.trim().parse::<IpAddr>().ok())
        .filter(|server| dns_server_allowed(*server))
        .collect();
    let mut carried: Vec<(u8, u128, String)> = Vec::new();
    let mut left_out: Vec<String> = Vec::new();
    for route in routes {
        let normal = normal_route(route).filter(|(address, length)| {
            private_prefix(*address, *length)
                || servers.iter().any(|server| {
                    *server == *address && *length == if address.is_ipv4() { 32 } else { 128 }
                })
        });
        match normal {
            Some((address, length)) => {
                let text = format!("{address}/{length}");
                let key = (
                    u8::from(address.is_ipv6()),
                    match address {
                        IpAddr::V4(address) => u128::from(u32::from(address)),
                        IpAddr::V6(address) => u128::from(address),
                    },
                    text,
                );
                if !carried.iter().any(|known| known.2 == key.2) {
                    carried.push(key);
                }
            }
            None => {
                if !left_out.contains(route) {
                    left_out.push(route.clone());
                }
            }
        }
    }
    carried.sort();
    left_out.sort();
    (carried.into_iter().map(|key| key.2).collect(), left_out)
}

/// The engine's mesh routes as the adapter for the mesh alone carries them (Linux and Windows): CIDR text in normal form,
/// sorted, only what [`carried_routes`] lets through (a default route, its halves and anything wider than a mesh among
/// the rest are not), and those left out. `dns_servers` are the servers the engine names: the host route of an allowed
/// one is carried too.
#[cfg(any(target_os = "linux", windows))]
pub fn mesh_routes(routes: &[String], dns_servers: &[String]) -> (Vec<String>, Vec<String>) {
    carried_routes(routes, dns_servers)
}

/// `route` (CIDR text or a bare address) as its network address and length, host bits cleared; `None` when it does not
/// read as a route.
fn normal_route(route: &str) -> Option<(IpAddr, u8)> {
    let route = route.trim();
    let (address, length) = match route.split_once('/') {
        Some((address, length)) => (address.trim(), Some(length.trim().parse::<u8>().ok()?)),
        None => (route, None),
    };
    match address.parse::<IpAddr>().ok()? {
        IpAddr::V4(address) => {
            let length = length.unwrap_or(32);
            (length <= 32).then(|| {
                let mask = u32::MAX.checked_shl(32 - u32::from(length)).unwrap_or(0);
                (IpAddr::V4((u32::from(address) & mask).into()), length)
            })
        }
        IpAddr::V6(address) => {
            let length = length.unwrap_or(128);
            (length <= 128).then(|| {
                let mask = u128::MAX.checked_shl(128 - u32::from(length)).unwrap_or(0);
                (IpAddr::V6((u128::from(address) & mask).into()), length)
            })
        }
    }
}

/// Whether two route lists name the same set: order and repeats do not matter. The adapter keeps the order in which
/// routes were added, which is not the engine's, so an equal set must not read as a change.
pub fn same_routes<T: PartialEq>(left: &[T], right: &[T]) -> bool {
    left.iter().all(|route| right.contains(route)) && right.iter().all(|route| left.contains(route))
}

/// The ids of the networks a `mesh_status` answer lists (`networks[]`) other than the one it describes, to be asked for
/// one by one: `self` belongs to the network the answer is about, so the others' own addresses need their own answer.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn other_network_ids(status: &Value) -> Vec<String> {
    let shown = status
        .get("network")
        .and_then(|network| network.get("id"))
        .and_then(Value::as_str);
    status
        .get("networks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|network| network.get("id").and_then(Value::as_str))
        .filter(|id| Some(*id) != shown)
        .map(str::to_string)
        .collect()
}

/// The mesh's own virtual addresses of the networks the answers describe, for the adapter to carry (Windows answers a
/// ping to them itself and sources the mesh's traffic from them): the ones the engine chose (`tunnel.addresses`, in the
/// first answer) and each joined network's `self.address` and `self.addressV6`, by the shared rule
/// (`view.interface_addresses`, mode `host`). Every address is carried as a host address (/32, /128), so that it adds
/// no on-link route beside the mesh routes the supervisor puts on the adapter; only the private ranges count; only
/// joined networks count (`network.state` `joined`, `joining` or `partial`: a static address is ours while the peers
/// are still being reached); an address that does not read is left out. Sorted and without repeats, so that the same
/// set always reads the same.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn own_addresses(statuses: &[Value]) -> Vec<(IpAddr, u8)> {
    use client_view::interface_addresses::{own_sources, tunnel_sources, wanted_of, Mode};
    let mut sources: Vec<&str> = statuses
        .first()
        .map(tunnel_sources)
        .into_iter()
        .flatten()
        .collect();
    for status in statuses {
        sources.extend(own_sources(status));
    }
    wanted_of(sources, Mode::Host).0
}

/// What the saved networks say that the supervisor needs, without their secrets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Joined {
    /// A saved network is joined.
    pub any: bool,
    /// The joined networks' listen ports ([`joined_listen_ports`]).
    pub ports: Vec<(String, Vec<u16>)>,
}

impl Joined {
    pub fn of(networks: &[SavedNetwork]) -> Self {
        Self {
            any: networks.iter().any(|network| network.joined),
            ports: joined_listen_ports(networks),
        }
    }
}

/// [`Joined`] kept for as long as the saved networks' file is the same (its modification time and size), so that the
/// supervisor does not unseal it (DPAPI) every two seconds. A read that fails is not kept and the answer before stays
/// what the caller goes by ([`JoinedCache::last`]).
#[derive(Debug, Default)]
pub struct JoinedCache {
    stamp: Option<Option<(SystemTime, u64)>>,
    joined: Option<Joined>,
}

impl JoinedCache {
    fn stamp_of(path: &Path) -> Option<(SystemTime, u64)> {
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    /// The saved networks' summary: the kept one while the file at `path` is unchanged, else what `read` answers.
    pub fn get(
        &mut self,
        path: &Path,
        read: impl FnOnce() -> Result<Joined, String>,
    ) -> Result<Joined, String> {
        let stamp = Self::stamp_of(path);
        // A file without a stamp (missing, or a file system without modification times) is read every time.
        if stamp.is_some() && self.stamp == Some(stamp) {
            if let Some(joined) = &self.joined {
                return Ok(joined.clone());
            }
        }
        let joined = read()?;
        self.stamp = Some(stamp);
        self.joined = Some(joined.clone());
        Ok(joined)
    }

    /// The saved networks changed through the client: read them again next time.
    pub fn invalidate(&mut self) {
        self.stamp = None;
    }

    /// The last summary that was read, whatever has happened to the file since.
    pub fn last(&self) -> Option<&Joined> {
        self.joined.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// The backend is let go while the firewall removals are awaited: a status request (here: taking the same lock)
    /// is answered at once during the slow wait, and the second pass decides again with the wait over.
    #[test]
    fn the_status_is_answered_while_the_start_awaits_the_firewall_removals() {
        let backend = Arc::new(Mutex::new(0u32));
        let waiting = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let passes = Arc::new(Mutex::new(Vec::new()));
        let worker = {
            let backend = backend.clone();
            let waiting = waiting.clone();
            let release = release.clone();
            let passes = passes.clone();
            std::thread::spawn(move || {
                settle_outside_lock(
                    |settled| {
                        let mut guard = backend.lock().unwrap();
                        *guard += 1;
                        passes.lock().unwrap().push(settled);
                        if settled {
                            Settled::Done
                        } else {
                            Settled::AwaitFirewall
                        }
                    },
                    || {
                        // A slow removal: it ends only when the test says so.
                        waiting.store(true, Ordering::SeqCst);
                        let begun = Instant::now();
                        while !release.load(Ordering::SeqCst) {
                            assert!(
                                begun.elapsed() < Duration::from_secs(30),
                                "the test never released the wait"
                            );
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    },
                )
            })
        };
        while !waiting.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // The status request: it gets the backend now, not after the wait.
        let (sender, receiver) = std::sync::mpsc::channel();
        let status = {
            let backend = backend.clone();
            std::thread::spawn(move || sender.send(*backend.lock().unwrap()).unwrap())
        };
        let answered = receiver.recv_timeout(Duration::from_secs(5));
        release.store(true, Ordering::SeqCst);
        worker.join().unwrap();
        status.join().unwrap();
        assert_eq!(answered, Ok(1), "the backend was held through the wait");
        assert_eq!(*passes.lock().unwrap(), vec![false, true]);
    }

    #[test]
    fn a_pass_that_needs_no_wait_is_not_repeated() {
        let calls = Mutex::new(0);
        settle_outside_lock(
            |_| {
                *calls.lock().unwrap() += 1;
                Settled::Done
            },
            || panic!("nothing to wait for"),
        );
        assert_eq!(*calls.lock().unwrap(), 1);
    }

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
    fn a_tun_device_without_a_guard_is_an_unprotected_inbound() {
        assert!(tun_guard_issues(None).is_empty());
        assert_eq!(
            tun_guard_issues(Some("nft: missing")),
            vec![json!({ "code": "inbound_unprotected", "detail": "guard" })]
        );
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
    fn a_joined_network_is_paused_while_the_local_proxy_runs() {
        let saved = |joined: bool, config: Value| SavedNetwork {
            name: "office".into(),
            joined,
            config,
        };
        let with_address = json!({ "node": { "address": "10.144.0.2/24" } });
        let status = paused_status(&[saved(true, with_address.clone())]).unwrap();
        // Still joined for the switch, not running, and the reason is the pause: not `failed`, not an engine refusal.
        assert_eq!(status["network"]["state"], "joining");
        assert_eq!(status["network"]["engineRunning"], false);
        assert_eq!(
            status["network"]["failure"],
            json!({ "code": PAUSED_LOCAL_PROXY, "detail": null })
        );
    }

    #[test]
    fn nothing_is_paused_without_a_joined_network_that_could_start() {
        let saved = |joined: bool, config: Value| SavedNetwork {
            name: "office".into(),
            joined,
            config,
        };
        let with_address = json!({ "node": { "address": "10.144.0.2/24" } });
        assert_eq!(paused_status(&[]), None);
        assert_eq!(paused_status(&[saved(false, with_address)]), None);
        // Without an address the network could not start in any mode: its own reason stays.
        assert_eq!(paused_status(&[saved(true, json!({}))]), None);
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

    #[test]
    fn an_entry_without_a_port_listens_on_the_kernels_default() {
        let network = |config: Value| SavedNetwork {
            name: "office".into(),
            joined: true,
            config,
        };
        assert_eq!(
            joined_listen_ports(&[network(json!({ "node": { "listen": [
                { "transport": "tcp" }, { "transport": "udp", "port": 11010 }, { "port": 443 },
            ] } }))]),
            [("office".to_string(), vec![443, 11010])]
        );
        // No `node.listen`: the engine listens nowhere (kernel `listen` is empty), so no rule opens anything.
        assert!(joined_listen_ports(&[network(json!({ "node": { "role": "full" } }))]).is_empty());
        assert!(joined_listen_ports(&[network(json!({}))]).is_empty());
    }

    fn situation(wants: bool, running: bool) -> Situation {
        Situation {
            ending: false,
            force: false,
            wants,
            running,
        }
    }

    /// The wait after each of five starts whose engine ended 2 s later: no start resets the waits.
    #[test]
    fn a_crash_loop_backs_off_instead_of_starting_over() {
        let mut now = Instant::now();
        let mut retry = StartRetry::default();
        let mut waits = Vec::new();
        for _ in 0..5 {
            assert_eq!(settle(&mut retry, now, situation(true, false)), Step::Start);
            retry.started(now);
            now += Duration::from_secs(2);
            // It runs for a moment.
            assert_eq!(settle(&mut retry, now, situation(true, true)), Step::Idle);
            // It ends by itself: the caller stops it and notes that.
            retry.failed(now, "other");
            assert_eq!(settle(&mut retry, now, situation(true, false)), Step::Idle);
            let wait = (1..=70)
                .map(Duration::from_secs)
                .find(|wait| retry.due(now + *wait))
                .expect("due within a minute");
            waits.push(wait.as_secs());
            now += wait;
        }
        assert_eq!(waits, [5, 10, 20, 40, 60]);
    }

    #[test]
    fn an_engine_that_ran_stably_starts_the_waits_over() {
        let mut now = Instant::now();
        let mut retry = StartRetry::default();
        for _ in 0..3 {
            retry.started(now);
            now += Duration::from_secs(1);
            retry.failed(now, "other");
            now += Duration::from_secs(120);
        }
        // Started again, it runs a minute: noticed while it runs.
        retry.started(now);
        now += STABLE_AFTER;
        assert_eq!(settle(&mut retry, now, situation(true, true)), Step::Idle);
        retry.failed(now, "other");
        assert!(!retry.due(now + Duration::from_secs(4)));
        assert!(retry.due(now + Duration::from_secs(5)), "5 s again");
        // Or only noticed when it ends, after a long run.
        let mut retry = StartRetry::default();
        for _ in 0..3 {
            retry.failed(now, "other");
        }
        retry.started(now);
        now += Duration::from_secs(300);
        retry.failed(now, "other");
        assert!(retry.due(now + Duration::from_secs(5)));
    }

    #[test]
    fn the_user_acting_or_nothing_wanted_starts_the_waits_over() {
        let now = Instant::now();
        let mut retry = StartRetry::default();
        retry.failed(now, "other");
        retry.failed(now, "other");
        assert_eq!(settle(&mut retry, now, situation(true, false)), Step::Idle);
        let forced = Situation {
            force: true,
            ..situation(true, false)
        };
        assert_eq!(settle(&mut retry, now, forced), Step::Start);
        assert_eq!(retry.failure(), None);
        retry.failed(now, "other");
        assert!(retry.due(now + Duration::from_secs(5)), "5 s, not 20 s");
        // No network is wanted any more: what failed is forgotten and a running engine stops.
        retry.failed(now, "other");
        assert_eq!(settle(&mut retry, now, situation(false, true)), Step::Stop);
        assert_eq!(retry.failure(), None);
        assert_eq!(settle(&mut retry, now, situation(false, false)), Step::Idle);
    }

    /// A stop that began first leaves nothing to start, whatever the user or the supervisor asks.
    #[test]
    fn nothing_starts_once_the_service_is_stopping() {
        let now = Instant::now();
        let mut retry = StartRetry::default();
        for force in [false, true] {
            let ending = Situation {
                ending: true,
                force,
                ..situation(true, false)
            };
            assert_eq!(settle(&mut retry, now, ending), Step::Idle);
        }
    }

    fn texts(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_route_left_off_for_another_adapter_is_told_on_its_subnet() {
        let status = json!({
            "subnets": [
                {"cidr": "100.64.5.0/24", "route": "mesh"},
                {"cidr": "10.30.0.0/24", "route": "mesh"},
                {"cidr": "192.168.9.0/24", "route": "local", "localOverlap": false,
                 "overlapSource": {"kind": "route", "interface": "Kernel", "prefix": "192.168.0.0/16"}},
            ],
            "tunnel": {"routes": ["10.100.0.0/24", "100.64.5.0/24", "10.30.0.0/24"]},
        });
        let note = |route: &str, kind: &str, interface: &str, prefix: &str| OverlapNote {
            route: route.into(),
            kind: kind.into(),
            interface: interface.into(),
            prefix: prefix.into(),
        };
        let told = with_overlap_notes(
            status.clone(),
            &[
                // Host bits do not matter.
                note("100.64.5.7/24", "route", "Tailscale", "100.64.0.0/10"),
                // A mesh's own range is no subnet row: nothing to mark.
                note(
                    "10.100.0.0/24",
                    "interface_address",
                    "WLAN",
                    "10.100.0.0/16",
                ),
                // The kernel's own source stays.
                note(
                    "192.168.9.0/24",
                    "interface_address",
                    "Ethernet",
                    "192.168.9.0/24",
                ),
            ],
        );
        assert_eq!(told["subnets"][0]["route"], "local");
        assert_eq!(told["subnets"][0]["localOverlap"], false);
        assert_eq!(
            told["subnets"][0]["overlapSource"],
            json!({"kind": "route", "interface": "Tailscale", "prefix": "100.64.0.0/10"})
        );
        assert_eq!(told["subnets"][1], status["subnets"][1]);
        assert_eq!(told["subnets"][2]["overlapSource"]["interface"], "Kernel");
        // Neither is among the tunnel's routes any longer; the one not told about stays.
        assert_eq!(told["tunnel"]["routes"], json!(["10.30.0.0/24"]));
        // Nothing to tell: the status as it is.
        assert_eq!(with_overlap_notes(status.clone(), &[]), status);
    }

    #[test]
    fn routes_are_compared_as_sets_of_networks() {
        let (carried, left_out) = carried_routes(
            &texts(&[
                "10.144.144.5/24",
                "10.144.144.0/24",
                "10.144.144.9/24",
                "192.168.1.0/24",
                "fd00:aa::5/64",
                "10.7.7.7",
            ]),
            &[],
        );
        assert_eq!(
            carried,
            [
                "10.7.7.7/32",
                "10.144.144.0/24",
                "192.168.1.0/24",
                "fd00:aa::/64"
            ]
        );
        assert!(left_out.is_empty());
        // The engine's order or repeats never make a change.
        let (again, _) = carried_routes(
            &texts(&[
                "fd00:aa::/64",
                "192.168.1.0/24",
                "10.144.144.0/24",
                "10.7.7.7/32",
            ]),
            &[],
        );
        assert_eq!(again, carried);
        assert!(same_routes(&[1, 2, 3], &[3, 1, 2, 2]));
        assert!(!same_routes(&[1, 2], &[1, 2, 3]));
        assert!(same_routes::<u8>(&[], &[]));
    }

    #[test]
    fn own_addresses_come_from_joined_networks_only() {
        let joined = json!({
            "network": {"id": "a", "state": "joined"},
            "self": {"address": "10.100.0.187/24", "addressV6": "fd00::5/64"},
        });
        let partial = json!({
            "network": {"id": "b", "state": "partial"},
            "self": {"address": "10.150.0.5/16"},
        });
        let joining = json!({
            "network": {"id": "c", "state": "joining"},
            "self": {"address": "10.9.0.1/24"},
        });
        // As the kernel writes them (mesh-status.md): bare, carried as host addresses.
        let bare = json!({
            "network": {"id": "d", "state": "joined"},
            "self": {"address": "10.8.0.1", "addressV6": "fd00::8"},
        });
        let unreadable = json!({
            "network": {"id": "e", "state": "joined"},
            "self": {"address": "10.7.0.1/33", "addressV6": "not an address"},
        });
        let found = own_addresses(&[joined.clone(), partial, joining, bare, unreadable, joined]);
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        // Every address is a host address, whatever length it was written with.
        assert_eq!(
            found,
            vec![
                (ip("10.8.0.1"), 32),
                (ip("10.9.0.1"), 32),
                (ip("10.100.0.187"), 32),
                (ip("10.150.0.5"), 32),
                (ip("fd00::5"), 128),
                (ip("fd00::8"), 128),
            ]
        );
        assert!(own_addresses(&[]).is_empty());
    }

    #[test]
    fn the_address_the_engine_chose_is_one_with_the_fixed_ones() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let mut auto = json!({
            "network": {"id": "a", "state": "joined"},
            "self": {"address": "10.144.0.9"},
            "tunnel": {"routes": [], "routesVersion": 2, "addresses": ["10.144.0.9/24", "fd00:4e43:1::7/64"]},
        });
        let fixed = json!({
            "network": {"id": "b", "state": "joined"},
            "self": {"address": "10.100.0.2"},
        });
        assert_eq!(
            own_addresses(&[auto.clone(), fixed.clone()]),
            vec![
                (ip("10.100.0.2"), 32),
                (ip("10.144.0.9"), 32),
                (ip("fd00:4e43:1::7"), 128),
            ]
        );
        // Withdrawn: nothing of it is left, the fixed one stays.
        auto["tunnel"]["addresses"] = json!([]);
        auto["self"]["address"] = json!("");
        assert_eq!(
            own_addresses(&[auto.clone(), fixed.clone()]),
            vec![(ip("10.100.0.2"), 32)]
        );
        // Outside the private ranges: never carried.
        let public = json!({
            "network": {"id": "c", "state": "joined"},
            "self": {"address": "203.0.113.7", "addressV6": "2001:db8::7"},
            "tunnel": {"addresses": ["203.0.113.8/24", "127.0.0.1/8"]},
        });
        assert!(own_addresses(&[public]).is_empty());
    }

    #[test]
    fn the_other_networks_are_the_listed_ones_the_answer_is_not_about() {
        let status = json!({
            "network": {"id": "a"},
            "networks": [{"id": "a"}, {"id": "b"}, {"id": "c"}],
        });
        assert_eq!(other_network_ids(&status), ["b", "c"]);
        assert!(other_network_ids(&json!({})).is_empty());
    }

    #[test]
    fn only_private_routes_are_carried() {
        let (carried, left_out) = carried_routes(
            &texts(&[
                "0.0.0.0/0",
                "0.0.0.0/1",
                "128.0.0.0/1",
                "::/0",
                "17.0.0.0/8",
                "1.1.1.1/32",
                "10.0.0.0/7",
                "172.32.0.0/16",
                "2001:db8::/32",
                "100.64.0.0/10",
                "172.16.9.0/24",
                "not a route",
                "10.0.0.0/33",
                "17.0.0.0/8",
            ]),
            &[],
        );
        assert_eq!(carried, ["100.64.0.0/10", "172.16.9.0/24"]);
        assert_eq!(
            left_out,
            [
                "0.0.0.0/0",
                "0.0.0.0/1",
                "1.1.1.1/32",
                "10.0.0.0/33",
                "10.0.0.0/7",
                "128.0.0.0/1",
                "17.0.0.0/8",
                "172.32.0.0/16",
                "2001:db8::/32",
                "::/0",
                "not a route",
            ]
        );
    }

    #[test]
    fn a_dns_servers_host_route_is_carried_only_for_an_allowed_server() {
        let routes = texts(&[
            "198.18.0.2/32",
            "1.1.1.1/32",
            "fd00::53/128",
            "198.18.0.3/32",
        ]);
        let servers = texts(&["198.18.0.2", "1.1.1.1", "fd00::53"]);
        let (carried, left_out) = carried_routes(&routes, &servers);
        assert_eq!(carried, ["198.18.0.2/32", "fd00::53/128"]);
        assert_eq!(left_out, ["1.1.1.1/32", "198.18.0.3/32"]);
        // Not a server, not a route: 198.18/15 is no private range.
        assert!(carried_routes(&routes, &[]).0 == ["fd00::53/128"]);
        // And never a wider route around the server's address.
        assert!(carried_routes(&texts(&["198.18.0.0/15"]), &servers)
            .0
            .is_empty());
    }

    #[test]
    fn the_saved_networks_are_read_again_only_when_the_file_changed() {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-joined-cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mesh-networks");
        std::fs::write(&file, b"one").unwrap();
        let joined = |any| Joined {
            any,
            ports: Vec::new(),
        };
        let mut cache = JoinedCache::default();
        let mut reads = 0;
        assert_eq!(
            cache.get(&file, || {
                reads += 1;
                Ok(joined(true))
            }),
            Ok(joined(true))
        );
        // Unchanged: kept, not read.
        assert_eq!(
            cache.get(&file, || {
                reads += 1;
                Ok(joined(false))
            }),
            Ok(joined(true))
        );
        assert_eq!(reads, 1);
        // A failed read is an error and leaves the last answer to go by.
        cache.invalidate();
        assert_eq!(
            cache.get(&file, || Err("sealed file unreadable".to_string())),
            Err("sealed file unreadable".to_string())
        );
        assert_eq!(cache.last(), Some(&joined(true)));
        // Read again after the error, once it works.
        assert_eq!(cache.get(&file, || Ok(joined(false))), Ok(joined(false)));
        // A changed file (size here) is read again.
        std::fs::write(&file, b"changed").unwrap();
        assert_eq!(cache.get(&file, || Ok(joined(true))), Ok(joined(true)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_route_error_is_reported_once_and_tried_again_after_a_growing_wait() {
        let start = Instant::now();
        let mut errors = ErrorBackoff::default();
        assert!(!errors.waiting(start));
        assert!(!errors.recovered(), "nothing failed before");
        assert!(errors.failed(start, "a route did not go on"));
        assert!(errors.waiting(start + Duration::from_secs(4)));
        assert!(!errors.waiting(start + Duration::from_secs(5)));
        // The same error again: not reported, and the wait doubles.
        let later = start + Duration::from_secs(5);
        assert!(!errors.failed(later, "a route did not go on"));
        assert!(errors.waiting(later + Duration::from_secs(9)));
        assert!(!errors.waiting(later + Duration::from_secs(10)));
        // Another error is reported and the wait starts over.
        assert!(errors.failed(later, "the engine did not answer"));
        assert!(!errors.waiting(later + Duration::from_secs(5)));
        assert!(errors.recovered());
        assert!(!errors.recovered());
        assert!(!errors.waiting(later));
    }

    #[test]
    fn the_local_proxy_feature_is_listed_once_and_only_for_an_engine_that_runs_the_mesh() {
        let reply = json!({ "ok": true, "capabilities": { "mesh": true, "mesh_features": ["mesh_region_requests"] } });
        let listed = with_local_proxy_feature(Some(reply)).unwrap();
        assert_eq!(
            listed["capabilities"]["mesh_features"],
            json!(["mesh_region_requests", "mesh_local_proxy"])
        );
        // Asked again, it stays one entry.
        let again = with_local_proxy_feature(Some(listed.clone())).unwrap();
        assert_eq!(again, listed);
        // An engine without the list gets one.
        let bare =
            with_local_proxy_feature(Some(json!({ "capabilities": { "mesh": true } }))).unwrap();
        assert_eq!(
            bare["capabilities"]["mesh_features"],
            json!(["mesh_local_proxy"])
        );
        // No mesh, no reply, or no capabilities: nothing is added.
        let off = json!({ "capabilities": { "mesh": false } });
        assert_eq!(with_local_proxy_feature(Some(off.clone())), Some(off));
        assert_eq!(with_local_proxy_feature(None), None);
        let plain = json!({ "ok": false });
        assert_eq!(with_local_proxy_feature(Some(plain.clone())), Some(plain));
    }

    #[test]
    fn an_adapter_fault_is_the_networks_failure_and_replaces_the_engines_own() {
        let running = json!({ "network": { "state": "joined", "failure": null } });
        let shown = with_adapter_fault(running.clone(), Some("route_failed"));
        assert_eq!(
            shown["network"]["failure"],
            json!({ "code": "route_failed", "detail": null })
        );
        assert_eq!(
            shown["network"]["state"], "joined",
            "the state is the engine's"
        );
        // The engine's own failure gives way: nothing of the mesh gets through.
        let own = json!({ "network": { "state": "joined", "failure": { "code": "unreachable_peers", "detail": null } } });
        assert_eq!(
            with_adapter_fault(own, Some("dns_failed"))["network"]["failure"]["code"],
            "dns_failed"
        );
        // No fault, or no network: unchanged.
        assert_eq!(with_adapter_fault(running.clone(), None), running);
        assert_eq!(
            with_adapter_fault(json!({}), Some("block_failed")),
            json!({})
        );
    }
}
