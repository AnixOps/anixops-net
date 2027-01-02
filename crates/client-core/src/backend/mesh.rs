//! The 组网 (mesh) networks this client saved (docs/architecture/mesh-client.md; networkcore_anixops
//! docs/architecture/mesh-module.md, 配置): each the kernel's `config_version: 1` configuration with its secret, in an
//! owner-only file beside the state. Every saved network that is joined goes into the engine's profile as a
//! `{"type":"mesh"}` outbound; the engine sends the network's routes to it ahead of the rules (R23), so no rule names
//! it. Joining, leaving, saving and removing also go to a running engine directly, without a restart. Windows never
//! see a secret: [`summaries`] leaves it out. On Windows the file is sealed for the Windows account with Data
//! Protection, as the LAN share's password is. On Android it is sealed with AES-GCM under a key the Android Keystore
//! wraps ([`set_key_source`]); without the key nothing is read or written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(target_os = "android")]
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::mesh_only;

mod bidirectional;
#[cfg(not(target_vendor = "apple"))]
pub(crate) mod device;
#[cfg(not(target_vendor = "apple"))]
pub mod device_state;
mod dns;
pub(crate) mod edit;
mod listen;
#[cfg(not(target_vendor = "apple"))]
mod managed;
#[cfg(test)]
#[path = "mesh_listen_tests.rs"]
mod mesh_listen_tests;
#[cfg(not(target_vendor = "apple"))]
pub mod native;
mod relay;
mod status;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "mesh/tests/bidirectional.rs"]
mod tests_bidirectional;
#[cfg(test)]
#[path = "mesh/tests/gate.rs"]
mod tests_gate;
#[cfg(test)]
#[path = "mesh/tests/relay.rs"]
mod tests_relay;

pub use self::bidirectional::{
    prepare_paths, save_waypoint, waypoint_edit, WaypointEdit,
    UNSUPPORTED as BIDIRECTIONAL_UNSUPPORTED,
};
#[cfg(test)]
#[path = "mesh/tests/dns.rs"]
mod tests_dns;

pub use self::dns::{dns_edit, save_dns, saved_dns, with_default_dns, DnsEdit};
use self::listen::{default_listen, port_is_free, taken_ports, with_default_listen};
pub use self::relay::{relay_edit, save_relay, saved_relay, RelayEdit};
pub use self::status::*;

/// The running tunnel's status and separate capability reply for a mesh page.
#[derive(Serialize)]
pub(crate) struct StatusWithCapabilities {
    pub status: Value,
    pub capabilities: Option<Value>,
}

/// The file under the client's data folder.
#[cfg(not(windows))]
pub const FILE: &str = "mesh-networks.json";
/// The file under the client's data folder, sealed for this Windows account.
#[cfg(windows)]
pub const FILE: &str = "mesh-networks.dpapi";
#[cfg(windows)]
const WHAT: &str = "mesh networks file";

/// The file under the client's data folder, sealed with the Keystore-wrapped key. A plain [`FILE`] left by an older
/// version is read once, sealed into this file, and deleted.
#[cfg(any(target_os = "android", test))]
pub const SEALED_FILE: &str = "mesh-networks.sealed";
#[cfg(any(target_os = "android", test))]
const SEALED_WHAT: &str = "mesh networks file";

/// The device's instance ID file under the client's data folder, beside [`FILE`].
pub const INSTANCE_FILE: &str = "mesh-instance-id";

/// The key of the selected node in the routing section [`with_outbounds`] builds for a profile without one.
pub const NODE_KEY: &str = "node";

/// One saved network.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedNetwork {
    /// `network.name`: the network's id in the status snapshot.
    pub name: String,
    /// Joined by this device: the network goes into the profile.
    pub joined: bool,
    /// The configuration, `network.secret` included.
    pub config: Value,
}

/// A saved network as a window sees it: no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSummary {
    pub name: String,
    pub joined: bool,
    /// `forward_secrecy`, `standard` or `none`, as the status snapshot words it.
    pub security: &'static str,
    pub peers: usize,
    /// `node.address`, when the configuration fixes one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

pub fn path(dir: &Path) -> PathBuf {
    #[cfg(target_os = "android")]
    return dir.join(SEALED_FILE);
    #[cfg(not(target_os = "android"))]
    dir.join(FILE)
}

/// Where the Keystore-wrapped key comes from: called until it succeeds, then the key is kept for the process.
#[cfg(target_os = "android")]
type KeySource = Box<dyn Fn() -> Result<desktop_mitm::sessions::SessionKey, String> + Send + Sync>;

#[cfg(target_os = "android")]
struct KeySlot {
    source: Option<KeySource>,
    key: Option<desktop_mitm::sessions::SessionKey>,
}

#[cfg(target_os = "android")]
static KEY: Mutex<KeySlot> = Mutex::new(KeySlot {
    source: None,
    key: None,
});

/// Android: names where the file's key comes from (the platform's Keystore); the client calls it once before the
/// backend opens. Until it is called, or while the source fails, [`load`] and [`store`] refuse.
#[cfg(target_os = "android")]
pub fn set_key_source(source: KeySource) {
    if let Ok(mut slot) = KEY.lock() {
        slot.source = Some(source);
        slot.key = None;
    }
}

#[cfg(target_os = "android")]
fn file_key() -> Result<desktop_mitm::sessions::SessionKey, String> {
    let mut slot = KEY
        .lock()
        .map_err(|_| "the mesh networks file key is not available".to_string())?;
    if let Some(key) = &slot.key {
        return Ok(key.clone());
    }
    let source = slot
        .source
        .as_ref()
        .ok_or_else(|| "the mesh networks file key is not available".to_string())?;
    let key = source()
        .map_err(|error| format!("the mesh networks file key is not available: {error}"))?;
    slot.key = Some(key.clone());
    Ok(key)
}

/// Seals `bytes` for the file.
#[cfg(any(target_os = "android", test))]
fn seal(bytes: &[u8], key: Option<&desktop_mitm::sessions::SessionKey>) -> Result<Vec<u8>, String> {
    key.ok_or_else(|| "the mesh networks file key is not available".to_string())?
        .seal(bytes, SEALED_WHAT)
}

