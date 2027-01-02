use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::Mutex;

use client_sync::{diff, kind, record_id, Base, Clock, DataKey, DiffOutcome, Document, Record};
use client_sync_host::mapping::{managed, Snapshot};
use client_sync_webdav::{
    Deletions, Engine, HostError, LocalStore, MemoryStorage, Outcome, Warning,
};
use desktop_mitm::plugins;

use super::{SyncHost, SyncKeys};
use crate::backend::state::Store;
use crate::backend::tests::backend;
use crate::backend::{Backend, DnsPreset, PASTED_LOCATION};

const LINK: &str =
    "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.99:11111#HK";
const URL: &str = "https://example.com/sub";
const PASS: &str = "correct horse battery staple";

#[derive(Default)]
struct Keys(BTreeMap<String, Vec<u8>>);

impl SyncKeys for Keys {
    fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
        let bytes = self.0.get(vault_id);
        Ok(bytes.and_then(|bytes| DataKey::from_bytes(bytes).ok()))
    }

    fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
        self.0.insert(vault_id.to_string(), key.as_bytes().to_vec());
        Ok(())
    }

    fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
        self.0.remove(vault_id);
        Ok(())
    }

    fn load_password(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }

    fn store_password(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }

    fn delete_password(&mut self) -> Result<(), HostError> {
        Ok(())
    }
}

/// A subscription, pasted links, a node edit, rules and settings.
fn fill(backend: &mut Backend) {
    backend.import(URL, LINK).unwrap();
    let node = backend.node_list()[0].id.clone();
    backend
        .edit_node(&node, "Mine", "b.example", "8443")
        .unwrap();
    let source = backend.state.sources[0].id.clone();
    backend.rename_subscription(&source, "Work").unwrap();
    backend.set_subscription_interval(&source, 6).unwrap();
    backend
        .import(PASTED_LOCATION, &LINK.replace("11111", "22222"))
        .unwrap();
    backend
        .save_my_rules("# mine\nDOMAIN-SUFFIX,example.com,DIRECT\nDOMAIN,a.example,PROXY\n")
        .unwrap();
    backend.set_block_quic(true).unwrap();
    backend.state.preferences.auto_update_subscriptions = false;
    backend.state.dns_preset = DnsPreset::Encrypted;
    backend.save().unwrap();
}

/// The records a device with nothing synced yet would write.
fn records(snapshot: Snapshot) -> Document {
    let mut replica = Document::new();
    let mut clock = Clock::new("first");
    let outcome = diff(
        &snapshot.into_local_set(),
        &Base::new(),
        &replica,
        &managed(),
        &mut clock,
        1,
    );
    let DiffOutcome::Changes(changes) = outcome else {
        panic!("an empty base deletes nothing");
    };
    changes.apply_to(&mut replica);
    replica
}

/// The one record of `wanted` kind.
fn only(replica: &Document, wanted: &str) -> Record {
    let mut found = replica.records().filter(|record| record.kind == wanted);
    let record = found.next().unwrap().clone();
    assert!(found.next().is_none());
    record
}

/// A later deletion of `record`.
fn tombstone(mut record: Record) -> Record {
    record.clock.ms += 1;
    record.deleted = true;
    record.payload = serde_json::Value::Null;
    record
}

fn apply(backend: &mut Backend, replica: &Document) -> BTreeSet<String> {
    let records: Vec<&Record> = replica.records().collect();
    backend.apply_synced(&records, None)
}

#[test]
fn what_is_applied_to_an_empty_client_reads_back_the_same() {
    let (mut first, first_dir) = backend("sync-round-trip-first");
    fill(&mut first);
    let held = first.sync_snapshot(None);
    assert!(held.not_loaded.is_empty());
    let replica = records(first.sync_snapshot(None));
    assert_eq!(replica.len(), held.items.len());

    let (mut second, second_dir) = backend("sync-round-trip-second");
    let applied = apply(&mut second, &replica);
    assert_eq!(applied.len(), replica.len());
    assert_eq!(second.sync_snapshot(None), held);
    // Applying again changes nothing and still counts.
    assert_eq!(apply(&mut second, &replica), applied);
    assert_eq!(second.sync_snapshot(None), held);
    let _ = fs::remove_dir_all(first_dir);
    let _ = fs::remove_dir_all(second_dir);
}

#[test]
fn defaults_are_left_out_and_apply_as_defaults() {
    let (mut first, first_dir) = backend("sync-defaults");
    let held = first.sync_snapshot(None);
    assert_eq!(held.items.len(), 5, "the settings and nothing else");
    assert!(held
        .items
        .values()
        .all(|item| item.kind == kind::SETTING && item.payload.get("value").is_none()));
    let replica = records(held);
    let applied = apply(&mut first, &replica);
    assert_eq!(applied.len(), 5);
    assert_eq!(records(first.sync_snapshot(None)).len(), 5);
    assert!(!first_dir.join("config/dns-settings.json").exists());
    let _ = fs::remove_dir_all(first_dir);
}

