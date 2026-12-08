//! Gateway mode on Windows (`gateway.rs` has the logic): the core runs as LocalSystem in the service, so it changes the
//! forwarding of the interfaces itself, natively and without a child process: `GetIpInterfaceEntry` and
//! `SetIpInterfaceEntry` on the interface's index (found from its alias in the adapter list, so an alias with characters
//! PowerShell reads as wildcards, such as `Ethernet [1]`, means exactly that adapter). Both calls take milliseconds, which
//! matters: the gateway's lock is held across them every two seconds and on every status question.
//!
//! Forwarding is per interface (the local network's adapters and the TUN adapter `AnixOps Net`), IPv4 only; the global
//! `IPEnableRouter` registry switch is not used (it needs a restart and makes every interface forward). What it was is
//! kept in the restore file and put back when the gateway goes off, at the next start of the service after a crash and
//! by the uninstaller.
//!
//! The kill switch is a set of persistent Windows Filtering Platform filters at the IPv4 forward layer, in a
//! provider and sublayer of this program's own (fixed GUIDs): a packet forwarded from a local-network adapter is
//! blocked unless it goes out of the TUN adapter, and one from the TUN adapter unless it goes out of a local-network
//! adapter, so a vanished or replaced TUN adapter never leaves LAN traffic leaking out of the physical uplink or
//! between LAN adapters. They are persistent (they survive a crash of the service and a reboot, failing closed),
//! are added before forwarding is switched on, and are removed after it is switched off, or by provider at the next
//! start when no restore file mentions them. The user's own firewall rules are not touched. `docs/manual-intervention.md`
//! lists the checks that need a real machine.

use std::net::Ipv4Addr;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_BUFFER_OVERFLOW, HANDLE, NO_ERROR};
use windows_sys::Win32::Foundation::{
    FWP_E_FILTER_NOT_FOUND, FWP_E_PROVIDER_NOT_FOUND, FWP_E_SUBLAYER_NOT_FOUND,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceIndexToLuid, GetAdaptersAddresses, GetIfEntry2, GetIpInterfaceEntry,
    SetIpInterfaceEntry, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    MIB_IF_ROW2, MIB_IPINTERFACE_ROW,
};
use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterAdd0, FwpmFilterDeleteByKey0, FwpmProviderAdd0,
    FwpmProviderDeleteByKey0, FwpmSubLayerAdd0, FwpmSubLayerDeleteByKey0, FwpmTransactionAbort0,
    FwpmTransactionBegin0, FwpmTransactionCommit0, FWPM_CONDITION_IP_PHYSICAL_ARRIVAL_INTERFACE,
    FWPM_CONDITION_IP_PHYSICAL_NEXTHOP_INTERFACE, FWPM_FILTER0, FWPM_FILTER_CONDITION0,
    FWPM_FILTER_FLAG_PERSISTENT, FWPM_LAYER_IPFORWARD_V4, FWPM_PROVIDER0,
    FWPM_PROVIDER_FLAG_PERSISTENT, FWPM_SUBLAYER0, FWPM_SUBLAYER_FLAG_PERSISTENT, FWP_ACTION_BLOCK,
    FWP_ACTION_PERMIT, FWP_MATCH_EQUAL, FWP_UINT64, FWP_UINT8,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR, SOCKADDR_IN};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_WINNT;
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

/// Adapters that are not the local network: anything but a physical Ethernet (6) or Wi-Fi (71) adapter with a
/// connector (VPN adapters such as WireGuard's type 53, TAP, ZeroTier and Hyper-V switches are not the LAN), and the
/// TUN adapter itself.
pub fn skipped(alias: &str, if_type: u32, physical: bool) -> bool {
    !physical
        || !(if_type == IF_TYPE_ETHERNET_CSMACD || if_type == IF_TYPE_IEEE80211)
        || if_type == IF_TYPE_SOFTWARE_LOOPBACK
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
    /// A hardware interface with a physical connector (`HardwareInterface` and `ConnectorPresent` of `MIB_IF_ROW2`).
    physical: bool,
    addresses: Vec<Ipv4Addr>,
}

/// `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bits: HardwareInterface (0) and ConnectorPresent (2).
fn physical_flags(bits: u8) -> bool {
    bits & 0b001 != 0 && bits & 0b100 != 0
}