/// Opens sealed bytes with `key`. No key, a wrong key or damage is an error, never an empty list.
#[cfg(any(target_os = "android", test))]
fn open(bytes: &[u8], key: Option<&desktop_mitm::sessions::SessionKey>) -> Result<Vec<u8>, String> {
    key.ok_or_else(|| "the mesh networks file key is not available".to_string())?
        .open(bytes, SEALED_WHAT)
}

/// Whether `bytes` are a legacy plain file: JSON whose first non-blank byte is `[`.
#[cfg(any(target_os = "android", test))]
fn is_legacy_plain(bytes: &[u8]) -> bool {
    bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'[')
}

/// Android's [`load`]: the sealed file, else the legacy plain one (sealed into the sealed file at once when the
/// key is there, and the plain file deleted). A failure leaves every file as it was.
#[cfg(any(target_os = "android", test))]
fn load_sealed(
    dir: &Path,
    key: Option<&desktop_mitm::sessions::SessionKey>,
) -> Result<Vec<SavedNetwork>, String> {
    let sealed = dir.join(SEALED_FILE);
    let plain = dir.join(FILE);
    match fs::read(&sealed) {
        Ok(bytes) => {
            let bytes = open(&bytes, key)?;
            return serde_json::from_slice(&bytes)
                .map_err(|error| format!("the mesh networks file is not valid: {error}"));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("the mesh networks file could not be read: {error}")),
    }
    let bytes = match fs::read(&plain) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("the mesh networks file could not be read: {error}")),
    };
    if !is_legacy_plain(&bytes) {
        return Err("the mesh networks file is not valid".to_string());
    }
    let networks: Vec<SavedNetwork> = serde_json::from_slice(&bytes)
        .map_err(|error| format!("the mesh networks file is not valid: {error}"))?;
    // Sealed at once when the key is there; the networks stay readable when it is not, and nothing is written.
    if key.is_some() {
        let _ = store_sealed(dir, &networks, key);
    }
    Ok(networks)
}

/// Android's [`store`]: seals with `key` (no key: nothing is written), then deletes a legacy plain file.
#[cfg(any(target_os = "android", test))]
fn store_sealed(
    dir: &Path,
    networks: &[SavedNetwork],
    key: Option<&desktop_mitm::sessions::SessionKey>,
) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(networks).map_err(|error| error.to_string())?;
    let bytes = seal(&bytes, key)?;
    desktop_mitm::sessions::write_private(&dir.join(SEALED_FILE), &bytes)
        .map_err(|error| format!("the mesh networks could not be saved: {error}"))?;
    match fs::remove_file(dir.join(FILE)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "the old mesh networks file could not be deleted: {error}"
        )),
    }
}

/// The saved networks; none when nothing was saved yet. A file that cannot be read or understood is an error, so
/// that the next save does not replace it with fewer networks.
pub fn load(dir: &Path) -> Result<Vec<SavedNetwork>, String> {
    #[cfg(target_os = "android")]
    return load_sealed(dir, file_key().ok().as_ref());
    #[cfg(not(target_os = "android"))]
    load_plain(dir)
}

#[cfg(not(target_os = "android"))]
fn load_plain(dir: &Path) -> Result<Vec<SavedNetwork>, String> {
    let bytes = match fs::read(path(dir)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("the mesh networks file could not be read: {error}")),
    };
    #[cfg(windows)]
    let bytes = super::session_key::crypt(&bytes, false, WHAT)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("the mesh networks file is not valid: {error}"))
}

/// Keeps `networks`, through a temporary file and a rename: owner-only, and on Windows and Android sealed.
pub fn store(dir: &Path, networks: &[SavedNetwork]) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return store_sealed(dir, networks, file_key().ok().as_ref());
    #[cfg(not(target_os = "android"))]
    store_plain(dir, networks)
}

#[cfg(not(target_os = "android"))]
fn store_plain(dir: &Path, networks: &[SavedNetwork]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(networks).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let bytes = super::session_key::crypt(&bytes, true, WHAT)?;
    desktop_mitm::sessions::write_private(&path(dir), &bytes)
        .map_err(|error| format!("the mesh networks could not be saved: {error}"))
}

/// Whether `answer`, a running engine's, says the command took effect.
fn took_effect(answer: &Value) -> bool {
    answer.get("ok") == Some(&Value::Bool(true))
}

/// Refuses saving and joining while the release gate is closed ([`ENABLED`]), for every caller (the windows'
/// commands, the engine requests and the platform shells alike); leaving and removing stay open so a device can always
/// clean up.
fn gate_for(open: bool) -> Result<(), String> {
    if open {
        Ok(())
    } else {
        Err(crate::refusal::coded(
            "mesh.disabled",
            "this build does not offer mesh networks",
        ))
    }
}

fn not_found(name: &str) -> String {
    crate::refusal::coded(
        "mesh.not_found",
        format!("no saved network is named {name}"),
    )
}

/// Saves a network (`config`, the kernel's `config_version: 1` structure with its secret) under `dir` and joins it,
/// leaving the network joined before: a device joins one at a time. A running engine ([`request`] answers `None`
/// while none runs) takes it at once (`mesh_save_network`, then `mesh_join`); the saved profile carries it from the
/// next start. Answers the engine's refusal when it refused, else `{"ok":true}`.
pub fn save_network(
    dir: &Path,
    config: Value,
    request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    save_network_gated(dir, config, ENABLED, request)
}

/// [`save_network`] with the release gate as a value, so that a test sees what a closed gate does: it refuses
/// before it saves anything or asks the engine.
fn save_network_gated(
    dir: &Path,
    config: Value,
    open: bool,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    gate_for(open)?;
    let name = validate(&config)?;
    let networks = load(dir)?;
    let before = networks
        .iter()
        .find(|network| network.joined && network.name != name)
        .map(|network| network.name.clone());
    // The network's own static key: the saved one stays, else the incoming valid one, else a new one.
    let existing = networks
        .iter()
        .find(|network| network.name == name)
        .map(|network| &network.config);
    let config = with_private_key(config, existing)?;
    let config = with_instance_id(config, &instance_id(dir)?);
    let config = with_default_listen(config, &saved(&networks, &name, Value::Null), &name);
    // A network the user adds resolves internal domain names unless the form turned that off.
    let config = if existing.is_none() {
        with_default_dns(config)
    } else {
        config
    };
    store(dir, &saved(&networks, &name, config.clone()))?;
    if let Some(before) = before {
        request(json!({ "cmd": "mesh_leave", "network": before }));
    }
    let saved = request(json!({ "cmd": "mesh_save_network", "config": config }));
    if let Some(refused) = saved.filter(|answer| !took_effect(answer)) {
        return Ok(refused);
    }
    let joined = request(json!({ "cmd": "mesh_join", "network": name }))
        .unwrap_or_else(|| json!({ "ok": true }));
    Ok(joined)
}

