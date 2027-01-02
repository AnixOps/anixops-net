//! The app's rules and rule lists as one ordered list, worked on as the text the other clients keep
//! ([`RulesText`]), so that keys, order and switched-off rules are the same everywhere.

use std::collections::{BTreeSet, HashMap, VecDeque};

use client_sync::{Base, Record};
use client_sync_host::mapping::{text, Item};
use client_sync_host::rules::{readable, RulesText, DISABLED_MARKER};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One row. A rule list is a row of kind `RULE-SET` whose value is its address.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuleEntry {
    /// The app's own name for the row, handed back with it; none for one that arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    kind: String,
    value: String,
    policy: String,
    #[serde(default)]
    no_resolve: bool,
    enabled: bool,
    /// The line a synced rule arrived as; stored with the row and handed back.
    #[serde(default)]
    text: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct AppRules {
    /// The rule types the app takes on this platform.
    kinds: Vec<String>,
    list: Vec<RuleEntry>,
}

/// What applying synced rules comes to.
#[derive(Default)]
pub(super) struct Plan {
    /// The whole list and the text it has to read back as, when it differs.
    pub(super) write: Option<(Vec<RuleEntry>, String)>,
    /// The synced rules cannot be put into one list.
    pub(super) failed: bool,
    /// The live records this device does not take.
    pub(super) left_out: Vec<String>,
}

/// Rule types in whose values letter case means nothing.
const CASELESS: [&str; 11] = [
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-WILDCARD",
    "IP-CIDR",
    "IP-CIDR6",
    "GEOIP",
    "GEOSITE",
    "PROTOCOL",
    "HOSTNAME-TYPE",
    "CELLULAR-RADIO",
];

/// The row one rule line stands for, without its switch; `None` for a comment or what is not one rule.
fn row(line: &str) -> Option<RuleEntry> {
    let line = line.trim();
    if line.lines().count() != 1 {
        return None;
    }
    let parsed = desktop_dns::rules::parse(line).ok()?;
    let [engine] = parsed.as_slice() else {
        return None;
    };
    let mut parts: Vec<&str> = engine.split(',').collect();
    let no_resolve = parts.last() == Some(&"no-resolve");
    if no_resolve {
        parts.pop();
    }
    let policy = parts.pop()?.to_string();
    let (kind, value) = parts.split_first()?;
    Some(RuleEntry {
        id: None,
        kind: (*kind).to_string(),
        value: value.join(","),
        policy,
        no_resolve,
        enabled: true,
        text: Some(line.to_string()),
    })
}

impl RuleEntry {
    fn composed(&self) -> String {
        let option = if self.no_resolve { ",no-resolve" } else { "" };
        format!("{},{},{}{option}", self.kind, self.value, self.policy)
    }

    /// The line this row is: its kept text while that still says the same. `None` when it is not one rule.
    fn line(&self) -> Option<String> {
        let says_the_same = |held: &RuleEntry| {
            let value = if CASELESS.contains(&held.kind.as_str()) {
                held.value.eq_ignore_ascii_case(&self.value)
            } else {
                held.value == self.value
            };
            value
                && held.kind.eq_ignore_ascii_case(&self.kind)
                && held.policy.eq_ignore_ascii_case(&self.policy)
                && held.no_resolve == self.no_resolve
        };
        let kept = self.text.as_deref().and_then(row);
        let line = match kept.filter(says_the_same) {
            Some(kept) => kept.text?,
            None => row(&self.composed())?.text?,
        };
        Some(if self.enabled {
            line
        } else {
            format!("{DISABLED_MARKER} {line}")
        })
    }
}

/// The rows of a rule text, each with the id the app gave the row of the same rule.
fn rows(text: &str, mut ids: HashMap<String, VecDeque<String>>) -> Vec<RuleEntry> {
    let read = |raw: &str| -> Option<RuleEntry> {
        let raw = raw.trim();
        let (line, enabled) = match raw.strip_prefix(DISABLED_MARKER) {
            Some(rest) => (rest, false),
            None => (raw, true),
        };
        let mut entry = row(line)?;
        let held = ids.get_mut(&key(&entry));
        entry.id = held.and_then(VecDeque::pop_front);
        entry.enabled = enabled;
        Some(entry)
    };
    text.lines().filter_map(read).collect()
}

/// A rule list is known by its address, any other rule by what it says.
fn key(entry: &RuleEntry) -> String {
    if entry.kind == "RULE-SET" {
        entry.value.clone()
    } else {
        entry.composed()
    }
}

impl AppRules {
    /// `None` when a row is not a rule the other clients can hold, or the list is past their limits.
    fn parsed(&self) -> Option<RulesText> {
        let lines: Option<Vec<String>> = self.list.iter().map(RuleEntry::line).collect();
        RulesText::parse(&lines?.join("\n"))
    }

    /// The list as text, to compare two of them.
    pub(super) fn text(&self) -> Option<String> {
        self.parsed().map(|parsed| parsed.text())
    }

    pub(super) fn items(&self, base: Option<&Base>) -> Option<Vec<Item>> {
        self.parsed().map(|parsed| parsed.items(base))
    }

    /// The row a live record would put in, when the app takes its type.
    fn incoming(&self, record: &Record) -> Option<RuleEntry> {
        if record.deleted || !readable(record) {
            return None;
        }
        let mut entry = row(text(record, "line")?)?;
        entry.enabled = record.payload.get("enabled").and_then(Value::as_bool) != Some(false);
        self.kinds.contains(&entry.kind).then_some(entry)
    }

    pub(super) fn to_check(&self, records: &[&Record]) -> Vec<(String, RuleEntry)> {
        let Some(held) = self.parsed() else {
            return Vec::new();
        };
        records
            .iter()
            .filter(|record| held.changes(record))
            .filter_map(|record| Some((record.id.clone(), self.incoming(record)?)))
            .collect()
    }

    /// The list with `records` applied, without those of a type the app does not take and the `refused` ones.
    /// When that is past the limits, the rules this device does not have yet are left out too.
    pub(super) fn plan(
        &self,
        records: &[&Record],
        base: Option<&Base>,
        refused: &BTreeSet<String>,
    ) -> Plan {
        let mut plan = Plan::default();
        let Some(held) = self.parsed() else {
            return plan;
        };
        let before = held.text();
        let has: BTreeSet<String> = held.items(base).iter().map(Item::id).collect();
        let taken: Vec<&Record> = records
            .iter()
            .copied()
            .filter(|r| r.deleted || self.incoming(r).is_some() && !refused.contains(&r.id))
            .collect();
        let live = records.iter().filter(|r| !r.deleted);
        let dropped = live.filter(|r| !taken.iter().any(|taken| taken.id == r.id));
        plan.left_out = dropped.map(|r| r.id.clone()).collect();
        let merge = |records: &[&Record]| -> Option<String> {
            let merged = self.parsed()?.merged(records, base).text();
            RulesText::parse(&merged).map(|_| merged)
        };
        let after = merge(&taken).or_else(|| {
            let (old, new): (Vec<&Record>, Vec<&Record>) = taken
                .iter()
                .copied()
                .partition(|r| r.deleted || has.contains(&r.id));
            plan.left_out.extend(new.iter().map(|r| r.id.clone()));
            merge(&old)
        });
        match after {
            Some(after) if after == before => {}
            Some(after) => {
                plan.write = self.rewritten(&after);
                plan.failed = plan.write.is_none();
            }
            None => plan.failed = true,
        }
        if plan.failed {
            let live = records.iter().filter(|r| !r.deleted);
            plan.left_out = live.map(|r| r.id.clone()).collect();
        }
        plan
    }

    /// `after` as rows carrying the app's ids, with the text they read back as.
    fn rewritten(&self, after: &str) -> Option<(Vec<RuleEntry>, String)> {
        let mut ids: HashMap<String, VecDeque<String>> = HashMap::new();
        for entry in &self.list {
            let named = entry.line().and_then(|line| {
                let line = line.strip_prefix(DISABLED_MARKER).unwrap_or(&line);
                Some((key(&row(line)?), entry.id.clone()?))
            });
            if let Some((key, id)) = named {
                ids.entry(key).or_default().push_back(id);
            }
        }
        let list = rows(after, ids);
        // As it reads back from the app.
        let stored = AppRules {
            kinds: Vec::new(),
            list: list.clone(),
        };
        stored.text().map(|text| (list, text))
    }
}
