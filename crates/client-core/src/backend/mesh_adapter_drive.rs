//! Linux and Windows: what runs `engine_embedded::mesh_coexist::AdapterController` for the daemon and the service (1.4
//! coexistence C3c and C3b, `docs/architecture/mesh-module.md#三种模式的切换`). The engine for the mesh alone runs on the
//! device the host opened (Linux: `LinuxAdapterHost::take_device`; Windows: on the adapter the host keeps,
//! `mesh_adapter_drive_windows`); the controller does open, firewall, routes and names in that order, keeps the
//! block on the mesh's scope while any of them fails, and lifts it only after a successful apply, `tun_took_over` or
//! `shutdown`. [`Drive`] is what the daemon does with it: the engine's routes and names go to `update` when they
//! change (and again after [`RECHECK`] while a route is left out), a failure is reported once and tried again after a
//! growing wait, and what the page needs is kept in a [`Snapshot`] that is read without waiting for a slow call.
//!
//! Nothing here touches the machine itself, so it is tested with a host that records its calls.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use engine_embedded::mesh_coexist::{
    AdapterController, AdapterHost, AdapterPlan, AdapterState, FaultCode, MeshScope, Mode,
    UpdateError,
};
use outbound_mesh::IpNet;

use super::mesh::SavedNetwork;
#[cfg(target_os = "linux")]
use super::mesh_adapter_linux::{DeviceSystem, LinuxAdapterHost, SystemDevices};
use super::mesh_block::union;
#[cfg(target_os = "linux")]
use super::mesh_block::{NftBackend, SystemNft};
#[cfg(target_os = "linux")]
use super::mesh_device::Device;
use super::mesh_dns::Plan;
use super::mesh_only::ErrorBackoff;
use super::mesh_only::OverlapNote;

/// How long the same plan is left alone before it is applied again while a route is left out for overlapping the
/// machine's own: the route that stood in the way may be gone. The routes on the device are looked at against the
/// machine's own on the same period, for a route the machine gained after ours (a VPN that came up later).
pub const RECHECK: Duration = Duration::from_secs(30);

/// What the adapter is asked to carry, and what the mesh may claim (what a failure blocks).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Desired {
    pub plan: AdapterPlan,
    pub scope: MeshScope,
    /// The device's own region's suffix, a search domain for bare host names.
    pub search: Option<String>,
}

/// The engine's mesh routes (CIDR text, normal form) and the name resolution plan as the adapter carries them. The
/// scope is what they state: the routes, the DNS servers as hosts and the suffixes (a leading dot dropped).
pub fn desired_of(routes: &[String], dns: Option<&Plan>) -> Desired {
    let routes: Vec<IpNet> = routes
        .iter()
        .filter_map(|route| IpNet::parse(route))
        .collect();
    let mut ranges = routes.clone();
    let mut dns_servers = Vec::new();
    let mut dns_suffixes = Vec::new();
    let mut search = None;
    if let Some(plan) = dns {
        for server in &plan.servers {
            if let Ok(address) = server.parse::<IpAddr>() {
                dns_servers.push(address);
                let host = IpNet::host(address);
                if !ranges.contains(&host) {
                    ranges.push(host);
                }
            }
        }
        dns_suffixes = plan
            .namespaces
            .iter()
            .map(|name| name.trim_start_matches('.').to_string())
            .collect();
        search = plan.search.clone();
    }
    Desired {
        plan: AdapterPlan {
            routes,
            dns_servers,
            dns_suffixes: dns_suffixes.clone(),
        },
        scope: MeshScope {
            ranges,
            suffixes: dns_suffixes,
        },
        search,
    }
}

/// What the page names as overlapping: the routes left out, and the ones on the device that the machine's own shadow.
fn overlap_report(report: &HostReport) -> Vec<String> {
    let mut all = report.overlapping.clone();
    for route in &report.shadowed {
        if !all.contains(route) {
            all.push(route.clone());
        }
    }
    all
}

/// The scope of the networks saved now (joined ones, by the range of each one's `node.address`): what a leftover block
/// that cannot be read stands for. Ranges that do not read are left out; empty when no network is joined.
pub fn saved_scope(networks: &[SavedNetwork]) -> MeshScope {
    let mut scope = MeshScope::default();
    for network in networks.iter().filter(|network| network.joined) {
        let range = network
            .config
            .get("node")
            .and_then(|node| node.get("address"))
            .and_then(serde_json::Value::as_str)
            .and_then(IpNet::parse)
            .and_then(|net| IpNet::new(net.network(), net.prefix()));
        if let Some(range) = range {
            if !scope.ranges.contains(&range) {
                scope.ranges.push(range);
            }
        }
    }
    scope
}

/// What the block of an earlier run states, as the plan the first start applies before the block may go: its ranges as
/// routes (the engine's own routes follow), so that nothing to the mesh is let out before the device carries them.
fn initial_of(scope: &MeshScope) -> Desired {
    let routes = scope
        .ranges
        .iter()
        .filter(|range| range.prefix() >= if range.is_ipv4() { 8 } else { 7 })
        .copied()
        .collect();
    Desired {
        plan: AdapterPlan {
            routes,
            ..AdapterPlan::default()
        },
        scope: scope.clone(),
        search: None,
    }
}

/// What the host says besides fault codes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostReport {
    /// The routes left out because the machine's own routes overlap them.
    pub overlapping: Vec<String>,
    /// The routes on the device that a route the machine gained later equals or lies inside.
    pub shadowed: Vec<String>,
    /// Names were asked for, but the machine has no per-link DNS: a notice, not a fault.
    pub split_dns_unavailable: bool,
    /// The system's words for the last fault, for the log only.
    pub detail: Option<String>,
    /// What the page says of the routes left out (Windows: the other adapter and the range that overlaps).
    pub overlap_notes: Vec<OverlapNote>,
}

