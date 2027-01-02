//! The device's saved state, as bytes the host seals and keeps.

use std::collections::BTreeMap;

use outbound_mesh::config::encode_key;
use outbound_mesh::control_device::{
    config_file, device_token, parse_config, valid_static_key, Config, ReplySections,
};
use serde::{Deserialize, Serialize};

use crate::native::Member;
use crate::{control_origin, Error};

const VERSION: u32 = 1;

/// Who this device is to one Control, and what it last accepted.
#[derive(Clone, Default)]
pub(crate) struct Identity {
    /// The Control origin, `https://host[:port]`.
    pub control: String,
    /// Made once per Control and kept, also after a revocation or leaving, so that a credential issued for this device
    /// enrolls it again (contract §4 item 2).
    pub device_key: String,
    pub device_id: Option<u64>,
    pub token: Option<String>,
    pub revoked: bool,
    pub config: Option<Config>,
    /// The device keys at other Controls, by origin: one wrong address must not cost the device its earlier identity.
    pub other_keys: BTreeMap<String, String>,
    /// Native protocol consent and progress, by region code.
    pub native: BTreeMap<String, Member>,
}

impl Identity {
    /// This device at `control`: itself, or the key it had there before, or a new one.
    pub fn at(&self, control: String, new_key: &[u8; 32]) -> Self {
        if self.control == control {
            return self.clone();
        }
        let mut other_keys = self.other_keys.clone();
        other_keys.insert(self.control.clone(), self.device_key.clone());
        let device_key = other_keys
            .remove(&control)
            .unwrap_or_else(|| encode_key(new_key));
        Self {
            control,
            device_key,
            other_keys,
            ..Self::default()
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    control: String,
    device_key: String,
    device_id: Option<u64>,
    token: Option<String>,
    revoked: bool,
    /// The accepted configuration, in the shape of Control's answer.
    config: Option<String>,
    other_keys: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    native: BTreeMap<String, Member>,
}

pub(crate) fn encode(identity: &Identity) -> Vec<u8> {
    let file = File {
        version: VERSION,
        control: identity.control.clone(),
        device_key: identity.device_key.clone(),
        device_id: identity.device_id,
        token: identity.token.clone(),
        revoked: identity.revoked,
        config: identity
            .config
            .as_ref()
            .map(|config| String::from_utf8_lossy(&config_file(config)).into_owned()),
        other_keys: identity.other_keys.clone(),
        native: identity.native.clone(),
    };
    serde_json::to_vec(&file).unwrap_or_default()
}

pub(crate) fn decode(bytes: &[u8], sections: ReplySections) -> Result<Identity, Error> {
    let file: File = serde_json::from_slice(bytes).map_err(|_| Error::SavedState)?;
    let token_valid = file
        .token
        .as_deref()
        .is_none_or(|token| device_token(token).is_ok());
    let identity_valid = |control: &String, key: &String| {
        control_origin(control).as_ref() == Ok(control) && valid_static_key(key)
    };
    let identities_valid = identity_valid(&file.control, &file.device_key)
        && file
            .other_keys
            .iter()
            .all(|(control, key)| identity_valid(control, key));
    if file.version != VERSION || !identities_valid || !token_valid {
        return Err(Error::SavedState);
    }
    // Another kernel version may refuse networks this one saved. Control sends them again; the identity must stay.
    let config = file
        .config
        .and_then(|text| parse_config(text.as_bytes(), sections).ok());
    Ok(Identity {
        control: file.control,
        device_key: file.device_key,
        device_id: file.device_id,
        token: file.token,
        revoked: file.revoked,
        config,
        other_keys: file.other_keys,
        native: file.native,
    })
}
