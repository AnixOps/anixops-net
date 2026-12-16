//! Internal domain names (内网域名) while the engine runs for the 组网 mesh alone (mesh-status.md `tunnel.dns`, R28):
//! the adapter for the mesh alone announces no DNS, so each suffix the engine names is sent to the mesh's DNS server
//! with a Name Resolution Policy Table rule, and every other name keeps the device's own DNS. Also:
//!
//! - the suffixes are held to a mesh's own namespace ([`internal_suffix`]): at least two labels under `internal`
//!   (`mesh.internal`), since a rule applies to every program and user of the device, and a suffix such as `com`
//!   would hand the device's lookups to whoever runs the network;
//! - the reverse zones the engine names among them (`*.in-addr.arpa`, `*.ip6.arpa`; the kernel derives them from the
//!   network's ranges and the private allowlist, core#375) go to the same server ([`reverse_zone`]), so that a mesh
//!   address reads back as its name; the client derives none itself, and takes only a zone wholly inside the private
//!   allowlist ([`PRIVATE_RANGES_V4`], [`PRIVATE_RANGES_V6`]: intranet-mesh §15.4), so that a rule can never send the
//!   reverse lookups of public addresses to the mesh's server;
//! - a bare host name resolves in the device's own region: the region's suffix (`eu.mesh.internal`) is the mesh
//!   adapter's connection suffix, which Windows appends to a single-label name;
//! - the DNS cache is cleared after each change, so that a failed lookup from before does not linger;
//! - rules a domain's group policy sets make Windows ignore the device's own, which is reported ([`Applied`]).
//!
//! The rules carry one fixed comment and only those are ever removed. They are machine-wide, and the core runs once
//! per machine (the Windows service), so it alone changes them: [`MeshDns`] while the engine for the mesh alone runs,
//! [`clear_leftovers`] for rules a crash left behind (before the first engine starts), and the uninstaller
//! ([`remove_rules`]).
//!
//! Only one network is joined at a time (`mesh::set_joined`), so every suffix goes to the same servers; networks
//! joined side by side would need each network's suffixes on its own servers.
//!
//! The planning (what a rule may name, what the page is told) is the same everywhere and is tested everywhere; only
//! [`apply`] and the leftovers need Windows.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde_json::{json, Value};

/// The mesh adapter's name (platform-windows `WindowsTunSettings::default().adapter_name`, which the proxy's adapter
/// shares); the test `the_adapter_name_is_the_kernels` holds it to the kernel's value.
pub const ADAPTER_NAME: &str = "AnixOps Net";

/// Marks the rules this program adds, and only those.
pub const COMMENT: &str = "AnixOps Net mesh";

/// The label every internal suffix ends in (`mesh.internal`, R28).
const PARENT_LABEL: &str = "internal";

/// The adapter's fixed interface GUID (platform-windows `tun::ADAPTER_GUID`, which the proxy's adapter shares). Its
/// connection suffix is kept by GUID, also while no adapter exists: taken away by GUID too, it cannot pass from a
/// crashed engine for the mesh alone to the next adapter, the proxy's included.
pub const ADAPTER_GUID: &str = "{4E3C5B8A-7D21-4F0B-9A6E-1C2D3E4F5A6B}";

/// Removes this program's rules, then sets the adapter's connection suffix (or takes it away, by GUID too), adds one
/// rule per namespace, clears the DNS cache and answers whether a group policy sets the rules (`policy`) or the
/// device's own rules apply (`local`). The values come through the environment, never through the script's text.
#[cfg(windows)]
const SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
$comment = $env:ANIXOPS_MESH_DNS_COMMENT
Get-DnsClientNrptRule | Where-Object { $_.Comment -eq $comment } | ForEach-Object { Remove-DnsClientNrptRule -Name $_.Name -Force }
$adapters = if ($env:ANIXOPS_MESH_DNS_INDEX) { @(Get-DnsClient -InterfaceIndex ([int]$env:ANIXOPS_MESH_DNS_INDEX)) } else { @(Get-DnsClient -InterfaceAlias $env:ANIXOPS_MESH_DNS_ADAPTER -ErrorAction SilentlyContinue) }
foreach ($adapter in $adapters) {
  if ($env:ANIXOPS_MESH_DNS_SEARCH) {
    Set-DnsClient -InterfaceIndex $adapter.InterfaceIndex -ConnectionSpecificSuffix $env:ANIXOPS_MESH_DNS_SEARCH
  } else {
    Set-DnsClient -InterfaceIndex $adapter.InterfaceIndex -ResetConnectionSpecificSuffix
  }
}
if (-not $env:ANIXOPS_MESH_DNS_SEARCH) {
  $interface = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$env:ANIXOPS_MESH_DNS_GUID"
  if ((Test-Path $interface) -and (Get-ItemProperty -Path $interface -Name Domain -ErrorAction SilentlyContinue).Domain) {
    Set-ItemProperty -Path $interface -Name Domain -Value ''
  }
}
$servers = @($env:ANIXOPS_MESH_DNS_SERVERS -split ',' | Where-Object { $_ })
foreach ($namespace in @($env:ANIXOPS_MESH_DNS_NAMESPACES -split ',' | Where-Object { $_ })) {
  Add-DnsClientNrptRule -Namespace $namespace -NameServers $servers -Comment $comment | Out-Null
}
Clear-DnsClientCache
$policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows NT\DNSClient\DnsPolicyConfig'
if ((Test-Path $policy) -and @(Get-ChildItem $policy).Count -gt 0) { 'policy' } else { 'local' }"#;

/// How long writing the rules may take before PowerShell is killed (a failed write is tried again after a wait).
#[cfg(windows)]
const WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long removing them may take: engine stops wait for it while the backend is held.
#[cfg(windows)]
const REMOVE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The rules for the internal domain names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// NRPT namespaces: each suffix (`.eu.mesh.internal`, which also covers its subdomains) and each reverse zone the
    /// engine names (`.144.144.10.in-addr.arpa`).
    pub namespaces: Vec<String>,
    /// The mesh's DNS servers, IPv4 first.
    pub servers: Vec<String>,
    /// The device's own region's suffix (`eu.mesh.internal`), for bare host names.
    pub search: Option<String>,
}

/// What the engine named and the rules leave out, for the log and the page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Names that are neither a mesh's suffix nor a reverse zone, as plain text.
    pub suffixes: Vec<String>,
    /// DNS servers outside the private ranges and the tunnel's own ([`dns_server_allowed`]): a rule never sends the device's lookups, and a
    /// route never sends its traffic, to a public address because a network's configuration names one.
    pub servers: Vec<String>,
}

