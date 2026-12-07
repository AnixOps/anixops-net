//! Gateway mode on Linux (`gateway.rs` has the logic): the daemon runs as root and does what it needs by itself.
//!
//! - forwarding is switched on per interface (`/proc/sys/net/ipv4/conf/<name>/forwarding`) for the local network's
//!   interfaces and the TUN device, never the global `ip_forward`: a global switch would make the machine a router for
//!   every other interface (Docker, virtual machine bridges);
//! - reverse path filtering on those interfaces is made loose (2) where it was strict (1), since the answers come back
//!   from the TUN device with other addresses as their source;
//! - an nftables table of its own (`ip anixops_net_gateway`) lets only private source addresses from the local network
//!   into the TUN device and only private destinations back out, and drops the rest between them. No address
//!   translation. It is also the kill switch: whatever comes in from a local-network interface and does not leave
//!   through the TUN device is dropped (and the other way round), so a forwarding interface never routes the local
//!   network to Docker, a VPN or the uplink, and nothing leaks out of the physical interface when the TUN device is
//!   gone;
//! - the machine's own firewall is only looked at (`ufw`, firewalld, iptables, other nftables tables): a forward policy
//!   of drop there is reported with a command to copy, never changed.
//!
//! The programs are looked for in the system's directories and run with a time limit, as for the mesh device.

use std::ffi::CStr;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use super::gateway::{detect_firewall, is_private_ipv4, Firewall, Host, Lan, Want, PRIVATE_RANGES};
use super::mesh_device::{program, run, text};

/// The nftables table of the filter; only this one is ever removed.
pub const TABLE: &str = "anixops_net_gateway";
/// What the proxy's TUN devices are called (`tun_helper`).
const TUNNEL_PREFIX: &str = "anxtun";
const TIMEOUT: Duration = Duration::from_secs(10);
const CONF: &str = "/proc/sys/net/ipv4/conf";
const SYS_NET: &str = "/sys/class/net";
/// Names (comma separated) of interfaces that count as the local network although they are not physical devices, for a
/// bridged network (`br0` over the real card) or a test; each must still have a private IPv4 address.
pub const EXTRA_LANS_ENV: &str = "ANIXOPS_GATEWAY_EXTRA_LANS";

/// Interfaces that are not the local network: loopback, ours, containers, virtual machines and other tunnels.
const SKIPPED_PREFIXES: [&str; 12] = [
    "lo",
    "anxtun",
    "anxmesh",
    "docker",
    "veth",
    "br-",
    "virbr",
    "tun",
    "wg",
    "tailscale",
    "zt",
    "vmnet",
];

/// A name that may go into a path and a rule set: letters, digits, `-`, `_`, `.`, at most 15 characters.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn skipped(name: &str) -> bool {
    SKIPPED_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// Whether `name` is a physical network device (its `device` link in sysctl's class directory exists: PCI, USB, SDIO)
/// or a Wi-Fi interface. Bridges, veth pairs, VLANs, dummy and tunnel devices have neither, so a virtual interface that
/// happens to have a private address (a container network, a VPN) is never offered as the local network.
pub fn is_physical(sys_net: &Path, name: &str) -> bool {
    let dir = sys_net.join(name);
    ["device", "wireless", "phy80211"]
        .iter()
        .any(|entry| dir.join(entry).exists())
}

/// Ethernet and Wi-Fi names first.
fn rank(name: &str) -> u8 {
    if name.starts_with("en") || name.starts_with("eth") || name.starts_with("wl") {
        0
    } else {
        1
    }
}

