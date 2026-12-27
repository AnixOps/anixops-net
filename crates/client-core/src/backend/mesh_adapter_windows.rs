//! Windows: the host side of the mesh next to the local proxy (1.4 coexistence C3b, the counterpart of
//! `mesh_adapter_linux`): [`WindowsAdapterHost`] is the [`AdapterHost`] that `AdapterController` drives. It uses what
//! the mesh alone already has (the Wintun adapter of `tun_windows::mesh_only_settings`, the routes of `WindowsTun`, the
//! name resolution rules of `mesh_dns`, the Windows Firewall rules of `mesh_firewall`) and adds the block on the mesh's
//! scope (`mesh_block_windows`, WFP filters of their own), which outlasts the adapter: `close` removes the adapter, its
//! routes, its name resolution rules and its firewall rules, never the block.
//!
//! The adapter belongs to the host: routes are put on it through the host, so [`WindowsAdapterHost::adapter_mut`] lends
//! it to whoever runs the engine on it. Each call is idempotent and answers a [`FaultCode`] without system text; the text
//! goes to [`WindowsAdapterHost::last_detail`] for the log.

use std::net::IpAddr;

use engine_embedded::mesh_coexist::{AdapterHost, FaultCode, MeshScope};
use outbound_mesh::IpNet;
use platform_windows::tun::CaptureRoute;

use super::mesh_block::{net_text, Leftover};
use super::mesh_block_windows::{FilterBackend, SystemWfp, WfpScopeBlock};
use super::mesh_dns::{Applied, Plan};
use super::mesh_only::OverlapNote;

/// A failed step of the system: whether access was refused, and the system's words for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFault {
    pub denied: bool,
    pub message: String,
}

/// What the host does to the machine besides the block: kept apart so that the order and the fault codes are tested
/// without an adapter.
pub trait AdapterSystem {
    /// The adapter; dropping it removes it with its routes.
    type Adapter;
    fn create(&mut self) -> Result<Self::Adapter, SystemFault>;
    fn index(&self, adapter: &Self::Adapter) -> u32;
    /// Makes `routes` the routes of the adapter (what stays is not interrupted).
    fn put_routes(
        &mut self,
        adapter: &mut Self::Adapter,
        routes: &[CaptureRoute],
    ) -> Result<(), SystemFault>;
    /// Those of `routes` (CIDR text) that another adapter of the machine has or overlaps.
    fn overlapping(&mut self, routes: &[String]) -> Vec<String>;
    fn apply_dns(&mut self, plan: Option<&Plan>, interface: u32) -> Result<Applied, String>;
    fn apply_firewall(&mut self) -> Result<(), String>;
    fn remove_firewall(&mut self);
    /// What the page says of the routes the last [`Self::overlapping`] left out (the other adapter and its range).
    fn overlap_notes(&self) -> Vec<OverlapNote> {
        Vec::new()
    }
    /// Makes `addresses` the addresses beyond its own that the adapter carries (the mesh's own virtual addresses).
    fn put_addresses(
        &mut self,
        _adapter: &mut Self::Adapter,
        _addresses: &[(IpAddr, u8)],
    ) -> Result<(), SystemFault> {
        Ok(())
    }
    /// The addresses beyond its own that the adapter carries now.
    fn addresses(&self, _adapter: &Self::Adapter) -> Vec<(IpAddr, u8)> {
        Vec::new()
    }
}

/// The route as the adapter takes it.
fn capture_route(net: &IpNet) -> CaptureRoute {
    match net.network() {
        IpAddr::V4(address) => CaptureRoute::V4(address, net.prefix()),
        IpAddr::V6(address) => CaptureRoute::V6(address, net.prefix()),
    }
}

/// The machine itself: the service, as LocalSystem.
#[derive(Debug, Default)]
pub struct SystemAdapter {
    /// The networks' listen ports the firewall lets in (`mesh_only::joined_listen_ports`).
    pub listen_ports: Vec<(String, Vec<u16>)>,
    /// Where what happens is logged (`app.log`).
    pub log: Option<std::path::PathBuf>,
    /// What the page says of the routes the last look at the machine's other adapters left out.
    pub notes: Vec<OverlapNote>,
    /// The routes the other adapters were last checked for, and the notes already logged (each logged once per change).
    asked: Vec<String>,
    logged: Vec<OverlapNote>,
}

/// What one run of the inbound firewall rules needs, copied out of the host so that the slow calls of the kernel (they
/// can take tens of seconds on a loaded machine) run without the host's lock: the page's status reads the host too.
#[derive(Debug, Clone)]
pub struct FirewallRequest {
    listen_ports: Vec<(String, Vec<u16>)>,
    log: Option<std::path::PathBuf>,
}