/// An [`AdapterHost`] that [`Drive`] can also hand a search domain to and ask for its report; both work through a
/// shared reference because the controller only lends its host out that way.
pub trait DriveHost: AdapterHost {
    fn set_search(&self, search: Option<String>);
    fn report(&self) -> HostReport;
    /// Looks at the routes on the device against the machine's own again (what [`HostReport::shadowed`] reports).
    fn check_shadowed(&self);
    /// Blocks `scope` (united with what is blocked) and lifts it again, outside the controller: for a change of the
    /// adapter that failed and was taken back, which the controller keeps `Ready` and so does not block.
    fn block(&self, scope: &MeshScope) -> Result<(), FaultCode>;
    fn unblock(&self) -> Result<(), FaultCode>;
}

/// What the page and the supervisor read, kept apart from the controller so that nobody waits for a slow call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Why the adapter does not carry the mesh (or only the last change of it): the fixed code of the fault.
    pub fault: Option<FaultCode>,
    /// The mesh's scope is blocked on every interface.
    pub blocked: bool,
    /// The controller gave the adapter up: the engine on it is to be started again on a new one.
    pub failed: bool,
    /// The mode the controller is in, `None` before anything was started.
    pub mode: Option<Mode>,
    /// The routes the machine's own routes overlap (left out) or shadow (put on, the machine's wins).
    pub overlapping: Vec<String>,
    /// Names could not be split off the machine's DNS because it has no per-link resolver: shown as a notice.
    pub split_dns_unavailable: bool,
    /// The routes left out, as the page words them (Windows).
    pub overlap_notes: Vec<OverlapNote>,
    /// The drive's change stamp when this was published ([`Drive::stamp`]).
    pub stamp: u64,
}

pub type SharedSnapshot = Arc<Mutex<Snapshot>>;

