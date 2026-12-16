//! The engine for the mesh alone on the adapter the controller opened (Linux and Windows, 1.4 coexistence C3c and C3b):
//! the device (Windows: the adapter) comes from the adapter's host, the routes and names follow the engine through the
//! controller, and what ends the engine decides what happens to the block on the mesh's scope
//! ([`super::super::mesh_adapter_drive`]).

use std::time::Instant;

use engine_embedded::mesh_coexist::{FaultCode, Mode};

#[cfg(windows)]
use super::super::mesh_adapter_drive::AdapterOpen;
use super::super::mesh_adapter_drive::{Adapter, AdapterWork, DriveHost, Snapshot};
use super::mesh_only_host::write_log;
use super::*;

impl MeshOnly {
    /// The adapter of this machine, set once when the daemon starts.
    pub fn set_adapter(&mut self, adapter: Adapter) {
        self.adapter = Some(adapter);
    }

    pub fn has_adapter(&self) -> bool {
        self.adapter.is_some()
    }

    /// What the page and the supervisor read of the adapter.
    pub fn adapter_snapshot(&self) -> Snapshot {
        self.adapter
            .as_ref()
            .map(Adapter::snapshot)
            .unwrap_or_default()
    }

    /// The controller gave the adapter up while the engine runs: the engine is stopped and started again.
    pub fn adapter_failed(&self) -> bool {
        self.is_running() && self.adapter_snapshot().failed
    }

    fn mode(&self) -> Mode {
        if self.local_proxy {
            Mode::LocalProxyMesh
        } else {
            Mode::MeshOnly
        }
    }

    /// The proxy connected or disconnected beside the engine: the adapter's mode follows, the adapter stays.
    pub fn set_local_proxy(&mut self, on: bool) {
        self.local_proxy = on;
        // The engine's socket protector follows: none beside a local proxy ([`super::super::mesh_sockets`]).
        if let Some(tunnel) = self.tunnel.as_mut() {
            tunnel.set_beside_proxy(on);
        }
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let wanted = self.mode();
        if !self.is_running() || adapter.snapshot().mode == Some(wanted) {
            return;
        }
        let result = adapter.drive().set_mode(wanted);
        if let Err(code) = result {
            self.log_fault("the mode could not be changed", code);
        }
    }

    fn log_fault(&self, what: &str, code: FaultCode) {
        let detail = self
            .adapter
            .as_ref()
            .and_then(|adapter| adapter.host.report().detail)
            .unwrap_or_default();
        write_log(
            &self.log,
            app_log::Level::Error,
            &format!("{what} ({}): {detail}", code.as_str()),
        );
    }

    /// Opens the adapter (device, firewall, routes, names) and starts `envelope` on its device. A fault leaves the
    /// scope blocked and the adapter closed; the start fails with that fault's code for the page.
    pub(super) fn start_on_adapter(&mut self, envelope: &str) -> Result<TunEngine, String> {
        let Some(adapter) = self.adapter.clone() else {
            self.failure = Some("other");
            return Err("the adapter for the mesh is not set up".to_string());
        };
        let mode = self.mode();
        let opened = adapter.drive().start(self.generation, mode);
        if let Err(code) = opened {
            self.failure = Some(if code == FaultCode::PermissionDenied {
                "permission_denied"
            } else {
                "other"
            });
            self.log_fault("the adapter could not be set up", code);
            return Err(format!(
                "the adapter could not be set up ({})",
                code.as_str()
            ));
        }
        #[cfg(target_os = "linux")]
        {
            let Some(device) = adapter.host.take_device() else {
                let _ = adapter.drive().release();
                self.failure = Some("other");
                return Err("the adapter has no device".to_string());
            };
            TunEngine::start_on_device(envelope, device, self.local_proxy).map_err(|error| {
                let _ = adapter.drive().release();
                // A start that failed for no system reason while the engine refuses the configuration itself: the page
                // words it as a rejected configuration, not as a join that has not finished.
                self.failure = Some(start_failure_code(error.code, envelope));
                super::super::mesh::map_kernel_refusal(error.message)
            })
        }
        #[cfg(windows)]
        {
            match adapter.host.start_engine(envelope, self.local_proxy) {
                None => {
                    let _ = adapter.drive().release();
                    self.failure = Some("other");
                    Err("the adapter has no device".to_string())
                }
                Some(Ok(engine)) => Ok(engine),
                Some(Err(error)) => {
                    let _ = adapter.drive().release();
                    self.failure = Some(start_failure_code(error.code, envelope));
                    Err(super::super::mesh::map_kernel_refusal(error.message))
                }
            }
        }
    }

    /// Works out the opening of the adapter for the start that is due (Windows) and keeps it for the caller to take
    /// ([`Self::take_adapter_open`]). Nothing while an engine runs or when the adapter is not set up.
    #[cfg(windows)]
    pub fn prepare_adapter_open(&mut self) {
        self.opening = None;
        if self.is_running() {
            return;
        }
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let stamp = adapter.snapshot().stamp;
        self.opening = Some(AdapterOpen {
            stamp,
            adapter,
            engine: self.generation,
            mode: self.mode(),
        });
    }

