//! The default gateway of the physical network, told to the engine with `set_network` (`router`): the gateway hop
//! of `path_latency` probes it and `ROUTER:` conditions of `subnet` policy groups match it. Read from the routing
//! table on Linux and Windows, leaving out our own adapters; Android asks its platform (`Platform::router`).

use std::net::IpAddr;

/// A next hop in `fe80::/10` is left out: it means something only together with its interface, and the engine
/// takes no zone, so probing it would read as an unreachable gateway.
#[cfg(any(target_os = "linux", windows, test))]
fn is_link_local(address: IpAddr) -> bool {
    matches!(address, IpAddr::V6(address) if address.segments()[0] & 0xffc0 == 0xfe80)
}

/// The next hop of the machine's best default route, IPv4 before IPv6; `None` without one, and on the systems
/// whose platform answers instead.
pub fn default_gateway() -> Option<IpAddr> {
    #[cfg(target_os = "linux")]
    {
        let read = |path| std::fs::read_to_string(path).ok();
        read("/proc/net/route")
            .and_then(|table| parse_route(&table))
            .or_else(|| parse_ipv6_route(&read("/proc/net/ipv6_route")?))
    }
    #[cfg(windows)]
    {
        windows::best(&windows::candidates())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// `RTF_GATEWAY`: the route goes through a next hop.
#[cfg(any(target_os = "linux", test))]
const GATEWAY_FLAG: u32 = 0x2;

#[cfg(any(target_os = "linux", test))]
fn is_ours(interface: &str) -> bool {
    interface == "lo" || interface.starts_with("anxtun") || interface.starts_with("anxmesh")
}

/// The gateway of the lowest-metric default route in the text of `/proc/net/route`. Addresses there are the
/// hexadecimal of the value as it lies in memory.
#[cfg(any(target_os = "linux", test))]
fn parse_route(table: &str) -> Option<IpAddr> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            // interface, destination, gateway, flags, refcount, use, metric, mask
            let fields: Vec<&str> = line.split_whitespace().collect();
            let hex = |index: usize| u32::from_str_radix(fields.get(index)?, 16).ok();
            let gateway = hex(2)?;
            let default = hex(1)? == 0 && hex(7)? == 0;
            let usable = default && gateway != 0 && hex(3)? & GATEWAY_FLAG != 0;
            (usable && !is_ours(fields.first()?)).then(|| {
                let metric = fields.get(6).and_then(|text| text.parse::<u32>().ok());
                (metric.unwrap_or(u32::MAX), gateway)
            })
        })
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, gateway)| IpAddr::from(gateway.to_ne_bytes()))
}

/// The gateway of the lowest-metric default route in the text of `/proc/net/ipv6_route`, whose addresses are 32
/// hexadecimal digits in network order.
#[cfg(any(target_os = "linux", test))]
fn parse_ipv6_route(table: &str) -> Option<IpAddr> {
    table
        .lines()
        .filter_map(|line| {
            // destination, prefix length, source, source length, next hop, metric, refcount, use, flags, interface
            let fields: Vec<&str> = line.split_whitespace().collect();
            let address = |index: usize| u128::from_str_radix(fields.get(index)?, 16).ok();
            let hex = |index: usize| u32::from_str_radix(fields.get(index)?, 16).ok();
            let gateway = address(4)?;
            let default = address(0)? == 0 && hex(1)? == 0;
            let usable = default && gateway != 0 && hex(8)? & GATEWAY_FLAG != 0;
            (usable && !is_ours(fields.get(9)?)).then(|| (hex(5).unwrap_or(u32::MAX), gateway))
        })
        .map(|(metric, gateway)| (metric, IpAddr::from(gateway.to_be_bytes())))
        .filter(|(_, gateway)| !is_link_local(*gateway))
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, gateway)| gateway)
}

#[cfg(any(windows, test))]
mod windows {
    use std::net::IpAddr;

    /// One default route (`0.0.0.0/0` or `::/0`) on a connected interface.
    pub(super) struct Candidate {
        pub next_hop: IpAddr,
        /// The route's metric plus its interface's, as Windows weighs default routes.
        pub metric: u32,
        /// On one of our own adapters.
        pub ours: bool,
    }

    /// The next hop of the best of `routes`: IPv4 before IPv6, then the lowest metric.
    pub(super) fn best(routes: &[Candidate]) -> Option<IpAddr> {
        routes
            .iter()
            .filter(|route| !route.ours && !route.next_hop.is_unspecified())
            .filter(|route| !super::is_link_local(route.next_hop))
            .min_by_key(|route| (route.next_hop.is_ipv6(), route.metric))
            .map(|route| route.next_hop)
    }

    #[cfg(windows)]
    pub(super) use native::candidates;

    #[cfg(windows)]
    mod native {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

        use windows_sys::Win32::Foundation::NO_ERROR;
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfEntry2, GetIpForwardTable2, GetIpInterfaceEntry,
            InitializeIpInterfaceEntry, MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2,
            MIB_IPINTERFACE_ROW,
        };
        use windows_sys::Win32::Networking::WinSock::{
            AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_INET,
        };

        use super::Candidate;
        use crate::backend::mesh_dns::ADAPTER_NAME;

