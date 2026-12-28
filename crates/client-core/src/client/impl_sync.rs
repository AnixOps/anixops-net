use super::*;
use crate::backend::sync::{SyncHost, SyncKeys};

impl Client {
    /// The host a `client_sync_webdav::Engine` runs on, with the platform's key store. Waits while another one
    /// is alive, so keep it for one operation. Commands wait only while the engine has the configuration frozen,
    /// which involves no network access.
    pub fn sync_host<'a>(&'a self, keys: &'a mut dyn SyncKeys) -> SyncHost<'a> {
        SyncHost::new(&self.backend, &self.sync_round, keys)
    }
}