    /// The opening [`Self::prepare_adapter_open`] kept, to be done with the backend let go.
    #[cfg(windows)]
    pub fn take_adapter_open(&mut self) -> Option<AdapterOpen> {
        self.opening.take()
    }

    /// Whether the adapter was opened ahead of a start and no engine runs on it yet: its mode is the engine's and it is
    /// not failed.
    #[cfg(windows)]
    pub(super) fn adapter_opened_ahead(&self) -> bool {
        if self.is_running() {
            return false;
        }
        let seen = self.adapter_snapshot();
        !seen.failed && matches!(seen.mode, Some(Mode::MeshOnly | Mode::LocalProxyMesh))
    }

    /// An adapter that was opened ahead of a start that did not come (the network was left, the proxy's TUN took over
    /// meanwhile) is closed again (Windows).
    #[cfg(windows)]
    pub fn release_unused_adapter(&mut self) {
        if self.adapter_opened_ahead() {
            self.release_adapter();
        }
    }

    /// What the next adapter's firewall rules open (the joined networks' listen ports) and where the host logs, set
    /// before a start (Windows).
    #[cfg(windows)]
    pub fn configure_adapter(&self, listen_ports: Vec<(String, Vec<u16>)>) {
        if let Some(adapter) = &self.adapter {
            adapter.host.configure(listen_ports, self.log.clone());
        }
    }

    /// The mesh stops for good: the adapter goes with its block. Nothing to do while nothing is open or blocked.
    pub(super) fn shutdown_adapter(&mut self) {
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let seen = adapter.snapshot();
        if !seen.blocked && !seen.failed && matches!(seen.mode, None | Some(Mode::LocalProxy)) {
            return;
        }
        let result = adapter.drive().shutdown();
        if let Err(code) = result {
            self.log_fault("the adapter could not be shut down", code);
        }
    }

    /// The engine is gone but will be started again: the adapter is closed, a block that stands stays.
    pub(super) fn release_adapter(&mut self) {
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let seen = adapter.snapshot();
        if !seen.blocked && !seen.failed && matches!(seen.mode, None | Some(Mode::LocalProxy)) {
            return;
        }
        let result = adapter.drive().release();
        if let Err(code) = result {
            self.log_fault("the adapter could not be released", code);
        }
    }

    /// Settles a block that stands while no engine runs and none is wanted (the last network left after a start that
    /// failed): it is lifted.
    pub fn lift_idle_block(&mut self) {
        if self.is_running() || !self.adapter_snapshot().blocked {
            return;
        }
        self.shutdown_adapter();
    }

    /// The proxy's TUN device takes the mesh over: the engine's adapter goes (a block stays until the TUN has its
    /// routes, [`Self::tun_took_over`]).
    pub fn begin_tun(&mut self) {
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let result = adapter.drive().begin_tun();
        if let Err(code) = result {
            self.log_fault("the adapter could not give way to the TUN", code);
        }
    }

    /// The proxy's TUN carries the mesh's routes: the block may go.
    pub fn tun_took_over(&mut self) {
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let result = adapter.drive().tun_took_over();
        if let Err(code) = result {
            self.log_fault(
                "the block could not be lifted after the TUN took over",
                code,
            );
        }
    }

    /// What the engine wants of the adapter now, worked out with the backend held; the caller applies it with the
    /// backend let go ([`AdapterWork::run`]). An error is new and to be logged; the next try waits longer.
    pub fn adapter_work(&mut self) -> Result<Option<AdapterWork>, String> {
        let Some(adapter) = self.adapter.clone() else {
            return Ok(None);
        };
        if self.running_tunnel().is_none() || adapter.snapshot().failed {
            return Ok(None);
        }
        let now = Instant::now();
        if self.route_errors.waiting(now) {
            return Ok(None);
        }
        match self.read_and_apply_routes() {
            Ok(work) => {
                if self.route_errors.recovered() {
                    write_log(&self.log, app_log::Level::Info, "the routes are read again");
                }
                let overlapping = adapter.snapshot().overlapping;
                if overlapping != self.overlap_logged {
                    if !overlapping.is_empty() {
                        write_log(
                            &self.log,
                            app_log::Level::Warn,
                            &format!(
                                "routes left out (the machine has a route that equals or overlaps them): {}",
                                overlapping.join(", ")
                            ),
                        );
                    }
                    self.overlap_logged = overlapping;
                }
                #[cfg(target_os = "linux")]
                let addresses = work.addresses;
                Ok(work.desired.map(|desired| AdapterWork {
                    adapter,
                    engine: self.generation,
                    desired,
                    #[cfg(target_os = "linux")]
                    addresses,
                }))
            }
            Err(error) => {
                if self.route_errors.failed(now, &error) {
                    Err(error)
                } else {
                    Ok(None)
                }
            }
        }
    }
}
