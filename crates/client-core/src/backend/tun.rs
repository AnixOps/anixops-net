//! Android and Linux desktop TUN mode: the engine carries a TUN interface, the same packet path as the iOS
//! Network Extension (`EmbeddedRuntime`: IP packets in, IP packets out), with the userspace TCP/IP stack in
//! process.
//!
//! On Android the VpnService (apps/android-native) hands over the descriptor once the user allows the VPN, and the
//! app's own sockets are left out of the VPN. On Linux the polkit helper ([`super::tun_helper`]) creates the
//! device and hands it over, and the engine's sockets are bound to the physical interface. Either way
//! [`attach`] keeps the descriptor across engine restarts (a node switch starts a new runtime on the same
//! interface), and [`detach`] closes it when the client disconnects.
//!
//! On the Linux desktop the mesh alone (组网 while the proxy is off) runs on a device of its own that the engine owns
//! ([`TunEngine::start_on_device`], on a device that [`super::mesh_adapter_linux`] makes in the daemon, which runs as root): it is not the kept
//! descriptor, so the proxy and its TUN mode never see it, and closing it when the engine stops removes the device with
//! its routes.
//!
//! A descriptor attached while a runtime runs replaces the kept one under it: Android's VPN gets a new interface,
//! and with it a new descriptor, each time its routes change (the mesh alone, `TunnelInterface::mesh`), and the
//! mesh keeps running across that.

use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::{self, JoinHandle};

use engine_embedded::tunnel::PacketWriter;
use engine_embedded::EmbeddedRuntime;

use super::engine::{read_engine, write_engine};

/// How long routes left out for overlapping the machine's own are left alone before they are looked at again; the
/// routes on the device are checked against the machine's own at the same pace.
#[cfg(target_os = "linux")]
const OVERLAP_RECHECK: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a read waits before it looks at the stop flag again.
const POLL_MS: i32 = 250;
/// Larger than any MTU the interface is given.
const READ_BUFFER: usize = 65_535;
/// How long a failed read waits for the replacement interface before it reads again.
const REPLACE_WAIT_MS: u64 = 20;

/// The kept descriptor, shared with the runtime's reader and writer.
struct Descriptor {
    fd: AtomicI32,
    /// Held to read or write the descriptor, and exclusively to replace or close it, so no packet goes to a
    /// descriptor already closed (whose number the system may have given to another file).
    gate: RwLock<()>,
    /// Set when a read fails: the VPN was taken away (another VPN, or the system settings).
    dead: AtomicBool,
    /// A new interface is on its way ([`expect_replacement`]): a failed read waits for it instead of ending.
    replacing: AtomicBool,
}

impl Descriptor {
    fn new(fd: RawFd) -> Arc<Self> {
        Arc::new(Self {
            fd: AtomicI32::new(fd),
            gate: RwLock::new(()),
            dead: AtomicBool::new(false),
            replacing: AtomicBool::new(false),
        })
    }

    fn read_gate(&self) -> std::sync::RwLockReadGuard<'_, ()> {
        self.gate.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_gate(&self) -> std::sync::RwLockWriteGuard<'_, ()> {
        self.gate.write().unwrap_or_else(PoisonError::into_inner)
    }
}

static TUN: Mutex<Option<Arc<Descriptor>>> = Mutex::new(None);

fn tun() -> MutexGuard<'static, Option<Arc<Descriptor>>> {
    TUN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the VPN's descriptor. One kept before is closed; a runtime running on it goes on with the new one.
pub fn attach(fd: RawFd) {
    let mut kept = tun();
    match kept.as_ref() {
        Some(descriptor) => {
            let _gate = descriptor.write_gate();
            let previous = descriptor.fd.swap(fd, Ordering::AcqRel);
            descriptor.dead.store(false, Ordering::Release);
            descriptor.replacing.store(false, Ordering::Release);
            close(previous);
        }
        None => {
            *kept = Some(Descriptor::new(fd));
        }
    }
}

/// A new interface replaces the kept one shortly ([`attach`]); until then, or [`replacement_failed`], the runtime
/// waits for it when the old one goes down.
pub fn expect_replacement() {
    if let Some(descriptor) = tun().as_ref() {
        descriptor.replacing.store(true, Ordering::Release);
    }
}

