use client_sync::DataKey;
use client_sync_webdav::HostError;
use desktop_mitm::capture::{decode_base64, encode_base64};

use super::*;
use crate::backend::sync::{SyncHost, SyncKeys};

const UNAVAILABLE: HostError = HostError("the system key store cannot be used for the sync key");
const DAMAGED: HostError = HostError("the sync key in the system key store is damaged");

/// The sync data key in the platform's own key store ([`Platform::sync_key`]; Android).
pub struct PlatformKeys(pub Arc<dyn Platform>);

/// Where the platform keeps the WebDAV password, among the data keys. A vault identifier is random, so it is not one.
const PASSWORD_ENTRY: &str = "webdav-password";

impl SyncKeys for PlatformKeys {
    fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        let Some(text) = self.0.sync_key(vault_id).map_err(|_| UNAVAILABLE)? else {
            return Ok(None);
        };
        let bytes = decode_base64(&text).map_err(|_| DAMAGED)?;
        DataKey::from_bytes(&bytes).map(Some).map_err(|_| DAMAGED)
    }

    fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        self.0
            .store_sync_key(vault_id, &encode_base64(key.as_bytes()))
            .map_err(|_| UNAVAILABLE)
    }

    fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.0.delete_sync_key(vault_id).map_err(|_| UNAVAILABLE)
    }

    fn load_password(&mut self) -> Result<Option<String>, HostError> {
        let kept = self.0.sync_key(PASSWORD_ENTRY).map_err(|_| UNAVAILABLE)?;
        let Some(text) = kept else {
            return Ok(None);
        };
        let bytes = decode_base64(&text).map_err(|_| DAMAGED)?;
        String::from_utf8(bytes).map(Some).map_err(|_| DAMAGED)
    }

    fn store_password(&mut self, password: &str) -> Result<(), HostError> {
        self.0
            .store_sync_key(PASSWORD_ENTRY, &encode_base64(password.as_bytes()))
            .map_err(|_| UNAVAILABLE)
    }

    fn delete_password(&mut self) -> Result<(), HostError> {
        self.0
            .delete_sync_key(PASSWORD_ENTRY)
            .map_err(|_| UNAVAILABLE)
    }
}

impl Client {
    /// The host a `client_sync_webdav::Engine` runs on, with the platform's key store. Waits while another one
    /// is alive, so keep it for one operation. Commands wait only while the engine has the configuration frozen,
    /// which involves no network access.
    pub fn sync_host<'a>(&'a self, keys: &'a mut dyn SyncKeys) -> SyncHost<'a> {
        SyncHost::new(&self.backend, &self.sync_round, keys)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Phone(Mutex<BTreeMap<String, String>>);

    impl Platform for Phone {
        fn sync_key(&self, vault_id: &str) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().get(vault_id).cloned())
        }

        fn store_sync_key(&self, vault_id: &str, key_base64: &str) -> Result<(), String> {
            let mut kept = self.0.lock().unwrap();
            kept.insert(vault_id.to_string(), key_base64.to_string());
            Ok(())
        }

        fn delete_sync_key(&self, vault_id: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(vault_id);
            Ok(())
        }
    }

    struct Without;

    impl Platform for Without {}

    #[test]
    fn the_key_goes_through_the_platform() {
        let phone = Arc::new(Phone::default());
        let mut keys = PlatformKeys(phone.clone());
        let key = DataKey::from_bytes(&[7; 32]).unwrap();
        assert_eq!(keys.load("a"), Ok(None));
        keys.store("a", &key).unwrap();
        assert_eq!(keys.load("a"), Ok(Some(key)));
        keys.delete("a").unwrap();
        assert_eq!(keys.load("a"), Ok(None));
        phone.store_sync_key("a", "c2hvcnQ=").unwrap();
        assert_eq!(keys.load("a"), Err(DAMAGED));
    }

    #[test]
    fn a_platform_without_a_key_store_is_an_error() {
        let mut keys = PlatformKeys(Arc::new(Without));
        let key = DataKey::from_bytes(&[7; 32]).unwrap();
        assert_eq!(keys.load("a"), Err(UNAVAILABLE));
        assert_eq!(keys.store("a", &key), Err(UNAVAILABLE));
        assert_eq!(keys.delete("a"), Err(UNAVAILABLE));
    }
}
