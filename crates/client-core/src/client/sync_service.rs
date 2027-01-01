//! What the sync service (`client_sync_host::service`) needs of this client. A platform starts it with
//! [`Client::start_sync`]; until then the `sync_*` commands are unknown and no thread runs. The Windows service and
//! the Android app call it, and so does the Linux daemon. The service and the daemon let only an administrator, or
//! root, send the commands (`apps/windows-service`, `guard`; `apps/linux-daemon`, `polkit::Guarded`). No window
//! shows sync.

#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::sync::{Arc, Weak};
use std::thread;

use client_sync_host::mapping::Snapshot;
use client_sync_host::service::{DeviceStore, Host, SyncService};
use client_sync_host::SyncKeys;
use desktop_mitm::capture::decode_base64;

use super::Client;

pub(super) use client_sync_host::service::Commands as SyncCommands;
pub use client_sync_host::service::SyncSetup;

impl Client {
    /// Starts the sync service: from now on the `sync_*` commands are answered, and while the user has sync on,
    /// it runs after local changes and periodically. A second call does nothing.
    pub fn start_sync(self: &Arc<Self>, setup: SyncSetup) {
        if let Some(service) = self.install_sync(setup) {
            let client = Arc::downgrade(self);
            let host: Weak<dyn Host> = client;
            thread::spawn(move || service.run(&host));
        }
    }

    /// [`Client::start_sync`] without the worker, so that a test drives it itself.
    fn install_sync(&self, setup: SyncSetup) -> Option<Arc<SyncService>> {
        let service = SyncService::new(setup, self);
        let installed: Arc<dyn SyncCommands> = service.clone();
        self.sync.set(installed).ok().map(|()| service)
    }
}

impl Host for Client {
    fn device<'a>(&'a self, keys: &'a mut dyn SyncKeys) -> Box<dyn DeviceStore + 'a> {
        Box::new(self.sync_host(keys))
    }

    fn view(&self) -> Snapshot {
        self.backend().sync_view()
    }

    fn ca_roots(&self) -> Vec<Vec<u8>> {
        self.platform
            .ca_roots()
            .unwrap_or_default()
            .iter()
            .filter_map(|root| decode_base64(root).ok())
            .collect()
    }

    fn read_file(&self, name: &str) -> io::Result<Vec<u8>> {
        let store = self.backend().store();
        fs::read(store.dir().join(name))
    }

    fn write_file(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let store = self.backend().store();
        store.write_file(name, bytes)
    }

    fn remove_file(&self, name: &str) -> io::Result<()> {
        let store = self.backend().store();
        fs::remove_file(store.dir().join(name))
    }
}