/// The new interface did not come: a failed read ends the runtime again.
pub fn replacement_failed() {
    if let Some(descriptor) = tun().as_ref() {
        descriptor.replacing.store(false, Ordering::Release);
    }
}

/// Whether a live descriptor is kept.
pub fn attached() -> bool {
    tun()
        .as_ref()
        .is_some_and(|descriptor| !descriptor.dead.load(Ordering::Acquire))
}

/// Closes the kept descriptor, which takes the VPN interface down. Call only while no runtime runs.
pub fn detach() {
    if let Some(descriptor) = tun().take() {
        let _gate = descriptor.write_gate();
        close(descriptor.fd.load(Ordering::Acquire));
    }
}

fn close(fd: RawFd) {
    // SAFETY: the descriptor came from the VpnService and is closed once, here.
    unsafe { libc::close(fd) };
}

/// Writes the engine's outgoing packets to the interface, one packet per write.
struct TunWriter(Arc<Descriptor>);

impl PacketWriter for TunWriter {
    fn write(&self, packet: &[u8]) {
        let _gate = self.0.read_gate();
        let fd = self.0.fd.load(Ordering::Acquire);
        // SAFETY: `packet` is valid for its length; the gate keeps the descriptor open for the write.
        // A full interface queue drops the packet, as a congested link would.
        unsafe { libc::write(fd, packet.as_ptr().cast(), packet.len()) };
    }
}

/// One runtime on the kept descriptor, with the thread that feeds it the packets read from the interface.
pub struct TunEngine {
    runtime: Arc<RwLock<EmbeddedRuntime>>,
    stop: Arc<AtomicBool>,
    descriptor: Arc<Descriptor>,
    reader: Option<JoinHandle<()>>,
    /// The device of the mesh alone (Linux), which this engine made and closes when it stops; `None` on the kept one.
    #[cfg(target_os = "linux")]
    own: Option<OwnDevice>,
}

/// The device the engine for the mesh alone made: its name and index, and what is settled about its routes.
#[cfg(target_os = "linux")]
struct OwnDevice {
    name: String,
    index: u32,
    ipv6: bool,
    /// Put on the device.
    routes: Vec<String>,
    /// Left out because they equal or overlap a route the machine already has.
    overlapping: Vec<String>,
    /// Left out because the device has no IPv6.
    no_ipv6: Vec<String>,
    /// On the device, but the machine has gained a route of its own that equals one of them or lies inside it (a VPN
    /// that came up later). Ours stays (metric 2000, so the machine's wins for what it covers) and is reported as an
    /// overlap; a wider route of the machine's does not shadow ours (the narrower one wins) and is not reported.
    shadowed: Vec<String>,
    /// When a job last decided what overlaps.
    checked: Option<std::time::Instant>,
    /// The engine's claim on the socket protector, released with the device.
    binding: super::mesh_sockets::Binding,
}

#[cfg(target_os = "linux")]
impl OwnDevice {
    fn settled(&self) -> Vec<String> {
        self.routes
            .iter()
            .chain(&self.overlapping)
            .chain(&self.no_ipv6)
            .cloned()
            .collect()
    }

    /// The job that makes the routes on the device `desired`; `None` when they are settled. The routes left out for
    /// overlap are tried again once [`OVERLAP_RECHECK`] has passed since a job last decided.
    fn plan(
        &mut self,
        desired: &[String],
        now: std::time::Instant,
    ) -> Option<super::mesh_device::RouteJob> {
        // What is left out or reported for a route that is no longer wanted goes with it, with no job: the page would
        // otherwise keep naming a network that is gone.
        self.overlapping.retain(|route| desired.contains(route));
        self.no_ipv6.retain(|route| desired.contains(route));
        self.shadowed.retain(|route| desired.contains(route));
        let (mut add, _) = super::mesh_device::route_changes(&self.settled(), desired);
        let remove: Vec<String> = self
            .routes
            .iter()
            .filter(|route| !desired.contains(route))
            .cloned()
            .collect();
        // The route that stood in the way may be gone (a network left, a cable pulled): the ones left out are tried
        // again. And one may have come since the routes went on: the ones on the device are looked at again too,
        // and only reported (`shadowed`), never taken off.
        let due = self
            .checked
            .is_none_or(|at| now.duration_since(at) >= OVERLAP_RECHECK);
        let mut check = Vec::new();
        if due {
            for route in &self.overlapping {
                if desired.contains(route) && !add.contains(route) {
                    add.push(route.clone());
                }
            }
            check = self
                .routes
                .iter()
                .filter(|route| desired.contains(route))
                .cloned()
                .collect();
        }
        if add.is_empty() && remove.is_empty() && check.is_empty() {
            return None;
        }
        Some(super::mesh_device::RouteJob {
            name: self.name.clone(),
            index: self.index,
            ipv6: self.ipv6,
            desired: desired.to_vec(),
            add,
            remove,
            check,
        })
    }

