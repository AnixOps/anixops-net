//! Subscriptions, pasted links and plugins. The app names its own rows by an `id` of its choosing; record
//! identifiers never reach it.

use std::collections::BTreeSet;

use client_sync::{kind, record_id, Record};
use client_sync_host::mapping::{kept_fields, plugin_address, replaced, source_key, Item};
use serde::{Deserialize, Serialize};
use subscription_meta::{clean_name, MAX_UPDATE_INTERVAL_HOURS};

/// A subscription with a link. `name` and `intervalHours` only when the user set them.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppSource {
    id: String,
    url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    interval_hours: Option<u32>,
}

/// Pasted links, with the text as it was pasted.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppPasted {
    id: String,
    content: String,
    #[serde(default)]
    name: Option<String>,
    /// Kept as an earlier `apply` gave it.
    #[serde(default)]
    replaces: Vec<String>,
}

#[derive(PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Source {
    /// Of the row to update; none for one to add.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    url: String,
    name: Option<String>,
    interval_hours: Option<u32>,
}

#[derive(PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pasted {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    content: String,
    name: Option<String>,
    replaces: Vec<String>,
    /// Rows being removed whose place this new one takes: one of them in use passes that on.
    takes_over: Vec<String>,
}

#[derive(Default, PartialEq, Serialize)]
pub(crate) struct SourceChanges {
    add: Vec<Source>,
    update: Vec<Source>,
    remove: Vec<String>,
}

#[derive(Default, PartialEq, Serialize)]
pub(crate) struct PastedChanges {
    add: Vec<Pasted>,
    update: Vec<Pasted>,
    remove: Vec<String>,
}

/// Addresses of plugins: one to add is added switched off with nothing downloaded.
#[derive(Default, PartialEq, Serialize)]
pub(crate) struct PluginChanges {
    add: Vec<String>,
    remove: Vec<String>,
}

fn is_link(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

impl AppSource {
    /// The name and interval as every client keeps them.
    fn fields(&self) -> (Option<String>, Option<u32>) {
        let name = self.name.as_deref().and_then(clean_name);
        let hours = self
            .interval_hours
            .map(|hours| hours.min(MAX_UPDATE_INTERVAL_HOURS));
        (name, hours)
    }
}

pub(super) fn source_items(sources: &[AppSource]) -> Vec<Item> {
    let links = sources.iter().filter(|source| is_link(&source.url));
    links
        .map(|source| {
            let (name, hours) = source.fields();
            Item::source(&source.url, name.as_deref(), hours)
        })
        .collect()
}

/// `None` when a row has no content: which record it stood for cannot be told.
pub(super) fn pasted_items(sources: &[AppPasted]) -> Option<Vec<Item>> {
    sources
        .iter()
        .map(|source| {
            let name = source.name.as_deref().and_then(clean_name);
            let item = || Item::pasted_source(&source.content, name.as_deref(), &source.replaces);
            (!source.content.is_empty()).then(item)
        })
        .collect()
}

pub(super) fn plugin_items(addresses: &[String]) -> Vec<Item> {
    let imported = addresses.iter().filter(|url| url.starts_with("https://"));
    imported.map(|url| Item::plugin(url)).collect()
}

/// The rows a removed record stands for.
fn removed<'a>(
    records: &[&Record],
    rows: impl Iterator<Item = (&'a str, &'a str)>,
    wanted: &str,
) -> Vec<String> {
    let gone: BTreeSet<&str> = records
        .iter()
        .filter(|record| record.deleted)
        .map(|record| record.id.as_str())
        .collect();
    rows.filter(|(_, key)| gone.contains(record_id(wanted, &[key]).as_str()))
        .map(|(id, _)| id.to_string())
        .collect()
}

pub(super) fn source_changes(held: &[AppSource], records: &[&Record]) -> Option<SourceChanges> {
    let rows = held.iter().map(|s| (s.id.as_str(), s.url.as_str()));
    let mut changes = SourceChanges {
        remove: removed(records, rows, kind::SOURCE),
        ..SourceChanges::default()
    };
    for record in records.iter().filter(|record| !record.deleted) {
        let Some(url) = source_key(record).filter(|url| is_link(url)) else {
            continue;
        };
        // A value this device would have to alter is not taken.
        let Some((name, interval_hours)) = kept_fields(record) else {
            continue;
        };
        let row = held.iter().find(|source| source.url == url);
        if row.is_some_and(|row| row.fields() == (name.clone(), interval_hours)) {
            continue;
        }
        let source = Source {
            id: row.map(|row| row.id.clone()),
            url: url.to_string(),
            name,
            interval_hours,
        };
        let list = if row.is_some() {
            &mut changes.update
        } else {
            &mut changes.add
        };
        list.push(source);
    }
    (changes != SourceChanges::default()).then_some(changes)
}

pub(super) fn pasted_changes(held: &[AppPasted], records: &[&Record]) -> Option<PastedChanges> {
    let rows = held.iter().map(|s| (s.id.as_str(), s.content.as_str()));
    let mut changes = PastedChanges {
        remove: removed(records, rows, kind::PASTED_SOURCE),
        ..PastedChanges::default()
    };
    for record in records.iter().filter(|record| !record.deleted) {
        let Some(content) = source_key(record).filter(|content| !content.is_empty()) else {
            continue;
        };
        let Some((name, _)) = kept_fields(record) else {
            continue;
        };
        let replaces: Vec<String> = replaced(record).map(str::to_string).collect();
        let row = held.iter().find(|source| source.content == content);
        let same = |row: &AppPasted| {
            row.name.as_deref().and_then(clean_name) == name && row.replaces == replaces
        };
        if row.is_some_and(same) {
            continue;
        }
        let takes_over = held
            .iter()
            .filter(|old| row.is_none() && changes.remove.contains(&old.id))
            .filter(|old| replaces.contains(&record_id(kind::PASTED_SOURCE, &[&old.content])))
            .map(|old| old.id.clone())
            .collect();
        let pasted = Pasted {
            id: row.map(|row| row.id.clone()),
            content: content.to_string(),
            name,
            replaces,
            takes_over,
        };
        let list = if row.is_some() {
            &mut changes.update
        } else {
            &mut changes.add
        };
        list.push(pasted);
    }
    (changes != PastedChanges::default()).then_some(changes)
}

pub(super) fn plugin_changes(held: &[String], records: &[&Record]) -> Option<PluginChanges> {
    let rows = held.iter().map(|url| (url.as_str(), url.as_str()));
    let changes = PluginChanges {
        remove: removed(records, rows, kind::PLUGIN),
        add: records
            .iter()
            .filter(|record| !record.deleted)
            .filter_map(|record| plugin_address(record))
            .filter(|url| url.starts_with("https://") && !held.iter().any(|held| held == url))
            .map(str::to_string)
            .collect(),
    };
    (changes != PluginChanges::default()).then_some(changes)
}
