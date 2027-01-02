//! "我的规则" as records: one per rule line, a rule list by its address. Comments and blank lines are this device's
//! own and stay where they are, except a comment that is a switched-off rule ([`DISABLED_MARKER`]): that is a
//! record with `enabled: false`, synced like any rule.

use std::collections::{BTreeMap, BTreeSet};

use client_sync::{assign_order, kind, record_id, Base, Record, ORDER_FIELD};
use serde_json::Value;

use crate::mapping::Item;

/// Starts a line holding a switched-off rule. It is a comment to the engine and to the editors, so the rule is
/// never applied; any other comment stays this device's own.
pub const DISABLED_MARKER: &str = "#~";

/// The payload field of a rule record: `false` when the rule is switched off, else left out (`true` means the
/// same).
pub(crate) const ENABLED_FIELD: &str = "enabled";

struct Line {
    /// The natural key: a rule list's address, else the engine's line.
    key: String,
    /// The rule as written, without surrounding space and the marker.
    text: String,
    disabled: bool,
    /// The comments and blank lines above it.
    before: Vec<String>,
}

impl Line {
    fn id(&self) -> String {
        record_id(kind::RULE, &[&self.key])
    }

    fn written(&self) -> String {
        if self.disabled {
            marked(&self.text)
        } else {
            self.text.clone()
        }
    }
}

fn marked(text: &str) -> String {
    format!("{DISABLED_MARKER} {text}")
}

/// The rule a line of the text holds, switched off or not: its key, its text and whether it is off.
fn read_line(raw: &str) -> Option<(String, &str, bool)> {
    let raw = raw.trim();
    let (text, disabled) = match raw.strip_prefix(DISABLED_MARKER) {
        Some(rest) => (rest.trim(), true),
        None => (raw, false),
    };
    Some((key_of(text)?, text, disabled))
}

pub struct RulesText {
    lines: Vec<Line>,
    after: Vec<String>,
}

/// The natural key of one line; `None` for a comment, a blank line or what is not one rule.
fn key_of(text: &str) -> Option<String> {
    let parsed = desktop_dns::rules::parse(text).ok()?;
    let [engine] = parsed.as_slice() else {
        return None;
    };
    match engine.strip_prefix("RULE-SET,") {
        Some(rest) => rest.split(',').next().map(str::to_string),
        None => Some(engine.clone()),
    }
}

/// The position the local list reflects for this rule.
fn held_position(base: Option<&Base>, id: &str) -> Option<u64> {
    base.and_then(|base| base.get(id))
        .filter(|record| !record.deleted)
        .and_then(position)
}

fn position(record: &Record) -> Option<u64> {
    record.payload.get(ORDER_FIELD).and_then(Value::as_u64)
}

/// The line of a record and whether it is switched off, only when it is the rule the record says it is.
fn line_of(record: &Record) -> Option<(String, String, bool)> {
    let disabled = match record.payload.get(ENABLED_FIELD) {
        None | Some(Value::Bool(true)) => false,
        Some(Value::Bool(false)) => true,
        Some(_) => return None,
    };
    let text = record.payload.get("line")?.as_str()?.trim();
    if text.lines().count() != 1 {
        return None;
    }
    let key = key_of(text)?;
    (record_id(kind::RULE, &[&key]) == record.id).then(|| (key, text.to_string(), disabled))
}

/// Whether this version reads the rule of a live record. One it does not changes nothing ([`RulesText::merged`]).
pub fn readable(record: &Record) -> bool {
    line_of(record).is_some()
}

/// A line to write and where it sorts: (position, identifier, unplaced).
struct Placed {
    at: (u64, String, bool),
    line: Line,
}

impl RulesText {
    /// `None` when the text is not a valid rule list.
    pub fn parse(text: &str) -> Option<Self> {
        desktop_dns::rules::parse(text).ok()?;
        // A rule that is on anywhere in the text is on: a switched-off copy of it is then only a comment.
        let on: BTreeSet<String> = text.lines().filter_map(|raw| key_of(raw.trim())).collect();
        let mut seen = BTreeSet::new();
        let mut lines = Vec::new();
        let mut before = Vec::new();
        for raw in text.lines() {
            let rule = read_line(raw)
                .filter(|(key, _, disabled)| !(*disabled && on.contains(key)))
                .filter(|(key, ..)| seen.insert(key.clone()));
            match rule {
                Some((key, text, disabled)) => lines.push(Line {
                    key,
                    text: text.to_string(),
                    disabled,
                    before: std::mem::take(&mut before),
                }),
                None => before.push(raw.to_string()),
            }
        }
        Some(RulesText {
            lines,
            after: before,
        })
    }

