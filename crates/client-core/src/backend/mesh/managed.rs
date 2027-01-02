//! The windows' commands for the native protocol switch of the managed networks: `mesh_native` and `set_mesh_native`.
//! They read and write the saved device state ([`super::device_state`]) under the backend's lock; what a window shows
//! is `view.mesh_native`'s answer for each network, so that no window decides anything itself.
//!
//! Nothing here talks to Control or applies rows to the engine. The saved switch takes effect when the device's
//! session is next driven, which restores it with [`client_mesh_device::Session::apply_accepted`] and sends the
//! withdrawal it saved. A driver that keeps a live session must take these two commands' writes into it, and then
//! calls `set_report` at least every minute.

use client_mesh_device::{Effect, Link, Phase, Session};
use serde_json::{json, Value};

use super::super::Backend;
use super::device_state::DeviceState;

impl Backend {
    /// `{"ok": true, "networks": [{"id", "view"}]}`, `view` being the answer of `view.mesh_native`. A network without
    /// a switch is listed too, with `view.visible` false. Empty for a device that never enrolled and while the engine
    /// lacks the capability; a saved state that cannot be read is an error.
    pub(crate) fn mesh_native(&self) -> Result<Value, String> {
        let features = engine_embedded::MESH_CONFIG_FEATURES;
        let (session, _) = DeviceState::new(self.data_dir()).open_session(features)?;
        // An engine that does not run answers nothing: the view then says what is configured and chosen.
        let status = self
            .runtime_control(&json!({ "cmd": "mesh_status" }))
            .unwrap_or(Value::Null);
        Ok(answer(&session, features, &status))
    }

    /// Turns this device's switch of `network` and answers as [`Backend::mesh_native`]. Where `view.confirm` is set,
    /// the window asks first: turning it off leaves the network.
    pub(crate) fn set_mesh_native(&self, network: &str, on: bool) -> Result<Value, String> {
        let mut state = DeviceState::new(self.data_dir());
        choose(
            &mut state,
            engine_embedded::MESH_CONFIG_FEATURES,
            network,
            on,
        )?;
        self.mesh_native()
    }
}

/// Saves the switch. The session's `Apply` is not performed here (see the module).
fn choose(
    state: &mut DeviceState,
    features: &[&str],
    network: &str,
    on: bool,
) -> Result<(), String> {
    let (mut session, _) = state.open_session(features)?;
    let effects = session
        .set_native_choice(network, on)
        .map_err(|error| error.to_string())?;
    for effect in effects {
        if let Effect::Save(bytes) = effect {
            state.save_session(bytes.expose())?;
        }
    }
    Ok(())
}

fn answer(session: &Session, features: &[&str], status: &Value) -> Value {
    let device = session.status();
    let control = match (device.phase, device.link) {
        (Phase::Revoked, _) => "revoked",
        (_, Link::Offline) => "offline",
        _ => "ok",
    };
    let networks: Vec<Value> = session
        .native_configured()
        .into_iter()
        .map(|(id, configured)| {
            let args = json!({
                "kind": "managed",
                "configured": configured,
                "status": engine_native(status, &id),
                "features": features,
                "choice": session.native_choice(&id),
                "control": control,
            });
            json!({ "id": id, "view": client_view::mesh::native::view(&args) })
        })
        .collect();
    json!({ "ok": true, "networks": networks })
}

/// The `native` section the engine's `mesh_status` gives the network `id` (contract §7.8), `null` without one.
fn engine_native(status: &Value, id: &str) -> Value {
    let listed = status["networks"].as_array().into_iter().flatten();
    listed
        .chain(std::iter::once(&status["network"]))
        .find(|network| network["id"] == id)
        .map_or(Value::Null, |network| network["native"].clone())
}

#[cfg(test)]
#[path = "tests/managed.rs"]
mod tests;
