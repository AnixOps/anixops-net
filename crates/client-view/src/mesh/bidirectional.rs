//! Bidirectional custom paths and the waypoint owner's setting, as the windows show them
//! (`docs/architecture/mesh-status.md`, 双向路径快照与客户端显示).
//!
//! `view.mesh_bidirectional` is separate from `view.mesh_paths` and `view.mesh_region`: a window asks it with the
//! snapshot and the capability reply of the same engine and joins its rows to the path rows by `id`. Wording is given
//! as catalogue keys (`crates/client-strings`) with the member name to fill in, so that every window words a state
//! and a reason alike.

use serde_json::{json, Value};

use super::{all_members, list, member_name, opt_text, subnet_kind, text, Cidr};

/// The `mesh_features` entry of an engine that takes `routing.paths[].bidirectional` and
/// `node.bidirectional_waypoint`.
pub const FEATURE: &str = "mesh_path_bidirectional";

/// What the engine behind a capability reply lets a window do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    /// A path list with the bidirectional option can be saved (`mesh_set_paths` and the feature).
    pub paths: bool,
    /// The waypoint setting can be saved (`mesh_set_bidirectional_waypoint` and the feature).
    pub waypoint: bool,
}

/// The capabilities of `reply`: the feature in `mesh_features` and the command in `mesh_commands`, both required, from a
/// reply that is not a refusal and says `mesh`. No reply (no engine, an old one, a failed query) grants nothing.
pub fn capability(reply: Option<&Value>) -> Capability {
    let caps = reply
        .filter(|reply| {
            matches!(
                reply.get("ok"),
                None | Some(Value::Null | Value::Bool(true))
            )
        })
        .and_then(|reply| reply.get("capabilities"))
        .filter(|caps| caps.get("mesh").and_then(Value::as_bool) == Some(true));
    let names = |field: &str| {
        caps.and_then(|caps| caps.get(field))
            .and_then(Value::as_array)
            .filter(|items| items.iter().all(Value::is_string))
    };
    let has = |field: &str, name: &str| {
        names(field).is_some_and(|items| items.iter().any(|item| item.as_str() == Some(name)))
    };
    let feature = has("mesh_features", FEATURE);
    Capability {
        paths: feature && has("mesh_commands", "mesh_set_paths"),
        waypoint: feature && has("mesh_commands", "mesh_set_bidirectional_waypoint"),
    }
}

/// The state word's catalogue key and tone for a path state. A state this client does not know is 「状态未知」 and
/// raises no fallback notice.
fn state_words(state: &str) -> (&'static str, &'static str) {
    match state {
        "active" => ("mesh.path.bidirectional_active", "good"),
        "pending" => ("mesh.path.pending", "neutral"),
        "first_hop_only" => ("mesh.mark.first_hop_only", "warning"),
        "fallback" => (FALLBACK, "warning"),
        "scoped" => ("mesh.path.scoped", "neutral"),
        "mixed" => ("mesh.path.mixed", "neutral"),
        _ => ("mesh.path.state_unknown", "neutral"),
    }
}

/// The sentence for a reason: its catalogue key, filled with the member's name. `None` where the sentence needs a
/// member and there is none (the reason is then not shown).
fn reason_key(
    reason: Option<&str>,
    member: Option<&str>,
) -> Option<(&'static str, Option<String>)> {
    let key = match reason {
        Some("hop_limit") => return Some(("mesh.path.hop_limit", None)),
        Some("no_echo") => "mesh.path.no_echo",
        Some("pending_timeout") => "mesh.path.pending_timeout",
        Some("unsupported" | "not_relay") => "mesh.path.no_forward",
        Some("bidirectional_unsupported") => "mesh.path.bidirectional_unsupported",
        Some("bidirectional_denied") => "mesh.path.bidirectional_denied",
        Some("bidirectional_unavailable") => "mesh.path.bidirectional_unavailable",
        Some("bidirectional_capacity") => "mesh.path.bidirectional_capacity",
        _ => "mesh.path.unreachable",
    };
    member.map(|member| (key, Some(member.to_owned())))
}

fn problem(reason: Option<&str>, member: Option<&str>) -> Value {
    reason_key(reason, member).map_or(
        Value::Null,
        |(key, member)| json!({ "key": key, "member": member }),
    )
}

/// The word for a destination (or path) whose bidirectional conditions are not met: 「双向不可用」.
const FALLBACK: &str = "mesh.path.bidirectional_fallback";