    /// Records what a job did. A job for a device that is not this one any more (the engine was started again under the
    /// same name meanwhile) is not recorded. What the job tried is decided anew: left out again, put on, or (an add that
    /// failed) neither, so the next plan has it again.
    fn record(
        &mut self,
        job: &super::mesh_device::RouteJob,
        outcome: &super::mesh_device::RouteOutcome,
        now: std::time::Instant,
    ) {
        if self.name != job.name || self.index != job.index {
            return;
        }
        for route in &outcome.added {
            if !self.routes.contains(route) {
                self.routes.push(route.clone());
            }
        }
        self.routes.retain(|route| !outcome.removed.contains(route));
        if outcome.checked {
            self.shadowed = outcome.shadowed.clone();
        }
        self.shadowed.retain(|route| self.routes.contains(route));
        self.overlapping.retain(|route| !job.add.contains(route));
        self.checked = Some(now);
        self.overlapping.retain(|route| job.desired.contains(route));
        self.no_ipv6.retain(|route| job.desired.contains(route));
        for route in &outcome.overlapping {
            if !self.overlapping.contains(route) {
                self.overlapping.push(route.clone());
            }
        }
        for route in &outcome.no_ipv6 {
            if !self.no_ipv6.contains(route) {
                self.no_ipv6.push(route.clone());
            }
        }
    }
}

/// Why the device or its engine did not start: `code` is the failure the 组网 page words (`permission_denied`, else
/// `other`), from the system's error code; `message` goes to the log and to the caller.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunStartError {
    pub code: &'static str,
    pub message: String,
}

impl TunEngine {
    pub fn start(envelope: &str) -> Result<Self, String> {
        let descriptor = tun()
            .as_ref()
            .filter(|descriptor| !descriptor.dead.load(Ordering::Acquire))
            .cloned()
            .ok_or_else(|| {
                crate::refusal::coded("error.vpn_off", "the VPN is not on; connect again")
            })?;
        Self::run_on(envelope, descriptor)
    }

    /// Starts `envelope` on `descriptor`, with the thread that reads the interface.
    fn run_on(envelope: &str, descriptor: Arc<Descriptor>) -> Result<Self, String> {
        let mut runtime = EmbeddedRuntime::from_json(envelope.as_bytes())
            .map_err(|error| error.message.to_string())?;
        runtime
            .start(TunWriter(descriptor.clone()))
            .map_err(|error| error.message.to_string())?;
        let runtime = Arc::new(RwLock::new(runtime));
        let stop = Arc::new(AtomicBool::new(false));
        let reader = {
            let (runtime, stop, descriptor) = (runtime.clone(), stop.clone(), descriptor.clone());
            thread::Builder::new()
                .name("tun-read".into())
                .spawn(move || read_loop(&descriptor, &runtime, &stop))
                .map_err(|error| format!("the VPN reader could not start: {error}"))?
        };
        Ok(Self {
            runtime,
            stop,
            descriptor,
            reader: Some(reader),
            #[cfg(target_os = "linux")]
            own: None,
        })
    }

    /// The Linux desktop's engine for the mesh alone, on `device`, which the adapter's host made (it routes nothing until
    /// the adapter's controller names the routes): binds the engine's sockets to the machine's default route and starts
    /// `envelope` on it. The engine owns the descriptor from here: the device goes when the engine stops, or with the
    /// process. A start that fails closes it.
    #[cfg(target_os = "linux")]
    pub fn start_on_device(
        envelope: &str,
        device: super::mesh_device::Device,
        beside_proxy: bool,
    ) -> Result<Self, TunStartError> {
        let descriptor = Descriptor::new(device.fd);
        // Beside a local proxy the engine installs no protector ([`super::mesh_sockets`]).
        let binding =
            super::mesh_sockets::Binding::new(super::mesh_device::socket_protector(), beside_proxy);
        match Self::run_on(envelope, descriptor.clone()) {
            Ok(mut engine) => {
                engine.own = Some(OwnDevice {
                    name: device.name,
                    index: device.index,
                    ipv6: device.ipv6,
                    routes: Vec::new(),
                    overlapping: Vec::new(),
                    no_ipv6: Vec::new(),
                    shadowed: Vec::new(),
                    checked: None,
                    binding,
                });
                Ok(engine)
            }
            Err(message) => {
                drop(binding);
                let _gate = descriptor.write_gate();
                close(descriptor.fd.load(Ordering::Acquire));
                Err(TunStartError {
                    code: "other",
                    message,
                })
            }
        }
    }

