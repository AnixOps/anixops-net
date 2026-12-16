//! Linux: what the engine for the mesh alone (组网 while the proxy is off, mesh-status.md 只开组网) needs of the machine,
//! made and removed by the core, which runs as root in the daemon (`apps/linux-daemon`, `CAP_NET_ADMIN`):
//!
//! - the TUN device ([`create`]): `anxmeshN`, not persistent, so that it goes with its descriptor, and with it its routes
//!   and the name resolution settings systemd-resolved keeps for it. Whatever the daemon does, a clean stop, a crash or
//!   a kill, nothing of it stays. It has only the tunnel's own addresses (`198.18.0.1`, `fd00:4e43::1`, host addresses),
//!   no route until the engine names the mesh's;
//! - the routes ([`RouteJob`]), made with `ip`; the caller carries only what `mesh_only::carried_routes` lets through
//!   (private ranges, never a default route). Each is added with a fixed high metric ([`ROUTE_METRIC`]), so that a route
//!   the machine has for the same prefix (NetworkManager's `metric 100` or `600`) always wins, and one that equals or
//!   overlaps a route the machine already has (not through `anxmesh*` or `anxtun*`) is not added at all: it is left out
//!   and reported (`route_overlap`), so the local network is never pulled into the mesh. A route that fails does not stop
//!   the others, nor the removals, and the IPv6 routes are left out where the device has no IPv6;
//! - the internal domain names ([`apply_dns`]): the mesh's suffixes and reverse zones are routing-only domains
//!   (`~mesh.internal`) of the device's own link in systemd-resolved, pointing at the mesh's DNS servers, so that every
//!   other name keeps the machine's DNS. Where systemd-resolved is not what the machine uses, `resolvectl` fails and
//!   that is reported (`network.local_dns`, `write_failed`), never ignored;
//! - the inbound guard ([`install_guard`]): an nftables table that drops what arrives on the device unless it answers
//!   what this machine sent, and what would be forwarded through it, so that mesh members reach none of the machine's
//!   services (the Windows firewall rules do the same);
//! - the engine's own sockets ([`socket_protector`]) follow the machine's default route as it is when each is made, so
//!   that a network change needs no restart and the mesh never routes its own traffic into itself.
//!
//! The programs (`ip`, `resolvectl`, `nft`) are looked for in the system's directories, never through `PATH`, and each
//! call is bounded: a program that hangs must not hold whoever waits for it (the backend's lock) for ever.

use std::io::{self, Read, Write};
use std::os::fd::{IntoRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use engine_embedded::protect::{RawSocketHandle, SocketProtector};

use super::mesh_dns::{Applied, Plan};
use super::tun_helper;

/// The device name pattern; the kernel picks the first free number.
pub const DEVICE_PATTERN: &str = "anxmesh%d";
/// What every such device's name starts with (the guard's rules match `anxmesh*`).
pub const DEVICE_PREFIX: &str = "anxmesh";
/// As the proxy's interface (`TunnelInterface::proxy`).
const MTU: u32 = 1500;
/// The tunnel's own addresses, as the proxy's interface has them, as host addresses: the userspace stack answers on any
/// address, and these only give the machine a source address for what it sends into the mesh. No network route
/// comes with them, unlike the proxy's `/24` and `/64`.
const ADDRESS_V4: &str = "198.18.0.1/32";
const ADDRESS_V6: &str = "fd00:4e43::1/128";
/// The nftables table the guard lives in; only this one is ever removed.
pub const TABLE: &str = "anixops_net_mesh";
/// The guard of the proxy's TUN devices (`anxtun*`, `tun_helper`), which carry the joined networks while the proxy is
/// connected in TUN mode: its own table, so that the mesh alone and the proxy never remove each other's guard.
pub const TUN_TABLE: &str = "anixops_net_tun";
/// What the proxy's TUN devices' names start with (`tun_helper`'s `anxtun%d`).
pub const TUN_PREFIX: &str = "anxtun";

/// The metric of every route on the device, IPv4 and IPv6: higher than the 100 and 600 the usual network managers give
/// the local network's routes, so that those win for the same prefix.
pub const ROUTE_METRIC: &str = "2000";
/// One call of `ip` or `nft`.
pub(super) const CONFIG_TIMEOUT: Duration = Duration::from_secs(10);
/// One call of `resolvectl` (it asks systemd-resolved over D-Bus).
const DNS_TIMEOUT: Duration = Duration::from_secs(20);
/// Where the programs are looked for, in this order.
const PROGRAM_DIRS: [&str; 4] = ["/usr/sbin", "/sbin", "/usr/bin", "/bin"];
/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(25);

/// Why the device did not come up: `code` is the failure the 组网 page words (`network.failure.code`:
/// `permission_denied`, else `other`), taken from the system's error code, never guessed from text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceError {
    pub code: &'static str,
    pub message: String,
}

/// `permission_denied` for a refused access (the daemon without `CAP_NET_ADMIN`, or no right to `/dev/net/tun`), else
/// `other`.
pub fn failure_code(error: &io::Error) -> &'static str {
    if matches!(error.raw_os_error(), Some(libc::EPERM | libc::EACCES))
        || error.kind() == io::ErrorKind::PermissionDenied
    {
        "permission_denied"
    } else {
        "other"
    }
}

/// The failure code of a call of `ip` that failed: `ip` has no error code to give, only its message, so a refused access
/// (the device may be opened without `CAP_NET_ADMIN`, configuring it may not) is told by the system's own words for it.
fn refused_code(message: &str) -> &'static str {
    if message.contains("Operation not permitted") || message.contains("Permission denied") {
        "permission_denied"
    } else {
        "other"
    }
}

/// A TUN device made for the mesh alone. Its descriptor is the caller's to close (that removes the device).
#[derive(Debug)]
pub struct Device {
    pub fd: RawFd,
    pub name: String,
    /// The kernel's index of the device: a write meant for this device that finds another one under the name (a name is
    /// reused) is refused.
    pub index: u32,
    /// The device has IPv6 (the address could be added); without it no IPv6 route is made.
    pub ipv6: bool,
}

/// The kernel's index of the interface `name`, `None` when there is none.
pub fn index_of(name: &str) -> Option<u32> {
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: `name` is a valid C string for the call.
    let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
    (index != 0).then_some(index)
}

/// The names of the mesh devices the machine has now (`anxmesh*`).
pub fn devices() -> Vec<String> {
    devices_named(DEVICE_PREFIX)
}

/// The names of the proxy's TUN devices the machine has now (`anxtun*`).
pub fn tun_devices() -> Vec<String> {
    devices_named(TUN_PREFIX)
}