/// What happens to new connections of a fallen-back path: refused for `bidirectional_capacity` (mappings already made
/// keep working), else sent on the default path.
fn consequence(reason: Option<&str>) -> &'static str {
    if reason == Some("bidirectional_capacity") {
        "mesh.path.bidirectional_rejected"
    } else {
        "mesh.path.bidirectional_default"
    }
}

/// One gateway group: gateway name, active count, fallback count, problem lines with counts.
type Group = (Option<String>, u64, u64, Vec<(Value, u64)>);

/// The tracked destinations grouped by gateway: `{ gateway, active, fallback, problems: [{ key, member, state,
/// consequence, count }] }` in the order the kernel lists them. Each problem line is the result of one destination
/// group: `state` is 「双向不可用」, `key` and `member` its reason (`key` is `null` where the reason has no sentence),
/// `consequence` what becomes of new connections. An entry whose state is neither `active` nor `fallback` is not
/// counted.
fn destinations(members: &[Value], path: &Value) -> Vec<Value> {
    let mut groups: Vec<Group> = Vec::new();
    for item in list(path, "destinationStates") {
        let gateway = opt_text(item, "gateway").map(|id| member_name(members, id).to_owned());
        let count = item.get("count").and_then(Value::as_u64).unwrap_or(1);
        let slot = match groups.iter().position(|group| group.0 == gateway) {
            Some(slot) => slot,
            None => {
                groups.push((gateway, 0, 0, Vec::new()));
                groups.len() - 1
            }
        };
        match text(item, "state") {
            "active" => groups[slot].1 += count,
            "fallback" => {
                groups[slot].2 += count;
                let member = opt_text(item, "unreachable").map(|id| member_name(members, id));
                let reason = opt_text(item, "reason");
                let mut line = problem(reason, member);
                if line.is_null() {
                    // No sentence for the reason (it needs a member and there is none), but the destination is still
                    // unavailable and its new connections still have a consequence.
                    line = json!({ "key": null, "member": null });
                }
                line["state"] = json!(FALLBACK);
                line["consequence"] = json!(consequence(reason));
                match groups[slot].3.iter_mut().find(|known| known.0 == line) {
                    Some(known) => known.1 += count,
                    None => groups[slot].3.push((line, count)),
                }
            }
            _ => {}
        }
    }
    groups
        .into_iter()
        .map(|(gateway, active, fallback, problems)| {
            let problems: Vec<Value> = problems
                .into_iter()
                .map(|(mut line, count)| {
                    line["count"] = json!(count);
                    line
                })
                .collect();
            json!({ "gateway": gateway, "active": active, "fallback": fallback, "problems": problems })
        })
        .collect()
}

/// One bidirectional path: `{ id, state, stateKey, tone, problem, consequence, destinations, untracked, locked, notes }`.
/// `notes` are the catalogue keys of the explanations the path's detail shows: the source, the bridge (when the path's
/// target is behind one), the reply and the MTU, in that order.
/// `problem` is `{ key, member }` for a fallen-back or first-hop-only path with a reason, `consequence` the key of what
/// becomes of new connections (fallback only). `scoped` and `mixed` show no reason of their own: `destinations` carries
/// the results, and `untracked` is the key of 「尚未确认目的」 when there are none. `locked` is the key of
/// 「当前内核不支持双向路径」 when the engine cannot edit the path: it is kept and shown, never rewritten.
fn row(status: &Value, members: &[Value], path: &Value, can_edit: bool) -> Value {
    // A path without a state is not known to be in effect: 「状态未知」, never 「双向已生效」.
    let state = opt_text(path, "state").unwrap_or("unknown");
    let (state_key, tone) = state_words(state);
    let reason = opt_text(path, "reason");
    let member = opt_text(path, "unreachable").map(|id| member_name(members, id));
    let top = matches!(state, "fallback" | "first_hop_only");
    let tracked = destinations(members, path);
    let untracked = matches!(state, "scoped" | "mixed") && tracked.is_empty();
    json!({
        "id": text(path, "id"),
        "state": state,
        "stateKey": state_key,
        "tone": tone,
        "problem": if top { problem(reason, member) } else { Value::Null },
        "consequence": (state == "fallback").then(|| consequence(reason)),
        "destinations": tracked,
        "untracked": untracked.then_some("mesh.path.untracked"),
        "locked": (!can_edit).then_some("mesh.path.bidirectional_locked"),
        "notes": notes(behind_bridge_of(status, path)),
    })
}

