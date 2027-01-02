//! The thread that drives the managed mesh device (`backend::mesh::device`): it reports what the engine runs, sends
//! the requests that are due to Control and gives the engine its managed networks, starting and stopping the engine for
//! the mesh alone as for the saved networks. The backend is never held while a request is on its way.

use client_mesh_device::Unreachable;

use super::*;
use crate::backend::mesh::device;

/// Between two looks at what is due.
const TICK: Duration = Duration::from_secs(1);
/// Requests sent in one look, before the next one.
const BURST: usize = 4;

impl Client {
    /// Starts the thread; it ends with the client, or when the service stops.
    pub(super) fn start_mesh_device(self: &Arc<Self>) {
        if !mesh::ENABLED || self.platform.mesh_only_host() == MeshOnlyHost::None {
            return;
        }
        let client = Arc::downgrade(self);
        let spawned = thread::Builder::new()
            .name("mesh-device".into())
            .spawn(move || {
                // Set up with the first request, so never for a device that does not enroll.
                let mut transport = None;
                while let Some(client) = client.upgrade() {
                    if client.mesh_device_ending() {
                        return;
                    }
                    client.mesh_device_tick(&mut transport);
                    drop(client);
                    thread::sleep(TICK);
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("managed mesh: the driver did not start: {error}"),
            );
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    fn mesh_device_ending(&self) -> bool {
        self.mesh_ending.load(Ordering::Acquire)
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn mesh_device_ending(&self) -> bool {
        false
    }

    /// A command that changes the session; the engine follows at once, also while the thread waits for Control, and
    /// also when the change could not be saved.
    pub(super) fn mesh_device_command(
        &self,
        run: impl FnOnce(&mut Backend) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let answer = run(&mut self.backend());
        self.mesh_device_engine();
        answer
    }

    /// Brings the engine in line with the session. One caller at a time: another must not take an engine that is being
    /// started for one that is not there.
    fn mesh_device_engine(&self) {
        let _turn = lock(&self.mesh_device_turn);
        let change = self.backend().device_engine();
        if change {
            self.mesh_changed(Value::Null);
            let _ = self.backend().device_engine();
        }
    }

    fn mesh_device_tick(&self, transport: &mut Option<reqwest::blocking::Client>) {
        self.mesh_device_engine();
        self.backend().device_report();
        for _ in 0..BURST {
            let Some((generation, request)) = self.backend().device_poll() else {
                return;
            };
            let ticket = request.ticket;
            if transport.is_none() {
                match device::transport() {
                    Ok(ready) => *transport = Some(ready),
                    Err(error) => self.backend().log(app_log::Level::Error, &error),
                }
            }
            let answer = match transport.as_ref() {
                Some(transport) => device::send(transport, request),
                None => Err(Unreachable),
            };
            self.backend().device_answered(generation, ticket, answer);
            self.mesh_device_engine();
        }
    }
}