/// Tells a started engine to join every network saved as joined (`mesh_join`, which a network that runs already
/// ignores). The profile alone is not enough: the mesh engine is one per process and outlives a runtime for a grace
/// period, and a network the user left while it ran stays left in it ("a profile adopted again does not join a
/// network the user left"). Joined again while no engine ran, the choice was only saved, so a new runtime that takes
/// the old engine over would show the network as `not_joined` for good. Answers what the engine refused.
pub fn join_saved(
    networks: &[SavedNetwork],
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Vec<String> {
    let mut refused = Vec::new();
    for network in networks.iter().filter(|network| network.joined) {
        let answer = request(json!({ "cmd": "mesh_join", "network": network.name }));
        if let Some(answer) = answer.filter(|answer| !took_effect(answer)) {
            refused.push(format!("{}: {answer}", network.name));
        }
    }
    refused
}

/// Joins (leaving the network joined before) or leaves a saved network, in a running engine at once and in the
/// saved profile. The engine's refusal is answered and nothing is saved; with no engine running only the saved
/// choice changes.
pub fn set_joined(
    dir: &Path,
    name: &str,
    joined: bool,
    request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    set_joined_gated(dir, name, joined, ENABLED, request)
}

/// [`set_joined`] with the release gate as a value: joining is refused while it is closed, leaving is not.
fn set_joined_gated(
    dir: &Path,
    name: &str,
    joined: bool,
    open: bool,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    if joined {
        gate_for(open)?;
    }
    let networks = load(dir)?;
    let mut next = self::joined(&networks, name, joined).ok_or_else(|| not_found(name))?;
    // A network saved before keys or the instance ID existed gets them when it is joined; the engine is told
    // before it joins.
    let mut keyed_config = None;
    if joined {
        let taken = taken_ports(&next, name);
        let id = instance_id(dir)?;
        if let Some(network) = next.iter_mut().find(|network| network.name == name) {
            let mut config = network.config.clone();
            if !has_private_key(&config) {
                config = with_private_key(config, None)?;
            }
            let config = with_instance_id(config, &id);
            let mut config = default_listen(config, LISTENS_BY_DEFAULT, &taken, port_is_free);
            if config != network.config {
                // Only along with another change, so that joining a complete configuration sends the engine
                // nothing extra; such a one gets the policy at the next start ([`with_listen_defaults`]).
                config = with_default_policy(config);
                network.config = config.clone();
                keyed_config = Some(config);
            }
        }
    }
    if joined {
        for other in networks
            .iter()
            .filter(|network| network.joined && network.name != name)
        {
            request(json!({ "cmd": "mesh_leave", "network": other.name }));
        }
    }
    if let Some(config) = keyed_config {
        let saved = request(json!({ "cmd": "mesh_save_network", "config": config }));
        if let Some(refused) = saved.filter(|answer| !took_effect(answer)) {
            return Ok(refused);
        }
    }
    let cmd = if joined { "mesh_join" } else { "mesh_leave" };
    let answer =
        request(json!({ "cmd": cmd, "network": name })).unwrap_or_else(|| json!({ "ok": true }));
    if took_effect(&answer) {
        store(dir, &next)?;
    }
    Ok(answer)
}

/// The default path policy a configuration without `routing.policy` runs with.
pub const DEFAULT_POLICY: &str = "latency";

/// `config` naming [`DEFAULT_POLICY`] when it names no policy. The kernel's own default is `hops` (the reference
/// implementation's), so a configuration that says nothing has to be told what the pages show.
fn with_default_policy(config: Value) -> Value {
    let named = config
        .get("routing")
        .and_then(|routing| routing.get("policy"))
        .is_some();
    if named || !config.is_object() {
        return config;
    }
    with_routing(&config, None, Some(DEFAULT_POLICY))
}

/// The path policies the kernel takes (`mesh_set_policy`, `routing.policy`).
const POLICIES: [&str; 2] = ["latency", "hops"];

/// A window's `mesh_set_paths` or `mesh_set_policy`: the network, and the list of paths or the policy it sets.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutingEdit {
    pub network: String,
    pub paths: Option<Value>,
    pub policy: Option<String>,
}

/// The routing edit `request` asks for; `None` for any other request, or one that lacks its network or argument
/// (the engine answers those itself).
pub fn routing_edit(request: &Value) -> Option<RoutingEdit> {
    let network = request.get("network")?.as_str()?.to_string();
    match request.get("cmd")?.as_str()? {
        "mesh_set_paths" => Some(RoutingEdit {
            network,
            paths: Some(request.get("paths")?.clone()),
            policy: None,
        }),
        "mesh_set_policy" => Some(RoutingEdit {
            network,
            paths: None,
            policy: Some(request.get("policy")?.as_str()?.to_string()),
        }),
        _ => None,
    }
}

/// The custom paths and the policy a saved configuration holds: none and [`DEFAULT_POLICY`] when it names none.
fn routing_of(config: &Value) -> (Value, String) {
    let routing = config.get("routing");
    let paths = routing
        .and_then(|routing| routing.get("paths"))
        .filter(|paths| paths.is_array())
        .cloned()
        .unwrap_or_else(|| json!([]));
    let policy = routing
        .and_then(|routing| routing.get("policy"))
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_POLICY)
        .to_string();
    (paths, policy)
}

/// `config` with `routing.paths` and `routing.policy` set to what is given, the rest as it was.
fn with_routing(config: &Value, paths: Option<&Value>, policy: Option<&str>) -> Value {
    let mut next = config.clone();
    if let Some(object) = next.as_object_mut() {
        let routing = object.entry("routing").or_insert_with(|| json!({}));
        if !routing.is_object() {
            *routing = json!({});
        }
        if let Some(paths) = paths {
            routing["paths"] = paths.clone();
        }
        if let Some(policy) = policy {
            routing["policy"] = json!(policy);
        }
    }
    next
}

