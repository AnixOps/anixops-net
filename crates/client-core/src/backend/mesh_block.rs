//! The block on the mesh's scope that does not depend on the adapter (1.4 coexistence C3b,
//! `docs/architecture/mesh-module.md` 「范围阻断」): while it is in place, traffic to the mesh's ranges is rejected on
//! every interface, so that a mesh adapter that failed, was removed or is not up yet never sends it over the machine's
//! default route. On Linux it is an nftables table of its own ([`TABLE`]), apart from the guards of the mesh and TUN
//! devices (`mesh_device::TABLE`, `TUN_TABLE`): removing a device or its guard leaves it, and only [`ScopeBlock::unblock`]
//! (or a daemon that finds none wanted) removes it.
//!
//! Everything here but [`SystemNft`] is plain text and sets, so it is tested on every platform; Windows takes the
//! same [`ScopeBlock`] logic with its own backend (WFP filters instead of nftables).
//!
//! Limits, by design: nftables cannot match a DNS name, so the mesh's DNS suffixes are not blocked here. The mesh DNS
//! servers lie inside the ranges and are unreachable while the block stands, and the machine's ordinary resolver only
//! ever answers `NXDOMAIN` for the mesh names (the link's routing domains that sent them elsewhere are gone with the
//! adapter).

use std::collections::BTreeSet;
use std::net::IpAddr;

use engine_embedded::mesh_coexist::{FaultCode, MeshScope};
use outbound_mesh::IpNet;
use serde_json::Value;

/// The nftables table of the block. Not the table of any device's guard: those go with their device, this one stays.
pub const TABLE: &str = "anixops_net_mesh_block";

/// What the block needs of nftables.
pub trait NftBackend {
    /// Runs one `nft -f -` transaction; it is applied whole or not at all.
    fn apply(&mut self, rules: &str) -> Result<(), String>;
    /// Deletes the table; a table that is not there counts as deleted.
    fn delete_table(&mut self) -> Result<(), String>;
    /// The table as `nft -j list table`, `None` when there is none.
    fn list_table(&mut self) -> Result<Option<String>, String>;
}

/// The ranges as the block states them: one spelling each, no range inside another, IPv4 before IPv6, so that nftables
/// never sees overlapping intervals (it refuses them) and the same scope always gives the same rules.
pub fn canonical(ranges: &[IpNet]) -> Vec<IpNet> {
    let mut sorted: Vec<IpNet> = ranges.iter().map(IpNet::trunc).collect();
    sorted.sort();
    sorted.dedup();
    let mut kept: Vec<IpNet> = Vec::new();
    for net in sorted {
        let covered = kept.iter().any(|known| {
            known.is_ipv4() == net.is_ipv4()
                && known.prefix() <= net.prefix()
                && known.contains(net.network())
        });
        if !covered {
            kept.push(net);
        }
    }
    kept
}

/// The union of two scopes' ranges and suffixes, in the block's canonical order.
pub fn union(left: &MeshScope, right: &MeshScope) -> MeshScope {
    let all: Vec<IpNet> = left.ranges.iter().chain(&right.ranges).copied().collect();
    let suffixes: BTreeSet<String> = left
        .suffixes
        .iter()
        .chain(&right.suffixes)
        .cloned()
        .collect();
    MeshScope {
        ranges: canonical(&all),
        suffixes: suffixes.into_iter().collect(),
    }
}

pub(super) fn net_text(net: &IpNet) -> String {
    format!("{}/{}", net.network(), net.prefix())
}