#[test]
fn a_damaged_file_is_not_loaded_and_deletes_nothing() {
    let (mut first, dir) = backend("sync-damaged");
    fill(&mut first);
    let replica = records(first.sync_snapshot(None));
    let mut base = Base::new();
    let mut clock = Clock::new("first");
    let outcome = diff(
        &first.sync_snapshot(None).into_local_set(),
        &base,
        &replica,
        &managed(),
        &mut clock,
        2,
    );
    let DiffOutcome::Changes(changes) = outcome else {
        panic!("nothing to delete");
    };
    base.record_local(&changes, &managed());

    let config = dir.join("config");
    let source = first.state.sources[0].id.clone();
    fs::write(config.join(format!("node-edits/{source}.json")), "{ half").unwrap();
    fs::write(config.join("my-rules.txt"), "not a rule").unwrap();
    fs::write(config.join("dns-settings.json"), "{ half").unwrap();

    let damaged = first.sync_snapshot(Some(&base));
    let expected: BTreeSet<&str> = [kind::NODE_EDIT, kind::RULE, kind::SETTING].into();
    assert_eq!(damaged.not_loaded, expected);
    let outcome = diff(
        &damaged.into_local_set(),
        &base,
        &replica,
        &managed(),
        &mut clock,
        3,
    );
    let DiffOutcome::Changes(changes) = outcome else {
        panic!("a damaged file asks about no deletion");
    };
    assert!(changes.tombstones.is_empty());
    // Nothing is written over the damaged files either.
    apply(&mut first, &replica);
    assert_eq!(
        fs::read_to_string(config.join("my-rules.txt")).unwrap(),
        "not a rule"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_deleted_rule_goes_and_comments_stay() {
    let (mut first, dir) = backend("sync-rule-removal");
    fill(&mut first);
    let mut replica = records(first.sync_snapshot(None));
    let gone = replica
        .records()
        .find(|record| record.payload["line"] == "DOMAIN-SUFFIX,example.com,DIRECT")
        .unwrap()
        .clone();
    let mut tombstone = gone.clone();
    tombstone.clock.ms += 1;
    tombstone.deleted = true;
    tombstone.payload = serde_json::Value::Null;
    replica.insert(tombstone);
    assert!(apply(&mut first, &replica).contains(&gone.id));
    assert_eq!(first.my_rules().text, "# mine\nDOMAIN,a.example,PROXY\n");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_subscription_update_parks_node_edits_instead_of_deleting_them_everywhere() {
    let (mut first, first_dir) = backend("sync-engine-first");
    let (second, second_dir) = backend("sync-engine-second");
    fill(&mut first);
    let (first, second_client) = (Mutex::new(first), Mutex::new(second));
    let (first_round, second_round) = (Mutex::new(()), Mutex::new(()));
    let (mut first_keys, mut second_keys) = (Keys::default(), Keys::default());
    let storage = MemoryStorage::new();

    let mut host = SyncHost::new(&first, &first_round, &mut first_keys);
    let outcome = Engine::new(&storage, &mut host).enable(PASS, 1_000);
    assert!(matches!(outcome, Ok(Outcome::Done(_))), "{outcome:?}");
    drop(host);
    let mut host = SyncHost::new(&second_client, &second_round, &mut second_keys);
    let outcome = Engine::new(&storage, &mut host).enable(PASS, 2_000);
    assert!(matches!(outcome, Ok(Outcome::Done(_))), "{outcome:?}");
    // A second round finds nothing to delete.
    let outcome = Engine::new(&storage, &mut host).sync(&Deletions::default(), 3_000);
    assert!(matches!(outcome, Ok(Outcome::Done(_))), "{outcome:?}");
    drop(host);

    let held = first.lock().unwrap().sync_snapshot(None);
    let mut second = second_client.lock().unwrap();
    assert_eq!(second.sync_snapshot(None).items.len(), held.items.len());
    let added = second
        .state
        .sources
        .iter()
        .find(|source| source.location == URL)
        .unwrap()
        .id
        .clone();
    second.finish_refresh(&added, Ok(LINK.to_string())).unwrap();
    assert!(!second.saved_node_edits(&added).unwrap().is_empty());
    // A later update takes them out of effect, as without sync, but keeps them for sync.
    second.finish_refresh(&added, Ok(LINK.to_string())).unwrap();
    let parked = second.saved_node_edits(&added).unwrap();
    assert!(parked.changed.is_empty() && parked.removed.is_empty());
    assert_eq!(parked.superseded_changed.len(), 1);
    assert_ne!(second.node_list()[0].name, "Mine");
    drop(second);

    for (client, round, keys, now) in [
        (&second_client, &second_round, &mut second_keys, 4_000),
        (&first, &first_round, &mut first_keys, 5_000),
    ] {
        let mut host = SyncHost::new(client, round, keys);
        let outcome = Engine::new(&storage, &mut host).sync(&Deletions::default(), now);
        assert!(matches!(outcome, Ok(Outcome::Done(_))), "{outcome:?}");
    }
    // The other device still has its edit, and the round left the parked one parked.
    let first = first.lock().unwrap();
    let source = first
        .state
        .sources
        .iter()
        .find(|source| source.location == URL)
        .unwrap();
    assert_eq!(first.saved_node_edits(&source.id).unwrap().changed.len(), 1);
    let second = second_client.lock().unwrap();
    assert_eq!(second.saved_node_edits(&added).unwrap(), parked);
    let _ = fs::remove_dir_all(first_dir);
    let _ = fs::remove_dir_all(second_dir);
}

#[test]
fn a_synced_value_activates_or_removes_a_parked_edit() {
    let (mut first, dir) = backend("sync-parked");
    fill(&mut first);
    let mut replica = records(first.sync_snapshot(None));
    let id = first.state.sources[0].id.clone();
    let mut parked = first.saved_node_edits(&id).unwrap();
    parked.park();
    parked.save(&first.node_edits_path(&id)).unwrap();

    let mut edit = only(&replica, kind::NODE_EDIT);
    // The record does not say parked, so this device's state is not what it holds.
    assert!(!apply(&mut first, &replica).contains(&edit.id));
    assert_eq!(first.saved_node_edits(&id).unwrap(), parked);

    edit.clock.ms += 1;
    edit.payload["server"] = "c.example".into();
    replica.insert(edit.clone());
    assert!(apply(&mut first, &replica).contains(&edit.id));
    let active = first.saved_node_edits(&id).unwrap();
    assert_eq!(active.changed.len(), 1);
    assert!(active.superseded_changed.is_empty());

    replica.insert(tombstone(edit.clone()));
    let mut parked = active;
    parked.park();
    parked.save(&first.node_edits_path(&id)).unwrap();
    assert!(apply(&mut first, &replica).contains(&edit.id));
    assert!(first.saved_node_edits(&id).unwrap().is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn rules_that_could_not_be_written_count_as_none_applied() {
    let (mut first, dir) = backend("sync-rules-blocked");
    fill(&mut first);
    let mut replica = records(first.sync_snapshot(None));
    let rules: Vec<Record> = replica
        .records()
        .filter(|record| record.kind == kind::RULE)
        .cloned()
        .collect();
    // Only the order changes: the two rules swap places.
    for (rule, other) in rules.iter().zip(rules.iter().rev()) {
        let mut moved = rule.clone();
        moved.clock.ms += 1;
        moved.payload["order"] = other.payload["order"].clone();
        replica.insert(moved);
    }
    let before = first.my_rules().text;
    // A folder stands where the rules are written first.
    let blocked = dir.join("config/.my-rules.tmp");
    fs::create_dir_all(&blocked).unwrap();
    let applied = apply(&mut first, &replica);
    assert!(rules.iter().all(|rule| !applied.contains(&rule.id)));
    assert_eq!(first.my_rules().text, before);

    fs::remove_dir(&blocked).unwrap();
    let applied = apply(&mut first, &replica);
    assert!(rules.iter().all(|rule| applied.contains(&rule.id)));
    assert_ne!(first.my_rules().text, before);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_switched_off_rule_is_synced_but_never_applied() {
    let text = "DOMAIN,a.example,DIRECT\n#~ DOMAIN,ads.example,REJECT\n";
    let (mut first, first_dir) = backend("sync-rule-off-first");
    first.save_my_rules(text).unwrap();
    assert_eq!(first.my_rules().count, 1);
    let mut replica = records(first.sync_snapshot(None));
    let (mut second, second_dir) = backend("sync-rule-off-second");
    second.save_my_rules("DOMAIN,ads.example,REJECT\n").unwrap();
    let applied = apply(&mut second, &replica);
    assert!(replica
        .records()
        .filter(|r| r.kind == kind::RULE)
        .all(|r| applied.contains(&r.id)));
    assert_eq!(second.my_rules().text, text);
    assert_eq!(
        desktop_dns::rules::load_lines(&second.my_rules_path()),
        ["DOMAIN,a.example,DIRECT"]
    );

    // Switched on elsewhere.
    let off = replica
        .records()
        .find(|r| r.payload.get("enabled").is_some());
    let mut on = off.unwrap().clone();
    on.clock.ms += 1;
    on.payload.as_object_mut().unwrap().remove("enabled");
    replica.insert(on.clone());
    assert!(apply(&mut second, &replica).contains(&on.id));
    assert_eq!(second.my_rules().text, text.replace("#~ ", ""));
    let _ = fs::remove_dir_all(first_dir);
    let _ = fs::remove_dir_all(second_dir);
}

#[test]
fn a_damaged_edits_file_is_not_written_over_by_an_edit() {
    let (mut first, dir) = backend("sync-damaged-edit");
    first.import(URL, LINK).unwrap();
    let id = first.state.sources[0].id.clone();
    let node = first.node_list()[0].id.clone();
    let path = first.node_edits_path(&id);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{ half").unwrap();
    assert!(first.edit_node(&node, "Mine", "b.example", "1").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ half");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn freezing_saves_the_settings_or_fails() {
    let (mut first, dir) = backend("sync-freeze");
    first.save().unwrap();
    first.state.block_quic = true;
    let config = dir.join("config");
    let (first, round) = (Mutex::new(first), Mutex::new(()));
    let mut keys = Keys::default();
    let mut host = SyncHost::new(&first, &round, &mut keys);
    host.freeze().unwrap();
    host.thaw();
    assert!(Store::new(config.clone()).load().unwrap().block_quic);
    // A folder stands where the settings are written first.
    fs::create_dir_all(config.join("state.tmp")).unwrap();
    assert!(host.freeze().is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn synced_values_the_forms_would_refuse_are_not_applied() {
    let (mut first, dir) = backend("sync-refused");
    fill(&mut first);
    let mut replica = records(first.sync_snapshot(None));
    let held = first.sync_snapshot(None);

    let mut edit = only(&replica, kind::NODE_EDIT);
    edit.clock.ms += 1;
    edit.payload["server"] = "not a server".into();
    replica.insert(edit.clone());
    let dns_id = record_id(kind::SETTING, &["dns-custom"]);
    let mut dns = replica.get(&dns_id).unwrap().clone();
    dns.clock.ms += 1;
    dns.payload["value"] = serde_json::json!({ "servers": "nonsense" });
    replica.insert(dns);

    let applied = apply(&mut first, &replica);
    assert!(!applied.contains(&edit.id) && !applied.contains(&dns_id));
    assert_eq!(first.sync_snapshot(None), held);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn replaced_pasted_links_stay_in_use() {
    let (mut first, first_dir) = backend("sync-pasted-first");
    first.import(URL, LINK).unwrap();
    first
        .import(PASTED_LOCATION, &LINK.replace("11111", "22222"))
        .unwrap();
    let mut replica = records(first.sync_snapshot(None));
    let (mut other, other_dir) = backend("sync-pasted-other");
    let links = LINK.replace("11111", "33333");
    other.import(PASTED_LOCATION, &links).unwrap();
    let mut new = only(&records(other.sync_snapshot(None)), kind::PASTED_SOURCE);
    let old = only(&replica, kind::PASTED_SOURCE);
    new.payload["replaces"] = serde_json::json!([old.id]);
    replica.insert(tombstone(old));
    replica.insert(new);

    apply(&mut first, &replica);
    let selected = first.state.selected_source().unwrap().id.clone();
    assert_eq!(first.store().read_source(&selected).unwrap(), links);
    let _ = fs::remove_dir_all(first_dir);
    let _ = fs::remove_dir_all(other_dir);
}

#[test]
fn a_changed_pasted_link_keeps_the_selection_and_an_unrelated_one_does_not_take_it() {
    let (storage, link) = (MemoryStorage::new(), LINK.replace("11111", "22222"));
    let mut first = Device::new("sync-replaces-first", "");
    let mut second = Device::new("sync-replaces-second", "");
    {
        let mut client = first.backend.lock().unwrap();
        client.import(URL, LINK).unwrap();
        client.import(PASTED_LOCATION, &link).unwrap();
    }
    first.sync(&storage, true, 1_000);
    second.sync(&storage, true, 2_000);
    let selected = |device: &Device| {
        let client = device.backend.lock().unwrap();
        let source = client.state.selected_source().unwrap();
        client.store().read_source(&source.id).unwrap()
    };
    let pasted = |device: &Device| {
        let client = device.backend.lock().unwrap();
        let mut sources = client.state.sources.iter();
        let source = sources.find(|source| source.location == PASTED_LOCATION);
        source.unwrap().id.clone()
    };
    let id = pasted(&second);
    second
        .backend
        .lock()
        .unwrap()
        .select_subscription(&id)
        .unwrap();

    // More links pasted join the earlier ones, which changes the record; twice before the other device syncs.
    for (port, now) in [("55555", 2_500), ("33333", 3_000)] {
        first
            .backend
            .lock()
            .unwrap()
            .import(PASTED_LOCATION, &LINK.replace("11111", port))
            .unwrap();
        first.sync(&storage, false, now);
    }
    second.sync(&storage, false, 4_000);
    let joined = selected(&first);
    assert!(joined.contains("22222") && joined.contains("33333"));
    assert_eq!(selected(&second), joined);

    // Removed, and other links pasted: nothing says they are the same ones.
    let id = pasted(&first);
    {
        let mut client = first.backend.lock().unwrap();
        client.remove_subscription(&id).unwrap();
        client
            .import(PASTED_LOCATION, &LINK.replace("11111", "44444"))
            .unwrap();
    }
    first.sync(&storage, false, 5_000);
    second.sync(&storage, false, 6_000);
    let second = second.backend.lock().unwrap();
    assert_eq!(second.state.selected_source().unwrap().location, URL);
}

#[test]
fn a_parked_edit_stays_parked_on_a_new_device_until_it_is_edited_again() {
    let storage = MemoryStorage::new();
    let mut first = Device::new("sync-marker-first", "");
    let mut second = Device::new("sync-marker-second", "");
    let mut third = Device::new("sync-marker-third", "");
    let edit = |device: &Device, server: &str| {
        let mut client = device.backend.lock().unwrap();
        let node = client.node_list()[0].id.clone();
        client.edit_node(&node, "Mine", server, "8443").unwrap();
    };
    let edits = |device: &Device| {
        let client = device.backend.lock().unwrap();
        let id = client.state.sources[0].id.clone();
        client.saved_node_edits(&id).unwrap()
    };
    let download = |device: &Device| {
        let mut client = device.backend.lock().unwrap();
        let id = client.state.sources[0].id.clone();
        client.finish_refresh(&id, Ok(LINK.to_string())).unwrap();
    };
    first.backend.lock().unwrap().import(URL, LINK).unwrap();
    edit(&first, "b.example");
    first.sync(&storage, true, 1_000);
    second.sync(&storage, true, 2_000);
    download(&second);
    download(&second);
    second.sync(&storage, false, 3_000);

    third.sync(&storage, true, 4_000);
    assert!(edits(&third).changed.is_empty());
    assert_eq!(edits(&third).superseded_changed.len(), 1);
    // The device that did not update keeps its edit in effect, round after round.
    first.sync(&storage, false, 5_000);
    first.sync(&storage, false, 6_000);
    third.sync(&storage, false, 7_000);
    assert_eq!(edits(&first).changed.len(), 1);
    assert!(edits(&third).changed.is_empty());

    // It updates too, and then the node is edited there again: parked everywhere, then in effect again.
    download(&first);
    first.sync(&storage, false, 7_500);
    edit(&first, "c.example");
    first.sync(&storage, false, 8_000);
    second.sync(&storage, false, 9_000);
    third.sync(&storage, false, 10_000);
    for device in [&second, &third] {
        let held = edits(device);
        assert!(held.superseded_changed.is_empty());
        assert_eq!(held.changed.values().next().unwrap().server, "c.example");
    }
}

#[test]
fn a_lost_settings_file_drops_the_base() {
    let (first, dir) = backend("sync-orphaned-base");
    let config = dir.join("config");
    fs::create_dir_all(config.join("sync")).unwrap();
    fs::write(config.join("sync/base.json"), "{}").unwrap();
    super::drop_orphaned_base(&first.store()).unwrap();
    assert!(!config.join("sync/base.json").exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_name_or_interval_that_would_be_altered_is_not_applied() {
    let (mut first, dir) = backend("sync-altered");
    fill(&mut first);
    let replica = records(first.sync_snapshot(None));
    let held = first.sync_snapshot(None);
    let source = only(&replica, kind::SOURCE);
    let long = "n".repeat(subscription_meta::MAX_NAME_CHARS + 1);
    for (field, value) in [
        ("name", serde_json::json!(" Work ")),
        ("name", serde_json::json!(long)),
        ("intervalHours", serde_json::json!(100_000)),
    ] {
        let mut altered = source.clone();
        altered.clock.ms += 1;
        altered.payload[field] = value;
        assert!(!first.apply_synced(&[&altered], None).contains(&altered.id));
        assert_eq!(first.sync_snapshot(None), held);
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_synced_removal_of_a_node_that_must_stay_is_not_applied() {
    let (mut first, dir) = backend("sync-keep-node");
    first.import(URL, LINK).unwrap();
    let node = first.node_list()[0].id.clone();
    assert!(first.remove_node(&node).is_err());
    let source = record_id(kind::SOURCE, &[URL]);
    let mut replica = records(first.sync_snapshot(None));
    let mut removal = only(&replica, kind::SOURCE);
    removal.kind = kind::NODE_EDIT.to_string();
    removal.id = record_id(kind::NODE_EDIT, &[&source, &node]);
    removal.payload = serde_json::json!({ "source": source, "node": node, "removed": true });
    replica.insert(removal.clone());

    assert!(!apply(&mut first, &replica).contains(&removal.id));
    assert_eq!(first.node_list().len(), 1);
    let id = first.state.sources[0].id.clone();
    assert!(first.saved_node_edits(&id).unwrap().is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_damaged_edits_file_is_set_aside_by_an_update_without_deleting_anything() {
    let (mut first, dir) = backend("sync-set-aside");
    fill(&mut first);
    let first = Mutex::new(first);
    let (round, mut keys, storage) = (Mutex::new(()), Keys::default(), MemoryStorage::new());
    let mut host = SyncHost::new(&first, &round, &mut keys);
    let outcome = Engine::new(&storage, &mut host).enable(PASS, 1_000);
    assert!(matches!(outcome, Ok(Outcome::Done(_))), "{outcome:?}");
    drop(host);

    let mut client = first.lock().unwrap();
    let id = client.state.sources[0].id.clone();
    let before = client.sync_snapshot(None);
    let path = client.node_edits_path(&id);
    fs::write(&path, "{ half").unwrap();
    client.finish_refresh(&id, Ok(LINK.to_string())).unwrap();
    client.finish_refresh(&id, Ok(LINK.to_string())).unwrap();
    // The same records read back, the edit marked as parked, and the damaged file is still there.
    let mut parked = before;
    for item in parked.items.values_mut() {
        if item.kind == kind::NODE_EDIT {
            *item = item.clone().parked(true);
        }
    }
    assert_eq!(client.sync_snapshot(None), parked);
    assert_eq!(
        client
            .saved_node_edits(&id)
            .unwrap()
            .superseded_changed
            .len(),
        1
    );
    let kept = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| fs::read_to_string(entry.path()).unwrap() == "{ half");
    assert!(kept);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn settings_the_engine_does_not_start_with_are_put_back() {
    let (mut first, dir) = backend("sync-no-start");
    let (mut other, other_dir) = backend("sync-no-start-other");
    other.state.dns_preset = DnsPreset::Encrypted;
    let replica = records(other.sync_snapshot(None));
    let preset = replica
        .get(&record_id(kind::SETTING, &["dns-preset"]))
        .unwrap();

    first.set_direct_egress(true).unwrap();
    let envelope = first.envelope().unwrap();
    first.engine.start(&envelope, "direct", 0).unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    first.state.listen_port = taken.local_addr().unwrap().port();

    assert!(!first.apply_synced(&[preset], None).contains(&preset.id));
    assert_eq!(first.state.dns_preset, DnsPreset::System);
    let log = fs::read_to_string(first.log_path()).unwrap();
    // A fixed sentence with nothing of the engine's after it.
    assert!(log
        .lines()
        .any(|line| line.ends_with("the synced settings could not be started")));
    let _ = fs::remove_dir_all(dir);
    let _ = fs::remove_dir_all(other_dir);
}

/// One of two devices sharing a storage.
struct Device {
    backend: Mutex<Backend>,
    round: Mutex<()>,
    keys: Keys,
    dir: std::path::PathBuf,
}

impl Device {
    /// Without a subscription a device saves its own rules unchecked, as one whose engine takes more would.
    fn new(name: &str, rules: &str) -> Self {
        let (mut client, dir) = backend(name);
        client.save_my_rules(rules).unwrap();
        Device {
            backend: Mutex::new(client),
            round: Mutex::new(()),
            keys: Keys::default(),
            dir,
        }
    }

    /// Turns sync on or runs a round; answers the rules the round reported as rejected.
    fn sync(&mut self, storage: &MemoryStorage, enable: bool, now: u64) -> Vec<String> {
        let mut host = SyncHost::new(&self.backend, &self.round, &mut self.keys);
        let mut engine = Engine::new(storage, &mut host);
        let outcome = if enable {
            engine.enable(PASS, now)
        } else {
            engine.sync(&Deletions::default(), now)
        };
        let report = match outcome {
            Ok(Outcome::Done(report)) => report,
            other => panic!("the round did not finish: {other:?}"),
        };
        let rejected = report
            .warnings
            .into_iter()
            .find_map(|warning| match warning {
                Warning::RejectedRules { ids } => Some(ids),
                _ => None,
            });
        rejected.unwrap_or_default()
    }

    fn rules(&self) -> String {
        self.backend.lock().unwrap().my_rules().text
    }

    fn save(&self, rules: &str) {
        self.backend.lock().unwrap().save_my_rules(rules).unwrap();
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The record identifier of a rule by its key.
fn rule_id(key: &str) -> String {
    record_id(kind::RULE, &[key])
}

#[test]
fn a_rule_the_engine_refuses_does_not_keep_the_others_away() {
    const ALL: &str = "DOMAIN,a.test,DIRECT\nDST-PORT,abc,REJECT\nDOMAIN,b.test,DIRECT\n\
                       IP-CIDR,nowhere,DIRECT\nDOMAIN,c.test,DIRECT\n";
    // A list address longer than the engine takes.
    let long = format!("https://lists.test/{}.list", "a".repeat(2048));
    let all = format!("{ALL}RULE-SET,{long},REJECT\n");
    const TAKEN: &str = "DOMAIN,a.test,DIRECT\nDOMAIN,b.test,DIRECT\nDOMAIN,c.test,DIRECT\n";
    let storage = MemoryStorage::new();
    let mut first = Device::new("sync-reject-first", &all);
    let mut second = Device::new("sync-reject-second", "");
    first.sync(&storage, true, 1_000);
    let refused = BTreeSet::from([
        rule_id("DST-PORT,abc,REJECT"),
        rule_id("IP-CIDR,nowhere,DIRECT"),
        rule_id(&long),
    ]);
    let found: BTreeSet<String> = second.sync(&storage, true, 2_000).into_iter().collect();
    assert_eq!(found, refused);
    assert_eq!(second.rules(), TAKEN);
    // Offered again every round, and never written as deleted.
    assert_eq!(second.sync(&storage, false, 3_000).len(), 3);
    assert_eq!(first.sync(&storage, false, 4_000), Vec::<String>::new());
    assert_eq!(first.rules(), all);
    // A rule of the second device's own reaches the first; the refused ones stay there.
    let added = format!("{TAKEN}DOMAIN,d.test,DIRECT\n");
    second.save(&added);
    second.sync(&storage, false, 5_000);
    first.sync(&storage, false, 6_000);
    // It follows the rule it was added after; the second device does not hold the list that came later here.
    assert_eq!(
        first.rules(),
        format!("{ALL}DOMAIN,d.test,DIRECT\nRULE-SET,{long},REJECT\n")
    );
    assert_eq!(second.rules(), added);
}

#[test]
fn a_refused_switch_on_leaves_the_rule_off_here_and_on_there() {
    const OFF: &str = "#~ DST-PORT,abc,REJECT\n";
    const ON: &str = "DST-PORT,abc,REJECT\n";
    let storage = MemoryStorage::new();
    let mut first = Device::new("sync-switch-first", OFF);
    let mut second = Device::new("sync-switch-second", "");
    first.sync(&storage, true, 1_000);
    assert!(second.sync(&storage, true, 2_000).is_empty());
    assert_eq!(second.rules(), OFF);

    first.save(ON);
    first.sync(&storage, false, 3_000);
    for now in [4_000, 5_000] {
        assert_eq!(
            second.sync(&storage, false, now),
            [rule_id("DST-PORT,abc,REJECT")]
        );
        assert_eq!(second.rules(), OFF);
    }
    first.sync(&storage, false, 6_000);
    assert_eq!(first.rules(), ON);
}

#[test]
fn a_rejected_rule_is_applied_once_the_device_can_take_it() {
    let lists = |count: usize| -> String {
        (0..count)
            .map(|n| format!("RULE-SET,https://lists.test/{n}.list,REJECT\n"))
            .collect()
    };
    let storage = MemoryStorage::new();
    let extra = "RULE-SET,https://lists.test/extra.list,REJECT\n";
    let mut first = Device::new("sync-retry-first", extra);
    let mut second = Device::new(
        "sync-retry-second",
        &lists(desktop_dns::rules::MAX_RULE_SETS),
    );
    first.sync(&storage, true, 1_000);
    let refused = [rule_id("https://lists.test/extra.list")];
    assert_eq!(second.sync(&storage, true, 2_000), refused);
    assert!(!second.rules().contains("extra"));

    // Room for it again.
    second.save(&lists(desktop_dns::rules::MAX_RULE_SETS - 1));
    assert!(second.sync(&storage, false, 3_000).is_empty());
    assert!(second.rules().contains("extra"));
}

#[test]
fn only_as_many_synced_rules_as_the_limits_leave_room_for_are_added() {
    let list = |name: &str| format!("RULE-SET,https://lists.test/{name}.list,REJECT\n");
    let held: String = (1..desktop_dns::rules::MAX_RULE_SETS)
        .map(|n| list(&n.to_string()))
        .chain(
            (0..desktop_dns::rules::MAX_RULES - 21).map(|n| format!("DOMAIN,h{n}.test,DIRECT\n")),
        )
        .collect();
    // Room for one more list and two more rules.
    let theirs = [list("x"), list("y")].concat() + "DOMAIN,a.test,DIRECT\nDOMAIN,b.test,DIRECT\n";
    let storage = MemoryStorage::new();
    let mut first = Device::new("sync-limits-first", &theirs);
    let mut second = Device::new("sync-limits-second", &held);
    first.sync(&storage, true, 1_000);
    let refused: BTreeSet<String> = second.sync(&storage, true, 2_000).into_iter().collect();
    let expected = [
        rule_id("https://lists.test/y.list"),
        rule_id("DOMAIN,b.test,DIRECT"),
    ];
    assert_eq!(refused, BTreeSet::from(expected));
    let rules = second.rules();
    assert!(rules.contains("/x.list") && rules.contains("DOMAIN,a.test,"));
}

const PLUGIN: &str = "#!name = synced\n[MITM]\nhostname = a.example\n";
const PLUGIN_URL: &str = "https://plugins.example/a.plugin?token=secret";
const OTHER_URL: &str = "https://plugins.example/b.plugin";

impl Device {
    fn plugins_dir(&self) -> std::path::PathBuf {
        self.backend.lock().unwrap().plugins_dir()
    }

    /// Imports the plugin at `url` and turns it on, as after the user's review.
    fn turn_on(&self, url: &str) -> String {
        let fetch = |_: &str, _: usize| Ok(PLUGIN.as_bytes().to_vec());
        let directory = self.plugins_dir();
        let id = plugins::import(&directory, url, fetch).unwrap().id;
        plugins::set_enabled(&directory, &id, true).unwrap();
        id
    }

    fn plugins(&self) -> Vec<(String, bool)> {
        let listed = plugins::list(&self.plugins_dir()).unwrap();
        let mut listed: Vec<_> = listed.into_iter().map(|p| (p.url, p.enabled)).collect();
        listed.sort();
        listed
    }
}

#[test]
fn a_synced_plugin_arrives_off_and_only_its_address_travels() {
    let storage = MemoryStorage::new();
    let first = &mut Device::new("sync-plugin-first", "");
    let second = &mut Device::new("sync-plugin-second", "");
    first.turn_on(PLUGIN_URL);
    first.turn_on(OTHER_URL);
    let replica = records(first.backend.lock().unwrap().sync_snapshot(None));
    let record = replica
        .get(&record_id(kind::PLUGIN, &[PLUGIN_URL]))
        .unwrap();
    assert_eq!(record.payload, serde_json::json!({ "url": PLUGIN_URL }));

    first.sync(&storage, true, 1_000);
    second.sync(&storage, true, 2_000);
    let off = |url: &str| (url.to_string(), false);
    assert_eq!(second.plugins(), [off(PLUGIN_URL), off(OTHER_URL)]);
    // Nothing of it can run before it is downloaded and looked at here.
    let directory = second.plugins_dir();
    for plugin in plugins::list(&directory).unwrap() {
        assert!(plugins::set_enabled(&directory, &plugin.id, true).is_err());
    }

    // What the second device reviewed stays as it is; a removal reaches it.
    let id = second.turn_on(PLUGIN_URL);
    second.sync(&storage, false, 3_000);
    let on = (PLUGIN_URL.to_string(), true);
    assert_eq!(second.plugins(), [on.clone(), off(OTHER_URL)]);
    assert!(plugins::details(&second.plugins_dir(), &id).is_ok());
    // A removal takes even a plugin that is on.
    let directory = first.plugins_dir();
    let listed = plugins::list(&directory).unwrap();
    let removed = listed.into_iter().find(|p| p.url == PLUGIN_URL).unwrap();
    plugins::remove(&directory, &removed.id).unwrap();
    first.sync(&storage, false, 4_000);
    second.sync(&storage, false, 5_000);
    assert_eq!(second.plugins(), [off(OTHER_URL)]);
}

#[test]
fn a_damaged_or_missing_library_is_never_synced_as_removals() {
    let storage = MemoryStorage::new();
    let first = &mut Device::new("sync-lost-first", "");
    let second = &mut Device::new("sync-lost-second", "");
    first.turn_on(PLUGIN_URL);
    first.turn_on(OTHER_URL);
    first.sync(&storage, true, 1_000);
    second.sync(&storage, true, 2_000);
    let off = |url: &str| (url.to_string(), false);
    let both = [off(PLUGIN_URL), off(OTHER_URL)];
    let library = first.plugins_dir().join("plugins.json");

    fs::write(&library, b"{").unwrap();
    first.sync(&storage, false, 3_000);
    second.sync(&storage, false, 4_000);
    assert_eq!(second.plugins(), both);

    fs::remove_file(&library).unwrap();
    first.sync(&storage, false, 5_000);
    second.sync(&storage, false, 6_000);
    assert_eq!(second.plugins(), both);
    // They come back as added by sync: off, to be downloaded again.
    assert_eq!(first.plugins(), both);
}

/// A plugin record as another writer could send it.
fn plugin_record(key: &str, payload: serde_json::Value) -> Record {
    serde_json::from_value(serde_json::json!({
        "id": record_id(kind::PLUGIN, &[key]),
        "kind": kind::PLUGIN,
        "clock": { "ms": 1_000, "counter": 0, "device": "other" },
        "payload": payload,
    }))
    .unwrap()
}

#[test]
fn only_the_address_of_a_plugin_record_is_taken() {
    let (mut backend, dir) = backend("sync-plugin-records");
    let http = "http://plugins.example/c.plugin";
    let extra = plugin_record(
        PLUGIN_URL,
        serde_json::json!({ "url": PLUGIN_URL, "enabled": true }),
    );
    let plain = plugin_record(http, serde_json::json!({ "url": http }));
    let mismatched = plugin_record("other", serde_json::json!({ "url": OTHER_URL }));
    let records = [&extra, &plain, &mismatched];
    let applied = backend.apply_synced(&records, None);
    assert_eq!(applied, BTreeSet::from([extra.id.clone()]));
    let listed = plugins::list(&backend.plugins_dir()).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].enabled && !listed[0].downloaded);

    // What was not applied is not taken for removed here.
    let mut replica = Document::new();
    for record in records {
        replica.insert(record.clone());
    }
    let base = Base::new().next(&replica, &applied, &managed());
    let local = backend.sync_snapshot(None).into_local_set();
    let mut clock = Clock::new("here");
    match diff(&local, &base, &replica, &managed(), &mut clock, 2_000) {
        DiffOutcome::Changes(changes) => assert!(changes.tombstones.is_empty()),
        other => panic!("nothing is to be removed: {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_base_from_before_plugins_were_synced_removes_none() {
    let (backend, dir) = backend("sync-plugin-upgrade");
    let fetch = |_: &str, _: usize| Ok(PLUGIN.as_bytes().to_vec());
    plugins::import(&backend.plugins_dir(), PLUGIN_URL, fetch).unwrap();
    let mut clock = Clock::new("here");
    let mut replica = Document::new();
    let mut base = Base::new();
    let before = backend.sync_snapshot(None).into_local_set();
    let before = before.not_loaded(kind::PLUGIN);
    let DiffOutcome::Changes(changes) =
        diff(&before, &base, &replica, &managed(), &mut clock, 1_000)
    else {
        panic!("nothing was removed");
    };
    changes.apply_to(&mut replica);
    base.record_local(&changes, &managed());
    // Another device's plugin, already in the replica.
    replica.insert(plugin_record(
        OTHER_URL,
        serde_json::json!({ "url": OTHER_URL }),
    ));

    let local = backend.sync_snapshot(None).into_local_set();
    let DiffOutcome::Changes(changes) =
        diff(&local, &base, &replica, &managed(), &mut clock, 2_000)
    else {
        panic!("nothing was removed");
    };
    assert!(changes.tombstones.is_empty() && changes.lost_to_deletion.is_empty());
    // Found here, not added by the user: any other version of it wins.
    assert_eq!(changes.upserts.len(), 1);
    assert_eq!(changes.upserts[0].clock.ms, 0);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_plugin_without_an_address_stays_and_a_damaged_library_deletes_nothing() {
    let (backend, dir) = backend("sync-plugin-damaged");
    let directory = backend.plugins_dir();
    let fetch = |_: &str, _: usize| Err("not found".to_string());
    plugins::import_text(&directory, "a.plugin", PLUGIN, fetch).unwrap();
    let snapshot = backend.sync_snapshot(None);
    assert!(snapshot
        .items
        .values()
        .all(|item| item.kind != kind::PLUGIN));

    fs::write(directory.join("plugins.json"), b"{").unwrap();
    assert!(backend
        .sync_snapshot(None)
        .not_loaded
        .contains(kind::PLUGIN));
    let _ = fs::remove_dir_all(dir);
}