impl FirewallRequest {
    /// Brings the rules in line with the networks' listen ports; an error when some could not be set.
    pub fn apply(&self) -> Result<(), String> {
        let path = self.log.clone();
        let log = move |message: &str| {
            if let Some(path) = &path {
                let _ = app_log::append(path, app_log::Level::Info, message);
            }
        };
        super::mesh_firewall::update(&self.listen_ports, super::mesh_dns::ADAPTER_NAME, &log);
        if super::mesh_firewall::issues().is_empty() {
            Ok(())
        } else {
            Err("the inbound firewall rules could not be set".into())
        }
    }
}

impl SystemAdapter {
    /// The request for the rules of the networks configured now.
    pub fn firewall_request(&self) -> FirewallRequest {
        FirewallRequest {
            listen_ports: self.listen_ports.clone(),
            log: self.log.clone(),
        }
    }
}

/// The Wintun adapter and the claim that tells the mesh engine it is ours (its routes are never read back as another
/// program's); both go with it.
pub struct OwnedAdapter {
    tun: platform_windows::tun::WindowsTun,
    _own: engine_embedded::mesh_host::OwnInterface,
}

impl OwnedAdapter {
    pub fn tun_mut(&mut self) -> &mut platform_windows::tun::WindowsTun {
        &mut self.tun
    }
}

impl SystemAdapter {
    fn say(&self, level: app_log::Level, message: &str) {
        if let Some(path) = &self.log {
            let _ = app_log::append(path, level, message);
        }
    }
}

impl AdapterSystem for SystemAdapter {
    type Adapter = OwnedAdapter;

    fn create(&mut self) -> Result<OwnedAdapter, SystemFault> {
        use super::tun::{adapter_failure_code, mesh_only_settings};
        let fault = |message: String| SystemFault {
            denied: false,
            message,
        };
        let dll = platform_windows::tun::default_wintun_dll_path()
            .map_err(|error| fault(format!("wintun.dll could not be located: {error}")))?;
        if !dll.is_file() {
            return Err(fault(
                "TUN mode needs wintun.dll next to the client; install the client again".into(),
            ));
        }
        let tun = platform_windows::tun::WindowsTun::open(&mesh_only_settings(), &dll).map_err(
            |error| SystemFault {
                denied: adapter_failure_code(&error) == "permission_denied",
                message: format!("the TUN adapter could not be created: {error}"),
            },
        )?;
        let own = engine_embedded::mesh_host::claim_own_interface(tun.interface_index());
        Ok(OwnedAdapter { tun, _own: own })
    }

    fn index(&self, adapter: &OwnedAdapter) -> u32 {
        adapter.tun.interface_index()
    }

    fn put_routes(
        &mut self,
        adapter: &mut OwnedAdapter,
        routes: &[CaptureRoute],
    ) -> Result<(), SystemFault> {
        adapter.tun.set_routes(routes).map_err(|error| SystemFault {
            denied: error.kind() == std::io::ErrorKind::PermissionDenied
                || error.raw_os_error() == Some(5),
            message: format!("the TUN routes could not be applied: {error}"),
        })
    }

    fn overlapping(&mut self, routes: &[String]) -> Vec<String> {
        // A read that fails leaves the routes alone and the last answer standing.
        let found = engine_embedded::mesh_host::route_conflicts(routes);
        if self.asked != routes {
            // Once per change of the routes asked about: whether the other adapters could be read, so that a range
            // left on (or off) the adapter can be traced in app.log.
            let line = match &found {
                Some(found) => format!(
                    "other adapters checked for [{}]: {} overlap(s)",
                    routes.join(", "),
                    found.len()
                ),
                None => format!(
                    "other adapters could not be read for [{}]; the routes are applied unchecked",
                    routes.join(", ")
                ),
            };
            self.say(app_log::Level::Info, &line);
            self.asked = routes.to_vec();
        }
        if let Some(found) = found {
            self.notes = found
                .into_iter()
                .map(|conflict| OverlapNote {
                    route: conflict.route,
                    kind: conflict.kind.to_string(),
                    interface: conflict.interface,
                    prefix: conflict.prefix,
                })
                .collect();
        }
        if self.notes != self.logged {
            if !self.notes.is_empty() {
                let list: Vec<String> = self
                    .notes
                    .iter()
                    .map(|note| {
                        format!(
                            "{} (overlaps {} of {})",
                            note.route, note.prefix, note.interface
                        )
                    })
                    .collect();
                self.say(
                    app_log::Level::Warn,
                    &format!(
                        "routes kept off the adapter (another adapter of this machine has the range): {}",
                        list.join(", ")
                    ),
                );
            }
            self.logged = self.notes.clone();
        }
        self.notes.iter().map(|note| note.route.clone()).collect()
    }

    fn overlap_notes(&self) -> Vec<OverlapNote> {
        self.notes.clone()
    }

    fn put_addresses(
        &mut self,
        adapter: &mut OwnedAdapter,
        addresses: &[(IpAddr, u8)],
    ) -> Result<(), SystemFault> {
        adapter
            .tun
            .set_extra_addresses(addresses)
            .map_err(|error| SystemFault {
                denied: error.kind() == std::io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(5),
                message: format!("the mesh addresses could not be put on the adapter: {error}"),
            })
    }

