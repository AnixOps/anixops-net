//! Windows: the block on the mesh's scope that does not depend on the adapter (1.4 coexistence C3b, the counterpart of
//! `mesh_block`'s nftables table). It is a set of persistent Windows Filtering Platform (WFP) filters in a provider and
//! sublayer of their own ([`PROVIDER_KEY`], [`SUBLAYER_KEY`]), apart from the gateway's kill switch
//! (`gateway_windows`): removing the mesh adapter, its routes and its rules leaves them, and only
//! [`WfpScopeBlock::unblock`] removes them.
//!
//! Every range of the scope gets a block filter at three layers of its address family, on every interface:
//! - `ALE_AUTH_CONNECT` (connections and datagrams the machine itself starts): the call fails at once with an access
//!   error instead of timing out. This is what a TCP reset or an ICMP admin-prohibited answer is on Linux; WFP sends
//!   neither, the application just never gets a connection.
//! - `OUTBOUND_IPPACKET` (every packet the machine sends, ICMP and raw sockets included): dropped silently.
//! - `IPFORWARD` (packets the machine forwards): dropped silently, no ICMP answer.
//!
//! The filters are persistent, so they survive a crash of the service and a reboot and fail closed, like the table on
//! Linux outlives the daemon; nothing outside the next start's `found` and the controller removes them. They are
//! replaced as a whole in one transaction (`FwpmTransactionBegin0` … `Commit0`), so widening never leaves a moment
//! without the old block, and a failed transaction leaves the old filters. Filter keys are a fixed base plus a counter,
//! so that removal and reading need no enumeration. The user's own firewall rules are not touched.
//!
//! Everything but [`SystemWfp`] is plain data and a [`FilterBackend`], so the logic is tested with a fake one.
//! Limits, by design: like on Linux, DNS suffixes are not blocked (WFP does not match names). The block is a block in a
//! sublayer of its own: a hard permit another program puts in a sublayer evaluated before ours (one that clears the
//! action right of the filters behind it) can still let traffic to the range through. Such a filter is another
//! program's and is neither read nor removed here; it is documented in `docs/architecture/mesh-client.md` as a known
//! limit of the block.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use engine_embedded::mesh_coexist::{FaultCode, MeshScope};
use outbound_mesh::IpNet;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    FWP_E_ALREADY_EXISTS, FWP_E_FILTER_NOT_FOUND, FWP_E_PROVIDER_NOT_FOUND,
    FWP_E_SUBLAYER_NOT_FOUND, HANDLE,
};
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterAdd0, FwpmFilterDeleteByKey0, FwpmFilterGetByKey0,
    FwpmFreeMemory0, FwpmProviderAdd0, FwpmProviderDeleteByKey0, FwpmSubLayerAdd0,
    FwpmSubLayerDeleteByKey0, FwpmSubLayerGetByKey0, FwpmTransactionAbort0, FwpmTransactionBegin0,
    FwpmTransactionCommit0, FWPM_CONDITION_IP_DESTINATION_ADDRESS,
    FWPM_CONDITION_IP_REMOTE_ADDRESS, FWPM_FILTER0, FWPM_FILTER_CONDITION0,
    FWPM_FILTER_FLAG_PERSISTENT, FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_IPFORWARD_V4, FWPM_LAYER_IPFORWARD_V6, FWPM_LAYER_OUTBOUND_IPPACKET_V4,
    FWPM_LAYER_OUTBOUND_IPPACKET_V6, FWPM_PROVIDER0, FWPM_PROVIDER_FLAG_PERSISTENT, FWPM_SUBLAYER0,
    FWPM_SUBLAYER_FLAG_PERSISTENT, FWP_ACTION_BLOCK, FWP_MATCH_EQUAL, FWP_UINT8,
    FWP_V4_ADDR_AND_MASK, FWP_V4_ADDR_MASK, FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK,
};
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_WINNT;

use super::mesh_block::{canonical, union, Leftover};