/// Reads a snapshot.
pub fn read(snapshot: &SharedSnapshot) -> Snapshot {
    snapshot
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The controller and what the daemon keeps beside it.
pub struct Drive<H: DriveHost> {
    controller: AdapterController<H>,
    /// The engine this drive serves (`MeshOnly`'s start counter): an update for another one is stale and dropped.
    engine: u64,
    applied: Option<Desired>,
    applied_at: Option<Instant>,
    /// When the routes on the device were last looked at against the machine's own.
    checked_at: Option<Instant>,
    /// Every scope seen so far, so that a start after a failure applies at least what is blocked.
    known: MeshScope,
    backoff: ErrorBackoff,
    last_fault: Option<FaultCode>,
    /// A block set by the drive itself after a change failed that the controller took back ([`Self::apply`]): lifted by
    /// the next change that works.
    extra_block: bool,
    /// Counts every change of the adapter's mode (`start`, `set_mode`, `release`, `shutdown`, `begin_tun`,
    /// `tun_took_over`): an opening that was planned earlier ([`Self::open_ahead`]) runs only if it did not move.
    stamp: u64,
    snapshot: SharedSnapshot,
}

impl<H: DriveHost> Drive<H> {
    /// `existing` is the scope of a block an earlier run left (the controller then starts with that block in place).
    pub fn new(host: H, existing: Option<MeshScope>, snapshot: SharedSnapshot) -> Self {
        let known = existing.clone().unwrap_or_default();
        let controller = match existing {
            Some(scope) => AdapterController::with_existing_block(host, scope),
            None => AdapterController::new(host),
        };
        let drive = Self {
            controller,
            engine: 0,
            applied: None,
            applied_at: None,
            checked_at: None,
            known,
            backoff: ErrorBackoff::default(),
            last_fault: None,
            extra_block: false,
            stamp: 0,
            snapshot,
        };
        drive.publish();
        drive
    }

    pub fn mode(&self) -> Mode {
        self.controller.mode()
    }

    /// The adapter failed for good (its block is in place): the engine on it has to be started again.
    pub fn failed(&self) -> bool {
        matches!(self.controller.state(), AdapterState::Failed(_))
    }

    /// Publishes the snapshot the page reads. When the adapter failed and its scope could not be blocked either, the
    /// controller's state says `Failed(BlockFailed)` and keeps the fault that led there in `cause()`: the page shows that
    /// root cause (what the user can act on), while `failed` and `blocked` still tell that the block is not in place.
    /// Without a recorded cause (nothing else known) it stays `BlockFailed`.
    fn publish(&self) {
        let report = self.controller.host().report();
        let fault = match self.controller.state() {
            AdapterState::Failed(FaultCode::BlockFailed) => {
                Some(self.controller.cause().unwrap_or(FaultCode::BlockFailed))
            }
            AdapterState::Failed(code) => Some(code),
            _ => self.last_fault,
        };
        *self.snapshot.lock().unwrap_or_else(PoisonError::into_inner) = Snapshot {
            fault,
            blocked: self.controller.blocked() || self.extra_block,
            failed: self.failed(),
            mode: Some(self.controller.mode()),
            overlapping: overlap_report(&report),
            split_dns_unavailable: report.split_dns_unavailable,
            overlap_notes: report.overlap_notes,
            stamp: self.stamp,
        };
    }

    /// Looks at the routes on the device against the machine's own once [`RECHECK`] has passed since the last look, with
    /// nothing changed on the adapter, and publishes what it found.
    fn recheck_shadowed(&mut self, now: Instant) {
        if self.failed() || self.applied.is_none() {
            return;
        }
        let since = self.checked_at.or(self.applied_at);
        if since.is_some_and(|at| now.duration_since(at) < RECHECK) {
            return;
        }
        self.checked_at = Some(now);
        self.controller.host().check_shadowed();
        self.publish();
    }

    /// Opens the adapter for `engine` in `mode`: device, firewall, routes, names, in that order. While a block stands
    /// the plan carries the ranges it states, so that the block goes only once those are routed. On a fault the
    /// controller has blocked the scope and closed the adapter.
    pub fn start(&mut self, engine: u64, mode: Mode) -> Result<(), FaultCode> {
        self.stamp += 1;
        self.engine = engine;
        self.backoff = ErrorBackoff::default();
        self.last_fault = None;
        let initial = if self.controller.blocked() || self.extra_block {
            initial_of(&self.known)
        } else {
            Desired::default()
        };
        let result = match self.controller.switch(mode, &initial.plan, &initial.scope) {
            Ok(outcome) => outcome.fault.map_or(Ok(()), Err),
            // The plan is made of the scope's own ranges, so this does not happen; it is not a reason to run unblocked.
            Err(_) => Err(FaultCode::RouteFailed),
        };
        self.applied = result.is_ok().then_some(initial);
        self.applied_at = None;
        if result.is_ok() {
            self.lift_extra_block();
        }
        self.publish();
        result
    }

    /// The change stamp now (what [`Snapshot::stamp`] publishes).
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Opens the adapter that a start planned earlier, with the backend let go: only if nothing changed on the drive
    /// since the plan (`stamp` is what the snapshot said then) and the adapter is not open in a mesh mode already, and
    /// `proceed` (read here, under the drive's hold: the service is not stopping, no connect is in flight) still says
    /// yes. Otherwise nothing happens (`Ok(false)`) and the start under the backend does what is due. So the opening
    /// never resets the engine or what was applied, never opens beside the proxy's TUN, and never after a stop.
    pub fn open_ahead(
        &mut self,
        stamp: u64,
        engine: u64,
        mode: Mode,
        proceed: impl FnOnce() -> bool,
    ) -> Result<bool, FaultCode> {
        let open = !self.failed()
            && matches!(
                self.controller.mode(),
                Mode::MeshOnly | Mode::LocalProxyMesh
            );
        if self.stamp != stamp || open || !proceed() {
            return Ok(false);
        }
        self.start(engine, mode).map(|()| true)
    }

    /// Lifts the drive's own block, unless the controller blocks too (its own rules lift that one).
    fn lift_extra_block(&mut self) {
        if self.extra_block
            && !self.controller.blocked()
            && self.controller.host().unblock().is_ok()
        {
            self.extra_block = false;
        }
    }

    /// Moves between mesh alone and local proxy plus mesh (the proxy connected or disconnected): the adapter and the
    /// engine stay.
    pub fn set_mode(&mut self, mode: Mode) -> Result<(), FaultCode> {
        if self.controller.mode() == mode || self.failed() {
            return Ok(());
        }
        self.stamp += 1;
        let desired = self.applied.clone().unwrap_or_default();
        let result = match self.controller.switch(mode, &desired.plan, &desired.scope) {
            Ok(outcome) => outcome.fault.map_or(Ok(()), Err),
            Err(_) => Err(FaultCode::RouteFailed),
        };
        self.publish();
        result
    }

    /// Makes the adapter carry what the engine named now. `Ok(true)` when something was applied, `Ok(false)` when
    /// nothing changed, the engine is not the one this serves, the wait after a failure is not over, or the same
    /// failure repeats (it was reported already). The adapter ends up `Failed` when the plan before cannot be restored;
    /// [`Self::failed`] says so.
    pub fn apply(
        &mut self,
        engine: u64,
        desired: &Desired,
        now: Instant,
    ) -> Result<bool, UpdateError> {
        if engine != self.engine || self.backoff.waiting(now) {
            return Ok(false);
        }
        let overlapping = !self.controller.host().report().overlapping.is_empty();
        let recheck = overlapping
            && self
                .applied_at
                .is_none_or(|at| now.duration_since(at) >= RECHECK);
        if !recheck && self.applied.as_ref() == Some(desired) {
            self.recheck_shadowed(now);
            return Ok(false);
        }
        self.known = union(&self.known, &desired.scope);
        self.controller.host().set_search(desired.search.clone());
        let result = self.controller.update(&desired.plan, &desired.scope);
        let answer = match result {
            Ok(()) => {
                self.applied = Some(desired.clone());
                self.applied_at = Some(now);
                self.checked_at = Some(now);
                self.backoff.recovered();
                self.last_fault = None;
                self.lift_extra_block();
                Ok(true)
            }
            Err(error) => {
                self.last_fault = match error {
                    UpdateError::Host(code) => Some(code),
                    _ => self.last_fault,
                };
                // The controller took the change back and keeps the adapter `Ready`, which carries none of the new
                // ranges: traffic to them would leave by the default route. They are blocked until a change works.
                if matches!(error, UpdateError::Host(_))
                    && !self.failed()
                    && !self.controller.blocked()
                    && !self.extra_block
                    && self.controller.host().block(&self.known).is_ok()
                {
                    self.extra_block = true;
                }
                if self.backoff.failed(now, &format!("{error:?}")) {
                    Err(error)
                } else {
                    Ok(false)
                }
            }
        };
        self.publish();
        answer
    }

    /// The engine ended or is stopped to be started again: the adapter is closed, a block that stands stays.
    pub fn release(&mut self) -> Result<(), FaultCode> {
        self.stamp += 1;
        self.applied = None;
        let result = self
            .controller
            .switch(
                Mode::LocalProxy,
                &AdapterPlan::default(),
                &MeshScope::default(),
            )
            .map(|outcome| outcome.fault)
            .map_or(Err(FaultCode::RouteFailed), |fault| {
                fault.map_or(Ok(()), Err)
            });
        self.publish();
        result
    }

    /// The mesh stops for good (mesh off, the last network left, the daemon quits): the adapter goes and so does the
    /// block.
    pub fn shutdown(&mut self) -> Result<(), FaultCode> {
        self.stamp += 1;
        self.applied = None;
        self.last_fault = None;
        self.known = MeshScope::default();
        let result = self.controller.shutdown();
        self.lift_extra_block();
        self.publish();
        result
    }

    /// The proxy's TUN device takes the mesh over: this adapter goes (its block stays until [`Self::tun_took_over`]).
    pub fn begin_tun(&mut self) -> Result<(), FaultCode> {
        self.stamp += 1;
        self.applied = None;
        let result = self
            .controller
            .switch(Mode::Tun, &AdapterPlan::default(), &MeshScope::default())
            .map(|outcome| outcome.fault)
            .map_or(Err(FaultCode::RouteFailed), |fault| {
                fault.map_or(Ok(()), Err)
            });
        self.publish();
        result
    }

    /// The TUN has its mesh routes: the block may go.
    pub fn tun_took_over(&mut self) -> Result<(), FaultCode> {
        self.stamp += 1;
        let result = self.controller.tun_took_over();
        if result.is_ok() {
            self.known = MeshScope::default();
            self.last_fault = None;
            self.lift_extra_block();
        }
        self.publish();
        result
    }
}

/// The host of this machine, shared: the controller owns one handle, the daemon keeps another to take the device and to
/// read the report.
#[cfg(target_os = "linux")]
pub struct SharedHost<S: DeviceSystem, N: NftBackend>(Arc<Mutex<LinuxAdapterHost<S, N>>>);

#[cfg(target_os = "linux")]
impl<S: DeviceSystem, N: NftBackend> Clone for SharedHost<S, N> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

#[cfg(target_os = "linux")]
impl<S: DeviceSystem, N: NftBackend> SharedHost<S, N> {
    pub fn new(host: LinuxAdapterHost<S, N>) -> Self {
        Self(Arc::new(Mutex::new(host)))
    }

    fn lock(&self) -> MutexGuard<'_, LinuxAdapterHost<S, N>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The device, for the engine that runs on it; the host stops owning its descriptor.
    pub fn take_device(&self) -> Option<Device> {
        self.lock().take_device()
    }

    /// The scope of a block an earlier run left (`None` when there is none); `saved` stands for a table that cannot be
    /// read ([`LinuxAdapterHost::existing_scope`]).
    pub fn existing_scope(&self, saved: &MeshScope) -> Result<Option<MeshScope>, FaultCode> {
        self.lock().existing_scope(saved)
    }

    /// Makes `wanted` the mesh's own addresses on the device ([`LinuxAdapterHost::set_addresses`]).
    pub fn set_addresses(&self, wanted: &[String]) -> Result<(usize, usize), FaultCode> {
        self.lock().set_addresses(wanted)
    }

    /// The system's words for the last fault, for the log only.
    pub fn last_detail(&self) -> Option<String> {
        self.lock().last_detail().map(str::to_string)
    }
}

#[cfg(target_os = "linux")]
impl<S: DeviceSystem, N: NftBackend> DriveHost for SharedHost<S, N> {
    fn set_search(&self, search: Option<String>) {
        self.lock().set_search(search);
    }

    fn report(&self) -> HostReport {
        let host = self.lock();
        HostReport {
            overlapping: host.overlapping_routes().to_vec(),
            shadowed: host.shadowed_routes().to_vec(),
            split_dns_unavailable: host.split_dns_unavailable(),
            detail: host.last_detail().map(str::to_string),
            overlap_notes: Vec::new(),
        }
    }

    fn check_shadowed(&self) {
        self.lock().check_shadowed();
    }

    fn block(&self, scope: &MeshScope) -> Result<(), FaultCode> {
        self.lock().block_scope(scope)
    }

    fn unblock(&self) -> Result<(), FaultCode> {
        self.lock().unblock_scope()
    }
}

#[cfg(target_os = "linux")]
impl<S: DeviceSystem, N: NftBackend> AdapterHost for SharedHost<S, N> {
    fn open(&mut self, generation: u64) -> Result<(), FaultCode> {
        self.lock().open(generation)
    }

    fn apply_firewall(&mut self) -> Result<(), FaultCode> {
        self.lock().apply_firewall()
    }

    fn set_routes(&mut self, routes: &[IpNet]) -> Result<(), FaultCode> {
        self.lock().set_routes(routes)
    }

    fn set_dns(&mut self, servers: &[IpAddr], suffixes: &[String]) -> Result<(), FaultCode> {
        self.lock().set_dns(servers, suffixes)
    }

    fn close(&mut self, generation: u64) {
        self.lock().close(generation);
    }

    fn block_scope(&mut self, scope: &MeshScope) -> Result<(), FaultCode> {
        self.lock().block_scope(scope)
    }

    fn unblock_scope(&mut self) -> Result<(), FaultCode> {
        self.lock().unblock_scope()
    }
}

/// The host of this machine.
#[cfg(target_os = "linux")]
pub type SystemHost = SharedHost<SystemDevices, SystemNft>;
/// The host of this machine.
#[cfg(windows)]
pub type SystemHost = super::mesh_adapter_drive_windows::SharedWindowsHost;

/// What the daemon keeps of the adapter: the drive (behind a mutex that a slow call holds, so the page reads the
/// snapshot instead), the host handle and the snapshot.
#[derive(Clone)]
pub struct Adapter {
    pub drive: Arc<Mutex<Drive<SystemHost>>>,
    pub host: SystemHost,
    pub snapshot: SharedSnapshot,
}

impl Adapter {
    /// The adapter of this machine, with the block an earlier run left (read here) adopted. A block that cannot be
    /// looked for is logged by the caller from the error and left alone.
    #[cfg(windows)]
    pub fn system(saved: &MeshScope) -> (Self, Result<Option<MeshScope>, FaultCode>) {
        let host = super::mesh_adapter_drive_windows::SharedWindowsHost::system();
        let existing = host.existing_scope(saved);
        let snapshot = SharedSnapshot::default();
        let drive = Drive::new(
            host.clone(),
            existing.clone().unwrap_or(None),
            snapshot.clone(),
        );
        (
            Self {
                drive: Arc::new(Mutex::new(drive)),
                host,
                snapshot,
            },
            existing,
        )
    }

    /// The adapter of this machine, with the block an earlier run left (read here) adopted. A block that cannot be
    /// looked for is logged by the caller from the error and left alone.
    #[cfg(target_os = "linux")]
    pub fn system(saved: &MeshScope) -> (Self, Result<Option<MeshScope>, FaultCode>) {
        let host = SharedHost::new(LinuxAdapterHost::system());
        let existing = host.existing_scope(saved);
        let snapshot = SharedSnapshot::default();
        let drive = Drive::new(
            host.clone(),
            existing.clone().unwrap_or(None),
            snapshot.clone(),
        );
        (
            Self {
                drive: Arc::new(Mutex::new(drive)),
                host,
                snapshot,
            },
            existing,
        )
    }

    pub fn drive(&self) -> MutexGuard<'_, Drive<SystemHost>> {
        self.drive.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn snapshot(&self) -> Snapshot {
        read(&self.snapshot)
    }
}

/// One change of the adapter that the supervisor works out with the backend held and does with it let go.
pub struct AdapterWork {
    pub adapter: Adapter,
    pub engine: u64,
    pub desired: Desired,
    /// The mesh's own addresses the device is to carry (host addresses), `None` while the engine does not say (Linux).
    #[cfg(target_os = "linux")]
    pub addresses: Option<Vec<String>>,
}

impl AdapterWork {
    /// Applies it (slow: `ip`, `resolvectl`, `nft`, each bounded). Whether something was applied, or why not.
    pub fn run(&self, now: Instant) -> Result<bool, UpdateError> {
        self.adapter.drive().apply(self.engine, &self.desired, now)
    }

    /// The system's words for the last fault, for the log only.
    pub fn detail(&self) -> Option<String> {
        self.adapter.host.report().detail
    }

    /// Puts the mesh's own addresses on the device, after [`Self::run`] opened it (Linux; slow: `ip`, bounded). Nothing
    /// is done while the engine names none. Answers how many were added and removed.
    #[cfg(target_os = "linux")]
    pub fn run_addresses(&self) -> Option<Result<(usize, usize), FaultCode>> {
        let wanted = self.addresses.as_ref()?;
        Some(self.adapter.host.set_addresses(wanted))
    }
}

/// Opening the adapter ahead of a start (Windows): device, firewall, routes and names. The firewall rules are
/// PowerShell calls that take tens of seconds on a loaded machine, and the start holds the backend, which every
/// window's request waits for: this is worked out with the backend held ([`super::engine::MeshOnly::adapter_open`]) and
/// done with it let go, once the removals of the earlier rules are over. The start that follows finds the adapter open
/// and only puts the engine on it.
#[cfg(windows)]
pub struct AdapterOpen {
    pub adapter: Adapter,
    pub engine: u64,
    pub mode: Mode,
    /// The drive's change stamp when this was planned ([`Drive::open_ahead`]).
    pub stamp: u64,
}

#[cfg(windows)]
impl AdapterOpen {
    /// Opens it (slow: the kernel's cmdlets, each bounded) unless the drive changed since the plan or `proceed` says
    /// no ([`Drive::open_ahead`]). While it runs it holds the drive, so an in-lock path that reaches the drive waits
    /// for it with the backend held: only in a race, since the normal path reads the snapshot.
    pub fn run(&self, proceed: impl FnOnce() -> bool) -> Result<bool, FaultCode> {
        self.adapter
            .drive()
            .open_ahead(self.stamp, self.engine, self.mode, proceed)
    }
}

#[cfg(test)]
mod tests {
    use super::super::mesh::SavedNetwork;
    use super::*;

    type Log = Arc<Mutex<Vec<String>>>;

    /// Records what it is asked and fails the steps it is told to.
    #[derive(Clone, Default)]
    struct Fake {
        log: Log,
        fail: Arc<Mutex<Vec<&'static str>>>,
        /// A step that fails once, after this many calls of it have worked.
        fail_after: Arc<Mutex<Option<(&'static str, usize)>>>,
        /// The code the device open fails with (default: `AdapterUnavailable`).
        open_code: Arc<Mutex<Option<FaultCode>>>,
        search: Arc<Mutex<Option<String>>>,
        overlapping: Arc<Mutex<Vec<String>>>,
        /// What the host finds the machine's routes shadow when asked.
        shadowed: Arc<Mutex<Vec<String>>>,
        /// What the host reports as found by the last look.
        found: Arc<Mutex<Vec<String>>>,
        /// The scopes the drive blocked itself.
        blocked: Arc<Mutex<Vec<MeshScope>>>,
        /// What the host says of the routes it left out (the other adapter and its range).
        notes: Arc<Mutex<Vec<OverlapNote>>>,
    }

    impl Fake {
        fn note(&self, call: &str) {
            self.log.lock().unwrap().push(call.to_string());
        }

        fn step(&self, call: &'static str, code: FaultCode) -> Result<(), FaultCode> {
            self.note(call);
            let mut after = self.fail_after.lock().unwrap();
            let mut fire = false;
            if let Some((name, worked)) = after.as_mut() {
                if *name == call {
                    if *worked == 0 {
                        fire = true;
                    } else {
                        *worked -= 1;
                    }
                }
            }
            if fire {
                *after = None;
                return Err(code);
            }
            drop(after);
            if self.fail.lock().unwrap().contains(&call) {
                Err(code)
            } else {
                Ok(())
            }
        }

        fn calls(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }

    impl AdapterHost for Fake {
        fn open(&mut self, _: u64) -> Result<(), FaultCode> {
            let code = (*self.open_code.lock().unwrap()).unwrap_or(FaultCode::AdapterUnavailable);
            self.step("open", code)
        }
        fn apply_firewall(&mut self) -> Result<(), FaultCode> {
            self.step("firewall", FaultCode::FirewallFailed)
        }
        fn set_routes(&mut self, routes: &[IpNet]) -> Result<(), FaultCode> {
            self.note(&format!("routes {}", routes.len()));
            self.step("routes", FaultCode::RouteFailed)
        }
        fn set_dns(&mut self, _: &[IpAddr], suffixes: &[String]) -> Result<(), FaultCode> {
            self.note(&format!("dns {}", suffixes.len()));
            self.step("dns", FaultCode::DnsFailed)
        }
        fn close(&mut self, _: u64) {
            self.note("close");
        }
        fn block_scope(&mut self, _: &MeshScope) -> Result<(), FaultCode> {
            self.step("block", FaultCode::BlockFailed)
        }
        fn unblock_scope(&mut self) -> Result<(), FaultCode> {
            self.step("unblock", FaultCode::BlockFailed)
        }
    }

    impl DriveHost for Fake {
        fn set_search(&self, search: Option<String>) {
            *self.search.lock().unwrap() = search;
        }
        fn report(&self) -> HostReport {
            HostReport {
                overlapping: self.overlapping.lock().unwrap().clone(),
                shadowed: self.found.lock().unwrap().clone(),
                split_dns_unavailable: false,
                detail: None,
                overlap_notes: self.notes.lock().unwrap().clone(),
            }
        }
        fn check_shadowed(&self) {
            self.note("check");
            *self.found.lock().unwrap() = self.shadowed.lock().unwrap().clone();
        }
        fn block(&self, scope: &MeshScope) -> Result<(), FaultCode> {
            self.blocked.lock().unwrap().push(scope.clone());
            self.step("extra.block", FaultCode::BlockFailed)
        }
        fn unblock(&self) -> Result<(), FaultCode> {
            self.step("extra.unblock", FaultCode::BlockFailed)
        }
    }

    fn desired(routes: &[&str], suffix: &str) -> Desired {
        let plan = Plan {
            namespaces: vec![format!(".{suffix}")],
            servers: vec!["192.0.2.53".to_string()],
            search: Some(suffix.to_string()),
        };
        let routes: Vec<String> = routes.iter().map(ToString::to_string).collect();
        desired_of(&routes, Some(&plan))
    }

    fn drive(fake: &Fake, existing: Option<MeshScope>) -> (Drive<Fake>, SharedSnapshot) {
        let snapshot = SharedSnapshot::default();
        (
            Drive::new(fake.clone(), existing, snapshot.clone()),
            snapshot,
        )
    }

    fn scope_of(range: &str) -> MeshScope {
        MeshScope {
            ranges: vec![IpNet::parse(range).unwrap()],
            suffixes: Vec::new(),
        }
    }

    #[test]
    fn the_desired_state_names_the_routes_the_servers_as_hosts_and_the_suffixes_in_its_scope() {
        let wanted = desired(&["192.0.2.0/24", "2001:db8::/32"], "mesh.example");
        assert_eq!(wanted.plan.routes.len(), 2);
        assert_eq!(
            wanted.plan.dns_servers,
            ["192.0.2.53".parse::<IpAddr>().unwrap()]
        );
        assert_eq!(wanted.plan.dns_suffixes, ["mesh.example"]);
        assert_eq!(wanted.search.as_deref(), Some("mesh.example"));
        assert!(wanted
            .scope
            .ranges
            .contains(&IpNet::host("192.0.2.53".parse().unwrap())));
        // What it carries is what its scope allows, or the controller would refuse it.
        assert!(wanted.plan.validate(&wanted.scope).is_ok());
        assert_eq!(desired_of(&[], None), Desired::default());
        // A route that does not read is left out, not guessed.
        assert!(desired_of(&["not a route".to_string()], None)
            .plan
            .routes
            .is_empty());
    }

    #[test]
    fn a_start_opens_guards_routes_and_names_in_that_order_and_publishes_the_mode() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::LocalProxyMesh).unwrap();
        assert_eq!(
            fake.calls(),
            ["open", "firewall", "routes 0", "routes", "dns 0", "dns"]
        );
        let seen = read(&snapshot);
        assert_eq!(seen.mode, Some(Mode::LocalProxyMesh));
        assert_eq!(seen.fault, None);
        assert!(!seen.blocked);
    }

    #[test]
    fn a_start_that_fails_reports_the_fixed_code_and_blocks_the_scope_it_knows() {
        let fake = Fake::default();
        fake.fail.lock().unwrap().push("routes");
        let (mut drive, snapshot) = drive(&fake, Some(scope_of("192.0.2.0/24")));
        assert_eq!(drive.start(1, Mode::MeshOnly), Err(FaultCode::RouteFailed));
        let seen = read(&snapshot);
        assert_eq!(seen.fault, Some(FaultCode::RouteFailed));
        assert!(seen.blocked, "the block of before stays");
        assert!(drive.failed());
        assert!(!fake.calls().contains(&"unblock".to_string()));
    }

    #[test]
    fn a_failed_block_after_a_refused_open_shows_the_root_cause_and_still_fails() {
        let fake = Fake::default();
        *fake.open_code.lock().unwrap() = Some(FaultCode::PermissionDenied);
        fake.fail.lock().unwrap().extend(["open", "block"]);
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap_err();
        let seen = read(&snapshot);
        assert_eq!(seen.fault, Some(FaultCode::PermissionDenied));
        assert!(seen.failed);
        assert!(!seen.blocked, "the block could not be set");
    }

    #[test]
    fn a_failed_unblock_on_shutdown_keeps_the_block_fault_as_its_own_cause() {
        let fake = Fake::default();
        fake.fail.lock().unwrap().push("unblock");
        let (mut drive, snapshot) = drive(&fake, Some(scope_of("192.0.2.0/24")));
        assert_eq!(drive.shutdown(), Err(FaultCode::BlockFailed));
        let seen = read(&snapshot);
        assert_eq!(seen.fault, Some(FaultCode::BlockFailed));
        assert!(seen.failed);
        assert!(seen.blocked, "the block stays");
    }

    #[test]
    fn a_block_left_by_a_crash_is_lifted_only_after_its_ranges_are_routed() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, Some(scope_of("192.0.2.0/24")));
        assert!(read(&snapshot).blocked, "adopted before anything runs");
        drive.start(1, Mode::MeshOnly).unwrap();
        let calls = fake.calls();
        let routes = calls.iter().position(|call| call == "routes").unwrap();
        let unblock = calls.iter().position(|call| call == "unblock").unwrap();
        assert!(routes < unblock, "{calls:?}");
        assert!(
            calls.contains(&"routes 1".to_string()),
            "the leftover's range is the first plan"
        );
        assert!(!read(&snapshot).blocked);
    }

    #[test]
    fn an_unchanged_plan_is_not_applied_again_and_a_changed_one_is() {
        let fake = Fake::default();
        let (mut drive, _) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let now = Instant::now();
        let first = desired(&["192.0.2.0/24"], "mesh.example");
        assert_eq!(drive.apply(1, &first, now), Ok(true));
        let calls = fake.calls().len();
        assert_eq!(
            drive.apply(1, &first, now + Duration::from_secs(2)),
            Ok(false)
        );
        assert_eq!(
            fake.calls().len(),
            calls,
            "nothing is done every two seconds"
        );
        let wider = desired(&["192.0.2.0/24", "198.51.100.0/24"], "mesh.example");
        assert_eq!(
            drive.apply(1, &wider, now + Duration::from_secs(4)),
            Ok(true)
        );
        assert_eq!(fake.search.lock().unwrap().as_deref(), Some("mesh.example"));
    }

    #[test]
    fn an_update_for_an_engine_that_is_gone_is_dropped() {
        let fake = Fake::default();
        let (mut drive, _) = drive(&fake, None);
        drive.start(2, Mode::MeshOnly).unwrap();
        let calls = fake.calls().len();
        let stale = desired(&["192.0.2.0/24"], "mesh.example");
        assert_eq!(drive.apply(1, &stale, Instant::now()), Ok(false));
        assert_eq!(fake.calls().len(), calls);
    }

    #[test]
    fn a_failed_update_is_reported_once_and_kept_for_the_page() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let now = Instant::now();
        let first = desired(&["192.0.2.0/24"], "mesh.example");
        drive.apply(1, &first, now).unwrap();
        fake.fail.lock().unwrap().push("dns");
        let wider = desired(&["192.0.2.0/24", "198.51.100.0/24"], "mesh.example");
        let at = now + Duration::from_secs(2);
        assert_eq!(
            drive.apply(1, &wider, at),
            Err(UpdateError::Host(FaultCode::DnsFailed))
        );
        assert_eq!(read(&snapshot).fault, Some(FaultCode::DnsFailed));
        // The wait is not over: nothing is tried, nothing reported.
        let calls = fake.calls().len();
        assert_eq!(
            drive.apply(1, &wider, at + Duration::from_secs(1)),
            Ok(false)
        );
        assert_eq!(fake.calls().len(), calls);
        // The plan before could not be restored either: the adapter failed, its block stands, and the engine is to be
        // started again on a new one.
        assert!(drive.failed());
        assert!(read(&snapshot).blocked);
    }

    #[test]
    fn a_change_the_controller_took_back_blocks_its_ranges_until_one_works() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let now = Instant::now();
        let wanted = desired(&["192.0.2.0/24"], "mesh.example");
        // Only the new routes fail: the empty plan before is restored, the adapter stays up.
        // The first call fails, the restore of the plan before works.
        fake.fail_after.lock().unwrap().replace(("routes", 0));
        assert_eq!(
            drive.apply(1, &wanted, now),
            Err(UpdateError::Host(FaultCode::RouteFailed))
        );
        assert!(!drive.failed(), "the adapter stays up");
        let seen = read(&snapshot);
        assert!(seen.blocked, "the ranges that are not carried are blocked");
        assert_eq!(seen.fault, Some(FaultCode::RouteFailed));
        assert!(fake.calls().contains(&"extra.block".to_string()));
        // The controller's own rollback is to the empty plan, which routes none of the candidate's ranges: the drive's
        // block names them (the client-side guard of docs/compat-register.md).
        let blocked = fake.blocked.lock().unwrap().clone();
        let range = IpNet::parse("192.0.2.0/24").unwrap();
        assert!(
            blocked.iter().any(|scope| scope.ranges.contains(&range)),
            "{blocked:?}"
        );
        // The next try works: the block goes and so does the fault.
        assert_eq!(
            drive.apply(1, &wanted, now + Duration::from_secs(120)),
            Ok(true)
        );
        assert!(fake.calls().contains(&"extra.unblock".to_string()));
        let seen = read(&snapshot);
        assert!(!seen.blocked);
        assert_eq!(seen.fault, None);
    }

    #[test]
    fn a_route_left_out_for_overlap_makes_the_same_plan_apply_again_after_the_wait() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let now = Instant::now();
        let wanted = desired(&["192.0.2.0/24"], "mesh.example");
        // The host leaves the route out while it is applied (the report is published by an apply, not by a no-op).
        *fake.overlapping.lock().unwrap() = vec!["192.0.2.0/24".to_string()];
        drive.apply(1, &wanted, now).unwrap();
        assert_eq!(read(&snapshot).overlapping, ["192.0.2.0/24"]);
        assert_eq!(
            drive.apply(1, &wanted, now + Duration::from_secs(2)),
            Ok(false)
        );
        assert_eq!(drive.apply(1, &wanted, now + RECHECK), Ok(true));
    }

    #[test]
    fn what_the_page_says_of_a_route_left_out_comes_with_the_snapshot_and_goes_with_the_route() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let now = Instant::now();
        let note = OverlapNote {
            route: "192.0.2.0/24".to_string(),
            kind: "route".to_string(),
            interface: "Example".to_string(),
            prefix: "192.0.2.0/25".to_string(),
        };
        *fake.overlapping.lock().unwrap() = vec!["192.0.2.0/24".to_string()];
        *fake.notes.lock().unwrap() = vec![note.clone()];
        drive
            .apply(1, &desired(&["192.0.2.0/24"], "mesh.example"), now)
            .unwrap();
        assert_eq!(read(&snapshot).overlap_notes, [note]);
        // The other adapter went: the next change publishes none.
        *fake.overlapping.lock().unwrap() = Vec::new();
        fake.notes.lock().unwrap().clear();
        drive
            .apply(
                1,
                &desired(&["198.51.100.0/24"], "mesh.example"),
                now + Duration::from_secs(1),
            )
            .unwrap();
        assert!(read(&snapshot).overlap_notes.is_empty());
    }

    #[test]
    fn a_route_the_machine_gains_later_is_looked_for_after_the_wait_and_is_reported() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let count = |call: &str| fake.calls().iter().filter(|seen| *seen == call).count();
        let now = Instant::now();
        let wanted = desired(&["192.0.2.0/24"], "mesh.example");
        drive.apply(1, &wanted, now).unwrap();
        // A VPN comes up and routes inside our range; the wait is not over, so nothing is looked at yet.
        *fake.shadowed.lock().unwrap() = vec!["192.0.2.0/24".to_string()];
        let soon = now + Duration::from_secs(2);
        assert_eq!(drive.apply(1, &wanted, soon), Ok(false));
        assert_eq!(count("check"), 0);
        assert!(read(&snapshot).overlapping.is_empty());
        // The wait is over: the same plan is not applied again, the routes are only looked at, and it is reported.
        let applied = count("routes");
        assert_eq!(drive.apply(1, &wanted, now + RECHECK), Ok(false));
        assert_eq!(count("check"), 1);
        assert_eq!(count("routes"), applied);
        assert_eq!(read(&snapshot).overlapping, ["192.0.2.0/24"]);
        // Not looked at again before the next wait is over; when the machine's route goes, so does the report.
        fake.shadowed.lock().unwrap().clear();
        let later = now + RECHECK + Duration::from_secs(2);
        drive.apply(1, &wanted, later).unwrap();
        assert_eq!(count("check"), 1);
        drive.apply(1, &wanted, now + RECHECK * 2).unwrap();
        assert_eq!(count("check"), 2);
        assert!(read(&snapshot).overlapping.is_empty());
    }

    #[test]
    fn the_saved_scope_is_the_range_of_each_joined_networks_address() {
        let saved = |name: &str, joined: bool, address: serde_json::Value| SavedNetwork {
            name: name.to_string(),
            joined,
            config: serde_json::json!({ "node": { "address": address } }),
        };
        let scope = saved_scope(&[
            saved("a", true, serde_json::json!("192.0.2.5/24")),
            saved("b", true, serde_json::json!("192.0.2.77/24")),
            saved("off", false, serde_json::json!("198.51.100.1/24")),
            saved("odd", true, serde_json::json!("nonsense")),
            saved("none", true, serde_json::Value::Null),
        ]);
        let range = IpNet::parse("192.0.2.0/24").unwrap();
        assert_eq!(scope.ranges, [range]);
        assert_eq!(saved_scope(&[]), MeshScope::default());
    }

    #[test]
    fn leaving_the_mesh_shuts_the_adapter_down_and_lifts_the_block() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, Some(scope_of("192.0.2.0/24")));
        drive.shutdown().unwrap();
        assert!(fake.calls().contains(&"unblock".to_string()));
        assert!(!read(&snapshot).blocked);
        assert_eq!(read(&snapshot).fault, None);
    }

    #[test]
    fn releasing_the_adapter_keeps_a_block_and_the_tun_takes_it_over_in_two_steps() {
        let fake = Fake::default();
        fake.fail.lock().unwrap().push("routes");
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap_err();
        assert!(read(&snapshot).blocked);
        fake.fail.lock().unwrap().clear();
        drive.release().unwrap();
        assert!(read(&snapshot).blocked, "a block outlasts the adapter");
        drive.begin_tun().unwrap();
        assert_eq!(read(&snapshot).mode, Some(Mode::Tun));
        assert!(read(&snapshot).blocked, "kept until the TUN has its routes");
        drive.tun_took_over().unwrap();
        assert!(!read(&snapshot).blocked);
    }

    #[test]
    fn the_proxy_coming_and_going_changes_the_mode_and_keeps_the_adapter() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        drive.start(1, Mode::MeshOnly).unwrap();
        let opened = fake.calls().iter().filter(|call| *call == "open").count();
        drive.set_mode(Mode::LocalProxyMesh).unwrap();
        assert_eq!(read(&snapshot).mode, Some(Mode::LocalProxyMesh));
        drive.set_mode(Mode::MeshOnly).unwrap();
        let reopened = fake.calls().iter().filter(|call| *call == "open").count();
        assert_eq!(opened, reopened, "the same adapter serves both");
    }

    /// The planned opening runs under the drive's hold; `stamp` is what the snapshot said at the plan.
    fn planned(snapshot: &SharedSnapshot) -> u64 {
        read(snapshot).stamp
    }

    #[test]
    fn an_opening_planned_before_a_tun_takeover_opens_nothing() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        let stamp = planned(&snapshot);
        drive.begin_tun().unwrap();
        let before = fake.calls();
        assert_eq!(
            drive.open_ahead(stamp, 1, Mode::MeshOnly, || true),
            Ok(false)
        );
        assert_eq!(fake.calls(), before, "no device, rules, routes or names");
        assert_eq!(drive.mode(), Mode::Tun);
        assert_eq!(read(&snapshot).mode, Some(Mode::Tun));
    }

    #[test]
    fn an_opening_planned_before_a_start_does_not_roll_the_engine_back() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        let stamp = planned(&snapshot);
        // Another settle started the engine (generation 2) on the adapter it opened.
        drive.start(2, Mode::MeshOnly).unwrap();
        let wanted = desired(&["192.0.2.0/24"], "mesh.example");
        drive.apply(2, &wanted, Instant::now()).unwrap();
        let before = fake.calls();
        assert_eq!(
            drive.open_ahead(stamp, 1, Mode::MeshOnly, || true),
            Ok(false)
        );
        assert_eq!(fake.calls(), before, "no routes or names emptied");
        // The running engine's updates are still taken: the drive still serves generation 2.
        let again = drive.apply(2, &wanted, Instant::now());
        assert_eq!(again, Ok(false), "the same plan: nothing to do");
        assert_eq!(drive.engine, 2);
        assert!(drive.applied.is_some());
    }

    #[test]
    fn an_opening_planned_before_a_shutdown_opens_nothing() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        let stamp = planned(&snapshot);
        drive.shutdown().unwrap();
        let before = fake.calls();
        assert_eq!(
            drive.open_ahead(stamp, 1, Mode::MeshOnly, || true),
            Ok(false)
        );
        assert_eq!(fake.calls(), before);
        assert!(!fake.calls().contains(&"open".to_string()));
    }

    #[test]
    fn an_opening_that_is_not_to_proceed_or_finds_the_adapter_open_does_nothing() {
        let fake = Fake::default();
        let (mut drive, snapshot) = drive(&fake, None);
        let stamp = planned(&snapshot);
        // The service is stopping or a connect is in flight: read under the drive's hold.
        assert_eq!(
            drive.open_ahead(stamp, 1, Mode::MeshOnly, || false),
            Ok(false)
        );
        assert!(fake.calls().is_empty());
        // Nothing moved: it opens, and the change is stamped.
        assert_eq!(
            drive.open_ahead(stamp, 1, Mode::MeshOnly, || true),
            Ok(true)
        );
        assert!(fake.calls().contains(&"open".to_string()));
        assert_ne!(planned(&snapshot), stamp);
        // A second opening planned from the same stamp finds it moved; one planned now finds it open already.
        let opened = fake.calls();
        assert_eq!(
            drive.open_ahead(stamp, 1, Mode::MeshOnly, || true),
            Ok(false)
        );
        assert_eq!(
            drive.open_ahead(planned(&snapshot), 1, Mode::MeshOnly, || true),
            Ok(false)
        );
        assert_eq!(fake.calls(), opened);
    }
}
