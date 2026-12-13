//! The per-network switch 「为其他成员转发」 (`docs/architecture/mesh-client.md`, 为其他成员转发): the saved choice,
//! the edit a window sends (`mesh_set_relay`) and the re-apply after a network joins.
//!
//! The kernel keeps the switch only in the running engine (core `docs/protocols/intranet-mesh.md` §14.2), so the
//! choice is kept in the saved network's `node.relay`, the field the kernel reads when the network starts, exactly
//! as custom paths and the policy are kept in `routing` ([`super::save_routing`]). A desktop that never chose
//! relays for nobody (`node.relay: false`, [`super::default_listen`]). After every join the saved value is sent
//! to the engine again, because an engine that outlives a runtime holds the value of the earlier configuration.

use std::path::Path;

use serde_json::{json, Value};

use super::{
    gate_for, load, not_found, store, took_effect, SavedNetwork, ENABLED, LISTENS_BY_DEFAULT,
};

/// A window's `mesh_set_relay`: the network and the value it sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayEdit {
    pub network: String,
    pub enabled: bool,
}

/// The relay edit `request` asks for; `None` for any other request or one without its network or boolean (the engine
/// answers those itself).
pub fn relay_edit(request: &Value) -> Option<RelayEdit> {
    if request.get("cmd")?.as_str()? != "mesh_set_relay" {
        return None;
    }
    Some(RelayEdit {
        network: request.get("network")?.as_str()?.to_string(),
        enabled: request.get("enabled")?.as_bool()?,
    })
}

/// Whether a saved configuration is a full node: no `node.role`, or `full`. An access node never relays.
fn is_full_node(config: &Value) -> bool {
    config
        .get("node")
        .and_then(|node| node.get("role"))
        .is_none_or(|role| role == "full")
}

/// What a saved configuration says about relaying: `node.relay`, off when it says nothing (a desktop's default).
pub fn saved_relay(config: &Value) -> bool {
    config
        .get("node")
        .and_then(|node| node.get("relay"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Whether the configuration turns `node.waypoint_relay` on: the kernel then keeps relaying on.
fn waypoint_relay(config: &Value) -> bool {
    config
        .get("node")
        .and_then(|node| node.get("waypoint_relay"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `config` with `node.relay` set, the rest as it was.
fn with_relay(config: &Value, enabled: bool) -> Value {
    let mut next = config.clone();
    if let Some(object) = next.as_object_mut() {
        let node = object.entry("node").or_insert_with(|| json!({}));
        if !node.is_object() {
            *node = json!({});
        }
        node["relay"] = json!(enabled);
    }
    next
}

fn refusal(code: &str, detail: impl Into<String>) -> Value {
    json!({ "ok": false, "error": { "code": code, "detail": detail.into() } })
}

/// The engine's refusal of `mesh_set_relay` in the codes the windows word: `invalid_argument` carries the reason in
/// its `detail` (core §14.2), so the two reasons that the user can act on get codes of their own
/// (`mesh.failure.relay_waypoint_on`, `mesh.failure.relay_not_full`). Any other answer is returned as it is.
fn mapped(answer: Value) -> Value {
    let error = answer.get("error");
    let code = error
        .and_then(|error| error.get("code"))
        .and_then(Value::as_str);
    if code != Some("invalid_argument") {
        return answer;
    }
    let detail = error
        .and_then(|error| error.get("detail"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if detail.contains("waypoint_relay") {
        refusal("relay_waypoint_on", detail)
    } else if detail.contains("do not relay") {
        refusal("relay_not_full", detail)
    } else {
        answer
    }
}

fn set(name: &str, enabled: bool) -> Value {
    json!({ "cmd": "mesh_set_relay", "network": name, "enabled": enabled })
}

/// Sets whether a saved network relays for other members, in a running engine (`mesh_set_relay`) and in the saved
/// configuration (`node.relay`), so that the next join and start keep it. The engine goes first; its refusal is
/// answered (mapped by [`mapped`]) and nothing is saved. When the saved copy cannot be written, the old value is sent
/// back, and the answer is `relay_not_saved`; when the engine does not take that either, `relay_not_restored`: the
/// engine keeps the new value until it stops. With no engine answering only the file changes.
///
/// Only a desktop's full node has the switch (`relay_not_full`), and a configuration with `node.waypoint_relay`
/// cannot turn it off (`relay_waypoint_on`); both are answered before the engine is asked. A network that is not saved
/// here (one the user's own profile names) is `mesh.not_found`.
pub fn save_relay(
    dir: &Path,
    name: &str,
    enabled: bool,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    gate_for(ENABLED)?;
    let networks = load(dir)?;
    let saved = networks
        .iter()
        .find(|network| network.name == name)
        .ok_or_else(|| not_found(name))?;
    if !LISTENS_BY_DEFAULT || !is_full_node(&saved.config) {
        return Ok(refusal(
            "relay_not_full",
            "only a full node on a desktop forwards for other members",
        ));
    }
    if !enabled && waypoint_relay(&saved.config) {
        return Ok(refusal(
            "relay_waypoint_on",
            "node.waypoint_relay is on in the network configuration",
        ));
    }
    let old = saved_relay(&saved.config);
    let mut answer = json!({ "ok": true });
    let mut sent = false;
    if let Some(reply) = request(set(name, enabled)) {
        if !took_effect(&reply) {
            return Ok(mapped(reply));
        }
        answer = reply;
        sent = true;
    }
    let next: Vec<SavedNetwork> = networks
        .iter()
        .map(|network| SavedNetwork {
            config: if network.name == name {
                with_relay(&network.config, enabled)
            } else {
                network.config.clone()
            },
            ..network.clone()
        })
        .collect();
    if let Err(error) = store(dir, &next) {
        let back = !sent || request(set(name, old)).is_none_or(|reply| took_effect(&reply));
        let code = if back {
            "relay_not_saved"
        } else {
            "relay_not_restored"
        };
        return Ok(refusal(code, error));
    }
    Ok(answer)
}

/// Sends the engine the saved value of a network that has just joined (`mesh_set_relay`), for a desktop's full node.
/// Nothing is sent for a phone or an access node, nor for an off value with `node.waypoint_relay` on (the kernel keeps
/// relaying on and would refuse). An engine without the command (`unsupported`) is left alone. Answers the refusal
/// of any other kind, in [`mapped`] form; a refusal never fails the join, because the page shows the engine's own
/// value (`self.relay`).
pub(super) fn reapply(
    config: &Value,
    name: &str,
    request: &mut impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let enabled = saved_relay(config);
    if !LISTENS_BY_DEFAULT || !is_full_node(config) || (!enabled && waypoint_relay(config)) {
        return None;
    }
    let reply = request(set(name, enabled))?;
    let unsupported = reply
        .get("error")
        .and_then(|error| error.get("code"))
        .and_then(Value::as_str)
        == Some("unsupported");
    (!took_effect(&reply) && !unsupported).then(|| mapped(reply))
}