const PROVIDER_KEY: GUID = GUID::from_u128(0x3d8a0e47_61c5_4b92_a7f3_5e1c9d2b6a10);
const SUBLAYER_KEY: GUID = GUID::from_u128(0x3d8a0e47_61c5_4b92_a7f3_5e1c9d2b6a11);
const FILTER_KEY_BASE: u128 = 0x3d8a0e47_61c5_4b92_a8f3_000000000000;
/// Three filters per range: more than this many fail the block (`block_failed`) instead of leaving some unblocked.
const MAX_FILTERS: usize = 192;
/// The weight inside the sublayer (0 to 15); a block of this sublayer is final whatever other sublayers permit.
const WEIGHT: u8 = 15;
/// The sublayer's own weight among the sublayers of the layer.
const SUBLAYER_WEIGHT: u16 = 0x8000;
/// ERROR_ACCESS_DENIED and its HRESULT form.
const ACCESS_DENIED: [u32; 2] = [5, 0x8007_0005];

fn filter_key(n: usize) -> GUID {
    GUID::from_u128(FILTER_KEY_BASE + n as u128)
}

/// Where a filter sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// Connections and datagrams the machine starts.
    Connect,
    /// Every packet the machine sends.
    Packet,
    /// Packets the machine forwards.
    Forward,
}

/// One block filter: packets to `net` at `layer` (the family is the net's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub layer: Layer,
    pub net: IpNet,
}

/// The filters for `scope`: each canonical range at the three layers, in the order of the ranges.
pub fn rules(scope: &MeshScope) -> Vec<Rule> {
    canonical(&scope.ranges)
        .into_iter()
        .flat_map(|net| {
            [Layer::Connect, Layer::Packet, Layer::Forward]
                .into_iter()
                .map(move |layer| Rule { layer, net })
        })
        .collect()
}

/// A failed call of the filtering platform: the system's code and what was being done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WfpError {
    pub code: u32,
    pub message: String,
}

impl WfpError {
    fn denied(&self) -> bool {
        ACCESS_DENIED.contains(&self.code)
    }
}

/// A refused access is `permission_denied`, anything else `block_failed`.
fn fault_of(error: &WfpError) -> FaultCode {
    if error.denied() {
        FaultCode::PermissionDenied
    } else {
        FaultCode::BlockFailed
    }
}

/// What a read of the platform found of an earlier run's block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No sublayer of ours.
    Nothing,
    /// The ranges the filters state.
    Ranges(Vec<IpNet>),
    /// Filters are there but a range cannot be read from them.
    Unreadable,
}

/// What the block needs of the filtering platform.
pub trait FilterBackend {
    /// Makes `rules` the filters of the block in one transaction (replacing any of before; none of the old stays
    /// when it succeeds, all of the old stays when it fails).
    fn replace(&mut self, rules: &[Rule]) -> Result<(), WfpError>;
    /// Removes the filters, the sublayer and the provider; nothing there counts as removed.
    fn remove_all(&mut self) -> Result<(), WfpError>;
    /// What an earlier run left.
    fn read(&mut self) -> Result<Found, WfpError>;
}

/// The block of one host: remembers what it blocks, widens it atomically and removes it only when told to.
pub struct WfpScopeBlock<B: FilterBackend> {
    backend: B,
    blocked: Option<MeshScope>,
    last_error: Option<WfpError>,
}

