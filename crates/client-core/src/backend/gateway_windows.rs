//! Gateway mode on Windows (`gateway.rs` has the logic): the core runs as LocalSystem in the service, so it changes the
//! forwarding of the interfaces itself, natively and without a child process: `GetIpInterfaceEntry` and
//! `SetIpInterfaceEntry` on the interface's index (found from its alias in the adapter list, so an alias with characters
//! PowerShell reads as wildcards, such as `Ethernet [1]`, means exactly that adapter). Both calls take milliseconds, which
//! matters: the gateway's lock is held across them every two seconds and on every status question.
//!
//! Forwarding is per interface (the local network's adapters and the TUN adapter `AnixOps Net`), IPv4 only; the global
//! `IPEnableRouter` registry switch is not used (it needs a restart and makes every interface forward). What it was is
//! kept in the restore file and put back when the gateway goes off, at the next start of the service after a crash and
//! by the uninstaller. There is no source filter here: Windows' firewall is not changed (a forwarded packet is let
//! through by the default rules; anything stricter is the user's policy), and `docs/manual-intervention.md` lists the
//! checks that need a real machine.

use std::net::Ipv4Addr;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_BUFFER_OVERFLOW, HANDLE, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetIpInterfaceEntry, SetIpInterfaceEntry, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK,
    IP_ADAPTER_ADDRESSES_LH, MIB_IPINTERFACE_ROW,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR, SOCKADDR_IN};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::gateway::{is_private_ipv4, Firewall, Host, Lan, Want};
use super::mesh_dns::ADAPTER_NAME;

const IF_TYPE_TUNNEL: u32 = 131;
const PREFIX: &str = "forwarding:";

/// The wanted settings: IPv4 forwarding enabled on each interface.
pub fn wants(lans: &[String], tunnels: &[String]) -> Vec<Want> {
    lans.iter()
        .chain(tunnels.iter())
        .map(|alias| Want {
            target: format!("{PREFIX}{alias}"),
            after: "Enabled".into(),
            only_from: None,
        })
        .collect()
}

/// Adapters that are not the local network: loopback, tunnels, virtual switches and the TUN adapter itself.
pub fn skipped(alias: &str, if_type: u32) -> bool {
    if_type == IF_TYPE_SOFTWARE_LOOPBACK
        || if_type == IF_TYPE_TUNNEL
        || alias == ADAPTER_NAME
        || ["vEthernet", "Loopback", "VMware", "VirtualBox", "Bluetooth"]
            .iter()
            .any(|prefix| alias.starts_with(prefix))
}

struct Adapter {
    alias: String,
    /// The interface index of the IPv4 stack, which `GetIpInterfaceEntry` takes.
    index: u32,
    if_type: u32,
    addresses: Vec<Ipv4Addr>,
}

fn adapters() -> Vec<Adapter> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buffer: Vec<u64> = Vec::new();
    let mut listed = false;
    for _ in 0..4 {
        buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer is `size` bytes or more and aligned to 8 bytes.
        let result = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC),
                flags,
                std::ptr::null(),
                buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        if result == NO_ERROR {
            listed = true;
            break;
        }
        if result != ERROR_BUFFER_OVERFLOW {
            break;
        }
    }
    let mut found = Vec::new();
    if !listed {
        return found;
    }
    // SAFETY: `buffer` holds the list GetAdaptersAddresses wrote; every pointer in it points into the buffer or is
    // null, and the buffer outlives the walk.
    unsafe {
        let mut adapter = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !adapter.is_null() {
            let current = &*adapter;
            adapter = current.Next;
            if current.OperStatus != IfOperStatusUp {
                continue;
            }
            let mut addresses = Vec::new();
            let mut unicast = current.FirstUnicastAddress;
            while !unicast.is_null() {
                let raw = (*unicast).Address.lpSockaddr as *const SOCKADDR;
                if !raw.is_null() && (*raw).sa_family == AF_INET {
                    let v4 = &*(raw as *const SOCKADDR_IN);
                    addresses.push(Ipv4Addr::from(u32::from_be(v4.sin_addr.S_un.S_addr)));
                }
                unicast = (*unicast).Next;
            }
            found.push(Adapter {
                alias: wide(current.FriendlyName),
                index: current.Anonymous1.Anonymous.IfIndex,
                if_type: current.IfType,
                addresses,
            });
        }
    }
    found
}

/// SAFETY: `text` is null or a NUL-terminated UTF-16 string.
unsafe fn wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *text.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
}

/// The index of the adapter called `alias` (compared as Windows does, ignoring case), `None` when there is none now.
fn index_of(adapters: &[Adapter], alias: &str) -> Option<u32> {
    adapters
        .iter()
        .find(|adapter| adapter.alias.to_lowercase() == alias.to_lowercase())
        .map(|adapter| adapter.index)
}

fn interface_row(alias: &str) -> Result<MIB_IPINTERFACE_ROW, String> {
    let index = index_of(&adapters(), alias).ok_or_else(|| format!("{alias}: no such adapter"))?;
    // SAFETY: the row is plain data, all zero is a valid value; the call fills it for the family and index set.
    let mut row: MIB_IPINTERFACE_ROW = unsafe { std::mem::zeroed() };
    row.Family = AF_INET;
    row.InterfaceIndex = index;
    // SAFETY: `row` is valid for reads and writes.
    let result = unsafe { GetIpInterfaceEntry(&mut row) };
    if result == NO_ERROR {
        Ok(row)
    } else {
        Err(format!("{alias}: GetIpInterfaceEntry failed ({result})"))
    }
}