    /// A local proxy came or went beside the running engine: its socket protector goes or comes back
    /// ([`super::mesh_sockets::Binding::set_beside_proxy`]).
    #[cfg(target_os = "linux")]
    pub fn set_beside_proxy(&mut self, beside_proxy: bool) {
        if let Some(own) = self.own.as_mut() {
            own.binding.set_beside_proxy(beside_proxy);
        }
    }

    /// The device's name and index while this engine owns one.
    #[cfg(target_os = "linux")]
    pub fn interface_name(&self) -> Option<(String, u32)> {
        self.own.as_ref().map(|own| (own.name.clone(), own.index))
    }

    /// The routes settled on the device: put on it, or left out for a reason that stands (overlap, no IPv6). What the
    /// engine wants is compared with this, so that a route left out is not tried again every two seconds.
    #[cfg(target_os = "linux")]
    pub fn routes(&self) -> Vec<String> {
        self.own
            .as_ref()
            .map(OwnDevice::settled)
            .unwrap_or_default()
    }

    /// The routes left out because they equal or overlap one the machine already has, and the ones on the device that
    /// a route the machine gained later equals or lies inside.
    #[cfg(target_os = "linux")]
    pub fn overlapping_routes(&self) -> Vec<String> {
        self.own
            .as_ref()
            .map(Self::overlap_report)
            .unwrap_or_default()
    }

    #[cfg(target_os = "linux")]
    fn overlap_report(own: &OwnDevice) -> Vec<String> {
        let mut all = own.overlapping.clone();
        all.extend(own.shadowed.iter().cloned());
        all
    }

    /// What it takes to make the routes on the device `desired` (CIDR text, normal form), worked out here with nothing
    /// done: `None` when they are settled. The caller runs the job outside whatever holds this engine
    /// ([`super::mesh_device::RouteJob::run`]) and records it ([`TunEngine::record_routes`]).
    #[cfg(target_os = "linux")]
    pub fn plan_routes(
        &mut self,
        desired: &[String],
        now: std::time::Instant,
    ) -> Option<super::mesh_device::RouteJob> {
        self.own.as_mut()?.plan(desired, now)
    }

    /// Records what a job did ([`OwnDevice::record`]).
    #[cfg(target_os = "linux")]
    pub fn record_routes(
        &mut self,
        job: &super::mesh_device::RouteJob,
        outcome: &super::mesh_device::RouteOutcome,
    ) {
        if let Some(own) = self.own.as_mut() {
            own.record(job, outcome, std::time::Instant::now());
        }
    }

    /// Stops the reader and the runtime; the descriptor stays open for the next runtime, unless the engine made the
    /// device itself (the mesh alone): that one is closed, which removes the device and its routes.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // After the reader ended, so that no packet waits behind this; a probe in flight ends first.
        write_engine(&self.runtime).stop();
        #[cfg(target_os = "linux")]
        if self.own.take().is_some() {
            // Dropping the device's state released the engine's own socket protector, and only that one.
            let _gate = self.descriptor.write_gate();
            close(self.descriptor.fd.load(Ordering::Acquire));
        }
    }

    pub fn is_running(&self) -> bool {
        // A reader that ended stays ended, also once a new descriptor clears `dead`.
        self.reader
            .as_ref()
            .is_some_and(|reader| !reader.is_finished())
            && !self.descriptor.dead.load(Ordering::Acquire)
    }

    pub fn control_json(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        read_engine(&self.runtime)
            .control_json(request)
            .map_err(|error| error.message.to_string())
    }

    /// The runtime, for a request made without whatever holds this engine.
    pub(super) fn runtime(&self) -> Arc<RwLock<EmbeddedRuntime>> {
        self.runtime.clone()
    }
}

