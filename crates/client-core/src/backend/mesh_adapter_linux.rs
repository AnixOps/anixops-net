//! Linux: the host side of the mesh next to the local proxy (1.4 coexistence C3b,
//! `docs/architecture/mesh-module.md#三种模式的切换`): [`LinuxAdapterHost`] is the [`AdapterHost`] that
//! `engine_embedded::mesh_coexist::AdapterController` drives. It uses what the mesh alone already has
//! (`mesh_device`: the `anxmesh*` TUN device, the routes made with `ip`, the link's routing-only domains in
//! systemd-resolved and the inbound guard in nftables) and adds the block on the mesh's scope, which lives in a table
//! of its own (`mesh_block`) and so outlasts the device: `close` removes the device, its routes, names and guard, never
//! the block.
//!
//! The device's descriptor belongs to whoever runs the engine on it; [`LinuxAdapterHost::take_device`] hands it over,
//! and `close` then only removes the guard. Each call is idempotent and answers a [`FaultCode`] without system text;
//! the text goes to [`LinuxAdapterHost::last_detail`] for the log.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use engine_embedded::mesh_coexist::{AdapterHost, FaultCode, MeshScope};
use outbound_mesh::IpNet;

use super::mesh_block::{net_text, Leftover, NftBackend, ScopeBlock, SystemNft};
use super::mesh_device::{
    self, AddressJob, AddressOutcome, Device, DeviceError, RouteJob, RouteOutcome,
};
use super::mesh_dns::{Applied, Plan};

/// What the host does to the machine besides the block: kept apart so that the order and the fault codes are tested
/// without a device.
pub trait DeviceSystem {
    fn create(&mut self) -> Result<Device, DeviceError>;
    /// Closes the descriptor of a device the host still owns (that removes the device).
    fn release(&mut self, device: Device);
    fn install_guard(&mut self) -> Result<(), String>;
    fn remove_guard(&mut self) -> Result<(), String>;
    fn run_routes(&mut self, job: &RouteJob) -> RouteOutcome;
    fn run_addresses(&mut self, job: &AddressJob) -> AddressOutcome;
    fn apply_dns(&mut self, name: &str, index: u32, plan: Option<&Plan>)
        -> Result<Applied, String>;
    /// Whether the machine has a resolver that takes per-link DNS at all.
    fn dns_available(&mut self) -> bool;
}

/// The machine itself.
#[derive(Debug, Default)]
pub struct SystemDevices;

impl DeviceSystem for SystemDevices {
    fn create(&mut self) -> Result<Device, DeviceError> {
        mesh_device::create()
    }

    fn release(&mut self, device: Device) {
        // SAFETY: the host owns the descriptor until `take_device` hands it over; it is closed once.
        unsafe {
            libc::close(device.fd);
        }
    }

    fn install_guard(&mut self) -> Result<(), String> {
        mesh_device::install_guard()
    }

    fn remove_guard(&mut self) -> Result<(), String> {
        mesh_device::remove_guard()
    }

    fn run_routes(&mut self, job: &RouteJob) -> RouteOutcome {
        job.run()
    }

    fn run_addresses(&mut self, job: &AddressJob) -> AddressOutcome {
        job.run()
    }

    fn apply_dns(
        &mut self,
        name: &str,
        index: u32,
        plan: Option<&Plan>,
    ) -> Result<Applied, String> {
        mesh_device::apply_dns(name, index, plan)
    }

    fn dns_available(&mut self) -> bool {
        mesh_device::dns_available()
    }
}

/// The device the host made: what the later calls address.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    name: String,
    index: u32,
    ipv6: bool,
}

/// How long a route left out for overlapping (or for the device having no IPv6) is left alone before the next
/// `set_routes` tries it again: the route of the machine that stood in the way may be gone.
const RETRY_LEFT_OUT: Duration = Duration::from_secs(30);

/// A refused access is `permission_denied`, anything else is `otherwise`.
fn fault_of(otherwise: FaultCode, text: &str) -> FaultCode {
    if text.contains("Operation not permitted") || text.contains("Permission denied") {
        FaultCode::PermissionDenied
    } else {
        otherwise
    }
}

pub struct LinuxAdapterHost<S: DeviceSystem, N: NftBackend> {
    system: S,
    block: ScopeBlock<N>,
    /// The device while the host owns its descriptor.
    owned: Option<Device>,
    link: Option<Link>,
    generation: u64,
    /// The routes on the device, as `ip` knows them.
    routes: Vec<String>,
    /// The routes left off because the machine has the range already, or the device has no IPv6 (reported by the
    /// caller, not a fault).
    left_out: Vec<String>,
    /// Those of `left_out` that the machine's own routes overlap (the page's `route_overlap`).
    overlapping: Vec<String>,
    /// When `set_routes` last put the left-out routes up for another try.
    tried: Option<Instant>,
    /// The device's own region's suffix, a search domain for bare host names (not part of the controller's plan).
    search: Option<String>,
    /// Names are set on the device's link (so that removing them has something to remove).
    dns_set: bool,
    /// Names were asked for but the machine has no resolver for them: not a fault, shown to the user as a notice.
    split_dns_unavailable: bool,
    /// Routes on the device that the machine gained a route of its own for after ours (a VPN that came up later).
    shadowed: Vec<String>,
    /// The mesh's own addresses on the device (host addresses, [`mesh_device::host_address`]), beyond its tunnel ones.
    addresses: Vec<String>,
    /// The set of addresses that failed and how many calls have passed over it since: it is tried again when it changes
    /// or after [`ADDRESS_RETRY_CALLS`] calls (a failure that goes away, such as a busy `ip`, is not kept for good).
    address_failed: Option<(Vec<String>, u32)>,
    detail: Option<String>,
}

/// How many calls (one per status poll) a failed set of addresses is passed over before it is tried again.
const ADDRESS_RETRY_CALLS: u32 = 10;

