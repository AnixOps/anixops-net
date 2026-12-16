//! Windows: the host of [`super::mesh_adapter_drive::Drive`] for the service (1.4 coexistence C3b). The controller owns
//! one handle of the shared host, the service keeps another to start the engine on the adapter the host opened, to put
//! the mesh's own addresses on it and to read what the page shows; every call goes through one lock.
//!
//! The adapter belongs to the host: the engine runs on it (`TunEngine::start_on_adapter`) but does not own it, so it
//! goes when the controller closes it (the engine ended, the mesh stopped, the proxy's TUN took the GUID), never in the
//! middle of an engine's life. Nothing here is tested with the machine itself: the host's order and fault codes are
//! tested in [`super::mesh_adapter_windows`] with fakes.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use engine_embedded::mesh_coexist::{AdapterHost, FaultCode, MeshScope};
use outbound_mesh::IpNet;

use super::mesh_adapter_drive::{DriveHost, HostReport};
use super::mesh_adapter_windows::{SystemAdapter, WindowsAdapterHost};
use super::mesh_block_windows::SystemWfp;
use super::tun::{TunEngine, TunStartError};

type Host = WindowsAdapterHost<SystemAdapter, SystemWfp>;

/// The host of this machine, shared.
#[derive(Clone)]
pub struct SharedWindowsHost(Arc<Mutex<Host>>);

impl SharedWindowsHost {
    /// The host for this machine (the service, as LocalSystem).
    pub fn system() -> Self {
        Self(Arc::new(Mutex::new(WindowsAdapterHost::system(
            SystemAdapter::default(),
        ))))
    }

    fn lock(&self) -> MutexGuard<'_, Host> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The scope of a block an earlier run left (`None` when there is none); `saved` stands for filters that cannot be
    /// read ([`WindowsAdapterHost::existing_scope`]).
    pub fn existing_scope(&self, saved: &MeshScope) -> Result<Option<MeshScope>, FaultCode> {
        self.lock().existing_scope(saved)
    }

    /// What the next adapter's firewall rules open and where the host logs, set before the engine starts.
    pub fn configure(&self, listen_ports: Vec<(String, Vec<u16>)>, log: Option<PathBuf>) {
        let mut host = self.lock();
        let system = host.system_mut();
        system.listen_ports = listen_ports;
        system.log = log;
    }

    /// Starts `envelope` on the adapter the host opened; `beside_proxy`: a local proxy runs beside it, so the engine installs
    /// no socket protector. `None` while the host has none.
    pub fn start_engine(
        &self,
        envelope: &str,
        beside_proxy: bool,
    ) -> Option<Result<TunEngine, TunStartError>> {
        let mut host = self.lock();
        let adapter = host.adapter_mut()?;
        Some(TunEngine::start_on_adapter(
            envelope,
            adapter.tun_mut(),
            beside_proxy,
        ))
    }

    /// The adapter's interface index while it is open.
    pub fn interface_index(&self) -> Option<u32> {
        self.lock().interface_index()
    }

    /// Makes `addresses` the addresses beyond its own that the adapter carries.
    pub fn set_extra_addresses(&self, addresses: &[(IpAddr, u8)]) -> Result<(), FaultCode> {
        self.lock().set_extra_addresses(addresses)
    }

    pub fn extra_addresses(&self) -> Vec<(IpAddr, u8)> {
        self.lock().extra_addresses()
    }

    /// The system's words for the last fault, for the log only.
    pub fn last_detail(&self) -> Option<String> {
        self.lock().last_detail().map(str::to_string)
    }
}

impl DriveHost for SharedWindowsHost {
    fn set_search(&self, search: Option<String>) {
        self.lock().set_search(search);
    }

    fn report(&self) -> HostReport {
        let host = self.lock();
        HostReport {
            overlapping: host.left_out_routes().to_vec(),
            shadowed: Vec::new(),
            // Name resolution rules (the NRPT) exist on every Windows the service runs on.
            split_dns_unavailable: false,
            detail: host.last_detail().map(str::to_string),
            overlap_notes: host.overlap_notes(),
        }
    }

    /// Windows looks at the machine's other adapters at every `set_routes`; there is no separate look at the routes
    /// already on the adapter.
    fn check_shadowed(&self) {}

    fn block(&self, scope: &MeshScope) -> Result<(), FaultCode> {
        self.lock().block_scope(scope)
    }

    fn unblock(&self) -> Result<(), FaultCode> {
        self.lock().unblock_scope()
    }
}

impl AdapterHost for SharedWindowsHost {
    fn open(&mut self, generation: u64) -> Result<(), FaultCode> {
        self.lock().open(generation)
    }

    /// The rules are made without the host's lock: the kernel's calls take long on a loaded machine, and the page's
    /// status (`report`) reads the host meanwhile.
    fn apply_firewall(&mut self) -> Result<(), FaultCode> {
        let request = {
            let mut host = self.lock();
            host.firewall_ready()?;
            host.system_mut().firewall_request()
        };
        let outcome = request.apply();
        self.lock().firewall_outcome(outcome)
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
