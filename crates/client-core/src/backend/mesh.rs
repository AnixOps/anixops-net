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
    store(dir, &saved(&networks, &name, config.clone()))?;
    if let Some(before) = before {
        request(json!({ "cmd": "mesh_leave", "network": before }));
    }
    let saved = request(json!({ "cmd": "mesh_save_network", "config": config }));
    if let Some(refused) = saved.filter(|answer| !took_effect(answer)) {
        return Ok(refused);
    }
    Ok(request(json!({ "cmd": "mesh_join", "network": name }))
        .unwrap_or_else(|| json!({ "ok": true })))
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
        match request(json!({ "cmd": "mesh_join", "network": network.name })) {
            Some(answer) if !took_effect(&answer) => {
                refused.push(format!("{}: {answer}", network.name));
            }
            _ => {}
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
            let config = default_listen(config, LISTENS_BY_DEFAULT, &taken, port_is_free);
            if config != network.config {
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

/// `EAFNOSUPPORT`: the address family (IPv6) is not available on this device.
#[cfg(target_os = "linux")]
const NO_ADDRESS_FAMILY: i32 = 97;
#[cfg(any(target_os = "macos", target_os = "ios"))]
const NO_ADDRESS_FAMILY: i32 = 47;
#[cfg(windows)]
const NO_ADDRESS_FAMILY: i32 = 10047;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios", windows)))]
const NO_ADDRESS_FAMILY: i32 = -1;

/// Whether a bind to the IPv6 wildcard address left the port free. A device without IPv6 (`EAFNOSUPPORT`,
/// `EADDRNOTAVAIL`) cannot have another program on its IPv6 port, so that failure is ignored.
fn v6_bind_is_free<T>(bound: std::io::Result<T>) -> bool {
    match bound {
        Ok(_) => true,
        Err(error) => {
            error.kind() == std::io::ErrorKind::AddrNotAvailable
                || error.raw_os_error() == Some(NO_ADDRESS_FAMILY)
        }
    }
}

/// Whether TCP and UDP port `port` can be bound on this device now, as the engine binds a listening entry: on the
/// IPv4 wildcard address and, where the device has IPv6, on the IPv6 wildcard address (a program that holds the
/// port on IPv6 only still counts).
fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
        && std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok()
        && v6_bind_is_free(std::net::TcpListener::bind(("::", port)))
        && v6_bind_is_free(std::net::UdpSocket::bind(("::", port)))
}

/// The ports the other joined networks than `name` listen on.
fn taken_ports(networks: &[SavedNetwork], name: &str) -> Vec<u16> {
    mesh_only::joined_listen_ports(networks)
        .into_iter()
        .filter(|(network, _)| network != name)
        .flat_map(|(_, ports)| ports)
        .collect()
}

/// `config` with the defaults of a full node when this device is one (`enabled`, [`LISTENS_BY_DEFAULT`]):
///
/// - Migration: the earlier add-network form wrote `node.role: "access"` and never let the user choose a role, so an
///   `access` role with no `node.listen` is not a choice: the role is removed (the kernel's default is a full node
///   here) and the rest applies. An `access` role next to a `node.listen` (even an empty one) is left alone.
/// - `node.relay: false` when there is no `relay` key: a desktop does not carry other members' traffic by default;
///   direct paths come from listening and hole punching. An explicit `relay` (true or false) stays.
/// - A default `node.listen` (TCP and UDP on one port) when the configuration says nothing about listening, so that
///   members can reach the device directly instead of through a relay. The port is the first from 11010 up that is
///   not in `taken` (the other joined networks' ports) and that `free` accepts (not held by another program).
///
/// What is left alone: a `node.listen` that is there, an empty one included (the user wants no listening), and an
/// explicit role other than `full`, an access node, which the kernel refuses a listening port (it gets no relay
/// default either). The port is chosen once; the caller saves the answer, so that it stays, and applying the function
/// again changes nothing.
fn default_listen(
    mut config: Value,
    enabled: bool,
    taken: &[u16],
    mut free: impl FnMut(u16) -> bool,
) -> Value {
    if !enabled {
        return config;
    }
    let Some(root) = config.as_object_mut() else {
        return config;
    };
    let node = root
        .entry("node")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(node) = node.as_object_mut() else {
        return config;
    };
    if node.get("role").is_some_and(|role| role == "access") && !node.contains_key("listen") {
        node.remove("role");
    }
    if node.get("role").is_some_and(|role| role != "full") {
        return config;
    }
    node.entry("relay").or_insert(Value::Bool(false));
    if node.contains_key("listen") {
        return config;
    }
    let Some(port) =
        (FIRST_LISTEN_PORT..=u16::MAX).find(|port| !taken.contains(port) && free(*port))
    else {
        return config;
    };
    node.insert(
        "listen".to_string(),
        json!([
            { "transport": "tcp", "port": port },
            { "transport": "udp", "port": port },
        ]),
    );
    config
}

/// `config` with the default listening port ([`default_listen`]) on this device, the other joined networks of
/// `networks` being `name`'s neighbours.
fn with_default_listen(config: Value, networks: &[SavedNetwork], name: &str) -> Value {
    default_listen(
        config,
        LISTENS_BY_DEFAULT,
        &taken_ports(networks, name),
        port_is_free,
    )
}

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
pub fn start_envelope(envelope: &str) -> Result<String, String> {
    prepared_start(envelope, ENABLED)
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

/// Removes the kernel 0.4 fields from a `mesh_status` answer (mesh-client.md, 发布闸门), so that the page reads as it
/// did on kernel 0.3: top-level `regions`, `links`, `regionRequests` and `externalBridge`; `self`'s `region`,
/// `regionBasis`, `regionState`, `regionRequest`, `regionSuggestion`, `backbone` and `hostMode`; each member's `region`,
/// `vms`, `externalBridge` and `bridgesExternal`; each subnet's `region`, `kind`, `hostGroup`, `bridge` and `name`.
pub fn strip_v04(status: &mut Value) {
    fn remove(value: &mut Value, names: &[&str]) {
        if let Some(object) = value.as_object_mut() {
            for name in names {
                object.remove(*name);
            }
        }
    }
    remove(
        status,
        &["regions", "links", "regionRequests", "externalBridge"],
    );
    if let Some(own) = status.get_mut("self") {
        remove(
            own,
            &[
                "region",
                "regionBasis",
                "regionState",
                "regionRequest",
                "regionSuggestion",
                "backbone",
                "hostMode",
            ],
        );
    }
    for (list, names) in [
        (
            "members",
            &["region", "vms", "externalBridge", "bridgesExternal"][..],
        ),
        (
            "subnets",
            &["region", "kind", "hostGroup", "bridge", "name"][..],
        ),
    ] {
        if let Some(items) = status.get_mut(list).and_then(Value::as_array_mut) {
            for item in items {
                remove(item, names);
            }
        }
    }
}

/// Adds `network.savedHere` to a `mesh_status` answer: whether the network the snapshot names is one of the saved
/// networks under `dir`. A network that runs but is not saved here came from the user's own profile (a
/// `{"type":"mesh"}` outbound); its configuration is the profile's, so a window shows its path settings read-only
/// (`view.mesh_paths`, `notSaved`). The saved file is left unmarked when it cannot be read: a window then offers the
/// edit and the write reports why it failed.
pub fn mark_saved(dir: &Path, status: &mut Value) {
    let Some(network) = status.get_mut("network").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(id) = network.get("id").and_then(Value::as_str) else {
        return;
    };
    let Ok(networks) = load(dir) else {
        return;
    };
    let saved = networks.iter().any(|network| network.name == id);
    network.insert("savedHere".to_string(), Value::Bool(saved));
}

/// A `mesh_status` answer as a window may see it: without the 0.4 fields while [`V04_ENABLED`] is off.
pub fn gate_status(status: &mut Value) {
    if !V04_ENABLED {
        strip_v04(status);
    }
}

/// Whether this build runs mesh networks: [`ENABLED`], and its engine accepts a mesh-only profile. Known without an
/// engine running, so the 组网 entry shows while disconnected.
pub fn supported() -> bool {
    ENABLED && engine_runs_mesh()
}

fn engine_runs_mesh() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| runs_mesh(ENABLED))
}

/// Whether the engine builds a mesh-only profile with its gate `open` (a test's value; [`engine_runs_mesh`] passes the
/// release gate). The same answer the engine gives to `{"cmd":"capabilities"}`: its config builds with the mesh module
/// compiled in and `allow_mesh` true.
fn runs_mesh(open: bool) -> bool {
    let probe = json!({
        "config_version": 1,
        "network": { "name": "probe", "secret": "probe", "kind": "managed", "secure_mode": true },
        "node": { "role": "access" },
        "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }],
    });
    let networks = [SavedNetwork {
        name: "probe".to_string(),
        joined: true,
        config: probe,
    }];
    only_profile(&outbounds(&networks)).is_some_and(|mut profile| {
        set_allow_mesh(&mut profile, open);
        engine_embedded::config::RuntimeConfig::from_json(profile.to_string().as_bytes()).is_ok()
    })
}

/// Whether `config` has no `node.address`. The kernel requires it for every network; a panel's
/// `address_allocations` are display evidence only and do not stand in for it. Such a network never starts,
/// whatever the engine says, so the page names it at once (`address_missing`).
pub fn address_missing(config: &Value) -> bool {
    !config
        .get("node")
        .and_then(|node| node.get("address"))
        .and_then(Value::as_str)
        .is_some_and(|address| !address.trim().is_empty())
}

