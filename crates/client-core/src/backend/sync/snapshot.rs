//! Reads the local configuration into records ([`client_sync_host::mapping`]).
//!
//! A part that cannot be read marks its kinds as not loaded, so that it is never taken for deleted.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use client_sync::{kind, Base};
use client_sync_host::mapping::{setting_items, Item, Settings, Snapshot};
use client_sync_host::rules::RulesText;
use desktop_dns::custom::DnsText;
use desktop_mitm::plugins::synced;

use super::super::state::SavedSource;
use super::super::{Backend, PASTED_LOCATION};

pub(super) const DNS_FILE: &str = "dns-settings.json";

/// The content of a file: `None` when there is no file, an error when it is there and cannot be read.
pub(super) fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Backend {
    /// The record of source `source`, if its kind is synced: links and pasted links are; a source read from a
    /// file is this device's own. `Err` names the kind whose content cannot be read.
    pub(super) fn synced_source(&self, source: &SavedSource) -> Result<Option<Item>, &'static str> {
        let name = source.name.as_deref();
        if source.location == PASTED_LOCATION {
            let content = self
                .store
                .read_source(&source.id)
                .map_err(|_| kind::PASTED_SOURCE)?;
            let item = Item::pasted_source(&content, name, &source.replaces);
            return Ok(Some(item));
        }
        if !source.refreshable() {
            return Ok(None);
        }
        Ok(Some(Item::source(
            &source.location,
            name,
            source.update_interval_hours,
        )))
    }

    /// The configuration as it is now. `base` gives the positions the rules held, so that only moved rules get new
    /// ones.
    pub(super) fn sync_snapshot(&self, base: Option<&Base>) -> Snapshot {
        let mut snapshot = Snapshot::default();
        self.snapshot_sources(&mut snapshot);
        self.snapshot_rules(base, &mut snapshot);
        self.snapshot_settings(&mut snapshot);
        self.snapshot_plugins(&mut snapshot);
        snapshot
    }

    /// Without a library, which is not the same as an emptied one, its plugins leave the base: they are not taken
    /// for removed by the user and arrive again.
    pub(super) fn forget_lost_plugins(&self, base: &mut Base) {
        if !synced::is_missing(&self.plugins_dir()) {
            return;
        }
        let lost = base
            .records()
            .filter(|r| r.kind == kind::PLUGIN && !r.deleted);
        let lost: Vec<String> = lost.map(|r| r.id.clone()).collect();
        base.forget(&lost);
    }

    fn snapshot_plugins(&self, snapshot: &mut Snapshot) {
        let Ok(addresses) = synced::addresses(&self.plugins_dir()) else {
            snapshot.not_loaded.insert(kind::PLUGIN);
            return;
        };
        for url in addresses {
            snapshot.add(Item::plugin(&url));
        }
    }

    fn snapshot_sources(&self, snapshot: &mut Snapshot) {
        let mut seen = BTreeSet::new();
        for source in &self.state.sources {
            let item = match self.synced_source(source) {
                Ok(Some(item)) => item,
                Ok(None) => continue,
                Err(unreadable) => {
                    // Which subscription its node edits belong to is unknown too.
                    snapshot.not_loaded.extend([unreadable, kind::NODE_EDIT]);
                    continue;
                }
            };
            let id = item.id();
            if seen.insert(id.clone()) {
                self.snapshot_edits(&id, &source.id, snapshot);
                snapshot.add(item);
            }
        }
    }

    fn snapshot_edits(&self, source: &str, local_id: &str, snapshot: &mut Snapshot) {
        let Ok(edits) = self.saved_node_edits(local_id) else {
            snapshot.not_loaded.insert(kind::NODE_EDIT);
            return;
        };
        // Parked edits are marked, so that a device that does not have them yet does not apply them.
        for (node, change) in edits.changed.iter().chain(&edits.superseded_changed) {
            let item = Item::node_edit(source, node, &change.name, &change.server, change.port);
            let parked = edits.superseded_changed.contains_key(node);
            snapshot.add(item.parked(parked));
        }
        for node in edits.removed.iter().chain(&edits.superseded_removed) {
            let item = Item::node_removal(source, node);
            let parked = edits.superseded_removed.contains(node);
            snapshot.add(item.parked(parked));
        }
    }

    /// The user's rules; `None` when the file is damaged.
    pub(super) fn saved_rules(&self) -> Option<RulesText> {
        let text = read_optional(&self.my_rules_path()).ok()?;
        RulesText::parse(&text.unwrap_or_default())
    }

    fn snapshot_rules(&self, base: Option<&Base>, snapshot: &mut Snapshot) {
        let Some(rules) = self.saved_rules() else {
            snapshot.not_loaded.insert(kind::RULE);
            return;
        };
        for item in rules.items(base) {
            snapshot.add(item);
        }
    }

    /// The saved custom DNS text; an error when the file is damaged.
    pub(super) fn saved_dns_text(&self) -> io::Result<DnsText> {
        match read_optional(&self.store.dir().join(DNS_FILE))? {
            Some(text) => serde_json::from_str(&text).map_err(io::Error::other),
            None => Ok(DnsText::default()),
        }
    }

    fn snapshot_settings(&self, snapshot: &mut Snapshot) {
        let Ok(dns) = self.saved_dns_text() else {
            snapshot.not_loaded.insert(kind::SETTING);
            return;
        };
        let preferences = &self.state.preferences;
        let settings = Settings {
            preset: self.state.dns_preset,
            dns: &dns,
            block_quic: self.state.block_quic,
            auto_update: preferences.auto_update_subscriptions,
            auto_select: preferences.auto_select_fastest,
        };
        for item in setting_items(&settings) {
            snapshot.add(item);
        }
    }
}