    fn addresses(&self, adapter: &OwnedAdapter) -> Vec<(IpAddr, u8)> {
        adapter.tun.extra_addresses().to_vec()
    }

    fn apply_dns(&mut self, plan: Option<&Plan>, interface: u32) -> Result<Applied, String> {
        let applied = super::mesh_dns::apply(plan, Some(interface));
        if plan.is_none() && applied.is_err() {
            // Rules that could not be removed are leftovers: they go before the next engine starts.
            super::mesh_dns::leftovers_possible();
        }
        applied
    }

    fn apply_firewall(&mut self) -> Result<(), String> {
        self.firewall_request().apply()
    }

    fn remove_firewall(&mut self) {
        let path = self.log.clone();
        super::mesh_firewall::clear(&move |message: &str| {
            if let Some(path) = &path {
                let _ = app_log::append(path, app_log::Level::Info, message);
            }
        });
        self.say(app_log::Level::Info, "the mesh adapter's rules are removed");
    }
}

/// A refused access is `permission_denied`, anything else `otherwise`.
fn fault_of(otherwise: FaultCode, fault: &SystemFault) -> FaultCode {
    let text = fault.message.as_str();
    if fault.denied || text.contains("Access is denied") || text.contains("UnauthorizedAccess") {
        FaultCode::PermissionDenied
    } else {
        otherwise
    }
}

pub struct WindowsAdapterHost<S: AdapterSystem, B: FilterBackend> {
    system: S,
    block: WfpScopeBlock<B>,
    adapter: Option<S::Adapter>,
    /// The adapter's interface index while it is open.
    index: Option<u32>,
    generation: u64,
    /// The routes on the adapter.
    routes: Vec<CaptureRoute>,
    /// The routes left off because another adapter of the machine has the range (reported by the caller, not a fault).
    left_out: Vec<String>,
    /// Whether name resolution rules may be in place.
    dns_set: bool,
    /// The device's own region's suffix, a search domain for bare host names (not part of the controller's plan).
    search: Option<String>,
    detail: Option<String>,
}

impl WindowsAdapterHost<SystemAdapter, SystemWfp> {
    /// The host for this machine (the service).
    pub fn system(system: SystemAdapter) -> Self {
        Self::new(system, SystemWfp)
    }
}

impl<S: AdapterSystem, B: FilterBackend> WindowsAdapterHost<S, B> {
    pub fn new(system: S, backend: B) -> Self {
        Self {
            system,
            block: WfpScopeBlock::new(backend),
            adapter: None,
            index: None,
            generation: 0,
            routes: Vec::new(),
            left_out: Vec::new(),
            dns_set: false,
            search: None,
            detail: None,
        }
    }

    /// Looks for a block an earlier run left (the service's start, before the controller is made); it is never removed
    /// here.
    pub fn find_leftover(&mut self) -> Result<Leftover, FaultCode> {
        self.block.found()
    }

    /// The scope to hand to `AdapterController::with_existing_block`, `None` when there is no block. Filters whose
    /// ranges cannot be read are adopted with `saved`, the ranges of the networks saved now (they stay until the
    /// controller replaces or lifts them): lifting them after an empty first plan would leave nothing protected.
    /// `saved` is empty only when no mesh network is configured; the caller then removes the filters.
    pub fn existing_scope(&mut self, saved: &MeshScope) -> Result<Option<MeshScope>, FaultCode> {
        Ok(match self.find_leftover()? {
            Leftover::None => None,
            Leftover::Block(scope) => Some(scope),
            Leftover::Unreadable => Some(saved.clone()),
        })
    }

    /// The device's own region's suffix, a search domain for bare host names; takes effect with the next `set_dns`.
    pub fn set_search(&mut self, search: Option<String>) {
        self.search = search;
    }

    /// Makes `addresses` the addresses beyond its own that the adapter carries (Windows answers a ping to them itself
    /// and sources the mesh's traffic from them).
    pub fn set_extra_addresses(&mut self, addresses: &[(IpAddr, u8)]) -> Result<(), FaultCode> {
        let Some(adapter) = self.adapter.as_mut() else {
            return Err(FaultCode::AdapterUnavailable);
        };
        match self.system.put_addresses(adapter, addresses) {
            Ok(()) => Ok(()),
            Err(fault) => Err(self.fail(FaultCode::AdapterUnavailable, fault)),
        }
    }

    /// The addresses beyond its own that the adapter carries now.
    pub fn extra_addresses(&self) -> Vec<(IpAddr, u8)> {
        self.adapter
            .as_ref()
            .map(|adapter| self.system.addresses(adapter))
            .unwrap_or_default()
    }

    /// What the page says of the routes left off the adapter.
    pub fn overlap_notes(&self) -> Vec<OverlapNote> {
        self.system.overlap_notes()
    }