        /// The default routes of both families on connected interfaces; empty when the table cannot be read.
        pub(in super::super) fn candidates() -> Vec<Candidate> {
            let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
            // SAFETY: `table` receives a table this function frees.
            let result = unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table) };
            if result != NO_ERROR || table.is_null() {
                return Vec::new();
            }
            // SAFETY: the call filled `NumEntries` rows, read here and freed once below.
            let routes = unsafe {
                let first = std::ptr::addr_of!((*table).Table).cast::<MIB_IPFORWARD_ROW2>();
                std::slice::from_raw_parts(first, (*table).NumEntries as usize)
                    .iter()
                    .filter_map(candidate)
                    .collect()
            };
            // SAFETY: the table came from GetIpForwardTable2 and nothing points into it any more.
            unsafe { FreeMibTable(table.cast_const().cast()) };
            routes
        }

        fn candidate(row: &MIB_IPFORWARD_ROW2) -> Option<Candidate> {
            if row.DestinationPrefix.PrefixLength != 0 || row.Loopback {
                return None;
            }
            let next_hop = address(&row.NextHop)?;
            // SAFETY: `si_family` is the tag every variant of the union starts with.
            let family = unsafe { row.DestinationPrefix.Prefix.si_family };
            let interface = interface_metric(family, row.InterfaceIndex)?;
            Some(Candidate {
                next_hop,
                metric: row.Metric.saturating_add(interface),
                ours: is_ours(row.InterfaceIndex),
            })
        }

        fn address(address: &SOCKADDR_INET) -> Option<IpAddr> {
            // SAFETY: the family says which variant of the union is filled.
            unsafe {
                match address.si_family {
                    AF_INET => Some(IpAddr::V4(Ipv4Addr::from(
                        address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
                    ))),
                    AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(address.Ipv6.sin6_addr.u.Byte))),
                    _ => None,
                }
            }
        }

        /// The interface's metric; `None` when it is gone or not connected.
        fn interface_metric(family: u16, index: u32) -> Option<u32> {
            // SAFETY: the row is plain data, all zero is a valid value.
            let mut row: MIB_IPINTERFACE_ROW = unsafe { std::mem::zeroed() };
            // SAFETY: `row` is valid for writes.
            unsafe { InitializeIpInterfaceEntry(&mut row) };
            row.Family = family;
            row.InterfaceIndex = index;
            // SAFETY: `row` is valid for reads and writes.
            let result = unsafe { GetIpInterfaceEntry(&mut row) };
            (result == NO_ERROR && row.Connected).then_some(row.Metric)
        }

        fn is_ours(index: u32) -> bool {
            // SAFETY: the row is plain data, all zero is a valid value; the call fills it for the index set.
            let mut row: MIB_IF_ROW2 = unsafe { std::mem::zeroed() };
            row.InterfaceIndex = index;
            // SAFETY: `row` is valid for reads and writes.
            if unsafe { GetIfEntry2(&mut row) } != NO_ERROR {
                return false;
            }
            let length = row.Alias.iter().position(|unit| *unit == 0);
            String::from_utf16_lossy(&row.Alias[..length.unwrap_or(row.Alias.len())])
                .starts_with(ADAPTER_NAME)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::windows::{best, Candidate};
    use super::*;

    const HEADER: &str =
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n";

    #[test]
    #[cfg(target_endian = "little")]
    fn the_lowest_metric_default_route_with_a_gateway_is_taken() {
        let table = format!(
            "{HEADER}\
             anxtun0\t00000000\t010012C6\t0003\t0\t0\t0\t00000000\t0\t0\t0\n\
             tun0\t00000000\t00000000\t0001\t0\t0\t1\t00000000\t0\t0\t0\n\
             wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
             eth0\t00000000\t01010A0A\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
             eth0\t00010A0A\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n"
        );
        assert_eq!(parse_route(&table), Some("10.10.1.1".parse().unwrap()));
        assert_eq!(parse_route(HEADER), None);
    }

    #[test]
    fn an_ipv6_default_route_is_read_in_network_order() {
        let zero = "00000000000000000000000000000000";
        let line = |next: &str, metric: &str, flags: &str, name: &str| {
            format!("{zero} 00 {zero} 00 {next} {metric} 00000001 00000000 {flags} {name}\n")
        };
        let table = [
            line(zero, "ffffffff", "00200200", "lo"),
            line(
                "fe800000000000000000000000000002",
                "00000001",
                "00000003",
                "wlan0",
            ),
            line(
                "20010db8000000000000000000000001",
                "00000064",
                "00000003",
                "eth0",
            ),
            line(
                "fd004e43000000000000000000000001",
                "00000001",
                "00000003",
                "anxtun0",
            ),
        ]
        .concat();
        assert_eq!(
            parse_ipv6_route(&table),
            Some("2001:db8::1".parse().unwrap())
        );
        assert_eq!(parse_ipv6_route(""), None);
        let link_local = line(
            "fe800000000000000000000000000002",
            "00000001",
            "00000003",
            "wlan0",
        );
        assert_eq!(parse_ipv6_route(&link_local), None);
    }

    #[test]
    fn windows_prefers_ipv4_and_leaves_our_adapters_out() {
        let route = |next: &str, metric, ours| Candidate {
            next_hop: next.parse().unwrap(),
            metric,
            ours,
        };
        let routes = [
            route("10.0.0.1", 1, true),
            route("0.0.0.0", 2, false),
            route("fe80::1", 3, false),
            route("192.168.1.1", 50, false),
            route("192.168.2.1", 25, false),
        ];
        assert_eq!(best(&routes), Some("192.168.2.1".parse().unwrap()));
        assert_eq!(best(&routes[..3]), None);
        let global = [route("fe80::1", 1, false), route("2001:db8::1", 9, false)];
        assert_eq!(best(&global), Some("2001:db8::1".parse().unwrap()));
    }
}
