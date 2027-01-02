use std::collections::BTreeSet;

use serde_json::json;

use super::*;
use crate::record_id;

fn source(url: &str, name: &str) -> LocalRecord {
    LocalRecord::new(kind::SOURCE, &[url], json!({ "url": url, "name": name }))
}

fn source_id(url: &str) -> String {
    record_id(kind::SOURCE, &[url])
}

fn setting(name: &str, value: u32) -> LocalRecord {
    LocalRecord::new(kind::SETTING, &[name], json!({ "value": value }))
}

fn managed() -> Managed {
    Managed::new().kind(kind::SOURCE, &["url", "name"])
}

fn sources(count: usize) -> Vec<LocalRecord> {
    (0..count).map(|n| source(&format!("u{n}"), "n")).collect()
}

fn changes(outcome: DiffOutcome) -> Changes {
    match outcome {
        DiffOutcome::Changes(changes) => changes,
        DiffOutcome::NeedsConfirmation(_) => panic!("asked for confirmation"),
    }
}

/// One device's persisted state.
struct Device {
    replica: Document,
    base: Base,
    clock: Clock,
    managed: Managed,
}

impl Device {
    /// A device that has joined with nothing: what it adds from now on is a change of the user's.
    fn new(name: &str, managed: Managed) -> Self {
        let mut device = Device {
            replica: Document::new(),
            base: Base::new(),
            clock: Clock::new(name),
            managed,
        };
        device.edit(Vec::new(), 0);
        device
    }

    fn compare(&mut self, local: Vec<LocalRecord>, now: u64) -> DiffOutcome {
        diff(
            &LocalSet::new(local),
            &self.base,
            &self.replica,
            &self.managed,
            &mut self.clock,
            now,
        )
    }

    /// First join with the other devices' replicas, persisted.
    fn join(&mut self, local: Vec<LocalRecord>, others: &[&Device], now: u64) -> Changes {
        let remote: Vec<Document> = others.iter().map(|d| d.replica.clone()).collect();
        let found = join(
            &LocalSet::new(local),
            &mut self.replica,
            &remote,
            &self.managed,
            &mut self.clock,
            now,
        );
        found.apply_to(&mut self.replica);
        self.base.record_local(&found, &self.managed);
        found
    }

    /// Diffs and persists.
    fn edit(&mut self, local: Vec<LocalRecord>, now: u64) -> Changes {
        let found = changes(self.compare(local, now));
        found.apply_to(&mut self.replica);
        self.base.record_local(&found, &self.managed);
        found
    }

    /// Merges another device's replica, compares again and persists; nothing is applied yet.
    fn merge(&mut self, local: Vec<LocalRecord>, other: &Device, now: u64) -> Changes {
        let found = changes(merge_and_diff(
            &LocalSet::new(local),
            &self.base,
            &mut self.replica,
            std::slice::from_ref(&other.replica),
            &self.managed,
            &mut self.clock,
            now,
        ));
        found.apply_to(&mut self.replica);
        self.base.record_local(&found, &self.managed);
        found
    }

    /// Applies the replica, except the records listed as failed.
    fn apply(&mut self, failed: &[&str]) {
        let ids: BTreeSet<String> = self
            .replica
            .records()
            .map(|r| r.id.clone())
            .filter(|id| !failed.contains(&id.as_str()))
            .collect();
        self.base = self.base.next(&self.replica, &ids, &self.managed);
    }

    /// Takes in another device's replica, as after reading its file.
    fn receive(&mut self, other: &Device) {
        self.replica.merge(&other.replica);
    }

    /// The same state after a restart of the application.
    fn restart(&mut self) {
        let base = serde_json::to_vec(&self.base).unwrap();
        self.base = serde_json::from_slice(&base).unwrap();
        let replica = serde_json::to_vec(&self.replica).unwrap();
        self.replica = serde_json::from_slice(&replica).unwrap();
    }
}

/// A device that has added these records at time 10.
fn synced(local: Vec<LocalRecord>) -> Device {
    let mut device = Device::new("a", managed());
    device.edit(local, 10);
    device
}

