//! Applies synced rules without those this device's engine refuses: a rule whose value it does not read, and,
//! when the merged list is refused as a whole (too many rules or rule lists), the ones that make it so. What is
//! left out is not in the file, so it does not read back as applied and is offered again by every round.

use std::collections::BTreeSet;

use client_sync::{Base, Record, ORDER_FIELD};
use client_sync_host::mapping::text;
use client_sync_host::rules::{readable, RulesText};
use config_core::routing::parse_rule_line;
use desktop_dns::rules::{MAX_RULES, MAX_RULE_SETS};
use serde_json::Value;

use super::super::{engine, mesh, Backend, LogLevel};
use super::snapshot;

/// The longest rule list address the engine takes (its `RuleSetConfig::remote`).
const MAX_RULE_SET_URL: usize = 2048;

/// The order rules are tried in: theirs, so that devices with the same limits leave out the same ones.
fn position(record: &Record) -> (u64, &str) {
    let order = record.payload.get(ORDER_FIELD).and_then(Value::as_u64);
    (order.unwrap_or(u64::MAX), &record.id)
}

/// The address an engine line downloads its rule list from.
fn rule_set_url(line: &str) -> Option<&str> {
    line.strip_prefix("RULE-SET,")?.split(',').next()
}

/// The engine line of a record's rule.
fn engine_line(record: &Record) -> Option<String> {
    desktop_dns::rules::parse(text(record, "line")?).ok()?.pop()
}

/// Whether the engine reads the rule of a record. Saving a list does not check values; starting the engine does.
fn engine_reads(record: &&Record) -> bool {
    engine_line(record).is_some_and(|line| {
        parse_rule_line(&line).is_ok()
            && rule_set_url(&line).is_none_or(|url| url.len() <= MAX_RULE_SET_URL)
    })
}

/// Splits `added`, which is in position order, into what stays within the limits on rules and rule lists on top of
/// `text` and what does not. Counted here, so that a list far over them is not searched by asking the engine.
fn fitting<'a>(text: &str, added: Vec<&'a Record>) -> (Vec<&'a Record>, Vec<&'a Record>) {
    let Ok(held) = desktop_dns::rules::parse(text) else {
        return (added, Vec::new());
    };
    let mut count = held.len();
    // What a rule is known by: a rule list's address, else its line.
    let key = |line: &str| rule_set_url(line).unwrap_or(line).to_string();
    let mut keys: BTreeSet<String> = held.iter().map(|line| key(line)).collect();
    let lists = held.iter().filter_map(|line| rule_set_url(line));
    let mut urls: BTreeSet<String> = lists.map(str::to_string).collect();
    added.into_iter().partition(|record| {
        let Some(line) = engine_line(record) else {
            return true;
        };
        // One that replaces a rule in effect takes no room.
        if keys.contains(&key(&line)) {
            return true;
        }
        let url = rule_set_url(&line);
        if count >= MAX_RULES || (url.is_some() && urls.len() >= MAX_RULE_SETS) {
            return false;
        }
        count += 1;
        keys.insert(key(&line));
        urls.extend(url.map(str::to_string));
        true
    })
}

/// Adds to `accepted` each of `candidates` that `takes` allows on top of it, halving a refused group until the
/// refused ones are alone; those go to `refused`.
fn accept<'a>(
    takes: &impl Fn(&[&'a Record]) -> bool,
    accepted: &mut Vec<&'a Record>,
    candidates: &[&'a Record],
    refused: &mut Vec<String>,
) {
    if candidates.is_empty() {
        return;
    }
    let before = accepted.len();
    accepted.extend_from_slice(candidates);
    if takes(accepted) {
        return;
    }
    accepted.truncate(before);
    if let [one] = candidates {
        refused.push(one.id.clone());
        return;
    }
    let (first, second) = candidates.split_at(candidates.len() / 2);
    accept(takes, accepted, first, refused);
    accept(takes, accepted, second, refused);
}

impl Backend {
    /// Writes the rules with `records` applied, without those this device does not take, which are noted as
    /// rejected. False when the file does not hold that afterwards.
    pub(super) fn apply_rules(&mut self, records: &[&Record], base: Option<&Base>) -> bool {
        if records.is_empty() {
            return true;
        }
        // A damaged file is left as it is.
        let Some(held) = self.saved_rules() else {
            return false;
        };
        let unread = records.iter().filter(|r| !r.deleted && !readable(r));
        let unread = unread.map(|r| r.id.clone());
        self.sync_apply.rejected.extend(unread);
        let before = held.text();
        let Some(after) = self.taken_rules(&before, records, base) else {
            return false;
        };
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

    /// The text to write: `before` with as many of `records` as this device takes. `None` when the list is refused
    /// even without the rules they add: then no rule can be told apart as the cause.
    fn taken_rules(
        &mut self,
        before: &str,
        records: &[&Record],
        base: Option<&Base>,
    ) -> Option<String> {
        let held = RulesText::parse(before)?;
        // Removals, switching off and moves go first: they are never what the engine refuses.
        let (added, mut accepted): (Vec<&Record>, Vec<&Record>) =
            records.iter().copied().partition(|r| held.adds(r));
        let (mut added, unread): (Vec<&Record>, Vec<&Record>) =
            added.into_iter().partition(engine_reads);
        let mut refused: Vec<String> = unread.iter().map(|record| record.id.clone()).collect();
        let merged = |set: &[&Record]| {
            let held = RulesText::parse(before);
            held.map_or_else(|| before.to_string(), |held| held.merged(set, base).text())
        };
        added.sort_by(|a, b| position(a).cmp(&position(b)));
        let (added, over) = fitting(&merged(&accepted), added);
        refused.extend(over.iter().map(|record| record.id.clone()));
        let all = merged(&[accepted.as_slice(), added.as_slice()].concat());
        let after = if all == before || self.engine_takes(&all) {
            Some(all)
        } else if self.engine_takes(&merged(&accepted)) {
            let takes = |set: &[&Record]| self.engine_takes(&merged(set));
            accept(&takes, &mut accepted, &added, &mut refused);
            Some(merged(&accepted))
        } else {
            refused.extend(added.iter().map(|record| record.id.clone()));
            None
        };
        if !refused.is_empty() {
            self.log(LogLevel::Error, "some synced rules were refused");
            self.sync_apply.rejected.extend(refused);
        }
        after
    }

    /// Whether saving `text` as the user's rules would be accepted. Without a profile it is checked against direct
    /// egress, so that a rule the engine refuses is not kept until a subscription arrives and then stops it.
    fn engine_takes(&self, text: &str) -> bool {
        if text.len() > desktop_dns::rules::MAX_TEXT_BYTES {
            return false;
        }
        let Ok(lines) = desktop_dns::rules::parse(text) else {
            return false;
        };
        let envelope = if self.envelope_with_rules(&[]).is_ok() {
            self.envelope_with_rules(&lines)
        } else {
            desktop_dns::rules::apply(&engine::direct_envelope(), &lines)
        };
        envelope
            .and_then(|envelope| self.shaped_rules_envelope(&envelope))
            .and_then(|envelope| mesh::check_envelope(&envelope, |error| error))
            .is_ok()
    }
}
