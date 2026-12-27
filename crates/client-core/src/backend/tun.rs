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
    /// Set on the device of the mesh alone (Linux), which this engine owns and closes when it stops; `None` on the
    /// kept one. It holds the engine's claim on the socket protector, released with the device.
    #[cfg(target_os = "linux")]
    own: Option<super::mesh_sockets::Binding>,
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
                engine.own = Some(binding);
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
        if let Some(binding) = self.own.as_mut() {
            binding.set_beside_proxy(beside_proxy);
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
            // Dropping the claim released the engine's own socket protector, and only that one.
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