#[test]
fn parking_is_not_filled_onto_a_newer_edit_of_another_device() {
    let node = |payload| LocalRecord::new(kind::NODE_EDIT, &["s", "n"], payload);
    let managed = || Managed::new().kind(kind::NODE_EDIT, &["server", PARKED_FIELD]);
    let mut first = Device::new("a", managed());
    first.edit(vec![node(json!({ "server": "a" }))], 10);
    let mut second = Device::new("b", managed());
    second.receive(&first);
    second.apply(&[]);
    let parked = node(json!({ "server": "a", PARKED_FIELD: true }));
    second.edit(vec![parked.clone()], 20);
    first.edit(vec![node(json!({ "server": "c" }))], 30);
    second.merge(vec![parked.clone()], &first, 40);
    let held = second.replica.get(parked.id()).unwrap();
    assert_eq!(held.payload, json!({ "server": "c" }));
}

#[test]
fn unchanged_records_are_not_restamped() {
    let mut a = synced(sources(2));
    assert!(a.edit(sources(2), 20).is_empty());
}

#[test]
fn additions_edits_deletions_and_re_additions() {
    let mut a = synced(sources(2));
    let found = a.edit(vec![source("u0", "renamed"), source("u2", "n")], 20);
    assert_eq!(found.upserts.len(), 2);
    assert_eq!(found.tombstones.len(), 1);
    assert_eq!(found.tombstones[0].payload, Value::Null);
    let gone = source_id("u1");
    assert!(a.replica.get(&gone).is_some_and(|r| r.deleted));

    a.edit(sources(3), 30);
    assert!(a.replica.get(&gone).is_some_and(|r| !r.deleted));
}

#[test]
fn on_first_join_nothing_is_deleted_remote_records_win_and_losses_are_listed() {
    let mut other = Device::new("b", managed());
    other.edit(vec![source("u0", "remote"), source("u1", "remote")], 10);
    other.edit(vec![source("u0", "remote")], 20);
    let mut a = Device::new("a", managed());
    let local = vec![
        source("u0", "local"),
        source("u1", "local"),
        source("u9", "local"),
    ];
    let found = a.join(local.clone(), &[&other], 500);
    assert!(found.tombstones.is_empty());
    assert_eq!(found.upserts.len(), 1);
    assert_eq!(found.lost_to_deletion, vec![source_id("u1")]);
    let kept = a.replica.get(&source_id("u0")).unwrap();
    assert_eq!(kept.payload["name"], "remote");

    // The application is killed while the question is open: it is asked again.
    a.restart();
    let asked = a.edit(local.clone(), 550);
    assert_eq!(asked.lost_to_deletion, vec![source_id("u1")]);
    assert!(asked.upserts.is_empty() && asked.tombstones.is_empty());

    // The user keeps the deleted item: it counts as added again.
    a.base
        .keep_lost(&a.replica, &asked.lost_to_deletion, &a.managed);
    let again = a.edit(local, 600);
    assert_eq!(again.upserts.len(), 1);
    assert_eq!(again.upserts[0].id, source_id("u1"));
}

#[test]
fn a_device_that_starts_managing_a_kind_is_asked_before_losing_an_item() {
    let plugin = LocalRecord::new(kind::PLUGIN, &["p"], json!({ "enabled": true }));
    let newer = managed().kind(kind::PLUGIN, &["enabled"]);
    let mut b = Device::new("b", newer.clone());
    let other = LocalRecord::new(kind::PLUGIN, &["q"], json!({ "enabled": true }));
    b.edit(vec![plugin.clone(), other.clone()], 10);
    b.edit(vec![other], 20);
    let mut a = synced(sources(1));
    a.receive(&b);
    a.apply(&[]);
    a.managed = newer;
    let mut local = sources(1);
    local.push(plugin.clone());
    let found = a.edit(local, 30);
    assert_eq!(found.lost_to_deletion, vec![plugin.id().to_string()]);
    // Removed locally instead: nothing is written and the question is gone.
    assert!(a.edit(sources(1), 40).is_empty());
}

