//! Windows TUN mode: the engine behind a Wintun adapter, so that applications that ignore the system proxy
//! (games, command line tools, UDP) are carried too. The same packet path as on the other systems
//! (`EmbeddedRuntime`: IP packets in, IP packets out).
//!
//! The mesh alone (组网 while the proxy is off) runs on the same kind of adapter, with the same fixed GUID, but it
//! carries no capture routes: [`TunEngine::start_mesh_only`] opens it with an empty route list, and
//! [`TunEngine::set_routes`] puts on it the routes the engine names, a mesh's own subnets, never a default route.
//! The proxy's engine and the one for the mesh alone never run together.
//!
//! Creating the adapter needs administrator rights. The native client has them where it matters: the core
//! runs in the system service (`apps/windows-service`), and the window never needs them. `wintun.dll` is
//! expected next to the running program, where the installer puts it.
//!
//! Unlike the other systems there is no descriptor to keep between runtimes: [`attach`] only records that
//! the user wants TUN mode for this connection, and every [`TunEngine`] makes its own adapter and removes it
//! (with its routes) when it stops. The engine's own sockets are pinned to the physical interface, or they
//! would loop back into the adapter.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use engine_embedded::config::RuntimeConfig;
use engine_embedded::mesh_host::{claim_own_interface, OwnInterface};
use engine_embedded::protect::{set_socket_protector, RawSocketHandle};
use engine_embedded::{EmbeddedRuntime, RuntimeState};
use platform_windows::tun::{
    bind_socket_to_interface, default_wintun_dll_path, CaptureRoute, WindowsTun, WindowsTunSettings,
};

/// Whether the connection being made, or the one that runs, is in TUN mode.
static WANTED: AtomicBool = AtomicBool::new(false);

/// The next runtime runs on a Wintun adapter. Call only while no runtime runs.
pub fn attach() {
    WANTED.store(true, Ordering::Release);
}

/// Whether runtimes run on a Wintun adapter.
pub fn attached() -> bool {
    WANTED.load(Ordering::Acquire)
}

/// Back to the local proxy for the next runtime. Call only while no runtime runs.
pub fn detach() {
    WANTED.store(false, Ordering::Release);
}

/// Why the adapter or its engine did not start: `code` is the failure the 组网 page words (mesh-status.md
/// `network.failure.code`: `permission_denied`, else `other`), taken from the system error code, never guessed from
/// text; `message` goes to the log and to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunStartError {
    pub code: &'static str,
    pub message: String,
}

impl TunStartError {
    fn other(message: String) -> Self {
        Self {
            code: "other",
            message,
        }
    }
}

impl fmt::Display for TunStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// ERROR_ACCESS_DENIED.
const ACCESS_DENIED: i32 = 5;

/// The failure code of an adapter that could not be created: `permission_denied` for a refused access, else `other`
/// (an address or route the system refused is not told apart here).
pub(super) fn adapter_failure_code(error: &io::Error) -> &'static str {
    if error.raw_os_error() == Some(ACCESS_DENIED)
        || error.kind() == io::ErrorKind::PermissionDenied
    {
        "permission_denied"
    } else {
        "other"
    }
}

/// The adapter for the mesh alone: no capture routes (an empty list, filled in by [`TunEngine::set_routes`] as the
/// engine names the mesh's), no DNS announced (the device keeps its own, and the internal domain names go to the mesh
/// by name resolution rules), no block on DNS through other interfaces, and no need for a physical default route to
/// open: the core starts at boot, before the network is up, and a LAN without a default route still reaches its mesh
/// peers.
pub fn mesh_only_settings() -> WindowsTunSettings {
    WindowsTunSettings {
        routes: Some(Vec::new()),
        announce_dns: false,
        block_outside_dns: false,
        require_physical: false,
        ..WindowsTunSettings::default()
    }
}

/// One runtime on its own Wintun adapter.
pub struct TunEngine {
    runtime: Arc<Mutex<EmbeddedRuntime>>,
    tun: Option<WindowsTun>,
    /// The interface index of an adapter this engine runs on but does not own: the controller's host keeps it
    /// ([`TunEngine::start_on_adapter`]), and it goes when the host closes it, not with this engine.
    hosted: Option<u32>,
    /// Tells the mesh engine this adapter is ours, so that the routes the client puts on it are never read back as
    /// another program's (Tailscale and the like) and withdrawn as an overlap. Dropped with the adapter.
    own: Option<OwnInterface>,
}