fn devices_named(prefix: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(prefix))
        .collect();
    names.sort();
    names
}

/// Makes the device and gives it its addresses; up, with no route.
pub fn create() -> Result<Device, DeviceError> {
    let (owned, name) = tun_helper::open_device(DEVICE_PATTERN).map_err(|(what, error)| {
        let hint = if error.raw_os_error() == Some(libc::ENOENT) {
            " (the tun module is not loaded, or this is a container without /dev/net/tun)"
        } else {
            ""
        };
        DeviceError {
            code: failure_code(&error),
            message: format!("the TUN device could not be created ({what}: {error}){hint}"),
        }
    })?;
    // While it is configured the device belongs to `owned`: a failure drops it, which removes it.
    let ipv6 = configure(&name).map_err(|message| DeviceError {
        code: refused_code(&message),
        message,
    })?;
    let index = index_of(&name).unwrap_or(0);
    // The descriptor is the device's life from here on.
    Ok(Device {
        fd: owned.into_raw_fd(),
        name,
        index,
        ipv6,
    })
}

/// Brings the device up with its addresses; answers whether it has IPv6.
fn configure(name: &str) -> Result<bool, String> {
    let mtu = MTU.to_string();
    ip(&["link", "set", "dev", name, "mtu", &mtu, "up"])?;
    ip(&["addr", "add", ADDRESS_V4, "dev", name])?;
    // IPv6 may be turned off on this machine; the IPv4 half still works, and no IPv6 route is made then.
    Ok(ip(&["-6", "addr", "add", ADDRESS_V6, "dev", name]).is_ok())
}

/// The arguments of `ip route <verb> <cidr> dev <name> metric <ROUTE_METRIC>`.
fn route_args<'a>(verb: &'a str, name: &'a str, cidr: &'a str) -> Vec<&'a str> {
    let mut args = Vec::new();
    if cidr.contains(':') {
        args.push("-6");
    }
    args.extend(["route", verb, cidr, "dev", name, "metric", ROUTE_METRIC]);
    args
}

/// Routes `cidr` to the device, with the fixed high metric.
pub fn add_route(name: &str, cidr: &str) -> Result<(), String> {
    ip(&route_args("add", name, cidr))
}

/// Takes the route to `cidr` through the device away.
pub fn delete_route(name: &str, cidr: &str) -> Result<(), String> {
    ip(&route_args("del", name, cidr))
}

/// `text` as an address the mesh may put on a device, in the one form accepted: the canonical text of a host address
/// (`/32` or `/128`) inside the private ranges the shared rule lets through (`view.interface_addresses`, mode `host`).
/// Anything else (no length, another length, a wider prefix, a public, loopback, link-local or 198.18/15 address,
/// upper-case or padded text) is `None`. Every address that reaches `ip addr`, here and in the privileged TUN helper,
/// goes through this.
pub fn host_address(text: &str) -> Option<String> {
    use client_view::interface_addresses::{wanted_of, Mode};
    let (found, _) = wanted_of([text], Mode::Host);
    let [(address, length)] = found.as_slice() else {
        return None;
    };
    // The device's own IPv6 tunnel address is not the mesh's to add or take away (its IPv4 one is outside the ranges).
    if address.to_string() == "fd00:4e43::1" {
        return None;
    }
    let canonical = format!("{address}/{length}");
    (canonical == text).then_some(canonical)
}

/// The arguments of `ip addr <verb> <cidr> dev <name>`.
fn address_args<'a>(verb: &'a str, name: &'a str, cidr: &'a str) -> Vec<&'a str> {
    let mut args = Vec::new();
    if cidr.contains(':') {
        args.push("-6");
    }
    args.extend(["addr", verb, cidr, "dev", name]);
    args
}

/// What [`set_addresses`] and [`AddressJob::run`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct AddressOutcome {
    pub added: Vec<String>,
    /// Removals done: an address that is not there any more is gone all the same. One that `ip` failed to remove is
    /// not here (it is still on the device) and is an error.
    pub removed: Vec<String>,
    /// Left out: IPv6 addresses on a device without IPv6.
    pub no_ipv6: Vec<String>,
    pub errors: Vec<String>,
}

/// Makes the changes to the addresses of the device `name`: the removals first, then the additions. Each address is
/// checked by [`host_address`] and one that fails the check is refused (an error), never passed to `ip`; the call that
/// fails does not stop the others. An address that is there already, or gone already, is not a failure.
pub fn set_addresses(name: &str, ipv6: bool, add: &[String], remove: &[String]) -> AddressOutcome {
    set_addresses_with(name, ipv6, add, remove, ip)
}

fn set_addresses_with(
    name: &str,
    ipv6: bool,
    add: &[String],
    remove: &[String],
    mut run: impl FnMut(&[&str]) -> Result<(), String>,
) -> AddressOutcome {
    let mut outcome = AddressOutcome::default();
    let refuse = |outcome: &mut AddressOutcome, text: &str| {
        outcome.errors.push(format!(
            "an address the mesh does not carry was refused: {text:?}"
        ));
    };
    for text in remove {
        let Some(cidr) = host_address(text) else {
            refuse(&mut outcome, text);
            continue;
        };
        match run(&address_args("del", name, &cidr)) {
            Ok(()) => outcome.removed.push(cidr),
            // Already gone: it is what was wanted.
            Err(error) if error.contains("Cannot assign requested address") => {
                outcome.removed.push(cidr)
            }
            // Still on the device: not counted as removed, so the caller keeps it and tries again.
            Err(error) => outcome.errors.push(error),
        }
    }
    for text in add {
        let Some(cidr) = host_address(text) else {
            refuse(&mut outcome, text);
            continue;
        };
        if cidr.contains(':') && !ipv6 {
            outcome.no_ipv6.push(cidr);
            continue;
        }
        match run(&address_args("add", name, &cidr)) {
            Ok(()) => outcome.added.push(cidr),
            // Already on the device: it is what was wanted.
            Err(error) if error.contains("File exists") => outcome.added.push(cidr),
            Err(error) => outcome.errors.push(error),
        }
    }
    outcome
}

/// What to do to the addresses of one device, worked out with the host held and done through `ip` (each call bounded)
/// ([`AddressJob::run`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressJob {
    pub name: String,
    /// The device's index when this was worked out: a device that has been replaced since is not touched.
    pub index: u32,
    pub ipv6: bool,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl AddressJob {
    pub fn run(&self) -> AddressOutcome {
        if index_of(&self.name) != Some(self.index) {
            return AddressOutcome {
                errors: vec![
                    "the TUN device was replaced; its addresses are worked out again".to_string(),
                ],
                ..AddressOutcome::default()
            };
        }
        set_addresses(&self.name, self.ipv6, &self.add, &self.remove)
    }
}