/// The rules for the engine's `domains` (`tunnel.dns.matchDomains`: the mesh's suffixes and the reverse zones the
/// kernel derived) answered by `servers`, with the device's own name `own_domain` (`self.domain`) for bare host
/// names. `None` when no name or no server is left.
pub fn plan(
    domains: &[String],
    servers: &[String],
    own_domain: Option<&str>,
) -> (Option<Plan>, LeftOut) {
    let mut left_out = LeftOut::default();
    let mut suffixes: Vec<String> = Vec::new();
    let mut zones: Vec<String> = Vec::new();
    for domain in domains {
        if let Some(suffix) = internal_suffix(domain) {
            if !suffixes.contains(&suffix) {
                suffixes.push(suffix);
            }
        } else if let Some(zone) = reverse_zone(domain) {
            if !zones.contains(&zone) {
                zones.push(zone);
            }
        } else if !domain.trim().is_empty() {
            left_out.suffixes.push(printable(domain));
        }
    }
    let mut addresses: Vec<IpAddr> = Vec::new();
    for address in servers
        .iter()
        .filter_map(|server| server.trim().parse::<IpAddr>().ok())
    {
        if !dns_server_allowed(address) {
            let text = printable(&address.to_string());
            if !left_out.servers.contains(&text) {
                left_out.servers.push(text);
            }
        } else if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    // An IPv4 server first: one reached over IPv6 alone fails on a device without IPv6.
    addresses.sort_by_key(IpAddr::is_ipv6);
    let servers: Vec<String> = addresses.iter().map(IpAddr::to_string).collect();
    if (suffixes.is_empty() && zones.is_empty()) || servers.is_empty() {
        return (None, left_out);
    }
    let search = own_domain
        .and_then(|domain| domain.split_once('.').map(|(_, region)| region))
        .and_then(plain_name)
        .filter(|region| {
            suffixes
                .iter()
                .any(|suffix| region == suffix || region.ends_with(&format!(".{suffix}")))
        });
    let namespaces = suffixes
        .iter()
        .chain(&zones)
        .map(|name| format!(".{name}"))
        .collect();
    (
        Some(Plan {
            namespaces,
            servers,
            search,
        }),
        left_out,
    )
}

/// The longest name a suffix may be (core#370, the panel's limit too).
const NAME_MAX: usize = 172;

/// `domain` as a plain lowercase DNS name (core#370): ASCII labels of letters, digits and hyphens (Punycode `xn--`
/// included), 1–63 bytes each, not starting or ending with a hyphen, at most [`NAME_MAX`] bytes in all; one trailing
/// dot is dropped. A leading dot, an empty label or a second trailing dot makes it no name.
fn plain_name(domain: &str) -> Option<String> {
    let domain = domain.trim();
    let domain = domain
        .strip_suffix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase();
    let plain = !domain.is_empty()
        && domain.len() <= NAME_MAX
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
    plain.then_some(domain)
}

/// `domain` as a mesh's suffix: a plain name of at least two labels whose last is `internal` (`mesh.internal`,
/// `eu.mesh.internal`). A single label (`internal`, `com`, `local`), the root, a public suffix (`com`, `co.uk`) and
/// the reverse lookup tree (`arpa`) are never one.
pub fn internal_suffix(domain: &str) -> Option<String> {
    plain_name(domain).filter(|name| {
        name.rsplit_once('.')
            .is_some_and(|(_, last)| last == PARENT_LABEL)
    })
}

/// The private IPv4 ranges (intranet-mesh §15.4) a reverse zone must lie wholly inside, as (address, prefix length):
/// 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 and 100.64.0.0/10.
const PRIVATE_RANGES_V4: [(u32, u32); 4] = [
    (0x0a00_0000, 8),
    (0xac10_0000, 12),
    (0xc0a8_0000, 16),
    (0x6440_0000, 10),
];

/// The private IPv6 ranges (intranet-mesh §15.4) a reverse zone must lie wholly inside, as (address, prefix length):
/// fc00::/7 (unique local addresses, so both `c.f.ip6.arpa` and `d.f.ip6.arpa`).
const PRIVATE_RANGES_V6: [(u128, u32); 1] = [(0xfc00_u128 << 112, 7)];

/// Whether the range `address`/`length` lies wholly inside the private ranges ([`PRIVATE_RANGES_V4`],
/// [`PRIVATE_RANGES_V6`]: 10/8, 172.16/12, 192.168/16, 100.64/10, fc00::/7): at least as long as the range and with its
/// leading bits. The one test for what a route or a DNS server of the adapter for the mesh alone may be. An IPv6
/// address that embeds an IPv4 one (`::ffff:10.0.0.1`) is no private address.
pub fn private_prefix(address: IpAddr, length: u8) -> bool {
    match address {
        IpAddr::V4(address) => {
            let length = u32::from(length);
            length <= 32
                && PRIVATE_RANGES_V4.iter().any(|&(base, range)| {
                    length >= range && (u32::from(address) ^ base) >> (32 - range) == 0
                })
        }
        IpAddr::V6(address) => {
            let length = u32::from(length);
            length <= 128
                && PRIVATE_RANGES_V6.iter().any(|&(base, range)| {
                    length >= range && (u128::from(address) ^ base) >> (128 - range) == 0
                })
        }
    }
}

/// The range the engine's own tunnel DNS addresses lie in (`198.18.0.2`, `fd00::53`; the kernel's
/// `TUNNEL_DNS_SERVERS`): the tunnel answers them itself, so they are no address of anyone's server.
const TUNNEL_DNS_V4: (u32, u32) = (0xc612_0000, 15);

/// Whether `address` may be a DNS server of the rules, and a host route of the adapter: a private address
/// ([`private_prefix`]) or one of the engine's own tunnel DNS addresses (198.18.0.0/15; `fd00::53` is private). Any
/// other, a public one above all, is refused: it would take the lookups, and with the route the traffic, of
/// the whole device to wherever a network's configuration says.
pub fn dns_server_allowed(address: IpAddr) -> bool {
    let host = if address.is_ipv4() { 32 } else { 128 };
    private_prefix(address, host)
        || matches!(address, IpAddr::V4(v4)
            if (u32::from(v4) ^ TUNNEL_DNS_V4.0) >> (32 - TUNNEL_DNS_V4.1) == 0)
}

/// The engine's own tunnel DNS addresses (the kernel's `TUNNEL_DNS_SERVERS`), as the host routes the mesh alone puts
/// on its adapter.
const TUNNEL_DNS_HOSTS: [&str; 2] = ["198.18.0.2/32", "fd00::53/128"];

/// Whether `route` (CIDR text) is the host route of one of the engine's own tunnel DNS addresses. Such a route must
/// reach the tunnel whatever else the machine has: `fd00::53` lies inside an `fd00::/64` LAN's range, yet nothing of
/// the LAN's is at that address (mesh-status.md `tunnel.dns`: both addresses route into the tunnel). The overlap
/// check, which keeps a range the machine already has off the adapter, therefore never applies to them.
pub fn is_tunnel_dns_host_route(route: &str) -> bool {
    let route = route.trim();
    TUNNEL_DNS_HOSTS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(route))
}

