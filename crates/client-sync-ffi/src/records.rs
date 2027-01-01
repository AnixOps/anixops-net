//! The app's configuration as it crosses the C interface, and its records. This version maps the three switches
//! that need nothing else of the app; subscriptions, node edits, rules and DNS follow
//! (`docs/architecture/cloud-sync-apple.md` §9, steps 7 to 10). What is not mapped is left out of [`managed`], so
//! that its records are carried along untouched and never taken for deleted.

use std::collections::BTreeSet;

use client_sync::{kind, record_id, Managed, Record};
use client_sync_host::mapping::{
    self, setting_items, Settings, Snapshot, AUTO_SELECT, AUTO_UPDATE, BLOCK_QUIC,
};
use desktop_dns::custom::DnsText;
use desktop_dns::DnsPreset;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Switches {
    pub(crate) block_quic: bool,
    pub(crate) auto_update: bool,
    pub(crate) auto_select_fastest: bool,
}

/// The app's answer to a `snapshot` request. Fields this version does not know are ignored.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppSnapshot {
    /// Goes up with every change of the synced configuration.
    pub(crate) revision: u64,
    /// Left out when they cannot be read.
    #[serde(default)]
    pub(crate) switches: Option<Switches>,
    /// The record kinds the app could not read.
    #[serde(default)]
    pub(crate) not_loaded: Vec<String>,
}

/// The switches to set: only those that differ are named.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) block_quic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) auto_update: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) auto_select_fastest: Option<bool>,
}

fn setting_id(name: &str) -> String {
    record_id(kind::SETTING, &[name])
}

/// The records this version represents.
pub(crate) fn managed() -> Managed {
    let ids = [BLOCK_QUIC, AUTO_UPDATE, AUTO_SELECT].map(setting_id);
    Managed::new()
        .kind(kind::SETTING, mapping::fields(kind::SETTING))
        .limit_to(kind::SETTING, ids)
}

/// Nothing could be read.
pub(crate) fn unread() -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.not_loaded.insert(kind::SETTING);
    snapshot
}

impl AppSnapshot {
    fn switches(&self) -> Option<Switches> {
        let unread = self.not_loaded.iter().any(|name| name == kind::SETTING);
        self.switches.filter(|_| !unread)
    }

    pub(crate) fn records(&self) -> Snapshot {
        let Some(switches) = self.switches() else {
            return unread();
        };
        let settings = Settings {
            preset: DnsPreset::System,
            dns: &DnsText::default(),
            block_quic: switches.block_quic,
            auto_update: switches.auto_update,
            auto_select: switches.auto_select_fastest,
        };
        let mapped: BTreeSet<String> = [BLOCK_QUIC, AUTO_UPDATE, AUTO_SELECT]
            .map(setting_id)
            .into();
        let mut snapshot = Snapshot::default();
        for item in setting_items(&settings) {
            if mapped.contains(&item.id()) {
                snapshot.add(item);
            }
        }
        snapshot
    }

    /// What has to change for the configuration to reflect `records`. An absent value is the default; a value
    /// this version does not read changes nothing.
    pub(crate) fn changes(&self, records: &[&Record]) -> Changes {
        let mut changes = Changes::default();
        let Some(held) = self.switches() else {
            return changes;
        };
        for record in records {
            if record.kind != kind::SETTING || record.deleted {
                continue;
            }
            let value = record.payload.get("value");
            let wanted = |default: bool| value.map_or(Some(default), Value::as_bool);
            let differs = |default: bool, now: bool| wanted(default).filter(|new| *new != now);
            if record.id == setting_id(BLOCK_QUIC) {
                changes.block_quic = differs(false, held.block_quic);
            } else if record.id == setting_id(AUTO_UPDATE) {
                changes.auto_update = differs(true, held.auto_update);
            } else if record.id == setting_id(AUTO_SELECT) {
                changes.auto_select_fastest = differs(false, held.auto_select_fastest);
            }
        }
        changes
    }
}