impl LinuxAdapterHost<SystemDevices, SystemNft> {
    /// The host for this machine (the daemon, as root).
    pub fn system() -> Self {
        Self::new(SystemDevices, SystemNft)
    }
}

impl<S: DeviceSystem, N: NftBackend> LinuxAdapterHost<S, N> {
    pub fn new(system: S, nft: N) -> Self {
        Self {
            system,
            block: ScopeBlock::new(nft),
            owned: None,
            link: None,
            generation: 0,
            routes: Vec::new(),
            left_out: Vec::new(),
            overlapping: Vec::new(),
            tried: None,
            search: None,
            dns_set: false,
            split_dns_unavailable: false,
            shadowed: Vec::new(),
            addresses: Vec::new(),
            address_failed: None,
            detail: None,
        }
    }

    /// The search domain the next `set_dns` puts on the link next to the mesh's suffixes.
    pub fn set_search(&mut self, search: Option<String>) {
        self.search = search;
    }

    /// The left-out routes the machine's own routes overlap.
    pub fn overlapping_routes(&self) -> &[String] {
        &self.overlapping
    }

    /// The routes on the device that a route the machine gained later equals or lies inside (ours stays, with the higher
    /// metric, so the machine's wins for what it covers): reported as an overlap. A wider route of the machine's does not
    /// shadow ours and is not listed.
    pub fn shadowed_routes(&self) -> &[String] {
        &self.shadowed
    }

    /// Names were asked for, but the machine has no per-link DNS to set them on.
    pub fn split_dns_unavailable(&self) -> bool {
        self.split_dns_unavailable
    }

    /// Looks at the routes on the device against the machine's own routes again, with nothing changed on the device. A
    /// look that fails keeps what was reported.
    pub fn check_shadowed(&mut self) {
        let Ok(link) = self.link().cloned() else {
            return;
        };
        if self.routes.is_empty() {
            self.shadowed.clear();
            return;
        }
        let job = RouteJob {
            name: link.name,
            index: link.index,
            ipv6: link.ipv6,
            add: Vec::new(),
            remove: Vec::new(),
            check: self.routes.clone(),
        };
        let outcome = self.system.run_routes(&job);
        if outcome.checked {
            self.shadowed = outcome.shadowed;
        }
    }

    /// Looks for a block an earlier run left (the daemon's start, before the controller is made). The block is never
    /// removed here: the caller starts the controller with `with_existing_block` when one is there
    /// ([`Self::existing_scope`]).
    pub fn find_leftover(&mut self) -> Result<Leftover, FaultCode> {
        self.block.found()
    }

    /// The scope to hand to `AdapterController::with_existing_block`: what the leftover table states, `None` when there
    /// is none. A table whose ranges cannot be read is adopted with `saved`, the ranges of the networks saved now (it
    /// stays until the controller replaces or lifts it): lifting it after an empty first plan would leave nothing
    /// protected. `saved` is empty only when no mesh network is configured; the caller then removes the table.
    pub fn existing_scope(&mut self, saved: &MeshScope) -> Result<Option<MeshScope>, FaultCode> {
        Ok(match self.find_leftover()? {
            Leftover::None => None,
            Leftover::Block(scope) => Some(scope),
            Leftover::Unreadable => Some(saved.clone()),
        })
    }

    /// The device, for the engine that runs on it; the host stops owning its descriptor.
    pub fn take_device(&mut self) -> Option<Device> {
        self.owned.take()
    }

    pub fn device_name(&self) -> Option<&str> {
        self.link.as_ref().map(|link| link.name.as_str())
    }

    /// The routes left off the device because the machine has the range already.
    pub fn left_out_routes(&self) -> &[String] {
        &self.left_out
    }

    /// The system's words for the last fault, for the log only.
    pub fn last_detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// The mesh's own addresses the device carries now (beyond its tunnel ones), sorted.
    pub fn extra_addresses(&self) -> &[String] {
        &self.addresses
    }

    /// Makes `wanted` (host addresses, as [`mesh_device::host_address`] writes them) the addresses beyond its own that the
    /// device carries: what is not there is added, what is no longer wanted is taken away, nothing is done while the
    /// device carries the set. An address that does not pass [`mesh_device::host_address`] is refused, so only what the
    /// shared rule lets through ever reaches `ip`. A set that failed is not tried again until it changes or
    /// [`ADDRESS_RETRY_CALLS`] calls have passed, so a failure is answered once per round. Answers how many addresses
    /// were added and removed; while there is no device nothing is done (the adapter's own faults say why it is not
    /// open).
    pub fn set_addresses(&mut self, wanted: &[String]) -> Result<(usize, usize), FaultCode> {
        let Some(link) = self.link.clone() else {
            return Ok((0, 0));
        };
        let mut wanted: Vec<String> = wanted.to_vec();
        wanted.sort();
        wanted.dedup();
        if wanted == self.addresses {
            return Ok((0, 0));
        }
        if let Some((failed, waited)) = self.address_failed.as_mut() {
            if *failed == wanted {
                *waited += 1;
                if *waited < ADDRESS_RETRY_CALLS {
                    return Ok((0, 0));
                }
            }
        }
        let (add, remove) = mesh_device::route_changes(&self.addresses, &wanted);
        let job = AddressJob {
            name: link.name,
            index: link.index,
            ipv6: link.ipv6,
            add,
            remove,
        };
        let outcome = self.system.run_addresses(&job);
        // What is on the device now: what was there less what was really taken off, and what was added. An address
        // whose removal failed stays here, so that the next round takes it off again. An IPv6 address on a device
        // without IPv6 is left out, as its routes are, and is not a fault.
        self.addresses
            .retain(|address| !outcome.removed.contains(address));
        self.addresses.extend(outcome.added.iter().cloned());
        self.addresses.sort();
        self.addresses.dedup();
        match outcome.errors.first() {
            None => {
                self.address_failed = None;
                Ok((outcome.added.len(), outcome.removed.len()))
            }
            Some(text) => {
                self.address_failed = Some((wanted, 0));
                Err(self.fail(FaultCode::AdapterUnavailable, text.clone()))
            }
        }
    }

