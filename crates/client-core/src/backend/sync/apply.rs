//! Makes the configuration reflect synced records. What was applied is told by reading the configuration back, so
//! that a part that failed keeps its earlier base and is never taken for deleted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;

use client_sync::{kind, record_id, Base, Record, ORDER_FIELD};
use desktop_dns::custom::DnsText;
use node_edits::{Change, NodeEdits};
use serde_json::Value;

use super::super::state::SavedSource;
use super::super::{engine, mesh, Backend, DnsPreset, LogLevel, PASTED_LOCATION};
use super::snapshot::{
    self, AUTO_SELECT, AUTO_UPDATE, BLOCK_QUIC, DNS_CUSTOM, DNS_FILE, DNS_PRESET,
};
use super::BASE_FILE;

/// The synced settings that shape the engine's configuration, as they were before a batch of records.
struct EngineSettings {
    preset: DnsPreset,
    block_quic: bool,
    dns: io::Result<Vec<u8>>,
}

/// The name and update interval of a source record, only when this device would keep them as they are: an altered
/// value would be written back to every device as the user's change.
fn kept_fields(record: &Record) -> Option<(Option<String>, Option<u32>)> {
    let name = match record.payload.get("name") {
        None => None,
        Some(value) => {
            let value = value.as_str()?;
            let cleaned = subscription_meta::clean_name(value)?;
            if cleaned != value {
                return None;
            }
            Some(cleaned)
        }
    };
    let hours = match record.payload.get("intervalHours") {
        None => None,
        Some(value) => {
            let hours = u32::try_from(value.as_u64()?).ok()?;
            if hours > subscription_meta::MAX_UPDATE_INTERVAL_HOURS {
                return None;
            }
            Some(hours)
        }
    };
    Some((name, hours))
}

fn of_kind<'a>(records: &[&'a Record], wanted: &str) -> Vec<&'a Record> {
    records
        .iter()
        .copied()
        .filter(|record| record.kind == wanted)
        .collect()
}

fn text<'a>(record: &'a Record, field: &str) -> Option<&'a str> {
    record.payload.get(field).and_then(Value::as_str)
}

/// The payload field holding the natural key of a source record of `wanted` kind.
fn key_field(wanted: &str) -> &'static str {
    if wanted == kind::SOURCE {
        "url"
    } else {
        "content"
    }
}

/// The natural key a live source record names, only when it is the record's.
fn source_key(record: &Record) -> Option<&str> {
    text(record, key_field(&record.kind)).filter(|key| record_id(&record.kind, &[key]) == record.id)
}

impl Backend {
    /// Applies `records` and returns the identifiers the configuration now reflects.
    pub(super) fn apply_synced(
        &mut self,
        records: &[&Record],
        base: Option<&Base>,
    ) -> BTreeSet<String> {
        let rules_held = self.apply_rules(&of_kind(records, kind::RULE), base);
        let running = self.envelope().ok();
        let earlier = self.engine_settings();
        let removed = self.apply_state(records);
        for id in removed {
            self.store.remove_source(&id);
            let _ = self.remove_node_edits(&id);
        }
        self.apply_node_edits(&of_kind(records, kind::NODE_EDIT));
        self.reload_nodes();
        // Restarted only when the connection's configuration changed, so that open connections stay.
        if running.is_some() && self.envelope().ok().is_some_and(|now| Some(now) != running) {
            // The engine's error can quote a rule or a server's address, so it is not logged.
            if self.restart_if_running().is_err() {
                self.log(LogLevel::Error, "the synced settings could not be started");
                self.restore_engine_settings(earlier);
            }
        }
        let mut applied = self.reflected(records);
        // Their order is not compared one by one: rules that could not be written count as none applied, or the
        // old order would be taken for the user's.
        if !rules_held {
            for record in of_kind(records, kind::RULE) {
                applied.remove(&record.id);
            }
        }
        applied
    }

    fn engine_settings(&self) -> EngineSettings {
        EngineSettings {
            preset: self.state.dns_preset,
            block_quic: self.state.block_quic,
            dns: fs::read(self.store.dir().join(DNS_FILE)),
        }
    }

    /// Puts the settings back as they were and starts the engine with them again: the failed start stopped it.
    /// Their records then read as not applied.
    fn restore_engine_settings(&mut self, earlier: EngineSettings) {
        self.state.dns_preset = earlier.preset;
        self.state.block_quic = earlier.block_quic;
        let dns = match earlier.dns {
            Ok(bytes) => self.store.write_file(DNS_FILE, &bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::remove_file(self.store.dir().join(DNS_FILE)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                    _ => Ok(()),
                }
            }
            // Unreadable then, so nothing was written over it.
            Err(_) => Ok(()),
        };
        if dns.is_err() || self.save().is_err() {
            self.log(
                LogLevel::Error,
                "the earlier settings could not be saved again",
            );
        }
        if self.launch().is_err() {
            self.log(LogLevel::Error, "the engine could not be started again");
        }
    }