#[test]
fn a_pending_update_of_one_field_is_not_reverted_by_an_edit_of_another() {
    let item = |name: &str, url: &str| {
        LocalRecord::new(kind::SOURCE, &["u0"], json!({ "name": name, "url": url }))
    };
    let mut a = synced(vec![item("n", "old")]);
    let mut b = Device::new("b", managed());
    b.receive(&a);
    b.apply(&[]);
    b.edit(vec![item("n", "new")], 20);
    a.receive(&b);
    let id = source_id("u0");
    a.apply(&[&id]);
    let renamed = a.edit(vec![item("mine", "old")], 30);
    assert_eq!(
        renamed.upserts[0].payload,
        json!({ "name": "mine", "url": "new" })
    );
    a.restart();
    assert!(a.edit(vec![item("mine", "old")], 40).is_empty());
    let again = a.edit(vec![item("other", "old")], 50);
    assert_eq!(again.upserts[0].payload["url"], "new");
}

#[test]
fn a_newly_managed_field_that_no_record_has_is_written() {
    let newer = Managed::new().kind(kind::SOURCE, &["url", "name", "interval"]);
    let with = LocalRecord::new(
        kind::SOURCE,
        &["u0"],
        json!({ "url": "u0", "name": "n", "interval": 6 }),
    );
    let mut a = synced(vec![source("u0", "n")]);
    a.managed = newer;
    // Not before the other devices' files are merged, and never as a change made now.
    assert!(a.edit(vec![with.clone()], 20).is_empty());
    let other = Device::new("c", managed());
    let found = a.merge(vec![with.clone()], &other, 30);
    assert_eq!(found.upserts[0].payload["interval"], 6);
    assert_eq!(found.upserts[0].clock.ms, 10);
    assert!(a.edit(vec![with], 40).is_empty());
}

#[test]
fn a_change_the_replica_already_holds_advances_the_base() {
    let mut a = synced(vec![source("u0", "old"), source("u1", "n")]);
    let mut b = Device::new("b", managed());
    b.receive(&a);
    b.apply(&[]);
    b.edit(vec![source("u0", "new")], 20);
    a.receive(&b);
    // Applied, then killed before the base was saved.
    assert!(a.edit(vec![source("u0", "new")], 30).is_empty());
    // Setting the old name again, and adding the deleted item again, are changes of the user's.
    let found = a.edit(vec![source("u0", "old"), source("u1", "n")], 40);
    assert_eq!(found.upserts.len(), 2);
    assert!(found.tombstones.is_empty());
    assert!(a.replica.records().all(|r| !r.deleted));
}

#[test]
fn a_base_saved_after_the_replica_may_be_lost() {
    let mut a = synced(vec![source("u0", "old")]);
    let local = vec![source("u0", "new"), source("u1", "n")];
    // Only the replica is saved.
    let found = changes(a.compare(local.clone(), 20));
    found.apply_to(&mut a.replica);
    assert!(a.edit(local, 30).is_empty());
    let back = a.edit(vec![source("u0", "old")], 40);
    assert_eq!(back.upserts.len(), 1);
    assert_eq!(back.tombstones.len(), 1);
}

#[test]
fn a_local_change_is_later_than_the_record_from_a_fast_clock() {
    for ahead in [1_000_000, 10 * crate::FUTURE_LIMIT_MS] {
        let mut fast = Device::new("b", managed());
        fast.edit(vec![source("u0", "n")], ahead);
        let mut a = Device::new("a", managed());
        a.receive(&fast);
        a.apply(&[]);
        let found = a.edit(vec![source("u0", "new")], 20);
        assert!(found.upserts[0].clock > *fast.replica.max_timestamp().unwrap());
        let unrelated = a.edit(vec![source("u0", "new"), source("u1", "n")], 30);
        let dragged = unrelated.upserts[0].clock.ms >= ahead;
        assert_eq!(dragged, ahead <= crate::FUTURE_LIMIT_MS);
    }
}

#[test]
fn a_failed_add_update_or_deletion_is_not_taken_for_a_change() {
    let mut a = synced(vec![source("u0", "old"), source("u1", "old")]);
    let mut b = Device::new("b", managed());
    b.receive(&a);
    b.apply(&[]);
    // u0 updated, u1 deleted, u2 added.
    let remote = vec![source("u0", "new"), source("u2", "new")];
    b.edit(remote.clone(), 20);
    a.receive(&b);
    let (u0, u1, u2) = (source_id("u0"), source_id("u1"), source_id("u2"));

    a.apply(&[&u0, &u1, &u2]);
    let unchanged = vec![source("u0", "old"), source("u1", "old")];
    assert!(a.edit(unchanged.clone(), 30).is_empty());
    a.restart();
    assert!(a.edit(unchanged, 40).is_empty());

    // The retry succeeds.
    a.apply(&[]);
    assert!(a.edit(remote, 50).is_empty());
}