    /// The list with these rule records applied: added, replaced, switched off or on, removed and put in order. A
    /// record that is not a rule this version reads changes nothing.
    pub fn merged(self, records: &[&Record], base: Option<&Base>) -> RulesText {
        let mut incoming: BTreeMap<&str, &Record> =
            records.iter().map(|r| (r.id.as_str(), *r)).collect();
        let mut removed = BTreeSet::new();
        let mut switched_off = BTreeSet::new();
        let mut placed = Vec::new();
        let mut comments = Vec::new();
        let mut previous = (0, String::new());
        for mut line in self.lines {
            let id = line.id();
            let record = incoming.remove(id.as_str());
            if record.is_some_and(|r| r.deleted) {
                comments.append(&mut line.before);
                removed.insert(line.key);
                continue;
            }
            let mut held = held_position(base, &id);
            if let Some((_, text, disabled)) = record.and_then(line_of) {
                line.text = text;
                line.disabled = disabled;
                if disabled {
                    switched_off.insert(line.key.clone());
                }
                held = record.and_then(position).or(held);
            }
            if let Some(position) = held {
                previous = (position, id);
            }
            comments.append(&mut line.before);
            line.before = std::mem::take(&mut comments);
            placed.push(Placed {
                at: (previous.0, previous.1.clone(), held.is_none()),
                line,
            });
        }
        for record in incoming.into_values().filter(|r| !r.deleted) {
            let Some((key, text, disabled)) = line_of(record) else {
                continue;
            };
            if disabled {
                switched_off.insert(key.clone());
            }
            placed.push(Placed {
                at: (
                    position(record).unwrap_or(u64::MAX),
                    record.id.clone(),
                    false,
                ),
                line: Line {
                    key,
                    text,
                    disabled,
                    before: Vec::new(),
                },
            });
        }
        // Stable: rules without a position stay behind the one they followed.
        placed.sort_by(|a, b| a.at.cmp(&b.at));
        let mut after = comments;
        after.extend(self.after);
        let mut merged = RulesText {
            lines: placed.into_iter().map(|placed| placed.line).collect(),
            after,
        };
        merged.settle_copies(&removed, &switched_off);
        merged
    }

    /// Second copies kept among the comments would bring a removed rule back, apply a switched-off one, or be read
    /// in its place: those of a removed rule go, those of a switched-off rule become plain comments, so that the
    /// record's own line is the only marked one.
    fn settle_copies(&mut self, removed: &BTreeSet<String>, switched_off: &BTreeSet<String>) {
        let settle = |raw: &mut String| match read_line(raw) {
            Some((key, ..)) if removed.contains(&key) => false,
            Some((key, text, _)) if switched_off.contains(&key) => {
                *raw = format!("# {text}");
                true
            }
            _ => true,
        };
        for line in &mut self.lines {
            line.before.retain_mut(settle);
        }
        self.after.retain_mut(settle);
    }

    /// Whether applying `record` would put a rule in effect that the list does not have in effect as written: a new
    /// one, a changed one or one switched on. Only these can make the engine refuse the list.
    pub fn adds(&self, record: &Record) -> bool {
        let Some((key, text, false)) = line_of(record).filter(|_| !record.deleted) else {
            return false;
        };
        let held = |line: &Line| !line.disabled && line.key == key && line.text == text;
        !self.lines.iter().any(held)
    }

    /// Whether applying `record` would change a rule of the list, its position aside.
    pub fn changes(&self, record: &Record) -> bool {
        if record.deleted {
            return self.lines.iter().any(|line| line.id() == record.id);
        }
        let Some((key, text, disabled)) = line_of(record) else {
            return false;
        };
        let held = |line: &Line| line.disabled == disabled && line.key == key && line.text == text;
        !self.lines.iter().any(held)
    }

    /// The rules as items. `base` gives the positions they held, so that only moved rules get new ones.
    pub fn items(&self, base: Option<&Base>) -> Vec<Item> {
        let ids: Vec<String> = self.lines.iter().map(|line| line.id()).collect();
        let held: Vec<(&str, Option<u64>)> = ids
            .iter()
            .map(|id| (id.as_str(), held_position(base, id)))
            .collect();
        self.lines
            .iter()
            .zip(assign_order(&held))
            .map(|(line, position)| Item::rule(&line.key, &line.text, position, line.disabled))
            .collect()
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut push = |line: &str| {
            out.push_str(line);
            out.push('\n');
        };
        for line in &self.lines {
            line.before.iter().for_each(|comment| push(comment));
            push(&line.written());
        }
        self.after.iter().for_each(|comment| push(comment));
        out
    }
}

#[cfg(test)]
mod tests;