    fn reflected(&self, records: &[&Record]) -> BTreeSet<String> {
        let now = self.sync_snapshot(None);
        let holds = |record: &&&Record| {
            if now.not_loaded.contains(record.kind.as_str()) {
                return false;
            }
            match now.items.get(&record.id) {
                None => record.deleted,
                Some(item) => {
                    !record.deleted
                        && snapshot::fields(item.kind)
                            .iter()
                            .filter(|field| **field != ORDER_FIELD)
                            .all(|field| item.payload.get(field) == record.payload.get(field))
                }
            }
        };
        records.iter().filter(holds).map(|r| r.id.clone()).collect()
    }

    /// Writes the rules with `records` applied; false when the file does not hold that afterwards.
    fn apply_rules(&mut self, records: &[&Record], base: Option<&Base>) -> bool {
        if records.is_empty() {
            return true;
        }
        // A damaged file is left as it is.
        let Some(held) = self.saved_rules() else {
            return false;
        };
        let before = held.text();
        let after = held.merged(records, base).text();
        if before == after {
            return true;
        }
        // The engine's refusal can quote a rule or a rule list's address, so it is not logged. A failure after
        // the file was written (the restart) still leaves the rules in place.
        if self.save_my_rules(&after).is_err() {
            self.log(LogLevel::Error, "the synced rules could not be applied");
        }
        snapshot::read_optional(&self.my_rules_path())
            .is_ok_and(|text| text.as_deref() == Some(after.as_str()))
    }

    /// Subscriptions and settings, saved together: when the save fails nothing of them changes. Returns the
    /// removed sources, whose files go once the state no longer names them.
    fn apply_state(&mut self, records: &[&Record]) -> Vec<String> {
        let earlier = self.state.clone();
        let mut removed = Vec::new();
        let mut added_pasted = None;
        for record in records {
            match record.kind.as_str() {
                kind::SOURCE | kind::PASTED_SOURCE if record.deleted => {
                    removed.extend(self.remove_synced_sources(&record.id));
                }
                kind::SOURCE => {
                    self.put_synced_source(record);
                }
                kind::PASTED_SOURCE => {
                    added_pasted = self.put_synced_source(record).or(added_pasted);
                }
                kind::SETTING if !record.deleted => self.put_synced_setting(record),
                _ => {}
            }
        }
        // Pasted links that changed elsewhere arrive as a removal and an addition: the new ones stay in use.
        let replaced = earlier.selected_source().is_some_and(|source| {
            source.location == PASTED_LOCATION && removed.contains(&source.id)
        });
        if let Some(id) = added_pasted.filter(|_| replaced) {
            self.state.select_source(&id);
        }
        if self.state.selected_source().is_none() {
            if let Some(first) = self.state.sources.first().map(|source| source.id.clone()) {
                self.state.select_source(&first);
            }
        }
        if self.state != earlier && self.save().is_err() {
            self.state = earlier;
            return Vec::new();
        }
        removed
    }

    /// The record a local source stands for, if it is synced.
    fn source_record(&self, source: &SavedSource) -> Option<String> {
        let item = self.synced_source(source).ok().flatten()?;
        let key = item.payload.get(key_field(item.kind))?.as_str()?;
        Some(record_id(item.kind, &[key]))
    }

    /// The local sources a source record stands for.
    fn synced_source_ids(&self, record: &str) -> Vec<String> {
        self.state
            .sources
            .iter()
            .filter(|source| self.source_record(source).as_deref() == Some(record))
            .map(|source| source.id.clone())
            .collect()
    }

    fn remove_synced_sources(&mut self, record: &str) -> Vec<String> {
        let matching = self.synced_source_ids(record);
        for id in &matching {
            if self
                .state
                .selected_source()
                .is_some_and(|source| source.id == *id)
            {
                self.state.selected_node = None;
                self.state.group_choices.clear();
            }
            self.state.remove_source(id);
        }
        matching
    }

    /// Adds or updates the source of a record; returns the id of one it added.
    fn put_synced_source(&mut self, record: &Record) -> Option<String> {
        let key = source_key(record)?;
        let pasted = record.kind == kind::PASTED_SOURCE;
        let link = key.starts_with("https://") || key.starts_with("http://");
        if !pasted && !link {
            return None;
        }
        let (name, hours) = kept_fields(record)?;
        let existing = self.synced_source_ids(&record.id).into_iter().next();
        let added = existing.is_none();
        let id = match existing {
            Some(id) => id,
            None if pasted => self.adopt_pasted(key)?,
            None => self.state.adopt_source(key).id.clone(),
        };
        let source = self
            .state
            .sources
            .iter_mut()
            .find(|source| source.id == id)?;
        source.name = name;
        if !pasted {
            source.update_interval_hours = hours;
        }
        added.then_some(id)
    }