fn set_text(nets: &[&IpNet]) -> String {
    nets.iter()
        .map(|net| net_text(net))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The rules of the block for `scope`, as one transaction that replaces the table of an earlier call (or of an
/// earlier run): the table is added, deleted and defined again inside one `nft -f` batch, which nftables applies
/// atomically, so that widening a block never leaves a moment without it. Traffic to the ranges is rejected at once
/// (a TCP reset, else an ICMP admin-prohibited answer) in the output and forward hooks, on every interface. Ahead of
/// the guards' priority so that nothing accepts it first.
pub fn ruleset(scope: &MeshScope) -> String {
    let ranges = canonical(&scope.ranges);
    let v4: Vec<&IpNet> = ranges.iter().filter(|net| net.is_ipv4()).collect();
    let v6: Vec<&IpNet> = ranges.iter().filter(|net| !net.is_ipv4()).collect();
    let mut sets = String::new();
    let mut rules = String::new();
    for (nets, set, family, kind) in [
        (&v4, "mesh_v4", "ip", "ipv4_addr"),
        (&v6, "mesh_v6", "ip6", "ipv6_addr"),
    ] {
        if nets.is_empty() {
            continue;
        }
        sets.push_str(&format!(
            "\tset {set} {{\n\t\ttype {kind}\n\t\tflags interval\n\t\telements = {{ {} }}\n\t}}\n",
            set_text(nets)
        ));
        rules.push_str(&format!(
            "\t\t{family} daddr @{set} meta l4proto tcp counter reject with tcp reset\n\
             \t\t{family} daddr @{set} counter reject with icmpx type admin-prohibited\n"
        ));
    }
    let chain = |name: &str| {
        format!(
            "\tchain {name} {{\n\
             \t\ttype filter hook {name} priority -20; policy accept;\n\
             {rules}\
             \t}}\n"
        )
    };
    format!(
        "add table inet {TABLE}\n\
         delete table inet {TABLE}\n\
         table inet {TABLE} {{\n\
         {sets}{}{}\
         }}\n",
        chain("output"),
        chain("forward")
    )
}

/// The smallest list of networks that covers exactly `start..=end` (nftables lists an element that is not one
/// prefix as a range).
fn range_nets(start: IpAddr, end: IpAddr) -> Option<Vec<IpNet>> {
    let (mut current, last, bits, v4) = match (start, end) {
        (IpAddr::V4(start), IpAddr::V4(end)) => (
            u128::from(u32::from(start)),
            u128::from(u32::from(end)),
            32,
            true,
        ),
        (IpAddr::V6(start), IpAddr::V6(end)) => (u128::from(start), u128::from(end), 128, false),
        _ => return None,
    };
    if current > last {
        return None;
    }
    let make = |value: u128, prefix: u32| -> Option<IpNet> {
        let address = if v4 {
            IpAddr::V4(u32::try_from(value).ok()?.into())
        } else {
            IpAddr::V6(value.into())
        };
        IpNet::new(address, u8::try_from(prefix).ok()?)
    };
    let mut nets = Vec::new();
    loop {
        let mut size = if current == 0 {
            bits
        } else {
            current.trailing_zeros().min(bits)
        };
        // The block must not run past `last`.
        while size > 0 {
            let span = if size >= 128 {
                u128::MAX
            } else {
                (1u128 << size) - 1
            };
            if current.checked_add(span).is_some_and(|end| end <= last) {
                break;
            }
            size -= 1;
        }
        let span = if size >= 128 {
            u128::MAX
        } else {
            (1u128 << size) - 1
        };
        nets.push(make(current, bits - size)?);
        match current.checked_add(span) {
            Some(end) if end < last => current = end + 1,
            _ => return Some(nets),
        }
    }
}

fn element_nets(element: &Value) -> Option<Vec<IpNet>> {
    match element {
        Value::String(host) => Some(vec![IpNet::host(host.parse().ok()?)]),
        Value::Object(object) => {
            if let Some(prefix) = object.get("prefix") {
                let address: IpAddr = prefix.get("addr")?.as_str()?.parse().ok()?;
                let length = u8::try_from(prefix.get("len")?.as_u64()?).ok()?;
                Some(vec![IpNet::new(address, length)?])
            } else if let Some(Value::Array(range)) = object.get("range") {
                range_nets(
                    range.first()?.as_str()?.parse().ok()?,
                    range.get(1)?.as_str()?.parse().ok()?,
                )
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The scope a block table states, from `nft -j list table inet anixops_net_mesh_block`. `None` when the text is not
/// what this module writes (a set it cannot read): the caller then knows a table is there but not what it blocks.
pub fn parse_listing(json: &str) -> Option<MeshScope> {
    let listing: Value = serde_json::from_str(json).ok()?;
    let mut ranges = Vec::new();
    for item in listing.get("nftables")?.as_array()? {
        let Some(set) = item.get("set") else { continue };
        if set.get("table").and_then(Value::as_str) != Some(TABLE) {
            continue;
        }
        // A set with no element has none of the key.
        let elements = set.get("elem").and_then(Value::as_array);
        for element in elements.into_iter().flatten() {
            ranges.extend(element_nets(element)?);
        }
    }
    Some(MeshScope {
        ranges: canonical(&ranges),
        suffixes: Vec::new(),
    })
}

/// What a failed `nft` call is: a refused access is `permission_denied`, anything else `block_failed`.
fn fault_of(text: &str) -> FaultCode {
    if text.contains("Operation not permitted") || text.contains("Permission denied") {
        FaultCode::PermissionDenied
    } else {
        FaultCode::BlockFailed
    }
}

/// What [`ScopeBlock::found`] saw of a table an earlier run left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leftover {
    /// None.
    None,
    /// A block table with the ranges it states.
    Block(MeshScope),
    /// A table is there but its ranges cannot be read: it is kept as the block, and the first `block` call replaces
    /// it with the scope it is given.
    Unreadable,
}

/// The block of one host: remembers what it blocks, widens it atomically and removes it only when told to.
pub struct ScopeBlock<N: NftBackend> {
    nft: N,
    /// What the table states now (after the last successful call, or what was found).
    blocked: Option<MeshScope>,
}

impl<N: NftBackend> ScopeBlock<N> {
    pub fn new(nft: N) -> Self {
        Self { nft, blocked: None }
    }

    pub fn backend(&self) -> &N {
        &self.nft
    }

    pub fn backend_mut(&mut self) -> &mut N {
        &mut self.nft
    }

    /// Looks for a table an earlier run left (the daemon's start). It is never removed here: a crash with the block
    /// in place must keep it until the mesh is ready again (`AdapterController::with_existing_block`).
    pub fn found(&mut self) -> Result<Leftover, FaultCode> {
        let Some(listing) = self.nft.list_table().map_err(|error| fault_of(&error))? else {
            return Ok(Leftover::None);
        };
        match parse_listing(&listing) {
            Some(scope) => {
                self.blocked = Some(scope.clone());
                Ok(Leftover::Block(scope))
            }
            None => {
                self.blocked = Some(MeshScope::default());
                Ok(Leftover::Unreadable)
            }
        }
    }

    /// Blocks `scope` united with what is blocked now, in one transaction. A failed transaction changes nothing: the
    /// table of before stays whole, and so does the memory of it.
    pub fn block(&mut self, scope: &MeshScope) -> Result<(), FaultCode> {
        let wanted = match &self.blocked {
            Some(known) => union(known, scope),
            None => union(&MeshScope::default(), scope),
        };
        self.nft
            .apply(&ruleset(&wanted))
            .map_err(|error| fault_of(&error))?;
        self.blocked = Some(wanted);
        Ok(())
    }

    /// Removes the table. A failed removal leaves the block counted as in place.
    pub fn unblock(&mut self) -> Result<(), FaultCode> {
        self.nft.delete_table().map_err(|error| fault_of(&error))?;
        self.blocked = None;
        Ok(())
    }

    /// What the table states now, `None` when there is none.
    pub fn blocked(&self) -> Option<&MeshScope> {
        self.blocked.as_ref()
    }
}

/// `nft` on the machine, run as root by the daemon like the guards (`mesh_device`).
#[cfg(target_os = "linux")]
#[derive(Debug, Default)]
pub struct SystemNft;

#[cfg(target_os = "linux")]
impl NftBackend for SystemNft {
    fn apply(&mut self, rules: &str) -> Result<(), String> {
        use super::mesh_device::{program, run, text, CONFIG_TIMEOUT};
        let nft = program("nft").map_err(|error| {
            format!("the scope block could not be set (nftables is needed): {error}")
        })?;
        let output = run(&nft, &["-f", "-"], Some(rules), CONFIG_TIMEOUT)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "the scope block could not be set: {}",
                text(&output.stderr)
            ))
        }
    }

    fn delete_table(&mut self) -> Result<(), String> {
        use super::mesh_device::{program, run, text, CONFIG_TIMEOUT};
        // A machine without nftables has no table of ours.
        let Ok(nft) = program("nft") else {
            return Ok(());
        };
        let output = run(
            &nft,
            &["delete", "table", "inet", TABLE],
            None,
            CONFIG_TIMEOUT,
        )?;
        let stderr = text(&output.stderr);
        if output.status.success() || stderr.contains("No such file or directory") {
            Ok(())
        } else {
            Err(format!("the scope block could not be removed: {stderr}"))
        }
    }

    fn list_table(&mut self) -> Result<Option<String>, String> {
        use super::mesh_device::{program, run, text, CONFIG_TIMEOUT};
        let Ok(nft) = program("nft") else {
            return Ok(None);
        };
        let output = run(
            &nft,
            &["-j", "list", "table", "inet", TABLE],
            None,
            CONFIG_TIMEOUT,
        )?;
        let stderr = text(&output.stderr);
        if output.status.success() {
            Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
        } else if stderr.contains("No such file or directory") {
            Ok(None)
        } else {
            Err(format!("the scope block could not be read: {stderr}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(text: &str) -> IpNet {
        IpNet::parse(text).unwrap()
    }

    fn scope(ranges: &[&str]) -> MeshScope {
        MeshScope {
            ranges: ranges.iter().map(|text| net(text)).collect(),
            suffixes: vec!["mesh.example".to_string()],
        }
    }

    /// An nftables that records what it was asked and can be made to fail.
    #[derive(Default)]
    struct FakeNft {
        applied: Vec<String>,
        deleted: usize,
        listing: Option<String>,
        error: Option<String>,
    }

    impl NftBackend for FakeNft {
        fn apply(&mut self, rules: &str) -> Result<(), String> {
            match &self.error {
                Some(error) => Err(error.clone()),
                None => {
                    self.applied.push(rules.to_string());
                    Ok(())
                }
            }
        }

        fn delete_table(&mut self) -> Result<(), String> {
            match &self.error {
                Some(error) => Err(error.clone()),
                None => {
                    self.deleted += 1;
                    Ok(())
                }
            }
        }

        fn list_table(&mut self) -> Result<Option<String>, String> {
            Ok(self.listing.clone())
        }
    }

    #[test]
    fn the_ruleset_rejects_both_families_in_output_and_forward_in_one_transaction() {
        let rules = ruleset(&scope(&[
            "198.51.100.0/24",
            "192.0.2.0/24",
            "2001:db8::/32",
        ]));
        let chain = |name: &str| {
            format!(
                "\tchain {name} {{\n\
                 \t\ttype filter hook {name} priority -20; policy accept;\n\
                 \t\tip daddr @mesh_v4 meta l4proto tcp counter reject with tcp reset\n\
                 \t\tip daddr @mesh_v4 counter reject with icmpx type admin-prohibited\n\
                 \t\tip6 daddr @mesh_v6 meta l4proto tcp counter reject with tcp reset\n\
                 \t\tip6 daddr @mesh_v6 counter reject with icmpx type admin-prohibited\n\
                 \t}}\n"
            )
        };
        let expected = format!(
            "add table inet anixops_net_mesh_block\n\
             delete table inet anixops_net_mesh_block\n\
             table inet anixops_net_mesh_block {{\n\
             \tset mesh_v4 {{\n\
             \t\ttype ipv4_addr\n\
             \t\tflags interval\n\
             \t\telements = {{ 192.0.2.0/24, 198.51.100.0/24 }}\n\
             \t}}\n\
             \tset mesh_v6 {{\n\
             \t\ttype ipv6_addr\n\
             \t\tflags interval\n\
             \t\telements = {{ 2001:db8::/32 }}\n\
             \t}}\n\
             {}{}\
             }}\n",
            chain("output"),
            chain("forward")
        );
        assert_eq!(rules, expected);
    }

    #[test]
    fn one_family_has_only_its_own_set_and_rules() {
        let rules = ruleset(&scope(&["2001:db8:1::/48"]));
        assert!(rules.contains("set mesh_v6"));
        assert!(rules.contains("ip6 daddr @mesh_v6 counter reject"));
        assert!(!rules.contains("mesh_v4"));
        assert!(!rules.contains("ip daddr"));
    }

    #[test]
    fn an_empty_scope_is_a_table_with_empty_chains() {
        let rules = ruleset(&MeshScope::default());
        assert_eq!(
            rules,
            "add table inet anixops_net_mesh_block\n\
             delete table inet anixops_net_mesh_block\n\
             table inet anixops_net_mesh_block {\n\
             \tchain output {\n\
             \t\ttype filter hook output priority -20; policy accept;\n\
             \t}\n\
             \tchain forward {\n\
             \t\ttype filter hook forward priority -20; policy accept;\n\
             \t}\n\
             }\n"
        );
    }

    #[test]
    fn the_ranges_are_masked_unique_and_never_inside_one_another() {
        let kept = canonical(&[
            net("192.0.2.77/24"),
            net("192.0.2.0/24"),
            net("192.0.2.128/25"),
            net("192.0.2.9"),
            net("198.51.100.0/24"),
            net("2001:db8:1::/48"),
            net("2001:db8::/32"),
        ]);
        assert_eq!(
            kept.iter().map(net_text).collect::<Vec<_>>(),
            ["192.0.2.0/24", "198.51.100.0/24", "2001:db8::/32"]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn its_table_is_not_the_table_of_any_guard() {
        use super::super::mesh_device::{TABLE as MESH_GUARD, TUN_TABLE};
        assert_ne!(TABLE, MESH_GUARD);
        assert_ne!(TABLE, TUN_TABLE);
        // The guards are removed by name when their device is not there; the block must not share one.
        assert!(!MESH_GUARD.starts_with(TABLE) && !TUN_TABLE.starts_with(TABLE));
    }

    #[test]
    fn widening_replaces_the_table_in_one_transaction_and_never_removes_it_first() {
        let mut block = ScopeBlock::new(FakeNft::default());
        block.block(&scope(&["192.0.2.0/24"])).unwrap();
        block
            .block(&scope(&["198.51.100.0/24", "2001:db8::/32"]))
            .unwrap();
        let backend = block.backend();
        assert_eq!(
            backend.deleted, 0,
            "no gap: the table is never deleted on its own"
        );
        assert_eq!(backend.applied.len(), 2);
        let second = &backend.applied[1];
        // One batch that adds (so that the delete cannot fail), deletes and defines the table again.
        let head = format!("add table inet {TABLE}\ndelete table inet {TABLE}\ntable inet ");
        assert!(second.starts_with(&head));
        // The union: the earlier range is still in it.
        assert!(second.contains("elements = { 192.0.2.0/24, 198.51.100.0/24 }"));
        assert!(second.contains("elements = { 2001:db8::/32 }"));
        assert_eq!(
            block.blocked().unwrap().ranges,
            canonical(&[
                net("192.0.2.0/24"),
                net("198.51.100.0/24"),
                net("2001:db8::/32")
            ])
        );
    }

    #[test]
    fn a_failed_widening_keeps_what_was_blocked() {
        let mut block = ScopeBlock::new(FakeNft::default());
        block.block(&scope(&["192.0.2.0/24"])).unwrap();
        block.nft.error = Some("Error: netlink busy".to_string());
        assert_eq!(
            block.block(&scope(&["198.51.100.0/24"])),
            Err(FaultCode::BlockFailed)
        );
        assert_eq!(block.blocked().unwrap().ranges, vec![net("192.0.2.0/24")]);
        // The next success still carries the range the failed call wanted not lost: it is asked again.
        block.nft.error = None;
        block.block(&scope(&["198.51.100.0/24"])).unwrap();
        assert!(block.backend().applied[1].contains("192.0.2.0/24, 198.51.100.0/24"));
    }

    #[test]
    fn a_refused_access_is_permission_denied_and_the_rest_block_failed() {
        let mut block = ScopeBlock::new(FakeNft::default());
        block.nft.error = Some("Error: Operation not permitted".to_string());
        assert_eq!(
            block.block(&scope(&["192.0.2.0/24"])),
            Err(FaultCode::PermissionDenied)
        );
        block.nft.error = Some("something else".to_string());
        assert_eq!(
            block.block(&scope(&["192.0.2.0/24"])),
            Err(FaultCode::BlockFailed)
        );
        assert!(block.blocked().is_none());
    }

    #[test]
    fn unblocking_deletes_the_table_and_a_failure_keeps_the_block() {
        let mut block = ScopeBlock::new(FakeNft::default());
        block.block(&scope(&["192.0.2.0/24"])).unwrap();
        block.nft.error = Some("busy".to_string());
        assert_eq!(block.unblock(), Err(FaultCode::BlockFailed));
        assert!(
            block.blocked().is_some(),
            "a failed removal counts as still blocked"
        );
        block.nft.error = None;
        block.unblock().unwrap();
        assert!(block.blocked().is_none());
        assert_eq!(block.backend().deleted, 1);
        // Blocking again starts from nothing, not from the removed scope.
        block.block(&scope(&["198.51.100.0/24"])).unwrap();
        assert!(!block.backend().applied[1].contains("192.0.2.0/24"));
    }

    const LISTING: &str = r#"{"nftables":[
        {"metainfo":{"version":"1.0.9"}},
        {"table":{"family":"inet","name":"anixops_net_mesh_block","handle":7}},
        {"set":{"family":"inet","name":"mesh_v4","table":"anixops_net_mesh_block","type":"ipv4_addr",
          "flags":["interval"],"elem":[
            {"prefix":{"addr":"192.0.2.0","len":24}},
            "198.51.100.7",
            {"range":["203.0.113.1","203.0.113.9"]}]}},
        {"set":{"family":"inet","name":"mesh_v6","table":"anixops_net_mesh_block","type":"ipv6_addr",
          "flags":["interval"],"elem":[{"prefix":{"addr":"2001:db8::","len":32}}]}},
        {"set":{"family":"inet","name":"other","table":"someone_else","type":"ipv4_addr",
          "elem":["10.1.1.1"]}},
        {"chain":{"family":"inet","table":"anixops_net_mesh_block","name":"output","handle":1}}
    ]}"#;

    #[test]
    fn a_listing_gives_back_prefixes_hosts_and_ranges_of_the_blocks_own_sets() {
        let found = parse_listing(LISTING).unwrap();
        assert_eq!(
            found.ranges.iter().map(net_text).collect::<Vec<_>>(),
            [
                "192.0.2.0/24",
                "198.51.100.7/32",
                "203.0.113.1/32",
                "203.0.113.2/31",
                "203.0.113.4/30",
                "203.0.113.8/31",
                "2001:db8::/32"
            ]
        );
    }

    #[test]
    fn a_listing_that_cannot_be_read_is_not_a_scope() {
        assert!(parse_listing("not json").is_none());
        assert!(parse_listing(r#"{"other":1}"#).is_none());
        let odd = format!(
            r#"{{"nftables":[{{"set":{{"table":"{TABLE}","elem":[{{"concat":[1]}}]}}}}]}}"#
        );
        assert!(parse_listing(&odd).is_none());
        let empty = format!(r#"{{"nftables":[{{"set":{{"table":"{TABLE}","name":"mesh_v4"}}}}]}}"#);
        assert_eq!(parse_listing(&empty).unwrap().ranges, Vec::<IpNet>::new());
    }

    #[test]
    fn ranges_become_the_fewest_aligned_prefixes() {
        let text = |start: &str, end: &str| {
            range_nets(start.parse().unwrap(), end.parse().unwrap())
                .unwrap()
                .iter()
                .map(net_text)
                .collect::<Vec<_>>()
        };
        assert_eq!(text("0.0.0.0", "255.255.255.255"), ["0.0.0.0/0"]);
        assert_eq!(text("192.0.2.0", "192.0.2.255"), ["192.0.2.0/24"]);
        assert_eq!(text("192.0.2.5", "192.0.2.5"), ["192.0.2.5/32"]);
        assert_eq!(text("2001:db8::", "2001:db8::ffff"), ["2001:db8::/112"]);
        assert_eq!(
            text("::", "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"),
            ["::/0"]
        );
        assert!(range_nets("192.0.2.9".parse().unwrap(), "192.0.2.1".parse().unwrap()).is_none());
        assert!(range_nets("192.0.2.1".parse().unwrap(), "2001:db8::1".parse().unwrap()).is_none());
    }

    #[test]
    fn a_table_an_earlier_run_left_is_found_never_removed_and_widened_not_replaced_narrower() {
        let mut block = ScopeBlock::new(FakeNft {
            listing: Some(LISTING.to_string()),
            ..FakeNft::default()
        });
        let Leftover::Block(found) = block.found().unwrap() else {
            panic!("a block table is there");
        };
        assert_eq!(found.ranges.len(), 7);
        assert_eq!(block.backend().deleted, 0);
        block.block(&scope(&["10.144.144.0/24"])).unwrap();
        let rules = &block.backend().applied[0];
        assert!(
            rules.contains("192.0.2.0/24"),
            "what was left stays in the table"
        );
        assert!(rules.contains("10.144.144.0/24"));
    }

    #[test]
    fn no_table_is_none_and_an_unreadable_one_is_reported_as_such() {
        let mut block = ScopeBlock::new(FakeNft::default());
        assert_eq!(block.found().unwrap(), Leftover::None);
        assert!(block.blocked().is_none());
        let mut block = ScopeBlock::new(FakeNft {
            listing: Some("garbage".to_string()),
            ..FakeNft::default()
        });
        assert_eq!(block.found().unwrap(), Leftover::Unreadable);
        assert!(
            block.blocked().is_some(),
            "an unreadable table still counts as a block"
        );
        assert_eq!(block.backend().deleted, 0);
    }
}