/// `domain` as a reverse zone the engine named (core#375): a plain name under `in-addr.arpa` with one to four
/// decimal labels of 0–255 (an IPv4 prefix of /8 or longer), or under `ip6.arpa` with two to 32 single hexadecimal
/// labels (an IPv6 prefix of /7 or longer, which the kernel spreads over the zones of /8). The trees themselves
/// (`in-addr.arpa`, `ip6.arpa`, `arpa`) and anything wider are never one. Besides, the zone's prefix (its labels
/// reversed, 8 bits per IPv4 label and 4 per IPv6 label) must lie wholly inside one private range of
/// [`PRIVATE_RANGES_V4`] / [`PRIVATE_RANGES_V6`]: at least as long as the range and with its leading bits (`172` is
/// wider than 172.16/12 and so refused, `16.172` is accepted, `15.172` is not).
pub fn reverse_zone(domain: &str) -> Option<String> {
    let name = plain_name(domain)?;
    let (labels, ipv4) = match name.strip_suffix(".in-addr.arpa") {
        Some(labels) => (labels, true),
        None => (name.strip_suffix(".ip6.arpa")?, false),
    };
    let labels: Vec<&str> = labels.split('.').collect();
    let fits = if ipv4 {
        (1..=4).contains(&labels.len())
            && labels.iter().all(|label| {
                label.len() <= 3
                    && label.bytes().all(|byte| byte.is_ascii_digit())
                    && (label.len() == 1 || !label.starts_with('0'))
                    && label.parse::<u16>().is_ok_and(|value| value <= 255)
            })
    } else {
        (2..=32).contains(&labels.len())
            && labels
                .iter()
                .all(|label| label.len() == 1 && label.bytes().all(|byte| byte.is_ascii_hexdigit()))
    };
    if !fits {
        return None;
    }
    // The labels are the prefix's leading octets / nibbles, last label first.
    let inside = if ipv4 {
        let prefix = labels
            .iter()
            .rev()
            .enumerate()
            .fold(0u32, |prefix, (at, label)| {
                prefix | (label.parse::<u32>().unwrap_or(0) << (24 - 8 * at))
            });
        let length = 8 * labels.len() as u32;
        PRIVATE_RANGES_V4
            .iter()
            .any(|&(base, range)| length >= range && (prefix ^ base) >> (32 - range) == 0)
    } else {
        let prefix = labels
            .iter()
            .rev()
            .enumerate()
            .fold(0u128, |prefix, (at, label)| {
                let nibble = label
                    .chars()
                    .next()
                    .and_then(|c| c.to_digit(16))
                    .unwrap_or(0);
                prefix | (u128::from(nibble) << (124 - 4 * at))
            });
        let length = 4 * labels.len() as u32;
        PRIVATE_RANGES_V6
            .iter()
            .any(|&(base, range)| length >= range && (prefix ^ base) >> (128 - range) == 0)
    };
    inside.then_some(name)
}

/// Text from the engine fit for the log and the page: printable ASCII, at most 64 characters.
fn printable(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|character| character.is_ascii_graphic())
        .take(64)
        .collect()
}

/// Whether the rules' servers are all IPv6 and none can be reached from this device (IPv6 is off, or nothing routes
/// to them), so that the names cannot resolve although the rules are in place. `reachable` tells for one server.
pub fn ipv6_only_unreachable(plan: &Plan, reachable: impl Fn(IpAddr) -> bool) -> bool {
    let servers: Vec<IpAddr> = plan
        .servers
        .iter()
        .filter_map(|server| server.parse().ok())
        .collect();
    !servers.is_empty()
        && servers.iter().all(IpAddr::is_ipv6)
        && !servers.iter().any(|server| reachable(*server))
}

/// Whether this device can send to `server` on the DNS port: a socket of its family opens and a route leads there.
/// Nothing is sent.
pub fn reachable(server: IpAddr) -> bool {
    let local: std::net::SocketAddr = if server.is_ipv6() {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv4Addr::UNSPECIFIED, 0).into()
    };
    std::net::UdpSocket::bind(local)
        .and_then(|socket| socket.connect((server, 53)))
        .is_ok()
}

/// What putting rules in place found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    /// A group policy sets the name resolution rules, so Windows ignores the device's own.
    pub policy_override: bool,
}