fn lock(runtime: &Mutex<EmbeddedRuntime>) -> MutexGuard<'_, EmbeddedRuntime> {
    runtime.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TunEngine {
    /// Creates the adapter, pins the engine's sockets to the physical interface and starts the engine on
    /// `envelope`: the proxy's, which captures the machine's traffic.
    pub fn start(envelope: &str) -> Result<Self, String> {
        Self::start_with(envelope, WindowsTunSettings::default(), false)
            .map_err(|error| error.message)
    }

    /// The same for the mesh alone ([`mesh_only_settings`]): an adapter that routes nothing until
    /// [`TunEngine::set_routes`].
    pub fn start_mesh_only(envelope: &str) -> Result<Self, TunStartError> {
        Self::start_with(envelope, mesh_only_settings(), true)
    }

    /// The adapter's own `settings` (the MTU is the envelope's). With `follow_network` the engine's sockets are pinned
    /// to the physical interface the machine has now, which the adapter's watcher picks again when the network
    /// changes (Wi-Fi to Ethernet, a tether): the mesh alone stays up for as long as the machine does, across
    /// networks. Without it they stay on the one that was there at the start, as the proxy's always have.
    fn start_with(
        envelope: &str,
        settings: WindowsTunSettings,
        follow_network: bool,
    ) -> Result<Self, TunStartError> {
        let config = RuntimeConfig::from_json(envelope.as_bytes())
            .map_err(|error| TunStartError::other(error.message.to_string()))?;
        let settings = WindowsTunSettings {
            mtu: u32::from(config.mtu),
            ..settings
        };
        let dll = default_wintun_dll_path().map_err(|error| {
            TunStartError::other(format!("wintun.dll could not be located: {error}"))
        })?;
        if !dll.is_file() {
            return Err(TunStartError::other(
                "TUN mode needs wintun.dll next to the client; install the client again"
                    .to_string(),
            ));
        }
        let mut tun = WindowsTun::open(&settings, &dll).map_err(|error| TunStartError {
            code: adapter_failure_code(&error),
            message: format!("the TUN adapter could not be created: {error}"),
        })?;

        // Before the engine starts: its first read of the machine's other interfaces must already leave this one out.
        let own = claim_own_interface(tun.interface_index());

        match Self::launch(envelope, &mut tun, follow_network) {
            Ok(runtime) => Ok(Self {
                runtime,
                tun: Some(tun),
                hosted: None,
                own: Some(own),
            }),
            Err(error) => {
                drop(own);
                drop(tun);
                Err(TunStartError::other(error))
            }
        }
    }

    /// Starts `envelope` on `adapter`, which the controller's host opened and keeps (1.4 coexistence): the engine's
    /// sockets follow the physical interface across networks, as for the mesh alone. The adapter and the claim that
    /// tells the mesh engine it is ours stay with the host; stopping the engine does not remove them.
    pub fn start_on_adapter(
        envelope: &str,
        adapter: &mut WindowsTun,
    ) -> Result<Self, TunStartError> {
        RuntimeConfig::from_json(envelope.as_bytes())
            .map_err(|error| TunStartError::other(error.message.to_string()))?;
        let index = adapter.interface_index();
        match Self::launch(envelope, adapter, true) {
            Ok(runtime) => Ok(Self {
                runtime,
                tun: None,
                hosted: Some(index),
                own: None,
            }),
            Err(error) => Err(TunStartError::other(error)),
        }
    }

    /// Pins the engine's sockets, starts the runtime and the adapter's reader. A failure puts the sockets back where
    /// the routing table says.
    fn launch(
        envelope: &str,
        tun: &mut WindowsTun,
        follow_network: bool,
    ) -> Result<Arc<Mutex<EmbeddedRuntime>>, String> {
        if follow_network {
            let physical = tun.physical_interface_handle();
            set_socket_protector(Some(Arc::new(
                move |socket: RawSocketHandle, target: SocketAddr| {
                    let ipv6 = target.is_ipv6();
                    match physical.get().index_for(ipv6) {
                        Some(index) => bind_socket_to_interface(socket, index, ipv6),
                        // No way out of this family right now (the network is not up yet): the socket follows the
                        // routing table, which has no default route through the mesh adapter either.
                        None => Ok(()),
                    }
                },
            )));
        } else {
            let physical = tun.physical_interface();
            set_socket_protector(Some(Arc::new(
                move |socket: RawSocketHandle, target: SocketAddr| {
                    let ipv6 = target.is_ipv6();
                    match physical.index_for(ipv6) {
                        Some(index) => bind_socket_to_interface(socket, index, ipv6),
                        None => Err(io::Error::new(
                            io::ErrorKind::NetworkUnreachable,
                            "no physical interface for this address family",
                        )),
                    }
                },
            )));
        }

        let started = (|| {
            let mut runtime = EmbeddedRuntime::from_json(envelope.as_bytes())
                .map_err(|error| error.message.to_string())?;
            let writer = tun.writer();
            runtime
                .start(move |packet: &[u8]| {
                    // A full ring drops the packet, as a congested link would.
                    writer.write(packet);
                })
                .map_err(|error| error.message.to_string())?;
            let runtime = Arc::new(Mutex::new(runtime));
            let reading = runtime.clone();
            tun.start_reader(move |packet| {
                lock(&reading).input_packet(packet);
            })
            .map_err(|error| format!("the TUN adapter's reader could not start: {error}"))?;
            Ok::<_, String>(runtime)
        })();
        if started.is_err() {
            set_socket_protector(None);
        }
        started
    }

    /// Removes the adapter and its routes first, then stops the runtime and lets its sockets go where the
    /// routing table says again.
    pub fn stop(&mut self) {
        // An engine on an adapter the host keeps stops alone: the adapter goes when the controller closes it.
        if self.hosted.take().is_some() {
            lock(&self.runtime).stop();
            set_socket_protector(None);
            return;
        }
        let Some(tun) = self.tun.take() else {
            return;
        };
        drop(tun);
        self.own = None;
        lock(&self.runtime).stop();
        set_socket_protector(None);
    }

    /// Replaces the routes the adapter carries, keeping the ones that stay.
    pub fn set_routes(&mut self, routes: &[CaptureRoute]) -> Result<(), String> {
        self.tun
            .as_mut()
            .ok_or_else(|| "the TUN adapter is closed".to_string())?
            .set_routes(routes)
            .map_err(|error| format!("the TUN routes could not be applied: {error}"))
    }

    /// Replaces the addresses beyond its own that the adapter carries (the mesh's virtual addresses): what is not in
    /// `addresses` goes, what stays is not interrupted.
    pub fn set_extra_addresses(
        &mut self,
        addresses: &[(std::net::IpAddr, u8)],
    ) -> Result<(), String> {
        self.tun
            .as_mut()
            .ok_or_else(|| "the TUN adapter is closed".to_string())?
            .set_extra_addresses(addresses)
            .map_err(|error| format!("the mesh addresses could not be put on the adapter: {error}"))
    }

    /// The addresses beyond its own that the adapter carries now.
    pub fn extra_addresses(&self) -> Vec<(std::net::IpAddr, u8)> {
        self.tun
            .as_ref()
            .map(|tun| tun.extra_addresses().to_vec())
            .unwrap_or_default()
    }

    /// The routes the adapter carries now.
    pub fn routes(&self) -> Vec<CaptureRoute> {
        self.tun
            .as_ref()
            .map(|tun| tun.routes().to_vec())
            .unwrap_or_default()
    }

    /// The adapter's interface index while it is open.
    pub fn interface_index(&self) -> Option<u32> {
        self.tun
            .as_ref()
            .map(WindowsTun::interface_index)
            .or(self.hosted)
    }

    pub fn is_running(&self) -> bool {
        (self.tun.is_some() || self.hosted.is_some())
            && matches!(lock(&self.runtime).status().state, RuntimeState::Running)
    }

    pub fn control_json(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        lock(&self.runtime)
            .control_json(request)
            .map_err(|error| error.message.to_string())
    }
}