/// The snapshot a window shows while no engine runs, on a build whose engine runs mesh networks: the joined
/// network, else the first saved one, without members; `{}` with none saved. As the Apple clients' (`MeshModel`).
/// A joined network whose configuration has no address is `failed` with `address_missing` ([`address_missing`]).
pub fn offline_status(networks: &[SavedNetwork]) -> Value {
    let Some(network) = networks
        .iter()
        .find(|network| network.joined)
        .or_else(|| networks.first())
    else {
        return json!({});
    };
    let security = summaries(std::slice::from_ref(network))
        .first()
        .map(|summary| summary.security);
    let mut status = json!({
        "network": {
            "id": network.name,
            "name": network.name,
            // Joined while the engine is down: the VPN is on its way up for it.
            "state": if network.joined { "joining" } else { "not_joined" },
            "security": security,
            // No engine is behind this snapshot: it is the saved record, not a live answer.
            "engineRunning": false,
        }
    });
    // A joined network without an address cannot start: say why instead of waiting for an engine that refuses it.
    if network.joined && address_missing(&network.config) {
        if let Some(shown) = status.get_mut("network").and_then(Value::as_object_mut) {
            shown.insert("state".into(), json!("failed"));
            shown.insert(
                "failure".into(),
                json!({ "code": "address_missing", "detail": null }),
            );
        }
    }
    status
}

/// The networks the running engine refused to join or save, by name, with the failure code the page shows
/// ([`refusal_code`]). Kept by the backend for as long as the cause stays: the engine itself reports such a network
/// as absent or still joining.
pub type Refused = std::collections::BTreeMap<String, String>;

/// The failure codes an engine answer may already carry that the page words itself.
const KNOWN_FAILURES: [&str; 8] = [
    "address_missing",
    "config_rejected",
    "security_mismatch",
    "secret_mismatch",
    "handshake_refused",
    "port_in_use",
    "tun_in_use",
    "address_in_use",
];

/// The failure code for an engine `answer` that refused to join or save a network: a code the page words itself
/// stays, any other refusal is `config_rejected`. `None` for an answer that took effect, and for `unsupported` (the
/// engine has no mesh command, which says nothing about the network).
pub fn refusal_code(answer: &Value) -> Option<String> {
    if took_effect(answer) || answer.get("ok") != Some(&Value::Bool(false)) {
        return None;
    }
    let code = answer
        .get("error")
        .and_then(|error| error.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match code {
        "unsupported" => None,
        known if KNOWN_FAILURES.contains(&known) => Some(known.to_string()),
        _ => Some("config_rejected".to_string()),
    }
}

/// Puts the refusals in `refused` into a live `mesh_status` answer, so a network the engine refused stays `failed`
/// with its reason: the engine reports it as absent, `not_joined` or `joining`. A saved network without an address
/// says `address_missing`. The engine's own failure, and a network it runs (`joined`, `partial`), are kept; the
/// latter also ends the refusal. A status without a network shows the first failing saved one. As the Apple
/// clients' `TunnelMeshOutcome.merged`.
pub fn with_refusals(status: &mut Value, networks: &[SavedNetwork], refused: &mut Refused) {
    if refused.is_empty() || !status.is_object() || status.get("ok") == Some(&Value::Bool(false)) {
        return;
    }
    let running = status
        .get("network")
        .and_then(Value::as_object)
        .and_then(|network| {
            let id = network.get("id").and_then(Value::as_str)?;
            let state = network.get("state").and_then(Value::as_str)?;
            Some((id.to_string(), state.to_string()))
        });
    if let Some((id, state)) = &running {
        if state == "joined" || state == "partial" {
            refused.remove(id);
        }
    }
    let failing: Vec<(&SavedNetwork, String)> = networks
        .iter()
        .filter(|network| refused.contains_key(&network.name))
        .map(|network| {
            let code = if address_missing(&network.config) {
                "address_missing".to_string()
            } else {
                refused[&network.name].clone()
            };
            (network, code)
        })
        .collect();
    let Some((first, first_code)) = failing.first() else {
        return;
    };
    let failure = |code: &str| json!({ "code": code, "detail": null });
    let shown = status
        .get("network")
        .and_then(Value::as_object)
        .filter(|network| !network.is_empty());
    let Some(shown) = shown else {
        let security = summaries(std::slice::from_ref(*first))
            .first()
            .map(|summary| summary.security);
        status["network"] = json!({
            "id": first.name,
            "name": first.name,
            "state": "failed",
            "failure": failure(first_code),
            "security": security,
            "savedHere": true,
        });
        return;
    };
    let id = shown.get("id").and_then(Value::as_str).unwrap_or_default();
    let state = shown
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let own_failure = shown.get("failure").is_some_and(|value| !value.is_null());
    let Some((_, code)) = failing.iter().find(|(network, _)| network.name == id) else {
        return;
    };
    if (state == "joining" || state == "not_joined") && !own_failure {
        let code = failure(code);
        if let Some(network) = status.get_mut("network").and_then(Value::as_object_mut) {
            network.insert("state".into(), json!("failed"));
            network.insert("failure".into(), code);
        }
    }
}

/// The `tunnel` section of a `mesh_status` answer (mesh-status.md, 隧道生命周期): the networks the tunnel carries
/// and the DNS for the internal domain names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tunnel {
    /// CIDR ranges, in the engine's order.
    pub routes: Vec<String>,
    /// Goes up by one each time `routes` change; 1 after the engine starts.
    pub routes_version: u64,
    /// The tunnel's DNS address for the internal domain names; empty without them.
    pub dns_servers: Vec<String>,
    /// The suffixes those servers answer.
    pub match_domains: Vec<String>,
    /// The engine's routes the tunnel does not carry because they are wider than a mesh's ([`too_wide`]).
    pub refused: Vec<String>,
}

/// The widest IPv4 and IPv6 prefixes a mesh route may have (intranet-mesh §15.4, U2): /8 and /7.
pub const ROUTE_MIN_PREFIX_V4: u8 = 8;
pub const ROUTE_MIN_PREFIX_V6: u8 = 7;

/// Whether `route` (CIDR text, or a bare address for one host) is wider than any mesh network: a default route, one
/// of its halves, or any other IPv4 range wider than /8 or IPv6 range wider than /7. The tunnel never carries such a
/// route whatever the engine names, so a fault or a tampered configuration cannot take the device's traffic into the
/// mesh. What does not read as a route is not judged here.
pub fn too_wide(route: &str) -> bool {
    let Some((address, length)) = route.trim().split_once('/') else {
        return false;
    };
    let Ok(length) = length.trim().parse::<u8>() else {
        return false;
    };
    match address.trim().parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(_)) => length < ROUTE_MIN_PREFIX_V4,
        Ok(std::net::IpAddr::V6(_)) => length < ROUTE_MIN_PREFIX_V6,
        Err(_) => false,
    }
}

impl Tunnel {
    /// The section of an answer; `None` for a refusal or an answer without one.
    pub fn from_status(status: &Value) -> Option<Self> {
        let tunnel = status.get("tunnel")?.as_object()?;
        let strings = |value: Option<&Value>| -> Vec<String> {
            value
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let dns = tunnel.get("dns");
        let (refused, routes) = strings(tunnel.get("routes"))
            .into_iter()
            .partition(|route| too_wide(route));
        Some(Self {
            routes,
            refused,
            routes_version: tunnel
                .get("routesVersion")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            dns_servers: strings(dns.and_then(|dns| dns.get("servers"))),
            match_domains: strings(dns.and_then(|dns| dns.get("matchDomains"))),
        })
    }

    /// The routes and DNS servers of the interface that carries the mesh alone: these routes, and, while internal
    /// domain names are on, each DNS server, as a host route so its queries reach the tunnel. A phone's VPN has
    /// no per-suffix DNS, so the engine then answers every name, the internal ones from the mesh.
    pub fn routes_and_dns(tunnel: Option<&Self>) -> (Vec<String>, Vec<String>) {
        let Some(tunnel) = tunnel else {
            return (Vec::new(), Vec::new());
        };
        let servers = if tunnel.match_domains.is_empty() {
            Vec::new()
        } else {
            tunnel.dns_servers.clone()
        };
        let mut routes = tunnel.routes.clone();
        for server in &servers {
            let host = if server.contains(':') {
                format!("{server}/128")
            } else {
                format!("{server}/32")
            };
            if !routes.contains(&host) && !routes.contains(server) {
                routes.push(host);
            }
        }
        (routes, servers)
    }
}

#[cfg(test)]
#[path = "mesh_listen_tests.rs"]
mod mesh_listen_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn config(name: &str, secret: &str) -> Value {
        json!({
            "config_version": 1,
            "network": { "name": name, "secret": secret, "kind": "managed", "secure_mode": true },
            "node": {},
            "peers": [{ "server": "203.0.113.10", "port": 11010, "transport": "tcp" }],
        })
    }

