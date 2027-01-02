//! The native mesh protocol between the managed device's session (`client-mesh-device`) and the engine: this device's
//! private keys go into the rows it applies, and the plane each network runs on is kept so that no later configuration
//! puts it back on the compatibility protocol by leaving something out.
//!
//! For [`Effect::Apply`] the host calls [`prepare_rows`], applies what it returns and, only when the engine took it,
//! [`confirm_rows`]; an error is `applied(false)`. For [`Effect::ReplaceKeys`] it calls
//! [`DeviceState::replace_keys`]. [`Effect::Native`] goes to the engine as the command it names.
//!
//! The engine does not get the directory of [`super::device_state::NativeKeys`]: contract §7.7 names no field for it,
//! and the embedded engine's integration (K4) has to.
//!
//! [`Effect::Apply`]: client_mesh_device::Effect::Apply
//! [`Effect::ReplaceKeys`]: client_mesh_device::Effect::ReplaceKeys
//! [`Effect::Native`]: client_mesh_device::Effect::Native

use client_mesh_device::Row;
use serde_json::Value;

use super::device_state::DeviceState;

const PLANE_MISSING: &str =
    "this network runs the native protocol and its configuration no longer says so";

fn state_of(row: &Row) -> Option<&str> {
    row.config.get("native")?.get("state")?.as_str()
}

/// The rows the engine gets. A network that is on the native plane needs its `native` section: without one the whole
/// apply is refused. `preparing` and `active` networks get this device's keys, made on first use.
pub fn prepare_rows(
    state: &mut DeviceState,
    control: &str,
    mut rows: Vec<Row>,
) -> Result<Vec<Row>, String> {
    for row in &mut rows {
        let active = match state_of(row) {
            None => {
                if state.is_native(control, &row.id)? {
                    return Err(PLANE_MISSING.to_string());
                }
                continue;
            }
            Some("off") => continue,
            Some(name) => name == "active",
        };
        let keys = state.native_keys(control, &row.id)?;
        // Recorded before the native plane first runs.
        if active {
            state.set_native(control, &row.id, true)?;
        }
        if let Some(Value::Object(native)) = row.config.get_mut("native") {
            native.insert("static_private_key".into(), keys.static_key.into());
            native.insert("sign_private_key".into(), keys.sign_seed.into());
        }
    }
    Ok(rows)
}

/// After the engine took the rows: the networks Control switched off are on the compatibility plane again.
pub fn confirm_rows(state: &mut DeviceState, control: &str, rows: &[Row]) -> Result<(), String> {
    for row in rows {
        if state_of(row) == Some("off") && state.is_native(control, &row.id)? {
            state.set_native(control, &row.id, false)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/native.rs"]
mod tests;