impl Drop for TunEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_for_the_mesh_alone_routes_nothing_and_leaves_dns_to_the_device() {
        let settings = mesh_only_settings();
        assert_eq!(settings.routes, Some(Vec::new()));
        assert!(!settings.announce_dns);
        assert!(!settings.block_outside_dns);
        assert!(!settings.require_physical);
        // The proxy's adapter is the one that captures everything, and needs a way out to pin its sockets to.
        let proxy = WindowsTunSettings::default();
        assert_eq!(proxy.routes, None);
        assert!(proxy.announce_dns && proxy.block_outside_dns && proxy.require_physical);
        // Both are the adapter the name resolution rules and the firewall rules look for.
        assert_eq!(settings.adapter_name, proxy.adapter_name);
        assert_eq!(settings.adapter_name, super::super::mesh_dns::ADAPTER_NAME);
        assert_eq!(settings.adapter_guid, proxy.adapter_guid);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn a_refused_adapter_is_worded_by_its_system_error_code() {
        assert_eq!(
            adapter_failure_code(&io::Error::from_raw_os_error(ACCESS_DENIED)),
            "permission_denied"
        );
        // An address or route the system refused (ERROR_OBJECT_ALREADY_EXISTS) is not a refused access.
        for code in [5010, 183] {
            assert_eq!(
                adapter_failure_code(&io::Error::from_raw_os_error(code)),
                "other"
            );
        }
    }
}