    /// Whether the adapter is open, so that rules for it can be made (checked before a run without the lock).
    pub fn firewall_ready(&self) -> Result<(), FaultCode> {
        self.interface().map(|_| ())
    }

    /// Takes the outcome of a run of the firewall rules: its fault code, with the system's words kept for the log.
    pub fn firewall_outcome(&mut self, outcome: Result<(), String>) -> Result<(), FaultCode> {
        outcome.map_err(|message| {
            self.fail(
                FaultCode::FirewallFailed,
                SystemFault {
                    denied: false,
                    message,
                },
            )
        })
    }

    pub fn system_mut(&mut self) -> &mut S {
        &mut self.system
    }

    /// The adapter while the host has one, for the engine that runs on it.
    pub fn adapter_mut(&mut self) -> Option<&mut S::Adapter> {
        self.adapter.as_mut()
    }

    pub fn interface_index(&self) -> Option<u32> {
        self.index
    }

    /// The routes left off the adapter because the machine has the range already.
    pub fn left_out_routes(&self) -> &[String] {
        &self.left_out
    }

    /// The system's words for the last fault, for the log only.
    pub fn last_detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    pub fn block(&self) -> &WfpScopeBlock<B> {
        &self.block
    }

    pub fn system_ref(&self) -> &S {
        &self.system
    }

    fn fail(&mut self, otherwise: FaultCode, fault: SystemFault) -> FaultCode {
        let code = fault_of(otherwise, &fault);
        self.detail = Some(fault.message);
        code
    }

    fn interface(&self) -> Result<u32, FaultCode> {
        self.index.ok_or(FaultCode::AdapterUnavailable)
    }

    /// Takes the name resolution rules away (they outlive the adapter), then the adapter and its routes.
    fn drop_adapter(&mut self) {
        if self.dns_set {
            if let Some(index) = self.index {
                if let Err(text) = self.system.apply_dns(None, index) {
                    self.detail = Some(text);
                }
            }
            self.dns_set = false;
        }
        self.adapter = None;
        self.index = None;
        self.routes.clear();
        self.left_out.clear();
    }
}

impl<S: AdapterSystem, B: FilterBackend> AdapterHost for WindowsAdapterHost<S, B> {
    fn open(&mut self, generation: u64) -> Result<(), FaultCode> {
        if self.adapter.is_some() && self.generation == generation {
            return Ok(());
        }
        // An adapter of an older generation goes first: one adapter per generation.
        self.drop_adapter();
        match self.system.create() {
            Ok(adapter) => {
                self.index = Some(self.system.index(&adapter));
                self.adapter = Some(adapter);
                self.generation = generation;
                Ok(())
            }
            Err(fault) => Err(self.fail(FaultCode::AdapterUnavailable, fault)),
        }
    }

    fn apply_firewall(&mut self) -> Result<(), FaultCode> {
        self.interface()?;
        let outcome = self.system.apply_firewall();
        self.firewall_outcome(outcome)
    }

    fn set_routes(&mut self, routes: &[IpNet]) -> Result<(), FaultCode> {
        self.interface()?;
        let mut wanted: Vec<(String, &IpNet)> =
            routes.iter().map(|net| (net_text(net), net)).collect();
        wanted.sort_by(|left, right| left.0.cmp(&right.0));
        wanted.dedup_by(|left, right| left.0 == right.0);
        let desired: Vec<String> = wanted.iter().map(|(text, _)| text.clone()).collect();
        // The machine's other adapters' ranges are not taken from them; a route left off is not a fault. The engine's
        // own DNS host routes are not asked about: a LAN's range around `fd00::53` must not keep them off.
        let asked: Vec<String> = desired
            .iter()
            .filter(|text| !super::mesh_dns::is_tunnel_dns_host_route(text))
            .cloned()
            .collect();
        let overlapping = self.system.overlapping(&asked);
        self.left_out = overlapping.clone();
        let carried: Vec<CaptureRoute> = wanted
            .iter()
            .filter(|(text, _)| !overlapping.contains(text))
            .map(|(_, net)| capture_route(net))
            .collect();
        let Some(adapter) = self.adapter.as_mut() else {
            return Err(FaultCode::AdapterUnavailable);
        };
        match self.system.put_routes(adapter, &carried) {
            Ok(()) => {
                self.routes = carried;
                Ok(())
            }
            Err(fault) => Err(self.fail(FaultCode::RouteFailed, fault)),
        }
    }