#[test]
fn a_crash_between_apply_and_saving_the_base_writes_nothing() {
    let mut a = synced(sources(2));
    let mut b = Device::new("b", managed());
    b.receive(&a);
    b.apply(&[]);
    let remote = vec![source("u0", "new"), source("u2", "new")];
    b.edit(remote.clone(), 20);
    a.receive(&b);
    assert!(a.edit(remote, 30).is_empty());
}

#[test]
fn a_newly_managed_kind_does_not_delete_or_override() {
    let mut new = Device::new("b", managed().kind(kind::PLUGIN, &["url", "enabled"]));
    let plugin = |url: &str, enabled: bool| {
        LocalRecord::new(kind::PLUGIN, &[url], json!({ "enabled": enabled }))
    };
    new.edit(vec![plugin("p", true), plugin("q", true)], 10);
    let mut old = synced(sources(1));
    old.receive(&new);
    old.apply(&[]);
    old.managed = new.managed.clone();
    // p has a local default; q is not there locally.
    let local = vec![source("u0", "n"), plugin("p", false)];
    assert!(old.edit(local.clone(), 20).is_empty());
    old.apply(&[]);
    let after = vec![source("u0", "n"), plugin("p", true), plugin("q", true)];
    assert!(old.edit(after, 30).is_empty());
}

#[test]
fn a_newly_managed_setting_does_not_override_until_applied() {
    let known = |ids: &[&str]| {
        let ids = ids.iter().map(|n| record_id(kind::SETTING, &[n]));
        managed()
            .kind(kind::SETTING, &["value"])
            .limit_to(kind::SETTING, ids)
    };
    let mut new = Device::new("b", known(&["old", "added"]));
    new.edit(vec![setting("old", 1), setting("added", 7)], 10);
    let mut a = Device::new("a", known(&["old"]));
    a.receive(&new);
    a.apply(&[]);
    a.managed = new.managed.clone();
    let defaults = vec![setting("old", 1), setting("added", 0)];
    assert!(a.edit(defaults.clone(), 20).is_empty());
    let added = record_id(kind::SETTING, &["added"]);
    a.apply(&[&added]);
    assert!(a.edit(defaults, 30).is_empty());
    a.apply(&[]);
    let applied = vec![setting("old", 1), setting("added", 7)];
    assert!(a.edit(applied, 40).is_empty());
    let chosen = a.edit(vec![setting("old", 1), setting("added", 3)], 50);
    assert_eq!(chosen.upserts.len(), 1);
}

#[test]
fn a_newly_managed_field_does_not_override_until_applied() {
    let newer = Managed::new().kind(kind::SOURCE, &["url", "name", "interval"]);
    let with = |name: &str, interval: u32| {
        LocalRecord::new(
            kind::SOURCE,
            &["u0"],
            json!({ "url": "u0", "name": name, "interval": interval }),
        )
    };
    let mut b = Device::new("b", newer.clone());
    b.edit(vec![with("n", 6)], 10);
    let mut a = Device::new("a", managed());
    a.receive(&b);
    a.apply(&[]);
    a.managed = newer;
    // A local default for the new field, alone and with a change of an old one.
    assert!(a.edit(vec![with("n", 0)], 20).is_empty());
    let renamed = a.edit(vec![with("renamed", 0)], 30);
    assert_eq!(renamed.upserts[0].payload["interval"], 6);
    assert_eq!(renamed.upserts[0].payload["name"], "renamed");
    let id = source_id("u0");
    a.apply(&[&id]);
    assert!(a.edit(vec![with("renamed", 0)], 40).is_empty());
    a.apply(&[]);
    let chosen = a.edit(vec![with("renamed", 12)], 50);
    assert_eq!(chosen.upserts[0].payload["interval"], 12);
}