/// `text` (CIDR, or a bare address for one host) as its family, network address (host bits cleared) and length.
fn network_of(text: &str) -> Option<(bool, u128, u8)> {
    let text = text.trim();
    let (address, length) = match text.split_once('/') {
        Some((address, length)) => (address, Some(length.parse::<u8>().ok()?)),
        None => (text, None),
    };
    match address.parse::<std::net::IpAddr>().ok()? {
        std::net::IpAddr::V4(address) => {
            let length = length.unwrap_or(32);
            (length <= 32).then(|| {
                let mask = u32::MAX.checked_shl(32 - u32::from(length)).unwrap_or(0);
                (false, u128::from(u32::from(address) & mask), length)
            })
        }
        std::net::IpAddr::V6(address) => {
            let length = length.unwrap_or(128);
            (length <= 128).then(|| {
                let mask = u128::MAX.checked_shl(128 - u32::from(length)).unwrap_or(0);
                (true, u128::from(address) & mask, length)
            })
        }
    }
}

/// Whether two routes equal each other or one contains the other (a route that has the other's addresses inside it).
pub fn overlaps(left: &str, right: &str) -> bool {
    let (Some((v6_left, net_left, len_left)), Some((v6_right, net_right, len_right))) =
        (network_of(left), network_of(right))
    else {
        return false;
    };
    if v6_left != v6_right {
        return false;
    }
    let bits: u32 = if v6_left { 128 } else { 32 };
    let shared = u32::from(len_left.min(len_right));
    if shared == 0 {
        return true;
    }
    (net_left >> (bits - shared)) == (net_right >> (bits - shared))
}

/// Whether the machine's route `foreign` takes traffic from our route `ours`: it equals it or lies inside it (a
/// longer prefix wins, and at the same length the lower metric, which is not ours: [`ROUTE_METRIC`]). A wider route of
/// the machine's does not: ours is the more specific.
pub fn shadows(foreign: &str, ours: &str) -> bool {
    match (network_of(foreign), network_of(ours)) {
        (Some((_, _, length_foreign)), Some((_, _, length_ours))) => {
            overlaps(foreign, ours) && length_foreign >= length_ours
        }
        _ => false,
    }
}

/// The prefixes in the output of `ip -o route show` that are the machine's own: not a default route, and not through a
/// mesh or TUN-proxy device (`anxmesh*`, `anxtun*`), whose routes are ours.
fn foreign_prefixes(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let prefix = words.next()?;
            let device = line
                .split_whitespace()
                .skip_while(|word| *word != "dev")
                .nth(1);
            let ours = device
                .is_some_and(|name| name.starts_with(DEVICE_PREFIX) || name.starts_with("anxtun"));
            let (_, _, length) = network_of(prefix)?;
            (!ours && length > 0).then(|| prefix.to_string())
        })
        .collect()
}

/// The routes the machine has of its own now, both families (main table).
fn foreign_routes() -> Result<Vec<String>, String> {
    let program = program("ip")?;
    let mut all = Vec::new();
    let families: [&[&str]; 2] = [
        &["-o", "route", "show", "table", "main"],
        &["-o", "-6", "route", "show", "table", "main"],
    ];
    for family in families {
        let output = run(&program, family, None, CONFIG_TIMEOUT)?;
        if !output.status.success() {
            return Err(format!("ip {}: {}", family.join(" "), text(&output.stderr)));
        }
        all.extend(foreign_prefixes(&String::from_utf8_lossy(&output.stdout)));
    }
    Ok(all)
}

/// The first of `existing` that `route` equals or overlaps.
pub fn conflicting<'a>(existing: &'a [String], route: &str) -> Option<&'a String> {
    existing.iter().find(|known| overlaps(known, route))
}

/// Whether `route` is left off the device for overlapping a route the machine has: the engine's own tunnel DNS host
/// routes never are ([`super::mesh_dns::is_tunnel_dns_host_route`]).
fn left_out_for_overlap(foreign: &[String], route: &str) -> bool {
    !super::mesh_dns::is_tunnel_dns_host_route(route) && conflicting(foreign, route).is_some()
}

/// What to do to the routes of one device, worked out with the backend held and done outside it (`ip` per route, each
/// bounded) so that no window waits on it ([`RouteJob::run`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteJob {
    pub name: String,
    /// The device's index when this was worked out: a device that has been replaced since is not touched.
    pub index: u32,
    pub ipv6: bool,
    /// The routes the engine wants on the device.
    pub desired: Vec<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    /// Routes already on the device, to look at against the machine's own routes again ([`shadows`]).
    pub check: Vec<String>,
}

/// What [`RouteJob::run`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RouteOutcome {
    pub added: Vec<String>,
    /// Removals tried: a route that is not there any more is gone all the same, so it is forgotten either way.
    pub removed: Vec<String>,
    /// Left out: equal to or overlapping a route the machine already has.
    pub overlapping: Vec<String>,
    /// Left out: IPv6 routes on a device without IPv6.
    pub no_ipv6: Vec<String>,
    /// Whether the routes of [`RouteJob::check`] were looked at (the machine's routes could be read).
    pub checked: bool,
    /// Of those, the ones the machine's own routes [`shadows`].
    pub shadowed: Vec<String>,
    pub errors: Vec<String>,
}

impl RouteJob {
    /// Does the job. The removals go first and are all tried; an add that fails does not stop the others.
    pub fn run(&self) -> RouteOutcome {
        let mut outcome = RouteOutcome::default();
        if index_of(&self.name) != Some(self.index) {
            outcome
                .errors
                .push("the TUN device was replaced; its routes are worked out again".to_string());
            return outcome;
        }
        for route in &self.remove {
            if let Err(error) = delete_route(&self.name, route) {
                outcome.errors.push(error);
            }
            outcome.removed.push(route.clone());
        }
        if self.add.is_empty() && self.check.is_empty() {
            return outcome;
        }
        let foreign = match foreign_routes() {
            Ok(foreign) => foreign,
            Err(error) => {
                outcome.errors.push(error);
                return outcome;
            }
        };
        for route in &self.add {
            if route.contains(':') && !self.ipv6 {
                outcome.no_ipv6.push(route.clone());
            } else if left_out_for_overlap(&foreign, route) {
                outcome.overlapping.push(route.clone());
            } else {
                match add_route(&self.name, route) {
                    Ok(()) => outcome.added.push(route.clone()),
                    Err(error) => outcome.errors.push(error),
                }
            }
        }
        outcome.checked = true;
        outcome.shadowed = self
            .check
            .iter()
            .filter(|route| foreign.iter().any(|known| shadows(known, route)))
            .cloned()
            .collect();
        outcome
    }
}

