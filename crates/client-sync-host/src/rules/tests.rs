use client_sync::{
    diff, join, merge_and_diff, Base, Changes, Clock, DiffOutcome, Document, LocalSet, Record,
};
use serde_json::json;

use super::*;
use crate::mapping::{managed, Snapshot};

const TEXT: &str = "# mine\nDOMAIN,a.test,DIRECT\n#~ DOMAIN,ads.test,REJECT\n# DOMAIN,note.test,REJECT\nDOMAIN,b.test,PROXY\n";

fn snapshot(text: &str, base: Option<&Base>) -> Snapshot {
    let mut snapshot = Snapshot::default();
    for item in RulesText::parse(text).unwrap().items(base) {
        snapshot.add(item);
    }
    snapshot
}

fn local(text: &str, base: Option<&Base>) -> LocalSet {
    snapshot(text, base).into_local_set()
}

/// One device: what it wrote so far.
struct Device {
    base: Base,
    replica: Document,
    clock: Clock,
}

impl Device {
    fn new() -> Self {
        Device::named("desktop")
    }

    fn named(name: &str) -> Self {
        Device {
            base: Base::new(),
            replica: Document::new(),
            clock: Clock::new(name),
        }
    }

    /// Joins with the text and another device's file, then applies; answers the text after that.
    fn join(&mut self, text: &str, other: &Document, now: u64) -> String {
        let found = join(
            &local(text, None),
            &mut self.replica,
            std::slice::from_ref(other),
            &managed(),
            &mut self.clock,
            now,
        );
        self.apply(text, found, Base::new())
    }

    /// A sync round with another device's file; answers the text after it.
    fn sync(&mut self, text: &str, other: &Document, now: u64) -> String {
        let outcome = merge_and_diff(
            &local(text, Some(&self.base)),
            &self.base,
            &mut self.replica,
            std::slice::from_ref(other),
            &managed(),
            &mut self.clock,
            now,
        );
        let DiffOutcome::Changes(found) = outcome else {
            panic!("nothing here deletes enough to ask");
        };
        let base = self.base.clone();
        self.apply(text, found, base)
    }

    fn apply(&mut self, text: &str, found: Changes, mut base: Base) -> String {
        found.apply_to(&mut self.replica);
        base.record_local(&found, &managed());
        let records: Vec<&Record> = found.to_apply(&self.replica).collect();
        let parsed = RulesText::parse(text).unwrap();
        let text = parsed.merged(&records, Some(&base)).text();
        let reflected = snapshot(&text, Some(&base)).reflected(&records);
        self.base = base.next(&self.replica, &reflected, &managed());
        text
    }

    /// Records the text; answers how many records it wrote and how many it deleted.
    fn record(&mut self, text: &str, now: u64) -> (usize, usize) {
        let set = local(text, Some(&self.base));
        let outcome = diff(
            &set,
            &self.base,
            &self.replica,
            &managed(),
            &mut self.clock,
            now,
        );
        let DiffOutcome::Changes(changes) = outcome else {
            panic!("nothing here deletes enough to ask");
        };
        changes.apply_to(&mut self.replica);
        self.base.record_local(&changes, &managed());
        (changes.upserts.len(), changes.tombstones.len())
    }

    fn rule(&self, value: &str) -> Record {
        let holds = |record: &&Record| {
            let line = record.payload.get("line").and_then(|line| line.as_str());
            line.is_some_and(|line| line.contains(value))
        };
        self.replica.records().find(holds).unwrap().clone()
    }
}

fn merged(text: &str, records: &[&Record]) -> String {
    RulesText::parse(text).unwrap().merged(records, None).text()
}

#[test]
fn a_marked_comment_is_a_switched_off_rule() {
    let mut device = Device::new();
    assert_eq!(device.record(TEXT, 1), (3, 0));
    let off = device.rule("ads.test");
    assert_eq!(off.payload["line"], json!("DOMAIN,ads.test,REJECT"));
    assert_eq!(off.payload["enabled"], json!(false));
    assert!(device.rule("a.test").payload.get("enabled").is_none());
    let order = |value: &str| device.rule(value).payload["order"].as_u64().unwrap();
    assert!(order("a.test") < order("ads.test") && order("ads.test") < order("b.test"));
    // The engine never sees it.
    assert_eq!(desktop_dns::rules::parse(TEXT).unwrap().len(), 2);
    assert_eq!(RulesText::parse(TEXT).unwrap().text(), TEXT);
}

#[test]
fn switching_a_rule_by_hand_changes_it_and_deletes_nothing() {
    let mut device = Device::new();
    device.record(TEXT, 1);
    let position = device.rule("ads.test").payload["order"].clone();

    let on = TEXT.replace("#~ ", "");
    assert_eq!(device.record(&on, 2), (1, 0));
    assert!(device.rule("ads.test").payload.get("enabled").is_none());
    assert_eq!(device.rule("ads.test").payload["order"], position);

    assert_eq!(device.record(TEXT, 3), (1, 0));
    assert_eq!(device.rule("ads.test").payload["enabled"], json!(false));
    assert_eq!(device.rule("ads.test").payload["order"], position);
    // Saved again as it is: nothing to write.
    assert_eq!(device.record(TEXT, 4), (0, 0));
}

