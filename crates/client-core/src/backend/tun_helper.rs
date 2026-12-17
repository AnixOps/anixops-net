//! Linux desktop TUN mode. The app stays unprivileged: a polkit helper (this same program started through `pkexec`
//! with [`HELPER_FLAG`]) creates a TUN device, gives it its address and routes and hands the open descriptor back
//! over a Unix socket, then exits. The device belongs to that descriptor, so closing it when the client
//! disconnects removes the device and its routes with no second password prompt.
//!
//! The engine's own sockets are bound to the physical interface (`SO_BINDTODEVICE`, which Linux 5.7 and later
//! allow without privileges), or they would loop back into the device.

use std::ffi::CString;
use std::fs;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use engine_embedded::protect::RawSocketHandle;

/// The argument that makes the program run as the helper; the polkit action names it.
pub const HELPER_FLAG: &str = "--tun-helper";
/// The polkit action the packaged policy defines (`io.anixops.net.tun.policy`).
pub const POLKIT_ACTION: &str = "io.anixops.net.tun";

/// The device name pattern; the kernel picks the first free number.
pub(super) const DEVICE_PATTERN: &str = "anxtun%d";
/// The interface addresses, as Android's VPN (`TunnelInterface::proxy`): the userspace stack answers on any
/// address, and DNS to 198.18.0.2 is answered by the engine.
const ADDRESS_V4: &str = "198.18.0.1/24";
const ADDRESS_V6: &str = "fd00:4e43::1/64";
/// Two halves of each address space: more specific than the default route, which stays as it was.
const ROUTES_V4: [&str; 2] = ["0.0.0.0/1", "128.0.0.0/1"];
const ROUTES_V6: [&str; 2] = ["::/1", "8000::/1"];
/// The engine's own tunnel DNS. Fake-IP answers come from it only when the system resolver asks it.
const DNS_SERVER_V4: &str = "198.18.0.2";
/// The helper's second argument: send the system's DNS queries to [`DNS_SERVER_V4`] through the device.
const DNS_FLAG: &str = "--dns";
const MIN_MTU: u32 = 1280;
const MAX_MTU: u32 = 9000;