/// What to add and what to delete to turn the routes `applied` into `desired`, each in the order given.
pub fn route_changes(applied: &[String], desired: &[String]) -> (Vec<String>, Vec<String>) {
    let add = desired
        .iter()
        .filter(|route| !applied.contains(route))
        .cloned()
        .collect();
    let remove = applied
        .iter()
        .filter(|route| !desired.contains(route))
        .cloned()
        .collect();
    (add, remove)
}

/// The domains of the device's link in systemd-resolved: the device's own region's suffix as a search domain, so that a
/// bare host name resolves, then each suffix and reverse zone as a routing-only domain (`~`), so that only these names
/// go to the mesh's servers.
pub fn resolved_domains(plan: &Plan) -> Vec<String> {
    let mut domains = Vec::new();
    if let Some(search) = &plan.search {
        domains.push(search.clone());
    }
    for namespace in &plan.namespaces {
        domains.push(format!("~{}", namespace.trim_start_matches('.')));
    }
    domains
}

/// The `resolvectl` calls that put `plan` on the link `name` (or take what was put there away, with `None`), then clear
/// the resolver's caches so that a failed lookup from before does not linger. The order matters: the link is made no
/// default route, without LLMNR or mDNS (they would answer for this machine's host name on the mesh), and given its
/// routing domains *before* it is given servers, because systemd-resolved sends every name to a link that has servers
/// and no routing domain.
fn resolvectl_calls(name: &str, plan: Option<&Plan>) -> Vec<Vec<String>> {
    let own = |words: &[&str]| {
        words
            .iter()
            .map(|word| word.to_string())
            .collect::<Vec<_>>()
    };
    let mut calls = Vec::new();
    match plan {
        Some(plan) => {
            calls.push(own(&["default-route", name, "no"]));
            calls.push(own(&["llmnr", name, "no"]));
            calls.push(own(&["mdns", name, "no"]));
            let mut domain = own(&["domain", name]);
            domain.extend(resolved_domains(plan));
            calls.push(domain);
            let mut dns = own(&["dns", name]);
            dns.extend(plan.servers.iter().cloned());
            calls.push(dns);
        }
        None => calls.push(own(&["revert", name])),
    }
    calls.push(own(&["flush-caches"]));
    calls
}

/// Makes `calls` with `call`; the first that fails reverts the link (nothing of what was set stays, least of all servers
/// without domains) and is the error.
fn make_calls(
    name: &str,
    calls: &[Vec<String>],
    mut call: impl FnMut(&[String]) -> Result<(), String>,
) -> Result<(), String> {
    for one in calls {
        if let Err(error) = call(one) {
            let _ = call(&["revert".to_string(), name.to_string()]);
            return Err(error);
        }
    }
    Ok(())
}

/// Whether this machine has a resolver that takes per-link DNS (`resolvectl`, with systemd-resolved's runtime directory
/// there). Without one the internal names cannot be split off the machine's DNS: that is how the machine is, not a
/// fault, and the caller reports it as a notice. A resolver that is there but refuses a write is another matter
/// ([`apply_dns`] fails).
pub fn dns_available() -> bool {
    program("resolvectl").is_ok() && std::path::Path::new("/run/systemd/resolve").is_dir()
}

/// Puts `plan` on the device's link in systemd-resolved, or removes what is there (`None`). `index` is the device the
/// write is meant for: names are reused, and a write that finds another device under the name is refused (or taken
/// back). An error says why the names cannot resolve (no `resolvectl`, systemd-resolved not running): the caller
/// reports it and tries again later, and the link has been reverted.
pub fn apply_dns(name: &str, index: u32, plan: Option<&Plan>) -> Result<Applied, String> {
    let resolvectl = program("resolvectl").map_err(|error| {
        format!("the internal domain names cannot be set (systemd-resolved is needed): {error}")
    })?;
    let call = |words: &[String]| -> Result<(), String> {
        let args: Vec<&str> = words.iter().map(String::as_str).collect();
        let output = run(&resolvectl, &args, None, DNS_TIMEOUT)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "the internal domain names cannot be set (resolvectl {}): {}",
                words.join(" "),
                text(&output.stderr)
            ))
        }
    };
    let replaced = || "the TUN device was replaced; its names are set again".to_string();
    if index_of(name) != Some(index) {
        return Err(replaced());
    }
    make_calls(name, &resolvectl_calls(name, plan), &call)?;
    if index_of(name) != Some(index) {
        // What was written landed on the device that came after: taken back, the new engine writes its own.
        let _ = call(&["revert".to_string(), name.to_string()]);
        return Err(replaced());
    }
    Ok(Applied {
        policy_override: false,
    })
}

/// The nftables rules of the guard of the mesh devices.
pub fn ruleset() -> String {
    ruleset_for(TABLE, DEVICE_PREFIX, false)
}

/// The nftables rules of the guard of the proxy's TUN devices. Unlike the mesh alone, the proxy's device carries the
/// machine's own connections, and the LAN sharing forwards through it, so answers to forwarded connections are let in
/// as well.
pub fn tun_ruleset() -> String {
    ruleset_for(TUN_TABLE, TUN_PREFIX, true)
}

/// The rules of a guard for the devices named `prefix*` in the table `table`: what comes in on such a device and is not the
/// answer to something this machine sent is dropped, and so is anything that would be forwarded in from one (the
/// answers to forwarded connections excepted when `forwarded_answers`). They go in one transaction, replacing the table
/// of an earlier run.
pub fn ruleset_for(table: &str, prefix: &str, forwarded_answers: bool) -> String {
    let forward_answers = if forwarded_answers {
        format!("\t\tiifname \"{prefix}*\" ct state established,related accept\n")
    } else {
        String::new()
    };
    format!(
        "add table inet {table}\n\
         delete table inet {table}\n\
         table inet {table} {{\n\
         \tchain input {{\n\
         \t\ttype filter hook input priority -10; policy accept;\n\
         \t\tiifname \"{prefix}*\" ct state established,related accept\n\
         \t\tiifname \"{prefix}*\" counter drop\n\
         \t}}\n\
         \tchain forward {{\n\
         \t\ttype filter hook forward priority -10; policy accept;\n\
         {forward_answers}\
         \t\tiifname \"{prefix}*\" counter drop\n\
         \t}}\n\
         }}\n"
    )
}

/// Puts the guard in place.
pub fn install_guard() -> Result<(), String> {
    install_rules(&ruleset())
}

/// Puts the guard of the proxy's TUN devices in place.
pub fn install_tun_guard() -> Result<(), String> {
    install_rules(&tun_ruleset())
}

