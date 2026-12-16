//! The per-network switch 「内网域名」 and its suffix: the saved choice, and the edit a window sends
//! (`mesh_set_dns` with a `network`).
//!
//! The kernel keeps a `mesh_set_dns` override only in the running engine (core `mesh-status.md`), so the choice is
//! also kept in the saved network's `dns` section, the one the kernel reads when the network starts, as relaying is
//! kept in `node.relay` ([`super::relay`]). A network the user adds starts with the switch on
//! ([`with_default_dns`]). A request without a `network` is the device-wide override and goes to the engine as it is.

use std::path::Path;

use serde_json::{json, Value};

use super::{gate_for, load, not_found, store, took_effect, SavedNetwork, ENABLED};

/// A window's `mesh_set_dns` for one network: the network, the value and the suffix, when it changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsEdit {
    pub network: String,
    pub enabled: bool,
    pub suffix: Option<String>,
}

/// The edit `request` asks for; `None` for any other request, one for every network (no `network`), or one with
/// a wrong type (the engine answers those itself).
pub fn dns_edit(request: &Value) -> Option<DnsEdit> {
    if request.get("cmd")?.as_str()? != "mesh_set_dns" {
        return None;
    }
    let suffix = match request.get("suffix") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_str()?.to_string()),
    };
    Some(DnsEdit {
        network: request.get("network")?.as_str()?.to_string(),
        enabled: request.get("enabled")?.as_bool()?,
        suffix,
    })
}

/// What a saved configuration says about internal domain names: the kernel's default is off, so a missing section
/// is off.
pub fn saved_dns(config: &Value) -> bool {
    config["dns"]["enabled"].as_bool().unwrap_or(false)
}

/// `config` of a network the user adds, with internal domain names on when it says nothing about them (1.4.0, user
/// decision of 2026-12-11). An explicit choice, off included, stays.
pub fn with_default_dns(mut config: Value) -> Value {
    if let Some(object) = config.as_object_mut() {
        if !object.contains_key("dns") {
            object.insert("dns".to_string(), json!({ "enabled": true }));
        }
    }
    config
}

fn with_dns(config: &Value, enabled: bool, suffix: Option<&str>) -> Value {
    let mut next = config.clone();
    if let Some(object) = next.as_object_mut() {
        let section = object.entry("dns").or_insert_with(|| json!({}));
        if !section.is_object() {
            *section = json!({});
        }
        section["enabled"] = json!(enabled);
        match suffix {
            Some(suffix) if !suffix.is_empty() => section["suffix"] = json!(suffix),
            _ => {}
        }
    }
    next
}

fn refusal(code: &str, detail: impl Into<String>) -> Value {
    json!({ "ok": false, "error": { "code": code, "detail": detail.into() } })
}

fn set(name: &str, enabled: bool, suffix: Option<&str>) -> Value {
    let mut request = json!({ "cmd": "mesh_set_dns", "network": name, "enabled": enabled });
    if let Some(suffix) = suffix.filter(|suffix| !suffix.is_empty()) {
        request["suffix"] = json!(suffix);
    }
    request
}

/// Sets whether a saved network resolves internal domain names, in a running engine and in the saved configuration,
/// so that the next join and start keep it. The engine goes first; its refusal (a bad suffix) is answered and nothing
/// is saved. A suffix the kernel would refuse is refused here too (`invalid_argument`), with no engine running as
/// well. When the saved copy cannot be written, the old value is sent back, and the answer is `dns_not_saved`; when
/// the engine does not take that either, `dns_not_restored`. The old value is sent as the network's own override, as
/// relaying does, so it also stands over a device-wide override sent later. With no engine answering only the file
/// changes. A network that is not saved here is sent to the engine as it is (its answer stands), and is
/// `mesh.not_found` when no engine answers.
pub fn save_dns(
    dir: &Path,
    edit: &DnsEdit,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    gate_for(ENABLED)?;
    let networks = load(dir)?;
    let Some(saved) = networks.iter().find(|network| network.name == edit.network) else {
        // A network that is not saved here (one a panel or a profile provides) is the engine's alone, as it was
        // before windows sent the network; with no engine there is nothing to change.
        return request(set(&edit.network, edit.enabled, edit.suffix.as_deref()))
            .ok_or_else(|| not_found(&edit.network));
    };
    // The kernel refuses a whole network configuration whose suffix is not a name under `internal` (at least two
    // labels): the rule is its own, so a saved suffix that breaks it never gets to the next start.
    if let Some(suffix) = edit.suffix.as_deref().filter(|suffix| !suffix.is_empty()) {
        if outbound_mesh::dns::normalize_suffix(suffix).is_none() {
            return Ok(refusal("invalid_argument", "suffix"));
        }
    }
    let old_enabled = saved_dns(&saved.config);
    let old_suffix = saved.config["dns"]["suffix"].as_str().map(str::to_owned);
    let mut answer = json!({ "ok": true });
    let mut sent = false;
    if let Some(reply) = request(set(&edit.network, edit.enabled, edit.suffix.as_deref())) {
        if !took_effect(&reply) {
            return Ok(reply);
        }
        answer = reply;
        sent = true;
    }
    let next: Vec<SavedNetwork> = networks
        .iter()
        .map(|network| SavedNetwork {
            config: if network.name == edit.network {
                with_dns(&network.config, edit.enabled, edit.suffix.as_deref())
            } else {
                network.config.clone()
            },
            ..network.clone()
        })
        .collect();
    if let Err(error) = store(dir, &next) {
        let back = !sent
            || request(set(&edit.network, old_enabled, old_suffix.as_deref()))
                .is_none_or(|reply| took_effect(&reply));
        let code = if back {
            "dns_not_saved"
        } else {
            "dns_not_restored"
        };
        return Ok(refusal(code, error));
    }
    Ok(answer)
}
