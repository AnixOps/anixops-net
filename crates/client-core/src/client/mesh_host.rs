//! The mesh-only engine's reconcile steps of [`Client`]: what runs after a network was saved, joined, left or removed,
//! or the proxy changed. They live apart from `client.rs`, which is over the file-size limit.

use std::sync::atomic::Ordering;

use serde_json::Value;

#[cfg(windows)]
use crate::backend::mesh_dns;
use crate::backend::mesh_only;

use super::{Client, MeshOnlyHost};

impl Client {
    /// After a network was saved, joined, left or removed: where the platform runs the engine for the mesh alone
    /// ([`super::Platform::mesh_only_host`]), it starts when the proxy is off and a network is now joined, and stops when
    /// none is.
    pub(super) fn mesh_changed(&self, answer: Value) -> Value {
        match self.platform.mesh_only_host() {
            MeshOnlyHost::None => answer,
            MeshOnlyHost::SystemVpn => self.mesh_changed_in_vpn(answer),
            // A start that fails is not the answer to this command: the network is saved and joined, and the page
            // shows that the engine does not run (`network.failure`) while it is tried again.
            MeshOnlyHost::OwnAdapter => {
                self.settle_mesh(true);
                answer
            }
        }
    }

    /// [`Client::mesh_changed`] where the mesh alone runs in the system VPN: opened and closed with the engine. A
    /// start that failed is answered as the engine's refusal, in place of `answer`.
    pub(super) fn mesh_changed_in_vpn(&self, answer: Value) -> Value {
        let (wants, running) = {
            let backend = self.backend();
            (backend.wants_mesh_only(), backend.mesh_only_running())
        };
        match mesh_only::step(wants, running) {
            mesh_only::Step::Idle => answer,
            mesh_only::Step::Stop => {
                self.close_tunnel();
                answer
            }
            mesh_only::Step::Start => match self.open_mesh_only() {
                Ok(()) => answer,
                Err(error) => {
                    self.release_system_tunnel();
                    serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
                }
            },
        }
    }

    /// Brings the engine for the mesh alone in line with the rest where the core makes its adapter itself
    /// ([`MeshOnlyHost::OwnAdapter`], Windows and the Linux daemon): it runs while the proxy is off and a network is
    /// joined, and stops otherwise; `force` (a network was saved, joined, left or removed, or the proxy went off) tries a
    /// start at once instead of after the wait that follows a failed one ([`crate::backend::Backend::settle_mesh_only`]). Nothing while a
    /// connect is in flight, which takes the adapter, and then settles by itself when it fails, nor once the service is
    /// stopping.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn settle_mesh(&self, force: bool) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter
            || self.mesh_ending.load(Ordering::Acquire)
            || self.mesh_connecting.load(Ordering::Acquire) > 0
        {
            return;
        }
        // A start is coming: the rules a crash left go first, with the backend let go (a PowerShell).
        #[cfg(windows)]
        {
            if mesh_dns::leftovers_pending() && self.backend().wants_mesh_only() {
                self.clear_mesh_leftovers();
            }
        }
        self.backend().settle_mesh_only(force);
    }

    /// Removes the name resolution rules and the connection suffix a crash left (once; again after a failed removal)
    /// while no engine runs on the mesh adapter, with the backend let go: a PowerShell is bounded but slow, and what
    /// waits for the backend meanwhile is every window. Called before any engine on the adapter starts, the proxy's
    /// in TUN mode included, since the connection suffix kept for the adapter's GUID would pass to its adapter.
    #[cfg(windows)]
    pub(super) fn clear_mesh_leftovers(&self) {
        if !mesh_dns::leftovers_pending() {
            return;
        }
        let path = {
            let backend = self.backend();
            if backend.mesh_adapter_up() {
                // The engine that runs removes its own rules when it stops.
                return;
            }
            backend.log_path()
        };
        mesh_dns::clear_leftovers(&|message| {
            let _ = app_log::append(
                &path,
                app_log::Level::Warn,
                &format!("mesh only: {message}"),
            );
        });
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub(super) fn settle_mesh(&self, _force: bool) {}
}
