//! The windows' commands for the native protocol switch of the managed networks: `mesh_native` and `set_mesh_native`.
//! They read and write the saved device state ([`super::device_state`]) under the backend's lock; what a window shows
//! is `view.mesh_native`'s answer for each network, so that no window decides anything itself.
//!
//! They act on the live session of the device driver ([`super::device`]), which gives the engine what a switch
//! changes.

use std::collections::BTreeMap;

use client_mesh_device::{Link, Phase, Session};
use outbound_mesh::control_device::TAG_PREFIX;
use serde_json::{json, Value};

use super::super::Backend;

impl Backend {
    /// `{"ok": true, "networks": [{"id", "view"}]}`, `view` being the answer of `view.mesh_native`. A network without
    /// a switch is listed too, with `view.visible` false. Empty for a device that never enrolled and while the engine
    /// lacks the capability; a saved state that cannot be read is an error.
    pub(crate) fn mesh_native(&mut self) -> Result<Value, String> {
        let features = engine_embedded::MESH_CONFIG_FEATURES;
        let dir = self.data_dir();
        let configured = self.mesh_device.load(&dir, features)?.native_configured();
        // `mesh_status` describes one network, by the name the kernel gives it. An engine that does not run answers
        // nothing: the view then says what is configured and chosen.
        let mut engine = BTreeMap::new();
        for (id, _) in configured {
            let name = format!("{TAG_PREFIX}{id}");
            let status = self
                .device_request(&json!({ "cmd": "mesh_status", "network": &name }))
                .and_then(Result::ok)
                .unwrap_or(Value::Null);
            engine.insert(id, engine_native(&status, &name));
        }
        let session = self.mesh_device.load(&dir, features)?;
        Ok(answer(session, features, &engine))
    }

    /// Turns this device's switch of `network` and answers as [`Backend::mesh_native`]. Where `view.confirm` is set,
    /// the window asks first: turning it off leaves the network.
    pub(crate) fn set_mesh_native(&mut self, network: &str, on: bool) -> Result<Value, String> {
        let dir = self.data_dir();
        self.mesh_device
            .choose(&dir, engine_embedded::MESH_CONFIG_FEATURES, network, on)?;
        self.mesh_native()
    }
}

/// `engine` holds the engine's `native` section by network ID.
fn answer(session: &Session, features: &[&str], engine: &BTreeMap<String, Value>) -> Value {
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
                "status": engine.get(&id),
                "features": features,
                "choice": session.native_choice(&id),
                "control": control,
            });
            json!({ "id": id, "view": client_view::mesh::native::view(&args) })
        })
        .collect();
    json!({ "ok": true, "networks": networks })
}

/// The `native` section (contract §7.8) of an answer about the network the kernel calls `name`, `null` without one.
fn engine_native(status: &Value, name: &str) -> Value {
    let network = &status["network"];
    if network["id"] == name {
        network["native"].clone()
    } else {
        Value::Null
    }
}

#[cfg(test)]
#[path = "tests/managed.rs"]
mod tests;