/// The keys of the explanations of a bidirectional path, in the order they are shown.
fn notes(bridge: bool) -> Vec<&'static str> {
    let mut keys = vec!["mesh.path.bidirectional_source"];
    if bridge {
        keys.push("mesh.path.bidirectional_bridge");
    }
    keys.extend([
        "mesh.path.bidirectional_reply",
        "mesh.path.bidirectional_mtu",
    ]);
    keys
}

/// Whether the subnet a path targets is behind a bridge; a path to a member has none.
fn behind_bridge_of(status: &Value, path: &Value) -> bool {
    path.get("target")
        .and_then(|target| opt_text(target, "subnet"))
        .is_some_and(|subnet| behind_bridge(status, subnet))
}

/// Whether the target (a subnet in CIDR form) holds or lies inside a network reached through an external bridge, so
/// that the external host sees the bridge's address (`kind: external` in the snapshot's subnets).
fn behind_bridge(status: &Value, target: &str) -> bool {
    let Some(target) = Cidr::parse(target) else {
        return false;
    };
    list(status, "subnets")
        .iter()
        .filter(|subnet| subnet_kind(subnet) == "external")
        .filter_map(|subnet| Cidr::parse(text(subnet, "cidr")))
        .any(|external| target.contains(external.address) || external.contains(target.address))
}

/// The member a verified key belongs to: the snapshot's `members[].authenticatedStaticKey`.
fn key_of(member: &Value) -> Option<&str> {
    opt_text(member, "authenticatedStaticKey")
}

/// The waypoint owner's setting (`network.waypoint`, which the client adds from the saved network):
/// `{ offered, canEdit, note, enabled, blocker, grants, members, unverified }`.
///
/// - `offered`: the network runs and this device is a full node; `canEdit` also needs the engine's capability, a network
///   saved here and not device-managed. `note` is `managed` or `not_saved` (`mesh.waypoint.<note>`) when the setting is
///   read-only for that reason.
/// - `blocker` is the first unmet prerequisite for turning it on (`not_full`, `not_secure`, `relay_off`, `forward_off`),
///   `null` when it may be turned on; an enabled setting is never blocked from being shown.
/// - `grants` are `{ memberKey, kind: peer | subnet, target, name }` with `name` the member whose verified key it is, or
///   `null`. `members` are the members with a verified key, `{ id, name, key, address }`: the only ones that can be
///   chosen. `unverified` counts the others (they are not offered, and nothing is granted by name or address).
fn waypoint(status: &Value, members: &[Value], capability: Capability) -> Value {
    let network = status.get("network").unwrap_or(&Value::Null);
    let own = status.get("self").unwrap_or(&Value::Null);
    let setting = network
        .get("waypoint")
        .filter(|setting| setting.is_object());
    let running = matches!(text(network, "state"), "joined" | "partial");
    let full = opt_text(own, "role").is_some_and(|role| role != "client");
    let managed = network.get("deviceManaged").and_then(Value::as_bool) == Some(true);
    let note = if managed {
        json!("managed")
    } else if setting.is_none() {
        json!("not_saved")
    } else {
        Value::Null
    };
    let flag = |name: &str| {
        setting
            .and_then(|setting| setting.get(name))
            .and_then(Value::as_bool)
            == Some(true)
    };
    let blocker = if !flag("fullNode") {
        Some("not_full")
    } else if !flag("secure") {
        Some("not_secure")
    } else if !flag("relay") {
        Some("relay_off")
    } else if !flag("waypointRelay") {
        Some("forward_off")
    } else {
        None
    };
    let verified: Vec<&Value> = members
        .iter()
        .filter(|member| member.get("self").is_none() && key_of(member).is_some())
        .collect();
    let grants: Vec<Value> = setting
        .map(|setting| list(setting, "grants"))
        .unwrap_or_default()
        .iter()
        .map(|grant| {
            let key = text(grant, "memberKey");
            json!({
                "memberKey": key,
                "kind": text(grant, "kind"),
                "target": text(grant, "target"),
                "name": verified.iter().find(|member| key_of(member) == Some(key)).map(|member| member_name(members, text(member, "id"))),
            })
        })
        .collect();
    let others = members
        .iter()
        .filter(|member| member.get("self").is_none() && key_of(member).is_none())
        .count();
    let offered = running && full;
    json!({
        "offered": offered,
        "canEdit": offered && capability.waypoint && note.is_null(),
        "note": note,
        "enabled": flag("enabled"),
        "blocker": blocker,
        "grants": grants,
        "members": verified.iter().map(|member| json!({
            "id": text(member, "id"),
            "name": member_name(members, text(member, "id")),
            "key": key_of(member),
            "address": opt_text(member, "address").map(|address| address.split('/').next().unwrap_or_default()),
        })).collect::<Vec<_>>(),
        "unverified": others,
    })
}