/// The engine's own refusal form, for an edit that was undone because it could not be saved: windows word the code
/// (`mesh.failure.routing_not_saved`) and keep `detail`, the write's error, for the log.
fn routing_not_saved(detail: String) -> Value {
    json!({ "ok": false, "error": { "code": "routing_not_saved", "detail": detail } })
}

/// The refusal for an edit that could be neither saved nor undone: the engine keeps the new value for this run and the
/// file holds the old one, which the next start uses (`mesh.failure.routing_not_restored`).
fn routing_not_restored(detail: String) -> Value {
    json!({ "ok": false, "error": { "code": "routing_not_restored", "detail": detail } })
}

/// Whether an undo request was taken: no engine to ask (`None`) leaves nothing to undo.
fn undone(answer: Option<Value>) -> bool {
    answer.is_none_or(|answer| took_effect(&answer))
}

/// Sets a saved network's custom paths (`paths`, the kernel's `routing.paths` list) and/or default policy
/// (`policy`, `latency` or `hops`), in a running engine (`mesh_set_paths`, `mesh_set_policy`) and in the saved
/// configuration, so that the next start (which injects the saved configuration into the profile) keeps them. The
/// engine only holds the change in memory until it stops, so the saved copy is the one that lasts.
///
/// The engine is told first; its refusal is answered and nothing is saved. When the saved copy cannot be written,
/// what the engine took is sent back to it (the paths and policy the file holds), and the answer is a refusal that
/// carries the write's error: the page and the file never disagree. When the engine does not take the undo either,
/// the answer is `routing_not_restored`: the engine keeps the new value until it stops and the file holds the old one.
/// With no engine answering only the file changes.
/// A network that is not saved here (one the user's own profile names) is `mesh.not_found`: its configuration is
/// not ours to change.
pub fn save_routing(
    dir: &Path,
    name: &str,
    paths: Option<Value>,
    policy: Option<&str>,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    gate_for(ENABLED)?;
    if paths.as_ref().is_some_and(|paths| !paths.is_array()) {
        return Err(crate::refusal::coded(
            "error.invalid_routing",
            "the paths must be a list",
        ));
    }
    if policy.is_some_and(|policy| !POLICIES.contains(&policy)) {
        return Err(crate::refusal::coded(
            "error.invalid_routing",
            "the policy must be latency or hops",
        ));
    }
    let networks = load(dir)?;
    let saved = networks
        .iter()
        .find(|network| network.name == name)
        .ok_or_else(|| not_found(name))?;
    let (old_paths, old_policy) = routing_of(&saved.config);
    let set_paths =
        |paths: &Value| json!({ "cmd": "mesh_set_paths", "network": name, "paths": paths });
    let set_policy =
        |policy: &str| json!({ "cmd": "mesh_set_policy", "network": name, "policy": policy });
    let mut answer = json!({ "ok": true });
    let mut paths_sent = false;
    if let Some(paths) = &paths {
        if let Some(reply) = request(set_paths(paths)) {
            if !took_effect(&reply) {
                return Ok(reply);
            }
            answer = reply;
        }
        paths_sent = true;
    }
    if let Some(policy) = policy {
        if let Some(reply) = request(set_policy(policy)) {
            if !took_effect(&reply) {
                if paths_sent && !undone(request(set_paths(&old_paths))) {
                    return Ok(routing_not_restored(
                        "the paths the engine took could not be set back".to_string(),
                    ));
                }
                return Ok(reply);
            }
            answer = reply;
        }
    }
    let next: Vec<SavedNetwork> = networks
        .iter()
        .map(|network| {
            if network.name == name {
                SavedNetwork {
                    config: with_routing(&network.config, paths.as_ref(), policy),
                    ..network.clone()
                }
            } else {
                network.clone()
            }
        })
        .collect();
    if let Err(error) = store(dir, &next) {
        let paths_back = !paths_sent || undone(request(set_paths(&old_paths)));
        let policy_back = policy.is_none() || undone(request(set_policy(&old_policy)));
        if !(paths_back && policy_back) {
            return Ok(routing_not_restored(error));
        }
        return Ok(routing_not_saved(error));
    }
    Ok(answer)
}

/// Removes a saved network and its secret, from a running engine too.
pub fn remove_network(
    dir: &Path,
    name: &str,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    let networks = load(dir)?;
    if !networks.iter().any(|network| network.name == name) {
        return Err(not_found(name));
    }
    let answer = request(json!({ "cmd": "mesh_remove_network", "network": name }));
    let next: Vec<_> = networks
        .into_iter()
        .filter(|network| network.name != name)
        .collect();
    store(dir, &next)?;
    Ok(answer.unwrap_or_else(|| json!({ "ok": true })))
}

/// `envelope` with the outbounds of the networks joined under `dir` ([`with_outbounds`]). Mesh is an extra, as
/// HTTPS decryption is: the envelope stays as it is when none is joined, and the second value says why the joined
/// ones were left out (the file could not be read, or the engine would refuse the result: one without the mesh
/// module).
pub fn with_joined(dir: &Path, envelope: String) -> (String, Option<String>) {
    joined_into(dir, envelope, ENABLED)
}

/// [`with_joined`] with the gate as a value, so that a test sees what an open gate hands the engine.
fn joined_into(dir: &Path, envelope: String, open: bool) -> (String, Option<String>) {
    if !open {
        return (envelope, None);
    }
    let networks = match load(dir) {
        Ok(networks) => networks,
        Err(error) => return (envelope, Some(error)),
    };
    let networks = match with_instance_ids(dir, networks) {
        Ok(networks) => networks,
        Err(error) => return (envelope, Some(error)),
    };
    let networks = match with_listen_defaults(dir, networks) {
        Ok(networks) => networks,
        Err(error) => return (envelope, Some(error)),
    };
    let Some(meshed) = serde_json::from_str::<Value>(&envelope)
        .ok()
        .and_then(|profile| with_outbounds(&profile, &outbounds(&networks)))
    else {
        return (envelope, None);
    };
    let mut meshed = meshed;
    set_allow_mesh(&mut meshed, open);
    let meshed = meshed.to_string();
    match engine_embedded::config::RuntimeConfig::from_json(meshed.as_bytes()) {
        Ok(_) => (meshed, None),
        Err(error) => (
            envelope,
            Some(format!(
                "mesh networks left out: the engine refused them: {}",
                error.message
            )),
        ),
    }
}