fn get_forwarding(alias: &str) -> Result<bool, String> {
    interface_row(alias).map(|row| u8::from(row.ForwardingEnabled) != 0)
}

fn set_forwarding(alias: &str, enabled: bool) -> Result<(), String> {
    let mut row = interface_row(alias)?;
    row.ForwardingEnabled = enabled as _;
    // Documented for IPv4: the site prefix length of a row read back must be zero before it is set.
    row.SitePrefixLength = 0;
    // SAFETY: `row` is valid for reads and writes.
    let result = unsafe { SetIpInterfaceEntry(&mut row) };
    if result == NO_ERROR {
        Ok(())
    } else {
        Err(format!("{alias}: SetIpInterfaceEntry failed ({result})"))
    }
}

/// Whether this process runs with an elevated token (the service as LocalSystem, or an administrator's elevated
/// program): only then may it change the interfaces' forwarding.
fn elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process needs no closing; `token` is valid for the handle written.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut written = 0_u32;
    // SAFETY: `elevation` is valid for writes of its own size; the token handle is closed once.
    let read = unsafe {
        let read = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut written,
        );
        CloseHandle(token);
        read
    };
    read != 0 && elevation.TokenIsElevated != 0
}

pub struct WindowsHost;

impl Host for WindowsHost {
    fn lans(&self) -> Vec<Lan> {
        let mut lans: Vec<Lan> = adapters()
            .into_iter()
            .filter(|adapter| !skipped(&adapter.alias, adapter.if_type))
            .filter_map(|adapter| {
                let addresses: Vec<Ipv4Addr> = adapter
                    .addresses
                    .into_iter()
                    .filter(|address| is_private_ipv4(*address))
                    .collect();
                (!addresses.is_empty()).then_some(Lan {
                    name: adapter.alias,
                    addresses,
                })
            })
            .collect();
        // Wi-Fi and Ethernet by their usual names first.
        lans.sort_by_key(|lan| {
            u8::from(
                !(lan.name.starts_with("Ethernet")
                    || lan.name.starts_with("Wi-Fi")
                    || lan.name.starts_with("WLAN")),
            )
        });
        lans
    }

    fn tunnels(&self) -> Vec<String> {
        adapters()
            .into_iter()
            .filter(|adapter| adapter.alias == ADAPTER_NAME)
            .map(|adapter| adapter.alias)
            .collect()
    }

    fn wants(&self, lans: &[String], tunnels: &[String]) -> Vec<Want> {
        wants(lans, tunnels)
    }

    fn read(&self, target: &str) -> Option<String> {
        let alias = target.strip_prefix(PREFIX)?;
        get_forwarding(alias)
            .ok()
            .map(|on| if on { "Enabled" } else { "Disabled" }.to_string())
    }

    fn write(&self, target: &str, value: &str) -> Result<(), String> {
        let alias = target
            .strip_prefix(PREFIX)
            .ok_or_else(|| format!("{target} is not a setting of this program"))?;
        if value != "Enabled" && value != "Disabled" {
            return Err(format!("{value} is not a forwarding value"));
        }
        set_forwarding(alias, value == "Enabled")
    }

    fn install_filter(&self, _: &[String], _: &[String]) -> Result<bool, String> {
        Ok(false)
    }

    fn remove_filter(&self) -> Result<(), String> {
        Ok(())
    }

    fn firewall(&self, _: &[String], _: &[String]) -> Firewall {
        Firewall::ok()
    }

    fn privileged(&self) -> bool {
        elevated()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarding_is_planned_per_interface_by_alias() {
        let plan = wants(&["Ethernet".into(), "Wi-Fi".into()], &[ADAPTER_NAME.into()]);
        let targets: Vec<&str> = plan.iter().map(|want| want.target.as_str()).collect();
        assert_eq!(
            targets,
            [
                "forwarding:Ethernet",
                "forwarding:Wi-Fi",
                "forwarding:AnixOps Net"
            ]
        );
        assert!(plan.iter().all(|want| want.after == "Enabled"));
    }

    #[test]
    fn an_alias_is_resolved_to_its_index_literally() {
        let adapter = |alias: &str, index| Adapter {
            alias: alias.into(),
            index,
            if_type: 6,
            addresses: Vec::new(),
        };
        let list = [
            adapter("Ethernet [1]", 7),
            adapter("Wi-Fi", 12),
            adapter("Ethernet", 3),
        ];
        assert_eq!(index_of(&list, "Ethernet [1]"), Some(7));
        assert_eq!(index_of(&list, "wi-fi"), Some(12));
        // No wildcard reading: a pattern is not an adapter, and a prefix is not the adapter.
        assert_eq!(index_of(&list, "Ethernet*"), None);
        assert_eq!(index_of(&list, "Eth"), None);
        assert_eq!(index_of(&[], "Ethernet"), None);
    }

    #[test]
    fn virtual_and_tunnel_adapters_are_not_the_local_network() {
        assert!(skipped(
            "Loopback Pseudo-Interface 1",
            IF_TYPE_SOFTWARE_LOOPBACK
        ));
        assert!(skipped("vEthernet (WSL)", 6));
        assert!(skipped(ADAPTER_NAME, 6));
        assert!(skipped("Teredo", IF_TYPE_TUNNEL));
        assert!(!skipped("Ethernet", 6));
        assert!(!skipped("Wi-Fi", 71));
    }
}