#[test]
fn records_switch_rules_in_place() {
    let mut device = Device::new();
    device.record(TEXT, 1);
    let off = device.rule("ads.test");
    assert_eq!(merged(TEXT, &[&off]), TEXT);
    assert_eq!(
        merged(&TEXT.replace("#~ ", ""), &[&off]),
        TEXT,
        "switched off elsewhere"
    );
    let mut on = off.clone();
    on.payload.as_object_mut().unwrap().remove("enabled");
    assert_eq!(merged(TEXT, &[&on]), TEXT.replace("#~ ", ""));
    // A device that does not have it gets it switched off, at its place.
    let all: Vec<&Record> = device.replica.records().collect();
    assert_eq!(
        merged("", &all),
        "DOMAIN,a.test,DIRECT\n#~ DOMAIN,ads.test,REJECT\nDOMAIN,b.test,PROXY\n"
    );
    // A value this version does not read changes nothing.
    let mut unknown = off;
    unknown.payload["enabled"] = json!("no");
    let text = "DOMAIN,ads.test,REJECT\n";
    assert_eq!(merged(text, &[&unknown]), text);
}

#[test]
fn copies_never_apply_a_switched_off_rule_or_bring_a_removed_one_back() {
    let mut device = Device::new();
    // A rule that is on anywhere is on.
    let both = "#~ DOMAIN,ads.test,REJECT\nDOMAIN,ads.test,REJECT\n";
    assert_eq!(device.record(both, 1), (1, 0));
    assert!(device.rule("ads.test").payload.get("enabled").is_none());

    let mut record = device.rule("ads.test");
    record.payload["enabled"] = json!(false);
    let twice = "DOMAIN,ads.test,REJECT\nDOMAIN,ads.test,REJECT\n";
    let off = merged(twice, &[&record]);
    assert_eq!(off, "#~ DOMAIN,ads.test,REJECT\n# DOMAIN,ads.test,REJECT\n");
    assert!(desktop_dns::rules::parse(&off).unwrap().is_empty());

    record.deleted = true;
    record.payload = serde_json::Value::Null;
    assert_eq!(merged(&off, &[&record]), "# DOMAIN,ads.test,REJECT\n");
}

/// A switch-off from another device, met by an older hidden copy of the same rule above the visible line.
fn switched_off_elsewhere(other_text: &str, text: &str, expected: &str) {
    let mut a = Device::named("a");
    a.record(other_text, 1);
    let mut b = Device::named("b");
    assert_eq!(b.join(text, &a.replica, 2), text);
    let position = b.rule(other_text.lines().last().unwrap()).payload["order"].clone();
    let off = other_text.lines().last().unwrap();
    a.record(&other_text.replace(off, &format!("#~ {off}")), 3);

    let applied = b.sync(text, &a.replica, 4);
    assert_eq!(applied, expected);
    assert_eq!(b.record(&applied, 5), (0, 0));
    assert_eq!(b.rule(off).payload["order"], position);
    assert_eq!(b.rule(off).payload["line"], json!(off));
}

#[test]
fn a_remote_switch_off_keeps_the_rules_place() {
    switched_off_elsewhere(
        "DOMAIN,b.a.test,DIRECT\nDOMAIN-SUFFIX,a.test,REJECT\n",
        "#~ DOMAIN-SUFFIX,a.test,REJECT\nDOMAIN,b.a.test,DIRECT\nDOMAIN-SUFFIX,a.test,REJECT\n",
        "# DOMAIN-SUFFIX,a.test,REJECT\nDOMAIN,b.a.test,DIRECT\n#~ DOMAIN-SUFFIX,a.test,REJECT\n",
    );
}

#[test]
fn a_remote_switch_off_keeps_a_lists_policy() {
    switched_off_elsewhere(
        "RULE-SET,https://lists.test/u,REJECT\n",
        "#~ RULE-SET,https://lists.test/u,DIRECT\nRULE-SET,https://lists.test/u,REJECT\n",
        "# RULE-SET,https://lists.test/u,DIRECT\n#~ RULE-SET,https://lists.test/u,REJECT\n",
    );
}

#[test]
fn a_joining_device_does_not_switch_a_synced_rule_off() {
    const ON: &str = "DOMAIN,ads.test,REJECT\n";
    let mut a = Device::named("a");
    a.record(ON, 1);
    // First written, as also by a version that did not sync the field: it is not listed in `fields`.
    let first = a.rule("ads.test");
    assert!(!first.known.contains("enabled"));
    // Switched off and on again: listed.
    a.record(&format!("#~ {ON}"), 2);
    a.record(ON, 3);
    let toggled = a.rule("ads.test");
    assert!(toggled.known.contains("enabled"));
    for record in [first, toggled] {
        let mut file = Document::new();
        file.insert(record);
        let mut b = Device::named("b");
        let applied = b.join(&format!("#~ {ON}"), &file, 4);
        assert_eq!(applied, ON);
        assert!(b.rule("ads.test").payload.get("enabled").is_none());
        assert_eq!(b.record(&applied, 5), (0, 0));
    }
}

#[test]
fn enabled_true_is_the_same_as_left_out() {
    const ON: &str = "DOMAIN,ads.test,REJECT\n";
    let mut a = Device::named("a");
    a.record(ON, 1);
    let mut record = a.rule("ads.test");
    record.payload["enabled"] = json!(true);
    let mut file = Document::new();
    file.insert(record);
    let mut b = Device::named("b");
    let applied = b.join(&format!("#~ {ON}"), &file, 2);
    assert_eq!(applied, ON);
    assert_eq!(b.record(&applied, 3), (0, 0));
}
