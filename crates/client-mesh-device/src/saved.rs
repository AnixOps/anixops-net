//! The device's saved state, as bytes the host seals and keeps.

use outbound_mesh::control_device::{
    config_file, device_token, parse_config, valid_static_key, Config, ReplySections,
};
use serde::{Deserialize, Serialize};

use crate::Error;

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
    };
    serde_json::to_vec(&file).unwrap_or_default()
}

pub(crate) fn decode(bytes: &[u8], sections: ReplySections) -> Result<Identity, Error> {
    let file: File = serde_json::from_slice(bytes).map_err(|_| Error::SavedState)?;
    let token_valid = file
        .token
        .as_deref()
        .is_none_or(|token| device_token(token).is_ok());
    if file.version != VERSION || !valid_static_key(&file.device_key) || !token_valid {
        return Err(Error::SavedState);
    }
    let config = file
        .config
        .map(|text| parse_config(text.as_bytes(), sections).map_err(|_| Error::SavedState))
        .transpose()?;
    Ok(Identity {
        control: file.control,
        device_key: file.device_key,
        device_id: file.device_id,
        token: file.token,
        revoked: file.revoked,
        config,
    })
}
