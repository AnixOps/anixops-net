//! 受管接入 (docs/mesh-ui.md): what the dialog says, read from `view.mesh_managed`. The shared layer decides; this
//! only finds the sentences of its keys.

use serde_json::Value;

use super::Words;

/// One managed network with its native protocol switch.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkShown {
    pub id: String,
    pub checked: bool,
    pub available: bool,
    /// The question asked before turning it off: title, message and the word of the button.
    pub confirm: Option<[String; 3]>,
    pub lines: Vec<String>,
    /// An address and the path to it.
    pub peers: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ManagedShown {
    pub status: String,
    /// Why joining failed, and what is wrong with the link to the panel.
    pub notes: Vec<String>,
    pub control: Option<String>,
    pub can_join: bool,
    pub can_leave: bool,
    pub can_reset: bool,
    pub networks: Vec<NetworkShown>,
}

/// `None` where the entry is not shown.
pub fn managed(words: &Words, view: &Value) -> Option<ManagedShown> {
    if view["visible"] != true {
        return None;
    }
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let sentence = |value: &Value| value.as_str().map(|id| words.get(id));
    let mut notes: Vec<String> = sentence(&view["failure"]).into_iter().collect();
    notes.extend(list(&view["notices"]).iter().filter_map(sentence));
    let networks = list(&view["networks"])
        .iter()
        .filter_map(|network| {
            let id = network["id"].as_str()?;
            Some(NetworkShown {
                id: id.to_owned(),
                checked: network["checked"] == true,
                available: network["available"] == true,
                confirm: network["confirm"].as_str().map(|confirm| {
                    // The question names the network.
                    ["title", "message", "accept"].map(|part| {
                        words.fmt(&format!("mesh.native.confirm.{confirm}.{part}"), &[id])
                    })
                }),
                lines: list(&network["lines"])
                    .iter()
                    .filter_map(sentence)
                    .collect(),
                peers: list(&network["peers"])
                    .iter()
                    .filter_map(|peer| {
                        Some((
                            peer["address"].as_str()?.to_owned(),
                            sentence(&peer["path"])?,
                        ))
                    })
                    .collect(),
            })
        })
        .collect();
    Some(ManagedShown {
        status: sentence(&view["status"])?,
        notes,
        control: view["control"].as_str().map(str::to_owned),
        can_join: view["canJoin"] == true,
        can_leave: view["canLeave"] == true,
        can_reset: view["canReset"] == true,
        networks,
    })
}

/// The sentence for a refused `mesh_device_*` or `set_mesh_native` command.
pub fn refusal(words: &Words, code: &str) -> String {
    let id = format!("mesh.managed.error.{code}");
    if words.has(&id) {
        words.get(&id)
    } else {
        words.get("mesh.managed.error.other")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::Language;

    /// Every state of the shared samples can be shown.
    #[test]
    fn every_state_is_shown() {
        let words = Words(Language::English);
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../../../crates/client-view/fixtures/mesh_managed.json"
        ))
        .unwrap();
        for case in &cases {
            let view = &case["answer"];
            let shown = managed(&words, view);
            assert_eq!(shown.is_some(), view["visible"] == true, "{case}");
            let Some(shown) = shown else { continue };
            assert!(!shown.status.is_empty(), "{case}");
            assert_eq!(shown.can_join, view["canJoin"] == true);
            let count = view["networks"].as_array().map_or(0, Vec::len);
            assert_eq!(shown.networks.len(), count, "{case}");
            for network in &shown.networks {
                let named = network
                    .confirm
                    .as_ref()
                    .is_none_or(|[title, ..]| title.contains(&network.id));
                assert!(named, "{case}");
            }
        }
    }

    /// Every `managed-*` variant of the screenshots finds its sample.
    #[test]
    fn every_demo_variant_is_shown() {
        let words = Words(Language::English);
        let demo = crate::mesh::demo::VARIANTS
            .iter()
            .filter(|variant| variant.starts_with("managed-"));
        for variant in demo {
            let view = crate::mesh::demo::form_answer("view.mesh_managed", Some(variant));
            assert!(managed(&words, &view).is_some(), "{variant}");
        }
    }

    #[test]
    fn an_unknown_refusal_is_the_plain_sentence() {
        let words = Words(Language::English);
        assert_eq!(
            refusal(&words, "nope"),
            words.get("mesh.managed.error.other")
        );
    }
}
