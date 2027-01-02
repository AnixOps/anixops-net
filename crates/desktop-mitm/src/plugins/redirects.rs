//! A plugin's `[Redirect]` lines. The engine never takes them from the plugin text: only the lines the user
//! approved go into the envelope's `plugin_redirects`, and only while the plugin still asks for exactly those
//! lines. A plugin whose list changed does nothing with them until the user approves again.

use std::path::Path;

use engine_embedded::mitm::inspect::inspect_plugin_json;
use serde::Serialize;
use serde_json::{json, Value};

use super::{read_library, write_library, StoredPlugin};

/// `plugin_redirects` needs the kernel's feature set 10; a kernel before it refuses the whole envelope.
const _: () = assert!(engine_embedded::ffi::NETWORKCORE_IOS_FEATURE_SET_VERSION >= 10);

/// Redirect lines the engine takes together: the user's own first, then the plugins'.
const MAX_LINES: usize = 256;

/// Longest plugin label the engine takes, in bytes.
const MAX_LABEL: usize = 128;

/// One line a plugin asks for, as shown before it is approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RedirectLine {
    /// The engine line, as given back to approve it.
    pub rule: String,
    #[serde(rename = "match")]
    pub matching: String,
    /// The new destination.
    pub to: String,
}

/// One approved line of an enabled plugin, as the redirects page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRedirect {
    pub plugin: String,
    #[serde(rename = "match")]
    pub matching: String,
    pub to: String,
    /// Left out: the user's redirects and the plugins before it already fill the engine's limit.
    pub over_limit: bool,
}

/// The lines `text` asks for. Only a text with a `[Redirect]` section is parsed: the list is read every few
/// seconds.
pub(super) fn lines_in(text: &str) -> Vec<RedirectLine> {
    if !text.to_ascii_lowercase().contains("redirect]") {
        return Vec::new();
    }
    let description: Value = inspect_plugin_json(text.as_bytes())
        .and_then(|json| serde_json::from_slice(&json).ok())
        .unwrap_or_default();
    let field = |item: &Value, name: &str| item[name].as_str().unwrap_or_default().to_string();
    description["redirects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| RedirectLine {
            rule: field(item, "rule"),
            matching: field(item, "match"),
            to: field(item, "to"),
        })
        .collect()
}

/// Whether `approved` is the approval of exactly `lines`.
pub(super) fn is_approved(approved: &[String], lines: &[RedirectLine]) -> bool {
    !approved.is_empty() && approved.iter().eq(lines.iter().map(|line| &line.rule))
}

/// Records that the user approved `rules` of plugin `id`; none takes the approval back. Refused when the plugin
/// no longer asks for exactly these lines.
pub fn approve(directory: &Path, id: &str, rules: &[String]) -> Result<(), String> {
    let _held = super::lock();
    let mut library = read_library(directory)?;
    let plugin = library
        .plugins
        .iter_mut()
        .find(|plugin| plugin.id == id)
        .ok_or("This plugin is no longer in the list.")?;
    if !rules.is_empty() && !is_approved(rules, &lines_in(&plugin.text)) {
        return Err("The plugin's redirects changed. Review them again.".to_string());
    }
    plugin.approved_redirects = rules.to_vec();
    write_library(directory, &library)
}

/// The approved lines of the enabled plugins, in plugin order, each with its label.
fn approved_lines(
    plugins: &[StoredPlugin],
) -> impl Iterator<Item = (String, Vec<RedirectLine>)> + '_ {
    plugins
        .iter()
        .filter(|plugin| plugin.enabled && !plugin.approved_redirects.is_empty())
        .filter_map(|plugin| {
            let lines = lines_in(&plugin.text);
            is_approved(&plugin.approved_redirects, &lines).then(|| (label(&plugin.name), lines))
        })
}

fn label(name: &str) -> String {
    let mut end = 0;
    let name = name.trim();
    for (index, character) in name.char_indices() {
        if index + character.len_utf8() > MAX_LABEL {
            break;
        }
        end = index + character.len_utf8();
    }
    match name[..end].trim() {
        "" => "Plugin".to_string(),
        label => label.to_string(),
    }
}

/// The plugins' approved lines after `used` lines of the user's own, each marked when the limit leaves it out.
pub fn listed(directory: &Path, used: usize) -> Vec<PluginRedirect> {
    let library = read_library(directory).unwrap_or_default();
    let mut room = MAX_LINES.saturating_sub(used);
    let mut listed = Vec::new();
    for (plugin, lines) in approved_lines(&library.plugins) {
        for line in lines {
            listed.push(PluginRedirect {
                plugin: plugin.clone(),
                matching: line.matching,
                to: line.to,
                over_limit: room == 0,
            });
            room = room.saturating_sub(1);
        }
    }
    listed
}

/// Puts the approved lines into `envelope` as `plugin_redirects`, as many as fit after its `redirects`; none
/// leaves the envelope as it was.
pub fn apply(envelope: &str, directory: &Path) -> Result<String, String> {
    let library = read_library(directory).unwrap_or_default();
    let mut approved = approved_lines(&library.plugins).peekable();
    if approved.peek().is_none() {
        return Ok(envelope.to_string());
    }
    let mut value: Value = serde_json::from_str(envelope).map_err(|error| error.to_string())?;
    let object = value
        .as_object_mut()
        .ok_or("the envelope must be a JSON object")?;
    let used = object
        .get("redirects")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let mut room = MAX_LINES.saturating_sub(used);
    let mut entries = Vec::new();
    for (plugin, lines) in approved {
        let rules: Vec<String> = lines.into_iter().take(room).map(|line| line.rule).collect();
        room -= rules.len();
        if !rules.is_empty() {
            entries.push(json!({ "plugin": plugin, "lines": rules }));
        }
    }
    if entries.is_empty() {
        return Ok(envelope.to_string());
    }
    object.insert("plugin_redirects".to_string(), Value::Array(entries));
    Ok(value.to_string())
}

#[cfg(test)]
#[path = "redirects_tests.rs"]
mod tests;
