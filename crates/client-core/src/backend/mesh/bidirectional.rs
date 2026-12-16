//! Bidirectional custom paths and the waypoint owner's setting (`docs/architecture/mesh-client.md`, 双向路径).
//!
//! Two things are kept here, both for kernel 0.6 (`mesh_path_bidirectional`):
//!
//! - the guard on a window's `mesh_set_paths` ([`prepare_paths`]): a list that asks for a bidirectional path, or a
//!   saved network that already holds one, is sent only to an engine that lists the capability; an entry that leaves
//!   the flag out keeps what the saved network says, so that no window drops a flag it cannot show;
//! - the owner's setting 「作为双向途经点」 (`mesh_set_bidirectional_waypoint`), kept in the saved network's
//!   `node.bidirectional_waypoint` the way the relay switch is kept in `node.relay` (`relay.rs`): the engine goes
//!   first, the saved copy second, and the old setting is sent back when the file cannot be written.

use std::net::IpAddr;
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Map, Value};

use super::relay::{is_full_node, refusal, saved_relay, waypoint_relay};
use super::{gate_for, load, not_found, store, took_effect, SavedNetwork, ENABLED};

const FLAG: &str = "bidirectional";
const SETTING: &str = "bidirectional_waypoint";
const KEY_BYTES: usize = 32;

/// The engine does not take bidirectional paths, or the saved network holds some it could not keep.
pub const UNSUPPORTED: &str = "bidirectional_unsupported";

fn is_true(entry: &Value) -> bool {
    entry.get(FLAG).and_then(Value::as_bool) == Some(true)
}

/// The target of a path entry: its kind (`to_peer` or `to_subnet`) and text.
fn target_of(entry: &Value) -> Option<(&'static str, &str)> {
    ["to_peer", "to_subnet"].into_iter().find_map(|kind| {
        entry
            .get(kind)
            .and_then(Value::as_str)
            .map(|target| (kind, target))
    })
}