#[test]
fn a_default_omitted_at_first_join_does_not_reset_another_devices_value() {
    let all = Managed::new().kind(kind::SOURCE, &["url", "name", "interval"]);
    let with = |payload| LocalRecord::new(kind::SOURCE, &["u0"], payload);
    let mut a = Device::new("a", all.clone());
    a.join(vec![with(json!({ "url": "u0", "name": "n" }))], &[], 10);
    let mut b = Device::new("b", all);
    let own = with(json!({ "url": "u0", "name": "n", "interval": 6 }));
    let found = b.join(vec![own], &[&a], 20);
    assert_eq!(found.upserts[0].payload["interval"], 6);
}

#[test]
fn a_field_reset_to_its_default_is_not_filled_again() {
    let all = Managed::new().kind(kind::SOURCE, &["url", "name", "interval"]);
    let with = |payload| LocalRecord::new(kind::SOURCE, &["u0"], payload);
    let mut b = Device::new("b", all.clone());
    b.edit(vec![with(json!({ "url": "u0", "name": "n" }))], 10);
    // Another device still holds its own value: the synced default wins.
    let mut a = Device::new("a", all);
    let old = with(json!({ "url": "u0", "name": "n", "interval": 6 }));
    assert!(a.merge(vec![old], &b, 20).upserts.is_empty());
}

#[test]
fn each_kind_is_guarded_on_its_own() {
    let both = managed().kind(kind::RULE, &["text"]);
    let rule = |n: u32| LocalRecord::new(kind::RULE, &[&n.to_string()], json!({ "text": n }));
    let mut a = Device::new("a", both);
    let mut local: Vec<LocalRecord> = (0..10).map(rule).collect();
    local.extend(sources(1));
    a.edit(local.clone(), 10);
    // The only source goes, among many rules.
    local.pop();
    let DiffOutcome::NeedsConfirmation(pending) = a.compare(local, 20) else {
        panic!("no confirmation asked");
    };
    let emptied = KindDeletion {
        kind: kind::SOURCE.to_string(),
        deleted: 1,
        live: 1,
    };
    assert_eq!(pending.kinds(), [emptied]);
}

#[test]
fn deleting_most_of_a_kind_needs_confirmation_and_can_be_declined() {
    let mut a = synced(sources(5));
    let mut local = sources(2);
    local.push(source("new", "n"));
    let DiffOutcome::NeedsConfirmation(pending) = a.compare(local, 20) else {
        panic!("no confirmation asked");
    };
    assert_eq!(pending.kinds()[0].live, 5);
    assert_eq!(pending.deleted_ids().count(), 3);
    assert_eq!(pending.clone().confirm().tombstones.len(), 3);
    let declined = pending.decline();
    assert!(declined.tombstones.is_empty());
    assert_eq!(declined.upserts.len(), 1);
}

#[test]
fn small_or_half_deletions_that_leave_some_need_no_confirmation() {
    assert_eq!(synced(sources(3)).edit(sources(1), 20).tombstones.len(), 2);
    assert_eq!(synced(sources(6)).edit(sources(3), 20).tombstones.len(), 3);
    // Changing the only subscription's address is not emptying the kind.
    let found = synced(sources(1)).edit(vec![source("moved", "n")], 20);
    assert_eq!(found.tombstones.len(), 1);
    assert!(matches!(
        synced(sources(2)).compare(Vec::new(), 20),
        DiffOutcome::NeedsConfirmation(_)
    ));
}

#[test]
fn a_kind_that_was_not_loaded_and_missing_settings_delete_nothing() {
    let all = managed().kind(kind::SETTING, &["value"]);
    let mut a = Device::new("a", all);
    let mut local = sources(4);
    local.push(setting("s", 1));
    a.edit(local, 10);
    let set = LocalSet::new(Vec::new()).not_loaded(kind::SOURCE);
    let found = changes(diff(
        &set,
        &a.base,
        &a.replica,
        &a.managed,
        &mut a.clock,
        20,
    ));
    assert!(found.is_empty());
}

#[test]
fn records_this_version_cannot_represent_are_not_deleted() {
    let mut b = Device::new("b", managed().kind("from-the-future", &[]));
    let future = LocalRecord::new("from-the-future", &["k"], json!({}));
    b.edit(vec![future], 10);
    let mut a = Device::new("a", managed());
    a.receive(&b);
    a.apply(&[]);
    assert!(a.edit(Vec::new(), 20).is_empty());
}

