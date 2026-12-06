//! Linux: what the engine for the mesh alone (组网 while the proxy is off, mesh-status.md 只开组网) needs of the machine,
//! made and removed by the core, which runs as root in the daemon (`apps/linux-daemon`, `CAP_NET_ADMIN`):
//!
//! - the TUN device ([`create`]): `anxmeshN`, not persistent, so that it goes with its descriptor, and with it its routes
//!   and the name resolution settings systemd-resolved keeps for it. Whatever the daemon does, a clean stop, a crash or
//!   a kill, nothing of it stays. It has only the tunnel's own addresses (`198.18.0.1`, `fd00:4e43::1`, host addresses),
//!   no route until the engine names the mesh's;
//! - the routes ([`add_route`], [`delete_route`]), made with `ip`; the caller carries only what
//!   `mesh_only::carried_routes` lets through (private ranges, never a default route). A route is added, never
//!   replaced: one that is already there (the local network's, with the same prefix) is an error, not overwritten;
//! - the internal domain names ([`apply_dns`]): the mesh's suffixes and reverse zones are routing-only domains
//!   (`~mesh.internal`) of the device's own link in systemd-resolved, pointing at the mesh's DNS servers, so that every
//!   other name keeps the machine's DNS. Where systemd-resolved is not what the machine uses, `resolvectl` fails and
//!   that is reported (`network.local_dns`, `write_failed`), never ignored;
//! - the inbound guard ([`install_guard`]): an nftables table that drops what arrives on the device unless it answers
//!   what this machine sent, and what would be forwarded through it, so that mesh members reach none of the machine's
//!   services (the Windows firewall rules do the same);
//! - the engine's own sockets ([`protect_sockets`]) follow the machine's default route as it is when each is made, so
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

use engine_embedded::protect::{set_socket_protector, RawSocketHandle};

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

/// One call of `ip` or `nft`.
const CONFIG_TIMEOUT: Duration = Duration::from_secs(10);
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

/// A TUN device made for the mesh alone. Its descriptor is the caller's to close (that removes the device).
#[derive(Debug)]
pub struct Device {
    pub fd: RawFd,
    pub name: String,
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
    configure(&name).map_err(|message| DeviceError {
        code: "other",
        message,
    })?;
    // The descriptor is the device's life from here on.
    Ok(Device {
        fd: owned.into_raw_fd(),
        name,
    })
}

fn configure(name: &str) -> Result<(), String> {
    let mtu = MTU.to_string();
    ip(&["link", "set", "dev", name, "mtu", &mtu, "up"])?;
    ip(&["addr", "add", ADDRESS_V4, "dev", name])?;
    // IPv6 may be turned off on this machine; the IPv4 half still works.
    let _ = ip(&["-6", "addr", "add", ADDRESS_V6, "dev", name]);
    Ok(())
}

/// The arguments of `ip route <verb> <cidr> dev <name>`.
fn route_args<'a>(verb: &'a str, name: &'a str, cidr: &'a str) -> Vec<&'a str> {
    let mut args = Vec::new();
    if cidr.contains(':') {
        args.push("-6");
    }
    args.extend(["route", verb, cidr, "dev", name]);
    args
}

/// Routes `cidr` to the device. An existing route of the same prefix is an error, not replaced.
pub fn add_route(name: &str, cidr: &str) -> Result<(), String> {
    ip(&route_args("add", name, cidr))
}

/// Takes the route to `cidr` through the device away.
pub fn delete_route(name: &str, cidr: &str) -> Result<(), String> {
    ip(&route_args("del", name, cidr))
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
/// the resolver's caches so that a failed lookup from before does not linger.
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
            let mut dns = own(&["dns", name]);
            dns.extend(plan.servers.iter().cloned());
            let mut domain = own(&["domain", name]);
            domain.extend(resolved_domains(plan));
            calls.push(dns);
            calls.push(domain);
            // Only the domains above go to the mesh's servers; the link is never the machine's default route.
            calls.push(own(&["default-route", name, "no"]));
        }
        None => calls.push(own(&["revert", name])),
    }
    calls.push(own(&["flush-caches"]));
    calls
}

/// Puts `plan` on the device's link in systemd-resolved, or removes what is there (`None`). An error says why the names
/// cannot resolve (no `resolvectl`, systemd-resolved not running): the caller reports it and tries again later.
pub fn apply_dns(name: &str, plan: Option<&Plan>) -> Result<Applied, String> {
    let resolvectl = program("resolvectl").map_err(|error| {
        format!("the internal domain names cannot be set (systemd-resolved is needed): {error}")
    })?;
    for call in resolvectl_calls(name, plan) {
        let args: Vec<&str> = call.iter().map(String::as_str).collect();
        let output = run(&resolvectl, &args, None, DNS_TIMEOUT)?;
        if !output.status.success() {
            return Err(format!(
                "the internal domain names cannot be set (resolvectl {}): {}",
                call.join(" "),
                text(&output.stderr)
            ));
        }
    }
    Ok(Applied {
        policy_override: false,
    })
}