    /// Adds pasted links with their content, or nothing when the content cannot be saved.
    fn adopt_pasted(&mut self, content: &str) -> Option<String> {
        let source = self.state.adopt_source(PASTED_LOCATION);
        source.node_count = engine::parse_nodes(content).ok().map(|nodes| nodes.len());
        let id = source.id.clone();
        if self.store.write_source(&id, content).is_err() {
            self.state.remove_source(&id);
            return None;
        }
        Some(id)
    }

    /// An absent value is the default. A value this version does not read changes nothing.
    fn put_synced_setting(&mut self, record: &Record) {
        let Some(name) = text(record, "name") else {
            return;
        };
        if record_id(kind::SETTING, &[name]) != record.id {
            return;
        }
        let value = record.payload.get("value");
        let switch = |default: bool| value.map_or(Some(default), Value::as_bool);
        match name {
            DNS_PRESET => {
                let preset = value.map_or(Some(DnsPreset::System), |value| {
                    value.as_str().and_then(DnsPreset::parse)
                });
                self.state.dns_preset = preset.unwrap_or(self.state.dns_preset);
            }
            DNS_CUSTOM => self.put_synced_dns(value),
            BLOCK_QUIC => self.state.block_quic = switch(false).unwrap_or(self.state.block_quic),
            AUTO_UPDATE => {
                let held = &mut self.state.preferences.auto_update_subscriptions;
                *held = switch(true).unwrap_or(*held);
            }
            AUTO_SELECT => {
                let held = &mut self.state.preferences.auto_select_fastest;
                *held = switch(false).unwrap_or(*held);
            }
            _ => {}
        }
    }

    /// Writes the custom DNS text, keeping this device's Fake-IP switch. Text that does not check out with it, as
    /// saving it by hand would check, is left unapplied.
    fn put_synced_dns(&mut self, value: Option<&Value>) {
        let Ok(held) = self.saved_dns_text() else {
            return;
        };
        let field = |name: &str| {
            let text = value.and_then(|value| value.get(name));
            text.and_then(Value::as_str).unwrap_or_default().to_string()
        };
        let next = DnsText {
            servers: field("servers"),
            rules: field("rules"),
            hosts: field("hosts"),
            fake_ip: held.fake_ip,
        };
        if value.is_some_and(|value| !value.is_object())
            || next == held
            || !self.dns_accepted(&next)
        {
            return;
        }
        let written = serde_json::to_vec_pretty(&next)
            .map_err(io::Error::other)
            .and_then(|bytes| self.store.write_file(DNS_FILE, &bytes));
        if written.is_err() {
            self.log(
                LogLevel::Error,
                "the synced DNS settings could not be saved",
            );
        }
    }

    /// Whether the text parses and the engine takes it with the current profile, as `save_custom_dns` requires.
    /// It is checked as the custom choice, whichever is selected: the choice may be synced along with it.
    fn dns_accepted(&self, text: &DnsText) -> bool {
        let Ok(settings) = text.parse() else {
            return false;
        };
        // Without a profile there is nothing to check the settings against yet.
        let Ok(envelope) = self.envelope_with_rules(&[]) else {
            return true;
        };
        desktop_dns::apply_with(&envelope, DnsPreset::Custom, &settings)
            .and_then(|envelope| mesh::check_envelope(&envelope, |error| error))
            .is_ok()
    }

    fn apply_node_edits(&mut self, records: &[&Record]) {
        if records.is_empty() {
            return;
        }
        // The edits of every synced source, by its record; one whose file is damaged is left alone.
        let mut held: BTreeMap<String, (String, NodeEdits)> = BTreeMap::new();
        for source in &self.state.sources {
            let Some(record) = self.source_record(source) else {
                continue;
            };
            if let Ok(edits) = self.saved_node_edits(&source.id) {
                held.entry(record).or_insert((source.id.clone(), edits));
            }
        }
        let mut changed = BTreeSet::new();
        for record in records {
            if record.deleted {
                changed.extend(remove_edit(&mut held, &record.id));
            } else {
                changed.extend(put_edit(&mut held, record, |id, edits, node| {
                    self.may_remove(id, edits, node)
                }));
            }
        }
        for source in changed {
            let Some((id, edits)) = held.get(&source) else {
                continue;
            };
            if edits.save(&self.node_edits_path(id)).is_err() {
                self.log(LogLevel::Error, "the synced node edits could not be saved");
            }
        }
    }