#[test]
fn unknown_fields_survive_a_local_edit() {
    let mut held = source("u0", "old").record(Clock::new("b").tick(1));
    held.payload = json!({ "url": "u0", "name": "old", "newer": 7 });
    held.extra.insert("envelope".to_string(), json!(true));
    let mut a = Device::new("a", managed());
    a.replica.insert(held);
    a.apply(&[]);

    assert!(a.edit(vec![source("u0", "old")], 20).is_empty());
    let found = a.edit(vec![source("u0", "new")], 30);
    let record = &found.upserts[0];
    assert_eq!(record.payload["newer"], 7);
    assert_eq!(record.payload["name"], "new");
    assert_eq!(record.extra["envelope"], true);

    let cleared = LocalRecord::new(kind::SOURCE, &["u0"], json!({ "url": "u0" }));
    let found = a.edit(vec![cleared], 40);
    assert_eq!(found.upserts[0].payload, json!({ "url": "u0", "newer": 7 }));
}

#[test]
fn the_first_comparison_of_a_kind_overrides_nothing_merged_later() {
    let newer = managed().kind(kind::PLUGIN, &["enabled"]);
    let plugin = |key: &str, enabled: bool| {
        LocalRecord::new(kind::PLUGIN, &[key], json!({ "enabled": enabled }))
    };
    let mut b = Device::new("b", newer.clone());
    b.edit(vec![plugin("p", true), plugin("q", true)], 10);
    b.edit(vec![plugin("p", false)], 20);
    let mut a = synced(sources(1));
    a.managed = newer;
    let mut local = sources(1);
    local.extend([plugin("p", true), plugin("q", true)]);
    // At startup after the upgrade, before anything is merged.
    let found = a.edit(local.clone(), 30);
    assert_eq!(found.upserts.len(), 2);
    assert!(found.upserts.iter().all(|r| r.clock.ms == 0));
    let merged = a.merge(local, &b, 40);
    assert!(merged.upserts.is_empty());
    let (p, q) = (
        record_id(kind::PLUGIN, &["p"]),
        record_id(kind::PLUGIN, &["q"]),
    );
    assert_eq!(a.replica.get(&p).unwrap().payload["enabled"], json!(false));
    assert!(a.replica.get(&q).is_some_and(|r| r.deleted));
    assert_eq!(merged.lost_to_deletion, vec![q]);
}

#[test]
fn a_kind_that_could_not_be_read_on_join_is_compared_for_the_first_time_later() {
    let mut a = Device::new("a", managed());
    let unread = LocalSet::new(Vec::new()).not_loaded(kind::SOURCE);
    let found = join(&unread, &mut a.replica, &[], &a.managed, &mut a.clock, 10);
    a.base = Base::new();
    a.base.record_local(&found, &a.managed);
    let found = a.edit(sources(1), 20);
    assert_eq!(found.upserts[0].clock.ms, 0);
}

#[test]
fn a_deletion_that_arrives_after_join_is_asked_about() {
    let mut b = Device::new("b", managed());
    b.edit(sources(2), 10);
    b.edit(vec![source("u1", "n")], 20);
    // b's file could not be read on join.
    let mut a = Device::new("a", managed());
    a.join(sources(1), &[], 500);
    let u0 = source_id("u0");
    let merged = a.merge(sources(1), &b, 600);
    assert_eq!(merged.lost_to_deletion, vec![u0.clone()]);
    assert!(merged.to_apply(&a.replica).all(|r| r.id != u0));
    a.restart();
    assert_eq!(a.edit(sources(1), 700).lost_to_deletion, vec![u0.clone()]);

    // Once the user has changed the item, later deletions of it are followed.
    let mut local = vec![source("u0", "mine"), source("u1", "n")];
    assert_eq!(a.edit(local.clone(), 800).upserts.len(), 1);
    b.receive(&a);
    b.apply(&[]);
    b.edit(vec![source("u1", "n")], 900);
    let merged = a.merge(local.clone(), &b, 1000);
    assert!(merged.lost_to_deletion.is_empty());
    assert!(merged.to_apply(&a.replica).any(|r| r.id == u0 && r.deleted));
    local.remove(0);
    assert!(a.edit(local, 1100).is_empty());
}