/// The nftables rules of the guard: what comes in on a mesh device and is not the answer to something this machine sent
/// is dropped, and so is anything that would be forwarded in from one. They go in one transaction, replacing the table
/// of an earlier run.
pub fn ruleset() -> String {
    format!(
        "add table inet {TABLE}\n\
         delete table inet {TABLE}\n\
         table inet {TABLE} {{\n\
         \tchain input {{\n\
         \t\ttype filter hook input priority -10; policy accept;\n\
         \t\tiifname \"{DEVICE_PREFIX}*\" ct state established,related accept\n\
         \t\tiifname \"{DEVICE_PREFIX}*\" drop\n\
         \t}}\n\
         \tchain forward {{\n\
         \t\ttype filter hook forward priority -10; policy accept;\n\
         \t\tiifname \"{DEVICE_PREFIX}*\" drop\n\
         \t}}\n\
         }}\n"
    )
}

/// Puts the guard in place.
pub fn install_guard() -> Result<(), String> {
    let nft = program("nft").map_err(|error| {
        format!("the inbound guard could not be set (nftables is needed): {error}")
    })?;
    let output = run(&nft, &["-f", "-"], Some(&ruleset()), CONFIG_TIMEOUT)?;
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
    let Ok(nft) = program("nft") else {
        return Ok(());
    };
    let output = run(
        &nft,
        &["delete", "table", "inet", TABLE],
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

/// Binds the engine's sockets to the interface of the machine's default route as it is when each one is made, so that
/// they never loop into the device and follow a network change (Wi-Fi to Ethernet) with no restart. With no default
/// route (the network is not up yet) a socket stays unbound and follows the routing table, which has no default route
/// through the device either.
pub fn protect_sockets() {
    set_socket_protector(Some(Arc::new(
        move |socket: RawSocketHandle, _target: std::net::SocketAddr| {
            match tun_helper::default_interface() {
                Some(interface) => tun_helper::bind_to_device(socket, &interface),
                None => Ok(()),
            }
        },
    )));
}

/// Removes the socket protector [`protect_sockets`] installed.
pub fn release_sockets() {
    set_socket_protector(None);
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

fn program(name: &str) -> Result<PathBuf, String> {
    find_in(&PROGRAM_DIRS, name).ok_or_else(|| format!("{name} is not installed"))
}

/// What a program wrote, fit for a log line: one trimmed line's worth, at most 300 characters.
fn text(bytes: &[u8]) -> String {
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
fn run(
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

    fn plan() -> Plan {
        Plan {
            namespaces: vec![".mesh.internal".into(), ".144.144.10.in-addr.arpa".into()],
            servers: vec!["198.18.0.2".into(), "fd00::53".into()],
            search: Some("eu.mesh.internal".into()),
        }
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
            ["route", "add", "10.144.144.0/24", "dev", "anxmesh0"]
        );
        assert_eq!(
            route_args("del", "anxmesh0", "fd00:1::/64"),
            ["-6", "route", "del", "fd00:1::/64", "dev", "anxmesh0"]
        );
        // `replace` would take over the local network's own route of the same prefix.
        assert!(!route_args("add", "anxmesh0", "10.0.0.0/8").contains(&"replace"));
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
    fn the_resolver_is_told_the_servers_the_domains_and_that_the_link_is_no_default() {
        let calls = resolvectl_calls("anxmesh0", Some(&plan()));
        assert_eq!(
            calls,
            [
                vec!["dns", "anxmesh0", "198.18.0.2", "fd00::53"],
                vec![
                    "domain",
                    "anxmesh0",
                    "eu.mesh.internal",
                    "~mesh.internal",
                    "~144.144.10.in-addr.arpa"
                ],
                vec!["default-route", "anxmesh0", "no"],
                vec!["flush-caches"],
            ]
        );
        assert_eq!(
            resolvectl_calls("anxmesh0", None),
            [vec!["revert", "anxmesh0"], vec!["flush-caches"]]
        );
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
            .find("iifname \"anxmesh*\" drop")
            .expect("the rest is dropped");
        assert!(
            accept < dropped,
            "the answers are let in before the rest is dropped"
        );
        // Forwarding through the device is dropped too, and the rules match the device names `create` makes.
        assert_eq!(rules.matches("iifname \"anxmesh*\" drop").count(), 2);
        assert!(DEVICE_PATTERN.starts_with(DEVICE_PREFIX));
        assert!(rules.contains("hook input") && rules.contains("hook forward"));
        // Nothing but the guard's own table is named.
        assert_eq!(rules.matches("table inet").count(), 3);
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