impl<B: FilterBackend> WfpScopeBlock<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            blocked: None,
            last_error: None,
        }
    }

    /// The system's own error of the last failed call (its code and what was being done), which the fault code
    /// alone does not carry.
    pub fn last_error(&self) -> Option<&WfpError> {
        self.last_error.as_ref()
    }

    fn fail(&mut self, error: WfpError) -> FaultCode {
        let code = fault_of(&error);
        self.last_error = Some(error);
        code
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Looks for filters an earlier run left (the service's start). They are never removed here: a crash with the
    /// block in place keeps it until the mesh is ready again (`AdapterController::with_existing_block`).
    pub fn found(&mut self) -> Result<Leftover, FaultCode> {
        let read = self.backend.read().map_err(|error| self.fail(error))?;
        match read {
            Found::Nothing => Ok(Leftover::None),
            Found::Ranges(ranges) => {
                let scope = MeshScope {
                    ranges: canonical(&ranges),
                    suffixes: Vec::new(),
                };
                self.blocked = Some(scope.clone());
                Ok(Leftover::Block(scope))
            }
            Found::Unreadable => {
                self.blocked = Some(MeshScope::default());
                Ok(Leftover::Unreadable)
            }
        }
    }

    /// Blocks `scope` united with what is blocked now, in one transaction; a failed one changes nothing.
    pub fn block(&mut self, scope: &MeshScope) -> Result<(), FaultCode> {
        let known = self.blocked.clone().unwrap_or_default();
        let wanted = union(&known, scope);
        self.backend
            .replace(&rules(&wanted))
            .map_err(|error| self.fail(error))?;
        self.blocked = Some(wanted);
        Ok(())
    }

    /// Removes the block. A failed removal leaves it counted as in place.
    pub fn unblock(&mut self) -> Result<(), FaultCode> {
        self.backend
            .remove_all()
            .map_err(|error| self.fail(error))?;
        self.blocked = None;
        Ok(())
    }

    /// What the filters state now, `None` when there are none.
    pub fn blocked(&self) -> Option<&MeshScope> {
        self.blocked.as_ref()
    }
}

/// The filtering platform of this machine (the service, as LocalSystem or an administrator).
#[derive(Debug, Default)]
pub struct SystemWfp;

/// Removes the filters, the sublayer and the provider of an earlier run: what the installer's removal does
/// (`apps/windows-service/src/cleanup.rs`), since a block outlasts the service by design and nothing else would take it
/// away once the client is gone. Nothing there counts as removed.
pub fn remove_leftover() -> Result<(), String> {
    SystemWfp.remove_all().map_err(|error| {
        format!(
            "the mesh's scope block could not be removed: {}",
            error.message
        )
    })
}

struct Engine(HANDLE);

impl Engine {
    fn open() -> Result<Self, WfpError> {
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
        check(result, "opening the filtering platform").map(|()| Self(handle))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the handle came from FwpmEngineOpen0 and is closed once.
        unsafe { FwpmEngineClose0(self.0) };
    }
}

fn check(result: u32, what: &str) -> Result<(), WfpError> {
    if result == 0 {
        Ok(())
    } else {
        Err(WfpError {
            code: result,
            message: format!("{what} failed ({result:#x})"),
        })
    }
}

/// `result` is fine or is the `missing` code (nothing there to act on).
fn check_or_missing(result: u32, missing: i32, what: &str) -> Result<(), WfpError> {
    if result == missing as u32 {
        Ok(())
    } else {
        check(result, what)
    }
}

fn name(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn in_transaction(
    engine: &Engine,
    body: impl FnOnce(&Engine) -> Result<(), WfpError>,
) -> Result<(), WfpError> {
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

/// Deletes the filters by key: every key up to [`MAX_FILTERS`] is tried and one that is not there is skipped, so that a
/// gap (a filter someone removed by hand) never leaves the ones after it behind.
fn delete_filters(engine: &Engine) -> Result<(), WfpError> {
    for n in 0..MAX_FILTERS {
        let key = filter_key(n);
        // SAFETY: the key is valid for reads.
        let result = unsafe { FwpmFilterDeleteByKey0(engine.0, &key) };
        if result == FWP_E_FILTER_NOT_FOUND as u32 {
            continue;
        }
        check(result, "removing a filter")?;
    }
    Ok(())
}

#[allow(clippy::field_reassign_with_default)]
fn ensure_sublayer(engine: &Engine) -> Result<(), WfpError> {
    let mut provider_name = name("AnixOps Net mesh scope block");
    let mut provider = FWPM_PROVIDER0::default();
    provider.providerKey = PROVIDER_KEY;
    provider.displayData.name = provider_name.as_mut_ptr();
    provider.flags = FWPM_PROVIDER_FLAG_PERSISTENT;
    // SAFETY: the provider and its name outlive the call.
    let result = unsafe { FwpmProviderAdd0(engine.0, &provider, std::ptr::null_mut()) };
    check_or_missing(result, FWP_E_ALREADY_EXISTS, "adding the provider")?;
    let mut sublayer_name = name("AnixOps Net mesh scope block");
    let mut provider_key = PROVIDER_KEY;
    let mut sublayer = FWPM_SUBLAYER0::default();
    sublayer.subLayerKey = SUBLAYER_KEY;
    sublayer.displayData.name = sublayer_name.as_mut_ptr();
    sublayer.flags = FWPM_SUBLAYER_FLAG_PERSISTENT;
    sublayer.providerKey = &mut provider_key;
    sublayer.weight = SUBLAYER_WEIGHT;
    // SAFETY: the sublayer, its name and the provider key outlive the call.
    let result = unsafe { FwpmSubLayerAdd0(engine.0, &sublayer, std::ptr::null_mut()) };
    check_or_missing(result, FWP_E_ALREADY_EXISTS, "adding the sublayer")
}

/// The address-and-mask value of a filter condition, kept alive for the call that adds the filter.
enum Address {
    V4(FWP_V4_ADDR_AND_MASK),
    V6(FWP_V6_ADDR_AND_MASK),
}

fn address_of(net: &IpNet) -> Address {
    match net.network() {
        IpAddr::V4(address) => {
            let prefix = u32::from(net.prefix().min(32));
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            Address::V4(FWP_V4_ADDR_AND_MASK {
                addr: u32::from(address),
                mask,
            })
        }
        IpAddr::V6(address) => Address::V6(FWP_V6_ADDR_AND_MASK {
            addr: address.octets(),
            prefixLength: net.prefix().min(128),
        }),
    }
}

fn layer_key(rule: &Rule) -> GUID {
    match (rule.layer, rule.net.is_ipv4()) {
        (Layer::Connect, true) => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        (Layer::Connect, false) => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        (Layer::Packet, true) => FWPM_LAYER_OUTBOUND_IPPACKET_V4,
        (Layer::Packet, false) => FWPM_LAYER_OUTBOUND_IPPACKET_V6,
        (Layer::Forward, true) => FWPM_LAYER_IPFORWARD_V4,
        (Layer::Forward, false) => FWPM_LAYER_IPFORWARD_V6,
    }
}

#[allow(clippy::field_reassign_with_default)]
fn add_filter(engine: &Engine, n: usize, rule: &Rule) -> Result<(), WfpError> {
    let mut filter_name = name(&format!(
        "AnixOps Net mesh scope block {}/{}",
        rule.net.network(),
        rule.net.prefix()
    ));
    let mut address = address_of(&rule.net);
    let mut condition = FWPM_FILTER_CONDITION0::default();
    // The connect and outbound packet layers name the other end `IP_REMOTE_ADDRESS`; only the forward layer names it
    // `IP_DESTINATION_ADDRESS` (any other field there is refused with FWP_E_CONDITION_NOT_FOUND, 0x80320002).
    condition.fieldKey = match rule.layer {
        Layer::Connect | Layer::Packet => FWPM_CONDITION_IP_REMOTE_ADDRESS,
        Layer::Forward => FWPM_CONDITION_IP_DESTINATION_ADDRESS,
    };
    condition.matchType = FWP_MATCH_EQUAL;
    match &mut address {
        Address::V4(value) => {
            condition.conditionValue.r#type = FWP_V4_ADDR_MASK;
            condition.conditionValue.Anonymous.v4AddrMask = value;
        }
        Address::V6(value) => {
            condition.conditionValue.r#type = FWP_V6_ADDR_MASK;
            condition.conditionValue.Anonymous.v6AddrMask = value;
        }
    }
    let mut provider_key = PROVIDER_KEY;
    let mut filter = FWPM_FILTER0::default();
    filter.filterKey = filter_key(n);
    filter.displayData.name = filter_name.as_mut_ptr();
    filter.flags = FWPM_FILTER_FLAG_PERSISTENT;
    filter.providerKey = &mut provider_key;
    filter.layerKey = layer_key(rule);
    filter.subLayerKey = SUBLAYER_KEY;
    filter.weight.r#type = FWP_UINT8;
    filter.weight.Anonymous.uint8 = WEIGHT;
    filter.numFilterConditions = 1;
    filter.filterCondition = &mut condition;
    filter.action.r#type = FWP_ACTION_BLOCK;
    let mut id = 0_u64;
    // SAFETY: the filter, its name, condition (and the address it points to) and the provider key outlive the call.
    check(
        unsafe { FwpmFilterAdd0(engine.0, &filter, std::ptr::null_mut(), &mut id) },
        &format!(
            "adding the {:?} filter for {}/{}",
            rule.layer,
            rule.net.network(),
            rule.net.prefix()
        ),
    )
}

/// The range a filter blocks, read from its one address condition.
fn net_of(filter: &FWPM_FILTER0) -> Option<IpNet> {
    if filter.numFilterConditions != 1 || filter.filterCondition.is_null() {
        return None;
    }
    // SAFETY: the platform filled one condition at the pointer, which stays valid until the filter is freed.
    let condition = unsafe { &*filter.filterCondition };
    // SAFETY: the union member read is the one the type names, and its pointer is valid with the filter.
    unsafe {
        match condition.conditionValue.r#type {
            FWP_V4_ADDR_MASK => {
                let value = condition.conditionValue.Anonymous.v4AddrMask.as_ref()?;
                IpNet::new(
                    IpAddr::V4(Ipv4Addr::from(value.addr)),
                    value.mask.count_ones() as u8,
                )
            }
            FWP_V6_ADDR_MASK => {
                let value = condition.conditionValue.Anonymous.v6AddrMask.as_ref()?;
                IpNet::new(IpAddr::V6(Ipv6Addr::from(value.addr)), value.prefixLength)
            }
            _ => None,
        }
    }
}

impl FilterBackend for SystemWfp {
    fn replace(&mut self, rules: &[Rule]) -> Result<(), WfpError> {
        if rules.len() > MAX_FILTERS {
            return Err(WfpError {
                code: 0,
                message: format!("{} filters are more than this program makes", rules.len()),
            });
        }
        let engine = Engine::open()?;
        in_transaction(&engine, |engine| {
            ensure_sublayer(engine)?;
            delete_filters(engine)?;
            for (n, rule) in rules.iter().enumerate() {
                add_filter(engine, n, rule)?;
            }
            Ok(())
        })
    }

    fn remove_all(&mut self) -> Result<(), WfpError> {
        let engine = Engine::open()?;
        in_transaction(&engine, |engine| {
            delete_filters(engine)?;
            // SAFETY: the key is valid for reads.
            let result = unsafe { FwpmSubLayerDeleteByKey0(engine.0, &SUBLAYER_KEY) };
            check_or_missing(result, FWP_E_SUBLAYER_NOT_FOUND, "removing the sublayer")?;
            // SAFETY: as above.
            let result = unsafe { FwpmProviderDeleteByKey0(engine.0, &PROVIDER_KEY) };
            check_or_missing(result, FWP_E_PROVIDER_NOT_FOUND, "removing the provider")
        })
    }

    fn read(&mut self) -> Result<Found, WfpError> {
        let engine = Engine::open()?;
        let mut sublayer = std::ptr::null_mut();
        // SAFETY: the key is valid for reads and `sublayer` for writes.
        let result = unsafe { FwpmSubLayerGetByKey0(engine.0, &SUBLAYER_KEY, &mut sublayer) };
        if result == FWP_E_SUBLAYER_NOT_FOUND as u32 {
            return Ok(Found::Nothing);
        }
        check(result, "reading the sublayer")?;
        // SAFETY: the platform allocated the sublayer; it is freed once.
        unsafe { FwpmFreeMemory0(&mut sublayer.cast()) };
        let mut nets: Vec<IpNet> = Vec::new();
        for n in 0..MAX_FILTERS {
            let key = filter_key(n);
            let mut filter: *mut FWPM_FILTER0 = std::ptr::null_mut();
            // SAFETY: the key is valid for reads and `filter` for writes.
            let result = unsafe { FwpmFilterGetByKey0(engine.0, &key, &mut filter) };
            // A key that is not there is skipped, not the end: the filters after a gap are read too.
            if result == FWP_E_FILTER_NOT_FOUND as u32 {
                continue;
            }
            check(result, "reading a filter")?;
            // SAFETY: the call succeeded, so `filter` points to a filter the platform allocated.
            let net = net_of(unsafe { &*filter });
            // SAFETY: freed once, after the last use.
            unsafe { FwpmFreeMemory0(&mut filter.cast()) };
            match net {
                Some(net) => nets.push(net),
                None => return Ok(Found::Unreadable),
            }
        }
        Ok(Found::Ranges(nets))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{SocketAddr, TcpStream};
    use std::time::{Duration, Instant};

    fn net(text: &str) -> IpNet {
        IpNet::parse(text).unwrap()
    }

    fn scope(ranges: &[&str]) -> MeshScope {
        MeshScope {
            ranges: ranges.iter().map(|range| net(range)).collect(),
            suffixes: Vec::new(),
        }
    }

    #[derive(Default)]
    struct Fake {
        replaced: Vec<Vec<Rule>>,
        removed: usize,
        fail: Option<WfpError>,
        found: Option<Result<Found, WfpError>>,
    }

    impl FilterBackend for Fake {
        fn replace(&mut self, rules: &[Rule]) -> Result<(), WfpError> {
            if let Some(error) = &self.fail {
                return Err(error.clone());
            }
            self.replaced.push(rules.to_vec());
            Ok(())
        }

        fn remove_all(&mut self) -> Result<(), WfpError> {
            if let Some(error) = &self.fail {
                return Err(error.clone());
            }
            self.removed += 1;
            Ok(())
        }

        fn read(&mut self) -> Result<Found, WfpError> {
            self.found.clone().unwrap_or(Ok(Found::Nothing))
        }
    }

    fn error(code: u32) -> WfpError {
        WfpError {
            code,
            message: "failed".into(),
        }
    }

    #[test]
    fn each_range_is_blocked_at_connect_packet_and_forward_in_its_own_family() {
        let rules = rules(&scope(&["192.0.2.0/24", "2001:db8::/32"]));
        assert_eq!(rules.len(), 6);
        let layers: Vec<Layer> = rules.iter().map(|rule| rule.layer).collect();
        assert_eq!(
            layers,
            [
                Layer::Connect,
                Layer::Packet,
                Layer::Forward,
                Layer::Connect,
                Layer::Packet,
                Layer::Forward
            ]
        );
        assert!(rules[..3].iter().all(|rule| rule.net.is_ipv4()));
        assert!(rules[3..].iter().all(|rule| !rule.net.is_ipv4()));
    }

    #[test]
    fn ranges_inside_one_another_and_repeats_make_no_extra_filters() {
        let rules = rules(&scope(&["192.0.2.0/24", "192.0.2.128/25", "192.0.2.5/24"]));
        assert_eq!(rules.len(), 3);
        assert!(rules.iter().all(|rule| rule.net == net("192.0.2.0/24")));
    }

    #[test]
    fn the_filters_fit_the_keys_for_a_realistic_scope() {
        let ranges: Vec<String> = (0..60).map(|n| format!("198.51.{n}.0/24")).collect();
        let ranges: Vec<&str> = ranges.iter().map(String::as_str).collect();
        assert!(rules(&scope(&ranges)).len() <= MAX_FILTERS);
    }

    #[test]
    fn masks_cover_the_prefix_and_the_edge_lengths() {
        let mask = |text: &str| match address_of(&net(text)) {
            Address::V4(value) => (value.addr, value.mask),
            Address::V6(_) => panic!("not v4"),
        };
        assert_eq!(mask("192.0.2.0/24"), (0xC000_0200, 0xFFFF_FF00));
        assert_eq!(mask("203.0.113.7/32"), (0xCB00_7107, u32::MAX));
        assert_eq!(mask("0.0.0.0/0"), (0, 0));
        match address_of(&net("2001:db8::/32")) {
            Address::V6(value) => {
                assert_eq!(value.prefixLength, 32);
                assert_eq!(value.addr[..4], [0x20, 0x01, 0x0d, 0xb8]);
            }
            Address::V4(_) => panic!("not v6"),
        }
    }

    #[test]
    fn widening_replaces_the_whole_set_in_one_call_and_never_removes_first() {
        let mut block = WfpScopeBlock::new(Fake::default());
        block.block(&scope(&["192.0.2.0/24"])).unwrap();
        block.block(&scope(&["198.51.100.0/24"])).unwrap();
        let backend = block.backend();
        assert_eq!(backend.removed, 0);
        assert_eq!(backend.replaced.len(), 2);
        // The second call states the union of both scopes, not only the new range.
        let second = &backend.replaced[1];
        assert_eq!(second.len(), 6);
        assert!(second.iter().any(|rule| rule.net == net("192.0.2.0/24")));
        assert!(second.iter().any(|rule| rule.net == net("198.51.100.0/24")));
        assert_eq!(block.blocked().unwrap().ranges.len(), 2);
    }

    #[test]
    fn a_failed_widening_keeps_what_was_blocked() {
        let mut block = WfpScopeBlock::new(Fake::default());
        block.block(&scope(&["192.0.2.0/24"])).unwrap();
        block.backend_mut().fail = Some(error(0x8032_0001));
        assert_eq!(
            block.block(&scope(&["198.51.100.0/24"])),
            Err(FaultCode::BlockFailed)
        );
        assert_eq!(block.blocked().unwrap().ranges, vec![net("192.0.2.0/24")]);
    }

    #[test]
    fn a_refused_access_is_permission_denied_and_the_rest_block_failed() {
        for (code, expected) in [
            (5, FaultCode::PermissionDenied),
            (0x8007_0005, FaultCode::PermissionDenied),
            (0x8032_0002, FaultCode::BlockFailed),
            (0, FaultCode::BlockFailed),
        ] {
            let mut block = WfpScopeBlock::new(Fake {
                fail: Some(error(code)),
                ..Fake::default()
            });
            assert_eq!(block.block(&scope(&["192.0.2.0/24"])), Err(expected));
            assert!(block.blocked().is_none());
        }
    }

    #[test]
    fn unblocking_removes_everything_and_a_failure_keeps_the_block() {
        let mut block = WfpScopeBlock::new(Fake::default());
        block.block(&scope(&["192.0.2.0/24"])).unwrap();
        block.backend_mut().fail = Some(error(5));
        assert_eq!(block.unblock(), Err(FaultCode::PermissionDenied));
        assert!(block.blocked().is_some());
        block.backend_mut().fail = None;
        block.unblock().unwrap();
        assert_eq!(block.backend().removed, 1);
        assert!(block.blocked().is_none());
    }

    #[test]
    fn filters_an_earlier_run_left_are_found_never_removed_and_widened_not_narrowed() {
        let mut block = WfpScopeBlock::new(Fake {
            found: Some(Ok(Found::Ranges(vec![
                net("192.0.2.0/24"),
                net("192.0.2.0/24"),
            ]))),
            ..Fake::default()
        });
        let found = block.found().unwrap();
        assert_eq!(found, Leftover::Block(scope(&["192.0.2.0/24"])));
        assert_eq!(block.backend().removed, 0);
        block.block(&scope(&["198.51.100.0/24"])).unwrap();
        assert_eq!(block.blocked().unwrap().ranges.len(), 2);
    }

    #[test]
    fn nothing_left_is_none_unreadable_filters_are_kept_and_a_failed_read_is_a_fault() {
        let mut block = WfpScopeBlock::new(Fake::default());
        assert_eq!(block.found().unwrap(), Leftover::None);
        let mut block = WfpScopeBlock::new(Fake {
            found: Some(Ok(Found::Unreadable)),
            ..Fake::default()
        });
        assert_eq!(block.found().unwrap(), Leftover::Unreadable);
        assert_eq!(block.blocked(), Some(&MeshScope::default()));
        let mut block = WfpScopeBlock::new(Fake {
            found: Some(Err(error(5))),
            ..Fake::default()
        });
        assert_eq!(block.found(), Err(FaultCode::PermissionDenied));
    }

    #[test]
    fn the_block_has_keys_of_its_own_apart_from_the_gateways() {
        // The gateway's kill switch (`gateway_windows`) removes its provider, sublayer and filters by their keys.
        assert_ne!(PROVIDER_KEY.data1, 0x6b1f_3c52);
        assert_ne!(SUBLAYER_KEY.data1, 0x6b1f_3c52);
        assert_ne!(PROVIDER_KEY.data4, SUBLAYER_KEY.data4);
        assert_ne!(filter_key(0).data4, filter_key(1).data4);
    }

    /// What the machine says of a connection to `address`: the Windows error code, `None` when it connected.
    fn connect_error(address: &str) -> Option<i32> {
        let address: SocketAddr = address.parse().unwrap();
        match TcpStream::connect_timeout(&address, Duration::from_secs(3)) {
            Ok(_) => None,
            Err(error) => Some(error.raw_os_error().unwrap_or(-1)),
        }
    }

    /// Whether the platform's own listing of filters has the block's provider and sublayer.
    fn listed_by_the_system() -> bool {
        let file = std::env::temp_dir().join(format!("anixops-wfp-{}.xml", std::process::id()));
        let output = std::process::Command::new("netsh")
            .args(["wfp", "show", "filters"])
            .arg(format!("file={}", file.display()))
            .output()
            .expect("netsh runs");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let listing = std::fs::read(&file).expect("netsh wrote the listing");
        let _ = std::fs::remove_file(&file);
        let needle = "AnixOps Net mesh scope block";
        // The listing is UTF-8 or UTF-16 depending on the system.
        let utf8 = needle.as_bytes().to_vec();
        let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let has = |word: &[u8]| listing.windows(word.len()).any(|part| part == word);
        has(&utf8) || has(&utf16)
    }

    /// The real filtering platform (1.4 T11 audit L3): a block on a documentation range fails a connection to it at
    /// once with the access error, in both families, the system lists the filters, a second reader finds them as an
    /// earlier run's, and lifting the block lets the connection go out again (it then times out or is refused, never
    /// with the access error). The ranges are documentation ranges: nothing else on the machine uses them.
    #[test]
    #[ignore = "installs real filters on this machine; run with --ignored as administrator"]
    fn the_block_rejects_connections_in_both_families_and_lifting_it_restores_them_on_windows() {
        const V4: &str = "198.51.100.77:9";
        const V6: &str = "[2001:db8:ffff::77]:9";
        const ACCESS: i32 = 10013; // WSAEACCES
                                   // Removes the filters even when an assertion below fails part-way.
        struct Cleanup;
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = SystemWfp.remove_all();
            }
        }
        SystemWfp
            .remove_all()
            .expect("an earlier run's filters are removed");
        let _cleanup = Cleanup;
        assert_ne!(connect_error(V4), Some(ACCESS), "no block yet, IPv4");
        let before_v6 = connect_error(V6);
        assert_ne!(
            before_v6,
            Some(10051), // WSAENETUNREACH
            "runner has no IPv6 route to the target range; the workflow must add one"
        );
        assert_ne!(before_v6, Some(ACCESS), "no block yet, IPv6");
        assert!(!listed_by_the_system());

        let mut block = WfpScopeBlock::new(SystemWfp);
        let put = block.block(&scope(&["198.51.100.0/24", "2001:db8:ffff::/48"]));
        assert_eq!(
            put,
            Ok(()),
            "the block is put in place: {:?}",
            block.last_error()
        );
        let started = Instant::now();
        assert_eq!(connect_error(V4), Some(ACCESS), "blocked, IPv4");
        assert_eq!(connect_error(V6), Some(ACCESS), "blocked, IPv6");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the block fails a connection at once, it does not let it time out"
        );
        assert!(listed_by_the_system());
        // What a restarted service reads: the same ranges, nothing removed.
        let mut next = WfpScopeBlock::new(SystemWfp);
        let Leftover::Block(found) = next.found().unwrap() else {
            panic!("the filters are found as an earlier run's block");
        };
        assert_eq!(found.ranges.len(), 2);
        assert!(found.ranges.contains(&net("198.51.100.0/24")));
        assert!(found.ranges.contains(&net("2001:db8:ffff::/48")));
        assert_eq!(
            connect_error(V4),
            Some(ACCESS),
            "still blocked after the read"
        );

        block.unblock().expect("the block is lifted");
        assert_ne!(connect_error(V4), Some(ACCESS), "lifted, IPv4");
        assert_ne!(connect_error(V6), Some(ACCESS), "lifted, IPv6");
        assert!(!listed_by_the_system());
        let mut after = WfpScopeBlock::new(SystemWfp);
        assert_eq!(after.found().unwrap(), Leftover::None);
    }
}
