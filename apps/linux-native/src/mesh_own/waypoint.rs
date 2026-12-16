//! The setting 「作为双向途经点」 on the page of this device (docs/mesh-ui.md, 本机, 双向途经点), without GTK.
//!
//! What it shows and what may be changed is the shared layer's (`client_view::mesh::bidirectional`, the `waypoint`
//! member of `view.mesh_bidirectional`, which the window keeps in the snapshot): this file puts words to it and makes the
//! whole setting `mesh_set_bidirectional_waypoint` replaces. A member can be granted only by the key its handshake
//! verified; a grant is kept by that key and shows the member's name while the member is there.

use serde_json::{json, Value};

use crate::mesh::{bidirectional, Words};

/// A grant: a verified member's key and the one address or subnet it may reach through this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantShown {
    /// The member's verified static key, as the kernel writes it.
    pub key: String,
    /// The member's name, or the sentence for a key whose member is not there.
    pub name: String,
    /// `peer` (one member address) or `subnet`.
    pub kind: String,
    pub target: String,
}

/// A member that can be granted: its verified key and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedMember {
    pub key: String,
    pub name: String,
}

/// The setting as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaypointShown {
    pub enabled: bool,
    /// The setting can be changed: the engine takes it, and the network is saved here and not device-managed.
    pub can_edit: bool,
    /// The switch can be pressed: it can be edited, and it is on or may be turned on.
    pub can_switch: bool,
    /// The sentence under the switch: why it is read-only, what it lacks, or what it does.
    pub note: String,
    pub grants: Vec<GrantShown>,
    /// The members a grant can name (the ones with a verified key).
    pub members: Vec<VerifiedMember>,
}

fn string(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The setting for the snapshot, or `None` where it is not offered: not a full node, the network does not run, or the
/// engine lacks the command and nothing makes it read-only.
pub fn waypoint_shown(words: &Words, raw: &Value) -> Option<WaypointShown> {
    let view = bidirectional::view(raw);
    let setting = view.get("waypoint").filter(|setting| setting.is_object())?;
    let note = setting.get("note").and_then(Value::as_str);
    let offered = setting.get("offered") == Some(&Value::Bool(true));
    if !offered || (view.get("canSetWaypoint") != Some(&Value::Bool(true)) && note.is_none()) {
        return None;
    }
    let enabled = setting.get("enabled") == Some(&Value::Bool(true));
    let can_edit = setting.get("canEdit") == Some(&Value::Bool(true));
    let blocker = setting.get("blocker").and_then(Value::as_str);
    let sentence = match (note, blocker) {
        (Some(note), _) => words.get(&format!("mesh.waypoint.{note}")),
        (None, Some(blocker)) if !enabled => words.get(&format!("mesh.waypoint.blocker_{blocker}")),
        _ => words.get("mesh.waypoint.note"),
    };
    let unknown = words.get("mesh.waypoint.key_unknown");
    let list = |name: &str| {
        setting
            .get(name)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    Some(WaypointShown {
        enabled,
        can_edit,
        can_switch: can_edit && (enabled || blocker.is_none()),
        note: sentence,
        grants: list("grants")
            .iter()
            .map(|grant| GrantShown {
                key: string(grant, "memberKey"),
                name: grant
                    .get("name")
                    .and_then(Value::as_str)
                    .map_or_else(|| unknown.clone(), str::to_owned),
                kind: string(grant, "kind"),
                target: string(grant, "target"),
            })
            .collect(),
        members: list("members")
            .iter()
            .map(|member| VerifiedMember {
                key: string(member, "key"),
                name: string(member, "name"),
            })
            .collect(),
    })
}

/// The whole setting `mesh_set_bidirectional_waypoint` replaces: `{ enabled, grants: [{ member_key, to_peer | to_subnet }] }`.
pub fn waypoint_setting(enabled: bool, grants: &[GrantShown]) -> Value {
    let grants: Vec<Value> = grants
        .iter()
        .map(|grant| {
            let target = if grant.kind == "peer" {
                "to_peer"
            } else {
                "to_subnet"
            };
            json!({ "member_key": grant.key, target: grant.target })
        })
        .collect();
    json!({ "enabled": enabled, "grants": grants })
}

/// A grant of the dialog: the chosen member and the typed target, which is a subnet when it has a prefix length and one
/// member address otherwise. `None` for no member or an empty target; the core checks the rest and says why not.
pub fn new_grant(member: Option<&VerifiedMember>, target: &str) -> Option<GrantShown> {
    let member = member?;
    let target = target.trim();
    (!target.is_empty()).then(|| GrantShown {
        key: member.key.clone(),
        name: member.name.clone(),
        kind: if target.contains('/') {
            "subnet"
        } else {
            "peer"
        }
        .to_owned(),
        target: target.to_owned(),
    })
}

/// The grants show five rows until the person asks for all of them (N26), as the custom paths do.
pub const GRANTS_FOLDED: usize = 5;

/// How many grant rows are drawn: all of them, or the first five.
pub fn grants_visible(count: usize, all: bool) -> usize {
    if all {
        count
    } else {
        count.min(GRANTS_FOLDED)
    }
}

/// The grants with one put back at its place (undoing a removal). The list stays as it is when the same member and range
/// are already in it, so that undoing twice, or after the grant was added anew, does not duplicate it.
pub fn grants_with(grants: &[GrantShown], grant: &GrantShown, place: usize) -> Vec<GrantShown> {
    let mut list = grants.to_vec();
    if !list
        .iter()
        .any(|item| item.key == grant.key && item.target == grant.target)
    {
        list.insert(place.min(list.len()), grant.clone());
    }
    list
}