    pub fn block(&self) -> &ScopeBlock<N> {
        &self.block
    }

    pub fn system_ref(&self) -> &S {
        &self.system
    }

    fn fail(&mut self, otherwise: FaultCode, text: String) -> FaultCode {
        let code = fault_of(otherwise, &text);
        self.detail = Some(text);
        code
    }

    fn link(&self) -> Result<&Link, FaultCode> {
        self.link.as_ref().ok_or(FaultCode::AdapterUnavailable)
    }

    fn drop_link(&mut self) {
        if let Some(device) = self.owned.take() {
            self.system.release(device);
        }
        self.link = None;
        self.routes.clear();
        self.left_out.clear();
        self.overlapping.clear();
        self.tried = None;
        self.dns_set = false;
        self.split_dns_unavailable = false;
        self.shadowed.clear();
        // A new device carries none of them.
        self.addresses.clear();
        self.address_failed = None;
    }
}

impl<S: DeviceSystem, N: NftBackend> AdapterHost for LinuxAdapterHost<S, N> {
    fn open(&mut self, generation: u64) -> Result<(), FaultCode> {
        if self.link.is_some() && self.generation == generation {
            return Ok(());
        }
        // A device of an older generation goes first: one device per generation.
        self.drop_link();
        match self.system.create() {
            Ok(device) => {
                self.link = Some(Link {
                    name: device.name.clone(),
                    index: device.index,
                    ipv6: device.ipv6,
                });
                self.owned = Some(device);
                self.generation = generation;
                Ok(())
            }
            Err(error) => {
                let code = match error.code {
                    "permission_denied" => FaultCode::PermissionDenied,
                    _ => FaultCode::AdapterUnavailable,
                };
                self.detail = Some(error.message);
                Err(code)
            }
        }
    }

    fn apply_firewall(&mut self) -> Result<(), FaultCode> {
        self.link()?;
        self.system
            .install_guard()
            .map_err(|text| self.fail(FaultCode::FirewallFailed, text))
    }

    fn set_routes(&mut self, routes: &[IpNet]) -> Result<(), FaultCode> {
        let link = self.link()?.clone();
        let mut desired: Vec<String> = routes.iter().map(net_text).collect();
        desired.sort();
        desired.dedup();
        // A route left off for overlapping the machine's own is neither removed nor tried again at every call, only
        // once the wait is over.
        let now = Instant::now();
        self.left_out.retain(|route| desired.contains(route));
        self.overlapping.retain(|route| desired.contains(route));
        self.shadowed.retain(|route| desired.contains(route));
        if self
            .tried
            .is_none_or(|at| now.duration_since(at) >= RETRY_LEFT_OUT)
        {
            self.left_out.clear();
            self.overlapping.clear();
            self.tried = Some(now);
        }
        let (mut add, remove) = mesh_device::route_changes(&self.routes, &desired);
        add.retain(|route| !self.left_out.contains(route));
        let job = RouteJob {
            name: link.name,
            index: link.index,
            ipv6: link.ipv6,
            add,
            remove,
            check: Vec::new(),
        };
        let outcome = self.system.run_routes(&job);
        // What is on the device now: what was there and still is wanted, and what was added.
        self.routes.retain(|route| desired.contains(route));
        self.routes.extend(outcome.added.iter().cloned());
        for route in outcome.overlapping.iter().chain(&outcome.no_ipv6) {
            if !self.left_out.contains(route) {
                self.left_out.push(route.clone());
            }
        }
        for route in &outcome.overlapping {
            if !self.overlapping.contains(route) {
                self.overlapping.push(route.clone());
            }
        }
        match outcome.errors.first() {
            None => Ok(()),
            Some(text) => Err(self.fail(FaultCode::RouteFailed, text.clone())),
        }
    }

    fn set_dns(&mut self, servers: &[IpAddr], suffixes: &[String]) -> Result<(), FaultCode> {
        let link = self.link()?.clone();
        let plan = (!suffixes.is_empty()).then(|| Plan {
            namespaces: suffixes
                .iter()
                .map(|suffix| format!(".{}", suffix.trim_matches('.')))
                .collect(),
            servers: servers.iter().map(IpAddr::to_string).collect(),
            search: self.search.clone(),
        });
        // No names on the link and none to set: nothing to remove, and no `resolvectl` is needed for that.
        if plan.is_none() && !self.dns_set {
            self.split_dns_unavailable = false;
            return Ok(());
        }
        // A machine without a per-link resolver cannot split the mesh's names off its DNS. That is how it is, not a
        // fault: nothing is installed, the controller carries on (and lifts its block), and the page says so.
        if plan.is_some() && !self.system.dns_available() {
            self.split_dns_unavailable = true;
            return Ok(());
        }
        self.split_dns_unavailable = false;
        match self.system.apply_dns(&link.name, link.index, plan.as_ref()) {
            // Linux has no group policy that overrides the link's rules.
            Ok(_) => {
                self.dns_set = plan.is_some();
                Ok(())
            }
            Err(text) => Err(self.fail(FaultCode::DnsFailed, text)),
        }
    }