/// The token of this module's socket protector while it is installed ([`super::mesh_sockets`]).
static PROTECTOR_TOKEN: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// Why the inbound guard of the device is not in place (`mesh_device::install_tun_guard`), while the device is open.
static GUARD_TRIED: AtomicBool = AtomicBool::new(false);
static GUARD_FAILURE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Why the proxy's TUN device has no inbound guard, `None` when it has one or no device is open. Joined networks
/// are carried by this device in TUN mode, so a missing guard leaves their members able to reach the machine's
/// other services (`inbound_unprotected`, as for the mesh alone's device).
pub fn guard_failure() -> Option<String> {
    GUARD_FAILURE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Set while the device's DNS routing to the engine (Fake-IP) took effect; see [`fake_ip_in_effect`].
static DNS_ROUTED: AtomicBool = AtomicBool::new(false);

/// True when the TUN device was opened with the system resolver pointed at the engine. False when Fake-IP is off,
/// the device is closed, or a `resolvectl` step failed (the TUN stays up, but names resolve to real addresses).
pub fn fake_ip_in_effect() -> bool {
    DNS_ROUTED.load(Ordering::Acquire)
}

/// Starts the helper through `pkexec` (the desktop asks for the administrator password), takes the TUN descriptor
/// it hands back, and binds the engine's sockets to the interface the default route used before.
///
/// `route_dns` (Fake-IP is on) also points the system resolver at the engine through the device. The device's
/// addresses and routes already carry the fake range: its own `198.18.0.0/24` is the engine's reserved first 256
/// addresses and the rest of `198.18.0.0/15` lies in the `0.0.0.0/1` route. But Fake-IP answers exist only when
/// the resolver's queries reach the engine, and a LAN resolver (a router's address) is reached through the LAN's
/// own, more specific route instead, so without this the names would resolve to real addresses and Fake-IP would
/// do nothing. With systemd-resolved the link gets the engine as its DNS server and the catch-all domain; the
/// setting goes away with the link. Without it (or without `resolvectl`) the device is used as before, and the
/// second value of the result says which `resolvectl` step failed, so the caller can log that Fake-IP is not in
/// effect ([`fake_ip_in_effect`]).
pub fn open(mtu: u32, route_dns: bool) -> Result<(RawFd, Option<String>), String> {
    let physical = default_interface().ok_or_else(|| {
        crate::refusal::coded(
            "error.no_default_route",
            "no default route: connect to a network before turning on TUN mode",
        )
    })?;
    // The Linux daemon already runs as root (its systemd unit has `CAP_NET_ADMIN` but forbids new privileges, so
    // `pkexec` could not work there, and the daemon is not a program that takes `--tun-helper`): it makes the
    // device itself, the same way the helper would. The device belongs to the descriptor, as with the helper; a
    // failure while configuring drops it, and the device with it.
    // SAFETY: plain getter.
    if unsafe { libc::geteuid() } == 0 {
        // The guard first, as for the mesh alone: it matches the device by name, so from the moment the device is up
        // nothing the engine writes into it (a mesh member's traffic included) reaches the machine unguarded. A
        // guard that cannot be set does not stop the proxy: the failure is shown (`guard_failure`) and logged.
        let guard = put_guard();
        let (device, name) = match create_device() {
            Ok(made) => made,
            Err(error) => {
                drop_guard();
                return Err(error);
            }
        };
        if let Err(error) = configure(&name, mtu) {
            drop_guard();
            return Err(error);
        }
        let warning = if route_dns {
            route_dns_to_engine(&name).err()
        } else {
            None
        };
        DNS_ROUTED.store(route_dns && warning.is_none(), Ordering::Release);
        protect_sockets(physical);
        let warning = match (warning, guard) {
            (Some(dns), Some(guard)) => Some(format!("{dns}; {guard}")),
            (dns, guard) => dns.or(guard),
        };
        return Ok((device.into_raw_fd(), warning));
    }
    let program = helper_program()?;
    let (ours, theirs) =
        UnixStream::pair().map_err(|error| format!("the helper socket failed: {error}"))?;
    let output = Command::new("pkexec")
        .arg(&program)
        .arg(HELPER_FLAG)
        .args(helper_arguments(mtu, route_dns))
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(theirs)))
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => {
                "TUN mode needs pkexec (polkit); install it or use the system proxy".to_string()
            }
            _ => format!("the TUN helper could not start: {error}"),
        })?;
    if !output.status.success() {
        // pkexec exits 126 when the password dialog is dismissed and 127 when it is not authorized.
        return Err(match output.status.code() {
            Some(126) | Some(127) => "TUN mode was not allowed".to_string(),
            _ => format!(
                "the TUN helper failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    let (fd, _device) = receive_descriptor(&ours)
        .map_err(|error| format!("the TUN device was not handed over: {error}"))?;
    protect_sockets(physical);
    // The helper reports a failed DNS step on its standard error and still hands the device over.
    let warning = Some(String::from_utf8_lossy(&output.stderr).trim().to_string())
        .filter(|text| !text.is_empty());
    DNS_ROUTED.store(route_dns && warning.is_none(), Ordering::Release);
    Ok((fd, warning))
}

/// Removes the socket protector [`open`] installed; the descriptor itself is closed by the engine.
pub fn release() {
    DNS_ROUTED.store(false, Ordering::Release);
    drop_guard();
    // Only the protector this device installed goes: one the mesh engine put in its place stays.
    let token = PROTECTOR_TOKEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(token) = token {
        super::mesh_sockets::release(token);
    }
}

/// Puts the inbound guard of the proxy's TUN devices in place; the error text when that failed.
fn put_guard() -> Option<String> {
    GUARD_TRIED.store(true, Ordering::Release);
    let failure = super::mesh_device::install_tun_guard().err();
    *GUARD_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = failure.clone();
    failure
}

/// Takes the guard away (the device is closed or never came up). Nothing to remove is not an error.
fn drop_guard() {
    *GUARD_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if GUARD_TRIED.swap(false, Ordering::AcqRel) {
        let _ = super::mesh_device::remove_tun_guard();
    }
}

fn protect_sockets(interface: String) {
    let name = Arc::new(interface);
    let token = super::mesh_sockets::install(Arc::new(
        move |socket: RawSocketHandle, _target: std::net::SocketAddr| bind_to_device(socket, &name),
    ));
    *PROTECTOR_TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(token);
}

/// Binds `socket` to the interface `interface` (`SO_BINDTODEVICE`).
pub(super) fn bind_to_device(socket: RawFd, interface: &str) -> io::Result<()> {
    // SAFETY: the name is valid for its length; the socket is the engine's, open for this call.
    let result = unsafe {
        libc::setsockopt(
            socket,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            interface.as_ptr().cast(),
            libc::socklen_t::try_from(interface.len()).unwrap_or(0),
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The program pkexec runs: the installed binary. An AppImage runs from a mount only its user can read, so it
/// cannot be its own helper.
fn helper_program() -> Result<String, String> {
    if std::env::var_os("APPIMAGE").is_some() {
        return Err(
            "TUN mode needs the .deb or tarball install; an AppImage cannot run the helper"
                .to_string(),
        );
    }
    let path = std::env::current_exe().map_err(|error| error.to_string())?;
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| "the program path is not UTF-8".to_string())
}

/// The interface of the lowest-metric IPv4 default route (`/proc/net/route`), not one of ours.
pub fn default_interface() -> Option<String> {
    let table = fs::read_to_string("/proc/net/route").ok()?;
    parse_default_interface(&table)
}

fn parse_default_interface(table: &str) -> Option<String> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (name, destination, mask, metric) = (
                fields.first()?,
                fields.get(1)?,
                fields.get(7)?,
                fields.get(6)?,
            );
            let default = *destination == "00000000" && *mask == "00000000";
            (default && !name.starts_with("anxtun") && !name.starts_with("anxmesh"))
                .then(|| (metric.parse::<u32>().unwrap_or(u32::MAX), name.to_string()))
        })
        .min()
        .map(|(_, name)| name)
}

// ---- The helper, run as root through pkexec ----

/// Runs the helper: `args` are what follows [`HELPER_FLAG`]. The descriptor goes to standard output, which must
/// be the Unix socket the app passed; anything else fails before a device is made.
pub fn run_helper(args: &[String]) -> i32 {
    match helper(args) {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            1
        }
    }
}

fn helper(args: &[String]) -> Result<(), String> {
    // SAFETY: plain getter.
    if unsafe { libc::geteuid() } != 0 {
        return Err("the TUN helper runs only through pkexec".to_string());
    }
    // The address command makes no device and hands nothing over; it is the only other thing the helper does.
    if args.first().map(String::as_str) == Some(ADDRESSES_COMMAND) {
        return run_address_command(&args[1..]);
    }
    let (mtu, route_dns) = parse_helper_arguments(args)?;
    // SAFETY: fd 1 stays open for the life of the process; it is borrowed only for this check and the send.
    let out = std::mem::ManuallyDrop::new(unsafe { UnixStream::from_raw_fd(1) });
    out.peer_addr()
        .map_err(|_| "standard output must be the app's socket".to_string())?;
    let (device, name) = create_device()?;
    configure(&name, mtu)?;
    if route_dns {
        if let Err(warning) = route_dns_to_engine(&name) {
            eprintln!("{warning}");
        }
    }
    send_descriptor(&out, device.as_raw_fd(), &name)
        .map_err(|error| format!("the descriptor could not be handed over: {error}"))
    // `device` closes here; the app's copy keeps the interface.
}

/// The helper's arguments after [`HELPER_FLAG`]: the MTU, and [`DNS_FLAG`] when the resolver is to use the engine.
fn helper_arguments(mtu: u32, route_dns: bool) -> Vec<String> {
    let mut arguments = vec![mtu.to_string()];
    if route_dns {
        arguments.push(DNS_FLAG.to_string());
    }
    arguments
}

fn parse_helper_arguments(args: &[String]) -> Result<(u32, bool), String> {
    let (mtu, route_dns) = match args {
        [mtu] => (mtu, false),
        [mtu, flag] if flag == DNS_FLAG => (mtu, true),
        _ => return Err(format!("usage: {HELPER_FLAG} <mtu> [{DNS_FLAG}]")),
    };
    let mtu = mtu
        .parse::<u32>()
        .ok()
        .filter(|mtu| (MIN_MTU..=MAX_MTU).contains(mtu))
        .ok_or("the MTU must be a number from 1280 to 9000")?;
    Ok((mtu, route_dns))
}

/// The helper's address command: `addresses <device> (add=<cidr> | del=<cidr>)...`. It puts the mesh's own virtual
/// addresses on, or takes them off, a TUN device of the proxy (`anxtunN`), which the root helper may do for nothing
/// else. Everything is checked before `ip` runs ([`parse_address_arguments`]): the helper is root, and what it is
/// handed is what the unprivileged app wrote.
// TODO(kalijerry, remove if the proxy-TUN address watch is not added by 1.5.0): no caller yet; the watch that puts the
// mesh addresses on the proxy's TUN (1.4 D1 condition 4, Q3) is deferred.
pub const ADDRESSES_COMMAND: &str = "addresses";
/// The most addresses one call carries: a node holds a few (one per family and network).
const MAX_ADDRESS_CHANGES: usize = 32;

/// `name` is the name of one of the proxy's TUN devices: `anxtun` and one to four digits, nothing else (no path, no
/// space, no option).
fn tun_device_name(name: &str) -> bool {
    name.strip_prefix(super::mesh_device::TUN_PREFIX)
        .is_some_and(|digits| {
            (1..=4).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// What the address command asks for once it has passed every check.
#[derive(Debug, PartialEq, Eq)]
struct AddressRequest {
    device: String,
    add: Vec<String>,
    remove: Vec<String>,
}

fn address_usage() -> String {
    format!("usage: {HELPER_FLAG} {ADDRESSES_COMMAND} <anxtunN> (add=|del=)<address>...")
}

/// The arguments after [`ADDRESSES_COMMAND`]. The device must be a proxy TUN device name ([`tun_device_name`]); each
/// further argument is `add=` or `del=` and an address in the one form the mesh carries
/// (`mesh_device::host_address`: a canonical private host address, `/32` or `/128`, never the device's own tunnel
/// address); at least one change, at most [`MAX_ADDRESS_CHANGES`]. Anything else refuses the whole call.
fn parse_address_arguments(args: &[String]) -> Result<AddressRequest, String> {
    let [device, changes @ ..] = args else {
        return Err(address_usage());
    };
    if !tun_device_name(device) {
        return Err("the device is not one of the proxy's TUN devices".to_string());
    }
    if changes.is_empty() || changes.len() > MAX_ADDRESS_CHANGES {
        return Err(address_usage());
    }
    let (mut add, mut remove) = (Vec::new(), Vec::new());
    for change in changes {
        let (list, text) = if let Some(text) = change.strip_prefix("add=") {
            (&mut add, text)
        } else if let Some(text) = change.strip_prefix("del=") {
            (&mut remove, text)
        } else {
            return Err(address_usage());
        };
        let address = super::mesh_device::host_address(text)
            .ok_or_else(|| format!("an address the mesh does not carry was refused: {text:?}"))?;
        list.push(address);
    }
    Ok(AddressRequest {
        device: device.clone(),
        add,
        remove,
    })
}

/// The arguments after [`HELPER_FLAG`] for [`parse_address_arguments`]; `None` when a device name or an address would
/// be refused, so that a call that cannot succeed never starts the helper (and never asks for the password).
fn address_helper_arguments(
    device: &str,
    add: &[String],
    remove: &[String],
) -> Option<Vec<String>> {
    let mut arguments = vec![ADDRESSES_COMMAND.to_string(), device.to_string()];
    arguments.extend(add.iter().map(|address| format!("add={address}")));
    arguments.extend(remove.iter().map(|address| format!("del={address}")));
    parse_address_arguments(&arguments[1..])
        .ok()
        .map(|_| arguments)
}

fn run_address_command(args: &[String]) -> Result<(), String> {
    let request = parse_address_arguments(args)?;
    // Only a device that is there now, and ours by name.
    super::mesh_device::index_of(&request.device)
        .ok_or_else(|| format!("{} is not there", request.device))?;
    let outcome =
        super::mesh_device::set_addresses(&request.device, true, &request.add, &request.remove);
    match outcome.errors.first() {
        None => Ok(()),
        Some(error) => Err(error.clone()),
    }
}

/// Puts the mesh's own addresses on, and takes them off, the proxy's TUN device `device` (the proxy's TUN carries the
/// mesh itself). As root (the daemon) it is done here; otherwise through the helper, one `pkexec` for the whole
/// change. A device name or address that [`parse_address_arguments`] would refuse is refused here, before anything
/// runs.
pub fn set_addresses(device: &str, add: &[String], remove: &[String]) -> Result<(), String> {
    let arguments = address_helper_arguments(device, add, remove)
        .ok_or_else(|| "the address change was refused".to_string())?;
    // SAFETY: plain getter.
    if unsafe { libc::geteuid() } == 0 {
        return run_address_command(&arguments[1..]);
    }
    let program = helper_program()?;
    let output = Command::new("pkexec")
        .arg(&program)
        .arg(HELPER_FLAG)
        .args(&arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("the TUN helper could not start: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "the TUN helper failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// The `resolvectl` calls that make the engine this link's DNS server and the link the resolver for every name.
/// DNS over TLS and DNSSEC are switched off on the link: a global `DNSOverTLS=yes` or `DNSSEC=yes` would make
/// resolved refuse the engine's plain fake DNS server and break every lookup.
fn dns_commands(name: &str) -> [Vec<String>; 5] {
    let owned = |parts: &[&str]| parts.iter().map(|part| part.to_string()).collect();
    [
        owned(&["dns", name, DNS_SERVER_V4]),
        owned(&["domain", name, "~."]),
        owned(&["default-route", name, "yes"]),
        owned(&["dnsovertls", name, "no"]),
        owned(&["dnssec", name, "no"]),
    ]
}

/// Best effort: a machine without systemd-resolved keeps its resolver, and the engine still serves the DNS
/// that reaches it. The error names the step that failed (the TUN device stays up either way).
fn route_dns_to_engine(name: &str) -> Result<(), String> {
    for arguments in dns_commands(name) {
        let step = format!("resolvectl {}", arguments.join(" "));
        let result = Command::new("resolvectl")
            .args(&arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match result {
            Ok(status) if status.success() => {}
            Ok(status) => {
                return Err(format!(
                    "Fake-IP DNS routing is not in effect: `{step}` failed ({status})"
                ))
            }
            Err(error) => {
                return Err(format!(
                    "Fake-IP DNS routing is not in effect: `{step}` could not run ({error})"
                ))
            }
        }
    }
    Ok(())
}

fn create_device() -> Result<(OwnedFd, String), String> {
    open_device(DEVICE_PATTERN).map_err(|(what, error)| format!("{what}: {error}"))
}

/// Opens `/dev/net/tun` and makes a TUN device (no packet header) named after `pattern` (`%d` is the first free
/// number). The error says which step failed besides the system's error, whose code tells a refused access
/// (`EPERM`, `EACCES`) from the rest (the Linux mesh alone words it, `mesh_device`). The device is not persistent: it
/// goes with the last descriptor.
pub(super) fn open_device(pattern: &str) -> Result<(OwnedFd, String), (&'static str, io::Error)> {
    let path = CString::new("/dev/net/tun").expect("no NUL");
    // SAFETY: a valid path and flags.
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(("/dev/net/tun", io::Error::last_os_error()));
    }
    // SAFETY: `fd` was just opened and is owned here.
    let device = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut request = InterfaceRequest::default();
    let wanted = pattern.as_bytes();
    // One byte stays zero: the name is a C string.
    let length = wanted.len().min(libc::IFNAMSIZ - 1);
    request.name[..length].copy_from_slice(&wanted[..length]);
    request.flags = (libc::IFF_TUN | libc::IFF_NO_PI) as libc::c_short;
    // SAFETY: `request` is a properly sized `struct ifreq`.
    if unsafe { libc::ioctl(device.as_raw_fd(), TUNSETIFF, &mut request) } < 0 {
        return Err(("TUNSETIFF", io::Error::last_os_error()));
    }
    let end = request
        .name
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(request.name.len());
    let name = String::from_utf8_lossy(&request.name[..end]).into_owned();
    Ok((device, name))
}

fn configure(name: &str, mtu: u32) -> Result<(), String> {
    let mtu = mtu.to_string();
    ip(&["link", "set", "dev", name, "mtu", &mtu, "up"])?;
    ip(&["addr", "add", ADDRESS_V4, "dev", name])?;
    for route in ROUTES_V4 {
        ip(&["route", "add", route, "dev", name])?;
    }
    // IPv6 may be turned off on this machine; the IPv4 half still works.
    if ip(&["-6", "addr", "add", ADDRESS_V6, "dev", name]).is_ok() {
        for route in ROUTES_V6 {
            let _ = ip(&["-6", "route", "add", route, "dev", name]);
        }
    }
    Ok(())
}

fn ip(args: &[&str]) -> Result<(), String> {
    let output = Command::new("ip")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|error| format!("ip {}: {error}", args.join(" ")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "ip {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// `_IOW('T', 202, int)`.
const TUNSETIFF: libc::c_ulong = 0x4004_54ca;

/// `struct ifreq` with the name and the flags member of its union.
#[repr(C)]
struct InterfaceRequest {
    name: [u8; libc::IFNAMSIZ],
    flags: libc::c_short,
    _rest: [u8; 22],
}

impl Default for InterfaceRequest {
    fn default() -> Self {
        Self {
            name: [0; libc::IFNAMSIZ],
            flags: 0,
            _rest: [0; 22],
        }
    }
}

/// Sends `fd` with the device name as the message.
fn send_descriptor(socket: &UnixStream, fd: RawFd, name: &str) -> io::Result<()> {
    let mut payload = name.as_bytes().to_vec();
    let mut iov = libc::iovec {
        iov_base: payload.as_mut_ptr().cast(),
        iov_len: payload.len(),
    };
    // SAFETY: CMSG_SPACE is a pure size computation.
    let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
    let mut control = vec![0u8; space];
    // SAFETY: zeroed msghdr is valid; the pointers set below outlive the call.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &mut iov;
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = space as _;
    // SAFETY: `message` has a control buffer of CMSG_SPACE(int) bytes, so the first header fits.
    unsafe {
        let header = libc::CMSG_FIRSTHDR(&message);
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(header).cast::<RawFd>(), fd);
    }
    // SAFETY: `message` is fully initialized.
    if unsafe { libc::sendmsg(socket.as_raw_fd(), &message, 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Receives the descriptor and device name [`send_descriptor`] sent.
fn receive_descriptor(socket: &UnixStream) -> io::Result<(RawFd, String)> {
    let mut payload = vec![0u8; libc::IFNAMSIZ];
    let mut iov = libc::iovec {
        iov_base: payload.as_mut_ptr().cast(),
        iov_len: payload.len(),
    };
    // SAFETY: CMSG_SPACE is a pure size computation.
    let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
    let mut control = vec![0u8; space];
    // SAFETY: zeroed msghdr is valid; the pointers set below outlive the call.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &mut iov;
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = space as _;
    socket.set_nonblocking(true)?;
    // SAFETY: `message` is fully initialized; MSG_CMSG_CLOEXEC marks the received descriptor close-on-exec.
    let read = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut message, libc::MSG_CMSG_CLOEXEC) };
    if read < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel filled `message`; the header, when present, lies within `control`.
    let fd = unsafe {
        let header = libc::CMSG_FIRSTHDR(&message);
        if header.is_null()
            || (*header).cmsg_level != libc::SOL_SOCKET
            || (*header).cmsg_type != libc::SCM_RIGHTS
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the helper sent no descriptor",
            ));
        }
        std::ptr::read_unaligned(libc::CMSG_DATA(header).cast::<RawFd>())
    };
    let length = usize::try_from(read).unwrap_or(0).min(payload.len());
    let name = String::from_utf8_lossy(&payload[..length]).into_owned();
    // Hand the descriptor out as a plain fd: the engine's TUN module owns and closes it.
    // SAFETY: the kernel just installed `fd` in this process.
    Ok((unsafe { OwnedFd::from_raw_fd(fd) }.into_raw_fd(), name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_lowest_metric_default_route() {
        let table =
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
            anxtun0\t00000000\t00000000\t0001\t0\t0\t0\t00000000\t0\t0\t0\n\
            wlp2s0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            enp3s0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
            enp3s0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(parse_default_interface(table), Some("enp3s0".to_string()));
        assert_eq!(parse_default_interface("Iface\n"), None);
    }

    #[test]
    fn hands_a_descriptor_over_a_socket_pair() {
        let (left, right) = UnixStream::pair().unwrap();
        let (reader, writer) = UnixStream::pair().unwrap();
        send_descriptor(&left, writer.as_raw_fd(), "anxtun7").unwrap();
        let (fd, name) = receive_descriptor(&right).unwrap();
        assert_eq!(name, "anxtun7");
        // The received copy writes into the same socket.
        // SAFETY: `fd` was just received and is owned here.
        let mut copy = unsafe { UnixStream::from_raw_fd(fd) };
        copy.write_all(b"x").unwrap();
        let mut byte = [0u8; 1];
        use std::io::Read;
        (&reader).read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"x");
    }

    #[test]
    fn the_helper_takes_the_mtu_and_an_optional_dns_flag() {
        let owned =
            |parts: &[&str]| -> Vec<String> { parts.iter().map(|p| p.to_string()).collect() };
        assert_eq!(parse_helper_arguments(&owned(&["1500"])), Ok((1500, false)));
        assert_eq!(
            parse_helper_arguments(&owned(&["1500", "--dns"])),
            Ok((1500, true))
        );
        assert!(parse_helper_arguments(&owned(&["1500", "--other"])).is_err());
        assert!(parse_helper_arguments(&owned(&["70000"])).is_err());
        assert_eq!(helper_arguments(1500, true), owned(&["1500", "--dns"]));
        assert_eq!(helper_arguments(1500, false), owned(&["1500"]));
    }

    #[test]
    fn the_fake_range_is_carried_by_the_device_and_the_dns_goes_to_the_engine() {
        // The device's own /24 is the engine's reserved first 256 fake addresses; the rest of 198.18.0.0/15
        // lies inside the 0.0.0.0/1 route.
        assert_eq!(ADDRESS_V4, "198.18.0.1/24");
        assert!(ROUTES_V4.contains(&"0.0.0.0/1"));
        let commands = dns_commands("anxtun0");
        assert_eq!(commands[0], ["dns", "anxtun0", "198.18.0.2"]);
        assert_eq!(commands[1], ["domain", "anxtun0", "~."]);
        assert!(commands.contains(&vec![
            "dnsovertls".to_string(),
            "anxtun0".into(),
            "no".into()
        ]));
        assert!(commands.contains(&vec!["dnssec".to_string(), "anxtun0".into(), "no".into()]));
    }

    #[test]
    fn refuses_to_run_without_root_or_with_bad_arguments() {
        // Tests do not run as root in CI; when they do, the argument check still refuses.
        assert!(helper(&[]).is_err());
        assert!(helper(&["70000".to_string()]).is_err());
    }

    fn texts(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    #[test]
    fn only_the_proxys_own_device_names_are_taken() {
        for good in ["anxtun0", "anxtun7", "anxtun1234"] {
            assert!(tun_device_name(good), "{good}");
        }
        for bad in [
            "",
            "anxtun",
            "anxtun12345",
            "anxmesh0",
            "eth0",
            "lo",
            "anxtun0 ",
            "anxtun0/../x",
            "anxtun-1",
            "anxtun0;x",
            "ANXTUN0",
            "--help",
            "anxtun\u{0660}",
        ] {
            assert!(!tun_device_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_address_command_takes_a_proxy_device_and_canonical_private_host_addresses() {
        // 10.144.x is the mesh's own range.
        let request = parse_address_arguments(&texts(&[
            "anxtun0",
            "add=10.144.0.9/32",
            "del=10.144.0.7/32",
            "add=fd00:1::5/128",
        ]))
        .unwrap();
        assert_eq!(request.device, "anxtun0");
        assert_eq!(request.add, ["10.144.0.9/32", "fd00:1::5/128"]);
        assert_eq!(request.remove, ["10.144.0.7/32"]);
    }

    #[test]
    fn the_address_command_refuses_everything_else_whole() {
        let refused = |parts: &[&str]| parse_address_arguments(&texts(parts)).is_err();
        assert!(refused(&[]));
        assert!(refused(&["anxtun0"]));
        // Another device: the mesh's own, the machine's, a name that is not one.
        assert!(refused(&["anxmesh0", "add=10.144.0.9/32"]));
        assert!(refused(&["eth0", "add=10.144.0.9/32"]));
        assert!(refused(&["anxtun0; reboot", "add=10.144.0.9/32"]));
        // Not an `add=` or `del=` change.
        assert!(refused(&["anxtun0", "10.144.0.9/32"]));
        assert!(refused(&["anxtun0", "flush=10.144.0.9/32"]));
        assert!(refused(&["anxtun0", "add 10.144.0.9/32"]));
        assert!(refused(&["anxtun0", "ADD=10.144.0.9/32"]));
        // Not a canonical private host address: no length, another length, public, loopback, link-local, the fake
        // range, the device's own addresses, padding, extra words.
        for bad in [
            "",
            "10.144.0.9",
            "10.144.0.9/24",
            "10.144.0.9/0",
            "0.0.0.0/0",
            "198.51.100.7/32",
            "127.0.0.1/32",
            "169.254.1.1/32",
            "198.18.0.1/32",
            "192.0.2.5/32",
            "fd00:4e43::1/128",
            "fd00::5/64",
            "10.144.0.9/32 10.144.0.10/32",
            "10.144.0.9/32,10.144.0.10/32",
            " 10.144.0.9/32",
            "10.144.0.9/32;",
        ] {
            assert!(refused(&["anxtun0", &format!("add={bad}")]), "add={bad:?}");
            assert!(refused(&["anxtun0", &format!("del={bad}")]), "del={bad:?}");
        }
        // One bad change refuses the good ones with it.
        assert!(refused(&[
            "anxtun0",
            "add=10.144.0.9/32",
            "add=198.51.100.7/32"
        ]));
        // Too many.
        let many: Vec<String> = std::iter::once("anxtun0".to_string())
            .chain((0..=MAX_ADDRESS_CHANGES).map(|n| format!("add=10.144.1.{n}/32")))
            .collect();
        assert!(parse_address_arguments(&many).is_err());
        let limit: Vec<String> = std::iter::once("anxtun0".to_string())
            .chain((0..MAX_ADDRESS_CHANGES).map(|n| format!("add=10.144.1.{n}/32")))
            .collect();
        assert!(parse_address_arguments(&limit).is_ok());
    }

    #[test]
    fn the_app_asks_the_helper_only_for_what_the_helper_takes() {
        let arguments = address_helper_arguments(
            "anxtun3",
            &texts(&["10.144.0.9/32"]),
            &texts(&["10.144.0.7/32"]),
        )
        .unwrap();
        assert_eq!(
            arguments,
            [
                "addresses",
                "anxtun3",
                "add=10.144.0.9/32",
                "del=10.144.0.7/32"
            ]
        );
        // What the helper would refuse never starts it.
        assert!(address_helper_arguments("anxmesh0", &texts(&["10.144.0.9/32"]), &[]).is_none());
        assert!(address_helper_arguments("anxtun3", &texts(&["10.144.0.9/24"]), &[]).is_none());
        assert!(address_helper_arguments("anxtun3", &[], &[]).is_none());
        assert!(set_addresses("anxtun3", &texts(&["198.51.100.7/32"]), &[]).is_err());
    }

    #[test]
    fn the_helper_command_is_told_apart_from_the_device_command_and_checks_before_it_acts() {
        // The device command takes a number first; the address command a word.
        assert!(parse_helper_arguments(&texts(&["addresses", "anxtun0"])).is_err());
        // Without root, or with a refused request, nothing runs.
        assert!(helper(&texts(&["addresses"])).is_err());
        assert!(run_address_command(&texts(&["anxtun0", "add=198.51.100.7/32"])).is_err());
        assert!(run_address_command(&texts(&["eth0", "add=10.144.0.9/32"])).is_err());
    }
}