    /// Whether a synced removal of `node` passes the check a removal by hand does ([`node_edits::keep_reason`]).
    /// Without the subscription's content it cannot be checked, and waits for its download.
    fn may_remove(&self, id: &str, edits: &NodeEdits, node: &str) -> bool {
        if edits.removed.contains(node) {
            return true;
        }
        let Some(source) = self.state.sources.iter().find(|source| source.id == id) else {
            return false;
        };
        let Ok(content) = self.store.read_source(id) else {
            return false;
        };
        let Ok(mut parsed) = engine::parse_nodes(&content) else {
            return false;
        };
        engine::mark_license_origin(&mut parsed, &source.location);
        let nodes = edits.applied(&parsed);
        // A node the subscription does not list takes nothing away.
        if !nodes.iter().any(|listed| listed.id == node) {
            return true;
        }
        let profile = engine::subscription_routing(&content, &parsed, &nodes)
            .and_then(|profile| serde_json::from_str::<Value>(&profile).ok());
        node_edits::keep_reason(nodes.len(), profile.as_ref(), node).is_none()
    }

    /// Replaces the damaged edits file of source `id`, keeping a copy of it. With a sync base the new one holds
    /// the edits the base says the file held, parked as an update leaves them: missing ones would be synced as
    /// deletions. Without one there is nothing to take for deleted.
    pub(in super::super) fn set_aside_node_edits(&self, id: &str, now: u64) -> io::Result<()> {
        let path = self.node_edits_path(id);
        let mut edits = self.based_node_edits(id)?;
        edits.park();
        fs::copy(&path, path.with_extension(format!("damaged-{now}")))?;
        edits.save(&path)
    }

    fn based_node_edits(&self, id: &str) -> io::Result<NodeEdits> {
        // Only the base is read, to keep the daemon free of the replica's parsing.
        let base: Option<Base> = snapshot::read_optional(&self.store.dir().join(BASE_FILE))?
            .and_then(|text| serde_json::from_str(&text).ok());
        let source = self.state.sources.iter().find(|source| source.id == id);
        let record = source.and_then(|source| self.source_record(source));
        let (Some(base), Some(record)) = (base, record) else {
            return Ok(NodeEdits::default());
        };
        let mut held = BTreeMap::from([(record.clone(), (id.to_string(), NodeEdits::default()))]);
        for applied in base.records() {
            if applied.kind == kind::NODE_EDIT && !applied.deleted {
                put_edit(&mut held, applied, |_, _, _| true);
            }
        }
        Ok(held
            .remove(&record)
            .map(|(_, edits)| edits)
            .unwrap_or_default())
    }
}

/// Removes the edit a tombstone names; returns the source that changed.
fn remove_edit(held: &mut BTreeMap<String, (String, NodeEdits)>, record: &str) -> Option<String> {
    for (source, (_, edits)) in held.iter_mut() {
        let is_it = |node: &&String| record_id(kind::NODE_EDIT, &[source, node]) == record;
        let node = edits
            .changed
            .keys()
            .chain(&edits.removed)
            .chain(edits.superseded_changed.keys())
            .chain(&edits.superseded_removed)
            .find(is_it);
        if let Some(node) = node.cloned() {
            edits.forget(&node);
            return Some(source.clone());
        }
    }
    None
}

/// The change a record holds, only when the edit form would save it exactly so.
fn checked_change(record: &Record) -> Option<Change> {
    let name = text(record, "name").unwrap_or_default();
    let server = text(record, "server")?;
    let port = record.payload.get("port").and_then(Value::as_u64)?;
    let change = node_edits::check(name, server, &port.to_string()).ok()?;
    (change.name == name && change.server == server).then_some(change)
}

/// Records an edit; returns the source that changed. An edit of a subscription this device does not have is left
/// for a later round, as is a removal `may_remove` refuses. A parked edit stays parked while the record says the
/// same.
fn put_edit(
    held: &mut BTreeMap<String, (String, NodeEdits)>,
    record: &Record,
    may_remove: impl Fn(&str, &NodeEdits, &str) -> bool,
) -> Option<String> {
    let (source, node) = (text(record, "source")?, text(record, "node")?);
    if record_id(kind::NODE_EDIT, &[source, node]) != record.id {
        return None;
    }
    let (id, edits) = held.get_mut(source)?;
    if record.payload.get("removed").and_then(Value::as_bool) == Some(true) {
        if edits.superseded_removed.contains(node) || !may_remove(id, edits, node) {
            return None;
        }
        edits.remove(node);
    } else {
        let change = checked_change(record)?;
        if edits.superseded_changed.get(node) == Some(&change) {
            return None;
        }
        edits.removed.remove(node);
        edits.change(node, change);
    }
    Some(source.to_string())
}
