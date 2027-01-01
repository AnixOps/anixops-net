use client_sync::DataKey;
use client_sync_webdav::HostError;

/// The data keys and the WebDAV password in the platform's key store (DPAPI, Secret Service, AndroidKeyStore, or the
/// Linux daemon's root-only file).
/// The key methods are those of [`client_sync_webdav::LocalStore`].
pub trait SyncKeys {
    fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError>;

    fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError>;

    /// Removing what is not there succeeds.
    fn delete(&mut self, vault_id: &str) -> Result<(), HostError>;

    /// The WebDAV password, kept as the data keys are. `None` can also mean that an unlock prompt was dismissed,
    /// so a caller that expects a password treats it as a failure and never replaces or removes anything.
    fn load_password(&mut self) -> Result<Option<String>, HostError>;

    fn store_password(&mut self, password: &str) -> Result<(), HostError>;

    /// Removing what is not there succeeds.
    fn delete_password(&mut self) -> Result<(), HostError>;
}
