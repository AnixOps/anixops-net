//! What the backend tells the command-line tool (`anixops`, docs/macos-cli.md): the nodes by subscription, with
//! names, protocols and delays only. Like what an AI tool reads (`agent.rs`), never an address, a link or a
//! credential. The gate that decides what the tool may ask at all is `Client::cli`.

use std::collections::HashMap;

use client_cli::wire::{ControlGroup, ControlNode};

use super::Backend;

/// Why no node was found for a name.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    /// Nothing by that name; the sentence says what was looked for.
    NotFound(String),
    /// More than one, and the name alone does not decide.
    Ambiguous(String),
}

/// The handle the tool is given for a node. The core's own id is made of the protocol, the server and the port
/// (`ss-203-0-113-9-11111`), which the tool never learns; this one tells nothing and stays the same for the node
/// (FNV-1a of the id).
pub fn opaque_node_id(id: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("n{hash:016x}")
}

/// How a delay that did not come is told: from the test's own words when it ran just now.
pub fn latency_word(error: Option<&str>) -> &'static str {
    match error {
        Some(error) if !error.to_lowercase().contains("time") => "failed",
        _ => "timeout",
    }
}

impl Backend {
    /// The nodes by subscription, the selected subscription first, with each one's last delay test (`delays`, by
    /// node id; `None` for a test that got no answer, `errors` the words of a test run just now).
    pub fn cli_groups(
        &self,
        delays: &HashMap<String, Option<u64>>,
        errors: &HashMap<String, String>,
    ) -> Vec<ControlGroup> {
        let own_source = self.state.selected_source().map(|source| source.id.clone());
        let mut groups: Vec<(Option<String>, ControlGroup)> = Vec::new();
        for node in self.nodes() {
            let entry = ControlNode {
                id: opaque_node_id(&node.id),
                name: node.label.clone(),
                protocol: node.protocol.clone(),
                selected: node.selected,
                latency_ms: delays.get(&node.id).copied().flatten(),
                latency: match delays.get(&node.id) {
                    Some(None) => {
                        Some(latency_word(errors.get(&node.id).map(String::as_str)).to_string())
                    }
                    _ => None,
                },
            };
            match groups.iter_mut().find(|(source, _)| *source == node.source) {
                Some((_, group)) => group.nodes.push(entry),
                None => groups.push((
                    node.source.clone(),
                    ControlGroup {
                        id: node.source.clone().unwrap_or_default(),
                        name: node.group.clone().unwrap_or_default(),
                        active: own_source.is_some() && node.source == own_source,
                        nodes: vec![entry],
                    },
                )),
            }
        }
        groups.into_iter().map(|(_, group)| group).collect()
    }

    /// The ids of the nodes of the subscription `group` names (its id or its name), or every node's without
    /// one.
    pub fn cli_node_ids(&self, group: Option<&str>) -> Result<Vec<String>, Lookup> {
        let ids: Vec<String> = self
            .nodes()
            .into_iter()
            .filter(|node| {
                group.is_none_or(|group| {
                    node.source.as_deref() == Some(group) || node.group.as_deref() == Some(group)
                })
            })
            .map(|node| node.id)
            .collect();
        match group {
            Some(group) if ids.is_empty() => Err(Lookup::NotFound(format!(
                "No subscription named \"{group}\" has nodes."
            ))),
            _ => Ok(ids),
        }
    }

    /// The id of the node `name` names, by its id or its name, in the subscription `group` names when given. Of
    /// several with that name, the one in the subscription in use; more than one left is an error.
    pub fn cli_find_node(&self, name: &str, group: Option<&str>) -> Result<String, Lookup> {
        let own_source = self.state.selected_source().map(|source| source.id.clone());
        let nodes = self.nodes();
        let in_group = |node: &super::NodeSummary| {
            group.is_none_or(|group| {
                node.source.as_deref() == Some(group) || node.group.as_deref() == Some(group)
            })
        };
        if let Some(node) = nodes
            .iter()
            .find(|node| opaque_node_id(&node.id) == name && in_group(node))
        {
            return Ok(node.id.clone());
        }
        let mut found: Vec<_> = nodes
            .iter()
            .filter(|node| node.label == name && in_group(node))
            .collect();
        if found.len() > 1 && own_source.is_some() {
            let own: Vec<_> = found
                .iter()
                .copied()
                .filter(|node| node.source == own_source)
                .collect();
            if own.len() == 1 {
                found = own;
            }
        }
        match found.as_slice() {
            [node] => Ok(node.id.clone()),
            [] => Err(Lookup::NotFound(match group {
                Some(group) => format!("No node named \"{name}\" is in the subscription \"{group}\"."),
                None => format!("No node is named \"{name}\"."),
            })),
            _ => Err(Lookup::Ambiguous(format!(
                "Several subscriptions have a node named \"{name}\". Name the subscription with --group."
            ))),
        }
    }
}
