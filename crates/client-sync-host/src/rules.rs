//! "我的规则" as records: one per rule line, a rule list by its address. Comments and blank lines are this device's
//! own and stay where they are.

use std::collections::{BTreeMap, BTreeSet};

use client_sync::{assign_order, kind, record_id, Base, Record, ORDER_FIELD};
use serde_json::Value;

use crate::mapping::Item;

struct Line {
    /// The natural key: a rule list's address, else the engine's line.
    key: String,
    /// The line as written, without surrounding space.
    text: String,
    /// The comments and blank lines above it.
    before: Vec<String>,
}

impl Line {
    fn id(&self) -> String {
        record_id(kind::RULE, &[&self.key])
    }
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

/// The line of a record, only when it is the rule the record says it is.
fn line_of(record: &Record) -> Option<(String, String)> {
    let text = record.payload.get("line")?.as_str()?.trim();
    if text.lines().count() != 1 {
        return None;
    }
    let key = key_of(text)?;
    (record_id(kind::RULE, &[&key]) == record.id).then(|| (key, text.to_string()))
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
        let mut seen = BTreeSet::new();
        let mut lines = Vec::new();
        let mut before = Vec::new();
        for raw in text.lines() {
            match key_of(raw.trim()).filter(|key| seen.insert(key.clone())) {
                Some(key) => lines.push(Line {
                    key,
                    text: raw.trim().to_string(),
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

    /// The list with these rule records applied: added, replaced, removed and put in order. A record that is not a
    /// rule this version reads changes nothing.
    pub fn merged(self, records: &[&Record], base: Option<&Base>) -> RulesText {
        let mut incoming: BTreeMap<&str, &Record> =
            records.iter().map(|r| (r.id.as_str(), *r)).collect();
        let mut removed = BTreeSet::new();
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
            if let Some((_, text)) = record.and_then(line_of) {
                line.text = text;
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
            let Some((key, text)) = line_of(record) else {
                continue;
            };
            placed.push(Placed {
                at: (
                    position(record).unwrap_or(u64::MAX),
                    record.id.clone(),
                    false,
                ),
                line: Line {
                    key,
                    text,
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
        merged.drop_copies(&removed);
        merged
    }

    /// A second copy of a removed rule, kept among the comments, would bring it back.
    fn drop_copies(&mut self, removed: &BTreeSet<String>) {
        let kept = |raw: &String| !key_of(raw.trim()).is_some_and(|key| removed.contains(&key));
        for line in &mut self.lines {
            line.before.retain(kept);
        }
        self.after.retain(kept);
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
            .map(|(line, position)| Item::rule(&line.key, &line.text, position))
            .collect()
    }

    pub fn text(&self) -> String {
        let lines = self
            .lines
            .iter()
            .flat_map(|line| line.before.iter().chain([&line.text]));
        let mut out = String::new();
        for line in lines.chain(&self.after) {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}