    fn set_dns(&mut self, servers: &[IpAddr], suffixes: &[String]) -> Result<(), FaultCode> {
        let index = self.interface()?;
        let plan = (!suffixes.is_empty()).then(|| Plan {
            namespaces: suffixes
                .iter()
                .map(|suffix| format!(".{}", suffix.trim_matches('.')))
                .collect(),
            servers: servers.iter().map(IpAddr::to_string).collect(),
            search: self.search.clone(),
        });
        // A failed write may have left rules: they are taken away with the adapter.
        self.dns_set = true;
        match self.system.apply_dns(plan.as_ref(), index) {
            Ok(applied) if applied.policy_override => {
                // The rules are in place but a group policy makes Windows ignore them.
                self.detail =
                    Some("a group policy sets the name resolution rules and overrides ours".into());
                Err(FaultCode::PolicyOverride)
            }
            Ok(_) => {
                self.dns_set = plan.is_some();
                Ok(())
            }
            Err(message) => Err(self.fail(
                FaultCode::DnsFailed,
                SystemFault {
                    denied: false,
                    message,
                },
            )),
        }
    }

    fn close(&mut self, generation: u64) {
        if self.generation != generation {
            // A late call for an adapter of an older generation: nothing of it is left, and the current one stays.
            return;
        }
        // Name resolution rules, then the adapter with its routes, then the firewall rules. The scope block is not
        // touched.
        self.drop_adapter();
        self.system.remove_firewall();
    }

    fn block_scope(&mut self, scope: &MeshScope) -> Result<(), FaultCode> {
        self.block.block(scope)
    }

    fn unblock_scope(&mut self) -> Result<(), FaultCode> {
        self.block.unblock()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use engine_embedded::mesh_coexist::{AdapterController, AdapterPlan, AdapterState, Mode};

    use super::super::mesh_block_windows::{Found, Rule, WfpError};
    use super::*;

    type Log = Rc<RefCell<Vec<String>>>;

    struct FakeSystem {
        log: Log,
        create_fault: Option<SystemFault>,
        route_fault: Option<SystemFault>,
        dns_error: Option<String>,
        policy_override: bool,
        firewall_error: Option<String>,
        overlapping: Vec<String>,
        asked: Vec<Vec<String>>,
        routes: Vec<Vec<CaptureRoute>>,
        plans: Vec<Option<Plan>>,
        address_fault: Option<SystemFault>,
        addresses: Vec<(IpAddr, u8)>,
    }

    impl FakeSystem {
        fn new(log: &Log) -> Self {
            Self {
                log: log.clone(),
                create_fault: None,
                route_fault: None,
                dns_error: None,
                policy_override: false,
                firewall_error: None,
                overlapping: Vec::new(),
                asked: Vec::new(),
                routes: Vec::new(),
                plans: Vec::new(),
                address_fault: None,
                addresses: Vec::new(),
            }
        }
    }

    /// The fake adapter says when it is dropped.
    struct FakeAdapter(Log);

    impl Drop for FakeAdapter {
        fn drop(&mut self) {
            self.0.borrow_mut().push("adapter.drop".into());
        }
    }

    impl AdapterSystem for FakeSystem {
        type Adapter = FakeAdapter;

        fn create(&mut self) -> Result<FakeAdapter, SystemFault> {
            self.log.borrow_mut().push("adapter.create".into());
            match &self.create_fault {
                Some(fault) => Err(fault.clone()),
                None => Ok(FakeAdapter(self.log.clone())),
            }
        }

        fn index(&self, _: &FakeAdapter) -> u32 {
            41
        }

        fn put_routes(
            &mut self,
            _: &mut FakeAdapter,
            routes: &[CaptureRoute],
        ) -> Result<(), SystemFault> {
            self.log.borrow_mut().push("routes".into());
            self.routes.push(routes.to_vec());
            self.route_fault.clone().map_or(Ok(()), Err)
        }

        fn overlapping(&mut self, routes: &[String]) -> Vec<String> {
            self.asked.push(routes.to_vec());
            routes
                .iter()
                .filter(|route| self.overlapping.contains(route))
                .cloned()
                .collect()
        }

        fn apply_dns(&mut self, plan: Option<&Plan>, interface: u32) -> Result<Applied, String> {
            assert_eq!(interface, 41);
            self.log.borrow_mut().push(if plan.is_some() {
                "dns_set".into()
            } else {
                "dns_clear".into()
            });
            self.plans.push(plan.cloned());
            match &self.dns_error {
                Some(error) => Err(error.clone()),
                None => Ok(Applied {
                    policy_override: self.policy_override,
                }),
            }
        }

        fn apply_firewall(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("firewall.apply".into());
            self.firewall_error.clone().map_or(Ok(()), Err)
        }

        fn remove_firewall(&mut self) {
            self.log.borrow_mut().push("firewall.remove".into());
        }

        fn put_addresses(
            &mut self,
            _: &mut FakeAdapter,
            addresses: &[(IpAddr, u8)],
        ) -> Result<(), SystemFault> {
            self.log.borrow_mut().push("addresses".into());
            if let Some(fault) = &self.address_fault {
                return Err(fault.clone());
            }
            self.addresses = addresses.to_vec();
            Ok(())
        }

        fn addresses(&self, _: &FakeAdapter) -> Vec<(IpAddr, u8)> {
            self.addresses.clone()
        }
    }

    struct FakeWfp {
        log: Log,
        found: Found,
        fail: Option<WfpError>,
        replaced: Vec<Vec<Rule>>,
        removed: usize,
    }

    impl FakeWfp {
        fn new(log: &Log) -> Self {
            Self {
                log: log.clone(),
                found: Found::Nothing,
                fail: None,
                replaced: Vec::new(),
                removed: 0,
            }
        }
    }

    impl FilterBackend for FakeWfp {
        fn replace(&mut self, rules: &[Rule]) -> Result<(), WfpError> {
            if let Some(error) = &self.fail {
                return Err(error.clone());
            }
            self.log.borrow_mut().push("block.apply".into());
            self.replaced.push(rules.to_vec());
            Ok(())
        }

        fn remove_all(&mut self) -> Result<(), WfpError> {
            self.log.borrow_mut().push("block.delete".into());
            self.removed += 1;
            Ok(())
        }

        fn read(&mut self) -> Result<Found, WfpError> {
            Ok(self.found.clone())
        }
    }

    fn scope() -> MeshScope {
        MeshScope {
            ranges: vec![
                IpNet::parse("192.0.2.0/24").unwrap(),
                IpNet::parse("2001:db8::/32").unwrap(),
            ],
            suffixes: vec!["mesh.example".to_string()],
        }
    }

    fn plan() -> AdapterPlan {
        AdapterPlan {
            routes: vec![
                IpNet::parse("2001:db8::/32").unwrap(),
                IpNet::parse("192.0.2.0/24").unwrap(),
            ],
            dns_servers: vec!["192.0.2.53".parse().unwrap()],
            dns_suffixes: vec!["mesh.example".to_string()],
        }
    }

    type Host = WindowsAdapterHost<FakeSystem, FakeWfp>;

    fn host(log: &Log) -> Host {
        WindowsAdapterHost::new(FakeSystem::new(log), FakeWfp::new(log))
    }

    fn calls(log: &Log) -> Vec<String> {
        log.borrow().clone()
    }

    fn fault(denied: bool, message: &str) -> SystemFault {
        SystemFault {
            denied,
            message: message.into(),
        }
    }

    #[test]
    fn a_healthy_adapter_is_opened_firewalled_routed_and_named_in_that_order_with_no_block() {
        let log = Log::default();
        let mut controller = AdapterController::new(host(&log));
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, None);
        assert_eq!(controller.state(), AdapterState::Ready);
        assert_eq!(
            calls(&log),
            ["adapter.create", "firewall.apply", "routes", "dns_set"]
        );
        let host = controller.host();
        assert_eq!(host.interface_index(), Some(41));
        assert_eq!(
            host.system_ref().routes[0],
            [
                CaptureRoute::V4("192.0.2.0".parse().unwrap(), 24),
                CaptureRoute::V6("2001:db8::".parse().unwrap(), 32)
            ]
        );
        let dns = host.system_ref().plans[0].as_ref().unwrap();
        assert_eq!(dns.namespaces, [".mesh.example"]);
        assert_eq!(dns.servers, ["192.0.2.53"]);
    }