/// The nftables rules of the filter, in one transaction that replaces the table of an earlier run.
pub fn ruleset(lans: &[String], tunnels: &[String]) -> String {
    let set = |names: &[String]| {
        names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (lans, tunnels) = (set(lans), set(tunnels));
    let private = PRIVATE_RANGES.join(", ");
    format!(
        "add table ip {TABLE}\n\
         delete table ip {TABLE}\n\
         table ip {TABLE} {{\n\
         \tchain forward {{\n\
         \t\ttype filter hook forward priority -10; policy accept;\n\
         \t\tiifname {{ {lans} }} oifname {{ {tunnels} }} ip saddr {{ {private} }} accept\n\
         \t\tiifname {{ {lans} }} oifname {{ {tunnels} }} counter drop\n\
         \t\tiifname {{ {tunnels} }} oifname {{ {lans} }} ip daddr {{ {private} }} accept\n\
         \t\tiifname {{ {tunnels} }} oifname {{ {lans} }} counter drop\n\
         \t\tiifname {{ {lans} }} oifname != {{ {tunnels} }} counter drop\n\
         \t\tiifname {{ {tunnels} }} oifname != {{ {lans} }} counter drop\n\
         \t}}\n\
         }}\n"
    )
}

pub fn forwarding_path(name: &str) -> String {
    format!("{CONF}/{name}/forwarding")
}

pub fn rp_filter_path(name: &str) -> String {
    format!("{CONF}/{name}/rp_filter")
}

/// The settings wanted for these interfaces.
pub fn wants(lans: &[String], tunnels: &[String]) -> Vec<Want> {
    let mut wants = Vec::new();
    for name in lans.iter().chain(tunnels.iter()).filter(|n| valid_name(n)) {
        wants.push(Want {
            target: forwarding_path(name),
            after: "1".into(),
            only_from: None,
        });
        wants.push(Want {
            target: rp_filter_path(name),
            after: "2".into(),
            only_from: Some("1".into()),
        });
    }
    wants
}

pub struct LinuxHost;

impl LinuxHost {
    fn interfaces() -> Vec<(String, Ipv4Addr)> {
        let mut found = Vec::new();
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `head` with a list that freeifaddrs releases; it is only read in between.
        unsafe {
            if libc::getifaddrs(&mut head) != 0 {
                return found;
            }
            let mut entry = head;
            while !entry.is_null() {
                let current = &*entry;
                entry = current.ifa_next;
                let flags = current.ifa_flags as i32;
                if flags & libc::IFF_UP == 0
                    || flags & libc::IFF_LOOPBACK != 0
                    || current.ifa_addr.is_null()
                    || i32::from((*current.ifa_addr).sa_family) != libc::AF_INET
                {
                    continue;
                }
                let name = CStr::from_ptr(current.ifa_name)
                    .to_string_lossy()
                    .into_owned();
                let socket = &*(current.ifa_addr as *const libc::sockaddr_in);
                let address = Ipv4Addr::from(u32::from_be(socket.sin_addr.s_addr));
                found.push((name, address));
            }
            libc::freeifaddrs(head);
        }
        found
    }

    fn tool_output(name: &str, args: &[&str]) -> Option<String> {
        let path = program(name).ok()?;
        let output = run(&path, args, None, TIMEOUT).ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl Host for LinuxHost {
    fn lans(&self) -> Vec<Lan> {
        let mut lans: Vec<Lan> = Vec::new();
        let extra = std::env::var(EXTRA_LANS_ENV).unwrap_or_default();
        for (name, address) in Self::interfaces() {
            if skipped(&name) || !valid_name(&name) || !is_private_ipv4(address) {
                continue;
            }
            if !is_physical(Path::new(SYS_NET), &name)
                && !extra.split(',').any(|n| n.trim() == name)
            {
                continue;
            }
            match lans.iter_mut().find(|lan| lan.name == name) {
                Some(lan) => lan.addresses.push(address),
                None => lans.push(Lan {
                    name,
                    addresses: vec![address],
                }),
            }
        }
        lans.sort_by_key(|lan| rank(&lan.name));
        lans
    }

    fn tunnels(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(SYS_NET)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                    .filter(|name| name.starts_with(TUNNEL_PREFIX) && valid_name(name))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn wants(&self, lans: &[String], tunnels: &[String]) -> Vec<Want> {
        wants(lans, tunnels)
    }

    fn read(&self, target: &str) -> Option<String> {
        if !target.starts_with(CONF) || target.contains("..") {
            return None;
        }
        std::fs::read_to_string(target)
            .ok()
            .map(|text| text.trim().to_string())
    }

    fn write(&self, target: &str, value: &str) -> Result<(), String> {
        if !target.starts_with(CONF) || target.contains("..") {
            return Err(format!("{target} is not a setting of this program"));
        }
        std::fs::write(target, value).map_err(|error| format!("{target}: {error}"))
    }

    fn install_filter(&self, lans: &[String], tunnels: &[String]) -> Result<bool, String> {
        if !lans.iter().chain(tunnels).all(|name| valid_name(name)) {
            return Err("an interface name is not usable in a rule".to_string());
        }
        let nft = program("nft").map_err(|error| {
            format!("the source filter could not be set (nftables is needed): {error}")
        })?;
        let output = run(&nft, &["-f", "-"], Some(&ruleset(lans, tunnels)), TIMEOUT)?;
        if output.status.success() {
            Ok(true)
        } else {
            Err(format!(
                "the source filter could not be set: {}",
                text(&output.stderr)
            ))
        }
    }

    fn remove_filter(&self) -> Result<(), String> {
        let Ok(nft) = program("nft") else {
            return Ok(());
        };
        let output = run(&nft, &["delete", "table", "ip", TABLE], None, TIMEOUT)?;
        let stderr = text(&output.stderr);
        if output.status.success() || stderr.contains("No such file or directory") {
            Ok(())
        } else {
            Err(format!("the source filter could not be removed: {stderr}"))
        }
    }

    fn firewall(&self, lans: &[String], tunnels: &[String]) -> Firewall {
        let (false, Some(tunnel)) = (lans.is_empty(), tunnels.first()) else {
            return Firewall::ok();
        };
        let nft = Self::tool_output("nft", &["list", "ruleset"]);
        let iptables = Self::tool_output("iptables", &["-S", "FORWARD"]);
        let ufw =
            Self::tool_output("ufw", &["status"]).is_some_and(|out| out.contains("Status: active"));
        let firewalld = Self::tool_output("firewall-cmd", &["--state"])
            .is_some_and(|out| out.trim() == "running");
        detect_firewall(
            nft.as_deref(),
            iptables.as_deref(),
            ufw,
            firewalld,
            TABLE,
            lans,
            tunnel,
        )
    }

    fn privileged(&self) -> bool {
        // SAFETY: plain getter.
        unsafe { libc::geteuid() == 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_interface_names_reach_a_path_or_a_rule() {
        for good in ["eth0", "enp3s0", "wlan0", "eth0.100", "br_lan"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            "..",
            ".",
            "a/b",
            "eth0;drop",
            "a\"b",
            "sixteen_chars_xx",
            "a b",
            "../x",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_sysctl_plan_is_per_interface_and_never_global() {
        let plan = wants(&["eth0".into()], &["anxtun0".into()]);
        let targets: Vec<&str> = plan.iter().map(|want| want.target.as_str()).collect();
        assert_eq!(
            targets,
            [
                "/proc/sys/net/ipv4/conf/eth0/forwarding",
                "/proc/sys/net/ipv4/conf/eth0/rp_filter",
                "/proc/sys/net/ipv4/conf/anxtun0/forwarding",
                "/proc/sys/net/ipv4/conf/anxtun0/rp_filter",
            ]
        );
        assert!(plan.iter().all(|want| !want.target.contains("ip_forward")));
        assert!(plan.iter().all(|want| !want.target.contains("/all/")));
        assert_eq!(plan[1].only_from.as_deref(), Some("1"));
        assert_eq!(plan[1].after, "2");
        // A name that is not plain is not planned at all.
        assert!(wants(&["../../x".into()], &[]).is_empty());
    }

    #[test]
    fn the_ruleset_lets_only_private_sources_into_the_tunnel_and_translates_nothing() {
        let rules = ruleset(&["eth0".into(), "wlan0".into()], &["anxtun0".into()]);
        assert!(rules.starts_with(
            "add table ip anixops_net_gateway\ndelete table ip anixops_net_gateway\n"
        ));
        assert!(rules.contains(
            "iifname { \"eth0\", \"wlan0\" } oifname { \"anxtun0\" } ip saddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 } accept"
        ));
        assert!(
            rules.contains("iifname { \"eth0\", \"wlan0\" } oifname { \"anxtun0\" } counter drop")
        );
        assert!(rules.contains("iifname { \"anxtun0\" } oifname { \"eth0\", \"wlan0\" } ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 } accept"));
        assert!(
            !rules.contains("masquerade") && !rules.contains("snat") && !rules.contains("dnat")
        );
        assert!(rules.contains("hook forward"));
        assert!(!rules.contains("hook input"));
    }

    #[test]
    fn the_ruleset_is_a_kill_switch_between_the_local_network_and_the_tunnel() {
        let rules = ruleset(&["eth0".into(), "wlan0".into()], &["anxtun0".into()]);
        // Nothing from the local network leaves except through the tunnel (not to Docker, a VPN or the uplink, and
        // nothing is left to leave by when the TUN device is gone); nothing from the tunnel reaches anything but it.
        assert!(rules
            .contains("iifname { \"eth0\", \"wlan0\" } oifname != { \"anxtun0\" } counter drop"));
        assert!(rules
            .contains("iifname { \"anxtun0\" } oifname != { \"eth0\", \"wlan0\" } counter drop"));
        // They come after the accepts, so the allowed pairs are decided first.
        let accept = rules.find("ip saddr").unwrap();
        let kill = rules.find("oifname != { \"anxtun0\" }").unwrap();
        assert!(accept < kill);
    }

    #[test]
    fn only_physical_and_wifi_devices_are_the_local_network() {
        let root = std::env::temp_dir().join(format!("anixops-sysnet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (name, entry) in [
            ("enp3s0", Some("device")),
            ("wlan0", Some("wireless")),
            ("wlp2s0", Some("phy80211")),
            ("macvlan0", None),
            ("dummy0", None),
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            if let Some(entry) = entry {
                std::fs::create_dir_all(root.join(name).join(entry)).unwrap();
            }
        }
        for good in ["enp3s0", "wlan0", "wlp2s0"] {
            assert!(is_physical(&root, good), "{good}");
        }
        for bad in ["macvlan0", "dummy0", "missing"] {
            assert!(!is_physical(&root, bad), "{bad}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn containers_and_other_tunnels_are_not_the_local_network() {
        for name in [
            "lo",
            "docker0",
            "veth12ab",
            "br-1a2b",
            "virbr0",
            "anxtun0",
            "anxmesh0",
            "tun0",
            "wg0",
            "tailscale0",
        ] {
            assert!(skipped(name), "{name}");
        }
        for name in ["eth0", "enp3s0", "wlan0", "lan0"] {
            assert!(!skipped(name), "{name}");
        }
        assert!(rank("enp3s0") < rank("lan0"));
    }
}
