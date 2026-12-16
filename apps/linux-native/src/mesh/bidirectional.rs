//! Bidirectional custom paths on the paths page (docs/mesh-ui.md, 路径, 「双向」): the state words, the reasons and the
//! per-gateway results of the paths that are configured bidirectional.
//!
//! The decisions are the shared layer's (`client_view::mesh::bidirectional`, the command `view.mesh_bidirectional`): this
//! window asks that function itself, with the snapshot and the capability reply of the round, and keeps the answer in the
//! snapshot under [`VIEW`], so that the page, the path editor and the waypoint setting read the same thing. What this
//! file does is put the catalogue's sentences to the keys it gives.

use client_view::mesh::bidirectional as shared;

use super::*;

/// The snapshot member that holds the shared layer's answer.
pub const VIEW: &str = "bidirectionalView";

/// Puts the shared layer's answer into `snapshot`: the paths that are bidirectional, what the engine can do, and the
/// waypoint setting. `capabilities` is the reply of the engine that gave the snapshot; `None` grants nothing.
pub fn attach(snapshot: &mut Value, capabilities: Option<&Value>) {
    let view = shared::view(snapshot, capabilities, None);
    if let Some(object) = snapshot.as_object_mut() {
        object.insert(VIEW.to_owned(), view);
    }
}

/// The shared layer's answer in a snapshot: `null` when [`attach`] was not called.
pub fn view(raw: &Value) -> &Value {
    raw.get(VIEW).unwrap_or(&Value::Null)
}

/// Whether the add and edit dialogs offer 「双向」: the engine takes it.
pub fn can_edit(raw: &Value) -> bool {
    view(raw).get("canEdit") == Some(&Value::Bool(true))
}

/// Whether `target` (a subnet) holds an external network behind a bridge, so that the external host sees the bridge's
/// address.
pub fn behind_bridge(raw: &Value, target: &str) -> bool {
    shared::view(raw, None, Some(target)).get("bridge") == Some(&Value::Bool(true))
}

/// The explanations of the 「双向」 option for a target: where the peer sees the traffic come from, the bridge's address
/// for an external host, how the replies return, and the MTU. One line each.
pub fn explanation(words: &Words, bridge: bool) -> String {
    let mut lines = vec![words.get("mesh.path.bidirectional_source")];
    if bridge {
        lines.push(words.get("mesh.path.bidirectional_bridge"));
    }
    lines.push(words.get("mesh.path.bidirectional_reply"));
    lines.push(words.get("mesh.path.bidirectional_mtu"));
    lines.join("\n")
}

fn key<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// A sentence of the shared layer: `{ key, member }`, with the member's name filled in when there is one.
fn sentence(words: &Words, line: &Value) -> Option<String> {
    let id = line.get("key")?.as_str()?;
    Some(match line.get("member").and_then(Value::as_str) {
        Some(member) => words.fmt(id, &[member]),
        None => words.get(id),
    })
}

/// Draws the bidirectional paths of the snapshot over the rows `paths` made: the state word and its dot, the mark 「双向」
/// after the target's detail, and the reason, what happens to new connections, the results by gateway and the note that
/// the engine cannot change the path, in the row's second line (its tooltip has all of it).
pub(super) fn apply(words: &Words, shown: &mut PathsShown, raw: &Value) {
    let Some(rows) = view(raw).get("rows").and_then(Value::as_array) else {
        return;
    };
    let separator = if words.0 == Language::English {
        "; "
    } else {
        "；"
    };
    for row in rows {
        let Some(path) = shown
            .custom
            .iter_mut()
            .find(|path| path.id == key(row, "id"))
        else {
            continue;
        };
        path.state = words.get(key(row, "stateKey"));
        path.state_tone = match key(row, "tone") {
            "good" => Tone::Good,
            "warning" => Tone::Warning,
            _ => Tone::Neutral,
        };
        let mark = words.get("mesh.path.bidirectional");
        path.detail = Some(match path.detail.take() {
            Some(detail) => format!("{detail} · {mark}"),
            None => mark,
        });
        let mut parts: Vec<String> = Vec::new();
        parts.extend(row.get("problem").and_then(|line| sentence(words, line)));
        parts.extend(
            row.get("consequence")
                .and_then(Value::as_str)
                .map(|id| words.get(id)),
        );
        for gateway in row
            .get("destinations")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
        {
            let name = gateway
                .get("gateway")
                .and_then(Value::as_str)
                .map_or_else(|| words.get("mesh.path.gateway_unknown"), str::to_owned);
            let count = |field: &str| {
                gateway
                    .get(field)
                    .and_then(Value::as_u64)
                    .unwrap_or_default()
                    .to_string()
            };
            parts.push(words.fmt(
                "mesh.path.destination_summary",
                &[&name, &count("active"), &count("fallback")],
            ));
            let problems = gateway
                .get("problems")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            // 「双向不可用」 once for the gateway, then each result's reason and what becomes of its new connections.
            parts.extend(
                problems
                    .first()
                    .and_then(|problem| problem.get("state"))
                    .and_then(Value::as_str)
                    .map(|id| words.get(id)),
            );
            for problem in problems {
                if let Some(reason) = sentence(words, problem) {
                    let number = problem
                        .get("count")
                        .and_then(Value::as_u64)
                        .unwrap_or_default()
                        .to_string();
                    parts.push(words.fmt("mesh.path.destination_problem", &[&reason, &number]));
                }
                parts.extend(
                    problem
                        .get("consequence")
                        .and_then(Value::as_str)
                        .map(|id| words.get(id)),
                );
            }
        }
        for field in ["untracked", "locked"] {
            parts.extend(
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|id| words.get(id)),
            );
        }
        path.problem = (!parts.is_empty()).then(|| parts.join(separator));
        // The explanations are the path's detail (its tooltip), one line each, from the keys the shared layer gives.
        let notes: Vec<String> = row
            .get("notes")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(Value::as_str)
            .map(|id| words.get(id))
            .collect();
        path.note = (!notes.is_empty()).then(|| notes.join("\n"));
    }
}