    /// The engine outlives a runtime and remembers a leave; a network joined again while no engine ran is told to join
    /// when the next engine starts, or it would stay `not_joined`.
    #[test]
    fn a_network_left_and_joined_again_while_no_engine_ran_is_joined_by_the_next_engine() {
        let dir = std::env::temp_dir().join(format!("mesh-rejoin-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        save_network(&dir, config("a", "s"), |_| Some(json!({ "ok": true }))).unwrap();
        // Left while the engine runs: it keeps the network left.
        let mut sent = Vec::new();
        set_joined(&dir, "a", false, |request| {
            sent.push(request["cmd"].as_str().unwrap().to_string());
            Some(json!({ "ok": true }))
        })
        .unwrap();
        assert_eq!(sent, ["mesh_leave"]);
        // Joined again with no engine running (the request finds none): only the saved choice changes.
        let mut asked = Vec::new();
        set_joined(&dir, "a", true, |request| {
            asked.push(request["cmd"].as_str().unwrap_or_default().to_string());
            None
        })
        .unwrap();
        assert!(asked.iter().all(|cmd| cmd == "mesh_join"), "{asked:?}");
        // The next engine is told to join what is saved as joined, and nothing that is not.
        let mut sent = Vec::new();
        let refused = join_saved(&load(&dir).unwrap(), |request| {
            sent.push((
                request["cmd"].as_str().unwrap().to_string(),
                request["network"].as_str().unwrap().to_string(),
            ));
            Some(json!({ "ok": true }))
        });
        assert!(refused.is_empty());
        assert_eq!(sent, [("mesh_join".to_string(), "a".to_string())]);
        set_joined(&dir, "a", false, |_| None).unwrap();
        assert!(join_saved(&load(&dir).unwrap(), |_| panic!("nothing is joined")).is_empty());
        // A refusal is answered, not swallowed.
        set_joined(&dir, "a", true, |_| None).unwrap();
        let refused = join_saved(&load(&dir).unwrap(), |_| {
            Some(json!({ "ok": false, "error": { "code": "mesh.join_failed" } }))
        });
        assert_eq!(refused.len(), 1);
        assert!(refused[0].starts_with("a: "));
        let _ = fs::remove_dir_all(&dir);
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mesh-sealed-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn key(byte: u8) -> desktop_mitm::sessions::SessionKey {
        desktop_mitm::sessions::SessionKey::new(
            &[byte; desktop_mitm::sessions::KEY_LEN],
            desktop_mitm::sessions::Protection::Keystore,
        )
        .unwrap()
    }

    fn saved_one() -> Vec<SavedNetwork> {
        vec![SavedNetwork {
            name: "office".into(),
            joined: true,
            config: config("office", "s3cret"),
        }]
    }

    #[test]
    fn sealed_file_round_trips_and_hides_the_secret() {
        let dir = test_dir("round");
        let key = key(1);
        store_sealed(&dir, &saved_one(), Some(&key)).unwrap();
        let raw = fs::read(dir.join(SEALED_FILE)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("s3cret"));
        assert!(serde_json::from_slice::<Value>(&raw).is_err());
        assert_eq!(load_sealed(&dir, Some(&key)).unwrap(), saved_one());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_plain_file_is_read_sealed_and_deleted() {
        let dir = test_dir("legacy");
        let plain = serde_json::to_vec_pretty(&saved_one()).unwrap();
        assert!(is_legacy_plain(&plain));
        assert!(is_legacy_plain(b"  \n[]"));
        assert!(!is_legacy_plain(b"{}"));
        fs::write(dir.join(FILE), &plain).unwrap();
        let key = key(1);
        assert_eq!(load_sealed(&dir, Some(&key)).unwrap(), saved_one());
        assert!(!dir.join(FILE).exists());
        assert_eq!(load_sealed(&dir, Some(&key)).unwrap(), saved_one());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_plain_file_stays_when_there_is_no_key() {
        let dir = test_dir("legacy-nokey");
        let plain = serde_json::to_vec_pretty(&saved_one()).unwrap();
        fs::write(dir.join(FILE), &plain).unwrap();
        assert_eq!(load_sealed(&dir, None).unwrap(), saved_one());
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), plain);
        assert!(!dir.join(SEALED_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wrong_or_missing_key_is_an_error_and_changes_nothing() {
        let dir = test_dir("wrong");
        store_sealed(&dir, &saved_one(), Some(&key(1))).unwrap();
        let before = fs::read(dir.join(SEALED_FILE)).unwrap();
        assert!(load_sealed(&dir, Some(&key(2))).is_err());
        assert!(load_sealed(&dir, None).is_err());
        assert!(store_sealed(&dir, &[], None).is_err());
        assert_eq!(fs::read(dir.join(SEALED_FILE)).unwrap(), before);
        let _ = fs::remove_dir_all(&dir);
        let dir = test_dir("nokey-store");
        assert!(store_sealed(&dir, &saved_one(), None).is_err());
        assert!(!dir.join(SEALED_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_version_name_and_secret() {
        assert_eq!(validate(&config(" office ", "k")).unwrap(), "office");
        let mut old = config("office", "k");
        old["config_version"] = json!(2);
        assert!(validate(&old)
            .unwrap_err()
            .starts_with("mesh.config_version:"));
        assert!(validate(&config("", "k"))
            .unwrap_err()
            .starts_with("mesh.name:"));
        assert!(validate(&config("a/b", "k"))
            .unwrap_err()
            .starts_with("mesh.name:"));
        assert!(validate(&config(&"a".repeat(65), "k")).is_err());
        assert!(validate(&config("办公室", "k")).is_ok());
        assert!(validate(&config("office", ""))
            .unwrap_err()
            .starts_with("mesh.secret:"));
    }

    fn full_config() -> Value {
        // No `role`: the kernel's default for this platform, a full node on a personal computer.
        json!({
            "config_version": 1,
            "network": { "name": "a", "secret": "k", "kind": "managed", "secure_mode": true },
            "node": { "address": "10.0.0.5/24" },
            "peers": [{ "server": "203.0.113.10", "port": 11010, "transport": "tcp" }],
        })
    }

    #[test]
    fn a_full_node_without_listen_gets_the_default_port_on_tcp_and_udp() {
        let config = default_listen(full_config(), true, &[], |_| true);
        assert_eq!(
            config["node"]["listen"],
            json!([
                { "transport": "tcp", "port": 11010 },
                { "transport": "udp", "port": 11010 },
            ])
        );
        // The rest of the configuration stays.
        assert_eq!(config["node"]["address"], "10.0.0.5/24");
        // An explicit full role listens as well.
        let mut full = full_config();
        full["node"]["role"] = json!("full");
        assert!(default_listen(full, true, &[], |_| true)["node"]["listen"].is_array());
        // No `node` section: one is made.
        let bare = default_listen(json!({ "config_version": 1 }), true, &[], |_| true);
        assert_eq!(bare["node"]["listen"][0]["port"], 11010);
    }

    #[test]
    fn what_the_user_or_the_platform_decides_is_left_alone() {
        // An empty `listen` is the user's choice not to listen (the relay default still applies).
        let mut none = full_config();
        none["node"]["listen"] = json!([]);
        none["node"]["relay"] = json!(true);
        assert_eq!(default_listen(none.clone(), true, &[], |_| true), none);
        // A port that is written stays.
        let mut own = full_config();
        own["node"]["listen"] = json!([{ "transport": "tcp", "port": 12000 }]);
        own["node"]["relay"] = json!(false);
        assert_eq!(default_listen(own.clone(), true, &[], |_| true), own);
        // An access node that listens (or explicitly does not) is the user's: the configuration is not touched.
        let mut access = full_config();
        access["node"]["role"] = json!("access");
        access["node"]["listen"] = json!([]);
        assert_eq!(default_listen(access.clone(), true, &[], |_| true), access);
        // The phones: nothing is added, whatever the configuration says.
        assert_eq!(
            default_listen(full_config(), false, &[], |_| true),
            full_config()
        );
        // Not a configuration the function can read.
        assert_eq!(default_listen(json!("x"), true, &[], |_| true), json!("x"));
        let odd = json!({ "node": 3 });
        assert_eq!(default_listen(odd.clone(), true, &[], |_| true), odd);
    }

    #[test]
    fn a_desktop_does_not_relay_for_others_unless_the_configuration_says_so() {
        let config = default_listen(full_config(), true, &[], |_| true);
        assert_eq!(config["node"]["relay"], json!(false));
        // An explicit value, true or false, stays.
        for value in [true, false] {
            let mut explicit = full_config();
            explicit["node"]["relay"] = json!(value);
            let config = default_listen(explicit, true, &[], |_| true);
            assert_eq!(config["node"]["relay"], json!(value));
        }
        // The phones: nothing is added.
        let phone = default_listen(full_config(), false, &[], |_| true);
        assert!(phone["node"].get("relay").is_none());
    }

    #[test]
    fn a_saved_network_from_the_old_form_becomes_a_full_node_and_the_migration_is_idempotent() {
        let mut old = full_config();
        old["node"]["role"] = json!("access");
        let migrated = default_listen(old.clone(), true, &[], |_| true);
        assert!(migrated["node"].get("role").is_none());
        assert_eq!(migrated["node"]["relay"], json!(false));
        assert_eq!(migrated["node"]["listen"][0]["port"], 11010);
        assert_eq!(migrated["node"]["address"], "10.0.0.5/24");
        // Again: nothing changes.
        assert_eq!(
            default_listen(migrated.clone(), true, &[], |_| true),
            migrated
        );
        // The phones do not migrate.
        assert_eq!(default_listen(old.clone(), false, &[], |_| true), old);
        // Another explicit role stays.
        let mut other = full_config();
        other["node"]["role"] = json!("relay");
        assert_eq!(default_listen(other.clone(), true, &[], |_| true), other);
    }

    #[test]
    fn the_port_skips_those_taken_by_other_networks_and_by_other_programs() {
        let port = |config: &Value| config["node"]["listen"][0]["port"].as_u64().unwrap();
        assert_eq!(
            port(&default_listen(full_config(), true, &[11010], |_| true)),
            11011
        );
        assert_eq!(
            port(&default_listen(full_config(), true, &[11010, 11012], |p| p != 11011)),
            11013
        );
        // Held by another program: the next port.
        assert_eq!(
            port(&default_listen(full_config(), true, &[], |p| p != 11010)),
            11011
        );
        // Nothing is free: nothing is added.
        assert!(default_listen(full_config(), true, &[], |_| false)["node"]
            .get("listen")
            .is_none());
    }

    #[test]
    fn taken_ports_are_those_of_the_other_joined_networks() {
        let with_port = |name: &str, joined: bool, port: u16| SavedNetwork {
            name: name.to_string(),
            joined,
            config: json!({ "node": { "listen": [{ "transport": "tcp", "port": port }] } }),
        };
        let networks = [
            with_port("a", true, 11010),
            with_port("b", true, 11011),
            with_port("c", false, 11012),
        ];
        assert_eq!(taken_ports(&networks, "a"), vec![11011]);
        assert_eq!(taken_ports(&networks, "c"), vec![11010, 11011]);
    }

    #[test]
    fn saving_and_joining_write_the_chosen_port_back_and_keep_it() {
        let dir = std::env::temp_dir().join(format!("mesh-listen-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        save_network(&dir, full_config(), |_| Some(json!({ "ok": true }))).unwrap();
        let saved_config = load(&dir).unwrap().remove(0).config;
        if LISTENS_BY_DEFAULT {
            let port = saved_config["node"]["listen"][0]["port"].as_u64().unwrap();
            assert!(port >= 11010);
            // Saving again without a port keeps the chosen one stable through the next join.
            set_joined(&dir, "a", false, |_| None).unwrap();
            set_joined(&dir, "a", true, |_| None).unwrap();
            assert_eq!(
                load(&dir).unwrap()[0].config["node"]["listen"],
                saved_config["node"]["listen"]
            );
        } else {
            assert!(saved_config["node"].get("listen").is_none());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_network_saved_before_the_default_gets_its_port_when_it_is_joined() {
        let dir = std::env::temp_dir().join(format!("mesh-listen-old-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = vec![SavedNetwork {
            name: "a".to_string(),
            joined: true,
            config: full_config(),
        }];
        store(&dir, &old).unwrap();
        let next = with_listen_defaults(&dir, old).unwrap();
        assert_eq!(
            next[0].config["node"].get("listen").is_some(),
            LISTENS_BY_DEFAULT
        );
        // Written back.
        assert_eq!(load(&dir).unwrap(), next);
        let _ = fs::remove_dir_all(&dir);
    }

    fn key_of(config: &Value) -> String {
        config["node"]["private_key"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_new_network_gets_a_random_32_byte_key() {
        let first = with_private_key(config("a", "k"), None).unwrap();
        let second = with_private_key(config("a", "k"), None).unwrap();
        assert_eq!(STANDARD.decode(key_of(&first)).unwrap().len(), 32);
        assert_ne!(key_of(&first), key_of(&second));
        assert!(first["node"].get("role").is_none());
        // Without a node section, one is made.
        let bare = with_private_key(json!({ "config_version": 1 }), None).unwrap();
        assert!(has_private_key(&bare));
    }

    #[test]
    fn saving_again_keeps_the_saved_key() {
        let saved_config = with_private_key(config("a", "k"), None).unwrap();
        let kept = with_private_key(config("a", "k2"), Some(&saved_config)).unwrap();
        assert_eq!(key_of(&kept), key_of(&saved_config));
        assert_eq!(kept["network"]["secret"], "k2");
        // Even when the new configuration brings a different valid key.
        let other = with_private_key(config("a", "k"), None).unwrap();
        let kept = with_private_key(other, Some(&saved_config)).unwrap();
        assert_eq!(key_of(&kept), key_of(&saved_config));
    }

    #[test]
    fn a_valid_incoming_key_stays_and_an_invalid_one_is_replaced() {
        let key = STANDARD.encode([7u8; 32]);
        let mut incoming = config("a", "k");
        incoming["node"]["private_key"] = json!(key);
        let kept = with_private_key(incoming, None).unwrap();
        assert_eq!(key_of(&kept), key);
        // A saved configuration without a valid key does not count.
        let mut old = config("a", "k");
        old["node"]["private_key"] = json!("not base64");
        let mut incoming = config("a", "k");
        incoming["node"]["private_key"] = json!(key);
        assert_eq!(
            key_of(&with_private_key(incoming, Some(&old)).unwrap()),
            key
        );
        for bad in [
            json!("not base64!"),
            json!(STANDARD.encode([1u8; 31])),
            json!(STANDARD.encode([1u8; 33])),
            json!(5),
        ] {
            let mut incoming = config("a", "k");
            incoming["node"]["private_key"] = bad.clone();
            let fixed = with_private_key(incoming, None).unwrap();
            assert!(has_private_key(&fixed));
            assert_ne!(fixed["node"]["private_key"], bad);
        }
    }

    #[test]
    fn the_instance_id_is_a_lowercase_uuid_v4() {
        let first = uuid_v4([0xff; 16]);
        assert_eq!(first, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert!(is_instance_id(&first));
        let mut one = [0u8; 16];
        let mut two = [0u8; 16];
        getrandom::getrandom(&mut one).unwrap();
        getrandom::getrandom(&mut two).unwrap();
        let (one, two) = (uuid_v4(one), uuid_v4(two));
        assert_ne!(one, two);
        for id in [&one, &two] {
            assert!(is_instance_id(id));
            assert_eq!(id.len(), 36);
            assert_eq!(id.as_bytes()[14], b'4');
            assert!(matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
            assert_eq!(id.to_lowercase(), **id);
        }
    }

    #[test]
    fn the_instance_id_format_is_checked() {
        assert!(is_instance_id("a"));
        assert!(is_instance_id("0-A-z"));
        assert!(is_instance_id(&"a".repeat(64)));
        assert!(!is_instance_id(""));
        assert!(!is_instance_id("-abc"));
        assert!(!is_instance_id(&"a".repeat(65)));
        assert!(!is_instance_id("abc_def"));
        assert!(!is_instance_id("abc def"));
        assert!(!is_instance_id("设备"));
        assert!(!is_instance_id("abc\u{e9}"));
    }

    #[test]
    fn injecting_the_instance_id_overwrites_a_foreign_one_and_keeps_the_rest() {
        let mut incoming = config("a", "s");
        incoming["node"] = json!({ "instance_id": "someone-else", "address": "10.0.0.2" });
        let fixed = with_instance_id(incoming, "mine-1");
        assert_eq!(fixed["node"]["instance_id"], "mine-1");
        assert_eq!(fixed["node"]["address"], "10.0.0.2");
        assert_eq!(fixed["network"]["name"], "a");
        let bare = with_instance_id(json!({ "config_version": 1 }), "mine-1");
        assert_eq!(bare["node"]["instance_id"], "mine-1");
    }

    #[test]
    fn the_instance_id_file_is_made_once_and_a_bad_one_is_an_error() {
        let dir = std::env::temp_dir().join(format!("mesh-instance-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let first = instance_id(&dir).unwrap();
        assert!(is_instance_id(&first));
        assert_eq!(instance_id(&dir).unwrap(), first);
        fs::write(dir.join(INSTANCE_FILE), b"-bad").unwrap();
        assert!(instance_id(&dir).is_err());
        assert_eq!(fs::read(dir.join(INSTANCE_FILE)).unwrap(), b"-bad");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_keeps_one_instance_id_in_every_network() {
        let dir = std::env::temp_dir().join(format!("mesh-iid-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut foreign = config("a", "s");
        foreign["node"] = json!({ "instance_id": "someone-else" });
        save_network(&dir, foreign, |_| None).unwrap();
        save_network(&dir, config("b", "s"), |_| None).unwrap();
        save_network(&dir, config("a", "s2"), |_| None).unwrap();
        let id = instance_id(&dir).unwrap();
        for network in load(&dir).unwrap() {
            assert_eq!(network.config["node"]["instance_id"], id.as_str());
        }
        // A network saved before the ID existed gets it when joined and in the engine's profile.
        let mut old = config("old", "s");
        old["node"] = json!({ "instance_id": "stale" });
        let old = SavedNetwork {
            name: "old".into(),
            joined: true,
            config: old,
        };
        let carried = with_instance_ids(&dir, vec![old]).unwrap();
        assert_eq!(carried[0].config["node"]["instance_id"], id.as_str());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_and_joining_store_one_key_per_network() {
        let dir = std::env::temp_dir().join(format!("mesh-key-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        let first = key_of(&load(&dir).unwrap()[0].config);
        save_network(&dir, config("a", "s2"), |_| None).unwrap();
        assert_eq!(key_of(&load(&dir).unwrap()[0].config), first);
        // An old network without a key gets one when it is joined, and the engine hears of it.
        store(
            &dir,
            &[SavedNetwork {
                name: "old".into(),
                joined: false,
                config: config("old", "s"),
            }],
        )
        .unwrap();
        let mut sent = Vec::new();
        set_joined(&dir, "old", true, |request| {
            sent.push(request["cmd"].as_str().unwrap().to_string());
            Some(json!({ "ok": true }))
        })
        .unwrap();
        assert!(has_private_key(&load(&dir).unwrap()[0].config));
        assert_eq!(sent, ["mesh_save_network", "mesh_join"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_network_with_no_key_is_known_before_it_is_joined() {
        let old = config("old", "s");
        assert!(!has_private_key(&old));
        let keyed = with_private_key(old, None).unwrap();
        assert!(has_private_key(&keyed));
        let again = with_private_key(keyed.clone(), None).unwrap();
        assert_eq!(key_of(&again), key_of(&keyed));
    }

    #[test]
    fn summaries_and_the_offline_status_leave_the_key_out() {
        let keyed = with_private_key(config("a", "s3cret"), None).unwrap();
        let key = key_of(&keyed);
        let networks = [SavedNetwork {
            name: "a".into(),
            joined: true,
            config: keyed,
        }];
        assert!(!serde_json::to_string(&summaries(&networks))
            .unwrap()
            .contains(&key));
        assert!(!offline_status(&networks).to_string().contains(&key));
    }

    #[test]
    fn one_network_is_joined_at_a_time() {
        let networks = saved(&[], "a", config("a", "k"));
        let networks = saved(&networks, "b", config("b", "k"));
        let joined_names = |networks: &[SavedNetwork]| {
            networks
                .iter()
                .filter(|network| network.joined)
                .map(|network| network.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(joined_names(&networks), ["b"]);
        let networks = joined(&networks, "a", true).unwrap();
        assert_eq!(joined_names(&networks), ["a"]);
        let networks = joined(&networks, "a", false).unwrap();
        assert!(joined_names(&networks).is_empty());
        assert!(joined(&networks, "c", true).is_none());
        // Saving again under the same name replaces it.
        assert_eq!(saved(&networks, "a", config("a", "k2")).len(), 2);
    }

    #[test]
    fn summaries_leave_the_secret_out() {
        let mut standard = config("b", "k");
        standard["network"]["secure_mode"] = json!(false);
        standard["node"]["address"] = json!("10.144.144.5/24");
        let mut open = config("c", "k");
        open["network"]["cipher"] = json!("none");
        let networks = [
            SavedNetwork {
                name: "a".into(),
                joined: true,
                config: config("a", "s3cret"),
            },
            SavedNetwork {
                name: "b".into(),
                joined: false,
                config: standard,
            },
            SavedNetwork {
                name: "c".into(),
                joined: false,
                config: open,
            },
        ];
        let summaries = summaries(&networks);
        assert!(!serde_json::to_string(&summaries)
            .unwrap()
            .contains("s3cret"));
        assert_eq!(summaries[0].security, "forward_secrecy");
        assert_eq!(summaries[0].peers, 1);
        assert_eq!(summaries[1].security, "standard");
        assert_eq!(summaries[1].address.as_deref(), Some("10.144.144.5/24"));
        assert_eq!(summaries[2].security, "none");
    }

    #[test]
    fn outbound_keys_match_the_apple_clients() {
        assert_eq!(outbound_key("office-1.lab_a"), "mesh-office-1.lab_a");
        assert_eq!(outbound_key("a b"), "mesh-x612062");
        assert_ne!(outbound_key("a b"), outbound_key("a_b"));
        assert!(outbound_key("办公室")
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')));
    }

    #[test]
    fn only_joined_networks_become_outbounds() {
        let networks = [
            SavedNetwork {
                name: "a".into(),
                joined: true,
                config: config("a", "k"),
            },
            SavedNetwork {
                name: "b".into(),
                joined: false,
                config: config("b", "k"),
            },
        ];
        let outbounds = outbounds(&networks);
        assert_eq!(outbounds.keys().collect::<Vec<_>>(), ["mesh-a"]);
        assert_eq!(outbounds["mesh-a"]["type"], "mesh");
        assert_eq!(outbounds["mesh-a"]["network"]["secret"], "k");
    }

    #[test]
    fn adds_outbounds_beside_a_routing_section() {
        let profile = json!({
            "schema_version": 1,
            "routing": { "outbounds": { "n1": { "type": "shadowsocks" } }, "rules": ["FINAL,n1"], "groups": [] },
        });
        let mut mesh = Map::new();
        mesh.insert("mesh-a".into(), json!({ "type": "mesh" }));
        mesh.insert("n1".into(), json!({ "type": "mesh" }));
        let meshed = with_outbounds(&profile, &mesh).unwrap();
        assert_eq!(meshed["routing"]["outbounds"]["mesh-a"]["type"], "mesh");
        assert_eq!(meshed["routing"]["outbounds"]["n1"]["type"], "shadowsocks");
        assert_eq!(meshed["routing"]["rules"], json!(["FINAL,n1"]));
        assert!(with_outbounds(&profile, &Map::new()).is_none());
    }

    #[test]
    fn gives_a_single_node_a_routing_section() {
        let profile = json!({ "schema_version": 1, "outbound": { "type": "direct" } });
        let mut mesh = Map::new();
        mesh.insert("mesh-a".into(), json!({ "type": "mesh" }));
        let meshed = with_outbounds(&profile, &mesh).unwrap();
        assert!(meshed.get("outbound").is_none());
        assert_eq!(meshed["routing"]["outbounds"]["node"]["type"], "direct");
        assert_eq!(meshed["routing"]["rules"], json!(["FINAL,node"]));
        assert_eq!(meshed["routing"]["global"], "node");
    }

    #[test]
    fn a_missing_file_is_no_networks_and_a_broken_one_an_error() {
        let dir = std::env::temp_dir().join(format!("mesh-load-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).unwrap().is_empty());
        fs::write(path(&dir), b"{").unwrap();
        assert!(load(&dir).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_joining_and_removing_keep_the_file_and_tell_a_running_engine() {
        let dir = std::env::temp_dir().join(format!("mesh-change-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut sent = Vec::new();
        let mut engine = |request: Value| {
            sent.push(request["cmd"].as_str().unwrap().to_string());
            Some(json!({ "ok": true }))
        };
        assert_eq!(
            save_network(&dir, config("a", "s"), &mut engine).unwrap(),
            json!({ "ok": true })
        );
        assert_eq!(
            save_network(&dir, config("b", "s"), &mut engine).unwrap(),
            json!({ "ok": true })
        );
        // A device joins one network at a time: saving b left a.
        let joined: Vec<_> = load(&dir)
            .unwrap()
            .into_iter()
            .map(|network| (network.name, network.joined))
            .collect();
        assert_eq!(joined, [("a".to_string(), false), ("b".to_string(), true)]);
        assert_eq!(
            sent,
            [
                "mesh_save_network",
                "mesh_join",
                "mesh_leave",
                "mesh_save_network",
                "mesh_join"
            ]
        );

        // A refusal changes nothing that was saved.
        let refused = json!({ "ok": false, "error": { "code": "mesh.join_failed" } });
        assert_eq!(
            set_joined(&dir, "a", true, |_| Some(refused.clone())).unwrap(),
            refused
        );
        assert!(load(&dir)
            .unwrap()
            .iter()
            .any(|network| network.name == "b" && network.joined));
        // With no engine running only the saved choice changes.
        assert_eq!(
            set_joined(&dir, "a", true, |_| None).unwrap(),
            json!({ "ok": true })
        );
        assert!(load(&dir)
            .unwrap()
            .iter()
            .all(|network| network.joined == (network.name == "a")));
        assert!(set_joined(&dir, "c", true, |_| None)
            .unwrap_err()
            .starts_with("mesh.not_found"));

        assert_eq!(
            remove_network(&dir, "a", |_| None).unwrap(),
            json!({ "ok": true })
        );
        assert_eq!(load(&dir).unwrap().len(), 1);
        assert!(remove_network(&dir, "a", |_| None).is_err());
        assert!(save_network(&dir, json!({ "config_version": 2 }), |_| None).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    fn one_path() -> Value {
        json!([{ "to_subnet": "192.168.20.0/24", "via": ["10.144.0.1"] }])
    }

    fn saved_routing(dir: &Path, name: &str) -> (Value, Value) {
        let network = load(dir)
            .unwrap()
            .into_iter()
            .find(|network| network.name == name)
            .unwrap();
        (
            network.config["routing"]["paths"].clone(),
            network.config["routing"]["policy"].clone(),
        )
    }

    #[test]
    fn a_routing_edit_is_stored_exactly_as_the_engine_took_it() {
        if !ENABLED {
            return;
        }
        let dir = test_dir("routing-stored");
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        let mut sent = Vec::new();
        let answer = save_routing(&dir, "a", Some(one_path()), None, |request| {
            sent.push(request);
            Some(json!({ "ok": true }))
        })
        .unwrap();
        assert_eq!(answer, json!({ "ok": true }));
        assert_eq!(
            sent,
            [json!({ "cmd": "mesh_set_paths", "network": "a", "paths": one_path() })]
        );
        assert_eq!(saved_routing(&dir, "a"), (one_path(), Value::Null));

        let mut sent = Vec::new();
        save_routing(&dir, "a", None, Some("hops"), |request| {
            sent.push(request);
            Some(json!({ "ok": true }))
        })
        .unwrap();
        assert_eq!(
            sent,
            [json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" })]
        );
        // The paths stay, and the rest of the configuration with them.
        assert_eq!(saved_routing(&dir, "a"), (one_path(), json!("hops")));
        let config = load(&dir).unwrap().remove(0).config;
        assert_eq!(config["network"]["secret"], "s");
        assert_eq!(config["peers"].as_array().unwrap().len(), 1);

        // The saved copy is what a start injects into the profile (`outbounds`).
        let entries = outbounds(&load(&dir).unwrap());
        let entry = &entries["mesh-a"];
        assert_eq!(entry["routing"]["paths"], one_path());
        assert_eq!(entry["routing"]["policy"], "hops");

        // An empty list clears the paths; with no engine only the file changes.
        save_routing(&dir, "a", Some(json!([])), None, |_| None).unwrap();
        assert_eq!(saved_routing(&dir, "a"), (json!([]), json!("hops")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_refused_routing_edit_saves_nothing_and_a_half_taken_one_is_undone() {
        if !ENABLED {
            return;
        }
        let dir = test_dir("routing-refused");
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        save_routing(&dir, "a", Some(one_path()), Some("hops"), |_| None).unwrap();
        let refused = json!({ "ok": false, "error": { "code": "managed_owner_conflict" } });
        assert_eq!(
            save_routing(&dir, "a", Some(json!([])), None, |_| Some(refused.clone())).unwrap(),
            refused
        );
        assert_eq!(saved_routing(&dir, "a"), (one_path(), json!("hops")));

        // Both at once: the policy was refused after the paths were taken, so the old paths go back.
        let mut sent = Vec::new();
        let answer = save_routing(&dir, "a", Some(json!([])), Some("latency"), |request| {
            sent.push(request.clone());
            Some(if request["cmd"] == "mesh_set_policy" {
                refused.clone()
            } else {
                json!({ "ok": true })
            })
        })
        .unwrap();
        assert_eq!(answer, refused);
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2]["cmd"], "mesh_set_paths");
        assert_eq!(sent[2]["paths"], one_path());
        assert_eq!(saved_routing(&dir, "a"), (one_path(), json!("hops")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn a_routing_edit_the_file_cannot_hold_is_sent_back_to_the_engine() {
        if !ENABLED {
            return;
        }
        let dir = test_dir("routing-rollback");
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        save_routing(&dir, "a", Some(one_path()), Some("hops"), |_| None).unwrap();
        let mut sent = Vec::new();
        let answer = save_routing(&dir, "a", Some(json!([])), Some("latency"), |request| {
            // The engine takes the first command; then the file is gone and a folder is in its place.
            if sent.is_empty() {
                fs::remove_file(path(&dir)).unwrap();
                fs::create_dir(path(&dir)).unwrap();
            }
            sent.push(request);
            Some(json!({ "ok": true }))
        })
        .unwrap();
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"]["code"], "routing_not_saved");
        assert!(answer["error"]["detail"]
            .as_str()
            .unwrap()
            .contains("could not be saved"));
        // The engine took both and was told the old values after the write failed.
        assert_eq!(sent.len(), 4);
        assert_eq!(
            sent[2],
            json!({ "cmd": "mesh_set_paths", "network": "a", "paths": one_path() })
        );
        assert_eq!(
            sent[3],
            json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" })
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_undo_the_engine_refuses_is_not_called_restored() {
        if !ENABLED {
            return;
        }
        let dir = test_dir("routing-undo-refused");
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        // The paths are taken, the policy is refused, and the engine refuses to take the paths back.
        let mut sent = Vec::new();
        let answer = save_routing(&dir, "a", Some(one_path()), Some("hops"), |request| {
            sent.push(request);
            Some(match sent.len() {
                1 => json!({ "ok": true }),
                _ => json!({ "ok": false, "error": { "code": "invalid_argument" } }),
            })
        })
        .unwrap();
        assert_eq!(answer["error"]["code"], "routing_not_restored");
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2]["cmd"], "mesh_set_paths");
        assert_eq!(saved_routing(&dir, "a"), (Value::Null, Value::Null));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn an_edit_the_file_cannot_hold_and_the_engine_cannot_undo_is_not_called_restored() {
        if !ENABLED {
            return;
        }
        for undo_fails in [0, 1] {
            let dir = test_dir(&format!("routing-not-restored-{undo_fails}"));
            save_network(&dir, config("a", "s"), |_| None).unwrap();
            let mut sent = Vec::new();
            let answer = save_routing(&dir, "a", Some(one_path()), Some("hops"), |request| {
                if sent.is_empty() {
                    fs::remove_file(path(&dir)).unwrap();
                    fs::create_dir(path(&dir)).unwrap();
                }
                sent.push(request);
                // Both edits are taken; of the two undos, the one at `undo_fails` is refused.
                if sent.len() > 2 && sent.len() - 3 == undo_fails {
                    Some(json!({ "ok": false, "error": { "code": "other" } }))
                } else {
                    Some(json!({ "ok": true }))
                }
            })
            .unwrap();
            assert_eq!(answer["ok"], false);
            assert_eq!(answer["error"]["code"], "routing_not_restored");
            assert!(answer["error"]["detail"]
                .as_str()
                .unwrap()
                .contains("could not be saved"));
            // Both undos were tried, whichever one failed.
            assert_eq!(sent.len(), 4);
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_routing_edit_of_an_unknown_network_or_bad_value_is_refused_before_the_engine() {
        if !ENABLED {
            return;
        }
        let dir = test_dir("routing-unknown");
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        let mut asked = false;
        let mut engine = |_: Value| {
            asked = true;
            Some(json!({ "ok": true }))
        };
        assert!(save_routing(&dir, "b", Some(one_path()), None, &mut engine)
            .unwrap_err()
            .starts_with("mesh.not_found"));
        assert!(save_routing(&dir, "a", Some(json!({})), None, &mut engine)
            .unwrap_err()
            .starts_with("error.invalid_routing"));
        assert!(save_routing(&dir, "a", None, Some("fastest"), &mut engine)
            .unwrap_err()
            .starts_with("error.invalid_routing"));
        assert!(!asked);
        assert_eq!(saved_routing(&dir, "a"), (Value::Null, Value::Null));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn routing_edits_are_read_from_the_engine_commands() {
        let paths = json!({ "cmd": "mesh_set_paths", "network": "a", "paths": one_path() });
        assert_eq!(
            routing_edit(&paths),
            Some(RoutingEdit {
                network: "a".into(),
                paths: Some(one_path()),
                policy: None
            })
        );
        let policy = json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" });
        assert_eq!(
            routing_edit(&policy).unwrap().policy.as_deref(),
            Some("hops")
        );
        assert_eq!(
            routing_edit(&json!({ "cmd": "mesh_set_paths", "network": "a" })),
            None
        );
        assert_eq!(
            routing_edit(&json!({ "cmd": "mesh_join", "network": "a" })),
            None
        );
    }

    #[test]
    fn the_status_says_whether_its_network_is_saved_here() {
        if !ENABLED {
            return;
        }
        let dir = test_dir("saved-here");
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        let mut saved = json!({ "network": { "id": "a" } });
        mark_saved(&dir, &mut saved);
        assert_eq!(saved["network"]["savedHere"], true);
        let mut foreign = json!({ "network": { "id": "from-profile" } });
        mark_saved(&dir, &mut foreign);
        assert_eq!(foreign["network"]["savedHere"], false);
        // No network or no answer: left as it is.
        let mut none = json!({ "ok": false });
        mark_saved(&dir, &mut none);
        assert_eq!(none, json!({ "ok": false }));
        // An unreadable file marks nothing.
        fs::write(path(&dir), b"{").unwrap();
        let mut unknown = json!({ "network": { "id": "a" } });
        mark_saved(&dir, &mut unknown);
        assert!(unknown["network"].get("savedHere").is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_closed_release_gate_keeps_mesh_out() {
        // Every release build has the gate open (client 1.2.0); the closed behaviour is what the value-taking
        // helpers do with `false`, which is what a closed build would have passed.
        const { assert!(ENABLED && V04_ENABLED) };
        assert!(gate_for(true).is_ok());
        assert!(gate_for(false).unwrap_err().starts_with("mesh.disabled"));
        let dir = std::env::temp_dir().join(format!("mesh-gate-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        store(
            &dir,
            &[SavedNetwork {
                name: "a".into(),
                joined: true,
                config: config("a", "s"),
            }],
        )
        .unwrap();
        let envelope = json!({ "schema_version": 1, "outbound": { "type": "direct" } }).to_string();
        assert_eq!(joined_into(&dir, envelope.clone(), false), (envelope, None));
        // Saving and joining are refused for every caller, without asking an engine; leaving and removing stay
        // open (the gate as a value is what a closed build passes the public functions).
        let mut asked = false;
        assert!(save_network_gated(&dir, config("b", "s"), false, |_| {
            asked = true;
            None
        })
        .unwrap_err()
        .starts_with("mesh.disabled"));
        assert!(set_joined_gated(&dir, "a", true, false, |_| {
            asked = true;
            None
        })
        .unwrap_err()
        .starts_with("mesh.disabled"));
        assert!(!asked);
        // Nothing was saved by the refused calls.
        assert_eq!(load(&dir).unwrap().len(), 1);
        assert_eq!(
            set_joined_gated(&dir, "a", false, false, |_| None).unwrap(),
            json!({ "ok": true })
        );
        assert_eq!(
            remove_network(&dir, "a", |_| None).unwrap(),
            json!({ "ok": true })
        );
        // The same calls with the gate open reach the engine.
        let mut open_asked = false;
        save_network_gated(&dir, config("b", "s"), true, |_| {
            open_asked = true;
            None
        })
        .unwrap();
        assert!(open_asked);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Opening the release gate only exposes the capability. A fresh client, or a saved network that the user
    /// has not joined, must not acquire a mesh identity or put a mesh outbound into an ordinary proxy profile.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn enabling_mesh_does_not_enroll_a_fresh_or_unjoined_client() {
        let dir = test_dir("no-auto-enrollment");
        let envelope = super::super::engine::direct_envelope();
        assert_eq!(
            with_joined(&dir, envelope.clone()),
            (envelope.clone(), None)
        );
        assert!(
            !path(&dir).exists(),
            "a fresh client must not save a network"
        );
        assert!(!dir.join(INSTANCE_FILE).exists());

        let mut networks = saved_one();
        networks[0].joined = false;
        store(&dir, &networks).unwrap();
        assert_eq!(with_joined(&dir, envelope.clone()), (envelope, None));
        assert_eq!(load(&dir).unwrap(), networks);
        assert!(!dir.join(INSTANCE_FILE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joined_networks_join_the_envelope() {
        let dir = std::env::temp_dir().join(format!("mesh-envelope-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let envelope = json!({ "schema_version": 1, "outbound": { "type": "direct" } }).to_string();
        // None joined: the envelope stays.
        assert_eq!(
            with_joined(&dir, envelope.clone()),
            (envelope.clone(), None)
        );
        fs::write(path(&dir), b"{").unwrap();
        let (kept, why) = with_joined(&dir, envelope.clone());
        assert_eq!(kept, envelope);
        assert!(why.is_some(), "an unreadable file is logged");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_mesh_only_profile_has_only_the_mesh_and_direct() {
        let networks = [SavedNetwork {
            name: "office".to_string(),
            joined: true,
            config: config("office", "s"),
        }];
        let profile = only_profile(&outbounds(&networks)).unwrap();
        assert!(profile.get("outbound").is_none());
        assert!(
            profile.get("mode").is_none(),
            "the rule mode is the default"
        );
        assert_eq!(profile["profile_id"], ONLY_PROFILE_ID);
        let routing = &profile["routing"];
        assert_eq!(
            routing["outbounds"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["mesh-office"]
        );
        assert_eq!(routing["rules"], json!(["FINAL,DIRECT"]));
        assert!(only_profile(&Map::new()).is_none());
    }

    fn with_address(mut config: Value, address: &str) -> Value {
        config["node"]["address"] = json!(address);
        config
    }

    /// The kernel needs `node.address` of a network the device joins on its own: without one the engine refuses the
    /// configuration, and the page said "joining" for ever. A panel's `address_allocations` do not stand in for it.
    #[test]
    fn a_refused_network_stays_failed_until_the_engine_runs_it() {
        let networks = [SavedNetwork {
            name: "a".to_string(),
            joined: true,
            config: with_address(config("a", "s"), "10.0.0.2/24"),
        }];
        let refusal = json!({ "ok": false, "error": { "code": "mesh.join_failed" } });
        assert_eq!(refusal_code(&refusal).as_deref(), Some("config_rejected"));
        assert_eq!(
            refusal_code(&json!({ "ok": false, "error": { "code": "secret_mismatch" } }))
                .as_deref(),
            Some("secret_mismatch")
        );
        assert_eq!(refusal_code(&json!({ "ok": true })), None);
        assert_eq!(
            refusal_code(&json!({ "ok": false, "error": { "code": "unsupported" } })),
            None
        );
        let mut refused = Refused::new();
        refused.insert("a".into(), "config_rejected".into());
        // Absent, or shown joining: failed with the reason, on every read.
        for status in [
            json!({}),
            json!({ "network": null }),
            json!({ "network": { "id": "a", "state": "joining", "failure": null } }),
            json!({ "network": { "id": "a", "state": "not_joined" } }),
        ] {
            for _ in 0..2 {
                let mut status = status.clone();
                with_refusals(&mut status, &networks, &mut refused);
                assert_eq!(status["network"]["id"], "a");
                assert_eq!(status["network"]["state"], "failed");
                assert_eq!(status["network"]["failure"]["code"], "config_rejected");
            }
        }
        // The engine's own failure is kept; another network on the page is left alone.
        let mut own = json!({ "network": { "id": "a", "state": "joining", "failure": { "code": "secret_mismatch" } } });
        with_refusals(&mut own, &networks, &mut refused);
        assert_eq!(own["network"]["failure"]["code"], "secret_mismatch");
        let mut other = json!({ "network": { "id": "b", "state": "joining" } });
        with_refusals(&mut other, &networks, &mut refused);
        assert_eq!(other["network"]["state"], "joining");
        // A missing address is the more specific reason.
        let mut no_address = json!({});
        with_refusals(
            &mut no_address,
            &[SavedNetwork {
                config: config("a", "s"),
                ..networks[0].clone()
            }],
            &mut refused,
        );
        assert_eq!(no_address["network"]["failure"]["code"], "address_missing");
        // The engine running it ends the refusal for good.
        let mut running = json!({ "network": { "id": "a", "state": "joined" } });
        with_refusals(&mut running, &networks, &mut refused);
        assert_eq!(running["network"]["state"], "joined");
        assert!(refused.is_empty());
        let mut later = json!({ "network": { "id": "a", "state": "joining" } });
        with_refusals(&mut later, &networks, &mut refused);
        assert_eq!(later["network"]["state"], "joining");
    }

    #[test]
    fn a_joined_network_without_an_address_is_failed_with_its_reason() {
        let saved = |config: Value, joined: bool| {
            [SavedNetwork {
                name: "a".to_string(),
                joined,
                config,
            }]
        };
        let status = offline_status(&saved(config("a", "s"), true));
        assert_eq!(status["network"]["state"], "failed");
        assert_eq!(status["network"]["failure"]["code"], "address_missing");
        // A blank address is none.
        let blank = offline_status(&saved(with_address(config("a", "s"), "  "), true));
        assert_eq!(blank["network"]["failure"]["code"], "address_missing");
        // An address is not missing; allocations alone are; a network that is not joined has not failed.
        let fixed = offline_status(&saved(with_address(config("a", "s"), "10.0.0.2/24"), true));
        assert_eq!(fixed["network"]["state"], "joining");
        assert!(fixed["network"].get("failure").is_none());
        let mut allocated = config("a", "s");
        allocated["network"]["address_allocations"] =
            json!([{ "instance_id": "x", "address": "10.0.0.9/24" }]);
        assert!(address_missing(&allocated));
        let left = offline_status(&saved(config("a", "s"), false));
        assert_eq!(left["network"]["state"], "not_joined");
    }

    #[test]
    fn the_offline_status_names_the_joined_network() {
        assert_eq!(offline_status(&[]), json!({}));
        let networks = [
            SavedNetwork {
                name: "a".to_string(),
                joined: false,
                config: config("a", "s"),
            },
            SavedNetwork {
                name: "b".to_string(),
                joined: true,
                config: with_address(config("b", "s"), "10.144.144.5/24"),
            },
        ];
        let status = offline_status(&networks);
        assert_eq!(status["network"]["id"], "b");
        assert_eq!(status["network"]["state"], "joining");
        assert_eq!(status["network"]["security"], "forward_secrecy");
        assert_eq!(status["network"]["engineRunning"], false);
        assert!(status.get("members").is_none());
        assert_eq!(
            offline_status(&networks[..1])["network"]["state"],
            "not_joined"
        );
    }

    #[test]
    fn reads_the_tunnel_section_and_routes_only_the_mesh() {
        let status = json!({
            "statusVersion": 1,
            "tunnel": {
                "routes": ["10.144.144.0/24", "192.168.20.0/24"],
                "routesVersion": 3,
                "dns": { "servers": ["198.18.0.2"], "matchDomains": ["office.internal"] },
            },
        });
        let tunnel = Tunnel::from_status(&status).unwrap();
        assert_eq!(tunnel.routes_version, 3);
        assert_eq!(tunnel.match_domains, ["office.internal"]);
        let (routes, dns) = Tunnel::routes_and_dns(Some(&tunnel));
        assert_eq!(
            routes,
            ["10.144.144.0/24", "192.168.20.0/24", "198.18.0.2/32"]
        );
        assert_eq!(dns, ["198.18.0.2"]);
        assert!(!routes.iter().any(|route| route == "0.0.0.0/0"));

        // Without suffixes the device keeps its own DNS.
        let bare = Tunnel {
            match_domains: Vec::new(),
            ..tunnel
        };
        assert_eq!(
            Tunnel::routes_and_dns(Some(&bare)),
            (bare.routes.clone(), Vec::new())
        );

        let no_dns = Tunnel::from_status(
            &json!({"tunnel": {"routes": [], "routesVersion": 1, "dns": null}}),
        );
        assert_eq!(no_dns.unwrap().dns_servers, Vec::<String>::new());
        assert!(
            Tunnel::from_status(&json!({"ok": false, "error": {"code": "unsupported"}})).is_none()
        );
        // Before the engine answers, nothing is routed.
        assert_eq!(Tunnel::routes_and_dns(None), (Vec::new(), Vec::new()));
    }

    #[test]
    fn the_tunnel_never_carries_a_route_wider_than_a_mesh() {
        let wide = [
            "0.0.0.0/0",
            "0.0.0.0/1",
            "128.0.0.0/1",
            "0.0.0.0/7",
            "::/0",
            "::/1",
            "8000::/1",
            "2000::/3",
            "fc00::/6",
        ];
        let narrow = [
            "10.0.0.0/8",
            "fc00::/7",
            "10.144.144.0/24",
            "198.18.0.2",
            "fd00::1",
        ];
        let routes: Vec<&str> = wide.iter().chain(narrow.iter()).copied().collect();
        let tunnel =
            Tunnel::from_status(&json!({ "tunnel": { "routes": routes, "routesVersion": 1 } }))
                .unwrap();
        assert_eq!(tunnel.routes, narrow);
        assert_eq!(tunnel.refused, wide);
        let (carried, _) = Tunnel::routes_and_dns(Some(&tunnel));
        assert!(!carried.iter().any(|route| too_wide(route)), "{carried:?}");
        assert!(!too_wide("not a route"));
        assert!(!too_wide("10.0.0.0/x"));
    }

    #[test]
    fn strip_v04_leaves_the_kernel_0_3_fields() {
        let mut status = json!({
            "network": { "state": "joined" },
            "regions": [{ "code": "eu" }],
            "links": [],
            "regionRequests": [],
            "externalBridge": {},
            "refusedAdvertisements": 1,
            "self": {
                "id": "a", "region": "eu", "regionBasis": {}, "regionState": "auto", "regionRequest": null,
                "regionSuggestion": null, "backbone": null, "hostMode": true, "address": "10.0.0.1/24"
            },
            "members": [{ "id": "b", "region": "eu", "vms": [], "externalBridge": true, "bridgesExternal": true, "role": "host" }],
            "subnets": [{ "cidr": "10.1.0.0/24", "region": "eu", "kind": "lan", "hostGroup": null, "bridge": "b", "name": "x", "state": "ok" }],
        });
        strip_v04(&mut status);
        assert_eq!(
            status,
            json!({
                "network": { "state": "joined" },
                "refusedAdvertisements": 1,
                "self": { "id": "a", "address": "10.0.0.1/24" },
                "members": [{ "id": "b", "role": "host" }],
                "subnets": [{ "cidr": "10.1.0.0/24", "state": "ok" }],
            })
        );
        // A snapshot that is not an object is left alone.
        let mut other = json!(null);
        strip_v04(&mut other);
        assert_eq!(other, json!(null));
    }

    #[test]
    fn the_0_4_gate_is_inside_the_mesh_gate() {
        let mut status = json!({ "regions": [], "members": [{ "id": "b", "vms": [] }] });
        gate_status(&mut status);
        assert_eq!(status.get("regions").is_some(), V04_ENABLED);
        // Closed, the page reads as it did on kernel 0.3 (the value-taking `strip_v04` is what `gate_status` calls).
        let mut closed = json!({ "regions": [], "members": [{ "id": "b", "vms": [] }] });
        strip_v04(&mut closed);
        assert!(closed.get("regions").is_none());
        assert!(closed["members"][0].get("vms").is_none());
    }

    #[test]
    fn a_closed_gate_refuses_a_profile_with_a_mesh_outbound() {
        let object = json!({ "routing": { "outbounds": {
            "node": { "type": "ss" }, "mesh-x": { "type": "mesh" } }, "rules": ["FINAL,mesh-x"] } });
        let array = json!({ "routing": { "outbounds": [{ "type": "ss" }, { "type": "mesh" }] } });
        let top = json!({ "outbound": { "type": "mesh" } });
        let top_via = json!({ "outbound": { "type": "ss", "via": { "type": "mesh" } } });
        let entry_via = json!({ "routing": { "outbounds": {
            "a": { "type": "ss", "via": { "type": "ss", "via": { "type": "mesh" } } } } } });
        let array_via =
            json!({ "routing": { "outbounds": [{ "type": "ss", "via": { "type": "mesh" } }] } });
        for config in [&object, &array, &top, &top_via, &entry_via, &array_via] {
            let error = refuse_outbounds(false, config).unwrap_err();
            assert!(is_gated_refusal(&error), "{error}");
            assert!(error.starts_with("error.mesh_gated: "), "{error}");
            assert_eq!(refuse_outbounds(true, config), Ok(()));
        }
    }

    #[test]
    fn a_closed_gate_lets_other_profiles_through() {
        let plain = json!({ "routing": { "outbounds": { "node": { "type": "ss" }, "Mesh": { "type": "Mesh" } } } });
        let plain_via =
            json!({ "outbound": { "type": "ss", "via": { "type": "ss", "via": "mesh" } } });
        for config in [
            &plain,
            &plain_via,
            &json!({ "outbound": { "type": "ss" } }),
            &json!({}),
            &json!({ "routing": { "outbounds": 1 } }),
        ] {
            assert_eq!(refuse_outbounds(false, config), Ok(()));
        }
        assert_eq!(refuse_gated_envelope("not json"), Ok(()));
    }

    /// Both starts refuse a mesh profile before anything runs, so that removing the call fails here (with the gate
    /// value `false`, as a closed build passes it).
    #[test]
    fn engine_and_mesh_only_starts_are_gated() {
        let envelope = r#"{"outbound":{"type":"mesh"}}"#;
        #[cfg(not(target_os = "android"))]
        {
            let error = super::super::engine::Engine::default()
                .start_gated(envelope, "node", 0, false)
                .unwrap_err();
            assert!(is_gated_refusal(&error), "{error}");
        }
        // `MeshOnly::start` takes its envelope from `prepared_start`, which refuses the same way.
        let error = prepared_start(envelope, false).unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
    }

    /// A refused start stops the engine that ran before it (no stale engine behind the error). Moving the check back
    /// before `stop_runtime` fails here. (`MeshOnly` needs a TUN descriptor to run at all, so only `Engine` can be
    /// started in a test.)
    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_refused_start_stops_the_engine_that_ran() {
        let mut engine = super::super::engine::Engine::default();
        engine
            .start(&super::super::engine::direct_envelope(), "direct", 0)
            .unwrap();
        assert!(engine.is_running());
        let error = engine
            .start_gated(r#"{"outbound":{"type":"mesh"}}"#, "node", 0, false)
            .unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
        assert!(!engine.is_running());
        assert_eq!(engine.node_id(), None);
    }

    #[test]
    fn a_via_chain_deeper_than_the_cap_counts_as_mesh() {
        fn chain(depth: usize, last: Value) -> Value {
            let mut entry = last;
            for _ in 0..depth {
                entry = json!({ "type": "ss", "via": entry });
            }
            json!({ "outbound": entry })
        }
        // Within the cap the answer follows the chain's end.
        assert!(!has_mesh_outbound(&chain(10, json!({ "type": "ss" }))));
        assert!(has_mesh_outbound(&chain(10, json!({ "type": "mesh" }))));
        // Past it the chain is refused whatever it ends in.
        let deep = chain(MAX_VIA_DEPTH + 2, json!({ "type": "ss" }));
        assert!(has_mesh_outbound(&deep));
        assert!(is_gated_refusal(
            &refuse_outbounds(false, &deep).unwrap_err()
        ));
        // The deep value is dropped with the stack as it is; nothing else walks it.
        assert_eq!(refuse_outbounds(true, &deep), Ok(()));
    }

    /// The final envelope carries the release gate in `allow_mesh`, and never more than the gate.
    #[test]
    fn the_final_envelope_carries_the_gate_in_allow_mesh() {
        let envelope = r#"{"schema_version":1,"profile_id":"p","outbound":{"type":"direct"}}"#;
        let closed: Value =
            serde_json::from_str(&allow_mesh_text(envelope, false).unwrap()).unwrap();
        assert_eq!(closed["allow_mesh"], json!(false));
        let open: Value = serde_json::from_str(&allow_mesh_text(envelope, true).unwrap()).unwrap();
        assert_eq!(open["allow_mesh"], json!(true));
        // A profile that opens the engine's gate itself is overwritten by a closed one.
        let forced = r#"{"allow_mesh":true,"outbound":{"type":"direct"}}"#;
        let closed: Value = serde_json::from_str(&allow_mesh_text(forced, false).unwrap()).unwrap();
        assert_eq!(closed["allow_mesh"], json!(false));
        let mut value = json!({ "allow_mesh": true });
        set_allow_mesh(&mut value, false);
        assert_eq!(value, json!({ "allow_mesh": false }));
        // The build's own gate.
        let mut value = json!({ "allow_mesh": !ENABLED });
        with_allow_mesh(&mut value);
        assert_eq!(value["allow_mesh"], json!(ENABLED));
        let text: Value = serde_json::from_str(&with_allow_mesh_text(envelope).unwrap()).unwrap();
        assert_eq!(text["allow_mesh"], json!(ENABLED));
        // Text that cannot be read is refused while the gate is closed if it names mesh, else left to the engine.
        let error = allow_mesh_text(r#"{"outbound":{"type":"mesh""#, false).unwrap_err();
        assert!(!is_gated_refusal(&error), "{error}");
        assert_eq!(error, UNREADABLE_PROFILE);
        assert_eq!(
            allow_mesh_text("not json", false),
            Ok("not json".to_string())
        );
        assert_eq!(
            allow_mesh_text(r#"{"outbound":{"type":"mesh""#, true),
            Ok(r#"{"outbound":{"type":"mesh""#.to_string())
        );
    }

    /// The kernel's own refusal is the client's gated one, in one wording.
    #[test]
    fn the_kernels_refusal_reads_as_the_gated_one() {
        let kernel = format!(
            "config_rejected: {}",
            engine_embedded::config::MESH_NOT_ALLOWED
        );
        assert!(is_gated_refusal(&map_kernel_refusal(kernel)));
        assert_eq!(map_kernel_refusal("bad port".to_string()), "bad port");
    }

    /// With the gate closed the engine itself refuses a mesh outbound, so a client that forgot its own check still
    /// starts nothing: the envelope the client sends parses with the kernel's `MESH_NOT_ALLOWED` refusal.
    #[test]
    fn a_closed_gate_leaves_the_engine_to_refuse_mesh_too() {
        let envelope = r#"{"schema_version":1,"profile_id":"p","outbound":{"type":"mesh"}}"#;
        let sent = allow_mesh_text(envelope, false).unwrap();
        let Err(error) = engine_embedded::config::RuntimeConfig::from_json(sent.as_bytes()) else {
            panic!("the engine accepted a mesh outbound with allow_mesh false");
        };
        assert_eq!(error.message, engine_embedded::config::MESH_NOT_ALLOWED);
    }

    /// The probe the 组网 entry depends on: the engine builds a mesh-only profile with its gate open, and not with it
    /// closed. Deleting the write in `runs_mesh` fails here.
    #[test]
    fn the_capability_probe_needs_the_engine_gate_open() {
        assert!(runs_mesh(true));
        assert!(!runs_mesh(false));
        assert_eq!(supported(), ENABLED);
    }

    /// With the gate open the joined networks reach the engine with `allow_mesh` true and the engine accepts the
    /// result; closed, the envelope stays as it is.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn joined_networks_reach_the_engine_with_the_gate_open() {
        let dir = test_dir("joined-gate");
        store(&dir, &saved_one()).unwrap();
        let envelope = super::super::engine::direct_envelope();
        let (kept, why) = joined_into(&dir, envelope.clone(), false);
        assert_eq!((kept.as_str(), why), (envelope.as_str(), None));
        let (meshed, why) = joined_into(&dir, envelope.clone(), true);
        assert_eq!(why, None, "{meshed}");
        let sent: Value = serde_json::from_str(&meshed).unwrap();
        assert_eq!(sent["allow_mesh"], json!(true));
        assert!(has_mesh_outbound(&sent));
        assert!(engine_embedded::config::RuntimeConfig::from_json(meshed.as_bytes()).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    /// `Engine::start` and `MeshOnly::start` take their envelope from [`prepared_start`]: with the gate open a mesh
    /// profile gets `allow_mesh` true and the engine builds it; closed, it is refused as gated.
    #[test]
    fn the_start_envelope_carries_true_with_the_gate_open() {
        let profile = only_profile(&outbounds(&saved_one())).expect("a mesh-only profile");
        let text = profile.to_string();
        let sent: Value = serde_json::from_str(&prepared_start(&text, true).unwrap()).unwrap();
        assert_eq!(sent["allow_mesh"], json!(true));
        assert!(
            engine_embedded::config::RuntimeConfig::from_json(sent.to_string().as_bytes()).is_ok()
        );
        let error = prepared_start(&text, false).unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
    }

    /// The same through `Engine::start`'s own seam (the local proxy): open, the kernel is never asked to refuse mesh;
    /// closed, it is refused before anything runs.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn engine_start_hands_the_open_gate_to_the_engine() {
        let text = only_profile(&outbounds(&saved_one()))
            .expect("a mesh-only profile")
            .to_string();
        let mut engine = super::super::engine::Engine::default();
        let error = engine.start_gated(&text, "mesh", 0, false).unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
        // Open, the kernel gets `allow_mesh: true`: whatever it then says about the test network (the local proxy
        // does not run one), it is never its mesh refusal.
        match engine.start_gated(&text, "mesh", 0, true) {
            Ok(_) => engine.stop(),
            Err(error) => assert!(
                !is_gated_refusal(&error)
                    && !error.contains(engine_embedded::config::MESH_NOT_ALLOWED),
                "{error}"
            ),
        }
    }

    /// The exit probe's own engine: the running envelope (mesh outbounds inside, no `allow_mesh`) is never refused as
    /// mesh with the gate open, and refused by the engine itself, as the gated refusal, with it closed.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn the_exit_probe_hands_the_open_gate_to_its_engine() {
        let text = only_profile(&outbounds(&saved_one()))
            .expect("a mesh-only profile")
            .to_string();
        if let Err(error) = super::super::engine::through_proxy_gated(&text, true, |port| port) {
            assert!(
                !is_gated_refusal(&error)
                    && !error.contains(engine_embedded::config::MESH_NOT_ALLOWED),
                "{error}"
            );
        }
        let error =
            super::super::engine::through_proxy_gated(&text, false, |port| port).unwrap_err();
        assert!(is_gated_refusal(&error), "{error}");
    }
}