fn saved_paths(config: &Value) -> &[Value] {
    config
        .get("routing")
        .and_then(|routing| routing.get("paths"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// `incoming` with the flag of the saved path to the same target given to an entry that does not say. A window that
/// cannot show the option (it sends no `bidirectional`) therefore never turns a bidirectional path into a one-way one;
/// one that can sends the flag every time, `false` included.
fn carry_flags(saved: &[Value], incoming: &[Value]) -> Vec<Value> {
    incoming
        .iter()
        .map(|entry| {
            let mut entry = entry.clone();
            let silent = entry.get(FLAG).is_none();
            let kept = target_of(&entry).is_some_and(|target| {
                saved
                    .iter()
                    .any(|old| is_true(old) && target_of(old) == Some(target))
            });
            if let (true, true, Some(object)) = (silent, kept, entry.as_object_mut()) {
                object.insert(FLAG.into(), json!(true));
            }
            entry
        })
        .collect()
}

/// The list a window's `mesh_set_paths` may send, or the refusal that stops it. `capable` tells whether the running
/// engine lists `mesh_path_bidirectional` and `mesh_set_paths`; it is asked only when the answer matters (a
/// bidirectional entry in the list or in the saved network). Without the capability nothing is sent: an old engine
/// cannot edit a list with a bidirectional path, and a list without the flag would drop it (`bidirectional_unsupported`).
/// A flag that is not a boolean, or a bidirectional entry without waypoints, is `bidirectional_invalid`. A network that
/// is not saved here, or a saved file that cannot be read, leaves the list as it is (the save answers that itself).
pub fn prepare_paths(
    dir: &Path,
    name: &str,
    paths: Value,
    capable: impl FnOnce() -> bool,
) -> Result<Value, Value> {
    let Some(incoming) = paths.as_array() else {
        return Ok(paths);
    };
    let Some(saved) = load(dir)
        .ok()
        .and_then(|networks| networks.into_iter().find(|network| network.name == name))
    else {
        return Ok(paths);
    };
    for entry in incoming {
        let Some(flag) = entry.get(FLAG) else {
            continue;
        };
        let via_empty = entry
            .get("via")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
        match flag.as_bool() {
            None => {
                return Err(refusal(
                    "bidirectional_invalid",
                    "bidirectional must be true or false",
                ))
            }
            Some(true) if via_empty => {
                return Err(refusal(
                    "bidirectional_invalid",
                    "a bidirectional path needs waypoints",
                ))
            }
            Some(_) => {}
        }
    }
    let current = saved_paths(&saved.config);
    let next = carry_flags(current, incoming);
    let involved = next.iter().any(is_true) || current.iter().any(is_true);
    if involved && !capable() {
        return Err(refusal(
            UNSUPPORTED,
            "the engine does not take bidirectional paths",
        ));
    }
    Ok(Value::Array(next))
}

/// A window's `mesh_set_bidirectional_waypoint`: the network and the whole setting it replaces.
#[derive(Debug, Clone, PartialEq)]
pub struct WaypointEdit {
    pub network: String,
    pub setting: Value,
}

/// The waypoint edit `request` asks for; `None` for any other request or one without its network or setting.
pub fn waypoint_edit(request: &Value) -> Option<WaypointEdit> {
    if request.get("cmd")?.as_str()? != "mesh_set_bidirectional_waypoint" {
        return None;
    }
    Some(WaypointEdit {
        network: request.get("network")?.as_str()?.to_string(),
        setting: request.get(SETTING)?.clone(),
    })
}

/// The setting a configuration holds: `{ enabled, grants }`, off and without grants when it says nothing.
fn saved_setting(config: &Value) -> Value {
    let saved = config.get("node").and_then(|node| node.get(SETTING));
    json!({
        "enabled": saved.and_then(|saved| saved.get("enabled")).and_then(Value::as_bool).unwrap_or(false),
        "grants": saved.and_then(|saved| saved.get("grants")).filter(|grants| grants.is_array()).cloned().unwrap_or_else(|| json!([])),
    })
}

/// Whether the saved network has the waypoint setting turned on: such a network must stay in secure mode, because the
/// engine rejects the whole configuration otherwise.
pub(super) fn waypoint_enabled(config: &Value) -> bool {
    saved_setting(config)["enabled"] == json!(true)
}

fn is_default(setting: &Value) -> bool {
    setting["enabled"] == json!(false) && setting["grants"].as_array().is_none_or(Vec::is_empty)
}

/// Whether a configuration runs in secure mode (the kernel's `network.secure_mode`, else by `network.kind`), and does
/// not turn the cipher off.
fn is_secure(config: &Value) -> bool {
    let network = &config["network"];
    network["secure_mode"]
        .as_bool()
        .unwrap_or(network["kind"] != "legacy")
        && network["cipher"] != "none"
}

/// What the snapshot's `network.waypoint` says about the saved network, for the setting's page: the saved setting
/// (`enabled`, `grants` as `{ memberKey, kind, target }`) and what the kernel asks for before it may be turned on
/// (`secure`, `fullNode`, `relay`, `waypointRelay`). `null` for a network that is not saved here.
pub fn summary(saved: Option<&SavedNetwork>) -> Value {
    let Some(saved) = saved else {
        return Value::Null;
    };
    let setting = saved_setting(&saved.config);
    let grants: Vec<Value> = setting["grants"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|grant| {
            let (kind, target) = target_of(grant)?;
            Some(json!({
                "memberKey": grant.get("member_key").and_then(Value::as_str)?,
                "kind": if kind == "to_peer" { "peer" } else { "subnet" },
                "target": target,
            }))
        })
        .collect();
    json!({
        "enabled": setting["enabled"],
        "grants": grants,
        "secure": is_secure(&saved.config),
        "fullNode": is_full_node(&saved.config),
        "relay": saved_relay(&saved.config),
        "waypointRelay": waypoint_relay(&saved.config),
    })
}

/// A network in CIDR form: the address, the prefix and the address family's width.
fn parse_network(text: &str) -> Option<(IpAddr, u8)> {
    let (address, prefix) = text.split_once('/')?;
    let address: IpAddr = address.parse().ok()?;
    let width = if address.is_ipv4() { 32 } else { 128 };
    let prefix: u8 = prefix.parse().ok().filter(|prefix| *prefix <= width)?;
    Some((address, prefix))
}

fn as_bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => u128::from(u32::from(address)),
        IpAddr::V6(address) => u128::from(address),
    }
}

/// The mask of the first `prefix` bits of an address that is `width` bits wide.
fn mask(prefix: u8, width: u32) -> u128 {
    let host = width - u32::from(prefix);
    let all = if width == 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    all & !(1u128.checked_shl(host).map_or(u128::MAX, |bit| bit - 1))
}

fn width_of(address: IpAddr) -> u32 {
    if address.is_ipv4() {
        32
    } else {
        128
    }
}

/// Whether two networks of one family overlap: the shorter prefix contains the other.
fn overlaps(a: (IpAddr, u8), b: (IpAddr, u8)) -> bool {
    if a.0.is_ipv4() != b.0.is_ipv4() {
        return false;
    }
    let shorter = a.1.min(b.1);
    let mask = mask(shorter, width_of(a.0));
    as_bits(a.0) & mask == as_bits(b.0) & mask
}

fn invalid(detail: impl Into<String>) -> Value {
    refusal("waypoint_invalid", detail)
}

/// This device's virtual address in the saved configuration: `node.address` as an address and its network.
fn own_address(config: &Value) -> Option<(IpAddr, u8)> {
    let text = config.get("node")?.get("address")?.as_str()?;
    if let Some(network) = parse_network(text) {
        return Some(network);
    }
    let address: IpAddr = text.parse().ok()?;
    Some((address, width_of(address) as u8))
}

/// One grant in the kernel's form `{ member_key, to_peer | to_subnet }`, checked: the key is a standard base64 of 32
/// bytes (the encoding of `self.staticKey`), the target is one address (not this device's own) or one network written
/// canonically that does not overlap this network's own segment. The kernel checks the address ranges.
fn grant(entry: &Value, config: &Value) -> Result<Value, Value> {
    let Some(object) = entry.as_object() else {
        return Err(invalid("a grant must be an object"));
    };
    if object
        .keys()
        .any(|key| !["member_key", "to_peer", "to_subnet"].contains(&key.as_str()))
    {
        return Err(invalid("a grant has a field the kernel does not know"));
    }
    let key = object
        .get("member_key")
        .and_then(Value::as_str)
        .filter(|key| {
            STANDARD
                .decode(key)
                .is_ok_and(|bytes| bytes.len() == KEY_BYTES)
        })
        .ok_or_else(|| invalid("member_key must be the member's verified static key"))?;
    let own = own_address(config);
    let target = match (object.get("to_peer"), object.get("to_subnet")) {
        (Some(peer), None) => {
            let address: IpAddr = peer
                .as_str()
                .and_then(|peer| peer.parse().ok())
                .ok_or_else(|| invalid("to_peer must be one address"))?;
            if own.is_some_and(|(own, _)| own == address) {
                return Err(invalid("to_peer must not be this device's own address"));
            }
            json!({ "to_peer": address.to_string() })
        }
        (None, Some(subnet)) => {
            let network = subnet
                .as_str()
                .and_then(parse_network)
                .ok_or_else(|| invalid("to_subnet must be a network such as 192.0.2.0/24"))?;
            let host = as_bits(network.0) & !mask(network.1, width_of(network.0));
            if host != 0 {
                return Err(invalid("to_subnet must not have host bits set"));
            }
            if own.is_some_and(|own| overlaps(own, network)) {
                return Err(invalid(
                    "to_subnet must not overlap this network's own segment",
                ));
            }
            json!({ "to_subnet": format!("{}/{}", network.0, network.1) })
        }
        _ => return Err(invalid("a grant names one of to_peer and to_subnet")),
    };
    let mut grant = Map::new();
    grant.insert("member_key".into(), json!(key));
    grant.extend(target.as_object().cloned().unwrap_or_default());
    Ok(Value::Object(grant))
}

/// The setting as the kernel takes it, checked, with no repeated grant; or the refusal.
fn checked(setting: &Value, config: &Value) -> Result<Value, Value> {
    let Some(object) = setting.as_object() else {
        return Err(invalid("the setting must be an object"));
    };
    if object.keys().any(|key| key != "enabled" && key != "grants") {
        return Err(invalid("the setting has a field the kernel does not know"));
    }
    let enabled = match object.get("enabled") {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| invalid("enabled must be true or false"))?,
    };
    let entries = match object.get("grants") {
        None => &[][..],
        Some(Value::Array(entries)) => entries.as_slice(),
        Some(_) => return Err(invalid("grants must be a list")),
    };
    let mut grants: Vec<Value> = Vec::new();
    for entry in entries {
        let grant = grant(entry, config)?;
        if !grants.contains(&grant) {
            grants.push(grant);
        }
    }
    if enabled {
        if !is_full_node(config) {
            return Err(refusal(
                "waypoint_not_full",
                "only a full node serves as a bidirectional waypoint",
            ));
        }
        if !is_secure(config) {
            return Err(refusal(
                "waypoint_not_secure",
                "a bidirectional waypoint needs secure mode",
            ));
        }
        if !saved_relay(config) {
            return Err(refusal("waypoint_relay_off", "node.relay is off"));
        }
        if !waypoint_relay(config) {
            return Err(refusal(
                "waypoint_forward_off",
                "node.waypoint_relay is off",
            ));
        }
    }
    Ok(json!({ "enabled": enabled, "grants": grants }))
}