/// The network name `config` saves under, or why the configuration cannot be saved: it must be `config_version`
/// 1 with a `network.name` of 1–64 characters (no `/`, no line break) and a `network.secret`.
pub fn validate(config: &Value) -> Result<String, String> {
    if config.get("config_version").and_then(Value::as_u64) != Some(1) {
        return Err(crate::refusal::coded(
            "mesh.config_version",
            "the network configuration is not config_version 1",
        ));
    }
    let network = config.get("network").and_then(Value::as_object);
    let name = network
        .and_then(|network| network.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let count = name.chars().count();
    if count == 0 || count > 64 || name.contains('/') || name.contains(['\n', '\r']) {
        return Err(crate::refusal::coded(
            "mesh.name",
            "the network name must be 1 to 64 characters without a slash",
        ));
    }
    let secret = network
        .and_then(|network| network.get("secret"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if secret.is_empty() {
        return Err(crate::refusal::coded(
            "mesh.secret",
            "the network configuration has no secret",
        ));
    }
    Ok(name.to_string())
}

/// Whether `config` has a `node.private_key` that is standard base64 of exactly 32 bytes.
fn has_private_key(config: &Value) -> bool {
    config
        .get("node")
        .and_then(|node| node.get("private_key"))
        .and_then(Value::as_str)
        .is_some_and(|key| STANDARD.decode(key).is_ok_and(|bytes| bytes.len() == 32))
}

/// `config` with the network's static secure-mode private key as `node.private_key` (created `node` if missing):
/// the one in `existing`, the network's already saved configuration, when valid, so that saving again never changes
/// it; else a valid one `config` brings; else 32 random bytes from the operating system. The key is never logged,
/// nor shown to a window ([`summaries`]). Fails only when the system cannot give random bytes.
pub fn with_private_key(mut config: Value, existing: Option<&Value>) -> Result<Value, String> {
    let key = match existing.filter(|existing| has_private_key(existing)) {
        Some(existing) => existing["node"]["private_key"].clone(),
        None if has_private_key(&config) => config["node"]["private_key"].clone(),
        None => {
            let mut bytes = [0u8; 32];
            getrandom::getrandom(&mut bytes).map_err(|_| {
                crate::refusal::coded("mesh.key", "the network key could not be generated")
            })?;
            Value::String(STANDARD.encode(bytes))
        }
    };
    let Some(root) = config.as_object_mut() else {
        return Ok(config);
    };
    let node = root
        .entry("node")
        .or_insert_with(|| Value::Object(Map::new()));
    if !node.is_object() {
        *node = Value::Object(Map::new());
    }
    node["private_key"] = key;
    Ok(config)
}

/// Whether `id` is a valid `node.instance_id`: `^[0-9A-Za-z][0-9A-Za-z-]{0,63}$`.
fn is_instance_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
}

/// A lowercase UUID v4 text from 16 random bytes (version and variant bits set).
fn uuid_v4(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut text = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// This device's mesh instance ID (`node.instance_id` of every network, and `self.id` of the status snapshot): made
/// on first use from 16 random bytes as a UUID v4 and kept in [`INSTANCE_FILE`] under `dir`. A file that is there
/// but holds no valid ID is an error, never replaced: a changing ID would split the device in the panel. Not a
/// secret, so the file is not sealed.
pub fn instance_id(dir: &Path) -> Result<String, String> {
    let file = dir.join(INSTANCE_FILE);
    match fs::read(&file) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let id = text.trim();
            if is_instance_id(id) {
                Ok(id.to_string())
            } else {
                Err("the mesh instance ID file is not valid".to_string())
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut bytes = [0u8; 16];
            getrandom::getrandom(&mut bytes).map_err(|_| {
                crate::refusal::coded("mesh.instance_id", "the instance ID could not be generated")
            })?;
            let id = uuid_v4(bytes);
            desktop_mitm::sessions::write_private(&file, id.as_bytes())
                .map_err(|error| format!("the mesh instance ID could not be saved: {error}"))?;
            Ok(id)
        }
        Err(error) => Err(format!("the mesh instance ID could not be read: {error}")),
    }
}

/// `config` with `node.instance_id` set to `id` (created `node` if missing); a different one it brought is replaced,
/// the rest stays.
pub fn with_instance_id(mut config: Value, id: &str) -> Value {
    let Some(root) = config.as_object_mut() else {
        return config;
    };
    let node = root
        .entry("node")
        .or_insert_with(|| Value::Object(Map::new()));
    if !node.is_object() {
        *node = Value::Object(Map::new());
    }
    node["instance_id"] = Value::String(id.to_string());
    config
}

/// `networks` whose joined ones carry this device's instance ID, for the engine's profile (saved configs already do;
/// this covers ones saved before it existed). The ID is made only when a network is joined.
pub fn with_instance_ids(
    dir: &Path,
    mut networks: Vec<SavedNetwork>,
) -> Result<Vec<SavedNetwork>, String> {
    if networks.iter().any(|network| network.joined) {
        let id = instance_id(dir)?;
        for network in networks.iter_mut().filter(|network| network.joined) {
            network.config = with_instance_id(network.config.clone(), &id);
        }
    }
    Ok(networks)
}

/// Whether this device is a full node by default, so that a saved network listens: the personal computers
/// (Windows, Linux) are, and the kernel's role defaults to `full` there. The phones (iOS, Android) are access
/// nodes: the kernel refuses a listening port on them (`mesh access nodes do not listen`).
pub const LISTENS_BY_DEFAULT: bool = cfg!(not(any(target_os = "android", target_os = "ios")));

/// The first port the default listening port search tries: the kernel's own default.
const FIRST_LISTEN_PORT: u16 = mesh_only::DEFAULT_LISTEN_PORT;

/// `networks` whose joined ones listen ([`default_listen`]), for the engine's profile: a network saved before the
/// default existed gets its port when it is joined, and the choice is written back so that it stays. Saving it is
/// best effort: a file that cannot be written leaves the profile as it is and the next start chooses again.
pub fn with_listen_defaults(
    dir: &Path,
    mut networks: Vec<SavedNetwork>,
) -> Result<Vec<SavedNetwork>, String> {
    let mut changed = false;
    let joined_names: Vec<String> = networks
        .iter()
        .filter(|network| network.joined)
        .map(|network| network.name.clone())
        .collect();
    for name in joined_names {
        let Some(current) = networks.iter().find(|network| network.name == name) else {
            continue;
        };
        let config = with_default_listen(current.config.clone(), &networks, &name);
        if let Some(network) = networks
            .iter_mut()
            .find(|network| network.name == name && network.config != config)
        {
            network.config = config;
            changed = true;
        }
    }
    if changed {
        let _ = store(dir, &networks);
    }
    Ok(networks)
}

/// `networks` with `config` saved under `name` in place of a network of the same name, joined: a device joins one
/// network at a time (docs/mesh-ui.md, 入口与导航), so the others are no longer joined.
pub fn saved(networks: &[SavedNetwork], name: &str, config: Value) -> Vec<SavedNetwork> {
    let mut next: Vec<SavedNetwork> = networks
        .iter()
        .filter(|network| network.name != name)
        .map(|network| SavedNetwork {
            joined: false,
            ..network.clone()
        })
        .collect();
    next.push(SavedNetwork {
        name: name.to_string(),
        joined: true,
        config,
    });
    next
}

/// `networks` with `name` joined (and the others not) or not joined; `None` when no network has that name.
pub fn joined(networks: &[SavedNetwork], name: &str, joined: bool) -> Option<Vec<SavedNetwork>> {
    if !networks.iter().any(|network| network.name == name) {
        return None;
    }
    Some(
        networks
            .iter()
            .map(|network| SavedNetwork {
                joined: if network.name == name {
                    joined
                } else {
                    network.joined && !joined
                },
                ..network.clone()
            })
            .collect(),
    )
}

/// What a window lists, without secrets.
pub fn summaries(networks: &[SavedNetwork]) -> Vec<NetworkSummary> {
    networks
        .iter()
        .map(|network| {
            let settings = network.config.get("network");
            let secure = settings
                .and_then(|settings| settings.get("secure_mode"))
                .and_then(Value::as_bool);
            let encrypted = settings
                .and_then(|settings| settings.get("cipher"))
                .and_then(Value::as_str)
                != Some("none");
            NetworkSummary {
                name: network.name.clone(),
                joined: network.joined,
                security: match (encrypted, secure) {
                    (false, _) => "none",
                    (true, Some(false)) => "standard",
                    (true, _) => "forward_secrecy",
                },
                peers: network
                    .config
                    .get("peers")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
                address: network
                    .config
                    .get("node")
                    .and_then(|node| node.get("address"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
            }
        })
        .collect()
}

/// A network's key in the profile's `routing.outbounds` (`[A-Za-z0-9._-]` only): `mesh-` and the name, or `mesh-x`
/// and the name's UTF-8 bytes in hex when the name has other characters, so two names never share a key. The
/// Apple clients use the same keys (`MeshNetwork.outboundKey`).
pub fn outbound_key(name: &str) -> String {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if plain {
        format!("mesh-{name}")
    } else {
        let hex: String = name.bytes().map(|byte| format!("{byte:02x}")).collect();
        format!("mesh-x{hex}")
    }
}

/// The `routing.outbounds` entries of the joined networks.
pub fn outbounds(networks: &[SavedNetwork]) -> Map<String, Value> {
    networks
        .iter()
        .filter(|network| network.joined)
        .filter_map(|network| {
            let mut entry = network.config.as_object()?.clone();
            entry.insert("type".to_string(), Value::String("mesh".to_string()));
            Some((outbound_key(&network.name), Value::Object(entry)))
        })
        .collect()
}

/// `profile` with `outbounds` beside its nodes: in its routing section (a node of the same key stays), or, for a
/// profile with one top-level outbound, in a routing section with that outbound as [`NODE_KEY`] and everything else
/// through it, as when it runs alone. `None` when the profile has neither or there are no outbounds.
pub fn with_outbounds(profile: &Value, outbounds: &Map<String, Value>) -> Option<Value> {
    if outbounds.is_empty() {
        return None;
    }
    let mut profile = profile.clone();
    let object = profile.as_object_mut()?;
    if let Some(routing) = object.get_mut("routing") {
        let existing = routing.get_mut("outbounds")?.as_object_mut()?;
        for (key, entry) in outbounds {
            existing.entry(key.clone()).or_insert_with(|| entry.clone());
        }
        return Some(profile);
    }
    let node = object.remove("outbound")?;
    let mut all = outbounds.clone();
    all.insert(NODE_KEY.to_string(), node);
    object.insert(
        "routing".to_string(),
        json!({
            "outbounds": all,
            "rules": [format!("FINAL,{NODE_KEY}")],
            "groups": [],
            "global": NODE_KEY,
        }),
    );
    Some(profile)
}

/// The refusal code of a profile with a mesh outbound while the release gate is closed (`error.<name>`,
/// [`crate::refusal`]); every window words it itself.
pub const GATED_CODE: &str = "error.mesh_gated";

/// The refusal of a profile that cannot be read while the gate is closed and that mentions mesh: nothing can tell what
/// it would build. A plain one (no code), as any invalid configuration; not [`GATED_CODE`].
const UNREADABLE_PROFILE: &str =
    "this profile is not a valid configuration (it cannot be read and mentions mesh)";

/// Whether `error` is the refusal [`refuse_gated_outbounds`] makes: it is certain to repeat, so nothing retries it.
pub fn is_gated_refusal(error: &str) -> bool {
    crate::refusal::split(error).is_some_and(|(code, _)| code == GATED_CODE)
}

/// Refuses `config`, the final engine profile, while the release gate is closed ([`ENABLED`]) when it holds a mesh
/// outbound: the engine has mesh compiled in and its only switch is `allow_mesh` (the second layer behind this refusal), so a `"type":"mesh"` entry anywhere the kernel
/// builds an outbound would start it, a user-written or imported profile included ([`has_mesh_outbound`]). Nothing
/// is stripped (a rule may name the tag). Called with the profile of every engine start.
pub fn refuse_gated_outbounds(config: &Value) -> Result<(), String> {
    refuse_outbounds(ENABLED, config)
}

fn refuse_outbounds(enabled: bool, config: &Value) -> Result<(), String> {
    if enabled || !has_mesh_outbound(config) {
        return Ok(());
    }
    Err(crate::refusal::coded(
        GATED_CODE,
        "this profile contains a mesh outbound; mesh networks are not available in this version",
    ))
}

/// How deep an inline `via` chain is followed. The kernel refuses a chain over 4 (`MAX_VIA_CHAIN` in the kernel's config), so a deeper one is
/// no config it runs; it counts as holding a mesh outbound (fail closed), so the gate does not depend on the JSON
/// parser's own nesting limit.
const MAX_VIA_DEPTH: usize = 64;

/// Whether the profile builds a mesh outbound, where the kernel builds one: the top-level `outbound`, every entry of
/// `routing.outbounds` (the object form, tag to entry, or an array of entries), and the inline `via` objects of
/// either, however deep (past [`MAX_VIA_DEPTH`] counts as one).
fn has_mesh_outbound(config: &Value) -> bool {
    config
        .get("outbound")
        .is_some_and(|entry| entry_is_mesh(entry, 0))
        || match config.pointer("/routing/outbounds") {
            Some(Value::Object(map)) => map.values().any(|entry| entry_is_mesh(entry, 0)),
            Some(Value::Array(list)) => list.iter().any(|entry| entry_is_mesh(entry, 0)),
            _ => false,
        }
}

/// An outbound entry that is of type `mesh` or whose inline `via` chain holds one, or is deeper than [`MAX_VIA_DEPTH`].
fn entry_is_mesh(entry: &Value, depth: usize) -> bool {
    if depth > MAX_VIA_DEPTH {
        return true;
    }
    entry.get("type").and_then(Value::as_str) == Some("mesh")
        || entry
            .get("via")
            .is_some_and(|via| via.is_object() && entry_is_mesh(via, depth + 1))
}

/// [`refuse_gated_outbounds`] for an envelope in text; text that is not JSON is left to the engine to refuse.
pub fn refuse_gated_envelope(envelope: &str) -> Result<(), String> {
    if ENABLED {
        return Ok(());
    }
    match serde_json::from_str::<Value>(envelope) {
        Ok(config) => refuse_gated_outbounds(&config),
        Err(_) => Ok(()),
    }
}

/// What every engine start hands the engine: `envelope` after the client's own refusal ([`refuse_gated_outbounds`])
/// and with the engine's gate written ([`with_allow_mesh_text`]). Text that is not JSON is left to the engine unless
/// the gate is closed and it names mesh.
///
/// `mesh_state_dir` is where the engine keeps the address it chose for itself (an automatic address survives a restart
/// there) and the native protocol's trust state: written as `mesh_state_dir` only while the engine lists
/// [`AUTO_ADDRESS_FEATURE`] or the native protocol in its `mesh_features` ([`engine_takes_state_dir`]), because an
/// engine without them refuses any key it does not know and would not start; and only when it is an absolute, readable path ([`with_mesh_state_dir`]). `None` where a platform has no
/// private directory for it yet.
pub fn start_envelope(envelope: &str, mesh_state_dir: Option<&Path>) -> Result<String, String> {
    let text = prepared_start(envelope, ENABLED)?;
    Ok(with_mesh_state_dir_text(
        text,
        mesh_state_dir,
        engine_takes_state_dir(engine_embedded::MESH_CONFIG_FEATURES),
    ))
}

/// Whether an engine with these `mesh_features` takes `mesh_state_dir`.
pub(crate) fn engine_takes_state_dir(features: &[&str]) -> bool {
    features.contains(&AUTO_ADDRESS_FEATURE)
        || features.contains(&client_view::mesh::native::CAPABILITY)
}

/// The `mesh_features` name of an engine that takes a `legacy` network without an address and chooses one itself.
pub const AUTO_ADDRESS_FEATURE: &str = "mesh_auto_address";

/// Whether this build's engine lists [`AUTO_ADDRESS_FEATURE`] in `capabilities.mesh_features` (the same list the
/// `capabilities` command answers, [`engine_embedded::MESH_CONFIG_FEATURES`]). A build of the engine without
/// `profile-auto-address` does not.
pub fn engine_lists_auto_address() -> bool {
    engine_embedded::MESH_CONFIG_FEATURES.contains(&AUTO_ADDRESS_FEATURE)
}

/// Writes the engine's `mesh_state_dir` into `text`, the envelope [`prepared_start`] returned ([`with_mesh_state_dir`]).
/// Text that is not JSON is left to the engine. Runs after the gate: it never touches `allow_mesh`.
fn with_mesh_state_dir_text(text: String, dir: Option<&Path>, listed: bool) -> String {
    match serde_json::from_str::<Value>(&text) {
        Ok(mut config) => {
            with_mesh_state_dir(&mut config, dir, listed);
            config.to_string()
        }
        Err(_) => text,
    }
}

/// [`start_envelope`] with the gate, the directory and the capability as values (a test's).
#[cfg(test)]
pub(crate) fn prepared_start_with(
    envelope: &str,
    open: bool,
    mesh_state_dir: Option<&Path>,
    auto_address_listed: bool,
) -> Result<String, String> {
    let text = prepared_start(envelope, open)?;
    Ok(with_mesh_state_dir_text(
        text,
        mesh_state_dir,
        auto_address_listed,
    ))
}

/// The longest directory path the client hands the engine, in bytes.
const MESH_STATE_DIR_MAX: usize = 4096;

/// Sets the engine's `mesh_state_dir` in `config`, a final engine envelope: the directory when `listed` (the engine
/// takes it, [`engine_takes_state_dir`]) and it is an absolute path of valid text without a NUL, at most 4096 bytes; the key
/// is removed otherwise, so that no profile can name a directory of its own. The only place the client writes it.
pub fn with_mesh_state_dir(config: &mut Value, dir: Option<&Path>, listed: bool) {
    let Some(object) = config.as_object_mut() else {
        return;
    };
    object.remove("mesh_state_dir");
    let text = dir
        .filter(|_| listed)
        .filter(|dir| dir.is_absolute())
        .and_then(Path::to_str)
        .filter(|text| text.len() <= MESH_STATE_DIR_MAX && !text.contains('\0'));
    if let Some(text) = text {
        object.insert("mesh_state_dir".to_string(), json!(text));
    }
}

/// [`start_envelope`] with the gate as a value: the one function the start paths take their envelope from, so that a
/// test sees both values of the gate reach the engine. Never called with a value but the release gate outside tests.
pub(crate) fn prepared_start(envelope: &str, open: bool) -> Result<String, String> {
    if let Ok(config) = serde_json::from_str::<Value>(envelope) {
        refuse_outbounds(open, &config)?;
    }
    allow_mesh_text(envelope, open)
}

/// Sets the engine's own gate, `allow_mesh`, to the release gate ([`ENABLED`]) in `config`, a final engine envelope:
/// the second layer behind [`refuse_gated_outbounds`] (the kernel's default is `false`, and while it is `false` the
/// engine refuses any mesh outbound and answers no `mesh_*` command). Whatever the envelope said is replaced, so no
/// profile can open the engine's gate by itself. The only place the client writes the field.
pub fn with_allow_mesh(config: &mut Value) {
    set_allow_mesh(config, ENABLED);
}

/// Drops a `mesh_state_dir` the profile itself carries: the directory is the client's to name
/// ([`with_mesh_state_dir`], written after [`prepared_start`] only by [`start_envelope`]), so no envelope that reaches
/// the engine through [`allow_mesh_text`] (every start path and the exit probe) keeps a profile's own.
fn remove_profile_state_dir(config: &mut Value) {
    if let Some(object) = config.as_object_mut() {
        object.remove("mesh_state_dir");
    }
}

fn set_allow_mesh(config: &mut Value, open: bool) {
    if let Some(object) = config.as_object_mut() {
        object.insert("allow_mesh".to_string(), Value::Bool(open));
    }
}

/// [`with_allow_mesh`] for an envelope in text: what every engine start hands the engine. Text that is not JSON is
/// left to the engine to refuse, unless it names mesh and the gate is closed: then it is refused here as an invalid
/// configuration ([`UNREADABLE_PROFILE`]), as nothing can tell what it would build.
pub fn with_allow_mesh_text(envelope: &str) -> Result<String, String> {
    allow_mesh_text(envelope, ENABLED)
}

pub(crate) fn allow_mesh_text(envelope: &str, open: bool) -> Result<String, String> {
    match serde_json::from_str::<Value>(envelope) {
        Ok(mut config) => {
            set_allow_mesh(&mut config, open);
            remove_profile_state_dir(&mut config);
            Ok(config.to_string())
        }
        // Not the gated refusal: the profile is damaged, and mesh may be only a name in it.
        Err(_) if !open && envelope.contains("mesh") => Err(UNREADABLE_PROFILE.to_string()),
        Err(_) => Ok(envelope.to_string()),
    }
}

/// An engine start error as a window shows it: the kernel's own refusal of a mesh outbound while `allow_mesh` is off
/// (`config_rejected`, [`engine_embedded::config::MESH_NOT_ALLOWED`]) is the gated refusal, worded as the client's.
pub fn map_kernel_refusal(error: String) -> String {
    if error.contains(engine_embedded::config::MESH_NOT_ALLOWED) {
        return crate::refusal::coded(
            GATED_CODE,
            "this profile contains a mesh outbound; mesh networks are not available in this version",
        );
    }
    error
}

/// Checks `envelope` the way the engine would take it: with the engine's gate written ([`with_allow_mesh_text`]), for
/// the validators that only parse it (saving DNS settings, rules, lists). The kernel's refusal of a mesh outbound
/// is the client's gated one ([`map_kernel_refusal`]); any other refusal is worded by `wrap` from the engine's message.
pub fn check_envelope(envelope: &str, wrap: impl FnOnce(String) -> String) -> Result<(), String> {
    let envelope = with_allow_mesh_text(envelope)?;
    engine_embedded::config::RuntimeConfig::from_json(envelope.as_bytes())
        .map(|_| ())
        .map_err(|error| {
            let error = map_kernel_refusal(error.message.to_string());
            if is_gated_refusal(&error) {
                error
            } else {
                wrap(error)
            }
        })
}

/// The profile id of the engine that runs for the mesh alone.
pub const ONLY_PROFILE_ID: &str = "mesh-only";

/// The profile of the engine that runs for the mesh alone while the proxy is off (mesh-status.md, 只开组网): the
/// joined networks' outbounds and nothing else, in the rule mode, everything that is not a mesh route direct. The
/// tunnel carries only the mesh routes ([`Tunnel`]), so the final rule only matters for what reaches it anyway.
/// `None` without outbounds.
pub fn only_profile(outbounds: &Map<String, Value>) -> Option<Value> {
    if outbounds.is_empty() {
        return None;
    }
    Some(json!({
        "schema_version": 1,
        "profile_id": ONLY_PROFILE_ID,
        "routing": {
            "outbounds": outbounds,
            "rules": ["FINAL,DIRECT"],
            "groups": [],
        },
    }))
}

/// Whether this build offers 组网 at all. Open in every build since client 1.2.0 (kernel 0.3 is complete and audited,
/// requirements 2026-11-25; docs/architecture/mesh-client.md, 发布闸门): the gate stays as a constant so that every
/// start path still passes it, and the closed behaviour is tested through the value-taking helpers. Whether the entry
/// shows is still the engine's answer ([`supported`], `capabilities.mesh`). While off, no window sees `mesh_*`
/// ([`super::engine::activity_request`]), no engine runs for the mesh alone and no saved network joins a profile.
pub const ENABLED: bool = true;

/// Whether this build offers the kernel 0.4 parts of 组网 (regions, host groups, external networks, advertising,
/// relaying and host mode; client 1.2), a second gate behind [`ENABLED`]. Open in every build since client 1.2.0
/// (kernel 0.4 is complete and audited). While off, a `mesh_status` answer loses the 0.4 fields ([`strip_v04`]) and
/// [`V04_COMMANDS`] are refused ([`super::engine::activity_request`]). The kernel 0.5 parts (custom paths, client
/// 1.3) have no compile gate either: the controls that edit at runtime show only when the engine lists the command in
/// `capabilities.mesh_commands` (`view.mesh_region` `canEditPaths`, `canSetPolicy`, ...).
pub const V04_ENABLED: bool = ENABLED;

// The 0.4 gate never opens without the 组网 gate.
const _: () = assert!(!V04_ENABLED || ENABLED);

/// The commands only kernel 0.4 answers; refused while [`V04_ENABLED`] is off.
pub const V04_COMMANDS: [&str; 6] = [
    "mesh_set_relay",
    "mesh_set_host_mode",
    "mesh_advertise",
    "mesh_withdraw",
    "mesh_request_region",
    "mesh_withdraw_region_request",
];