impl Drop for TunEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn read_loop(descriptor: &Descriptor, runtime: &RwLock<EmbeddedRuntime>, stop: &AtomicBool) {
    let mut buffer = vec![0u8; READ_BUFFER];
    while !stop.load(Ordering::Acquire) {
        match read_once(descriptor, &mut buffer) {
            Read::Packet(length) => {
                read_engine(runtime).input_packet(&buffer[..length]);
            }
            Read::Nothing => {}
            // The old interface goes down before its replacement is attached: the reader waits for it.
            Read::Failed if descriptor.replacing.load(Ordering::Acquire) => {
                thread::sleep(std::time::Duration::from_millis(REPLACE_WAIT_MS));
            }
            Read::Failed => break,
        }
    }
    if !stop.load(Ordering::Acquire) {
        descriptor.dead.store(true, Ordering::Release);
    }
}

enum Read {
    Packet(usize),
    /// Nothing to read within [`POLL_MS`], or a read to try again.
    Nothing,
    /// The interface is gone.
    Failed,
}

/// One wait and read, holding the gate (at most [`POLL_MS`]), so a replacement waits no longer than that.
fn read_once(descriptor: &Descriptor, buffer: &mut [u8]) -> Read {
    let _gate = descriptor.read_gate();
    let fd = descriptor.fd.load(Ordering::Acquire);
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd.
    let ready = unsafe { libc::poll(&mut poll, 1, POLL_MS) };
    if ready < 0 {
        return if interrupted() {
            Read::Nothing
        } else {
            Read::Failed
        };
    }
    if ready == 0 {
        return Read::Nothing;
    }
    if poll.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
        return Read::Failed;
    }
    // SAFETY: `buffer` is writable for its length.
    let read = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
    match usize::try_from(read) {
        Ok(0) => Read::Failed,
        Ok(length) => Read::Packet(length),
        Err(_) if interrupted() || would_block() => Read::Nothing,
        Err(_) => Read::Failed,
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn interrupted() -> bool {
    errno() == libc::EINTR
}

fn would_block() -> bool {
    let code = errno();
    code == libc::EAGAIN || code == libc::EWOULDBLOCK
}

#[cfg(all(test, target_os = "linux"))]
mod own_device_tests {
    use super::super::mesh_device::{RouteJob, RouteOutcome};
    use super::*;
    use std::time::{Duration, Instant};

    const SUBNET: &str = "10.144.144.0/24";

    fn device() -> OwnDevice {
        OwnDevice {
            name: "anxmesh0".to_string(),
            index: 7,
            ipv6: true,
            routes: Vec::new(),
            overlapping: Vec::new(),
            no_ipv6: Vec::new(),
            shadowed: Vec::new(),
            checked: None,
            // Beside a proxy: installs nothing, so these tests leave the process-wide protector alone.
            binding: super::super::mesh_sockets::Binding::new(
                super::super::mesh_device::socket_protector(),
                true,
            ),
        }
    }

    fn desired() -> Vec<String> {
        vec![SUBNET.to_string()]
    }

    #[test]
    fn a_route_left_out_for_overlap_is_put_on_when_the_machines_route_is_gone() {
        let start = Instant::now();
        let mut own = device();
        // The first engine: the machine routes the subnet already, so it is left out.
        let job = own.plan(&desired(), start).unwrap();
        own.record(
            &job,
            &RouteOutcome {
                overlapping: vec![SUBNET.to_string()],
                ..RouteOutcome::default()
            },
            start,
        );
        assert_eq!(own.overlapping, desired());
        // Settled for now: nothing is done every two seconds.
        assert!(own
            .plan(&desired(), start + Duration::from_secs(2))
            .is_none());
        // After the wait it is tried again, and the machine's route is gone: it is put on.
        let later = start + OVERLAP_RECHECK;
        let job = own.plan(&desired(), later).unwrap();
        assert_eq!(job.add, desired());
        assert!(job.remove.is_empty());
        own.record(
            &job,
            &RouteOutcome {
                added: vec![SUBNET.to_string()],
                ..RouteOutcome::default()
            },
            later,
        );
        assert_eq!(own.routes, desired());
        assert!(own.overlapping.is_empty());
        // Settled: no change to make, only the routes on the device looked at against the machine's own.
        assert!(own
            .plan(&desired(), later + Duration::from_secs(2))
            .is_none());
        let job = own.plan(&desired(), later + OVERLAP_RECHECK).unwrap();
        assert!(job.add.is_empty() && job.remove.is_empty());
        assert_eq!(job.check, desired());
    }

    /// The machine's own routes shrank what the engine wants: what was left out for a route no longer wanted is
    /// forgotten with no job, so the page stops reporting an overlap with a network that is gone.
    #[test]
    fn what_was_left_out_for_a_route_no_longer_wanted_is_forgotten() {
        let start = Instant::now();
        let mut own = device();
        own.overlapping = desired();
        own.no_ipv6 = vec!["fd00::/64".to_string()];
        own.checked = Some(start);
        assert!(own.plan(&[], start + Duration::from_secs(2)).is_none());
        assert!(own.overlapping.is_empty());
        assert!(own.no_ipv6.is_empty());
        assert!(own.settled().is_empty());
    }

    /// A route of the machine's that comes after ours is put on is reported, and ours stays; it is forgotten again
    /// when that route goes, or ours is no longer wanted.
    #[test]
    fn a_route_the_machine_gains_later_is_reported_and_ours_stays() {
        let start = Instant::now();
        let mut own = device();
        own.routes = desired();
        own.checked = Some(start);
        let later = start + OVERLAP_RECHECK;
        let job = own.plan(&desired(), later).unwrap();
        assert_eq!(job.check, desired());
        own.record(
            &job,
            &RouteOutcome {
                checked: true,
                shadowed: desired(),
                ..RouteOutcome::default()
            },
            later,
        );
        assert_eq!(own.routes, desired());
        assert!(own.overlapping.is_empty());
        let reported = TunEngine::overlap_report(&own);
        assert_eq!(reported, desired());
        // The machine's route goes: the next look finds nothing.
        let again = later + OVERLAP_RECHECK;
        let job = own.plan(&desired(), again).unwrap();
        own.record(
            &job,
            &RouteOutcome {
                checked: true,
                ..RouteOutcome::default()
            },
            again,
        );
        assert!(own.shadowed.is_empty());
        // A look that failed (`checked` false) keeps what was reported.
        own.shadowed = desired();
        let job = own.plan(&desired(), again + OVERLAP_RECHECK).unwrap();
        own.record(&job, &RouteOutcome::default(), again + OVERLAP_RECHECK);
        assert_eq!(own.shadowed, desired());
    }

    #[test]
    fn a_route_still_overlapping_stays_left_out_and_is_asked_again_later() {
        let start = Instant::now();
        let mut own = device();
        let job = own.plan(&desired(), start).unwrap();
        let outcome = RouteOutcome {
            overlapping: desired(),
            ..RouteOutcome::default()
        };
        own.record(&job, &outcome, start);
        let later = start + OVERLAP_RECHECK;
        let job = own.plan(&desired(), later).unwrap();
        own.record(&job, &outcome, later);
        assert_eq!(own.overlapping, desired());
        assert!(own.routes.is_empty());
        assert!(own
            .plan(&desired(), later + Duration::from_secs(2))
            .is_none());
    }

    #[test]
    fn a_new_engine_on_the_same_name_starts_with_nothing_settled() {
        let start = Instant::now();
        let mut first = device();
        let job = first.plan(&desired(), start).unwrap();
        first.record(
            &job,
            &RouteOutcome {
                overlapping: desired(),
                ..RouteOutcome::default()
            },
            start,
        );
        // The engine is started again under the same name (a new index): the old job's result is not taken over.
        let mut second = device();
        second.index = 8;
        let job = second.plan(&desired(), start).unwrap();
        assert_eq!(job.add, desired());
        second.record(
            &job,
            &RouteOutcome {
                added: desired(),
                ..RouteOutcome::default()
            },
            start,
        );
        assert_eq!(second.routes, desired());
        // A late result of the first engine's job does not touch the second.
        let stale = RouteJob {
            index: 7,
            ..job.clone()
        };
        second.record(
            &stale,
            &RouteOutcome {
                overlapping: desired(),
                ..RouteOutcome::default()
            },
            start,
        );
        assert_eq!(second.routes, desired());
        assert!(second.overlapping.is_empty());
    }
}