/// `config` with `node.bidirectional_waypoint` set, the rest as it was.
fn with_setting(config: &Value, setting: &Value) -> Value {
    let mut next = config.clone();
    if let Some(object) = next.as_object_mut() {
        let node = object.entry("node").or_insert_with(|| json!({}));
        if !node.is_object() {
            *node = json!({});
        }
        node[SETTING] = setting.clone();
    }
    next
}

fn set(name: &str, setting: &Value) -> Value {
    json!({ "cmd": "mesh_set_bidirectional_waypoint", "network": name, SETTING: setting })
}

/// Sets a saved network's bidirectional waypoint setting, in a running engine (`mesh_set_bidirectional_waypoint`) and in
/// the saved configuration (`node.bidirectional_waypoint`), so that the next join and start keep it. The whole setting
/// is replaced each time; `{ enabled: false, grants: [] }` clears it.
///
/// The setting is checked first ([`checked`]; the refusals are `waypoint_invalid` and, for turning it on, the unmet
/// prerequisite: `waypoint_not_full`, `waypoint_not_secure`, `waypoint_relay_off`, `waypoint_forward_off`; saving never
/// changes `node.relay` or `node.waypoint_relay`). Without `capable` (the engine lists `mesh_path_bidirectional` and
/// the command) only the default setting passes, and only as a no-op: `waypoint_unsupported`. The engine goes next;
/// its refusal is answered and nothing is saved. When the saved copy cannot be written the old setting is sent back,
/// and the answer is `waypoint_not_saved`; when the engine does not take that either, `waypoint_not_restored`: the engine
/// keeps the new setting until it stops. With no engine answering only the file changes. A network that is not saved
/// here is `mesh.not_found`.
pub fn save_waypoint(
    dir: &Path,
    name: &str,
    setting: &Value,
    capable: bool,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    gate_for(ENABLED)?;
    let networks = load(dir)?;
    let saved = networks
        .iter()
        .find(|network| network.name == name)
        .ok_or_else(|| not_found(name))?;
    let next = match checked(setting, &saved.config) {
        Ok(next) => next,
        Err(refused) => return Ok(refused),
    };
    let old = saved_setting(&saved.config);
    if !capable {
        if is_default(&next) && is_default(&old) {
            return Ok(json!({ "ok": true }));
        }
        return Ok(refusal(
            "waypoint_unsupported",
            "the engine does not take a bidirectional waypoint setting",
        ));
    }
    let mut answer = json!({ "ok": true });
    let mut sent = false;
    if let Some(reply) = request(set(name, &next)) {
        if !took_effect(&reply) {
            return Ok(reply);
        }
        answer = reply;
        sent = true;
    }
    let stored: Vec<SavedNetwork> = networks
        .iter()
        .map(|network| SavedNetwork {
            config: if network.name == name {
                with_setting(&network.config, &next)
            } else {
                network.config.clone()
            },
            ..network.clone()
        })
        .collect();
    if let Err(error) = store(dir, &stored) {
        let back = !sent || request(set(name, &old)).is_none_or(|reply| took_effect(&reply));
        let code = if back {
            "waypoint_not_saved"
        } else {
            "waypoint_not_restored"
        };
        return Ok(refusal(code, error));
    }
    Ok(answer)
}