/// The bidirectional part of the path page and the waypoint setting:
/// `{ canEdit, canSetWaypoint, rows, bridge, notes, waypoint }`.
///
/// `rows` has one entry per path that is configured bidirectional (`paths[].bidirectional`; a snapshot without the field
/// reads as one-way), see [`row`]. `canEdit` is whether the add and edit dialogs offer the 「双向」 option (the engine's
/// `mesh_path_bidirectional` and `mesh_set_paths`). `bridge` is `true` when `target` (the subnet being edited) holds an
/// external network behind a bridge. `notes` are the catalogue keys of the explanations: `source` (the peer sees the last
/// waypoint's address), `bridge` (an external host sees the bridge's address), `reply` (replies come back from that
/// waypoint by default routing) and `mtu`.
pub fn view(status: &Value, capability_reply: Option<&Value>, target: Option<&str>) -> Value {
    let capability = capability(capability_reply);
    let members = all_members(status);
    let rows: Vec<Value> = list(status, "paths")
        .iter()
        .filter(|path| path.get("bidirectional").and_then(Value::as_bool) == Some(true))
        .map(|path| row(status, &members, path, capability.paths))
        .collect();
    json!({
        "canEdit": capability.paths,
        "canSetWaypoint": capability.waypoint,
        "rows": rows,
        "bridge": target.is_some_and(|target| behind_bridge(status, target)),
        "notes": {
            "source": "mesh.path.bidirectional_source",
            "bridge": "mesh.path.bidirectional_bridge",
            "reply": "mesh.path.bidirectional_reply",
            "mtu": "mesh.path.bidirectional_mtu",
        },
        "waypoint": waypoint(status, &members, capability),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLES: &str = include_str!("../../fixtures/mesh_bidirectional.json");

    /// Whether `actual` has everything `expected` lists: an object may have more fields, a list has as many entries.
    fn contains(actual: &Value, expected: &Value) -> bool {
        match (actual, expected) {
            (Value::Object(actual), Value::Object(expected)) => expected
                .iter()
                .all(|(name, want)| actual.get(name).is_some_and(|got| contains(got, want))),
            (Value::Array(actual), Value::Array(expected)) => {
                actual.len() == expected.len()
                    && actual
                        .iter()
                        .zip(expected)
                        .all(|(got, want)| contains(got, want))
            }
            _ => actual == expected,
        }
    }

    #[test]
    fn every_sample_gets_the_answer_it_lists() {
        let cases: Vec<Value> = serde_json::from_str(SAMPLES).unwrap();
        assert!(cases.len() >= 12, "the samples are missing");
        for case in &cases {
            let answer = view(
                &case["status"],
                case.get("capabilities"),
                case.get("target").and_then(Value::as_str),
            );
            assert!(
                contains(&answer, &case["answer"]),
                "{}: got {answer}",
                case["name"]
            );
        }
    }

    #[test]
    fn capability_needs_the_feature_and_the_command() {
        let reply = |features: Value, commands: Value| json!({ "capabilities": { "mesh": true, "mesh_features": features, "mesh_commands": commands } });
        let both = ["mesh_set_paths", "mesh_set_bidirectional_waypoint"];
        let full = capability(Some(&reply(json!([FEATURE]), json!(both))));
        assert!(full.paths && full.waypoint);
        let no_feature = capability(Some(&reply(json!([]), json!(both))));
        assert!(!no_feature.paths && !no_feature.waypoint);
        let no_command = capability(Some(&reply(json!([FEATURE]), json!(["mesh_set_paths"]))));
        assert!(no_command.paths && !no_command.waypoint);
        for bad in [
            None,
            Some(json!({ "ok": false, "capabilities": { "mesh": true } })),
            Some(
                json!({ "capabilities": { "mesh": false, "mesh_features": [FEATURE], "mesh_commands": both } }),
            ),
            Some(
                json!({ "capabilities": { "mesh": true, "mesh_features": [FEATURE, 1], "mesh_commands": both } }),
            ),
        ] {
            let got = capability(bad.as_ref());
            assert!(!got.paths && !got.waypoint, "{bad:?}");
        }
    }
}