/// Puts `plan` in place of this program's earlier rules on the mesh adapter `interface` (its index; `None` finds it
/// by name); `None` only removes them. Called only by the one process that runs the core.
#[cfg(windows)]
pub fn apply(plan: Option<&Plan>, interface: Option<u32>) -> Result<Applied, String> {
    let (namespaces, servers, search) = plan
        .map(|plan| {
            (
                plan.namespaces.join(","),
                plan.servers.join(","),
                plan.search.clone().unwrap_or_default(),
            )
        })
        .unwrap_or_default();
    // Bounded: a PowerShell that hangs (WMI/CIM, at boot) must not hold whoever waits for it for ever. Removing is
    // shorter, as it runs while a lock is held (engine stops) and a missed removal is retried.
    let timeout = if plan.is_some() {
        WRITE_TIMEOUT
    } else {
        REMOVE_TIMEOUT
    };
    let mut command = super::system_programs::powershell(SCRIPT)?;
    command
        .env("ANIXOPS_MESH_DNS_COMMENT", COMMENT)
        .env("ANIXOPS_MESH_DNS_NAMESPACES", namespaces)
        .env("ANIXOPS_MESH_DNS_SERVERS", servers)
        .env("ANIXOPS_MESH_DNS_SEARCH", search)
        .env(
            "ANIXOPS_MESH_DNS_INDEX",
            interface.map(|index| index.to_string()).unwrap_or_default(),
        )
        .env("ANIXOPS_MESH_DNS_ADAPTER", ADAPTER_NAME)
        .env("ANIXOPS_MESH_DNS_GUID", ADAPTER_GUID);
    let output = super::system_programs::run(command, timeout)
        .map_err(|error| format!("the name resolution rules could not be set: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "the name resolution rules could not be set: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(Applied {
        policy_override: String::from_utf8_lossy(&output.stdout).trim() == "policy",
    })
}

/// Removes this program's rules and the connection suffix kept for the adapter's GUID: what the uninstaller does
/// (`--purge`) and what [`clear_leftovers`] does before the first engine starts.
#[cfg(windows)]
pub fn remove_rules() -> Result<(), String> {
    apply(None, None).map(|_| ())
}

/// Set once the rules a crash left behind are gone.
#[cfg(windows)]
static LEFTOVERS_CLEARED: AtomicBool = AtomicBool::new(false);

/// Removes the rules a crash left behind, once per process, before the first engine on the mesh adapter starts (the
/// one for the mesh alone or the proxy's in TUN mode: the connection suffix kept for the adapter's GUID would
/// otherwise pass to the proxy's adapter). Called outside the backend's lock. The core is the only program that
/// makes these rules, and runs once per machine, so whatever is there when it starts is a leftover. A removal that
/// failed is tried again at the next call ([`leftovers_possible`] also asks for one); `log` is told.
#[cfg(windows)]
pub fn clear_leftovers(log: &dyn Fn(&str)) {
    // One removal at a time: a second caller waits for the first and then finds the work done, so that a removal
    // still running cannot take rules the engine wrote meanwhile.
    let mut next_try = CLEARING.lock().unwrap_or_else(|e| e.into_inner());
    if next_try.is_some_and(|at| Instant::now() < at) {
        return;
    }
    clear_leftovers_with(&LEFTOVERS_CLEARED, remove_rules, log);
    // A removal that fails (PowerShell cut off, no rights) is not tried at every call: the supervisor asks every two
    // seconds, and each try can take as long as its limit.
    *next_try = (!LEFTOVERS_CLEARED.load(Ordering::Acquire))
        .then(|| Instant::now() + std::time::Duration::from_secs(30));
}

/// Serializes [`clear_leftovers`], and holds when it may try again after a failure.
#[cfg(windows)]
static CLEARING: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

/// Whether rules a crash (or a removal that failed) may have left are still to be removed ([`clear_leftovers`]).
#[cfg(windows)]
pub fn leftovers_pending() -> bool {
    !LEFTOVERS_CLEARED.load(Ordering::Acquire)
}

/// A removal of this program's rules failed or was cut short (a PowerShell that timed out, an engine that stopped
/// while a write ran): what is there is a leftover again, and the next [`clear_leftovers`] removes it.
#[cfg(windows)]
pub fn leftovers_possible() {
    LEFTOVERS_CLEARED.store(false, Ordering::Release);
}

/// [`clear_leftovers`] with the removal given: answers whether the rules were removed now.
pub fn clear_leftovers_with(
    cleared: &AtomicBool,
    remove: impl FnOnce() -> Result<(), String>,
    log: &dyn Fn(&str),
) -> bool {
    if cleared.load(Ordering::Acquire) {
        return false;
    }
    match remove() {
        Ok(()) => {
            cleared.store(true, Ordering::Release);
            true
        }
        Err(error) => {
            log(&error);
            false
        }
    }
}

/// The wait before a failed write is tried again: 5 s, 10 s, 20 s, 40 s, then every 60 s (`attempt` counts from 0).
pub fn retry_wait(attempt: u32) -> std::time::Duration {
    const FIRST: std::time::Duration = std::time::Duration::from_secs(5);
    const MAX: std::time::Duration = std::time::Duration::from_secs(60);
    FIRST
        .checked_mul(1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX))
        .map_or(MAX, |wait| wait.min(MAX))
}

/// The rules while the engine for the mesh alone runs: what is in place, what the engine named that they leave out,
/// and a write that failed, which is tried again after a growing wait ([`retry_wait`]) and shown on the 组网 page
/// meanwhile.
#[derive(Debug, Default)]
pub struct MeshDns {
    applied: Option<Plan>,
    outcome: Option<Applied>,
    pub left_out: LeftOut,
    failure: Option<Failure>,
    /// The servers are IPv6 only and this device reaches none of them.
    pub ipv6_unavailable: bool,
}

#[derive(Debug)]
struct Failure {
    plan: Option<Plan>,
    attempt: u32,
    retry_at: Instant,
}

impl MeshDns {
    /// Whether `plan` is to be written now: it differs from what is in place, or a failed write of it is due again.
    pub fn due(&self, plan: &Option<Plan>, now: Instant) -> bool {
        match &self.failure {
            None => *plan != self.applied,
            Some(failure) => !(failure.plan == *plan && now < failure.retry_at),
        }
    }

    /// Puts `plan` in place with `apply` when [`MeshDns::due`]. `log` is told once per new failure and when a retry
    /// works.
    pub fn update(
        &mut self,
        plan: Option<Plan>,
        now: Instant,
        apply: impl FnOnce(Option<&Plan>) -> Result<Applied, String>,
        log: &dyn Fn(&str),
    ) {
        if !self.due(&plan, now) {
            return;
        }
        let result = apply(plan.as_ref());
        self.record(plan, now, result, log);
    }

    /// What writing `plan` came to (the write itself may run outside whatever lock holds this).
    pub fn record(
        &mut self,
        plan: Option<Plan>,
        now: Instant,
        result: Result<Applied, String>,
        log: &dyn Fn(&str),
    ) {
        match result {
            Ok(outcome) => {
                if self.failure.take().is_some() {
                    log("the name resolution rules are in place after a retry");
                }
                let outcome = plan.as_ref().map(|_| outcome);
                if outcome.is_some_and(|outcome| outcome.policy_override)
                    && !self.outcome.is_some_and(|known| known.policy_override)
                {
                    log("a group policy sets the name resolution rules; the device's own are ignored");
                }
                self.applied = plan;
                self.outcome = outcome;
            }
            Err(error) => {
                let attempt = match &self.failure {
                    Some(failure) if failure.plan == plan => failure.attempt.saturating_add(1),
                    _ => {
                        log(&error);
                        0
                    }
                };
                // What the failed write left is not known.
                self.applied = None;
                self.outcome = None;
                self.failure = Some(Failure {
                    plan,
                    attempt,
                    retry_at: now + retry_wait(attempt),
                });
            }
        }
    }

    /// Whether rules of this program may be in place (a failed write may have left some).
    pub fn in_place(&self) -> bool {
        self.applied.is_some() || self.failure.is_some()
    }

    /// What keeps the internal domain names from resolving, for the page ([`issues`]).
    pub fn issues(&self) -> Vec<Value> {
        issues(
            self.failure.is_some(),
            self.ipv6_unavailable,
            self.outcome,
            &self.left_out,
        )
    }
}

/// The state of the internal domain names while the engine for the mesh alone runs, as the 组网 page reads it
/// (`network.local_dns`, Windows only): `[{code, detail}]` with `write_failed` (the rules could not be put in place;
/// tried again), `ipv6_unavailable` (the servers are IPv6 only and this device reaches none, [`ipv6_only_unreachable`]),
/// `policy_override` (a group policy's rules take their place) and `suffix_refused` (suffixes outside a mesh's
/// namespace; `detail` names them).
pub fn issues(
    failed: bool,
    ipv6_unavailable: bool,
    applied: Option<Applied>,
    left_out: &LeftOut,
) -> Vec<Value> {
    let mut issues = Vec::new();
    if failed {
        issues.push(json!({ "code": "write_failed", "detail": null }));
    }
    if ipv6_unavailable {
        issues.push(json!({ "code": "ipv6_unavailable", "detail": null }));
    }
    if applied.is_some_and(|applied| applied.policy_override) {
        issues.push(json!({ "code": "policy_override", "detail": null }));
    }
    if !left_out.suffixes.is_empty() {
        issues.push(json!({ "code": "suffix_refused", "detail": left_out.suffixes.join(", ") }));
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn each_internal_suffix_goes_to_the_mesh_dns_server() {
        let (rules, left_out) = super::plan(
            &strings(&["office.internal", "EU.Mesh.Internal.", "office.internal"]),
            &strings(&["fd00::53", "198.18.0.2", "198.18.0.2"]),
            None,
        );
        let rules = rules.unwrap();
        assert_eq!(rules.namespaces, [".office.internal", ".eu.mesh.internal"]);
        assert_eq!(rules.servers, ["198.18.0.2", "fd00::53"], "IPv4 first");
        assert_eq!(left_out, LeftOut::default());
    }

    #[test]
    fn only_a_mesh_namespace_takes_a_rule() {
        for refused in [
            "com",
            "co.uk",
            "example.com",
            "internal",
            ".internal.",
            "local",
            "mesh.local",
            "arpa",
            "in-addr.arpa",
            "home.arpa",
            "10.in-addr.arpa",
            "internal.com",
            ".",
            "",
        ] {
            assert_eq!(internal_suffix(refused), None, "{refused:?}");
        }
        assert_eq!(
            internal_suffix("mesh.internal").as_deref(),
            Some("mesh.internal")
        );
        assert_eq!(
            internal_suffix("EU.mesh.internal.").as_deref(),
            Some("eu.mesh.internal")
        );
        let (rules, left_out) = super::plan(
            &strings(&["com", "mesh.internal", "in-addr.arpa", "local"]),
            &strings(&["198.18.0.2"]),
            None,
        );
        assert_eq!(rules.unwrap().namespaces, [".mesh.internal"]);
        assert_eq!(left_out.suffixes, ["com", "in-addr.arpa", "local"]);
        // Nothing left: no rules at all, and the page names what was refused.
        let (rules, left_out) = super::plan(&strings(&["com"]), &strings(&["198.18.0.2"]), None);
        assert_eq!(rules, None);
        assert_eq!(
            issues(false, false, None, &left_out),
            [json!({ "code": "suffix_refused", "detail": "com" })]
        );
    }

    #[test]
    fn a_suffix_is_held_to_the_spec_names() {
        // Punycode labels, and hyphens inside a label.
        assert_eq!(
            internal_suffix("xn--bcher-kva.mesh.internal").as_deref(),
            Some("xn--bcher-kva.mesh.internal")
        );
        assert_eq!(
            internal_suffix("eu-west.mesh.internal").as_deref(),
            Some("eu-west.mesh.internal")
        );
        // One trailing dot is dropped; a leading dot, a second trailing dot or an empty label is no name.
        assert_eq!(
            internal_suffix("mesh.internal.").as_deref(),
            Some("mesh.internal")
        );
        for refused in [
            ".mesh.internal",
            "..mesh.internal",
            "mesh.internal..",
            "eu..mesh.internal",
            "-eu.mesh.internal",
            "eu-.mesh.internal",
            "mesh.-internal",
            "bücher.mesh.internal",
            "eu_west.mesh.internal",
            " ",
        ] {
            assert_eq!(internal_suffix(refused), None, "{refused:?}");
        }
        // Labels of 1–63 bytes.
        let label63 = "a".repeat(63);
        assert!(internal_suffix(&format!("{label63}.internal")).is_some());
        assert_eq!(internal_suffix(&format!("{label63}b.internal")), None);
        // 172 bytes in all, not 173.
        // Two labels of 62 bytes, then one that brings the whole name to `length` bytes.
        let name = |length: usize| {
            let long = "a".repeat(62);
            let last = length - 2 * 63 - ".internal".len();
            format!("{long}.{long}.{}.internal", "a".repeat(last))
        };
        assert_eq!(name(172).len(), 172);
        assert_eq!(name(173).len(), 173);
        assert!(internal_suffix(&name(172)).is_some());
        assert_eq!(internal_suffix(&name(173)), None);
        assert!(internal_suffix(&format!("{}.", name(172))).is_some());
    }

    #[test]
    fn what_is_not_a_plain_name_or_address_is_left_out() {
        let (rules, left_out) = super::plan(
            &strings(&[
                "office.internal",
                "a,b.internal",
                "x'; Remove-Item C:\\",
                "-bad.internal",
                "",
            ]),
            &strings(&["198.18.0.2", "not an address"]),
            None,
        );
        let rules = rules.unwrap();
        assert_eq!(rules.namespaces, [".office.internal"]);
        assert_eq!(rules.servers, ["198.18.0.2"]);
        assert_eq!(
            left_out.suffixes,
            ["a,b.internal", "x';Remove-ItemC:\\", "-bad.internal"]
        );
        assert_eq!(
            super::plan(&strings(&["office.internal"]), &[], None).0,
            None
        );
        assert_eq!(super::plan(&[], &strings(&["198.18.0.2"]), None).0, None);
    }

    #[test]
    fn a_bare_host_name_resolves_in_the_own_region() {
        let domains = strings(&["mesh.internal"]);
        let servers = strings(&["198.18.0.2"]);
        let search = |own: Option<&str>| plan(&domains, &servers, own).0.unwrap().search;
        assert_eq!(
            search(Some("par-laptop.EU.mesh.internal")).as_deref(),
            Some("eu.mesh.internal")
        );
        // A name outside the suffixes the rules cover, or none, sets no suffix.
        assert_eq!(search(Some("par-laptop.example.com")), None);
        assert_eq!(search(Some("par-laptop")), None);
        assert_eq!(search(None), None);
    }

    /// [`ADAPTER_GUID`] copies the private kernel's `tun::ADAPTER_GUID` (platform-windows, `src/tun.rs`; the kernel does
    /// not export it), pinned in the workspace `Cargo.toml` (the `rev` of the kernel). The kernel's
    /// value is `GUID { data1: 0x4e3c_5b8a, data2: 0x7d21, data3: 0x4f0b, data4: [0x9a, 0x6e, 0x1c, 0x2d, 0x3e, 0x4f,
    /// 0x5a, 0x6b] }`: whoever bumps that pin re-checks it against the new `tun.rs`, and this test fails when the copy
    /// here drifts from the literal below.
    #[test]
    fn the_adapter_guid_is_the_kernels() {
        let inner = ADAPTER_GUID
            .strip_prefix('{')
            .and_then(|guid| guid.strip_suffix('}'))
            .expect("braces around the GUID");
        let groups: Vec<&str> = inner.split('-').collect();
        assert_eq!(
            groups.iter().map(|group| group.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        let hex = |group: &str| u64::from_str_radix(group, 16).expect("hexadecimal group");
        assert_eq!(hex(groups[0]), 0x4e3c_5b8a);
        assert_eq!(hex(groups[1]), 0x7d21);
        assert_eq!(hex(groups[2]), 0x4f0b);
        let data4: Vec<u8> = [groups[3], groups[4]]
            .concat()
            .as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(data4, [0x9a, 0x6e, 0x1c, 0x2d, 0x3e, 0x4f, 0x5a, 0x6b]);
    }

    #[test]
    fn the_reverse_zones_the_engine_names_read_back_through_the_mesh() {
        for zone in [
            "10.in-addr.arpa",
            "144.10.in-addr.arpa",
            "144.144.10.in-addr.arpa",
            "5.144.144.10.in-addr.arpa",
            "0.255.10.in-addr.arpa",
            "d.f.ip6.arpa",
            "0.0.0.0.a.9.8.7.6.5.4.3.2.1.d.f.ip6.arpa",
            "D.F.IP6.ARPA.",
            "c.f.ip6.arpa",
            "C.F.IP6.ARPA.",
            "1.0.c.f.ip6.arpa",
            "16.172.in-addr.arpa",
            "31.172.in-addr.arpa",
            "5.20.172.in-addr.arpa",
            "168.192.in-addr.arpa",
            "1.168.192.in-addr.arpa",
            "64.100.in-addr.arpa",
            "127.100.in-addr.arpa",
        ] {
            assert!(reverse_zone(zone).is_some(), "{zone}");
        }
        assert_eq!(
            reverse_zone("144.144.10.IN-ADDR.ARPA.").as_deref(),
            Some("144.144.10.in-addr.arpa")
        );
        for refused in [
            "arpa",
            "in-addr.arpa",
            "ip6.arpa",
            "home.arpa",
            "f.ip6.arpa",
            "256.10.in-addr.arpa",
            "010.10.in-addr.arpa",
            "1.2.3.4.5.in-addr.arpa",
            "a.10.in-addr.arpa",
            "-1.10.in-addr.arpa",
            "fd.ip6.arpa",
            "g.f.ip6.arpa",
            ".10.in-addr.arpa",
            "10..in-addr.arpa",
            "10.in-addr.arpa..",
            "10.in-addr.arpa.com",
            // Well formed, but not wholly inside the private allowlist.
            "172.in-addr.arpa",
            "15.172.in-addr.arpa",
            "32.172.in-addr.arpa",
            "192.in-addr.arpa",
            "167.192.in-addr.arpa",
            "169.192.in-addr.arpa",
            "100.in-addr.arpa",
            "63.100.in-addr.arpa",
            "128.100.in-addr.arpa",
            "8.in-addr.arpa",
            "11.in-addr.arpa",
            "0.in-addr.arpa",
            "1.1.1.1.in-addr.arpa",
            "b.f.ip6.arpa",
            "e.f.ip6.arpa",
            "0.2.ip6.arpa",
            "8.b.d.0.1.0.0.2.ip6.arpa",
        ] {
            assert_eq!(reverse_zone(refused), None, "{refused}");
        }
        let (rules, left_out) = super::plan(
            &strings(&[
                "mesh.internal",
                "144.144.10.in-addr.arpa",
                "in-addr.arpa",
                "144.144.10.in-addr.arpa",
                "d.f.ip6.arpa",
            ]),
            &strings(&["198.18.0.2"]),
            None,
        );
        assert_eq!(
            rules.unwrap().namespaces,
            [
                ".mesh.internal",
                ".144.144.10.in-addr.arpa",
                ".d.f.ip6.arpa"
            ]
        );
        assert_eq!(left_out.suffixes, ["in-addr.arpa"]);
        // A bare host name takes a mesh's suffix, never a reverse zone.
        let (rules, _) = super::plan(
            &strings(&["144.144.10.in-addr.arpa"]),
            &strings(&["198.18.0.2"]),
            Some("host.144.144.10.in-addr.arpa"),
        );
        assert_eq!(rules.unwrap().search, None);
    }

    #[test]
    fn an_ipv6_only_resolver_this_device_cannot_reach_is_named() {
        let with = |servers: &[&str]| Plan {
            namespaces: vec![".mesh.internal".into()],
            servers: strings(servers),
            search: None,
        };
        let none = |_: IpAddr| false;
        let all = |_: IpAddr| true;
        assert!(ipv6_only_unreachable(&with(&["fd00::53"]), none));
        assert!(!ipv6_only_unreachable(&with(&["fd00::53"]), all));
        // An IPv4 server is there to fall back on.
        assert!(!ipv6_only_unreachable(
            &with(&["198.18.0.2", "fd00::53"]),
            none
        ));
        assert!(!ipv6_only_unreachable(&with(&[]), none));
        // The loopback address is reachable wherever the family is.
        assert!(reachable("127.0.0.1".parse().unwrap()));
    }

    #[test]
    fn leftovers_are_removed_once_and_a_failed_removal_is_tried_again() {
        let cleared = AtomicBool::new(false);
        let removals = Cell::new(0);
        let logged = RefCell::new(Vec::new());
        let log = |message: &str| logged.borrow_mut().push(message.to_string());
        let remove = || {
            removals.set(removals.get() + 1);
            Ok(())
        };
        // A removal that failed is logged and tried again.
        assert!(!clear_leftovers_with(
            &cleared,
            || Err("refused".into()),
            &log
        ));
        assert_eq!(*logged.borrow(), ["refused"]);
        assert!(clear_leftovers_with(&cleared, remove, &log));
        assert_eq!(removals.get(), 1);
        // Once per process.
        assert!(!clear_leftovers_with(&cleared, remove, &log));
        assert_eq!(removals.get(), 1);
    }

    #[test]
    fn a_failed_name_rule_write_is_tried_again_after_a_growing_wait() {
        use std::time::Duration;
        let plan = Some(Plan {
            namespaces: vec![".mesh.internal".into()],
            servers: vec!["198.18.0.2".into()],
            search: None,
        });
        let start = Instant::now();
        let count = Cell::new(0);
        let writes = &count;
        let logged = RefCell::new(Vec::<String>::new());
        let log = |message: &str| logged.borrow_mut().push(message.to_string());
        let fail = |_: Option<&Plan>| {
            writes.set(writes.get() + 1);
            Err::<Applied, String>("refused".into())
        };
        let work = |policy_override| {
            move |_: Option<&Plan>| {
                writes.set(writes.get() + 1);
                Ok(Applied { policy_override })
            }
        };
        let mut dns = MeshDns::default();
        dns.update(plan.clone(), start, fail, &log);
        assert_eq!(writes.get(), 1);
        assert!(dns.in_place(), "a failed write may have left rules");
        assert_eq!(
            dns.issues(),
            [json!({ "code": "write_failed", "detail": null })],
            "shown on the page"
        );
        // Not again before the wait (5 s), then once it is due.
        dns.update(plan.clone(), start + Duration::from_secs(4), fail, &log);
        assert_eq!(writes.get(), 1);
        dns.update(plan.clone(), start + Duration::from_secs(5), fail, &log);
        assert_eq!(writes.get(), 2);
        dns.update(plan.clone(), start + Duration::from_secs(14), fail, &log);
        assert_eq!(writes.get(), 2, "10 s after the second");
        // The same failure is logged once, not on every retry.
        assert_eq!(*logged.borrow(), ["refused"]);
        // New rules from the engine are tried at once.
        let other = Some(Plan {
            search: Some("eu.mesh.internal".into()),
            ..plan.clone().unwrap()
        });
        dns.update(
            other.clone(),
            start + Duration::from_secs(6),
            work(true),
            &log,
        );
        assert_eq!(writes.get(), 3);
        assert_eq!(dns.applied, other);
        assert_eq!(
            dns.issues(),
            [json!({ "code": "policy_override", "detail": null })]
        );
        // In place: nothing to write until they change.
        dns.update(other, start + Duration::from_secs(60), work(false), &log);
        assert_eq!(writes.get(), 3);
        dns.update(None, start + Duration::from_secs(61), work(false), &log);
        assert_eq!(writes.get(), 4);
        assert!(!dns.in_place());
        assert!(dns.issues().is_empty());
    }

    #[test]
    fn a_failed_write_is_tried_again_after_a_growing_wait() {
        let waits: Vec<u64> = (0..7)
            .map(|attempt| retry_wait(attempt).as_secs())
            .collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(retry_wait(u32::MAX).as_secs(), 60);
    }

    #[cfg(windows)]
    #[test]
    fn the_adapter_name_is_the_kernels() {
        assert_eq!(
            ADAPTER_NAME,
            platform_windows::tun::WindowsTunSettings::default().adapter_name
        );
    }

    #[test]
    fn the_page_reads_what_keeps_the_names_from_resolving() {
        assert!(issues(
            false,
            false,
            Some(Applied {
                policy_override: false
            }),
            &LeftOut::default()
        )
        .is_empty());
        assert_eq!(
            issues(
                true,
                true,
                Some(Applied {
                    policy_override: true
                }),
                &LeftOut {
                    suffixes: strings(&["com", "local"]),
                    ..LeftOut::default()
                }
            ),
            [
                json!({ "code": "write_failed", "detail": null }),
                json!({ "code": "ipv6_unavailable", "detail": null }),
                json!({ "code": "policy_override", "detail": null }),
                json!({ "code": "suffix_refused", "detail": "com, local" }),
            ]
        );
    }

    #[test]
    fn only_the_two_tunnel_dns_addresses_have_an_exempt_host_route() {
        for route in ["198.18.0.2/32", "fd00::53/128", " FD00::53/128 "] {
            assert!(is_tunnel_dns_host_route(route), "{route}");
        }
        for route in [
            "198.18.0.2",
            "198.18.0.3/32",
            "198.18.0.0/15",
            "fd00::53/64",
            "fd00::54/128",
            "fd00::/64",
            "192.0.2.53/32",
        ] {
            assert!(!is_tunnel_dns_host_route(route), "{route}");
        }
    }

    #[test]
    fn only_private_ranges_and_the_tunnels_own_dns_are_accepted() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        for (address, length) in [
            ("10.144.144.0", 24),
            ("10.0.0.0", 8),
            ("172.16.0.0", 12),
            ("172.31.255.1", 32),
            ("192.168.1.0", 24),
            ("100.64.0.0", 10),
            ("100.127.1.1", 32),
            ("fd00::53", 128),
            ("fc00::", 7),
            ("fd7a:115c:a1e0::", 48),
        ] {
            assert!(private_prefix(ip(address), length), "{address}/{length}");
        }
        for (address, length) in [
            ("17.0.0.0", 8),
            ("1.1.1.1", 32),
            ("8.8.8.0", 24),
            ("10.0.0.0", 7),
            ("172.32.0.0", 16),
            ("172.16.0.0", 11),
            ("100.128.0.0", 10),
            ("192.169.0.0", 16),
            ("fe80::", 64),
            ("2001:db8::", 32),
            ("::ffff:10.0.0.1", 128),
            ("fc00::", 6),
            ("10.0.0.0", 33),
        ] {
            assert!(!private_prefix(ip(address), length), "{address}/{length}");
        }
        assert!(dns_server_allowed(ip("198.18.0.2")));
        assert!(dns_server_allowed(ip("fd00::53")));
        assert!(dns_server_allowed(ip("10.1.2.3")));
        assert!(!dns_server_allowed(ip("1.1.1.1")));
        assert!(!dns_server_allowed(ip("198.20.0.2")));
        assert!(!dns_server_allowed(ip("2606:4700::1111")));
    }

    #[test]
    fn a_public_dns_server_is_left_out_of_the_rules() {
        let (rules, left_out) = super::plan(
            &strings(&["mesh.internal"]),
            &strings(&["1.1.1.1", "198.18.0.2", "2606:4700::1111"]),
            None,
        );
        assert_eq!(rules.unwrap().servers, ["198.18.0.2"]);
        assert_eq!(left_out.servers, ["1.1.1.1", "2606:4700::1111"]);
        // Nothing private left: no rule at all, so no name goes to a public server.
        let (rules, left_out) =
            super::plan(&strings(&["mesh.internal"]), &strings(&["8.8.8.8"]), None);
        assert_eq!(rules, None);
        assert_eq!(left_out.servers, ["8.8.8.8"]);
    }

    #[test]
    fn a_write_can_run_outside_the_lock_and_be_recorded_after() {
        use std::time::Duration;
        let start = Instant::now();
        let log = |_: &str| {};
        let plan = Some(Plan {
            namespaces: strings(&[".mesh.internal"]),
            servers: strings(&["198.18.0.2"]),
            search: None,
        });
        let mut dns = MeshDns::default();
        assert!(dns.due(&plan, start));
        dns.record(
            plan.clone(),
            start,
            Ok(Applied {
                policy_override: false,
            }),
            &log,
        );
        assert!(!dns.due(&plan, start), "in place");
        assert!(dns.in_place());
        assert!(dns.due(&None, start), "removing is a change too");
        // A failed write is not due before its wait is over, and then it is.
        let mut dns = MeshDns::default();
        dns.record(plan.clone(), start, Err("timed out".into()), &log);
        assert!(!dns.due(&plan, start + Duration::from_secs(4)));
        assert!(dns.due(&plan, start + Duration::from_secs(5)));
        assert!(dns.in_place(), "a failed write may have left rules");
    }

    /// Writes and removes real rules on this Windows device (needs administrator rights; CI runs it in its own
    /// step): only the rules with this program's comment go and another program's rule stays,
    /// the DNS cache is cleared, and a connection suffix kept for the adapter's GUID is taken away while no adapter
    /// exists, so that the next adapter with that GUID (the proxy's included) cannot inherit it.
    #[cfg(windows)]
    #[test]
    #[ignore = "changes this device's name resolution rules; run with --ignored as administrator"]
    fn the_rules_are_written_and_removed_on_windows() {
        let query = |script: &str| -> String {
            let output = super::super::system_programs::powershell(script)
                .unwrap()
                .env("ANIXOPS_MESH_DNS_COMMENT", COMMENT)
                .env("ANIXOPS_MESH_DNS_GUID", ADAPTER_GUID)
                .output()
                .expect("PowerShell runs");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        };
        // Cleans up even when an assertion below fails part-way (errors ignored).
        struct Cleanup;
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let script = r#"$ErrorActionPreference = 'SilentlyContinue'
Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'AnixOps CI other' -or $_.Comment -eq $env:ANIXOPS_MESH_DNS_COMMENT } | ForEach-Object { Remove-DnsClientNrptRule -Name $_.Name -Force }
$key = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$env:ANIXOPS_MESH_DNS_GUID"
if (Test-Path $key) { Set-ItemProperty -Path $key -Name Domain -Value '' }"#;
                if let Ok(mut command) = super::super::system_programs::powershell(script) {
                    let _ = command
                        .env("ANIXOPS_MESH_DNS_COMMENT", COMMENT)
                        .env("ANIXOPS_MESH_DNS_GUID", ADAPTER_GUID)
                        .output();
                }
            }
        }
        let _cleanup = Cleanup;
        let ours = r#"@(Get-DnsClientNrptRule | Where-Object { $_.Comment -eq $env:ANIXOPS_MESH_DNS_COMMENT } | ForEach-Object { $_.Namespace } | Sort-Object) -join ' '"#;
        let interface = r#"$key = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$env:ANIXOPS_MESH_DNS_GUID""#;
        // Another program's rule.
        query(
            r#"Add-DnsClientNrptRule -Namespace '.ci-other.mesh.internal' -NameServers '10.255.255.54' -Comment 'AnixOps CI other' | Out-Null"#,
        );
        let (rules, _) = super::plan(
            &strings(&["ci.mesh.internal", "255.255.10.in-addr.arpa"]),
            &strings(&["10.255.255.53"]),
            Some("host.ci.mesh.internal"),
        );
        let rules = Plan {
            search: None,
            ..rules.unwrap()
        };
        apply(Some(&rules), None).expect("the rules are written");
        assert_eq!(query(ours), ".255.255.10.in-addr.arpa .ci.mesh.internal");
        // A suffix left for the adapter's GUID by a crash (no adapter exists here), as the next start finds it.
        query(&format!(
            "{interface}; if (-not (Test-Path $key)) {{ New-Item -Path $key -Force | Out-Null }}; Set-ItemProperty -Path $key -Name Domain -Value 'eu.mesh.internal'"
        ));
        apply(None, None).expect("the rules are removed");
        assert_eq!(query(ours), "");
        assert_eq!(
            query(
                r#"@(Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'AnixOps CI other' }).Count"#
            ),
            "1",
            "another program's rule stays"
        );
        assert_eq!(
            query(&format!(
                "{interface}; (Get-ItemProperty -Path $key -Name Domain).Domain"
            )),
            "",
            "the suffix kept for the adapter's GUID is gone"
        );
        query(
            r#"Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'AnixOps CI other' } | ForEach-Object { Remove-DnsClientNrptRule -Name $_.Name -Force }"#,
        );
    }
}