    #[test]
    fn a_failed_route_blocks_the_scope_before_the_adapter_goes_and_the_block_stays() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.route_fault = Some(fault(false, "the route is refused"));
        let mut controller = AdapterController::new(host);
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, Some(FaultCode::RouteFailed));
        assert_eq!(outcome.effective, Mode::LocalProxy);
        assert!(controller.blocked());
        let log = calls(&log);
        let block = log.iter().position(|call| call == "block.apply").unwrap();
        let dropped = log.iter().position(|call| call == "adapter.drop").unwrap();
        let firewall = log
            .iter()
            .position(|call| call == "firewall.remove")
            .unwrap();
        assert!(block < dropped && block < firewall, "{log:?}");
        // Closing the adapter never removes the block.
        assert!(!log.contains(&"block.delete".to_string()), "{log:?}");
        assert!(controller.host().interface_index().is_none());
        assert_eq!(controller.host().block().backend().replaced[0].len(), 6);
    }

    /// A step name, how to make it fail, and the fault code it must report.
    type FaultCase = (&'static str, fn(&mut Host), FaultCode);

    #[test]
    fn every_step_maps_to_its_fixed_fault_code() {
        let cases: [FaultCase; 6] = [
            (
                "create",
                |host| host.system.create_fault = Some(fault(true, "access")),
                FaultCode::PermissionDenied,
            ),
            (
                "create",
                |host| host.system.create_fault = Some(fault(false, "no wintun")),
                FaultCode::AdapterUnavailable,
            ),
            (
                "firewall",
                |host| host.system.firewall_error = Some("rules not added".into()),
                FaultCode::FirewallFailed,
            ),
            (
                "routes",
                |host| host.system.route_fault = Some(fault(true, "denied")),
                FaultCode::PermissionDenied,
            ),
            (
                "dns",
                |host| host.system.dns_error = Some("powershell failed".into()),
                FaultCode::DnsFailed,
            ),
            (
                "dns",
                |host| host.system.policy_override = true,
                FaultCode::PolicyOverride,
            ),
        ];
        for (name, arrange, expected) in cases {
            let log = Log::default();
            let mut host = host(&log);
            arrange(&mut host);
            let mut controller = AdapterController::new(host);
            let outcome = controller
                .switch(Mode::LocalProxyMesh, &plan(), &scope())
                .unwrap();
            assert_eq!(outcome.fault, Some(expected), "{name}");
            assert_eq!(controller.state(), AdapterState::Failed(expected), "{name}");
        }
    }

    #[test]
    fn a_block_that_cannot_be_set_is_block_failed_and_the_adapter_stays() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.route_fault = Some(fault(false, "boom"));
        host.block.backend_mut().fail = Some(WfpError {
            code: 5,
            message: "denied".into(),
        });
        let mut controller = AdapterController::new(host);
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, Some(FaultCode::RouteFailed));
        assert_eq!(
            controller.state(),
            AdapterState::Failed(FaultCode::BlockFailed)
        );
        assert_eq!(controller.cause(), Some(FaultCode::RouteFailed));
        assert!(!controller.blocked());
        assert!(!calls(&log).contains(&"adapter.drop".to_string()));
        assert!(controller.host().interface_index().is_some());
    }

    #[test]
    fn a_block_left_by_a_crash_is_adopted_and_lifted_only_after_the_adapter_is_ready() {
        let log = Log::default();
        let mut host = host(&log);
        host.block.backend_mut().found = Found::Ranges(vec![IpNet::parse("192.0.2.0/24").unwrap()]);
        let existing = host.existing_scope(&MeshScope::default()).unwrap().unwrap();
        assert_eq!(existing.ranges, vec![IpNet::parse("192.0.2.0/24").unwrap()]);
        // Found, not removed.
        assert!(!calls(&log).contains(&"block.delete".to_string()));
        let mut controller = AdapterController::with_existing_block(host, existing);
        assert!(controller.blocked());
        controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(controller.state(), AdapterState::Ready);
        assert!(!controller.blocked());
        assert_eq!(
            calls(&log),
            [
                "adapter.create",
                "firewall.apply",
                "routes",
                "dns_set",
                "block.delete"
            ]
        );
    }

    #[test]
    fn no_leftover_means_no_existing_block_and_unreadable_filters_the_saved_scope() {
        let log = Log::default();
        let mut host = host(&log);
        assert_eq!(host.existing_scope(&scope()).unwrap(), None);
        host.block.backend_mut().found = Found::Unreadable;
        assert_eq!(host.existing_scope(&scope()).unwrap(), Some(scope()));
        assert_eq!(
            host.existing_scope(&MeshScope::default()).unwrap(),
            Some(MeshScope::default())
        );
    }

    #[test]
    fn leaving_the_mesh_removes_the_adapter_then_the_block() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.dns_error = Some("down".into());
        let mut controller = AdapterController::new(host);
        controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert!(controller.blocked());
        controller.shutdown().unwrap();
        assert!(!controller.blocked());
        assert_eq!(controller.host().block().backend().removed, 1);
        assert!(controller.host().block().blocked().is_none());
    }

    #[test]
    fn a_range_another_adapter_has_is_left_out_not_failed() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.overlapping = vec!["192.0.2.0/24".into()];
        host.open(1).unwrap();
        host.set_routes(&plan().routes).unwrap();
        assert_eq!(host.left_out_routes(), ["192.0.2.0/24"]);
        assert_eq!(
            host.system_ref().routes[0],
            [CaptureRoute::V6("2001:db8::".parse().unwrap(), 32)]
        );
    }

    #[test]
    fn the_tunnel_dns_host_routes_stay_on_the_adapter_next_to_an_fd00_lan() {
        // A LAN of fd00::/64 holds fd00::53 inside its range, so the machine's overlap check would name it.
        let log = Log::default();
        let mut host = host(&log);
        host.system.overlapping = vec![
            "2001:db8::/32".into(),
            "198.18.0.2/32".into(),
            "fd00::53/128".into(),
        ];
        host.open(1).unwrap();
        let routes: Vec<IpNet> = [
            "2001:db8::/32",
            "192.0.2.0/24",
            "198.18.0.2/32",
            "fd00::53/128",
        ]
        .iter()
        .map(|text| IpNet::parse(text).unwrap())
        .collect();
        host.set_routes(&routes).unwrap();
        // They are not asked about, so only the range another adapter has is left out...
        assert_eq!(
            host.system_ref().asked,
            [vec![
                "192.0.2.0/24".to_string(),
                "2001:db8::/32".to_string()
            ]]
        );
        assert_eq!(host.left_out_routes(), ["2001:db8::/32"]);
        // ...and both DNS host routes are on the adapter.
        let put = &host.system_ref().routes[0];
        assert!(put.contains(&CaptureRoute::V4("198.18.0.2".parse().unwrap(), 32)));
        assert!(put.contains(&CaptureRoute::V6("fd00::53".parse().unwrap(), 128)));
        assert_eq!(put.len(), 3);
    }

    #[test]
    fn the_name_resolution_rules_go_before_the_adapter_and_only_when_set() {
        let log = Log::default();
        let mut first = host(&log);
        first.open(1).unwrap();
        first.close(1);
        assert_eq!(
            calls(&log),
            ["adapter.create", "adapter.drop", "firewall.remove"]
        );
        let log = Log::default();
        let mut second = host(&log);
        second.open(1).unwrap();
        second
            .set_dns(&["192.0.2.53".parse().unwrap()], &["mesh.example".into()])
            .unwrap();
        second.close(1);
        let log = calls(&log);
        let clear = log.iter().position(|call| call == "dns_clear").unwrap();
        let dropped = log.iter().position(|call| call == "adapter.drop").unwrap();
        assert!(clear < dropped, "{log:?}");
    }

    #[test]
    fn calls_without_an_adapter_are_adapter_unavailable_and_open_is_idempotent_per_generation() {
        let log = Log::default();
        let mut host = host(&log);
        assert_eq!(host.apply_firewall(), Err(FaultCode::AdapterUnavailable));
        assert_eq!(
            host.set_routes(&plan().routes),
            Err(FaultCode::AdapterUnavailable)
        );
        assert_eq!(
            host.set_dns(&[], &["mesh.example".into()]),
            Err(FaultCode::AdapterUnavailable)
        );
        host.open(1).unwrap();
        host.open(1).unwrap();
        assert_eq!(
            calls(&log)
                .iter()
                .filter(|c| *c == "adapter.create")
                .count(),
            1
        );
    }

    #[test]
    fn a_late_close_of_an_older_generation_leaves_the_current_adapter() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(2).unwrap();
        host.close(1);
        assert!(host.interface_index().is_some());
        assert!(!calls(&log).contains(&"firewall.remove".to_string()));
    }

    #[test]
    fn the_search_domain_reaches_the_name_resolution_plan() {
        let log = Log::default();
        let mut host = host(&log);
        host.set_search(Some("region.mesh.example".to_string()));
        host.open(1).unwrap();
        host.set_dns(
            &["192.0.2.53".parse().unwrap()],
            &["mesh.example".to_string()],
        )
        .unwrap();
        let plan = host.system_ref().plans[0].clone().unwrap();
        assert_eq!(plan.search.as_deref(), Some("region.mesh.example"));
        assert_eq!(plan.namespaces, [".mesh.example"]);
        // Without one the plan carries none.
        host.set_search(None);
        host.set_dns(
            &["192.0.2.53".parse().unwrap()],
            &["mesh.example".to_string()],
        )
        .unwrap();
        assert_eq!(host.system_ref().plans[1].clone().unwrap().search, None);
    }

    #[test]
    fn the_mesh_own_addresses_go_on_the_open_adapter_and_a_refusal_keeps_its_detail() {
        let log = Log::default();
        let mut host = host(&log);
        let wanted: Vec<(IpAddr, u8)> = vec![("192.0.2.7".parse().unwrap(), 24)];
        // No adapter, no addresses.
        assert_eq!(
            host.set_extra_addresses(&wanted),
            Err(FaultCode::AdapterUnavailable)
        );
        assert_eq!(host.extra_addresses(), Vec::new());
        host.open(1).unwrap();
        host.set_extra_addresses(&wanted).unwrap();
        assert_eq!(host.extra_addresses(), wanted);
        host.system_mut().address_fault = Some(fault(false, "the address is in use"));
        assert_eq!(
            host.set_extra_addresses(&[]),
            Err(FaultCode::AdapterUnavailable)
        );
        assert_eq!(host.last_detail(), Some("the address is in use"));
        // What stood stays when the change is refused.
        assert_eq!(host.extra_addresses(), wanted);
        host.system_mut().address_fault = Some(fault(true, "denied"));
        assert_eq!(
            host.set_extra_addresses(&[]),
            Err(FaultCode::PermissionDenied)
        );
    }

    #[test]
    fn readable_filters_are_adopted_as_they_are_whatever_is_saved() {
        let log = Log::default();
        let mut host = host(&log);
        host.block.backend_mut().found = Found::Ranges(vec![IpNet::parse("192.0.2.0/24").unwrap()]);
        // Readable filters win over what is saved.
        let adopted = host
            .existing_scope(&MeshScope {
                ranges: vec![IpNet::parse("198.51.100.0/24").unwrap()],
                suffixes: Vec::new(),
            })
            .unwrap()
            .unwrap();
        assert_eq!(adopted.ranges, vec![IpNet::parse("192.0.2.0/24").unwrap()]);
    }
}
