//! The app's configuration as it crosses the C interface, and its records: subscriptions and pasted links, rules,
//! DNS, plugins by address and the switches (`docs/architecture/cloud-sync-apple.md` §4 and §5). Node edits are
//! not mapped yet: what is not in [`managed`] is carried along untouched and never taken for deleted.
//!
//! A part the app leaves out, names in `notLoaded` or holds in a form that has no record is not loaded: nothing
//! of its kind is compared, applied or deleted. A part the app never saved or lost (`unsaved`) leaves the base
//! ([`forget`]), so that it is restored and never taken for deleted; one lost after the base was read is not
//! loaded until then ([`AppSnapshot::lost`]).

mod dns;
mod lists;
mod rules;

use std::collections::BTreeSet;

use client_sync::{kind, record_id, Base, Managed, Record};
use client_sync_host::mapping::{
    self, setting_items, Settings, Snapshot, AUTO_SELECT, AUTO_UPDATE, BLOCK_QUIC, DNS_CUSTOM,
    DNS_PRESET,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) use rules::RuleEntry;

/// The kinds this version maps.
const KINDS: [&str; 5] = [
    kind::SOURCE,
    kind::PASTED_SOURCE,
    kind::RULE,
    kind::SETTING,
    kind::PLUGIN,
];
const SETTINGS: [&str; 5] = [BLOCK_QUIC, AUTO_UPDATE, AUTO_SELECT, DNS_PRESET, DNS_CUSTOM];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Switches {
    pub(crate) block_quic: bool,
    pub(crate) auto_update: bool,
    pub(crate) auto_select_fastest: bool,
}

/// The app's answer to a `snapshot` request. Fields this version does not know are ignored.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppSnapshot {
    /// Goes up with every change of the synced configuration.
    pub(crate) revision: u64,
    /// This and the parts below are left out when they cannot be read.
    #[serde(default)]
    switches: Option<Switches>,
    /// Read by [`dns::read`]: a form it does not know only leaves the settings unread.
    #[serde(default)]
    dns: Option<Value>,
    #[serde(default)]
    sources: Option<Vec<lists::AppSource>>,
    #[serde(default)]
    pasted_sources: Option<Vec<lists::AppPasted>>,
    #[serde(default)]
    rules: Option<rules::AppRules>,
    /// The addresses of the plugins imported from one.
    #[serde(default)]
    plugins: Option<Vec<String>>,
    /// The record kinds the app could not read.
    #[serde(default)]
    not_loaded: Vec<String>,
    /// The record kinds whose store holds nothing because it was never saved, or was lost.
    #[serde(default)]
    unsaved: Vec<String>,
}

/// What an `apply` request changes: only what differs is named.
#[derive(Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    switches: Option<SwitchChanges>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dns: Option<dns::DnsChanges>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<lists::SourceChanges>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pasted_sources: Option<lists::PastedChanges>,
    /// The whole list, in order.
    #[serde(skip_serializing_if = "Option::is_none")]
    rules: Option<Vec<RuleEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plugins: Option<lists::PluginChanges>,
    /// What the rules have to read back as; see [`AppSnapshot::rules_held`].
    #[serde(skip)]
    rules_text: Option<String>,
    /// The synced rules could not be put into one list.
    #[serde(skip)]
    rules_failed: bool,
    /// The rule records this device does not take.
    #[serde(skip)]
    rules_left_out: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    block_quic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_update: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_select_fastest: Option<bool>,
}

impl Changes {
    /// The rule records left out as refused, of a type the app does not take, unreadable or past the limits.
    pub(crate) fn rules_left_out(&self) -> &[String] {
        &self.rules_left_out
    }

    /// Whether the app has nothing to do.
    pub(crate) fn nothing(&self) -> bool {
        self.switches.is_none()
            && self.dns.is_none()
            && self.sources.is_none()
            && self.pasted_sources.is_none()
            && self.rules.is_none()
            && self.plugins.is_none()
    }
}

fn setting_id(name: &str) -> String {
    record_id(kind::SETTING, &[name])
}

/// The records this version represents.
pub(crate) fn managed() -> Managed {
    KINDS
        .iter()
        .fold(Managed::new(), |managed, kind| {
            managed.kind(kind, mapping::fields(kind))
        })
        .limit_to(kind::SETTING, SETTINGS.map(setting_id))
        // As `mapping::managed`: a rule record without the field is on.
        .defaulted(kind::RULE, "enabled", Value::Bool(true))
}

/// Nothing could be read.
pub(crate) fn unread() -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.not_loaded.extend(KINDS);
    snapshot
}

/// The `records` of a kind that could be read.
fn of_kind<'a>(records: &[&'a Record], unread: &BTreeSet<&str>, wanted: &str) -> Vec<&'a Record> {
    let loaded = !unread.contains(wanted);
    let records = records.iter().copied();
    records.filter(|r| loaded && r.kind == wanted).collect()
}

/// The live records of `base` that a lost store of `wanted` stood for. Of the settings it is the DNS ones: the
/// switches are guarded by the app's own marker.
fn stored<'a>(base: &'a Base, wanted: &'a str) -> impl Iterator<Item = &'a Record> {
    let dns = [DNS_PRESET, DNS_CUSTOM].map(setting_id);
    base.records().filter(move |record| {
        record.kind == wanted
            && !record.deleted
            && (wanted != kind::SETTING || dns.contains(&record.id))
    })
}