    fn close(&mut self, generation: u64) {
        if self.generation != generation {
            // A late call for a device of an older generation: nothing of it is left, and the current one stays.
            return;
        }
        // The device's routes and link settings go with the descriptor; the guard is a table of its own. The scope
        // block is not touched.
        self.drop_link();
        if let Err(text) = self.system.remove_guard() {
            self.detail = Some(text);
        }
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

    use super::*;

    type Log = Rc<RefCell<Vec<String>>>;

    struct FakeSystem {
        log: Log,
        create_error: Option<&'static str>,
        route_error: Option<String>,
        /// Fails `run_routes` only when the job adds this route.
        route_error_for: Option<String>,
        overlapping: Vec<String>,
        dns_error: Option<String>,
        /// The machine has no per-link resolver.
        no_resolver: bool,
        /// Routes of the machine's that shadow ours, as a job's `check` finds them.
        shadowed: Vec<String>,
        /// The machine's routes cannot be read, so a job's `check` looks at nothing.
        check_fails: bool,
        guard_error: Option<String>,
        jobs: Vec<RouteJob>,
        address_jobs: Vec<AddressJob>,
        /// Makes `run_addresses` fail with this text.
        address_error: Option<String>,
        /// Makes `run_addresses` report the removals as failed (they are not done) with this text.
        remove_error: Option<String>,
        plans: Vec<Option<Plan>>,
        created: u32,
    }

    impl FakeSystem {
        fn new(log: &Log) -> Self {
            Self {
                log: log.clone(),
                create_error: None,
                route_error: None,
                route_error_for: None,
                overlapping: Vec::new(),
                dns_error: None,
                no_resolver: false,
                shadowed: Vec::new(),
                check_fails: false,
                guard_error: None,
                jobs: Vec::new(),
                address_jobs: Vec::new(),
                address_error: None,
                remove_error: None,
                plans: Vec::new(),
                created: 0,
            }
        }
    }

    impl DeviceSystem for FakeSystem {
        fn create(&mut self) -> Result<Device, DeviceError> {
            self.log.borrow_mut().push("device.create".into());
            if let Some(code) = self.create_error {
                return Err(DeviceError {
                    code,
                    message: "no tun".into(),
                });
            }
            self.created += 1;
            Ok(Device {
                fd: -1,
                name: format!("anxmesh{}", self.created),
                index: 40 + self.created,
                ipv6: true,
            })
        }

        fn release(&mut self, _: Device) {
            self.log.borrow_mut().push("device.release".into());
        }

        fn install_guard(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("guard.install".into());
            self.guard_error.clone().map_or(Ok(()), Err)
        }

        fn remove_guard(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("guard.remove".into());
            Ok(())
        }

        fn run_routes(&mut self, job: &RouteJob) -> RouteOutcome {
            self.log.borrow_mut().push("routes".into());
            self.jobs.push(job.clone());
            let mut outcome = RouteOutcome::default();
            let fails = self.route_error.is_some()
                || self
                    .route_error_for
                    .as_ref()
                    .is_some_and(|route| job.add.contains(route));
            if fails {
                outcome.errors.push(
                    self.route_error
                        .clone()
                        .unwrap_or_else(|| "ip: RTNETLINK answers: File exists".into()),
                );
            }
            outcome.checked = !job.check.is_empty() && !self.check_fails;
            outcome.shadowed = job
                .check
                .iter()
                .filter(|route| outcome.checked && self.shadowed.contains(route))
                .cloned()
                .collect();
            for route in &job.add {
                if self.overlapping.contains(route) {
                    outcome.overlapping.push(route.clone());
                } else if !fails {
                    outcome.added.push(route.clone());
                }
            }
            outcome
        }

        fn run_addresses(&mut self, job: &AddressJob) -> AddressOutcome {
            self.log.borrow_mut().push("addresses".into());
            self.address_jobs.push(job.clone());
            let mut outcome = AddressOutcome::default();
            if let Some(error) = &self.address_error {
                outcome.errors.push(error.clone());
                return outcome;
            }
            outcome.added = job.add.clone();
            match &self.remove_error {
                Some(error) if !job.remove.is_empty() => outcome.errors.push(error.clone()),
                _ => outcome.removed = job.remove.clone(),
            }
            outcome
        }

        fn apply_dns(&mut self, _: &str, _: u32, plan: Option<&Plan>) -> Result<Applied, String> {
            self.log.borrow_mut().push("dns".into());
            self.plans.push(plan.cloned());
            match &self.dns_error {
                Some(error) => Err(error.clone()),
                None => Ok(Applied {
                    policy_override: false,
                }),
            }
        }

        fn dns_available(&mut self) -> bool {
            !self.no_resolver
        }
    }

    struct FakeNft {
        log: Log,
        listing: Option<String>,
        fail: bool,
        applied: Vec<String>,
        deleted: usize,
    }

    impl FakeNft {
        fn new(log: &Log) -> Self {
            Self {
                log: log.clone(),
                listing: None,
                fail: false,
                applied: Vec::new(),
                deleted: 0,
            }
        }
    }

    impl NftBackend for FakeNft {
        fn apply(&mut self, rules: &str) -> Result<(), String> {
            if self.fail {
                return Err("Error: Operation not permitted".into());
            }
            self.log.borrow_mut().push("block.apply".into());
            self.applied.push(rules.to_string());
            Ok(())
        }

        fn delete_table(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("block.delete".into());
            self.deleted += 1;
            Ok(())
        }

        fn list_table(&mut self) -> Result<Option<String>, String> {
            Ok(self.listing.clone())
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

    type Host = LinuxAdapterHost<FakeSystem, FakeNft>;

    fn host(log: &Log) -> Host {
        LinuxAdapterHost::new(FakeSystem::new(log), FakeNft::new(log))
    }

    fn calls(log: &Log) -> Vec<String> {
        log.borrow().clone()
    }

    #[test]
    fn a_healthy_adapter_is_opened_guarded_routed_and_named_in_that_order_with_no_block() {
        let log = Log::default();
        let mut controller = AdapterController::new(host(&log));
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, None);
        assert_eq!(controller.state(), AdapterState::Ready);
        assert_eq!(
            calls(&log),
            ["device.create", "guard.install", "routes", "dns"]
        );
        let host = controller.host();
        assert_eq!(host.device_name(), Some("anxmesh1"));
        let job = &host.system_ref().jobs[0];
        assert_eq!(job.add, ["192.0.2.0/24", "2001:db8::/32"]);
        assert_eq!(job.name, "anxmesh1");
        let plan = host.system_ref().plans[0].as_ref().unwrap();
        assert_eq!(plan.namespaces, [".mesh.example"]);
        assert_eq!(plan.servers, ["192.0.2.53"]);
    }

    #[test]
    fn a_failed_route_blocks_the_scope_before_the_device_goes_and_the_block_stays() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.route_error = Some("ip: RTNETLINK answers: Operation not supported".into());
        let mut controller = AdapterController::new(host);
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, Some(FaultCode::RouteFailed));
        assert_eq!(outcome.effective, Mode::LocalProxy);
        assert_eq!(
            controller.state(),
            AdapterState::Failed(FaultCode::RouteFailed)
        );
        assert!(controller.blocked());
        let log = calls(&log);
        let block = log.iter().position(|call| call == "block.apply").unwrap();
        let release = log
            .iter()
            .position(|call| call == "device.release")
            .unwrap();
        let guard = log.iter().position(|call| call == "guard.remove").unwrap();
        assert!(block < release && block < guard, "{log:?}");
        // Closing the adapter never removes the block.
        assert!(!log.contains(&"block.delete".to_string()), "{log:?}");
        let rules = &controller.host().block().backend().applied[0];
        assert!(rules.contains("192.0.2.0/24") && rules.contains("2001:db8::/32"));
        assert!(rules.contains("reject with tcp reset"));
        assert!(controller.host().device_name().is_none());
    }