fn is_physical(index: u32) -> bool {
    // SAFETY: the row is plain data, all zero is a valid value; the call fills it for the index set.
    let mut row: MIB_IF_ROW2 = unsafe { std::mem::zeroed() };
    row.InterfaceIndex = index;
    // SAFETY: `row` is valid for reads and writes.
    unsafe {
        GetIfEntry2(&mut row) == NO_ERROR
            && physical_flags(row.InterfaceAndOperStatusFlags._bitfield)
    }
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
            let index = current.Anonymous1.Anonymous.IfIndex;
            found.push(Adapter {
                alias: wide(current.FriendlyName),
                index,
                if_type: current.IfType,
                physical: is_physical(index),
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

/// The LUID (the adapter's identity that survives index changes and that WFP conditions take) of interface `index`.
fn luid_of(index: u32) -> Result<u64, String> {
    let mut luid = NET_LUID_LH { Value: 0 };
    // SAFETY: `luid` is valid for writes.
    let result = unsafe { ConvertInterfaceIndexToLuid(index, &mut luid) };
    if result == NO_ERROR {
        // SAFETY: both union views are plain integers of the same size.
        Ok(unsafe { luid.Value })
    } else {
        Err(format!("interface {index}: no LUID ({result})"))
    }
}

/// What a filter does with a forwarded packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Permit,
    Block,
}

/// One filter of the kill switch: packets that arrive on `arrival` and (when set) leave on `nexthop`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FilterSpec {
    name: String,
    verdict: Verdict,
    /// 0 to 15, the weight range inside the sublayer: a higher one is evaluated first.
    weight: u8,
    arrival: u64,
    nexthop: Option<u64>,
}

const PERMIT_WEIGHT: u8 = 12;
const BLOCK_WEIGHT: u8 = 4;
/// Filter keys are `FILTER_KEY_BASE + n`; removal deletes every key up to this many, so no enumeration is needed.
const MAX_FILTERS: usize = 64;
const PROVIDER_KEY: GUID = GUID::from_u128(0x6b1f3c52_9a7e_4d08_8e41_a5c2d7f09b13);
const SUBLAYER_KEY: GUID = GUID::from_u128(0x6b1f3c52_9a7e_4d08_8e41_a5c2d7f09b14);
const FILTER_KEY_BASE: u128 = 0x6b1f_3c52_9a7e_4d08_8e41_a5c2_d7f1_0000;

fn filter_key(n: usize) -> GUID {
    GUID::from_u128(FILTER_KEY_BASE + n as u128)
}

/// The filters for local-network adapters `lans` and TUN adapters `tunnels` (LUIDs). Permits first (a LAN adapter to
/// a TUN adapter, and back), then a block of everything else that arrives from either side, which covers LAN to LAN
/// (hairpin), LAN to the uplink, TUN to the uplink and TUN to TUN. Conditions of one filter are ANDed, which is why
/// "not the tunnel" is a permit-then-block pair and not a "not equal" condition (several of those would be ORed).
fn plan_filters(lans: &[u64], tunnels: &[u64]) -> Vec<FilterSpec> {
    let mut plan = Vec::new();
    for &lan in lans {
        for &tunnel in tunnels {
            plan.push(FilterSpec {
                name: format!("AnixOps Net gateway: LAN {lan:#x} to TUN {tunnel:#x}"),
                verdict: Verdict::Permit,
                weight: PERMIT_WEIGHT,
                arrival: lan,
                nexthop: Some(tunnel),
            });
            plan.push(FilterSpec {
                name: format!("AnixOps Net gateway: TUN {tunnel:#x} to LAN {lan:#x}"),
                verdict: Verdict::Permit,
                weight: PERMIT_WEIGHT,
                arrival: tunnel,
                nexthop: Some(lan),
            });
        }
    }
    for &side in lans.iter().chain(tunnels.iter()) {
        plan.push(FilterSpec {
            name: format!("AnixOps Net gateway: block the rest from {side:#x}"),
            verdict: Verdict::Block,
            weight: BLOCK_WEIGHT,
            arrival: side,
            nexthop: None,
        });
    }
    plan
}

#[allow(clippy::field_reassign_with_default)]
mod wfp {
    use super::*;

    struct Engine(HANDLE);

    impl Engine {
        fn open() -> Result<Self, String> {
            let mut handle: HANDLE = std::ptr::null_mut();
            // SAFETY: null server and identity mean the local engine and the caller; `handle` is valid for writes.
            let result = unsafe {
                FwpmEngineOpen0(
                    std::ptr::null(),
                    RPC_C_AUTHN_WINNT,
                    std::ptr::null(),
                    std::ptr::null(),
                    &mut handle,
                )
            };
            if result == 0 {
                Ok(Self(handle))
            } else {
                Err(format!(
                    "the filtering platform could not be opened ({result:#x})"
                ))
            }
        }
    }

    impl Drop for Engine {
        fn drop(&mut self) {
            // SAFETY: the handle came from FwpmEngineOpen0 and is closed once.
            unsafe { FwpmEngineClose0(self.0) };
        }
    }

    fn name(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn check(result: u32, what: &str) -> Result<(), String> {
        if result == 0 {
            Ok(())
        } else {
            Err(format!("{what} failed ({result:#x})"))
        }
    }

    /// Deletes everything of this program's: the filters by key, then the sublayer and the provider. Not found is fine.
    fn delete_all(engine: &Engine) -> Result<(), String> {
        let missing = |result: u32, not_found: i32| result == 0 || result as i32 == not_found;
        for n in 0..MAX_FILTERS {
            let key = filter_key(n);
            // SAFETY: the key is valid for reads.
            let result = unsafe { FwpmFilterDeleteByKey0(engine.0, &key) };
            if !missing(result, FWP_E_FILTER_NOT_FOUND) {
                return check(result, "removing a filter");
            }
        }
        // SAFETY: as above.
        let result = unsafe { FwpmSubLayerDeleteByKey0(engine.0, &SUBLAYER_KEY) };
        if !missing(result, FWP_E_SUBLAYER_NOT_FOUND) {
            return check(result, "removing the sublayer");
        }
        // SAFETY: as above.
        let result = unsafe { FwpmProviderDeleteByKey0(engine.0, &PROVIDER_KEY) };
        if !missing(result, FWP_E_PROVIDER_NOT_FOUND) {
            return check(result, "removing the provider");
        }
        Ok(())
    }

    fn in_transaction(
        engine: &Engine,
        body: impl FnOnce(&Engine) -> Result<(), String>,
    ) -> Result<(), String> {
        // SAFETY: the handle is open.
        check(
            unsafe { FwpmTransactionBegin0(engine.0, 0) },
            "starting the filter transaction",
        )?;
        match body(engine) {
            Ok(()) => {
                // SAFETY: a transaction is open.
                check(
                    unsafe { FwpmTransactionCommit0(engine.0) },
                    "committing the filters",
                )
            }
            Err(error) => {
                // SAFETY: a transaction is open.
                unsafe { FwpmTransactionAbort0(engine.0) };
                Err(error)
            }
        }
    }

    /// Installs the persistent filters of `plan`, replacing any of a run before, in one transaction (all or none).
    pub fn install(plan: &[FilterSpec]) -> Result<(), String> {
        if plan.len() > MAX_FILTERS {
            return Err(format!(
                "{} filters are more than this program makes",
                plan.len()
            ));
        }
        let engine = Engine::open()?;
        in_transaction(&engine, |engine| {
            delete_all(engine)?;
            let mut provider_name = name("AnixOps Net gateway");
            let mut provider = FWPM_PROVIDER0::default();
            provider.providerKey = PROVIDER_KEY;
            provider.displayData.name = provider_name.as_mut_ptr();
            provider.flags = FWPM_PROVIDER_FLAG_PERSISTENT;
            // SAFETY: the provider and its name outlive the call.
            check(
                unsafe { FwpmProviderAdd0(engine.0, &provider, std::ptr::null_mut()) },
                "adding the provider",
            )?;
            let mut sublayer_name = name("AnixOps Net gateway kill switch");
            let mut provider_key = PROVIDER_KEY;
            let mut sublayer = FWPM_SUBLAYER0::default();
            sublayer.subLayerKey = SUBLAYER_KEY;
            sublayer.displayData.name = sublayer_name.as_mut_ptr();
            sublayer.flags = FWPM_SUBLAYER_FLAG_PERSISTENT;
            sublayer.providerKey = &mut provider_key;
            sublayer.weight = 0x4000;
            // SAFETY: the sublayer, its name and the provider key outlive the call.
            check(
                unsafe { FwpmSubLayerAdd0(engine.0, &sublayer, std::ptr::null_mut()) },
                "adding the sublayer",
            )?;
            for (n, spec) in plan.iter().enumerate() {
                add_filter(engine, n, spec, &mut provider_key)?;
            }
            Ok(())
        })
    }

    fn add_filter(
        engine: &Engine,
        n: usize,
        spec: &FilterSpec,
        provider_key: &mut GUID,
    ) -> Result<(), String> {
        let mut filter_name = name(&spec.name);
        let mut arrival = spec.arrival;
        let mut nexthop = spec.nexthop.unwrap_or(0);
        let mut conditions: Vec<FWPM_FILTER_CONDITION0> = Vec::new();
        let mut condition = |field: GUID, value: &mut u64| {
            let mut entry = FWPM_FILTER_CONDITION0::default();
            entry.fieldKey = field;
            entry.matchType = FWP_MATCH_EQUAL;
            entry.conditionValue.r#type = FWP_UINT64;
            entry.conditionValue.Anonymous.uint64 = value;
            conditions.push(entry);
        };
        // IPFORWARD_V4 has no IP_ARRIVAL_INTERFACE / IP_NEXTHOP_INTERFACE fields (adding such a filter fails with
        // FWP_E_CONDITION_NOT_FOUND); its interface LUID fields are the physical arrival and next-hop interfaces.
        condition(FWPM_CONDITION_IP_PHYSICAL_ARRIVAL_INTERFACE, &mut arrival);
        if spec.nexthop.is_some() {
            condition(FWPM_CONDITION_IP_PHYSICAL_NEXTHOP_INTERFACE, &mut nexthop);
        }
        let mut filter = FWPM_FILTER0::default();
        filter.filterKey = filter_key(n);
        filter.displayData.name = filter_name.as_mut_ptr();
        filter.flags = FWPM_FILTER_FLAG_PERSISTENT;
        filter.providerKey = provider_key;
        filter.layerKey = FWPM_LAYER_IPFORWARD_V4;
        filter.subLayerKey = SUBLAYER_KEY;
        filter.weight.r#type = FWP_UINT8;
        filter.weight.Anonymous.uint8 = spec.weight;
        filter.numFilterConditions = conditions.len() as u32;
        filter.filterCondition = conditions.as_mut_ptr();
        filter.action.r#type = match spec.verdict {
            Verdict::Permit => FWP_ACTION_PERMIT,
            Verdict::Block => FWP_ACTION_BLOCK,
        };
        let mut id = 0_u64;
        // SAFETY: the filter, its name, conditions (and the values they point to) and the provider key outlive the call.
        check(
            unsafe { FwpmFilterAdd0(engine.0, &filter, std::ptr::null_mut(), &mut id) },
            "adding a filter",
        )
    }

    /// Removes the filters, the sublayer and the provider; nothing there is not an error.
    pub fn remove() -> Result<(), String> {
        let engine = Engine::open()?;
        in_transaction(&engine, delete_all)
    }
}

/// The local-network adapters among `adapters`: physical Ethernet / Wi-Fi with a private IPv4 address.
fn lans_of(adapters: Vec<Adapter>) -> Vec<Lan> {
    let mut lans: Vec<Lan> = adapters
        .into_iter()
        .filter(|adapter| !skipped(&adapter.alias, adapter.if_type, adapter.physical))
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

pub struct WindowsHost;

impl Host for WindowsHost {
    fn lans(&self) -> Vec<Lan> {
        lans_of(adapters())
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

    fn install_filter(&self, lans: &[String], tunnels: &[String]) -> Result<bool, String> {
        let list = adapters();
        let luids = |aliases: &[String]| -> Result<Vec<u64>, String> {
            aliases
                .iter()
                .map(|alias| {
                    let index = index_of(&list, alias)
                        .ok_or_else(|| format!("{alias}: no such adapter"))?;
                    luid_of(index)
                })
                .collect()
        };
        let plan = plan_filters(&luids(lans)?, &luids(tunnels)?);
        wfp::install(&plan)?;
        Ok(true)
    }

    fn remove_filter(&self) -> Result<(), String> {
        wfp::remove()
    }

    fn clear_stale_filter(&self) -> Result<(), String> {
        wfp::remove()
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
            physical: true,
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
            IF_TYPE_SOFTWARE_LOOPBACK,
            true
        ));
        assert!(skipped("vEthernet (WSL)", 6, true));
        assert!(skipped(ADAPTER_NAME, 6, true));
        assert!(skipped("Teredo", IF_TYPE_TUNNEL, true));
        assert!(!skipped("Ethernet", 6, true));
        assert!(!skipped("Wi-Fi", 71, true));
        // VPN and virtual adapters that pose as Ethernet, or are not Ethernet or Wi-Fi at all.
        assert!(skipped("WireGuard", 53, true));
        assert!(
            skipped("Ethernet 2", 6, false),
            "a TAP adapter has no connector"
        );
        assert!(skipped("ZeroTier One", 6, false));
        assert!(skipped("Ethernet", 23, true), "PPP");
    }

    #[test]
    fn only_physical_adapters_with_a_private_address_are_the_lan() {
        let adapter = |alias: &str, if_type, physical, address: &str| Adapter {
            alias: alias.into(),
            index: 1,
            if_type,
            physical,
            addresses: vec![address.parse().unwrap()],
        };
        let lans = lans_of(vec![
            adapter("WireGuard", 53, true, "10.0.0.2"),
            adapter("TAP", 6, false, "10.8.0.2"),
            adapter("vEthernet (Default Switch)", 6, false, "172.20.0.1"),
            adapter("Ethernet", 6, true, "192.168.1.5"),
            adapter("Wi-Fi", 71, true, "8.8.8.8"),
        ]);
        assert_eq!(lans.len(), 1);
        assert_eq!(lans[0].name, "Ethernet");
    }

    #[test]
    fn the_physical_flags_need_hardware_and_a_connector() {
        assert!(physical_flags(0b101));
        assert!(!physical_flags(0b001));
        assert!(!physical_flags(0b100));
        assert!(!physical_flags(0));
    }

    #[test]
    fn the_kill_switch_permits_lan_and_tunnel_and_blocks_the_rest() {
        let plan = plan_filters(&[1, 2], &[9]);
        let permits: Vec<(u64, Option<u64>)> = plan
            .iter()
            .filter(|spec| spec.verdict == Verdict::Permit)
            .map(|spec| (spec.arrival, spec.nexthop))
            .collect();
        assert_eq!(
            permits,
            [(1, Some(9)), (9, Some(1)), (2, Some(9)), (9, Some(2))]
        );
        let blocks: Vec<u64> = plan
            .iter()
            .filter(|spec| spec.verdict == Verdict::Block)
            .inspect(|spec| assert_eq!(spec.nexthop, None, "a block has no destination: all of it"))
            .map(|spec| spec.arrival)
            .collect();
        assert_eq!(blocks, [1, 2, 9]);
        // No LAN to LAN permit: the hairpin falls to the block.
        assert!(!permits
            .iter()
            .any(|(from, to)| *from != 9 && *to != Some(9)));
        // Permits are evaluated before blocks.
        let lowest_permit = plan
            .iter()
            .filter(|s| s.verdict == Verdict::Permit)
            .map(|s| s.weight)
            .min();
        let highest_block = plan
            .iter()
            .filter(|s| s.verdict == Verdict::Block)
            .map(|s| s.weight)
            .max();
        assert!(lowest_permit > highest_block);
        assert!(plan.iter().all(|spec| spec.weight <= 15));
    }

    #[test]
    fn the_filter_keys_are_distinct_and_fit_the_removal_range() {
        let plan = plan_filters(&[1, 2, 3], &[9, 10]);
        assert!(plan.len() <= MAX_FILTERS);
        let id = |guid: GUID| (guid.data1, guid.data2, guid.data3, guid.data4);
        let keys: std::collections::BTreeSet<_> =
            (0..MAX_FILTERS).map(|n| id(filter_key(n))).collect();
        assert_eq!(keys.len(), MAX_FILTERS);
        assert!(!keys.contains(&id(PROVIDER_KEY)));
        assert!(!keys.contains(&id(SUBLAYER_KEY)));
    }
}