fn install_rules(rules: &str) -> Result<(), String> {
    let nft = program("nft").map_err(|error| {
        format!("the inbound guard could not be set (nftables is needed): {error}")
    })?;
    let output = run(&nft, &["-f", "-"], Some(rules), CONFIG_TIMEOUT)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "the inbound guard could not be set: {}",
            text(&output.stderr)
        ))
    }
}

/// Whether an `nft` error says the table was not there.
fn table_missing(stderr: &str) -> bool {
    stderr.contains("No such file or directory")
}

/// Removes the guard; nothing to remove is not an error, and neither is a machine without nftables (it has no guard of
/// ours). What a crash left is removed by this at the next start.
pub fn remove_guard() -> Result<(), String> {
    remove_table(TABLE)
}

/// Removes the guards a crash left (the daemon's start, as root). Each table has one name for the machine: while one of
/// its devices (`anxmesh*`, `anxtun*`) is there, whoever made it (a daemon started by hand beside this one) owns it and
/// it is not a leftover. The errors, for the log.
pub fn clear_leftover_guards() -> Vec<String> {
    let mut errors = Vec::new();
    if devices().is_empty() {
        if let Err(error) = remove_guard() {
            errors.push(format!("mesh only: {error}"));
        }
    }
    if tun_devices().is_empty() {
        if let Err(error) = remove_tun_guard() {
            errors.push(format!("tun guard: {error}"));
        }
    }
    errors
}

/// Removes the guard of the proxy's TUN devices, as [`remove_guard`] does the mesh alone's.
pub fn remove_tun_guard() -> Result<(), String> {
    remove_table(TUN_TABLE)
}

fn remove_table(table: &str) -> Result<(), String> {
    let Ok(nft) = program("nft") else {
        return Ok(());
    };
    let output = run(
        &nft,
        &["delete", "table", "inet", table],
        None,
        CONFIG_TIMEOUT,
    )?;
    if output.status.success() || table_missing(&text(&output.stderr)) {
        Ok(())
    } else {
        Err(format!(
            "the inbound guard could not be removed: {}",
            text(&output.stderr)
        ))
    }
}

/// The interface of the lowest-metric IPv6 default route in the text of `/proc/net/ipv6_route`, not one of ours.
fn parse_default_interface_v6(table: &str) -> Option<String> {
    table
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // destination, prefix length, source, source length, next hop, metric, refcount, use, flags, interface
            let (destination, length, metric, name) = (
                fields.first()?,
                fields.get(1)?,
                fields.get(5)?,
                fields.get(9)?,
            );
            let default = destination.chars().all(|digit| digit == '0') && *length == "00";
            (default
                && *name != "lo"
                && !name.starts_with(DEVICE_PREFIX)
                && !name.starts_with("anxtun"))
            .then(|| {
                (
                    u32::from_str_radix(metric, 16).unwrap_or(u32::MAX),
                    name.to_string(),
                )
            })
        })
        .min()
        .map(|(_, name)| name)
}

/// The interface of the IPv6 default route, if the machine has one.
fn default_interface_v6() -> Option<String> {
    parse_default_interface_v6(&std::fs::read_to_string("/proc/net/ipv6_route").ok()?)
}

/// The protector that binds the engine's sockets to the interface of the machine's default route of their address
/// family, as it is when each one is made, so that they never loop into the device and follow a network change (Wi-Fi to
/// Ethernet) with no restart. With no default route of that family (the network is not up yet) a socket stays unbound and
/// follows the routing table, which has no default route through the device either. Held by a
/// [`super::mesh_sockets::Binding`], which installs it only while no local proxy runs beside the engine.
pub(super) fn socket_protector() -> Arc<dyn SocketProtector> {
    Arc::new(
        move |socket: RawSocketHandle, target: std::net::SocketAddr| {
            let interface = if target.is_ipv6() {
                default_interface_v6()
            } else {
                tun_helper::default_interface()
            };
            match interface {
                Some(interface) => tun_helper::bind_to_device(socket, &interface),
                None => Ok(()),
            }
        },
    )
}

fn ip(args: &[&str]) -> Result<(), String> {
    let program = program("ip")?;
    let output = run(&program, args, None, CONFIG_TIMEOUT)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("ip {}: {}", args.join(" "), text(&output.stderr)))
    }
}

/// `name` in the first of `dirs` that has it.
fn find_in(dirs: &[&str], name: &str) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.is_file())
}

pub(super) fn program(name: &str) -> Result<PathBuf, String> {
    find_in(&PROGRAM_DIRS, name).ok_or_else(|| format!("{name} is not installed"))
}

/// What a program wrote, fit for a log line: one trimmed line's worth, at most 300 characters.
pub(super) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim()
        .chars()
        .take(300)
        .collect()
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut data = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut data);
        }
        data
    })
}