    /// A step name, how to make it fail, and the fault code it must report.
    type FaultCase = (&'static str, fn(&mut Host), FaultCode);

    #[test]
    fn every_step_maps_to_its_fixed_fault_code() {
        let cases: [FaultCase; 5] = [
            (
                "create",
                |host| host.system.create_error = Some("permission_denied"),
                FaultCode::PermissionDenied,
            ),
            (
                "create",
                |host| host.system.create_error = Some("other"),
                FaultCode::AdapterUnavailable,
            ),
            (
                "guard",
                |host| host.system.guard_error = Some("the inbound guard failed".into()),
                FaultCode::FirewallFailed,
            ),
            (
                "dns",
                |host| host.system.dns_error = Some("resolvectl: not running".into()),
                FaultCode::DnsFailed,
            ),
            (
                "guard",
                |host| host.system.guard_error = Some("Error: Operation not permitted".into()),
                FaultCode::PermissionDenied,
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
    fn a_block_that_cannot_be_set_is_block_failed_and_the_device_stays_as_the_guard() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.route_error = Some("boom".into());
        host.block.backend_mut().fail = true;
        let mut controller = AdapterController::new(host);
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, Some(FaultCode::RouteFailed));
        assert_eq!(
            controller.state(),
            AdapterState::Failed(FaultCode::BlockFailed)
        );
        // The cause is the fault that led here; the block's own refusal is the state.
        assert_eq!(controller.cause(), Some(FaultCode::RouteFailed));
        assert!(!controller.blocked());
        assert!(!calls(&log).contains(&"device.release".to_string()));
        assert!(controller.host().device_name().is_some());
    }

    #[test]
    fn a_block_left_by_a_crash_is_adopted_and_lifted_only_after_the_adapter_is_ready() {
        let log = Log::default();
        let mut host = host(&log);
        host.block.backend_mut().listing = Some(
            r#"{"nftables":[{"set":{"table":"anixops_net_mesh_block","name":"mesh_v4",
                "elem":[{"prefix":{"addr":"192.0.2.0","len":24}}]}}]}"#
                .to_string(),
        );
        let none = MeshScope::default();
        let existing = host.existing_scope(&none).unwrap().unwrap();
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
        let log = calls(&log);
        assert_eq!(
            log,
            [
                "device.create",
                "guard.install",
                "routes",
                "dns",
                "block.delete"
            ]
        );
    }

    #[test]
    fn no_leftover_means_no_existing_block() {
        let log = Log::default();
        let mut host = host(&log);
        assert_eq!(host.existing_scope(&scope()).unwrap(), None);
    }

    #[test]
    fn a_leftover_block_that_cannot_be_read_is_adopted_with_the_ranges_of_the_saved_networks() {
        let log = Log::default();
        let mut host = host(&log);
        host.block.backend_mut().listing = Some("not nft output".to_string());
        // The saved networks' ranges stand in for what the table stated: the block outlasts an empty first plan.
        assert_eq!(host.existing_scope(&scope()).unwrap(), Some(scope()));
        // With no network configured the scope is empty: the caller lifts the block at once.
        let none = MeshScope::default();
        assert_eq!(host.existing_scope(&none).unwrap(), Some(none));
        // Found, not removed.
        assert!(!calls(&log).contains(&"block.delete".to_string()));
    }

    #[test]
    fn leaving_the_mesh_removes_the_adapter_then_the_block_and_the_failed_block_with_it() {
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
        assert_eq!(controller.host().block().backend().deleted, 1);
        assert!(controller.host().block().blocked().is_none());
    }

    #[test]
    fn tun_took_over_lifts_a_block_kept_across_the_switch_to_tun() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.route_error = Some("boom".into());
        let mut controller = AdapterController::new(host);
        controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        controller
            .switch(Mode::Tun, &AdapterPlan::default(), &scope())
            .unwrap();
        assert!(
            controller.blocked(),
            "the block stays until the TUN has its own routes"
        );
        controller.tun_took_over().unwrap();
        assert!(!controller.blocked());
        assert_eq!(controller.host().block().backend().deleted, 1);
    }

    #[test]
    fn routes_are_changed_by_difference_and_a_range_the_machine_has_is_left_out_not_failed() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.overlapping = vec!["2001:db8::/32".into()];
        host.open(1).unwrap();
        let both = plan().routes;
        host.set_routes(&both).unwrap();
        assert_eq!(host.left_out_routes(), ["2001:db8::/32"]);
        // The same plan again: nothing to add (the left-out one is not tried again), nothing to remove.
        host.set_routes(&both).unwrap();
        let again = host.system.jobs.last().unwrap();
        assert!(again.add.is_empty() && again.remove.is_empty());
        // A narrower plan removes the route that was added; the left-out one is forgotten, not deleted.
        host.set_routes(&[IpNet::parse("192.0.2.0/25").unwrap()])
            .unwrap();
        let narrower = host.system.jobs.last().unwrap();
        assert_eq!(narrower.add, ["192.0.2.0/25"]);
        assert_eq!(narrower.remove, ["192.0.2.0/24"]);
        assert!(host.left_out_routes().is_empty());
        assert!(host.overlapping_routes().is_empty());
    }

    #[test]
    fn a_failed_add_is_a_route_fault_and_the_routes_that_went_in_are_remembered() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(1).unwrap();
        host.system.route_error_for = Some("2001:db8::/32".into());
        assert_eq!(host.set_routes(&plan().routes), Err(FaultCode::RouteFailed));
        assert_eq!(
            host.last_detail(),
            Some("ip: RTNETLINK answers: File exists")
        );
        host.system.route_error_for = None;
        host.set_routes(&plan().routes).unwrap();
        assert!(host.system.jobs[1]
            .add
            .contains(&"2001:db8::/32".to_string()));
    }

    #[test]
    fn no_suffix_removes_the_split_dns_and_one_sets_it_for_the_mesh_names_only() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(1).unwrap();
        // Nothing is set yet, so removing it needs no system call (a machine without systemd-resolved still starts).
        host.set_dns(&[], &[]).unwrap();
        assert!(host.system.plans.is_empty());
        host.set_dns(
            &["2001:db8::53".parse().unwrap()],
            &["Mesh.Example.".to_string()],
        )
        .unwrap();
        let plan = host.system.plans[0].as_ref().unwrap();
        assert_eq!(plan.namespaces, [".Mesh.Example"]);
        assert_eq!(plan.servers, ["2001:db8::53"]);
        assert_eq!(plan.search, None);
        // What is set is removed by an empty suffix list.
        host.set_dns(&[], &[]).unwrap();
        assert_eq!(host.system.plans[1], None);
    }

    #[test]
    fn a_machine_without_a_per_link_resolver_sets_nothing_and_reports_a_notice_not_a_fault() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.no_resolver = true;
        // Even a resolver that would fail does not matter: none is there to ask.
        host.system.dns_error = Some("resolvectl: not running".into());
        let mut controller = AdapterController::new(host);
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, None);
        assert_eq!(controller.state(), AdapterState::Ready);
        assert!(!controller.blocked());
        let host = controller.host();
        assert!(host.split_dns_unavailable());
        assert!(host.system_ref().plans.is_empty(), "nothing was installed");
        assert_eq!(host.last_detail(), None);
    }

    #[test]
    fn a_resolver_that_is_there_and_refuses_the_write_is_still_a_fatal_dns_failure() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.dns_error = Some("resolvectl: Access denied".into());
        let mut controller = AdapterController::new(host);
        let outcome = controller
            .switch(Mode::LocalProxyMesh, &plan(), &scope())
            .unwrap();
        assert_eq!(outcome.fault, Some(FaultCode::DnsFailed));
        assert!(controller.blocked());
        assert!(!controller.host().split_dns_unavailable());
    }

    #[test]
    fn a_route_the_machine_gains_later_is_found_by_the_check_and_forgotten_when_it_goes() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(1).unwrap();
        host.set_routes(&plan().routes).unwrap();
        host.check_shadowed();
        assert!(host.shadowed_routes().is_empty());
        let job = host.system.jobs.last().unwrap();
        assert!(job.add.is_empty() && job.remove.is_empty());
        assert_eq!(job.check.len(), 2);
        host.system.shadowed = vec!["192.0.2.0/24".into()];
        host.check_shadowed();
        assert_eq!(host.shadowed_routes(), ["192.0.2.0/24"]);
        // Ours stays on the device.
        assert!(host.overlapping_routes().is_empty());
        // A look that fails keeps what was reported.
        host.system.check_fails = true;
        host.check_shadowed();
        assert_eq!(host.shadowed_routes(), ["192.0.2.0/24"]);
        host.system.check_fails = false;
        // The machine's route goes.
        host.system.shadowed.clear();
        host.check_shadowed();
        assert!(host.shadowed_routes().is_empty());
        // A route that is no longer wanted is forgotten with it.
        host.system.shadowed = vec!["192.0.2.0/24".into()];
        host.check_shadowed();
        let only = [IpNet::parse("2001:db8::/32").unwrap()];
        host.set_routes(&only).unwrap();
        assert!(host.shadowed_routes().is_empty());
    }

    #[test]
    fn the_search_domain_goes_with_the_names_and_is_not_part_of_the_plan() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(1).unwrap();
        host.set_search(Some("eu.mesh.example".into()));
        host.set_dns(
            &["192.0.2.53".parse().unwrap()],
            &["mesh.example".to_string()],
        )
        .unwrap();
        let plan = host.system.plans[0].as_ref().unwrap();
        assert_eq!(plan.search.as_deref(), Some("eu.mesh.example"));
    }

    #[test]
    fn a_left_out_route_is_reported_as_an_overlap_and_tried_again_once_the_wait_is_over() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.overlapping = vec!["2001:db8::/32".into()];
        host.open(1).unwrap();
        host.set_routes(&plan().routes).unwrap();
        assert_eq!(host.overlapping_routes(), ["2001:db8::/32"]);
        // Tried again while the machine still has its route: it stays left out, and is not asked for until the next
        // wait is over.
        host.tried = Some(Instant::now() - RETRY_LEFT_OUT);
        host.set_routes(&plan().routes).unwrap();
        assert_eq!(host.system.jobs.last().unwrap().add, ["2001:db8::/32"]);
        assert_eq!(host.overlapping_routes(), ["2001:db8::/32"]);
        host.set_routes(&plan().routes).unwrap();
        assert!(host.system.jobs.last().unwrap().add.is_empty());
        // The machine's route is gone, but the wait is not over: the route stays left out.
        host.system.overlapping.clear();
        host.set_routes(&plan().routes).unwrap();
        assert_eq!(host.overlapping_routes(), ["2001:db8::/32"]);
        // The wait is over: it is put on.
        host.tried = Some(Instant::now() - RETRY_LEFT_OUT);
        host.set_routes(&plan().routes).unwrap();
        assert!(host.overlapping_routes().is_empty());
        assert!(host.left_out_routes().is_empty());
        assert!(host
            .system
            .jobs
            .last()
            .unwrap()
            .add
            .contains(&"2001:db8::/32".to_string()));
    }

    #[test]
    fn a_new_device_starts_with_no_route_settled() {
        let log = Log::default();
        let mut host = host(&log);
        host.system.overlapping = vec!["2001:db8::/32".into()];
        host.open(1).unwrap();
        host.set_routes(&plan().routes).unwrap();
        assert_eq!(host.left_out_routes(), ["2001:db8::/32"]);
        host.open(2).unwrap();
        assert!(host.left_out_routes().is_empty());
        assert!(host.overlapping_routes().is_empty());
        host.system.overlapping.clear();
        host.set_routes(&plan().routes).unwrap();
        let job = host.system.jobs.last().unwrap();
        assert_eq!(job.name, "anxmesh2");
        assert_eq!(job.add, ["192.0.2.0/24", "2001:db8::/32"]);
    }

    #[test]
    fn calls_without_a_device_are_adapter_unavailable_and_open_is_idempotent_per_generation() {
        let log = Log::default();
        let mut host = host(&log);
        assert_eq!(host.apply_firewall(), Err(FaultCode::AdapterUnavailable));
        assert_eq!(host.set_routes(&[]), Err(FaultCode::AdapterUnavailable));
        assert_eq!(host.set_dns(&[], &[]), Err(FaultCode::AdapterUnavailable));
        host.open(3).unwrap();
        host.open(3).unwrap();
        assert_eq!(host.system.created, 1);
        // A newer generation replaces the device.
        host.open(4).unwrap();
        assert_eq!(host.system.created, 2);
        assert!(calls(&log).contains(&"device.release".to_string()));
    }

    #[test]
    fn a_late_close_of_an_older_generation_leaves_the_current_adapter() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(4).unwrap();
        host.close(3);
        assert!(host.device_name().is_some());
        assert!(!calls(&log).contains(&"guard.remove".to_string()));
        host.close(4);
        assert!(host.device_name().is_none());
        assert!(calls(&log).contains(&"guard.remove".to_string()));
    }

    #[test]
    fn a_device_handed_to_the_engine_is_not_closed_by_the_host() {
        let log = Log::default();
        let mut host = host(&log);
        host.open(1).unwrap();
        let device = host.take_device().unwrap();
        assert_eq!(device.name, "anxmesh1");
        host.close(1);
        let log = calls(&log);
        assert!(!log.contains(&"device.release".to_string()), "{log:?}");
        assert!(log.contains(&"guard.remove".to_string()));
    }

    fn opened(log: &Log) -> Host {
        let mut host = host(log);
        host.open(1).unwrap();
        host
    }

    fn texts(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    #[test]
    fn an_address_appears_changes_and_is_withdrawn_on_the_device() {
        let log = Log::default();
        let mut host = opened(&log);
        // 10.144.x is the mesh's own range; the second family is a documentation-style unique local address.
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((1, 0)));
        assert_eq!(host.extra_addresses(), ["10.144.0.9/32"]);
        // The same set again does nothing.
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((0, 0)));
        assert_eq!(host.system.address_jobs.len(), 1);
        // The engine picks another address: the old one goes, the new one comes.
        assert_eq!(
            host.set_addresses(&texts(&["fd00:1::5/128", "10.144.0.12/32"])),
            Ok((2, 1))
        );
        let job = host.system.address_jobs.last().unwrap();
        assert_eq!(job.name, "anxmesh1");
        assert_eq!(job.index, 41);
        assert_eq!(job.remove, ["10.144.0.9/32"]);
        assert_eq!(job.add, ["10.144.0.12/32", "fd00:1::5/128"]);
        assert_eq!(host.extra_addresses(), ["10.144.0.12/32", "fd00:1::5/128"]);
        // Withdrawn: nothing is wanted any more.
        assert_eq!(host.set_addresses(&[]), Ok((0, 2)));
        assert!(host.extra_addresses().is_empty());
        assert_eq!(host.set_addresses(&[]), Ok((0, 0)));
    }

    #[test]
    fn addresses_wait_for_an_open_device_and_go_with_it() {
        let log = Log::default();
        let mut host = host(&log);
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((0, 0)));
        assert!(host.system.address_jobs.is_empty());
        host.open(1).unwrap();
        host.set_addresses(&texts(&["10.144.0.9/32"])).unwrap();
        // The next device is a new one and carries none: the same set is put on it again.
        host.close(1);
        assert!(host.extra_addresses().is_empty());
        host.open(2).unwrap();
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((1, 0)));
        assert_eq!(host.system.address_jobs.last().unwrap().name, "anxmesh2");
    }

    #[test]
    fn a_failed_set_is_answered_once_and_tried_again_when_it_changes() {
        let log = Log::default();
        let mut host = opened(&log);
        host.system.address_error =
            Some("ip addr add: RTNETLINK answers: Operation not permitted".into());
        assert_eq!(
            host.set_addresses(&texts(&["10.144.0.9/32"])),
            Err(FaultCode::PermissionDenied)
        );
        assert!(host.last_detail().is_some());
        assert!(host.extra_addresses().is_empty());
        // Not tried again while the set is the same.
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((0, 0)));
        assert_eq!(host.system.address_jobs.len(), 1);
        // A changed set is tried, and a success clears the failure.
        host.system.address_error = None;
        assert_eq!(host.set_addresses(&texts(&["10.144.0.10/32"])), Ok((1, 0)));
        assert_eq!(host.extra_addresses(), ["10.144.0.10/32"]);
    }

    #[test]
    fn an_address_that_could_not_be_taken_off_stays_tracked_and_is_taken_off_again() {
        let log = Log::default();
        let mut host = opened(&log);
        host.set_addresses(&texts(&["10.144.0.9/32"])).unwrap();
        host.system.remove_error = Some("ip addr del: Operation not permitted".into());
        assert_eq!(
            host.set_addresses(&texts(&["10.144.0.10/32"])),
            Err(FaultCode::PermissionDenied)
        );
        // The old address is still on the device, so it is still tracked; the new one is on.
        assert_eq!(host.extra_addresses(), ["10.144.0.10/32", "10.144.0.9/32"]);
        // After the retry wait, the removal is tried again and, when it works, the address is dropped.
        host.system.remove_error = None;
        for _ in 1..ADDRESS_RETRY_CALLS {
            assert_eq!(host.set_addresses(&texts(&["10.144.0.10/32"])), Ok((0, 0)));
        }
        assert_eq!(host.set_addresses(&texts(&["10.144.0.10/32"])), Ok((0, 1)));
        assert_eq!(
            host.system.address_jobs.last().unwrap().remove,
            ["10.144.0.9/32"]
        );
        assert_eq!(host.extra_addresses(), ["10.144.0.10/32"]);
    }

    #[test]
    fn a_failed_set_is_tried_again_after_a_bounded_number_of_calls() {
        let log = Log::default();
        let mut host = opened(&log);
        host.system.address_error = Some("ip addr add: Operation not permitted".into());
        assert!(host.set_addresses(&texts(&["10.144.0.9/32"])).is_err());
        // Passed over for the wait, then tried (and failing again) once more, then the wait starts over.
        for _ in 1..ADDRESS_RETRY_CALLS {
            assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((0, 0)));
        }
        assert_eq!(host.system.address_jobs.len(), 1);
        assert!(host.set_addresses(&texts(&["10.144.0.9/32"])).is_err());
        assert_eq!(host.system.address_jobs.len(), 2);
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((0, 0)));
        assert_eq!(host.system.address_jobs.len(), 2);
        // The fault is gone: the next try after the wait succeeds.
        host.system.address_error = None;
        for _ in 2..ADDRESS_RETRY_CALLS {
            host.set_addresses(&texts(&["10.144.0.9/32"])).unwrap();
        }
        assert_eq!(host.set_addresses(&texts(&["10.144.0.9/32"])), Ok((1, 0)));
        assert_eq!(host.extra_addresses(), ["10.144.0.9/32"]);
    }

    #[test]
    fn the_set_is_sorted_and_without_repeats_and_the_routes_are_not_touched() {
        let log = Log::default();
        let mut host = opened(&log);
        host.set_addresses(&texts(&[
            "10.144.0.12/32",
            "10.144.0.9/32",
            "10.144.0.12/32",
        ]))
        .unwrap();
        assert_eq!(host.extra_addresses(), ["10.144.0.12/32", "10.144.0.9/32"]);
        assert_eq!(calls(&log), ["device.create", "addresses"]);
        assert!(host.system.jobs.is_empty());
    }

    fn samples() -> Vec<serde_json::Value> {
        serde_json::from_str(include_str!(
            "../../../client-view/fixtures/interface_addresses.json"
        ))
        .unwrap()
    }

    #[test]
    fn everything_the_shared_rule_wants_in_host_mode_is_an_address_the_device_takes() {
        let mut checked = 0;
        for sample in samples() {
            let mut args = sample["args"].clone();
            args["mode"] = "host".into();
            let answer = client_view::interface_addresses::interface_addresses(&args);
            for wanted in answer["wanted"].as_array().unwrap() {
                let wanted = wanted.as_str().unwrap();
                assert_eq!(
                    mesh_device::host_address(wanted).as_deref(),
                    Some(wanted),
                    "{sample}"
                );
                checked += 1;
            }
        }
        assert!(checked >= 10, "the samples want too few addresses");
    }

    #[test]
    fn the_device_makes_the_changes_the_shared_rule_lists_for_every_host_sample() {
        let mut replayed = 0;
        for sample in samples() {
            let args = &sample["args"];
            let answer = &sample["answer"];
            if args["mode"] != "host" || answer["ready"] != true {
                continue;
            }
            let strings = |value: &serde_json::Value| -> Vec<String> {
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|text| text.as_str().unwrap().to_string())
                    .collect()
            };
            let log = Log::default();
            let mut host = opened(&log);
            // The device carries what the host believed it carried.
            let applied = strings(&args["applied"]);
            host.set_addresses(&applied).unwrap();
            let before = host.system.address_jobs.len();
            let wanted = strings(&answer["wanted"]);
            host.set_addresses(&wanted).unwrap();
            let (add, remove) = (strings(&answer["add"]), strings(&answer["remove"]));
            let sorted = |mut list: Vec<String>| {
                list.sort();
                list
            };
            match host.system.address_jobs.get(before) {
                Some(job) => {
                    assert_eq!(sorted(job.add.clone()), sorted(add), "{sample}");
                    assert_eq!(sorted(job.remove.clone()), sorted(remove), "{sample}");
                }
                None => assert!(add.is_empty() && remove.is_empty(), "{sample}"),
            }
            assert_eq!(
                host.extra_addresses(),
                sorted(wanted).as_slice(),
                "{sample}"
            );
            replayed += 1;
        }
        assert!(replayed >= 3, "the host samples are missing");
    }
}