/// Takes the records of the `lost` kinds out of `base`: the next apply brings them back, and their absence is no
/// deletion.
pub(crate) fn forget(base: &mut Base, lost: &BTreeSet<&str>) {
    let held: &Base = base;
    let ids: Vec<String> = lost
        .iter()
        .flat_map(|wanted| stored(held, wanted))
        .map(|record| record.id.clone())
        .collect();
    base.forget(&ids);
}

impl AppSnapshot {
    /// The kinds whose store the app never saved or lost while `base` holds something of them. Default DNS
    /// settings are nothing to lose.
    pub(crate) fn lost(&self, base: Option<&Base>) -> BTreeSet<&'static str> {
        let Some(base) = base else {
            return BTreeSet::new();
        };
        let named = |list: &[String], wanted: &str| list.iter().any(|name| name == wanted);
        let holds = |wanted: &str| {
            let mut records = stored(base, wanted);
            records.any(|r| wanted != kind::SETTING || r.payload.get("value").is_some())
        };
        KINDS
            .into_iter()
            .filter(|wanted| named(&self.unsaved, wanted) && !named(&self.not_loaded, wanted))
            .filter(|wanted| holds(wanted))
            .collect()
    }

    /// The configuration as records. `base` gives the positions the rules held; `lost` are not loaded.
    pub(crate) fn records(&self, base: Option<&Base>, lost: &BTreeSet<&str>) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for wanted in KINDS {
            let named = self.not_loaded.iter().any(|name| name == wanted);
            if named || lost.contains(wanted) || !self.add_kind(wanted, base, &mut snapshot) {
                snapshot.not_loaded.insert(wanted);
            }
        }
        snapshot
    }

    /// Adds the items of one kind; false when they cannot be told, and then none is added.
    fn add_kind(&self, wanted: &str, base: Option<&Base>, snapshot: &mut Snapshot) -> bool {
        let items = match wanted {
            kind::SOURCE => self.sources.as_deref().map(lists::source_items),
            kind::PASTED_SOURCE => self.pasted_sources.as_deref().and_then(lists::pasted_items),
            kind::RULE => self.rules.as_ref().and_then(|rules| rules.items(base)),
            kind::PLUGIN => self.plugins.as_deref().map(lists::plugin_items),
            _ => self.setting_items(),
        };
        let Some(items) = items else {
            return false;
        };
        items.into_iter().for_each(|item| snapshot.add(item));
        true
    }

    fn setting_items(&self) -> Option<Vec<mapping::Item>> {
        let switches = self.switches?;
        let held = dns::read(self.dns.as_ref()?)?;
        Some(setting_items(&Settings {
            preset: held.preset,
            dns: &held.text,
            block_quic: switches.block_quic,
            auto_update: switches.auto_update,
            auto_select: switches.auto_select_fastest,
        }))
    }

    /// What has to change for the configuration to reflect `records`. An absent value is the default; a value
    /// this version or the app cannot hold changes nothing. `refused` are the rule records the app would not
    /// take ([`AppSnapshot::rules_to_check`]).
    pub(crate) fn changes(
        &self,
        records: &[&Record],
        base: Option<&Base>,
        refused: &BTreeSet<String>,
        lost: &BTreeSet<&str>,
    ) -> Changes {
        let unread = self.records(base, lost).not_loaded;
        let of = |wanted| of_kind(records, &unread, wanted);
        let mut changes = Changes::default();
        let settings = of(kind::SETTING);
        changes.switches = self.switch_changes(&settings);
        let dns = self.dns.as_ref().and_then(dns::read);
        changes.dns = dns.and_then(|held| held.changes(&settings));
        if let Some(held) = &self.sources {
            changes.sources = lists::source_changes(held, &of(kind::SOURCE));
        }
        if let Some(held) = &self.pasted_sources {
            changes.pasted_sources = lists::pasted_changes(held, &of(kind::PASTED_SOURCE));
        }
        if let Some(held) = &self.plugins {
            changes.plugins = lists::plugin_changes(held, &of(kind::PLUGIN));
        }
        let rules = of(kind::RULE);
        // Without rule records there is nothing to put in order or to write.
        if let Some(held) = self.rules.as_ref().filter(|_| !rules.is_empty()) {
            let plan = held.plan(&rules, base, refused);
            if let Some((list, text)) = plan.write {
                changes.rules = Some(list);
                changes.rules_text = Some(text);
            }
            changes.rules_failed = plan.failed;
            changes.rules_left_out = plan.left_out;
        }
        changes
    }

    /// The rules the app is to check before they are applied, with their records' identifiers.
    pub(crate) fn rules_to_check(
        &self,
        records: &[&Record],
        base: Option<&Base>,
        lost: &BTreeSet<&str>,
    ) -> Vec<(String, RuleEntry)> {
        if self.records(base, lost).not_loaded.contains(kind::RULE) {
            return Vec::new();
        }
        let rules = self.rules.as_ref();
        rules.map_or_else(Vec::new, |rules| rules.to_check(records))
    }

    /// Whether the rules, their order included, are what `changes` asked for. Records are compared one by one
    /// without their order, so a list the app did not store as given counts as no rule applied, or the old order
    /// would be taken for the user's.
    pub(crate) fn rules_held(&self, changes: &Changes) -> bool {
        if changes.rules_failed {
            return false;
        }
        let Some(wanted) = &changes.rules_text else {
            return true;
        };
        let now = self.rules.as_ref().and_then(rules::AppRules::text);
        now.as_ref() == Some(wanted)
    }

    fn switch_changes(&self, records: &[&Record]) -> Option<SwitchChanges> {
        let held = self.switches?;
        let mut changes = SwitchChanges::default();
        for record in records.iter().filter(|record| !record.deleted) {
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
        (changes != SwitchChanges::default()).then_some(changes)
    }
}