/// Runs `program` to its end with `stdin` as its input, or kills it after `timeout` and answers an error. The
/// environment is empty but for the locale, so that a hostile `PATH` or library setting of whoever started the daemon
/// reaches nothing; the output is collected on threads of its own, so that a program that fills a pipe cannot stall the
/// wait.
pub(super) fn run(
    program: &Path,
    args: &[&str],
    stdin: Option<&str>,
    timeout: Duration,
) -> Result<Output, String> {
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{} could not start: {error}", program.display()))?;
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // A rule set is a few hundred bytes, far less than a pipe holds; the pipe closes when it is dropped.
        let _ = pipe.write_all(input.as_bytes());
    }
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{} did not finish within {} seconds",
                    program.display(),
                    timeout.as_secs()
                ));
            }
            Err(error) => {
                return Err(format!(
                    "{} could not be waited for: {error}",
                    program.display()
                ))
            }
        }
    };
    Ok(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_route_equal_to_ours_or_inside_it_shadows_it() {
        assert!(shadows("10.144.144.0/24", "10.144.144.0/24"));
        assert!(shadows("10.144.144.128/25", "10.144.144.0/24"));
        // A wider route of the machine's loses to ours, and an unrelated one does not touch it.
        assert!(!shadows("10.0.0.0/8", "10.144.144.0/24"));
        assert!(!shadows("192.168.0.0/24", "10.144.144.0/24"));
        assert!(!shadows("fd00::/64", "10.144.144.0/24"));
    }

    fn plan() -> Plan {
        Plan {
            namespaces: vec![".mesh.internal".into(), ".144.144.10.in-addr.arpa".into()],
            servers: vec!["198.18.0.2".into(), "fd00::53".into()],
            search: Some("eu.mesh.internal".into()),
        }
    }

    #[test]
    fn a_refused_configuration_is_permission_denied_and_the_rest_other() {
        assert_eq!(
            refused_code("ip link set dev t0 up: RTNETLINK answers: Operation not permitted"),
            "permission_denied"
        );
        assert_eq!(
            refused_code("ip addr add 192.0.2.1 dev t0: Permission denied"),
            "permission_denied"
        );
        assert_eq!(
            refused_code("ip link set dev t0 up: Cannot find device"),
            "other"
        );
    }

    #[test]
    fn a_refused_access_is_worded_by_the_system_error_code() {
        for code in [libc::EPERM, libc::EACCES] {
            assert_eq!(
                failure_code(&io::Error::from_raw_os_error(code)),
                "permission_denied"
            );
        }
        // A missing /dev/net/tun, a busy name or a full table is not a refused access.
        for code in [libc::ENOENT, libc::EBUSY, libc::ENODEV, libc::EEXIST] {
            assert_eq!(failure_code(&io::Error::from_raw_os_error(code)), "other");
        }
    }

    #[test]
    fn routes_are_added_never_replaced_and_v6_is_told_apart() {
        assert_eq!(
            route_args("add", "anxmesh0", "10.144.144.0/24"),
            [
                "route",
                "add",
                "10.144.144.0/24",
                "dev",
                "anxmesh0",
                "metric",
                "2000"
            ]
        );
        assert_eq!(
            route_args("del", "anxmesh0", "fd00:1::/64"),
            [
                "-6",
                "route",
                "del",
                "fd00:1::/64",
                "dev",
                "anxmesh0",
                "metric",
                "2000"
            ]
        );
        // `replace` would take over the local network's own route of the same prefix, and the metric is what keeps
        // the local network's routes (NetworkManager's 100 and 600) ahead of ours for the same prefix, both families.
        assert!(!route_args("add", "anxmesh0", "10.0.0.0/8").contains(&"replace"));
        assert!(ROUTE_METRIC.parse::<u32>().unwrap() > 600);
        for cidr in ["10.0.0.0/8", "fc00::/7"] {
            let args = route_args("add", "anxmesh0", cidr);
            let at = args.iter().position(|word| *word == "metric").unwrap();
            assert_eq!(args[at + 1], ROUTE_METRIC);
        }
    }

    fn owned(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    #[test]
    fn only_a_canonical_private_host_address_is_carried() {
        // 10.144.x is the mesh's own range; the rest are the documentation ranges and their neighbours.
        for good in [
            "10.144.0.9/32",
            "192.168.1.5/32",
            "100.64.0.1/32",
            "fd00::5/128",
        ] {
            assert_eq!(host_address(good).as_deref(), Some(good), "{good}");
        }
        for bad in [
            "",
            "10.144.0.9",
            "10.144.0.9/24",
            "10.144.0.9/31",
            "10.0.0.0/8",
            "fd00::5/64",
            "fd00::5",
            "FD00::5/128",
            " 10.144.0.9/32",
            "10.144.0.9/32 ",
            "10.144.0.9/32\n",
            "010.144.0.9/32",
            "10.144.0.9/032",
            "10.144.0.9/32; ip link del lo",
            "0.0.0.0/32",
            "127.0.0.1/32",
            "169.254.1.1/32",
            "198.18.0.1/32",
            "192.0.2.5/32",
            "203.0.113.7/32",
            "198.51.100.7/32",
            "::1/128",
            "fe80::1/128",
            "2001:db8::5/128",
            "-6",
            "--help",
        ] {
            assert_eq!(host_address(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn addresses_are_added_and_removed_with_ip_addr_and_v6_is_told_apart() {
        assert_eq!(
            address_args("add", "anxmesh0", "10.144.0.9/32"),
            ["addr", "add", "10.144.0.9/32", "dev", "anxmesh0"]
        );
        assert_eq!(
            address_args("del", "anxmesh0", "fd00::5/128"),
            ["-6", "addr", "del", "fd00::5/128", "dev", "anxmesh0"]
        );
        let mut calls: Vec<Vec<String>> = Vec::new();
        let outcome = set_addresses_with(
            "anxmesh0",
            true,
            &owned(&["10.144.0.9/32", "fd00::5/128"]),
            &owned(&["10.144.0.7/32"]),
            |args| {
                calls.push(owned(args));
                Ok(())
            },
        );
        // The removals go first.
        assert_eq!(calls[0].join(" "), "addr del 10.144.0.7/32 dev anxmesh0");
        assert_eq!(calls.len(), 3);
        assert_eq!(outcome.added, ["10.144.0.9/32", "fd00::5/128"]);
        assert_eq!(outcome.removed, ["10.144.0.7/32"]);
        assert!(outcome.errors.is_empty() && outcome.no_ipv6.is_empty());
    }

    #[test]
    fn a_refused_address_never_reaches_ip_and_one_failure_does_not_stop_the_rest() {
        let mut calls = 0;
        let outcome = set_addresses_with(
            "anxmesh0",
            true,
            &owned(&["198.51.100.7/32", "10.144.0.9/24", "10.144.0.10/32"]),
            &owned(&["198.18.0.1/32", "10.144.0.7/32"]),
            |_| {
                calls += 1;
                Ok(())
            },
        );
        // Only the removal of 10.144.0.7 and the addition of 10.144.0.10 were run.
        assert_eq!(calls, 2);
        assert_eq!(outcome.errors.len(), 3);
        assert_eq!(outcome.added, ["10.144.0.10/32"]);
        assert_eq!(outcome.removed, ["10.144.0.7/32"]);
        // The device's own tunnel addresses are refused too: they are never added or removed here.
        assert!(host_address(ADDRESS_V4).is_none() && host_address(ADDRESS_V6).is_none());
        assert!(host_address("fd00:4e43::1/128").is_none());

        let outcome = set_addresses_with(
            "anxmesh0",
            true,
            &owned(&["10.144.0.9/32", "10.144.0.10/32"]),
            &[],
            |args| {
                if args.contains(&"10.144.0.9/32") {
                    Err("ip addr add: RTNETLINK answers: Operation not permitted".to_string())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(outcome.added, ["10.144.0.10/32"]);
        assert_eq!(outcome.errors.len(), 1);
    }

    #[test]
    fn an_address_that_could_not_be_removed_is_not_reported_as_removed() {
        let outcome = set_addresses_with(
            "anxmesh0",
            true,
            &[],
            &owned(&["10.144.0.7/32", "10.144.0.8/32", "10.144.0.9/32"]),
            |args| {
                if args.contains(&"10.144.0.7/32") {
                    Err("RTNETLINK answers: Operation not permitted".to_string())
                } else if args.contains(&"10.144.0.8/32") {
                    Err("RTNETLINK answers: Cannot assign requested address".to_string())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(outcome.removed, ["10.144.0.8/32", "10.144.0.9/32"]);
        assert_eq!(outcome.errors.len(), 1);
    }

    #[test]
    fn an_address_that_is_there_or_gone_already_is_no_failure_and_v6_waits_for_a_v6_device() {
        let outcome = set_addresses_with(
            "anxmesh0",
            false,
            &owned(&["10.144.0.9/32", "fd00::5/128"]),
            &owned(&["10.144.0.7/32"]),
            |args| {
                if args.contains(&"del") {
                    Err(
                        "ip addr del: RTNETLINK answers: Cannot assign requested address"
                            .to_string(),
                    )
                } else {
                    Err("ip addr add: RTNETLINK answers: File exists".to_string())
                }
            },
        );
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(outcome.added, ["10.144.0.9/32"]);
        assert_eq!(outcome.removed, ["10.144.0.7/32"]);
        assert_eq!(outcome.no_ipv6, ["fd00::5/128"]);
    }

    #[test]
    fn a_job_for_a_device_that_was_replaced_touches_nothing() {
        let job = AddressJob {
            name: "anxmesh-none0".to_string(),
            index: 4242,
            ipv6: true,
            add: owned(&["10.144.0.9/32"]),
            remove: Vec::new(),
        };
        let outcome = job.run();
        assert!(outcome.added.is_empty() && outcome.removed.is_empty());
        assert_eq!(outcome.errors.len(), 1);
    }

    #[test]
    fn what_changes_is_what_differs_as_a_set() {
        let applied = vec!["10.0.0.0/24".to_string(), "10.0.1.0/24".to_string()];
        let desired = vec!["10.0.1.0/24".to_string(), "10.0.2.0/24".to_string()];
        assert_eq!(
            route_changes(&applied, &desired),
            (
                vec!["10.0.2.0/24".to_string()],
                vec!["10.0.0.0/24".to_string()]
            )
        );
        let none = (Vec::<String>::new(), Vec::<String>::new());
        assert_eq!(route_changes(&applied, &applied), none);
        assert_eq!(route_changes(&[], &[]), none);
    }

    #[test]
    fn the_links_domains_route_only_the_meshs_names() {
        assert_eq!(
            resolved_domains(&plan()),
            [
                "eu.mesh.internal",
                "~mesh.internal",
                "~144.144.10.in-addr.arpa"
            ]
        );
        let mut without_search = plan();
        without_search.search = None;
        assert_eq!(resolved_domains(&without_search)[0], "~mesh.internal");
    }

    #[test]
    fn the_link_is_no_default_and_has_its_domains_before_it_has_servers() {
        let calls = resolvectl_calls("anxmesh0", Some(&plan()));
        assert_eq!(
            calls,
            [
                vec!["default-route", "anxmesh0", "no"],
                vec!["llmnr", "anxmesh0", "no"],
                vec!["mdns", "anxmesh0", "no"],
                vec![
                    "domain",
                    "anxmesh0",
                    "eu.mesh.internal",
                    "~mesh.internal",
                    "~144.144.10.in-addr.arpa"
                ],
                vec!["dns", "anxmesh0", "198.18.0.2", "fd00::53"],
                vec!["flush-caches"],
            ]
        );
        let at = |word: &str| calls.iter().position(|call| call[0] == word).unwrap();
        assert!(at("default-route") < at("domain") && at("domain") < at("dns"));
        assert_eq!(
            resolvectl_calls("anxmesh0", None),
            [vec!["revert", "anxmesh0"], vec!["flush-caches"]]
        );
    }

    #[test]
    fn a_call_that_fails_reverts_the_link_and_stops() {
        let calls = resolvectl_calls("anxmesh0", Some(&plan()));
        let mut made: Vec<String> = Vec::new();
        let result = make_calls("anxmesh0", &calls, |call| {
            made.push(call.join(" "));
            if call[0] == "dns" {
                Err("refused".to_string())
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err("refused".to_string()));
        // The servers were the last thing tried, nothing came after the revert, and the revert is for this link.
        assert_eq!(made.last().unwrap(), "revert anxmesh0");
        assert_eq!(made[made.len() - 2], "dns anxmesh0 198.18.0.2 fd00::53");
        assert!(!made.iter().any(|call| call == "flush-caches"));
        // Without a failure there is no revert.
        let mut quiet: Vec<String> = Vec::new();
        make_calls("anxmesh0", &calls, |call| {
            quiet.push(call[0].clone());
            Ok(())
        })
        .unwrap();
        assert!(!quiet.contains(&"revert".to_string()));
    }

    #[test]
    fn a_route_that_equals_or_overlaps_one_the_machine_has_is_found() {
        let existing: Vec<String> = ["192.168.1.0/24", "172.17.0.0/16", "fe80::/64", "10.9.9.9"]
            .map(String::from)
            .to_vec();
        for route in [
            "192.168.1.0/24",
            "192.168.0.0/16",
            "192.168.1.128/25",
            "172.17.5.0/24",
            "10.9.9.9/32",
            "10.0.0.0/8",
        ] {
            assert!(conflicting(&existing, route).is_some(), "{route}");
        }
        for route in [
            "10.144.144.0/24",
            "192.168.2.0/24",
            "172.18.0.0/16",
            "fc00::/7",
            "198.18.0.2/32",
        ] {
            assert!(conflicting(&existing, route).is_none(), "{route}");
        }
        assert!(overlaps("fd00::/8", "fd12::/16"));
        assert!(!overlaps("fd00::/16", "fd12::/16"));
        // Another family never overlaps.
        assert!(!overlaps("10.0.0.0/8", "fc00::/7"));
        assert!(!overlaps("not a route", "10.0.0.0/8"));
    }

    #[test]
    fn the_tunnel_dns_host_routes_are_never_left_out_for_overlapping_a_lan() {
        // A LAN with an fd00::/64 range (and one of 198.18/15) holds the DNS addresses inside its range.
        let lan: Vec<String> = ["fd00::/64", "198.18.0.0/24", "192.0.2.0/24"]
            .map(String::from)
            .to_vec();
        assert!(!left_out_for_overlap(&lan, "fd00::53/128"));
        assert!(!left_out_for_overlap(&lan, "198.18.0.2/32"));
        // Any other route of the same ranges still is: only the two addresses are exempt.
        assert!(left_out_for_overlap(&lan, "fd00::54/128"));
        assert!(left_out_for_overlap(&lan, "fd00::/48"));
        assert!(left_out_for_overlap(&lan, "198.18.0.3/32"));
        assert!(left_out_for_overlap(&lan, "192.0.2.0/25"));
    }

    #[test]
    fn only_the_machines_own_routes_are_taken_from_the_route_table() {
        let table = "default via 192.168.1.1 dev eth0 proto dhcp metric 100\n\
            192.168.1.0/24 dev eth0 proto kernel scope link src 192.168.1.5 metric 100\n\
            10.144.144.0/24 dev anxmesh0 scope link metric 2000\n\
            0.0.0.0/1 dev anxtun0 scope link\n\
            172.17.0.0/16 dev docker0 proto kernel scope link src 172.17.0.1 linkdown\n\
            unreachable 203.0.113.0/24 metric 1024\n";
        assert_eq!(foreign_prefixes(table), ["192.168.1.0/24", "172.17.0.0/16"]);
    }

    #[test]
    fn the_ipv6_default_route_is_read_per_family() {
        let table = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 wlan0\n\
            00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000002 00000064 00000001 00000000 00000003 eth0\n\
            fe800000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000001 00000000 00000001 eth0\n\
            00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200 lo\n";
        assert_eq!(parse_default_interface_v6(table), Some("eth0".to_string()));
        assert_eq!(parse_default_interface_v6(""), None);
    }

    #[test]
    fn the_guard_drops_what_the_mesh_sends_in_unless_it_answers_this_machine() {
        let rules = ruleset();
        // One transaction that replaces the table of an earlier run.
        let first = rules.lines().next().unwrap();
        assert_eq!(first, format!("add table inet {TABLE}"));
        assert!(rules.contains(&format!("delete table inet {TABLE}\n")));
        let accept = rules
            .find("ct state established,related accept")
            .expect("answers are let in");
        let dropped = rules
            .find("iifname \"anxmesh*\" counter drop")
            .expect("the rest is dropped");
        assert!(
            accept < dropped,
            "the answers are let in before the rest is dropped"
        );
        // Forwarding through the device is dropped too, and the rules match the device names `create` makes.
        assert_eq!(
            rules.matches("iifname \"anxmesh*\" counter drop").count(),
            2
        );
        assert!(DEVICE_PATTERN.starts_with(DEVICE_PREFIX));
        assert!(rules.contains("hook input") && rules.contains("hook forward"));
        // Nothing but the guard's own table is named.
        assert_eq!(rules.matches("table inet").count(), 3);
    }

    #[test]
    fn the_tun_guard_is_the_same_rules_for_the_proxy_device_in_its_own_table() {
        let rules = tun_ruleset();
        assert_eq!(
            rules.lines().next().unwrap(),
            format!("add table inet {TUN_TABLE}")
        );
        assert!(rules.contains(&format!("delete table inet {TUN_TABLE}\n")));
        assert_ne!(TUN_TABLE, TABLE);
        assert!(!rules.contains("anxmesh"));
        assert!(!rules.contains(&format!("inet {TABLE}")));
        assert!(rules.contains("hook input") && rules.contains("hook forward"));
        assert_eq!(rules.matches("table inet").count(), 3);
        // Input: answers in, the rest dropped. Forward: the same, since the LAN sharing forwards through the device.
        assert_eq!(
            rules
                .matches("iifname \"anxtun*\" ct state established,related accept")
                .count(),
            2
        );
        assert_eq!(rules.matches("iifname \"anxtun*\" counter drop").count(), 2);
        let (input, forward) = rules.split_once("chain forward").unwrap();
        assert!(input.find("accept\n").unwrap() < input.find("drop").unwrap());
        assert!(
            forward.find("established,related accept").unwrap()
                < forward.find("counter drop").unwrap()
        );
        assert!(
            TUN_PREFIX == "anxtun" && super::tun_helper::DEVICE_PATTERN.starts_with(TUN_PREFIX)
        );
    }

    #[test]
    fn the_rules_take_the_table_and_the_device_prefix_and_the_mesh_one_forwards_no_answers() {
        let rules = ruleset_for("t", "dev", false);
        assert_eq!(rules.matches("iifname \"dev*\"").count(), 3);
        assert_eq!(
            ruleset_for("t", "dev", true)
                .matches("iifname \"dev*\"")
                .count(),
            4
        );
        assert!(rules.starts_with("add table inet t\ndelete table inet t\ntable inet t {"));
        assert_eq!(
            rules.matches("ct state established,related accept").count(),
            1
        );
        assert_eq!(ruleset(), ruleset_for(TABLE, DEVICE_PREFIX, false));
        assert_ne!(ruleset_for("t", "dev", true), rules);
    }

    #[test]
    fn a_missing_table_is_not_a_failure_of_the_removal() {
        assert!(table_missing(
            "Error: No such file or directory\ndelete table inet x"
        ));
        assert!(!table_missing("Error: Operation not permitted"));
    }

    #[test]
    fn programs_are_found_in_the_given_directories_only() {
        let dir = std::env::temp_dir().join(format!("anixops-mesh-device-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tool"), "").unwrap();
        let dirs = [dir.to_str().unwrap()];
        assert_eq!(find_in(&dirs, "tool"), Some(dir.join("tool")));
        assert_eq!(find_in(&dirs, "other"), None);
        assert_eq!(find_in(&[], "tool"), None);
        // A directory of that name is not a program.
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        assert_eq!(find_in(&dirs, "folder"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_is_run_to_its_end_fed_and_cut_off_at_its_limit() {
        let shell = Path::new("/bin/sh");
        let done = run(
            shell,
            &["-c", "echo said; echo oops >&2; exit 3"],
            None,
            Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(done.status.code(), Some(3));
        assert_eq!(text(&done.stdout), "said");
        assert_eq!(text(&done.stderr), "oops");
        let cat = Path::new("/bin/cat");
        let fed = run(cat, &[], Some("rules"), Duration::from_secs(10)).unwrap();
        assert_eq!(text(&fed.stdout), "rules");
        // The environment of the daemon does not reach the program: only the locale does.
        let env = run(shell, &["-c", "env"], None, Duration::from_secs(10)).unwrap();
        let listed = text(&env.stdout);
        assert!(listed.contains("LC_ALL=C"));
        assert!(!listed.contains("HOME="));
        let started = Instant::now();
        let error = run(shell, &["-c", "sleep 30"], None, Duration::from_millis(200)).unwrap_err();
        assert!(error.contains("did not finish"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(run(
            Path::new("/nonexistent/tool"),
            &[],
            None,
            Duration::from_secs(1)
        )
        .is_err());
    }

    #[test]
    fn what_a_program_wrote_is_cut_for_the_log() {
        assert_eq!(text(b"  a line \n"), "a line");
        assert_eq!(text(&[b'x'; 1000]).len(), 300);
    }
}
