use client_sync::{kind, record_id, Clock, Document, LocalRecord, LocalSet};

use super::*;

const LIST: &str = "https://rules.example/list.txt";
const PLUGIN: &str = "https://plugins.example/a.plugin";

pub(super) fn empty_parts() -> Value {
    json!({
        "dns": { "preset": null, "settings": {} },
        "sources": [],
        "pastedSources": [],
        "rules": { "kinds": ["DOMAIN", "DOMAIN-SUFFIX", "RULE-SET"], "list": [] },
        "plugins": [],
    })
}

fn row(kind: &str, value: &str, policy: &str, enabled: bool) -> Value {
    json!({ "kind": kind, "value": value, "policy": policy, "noResolve": false, "enabled": enabled })
}

impl Fake {
    pub(super) fn check(&self, request: &Value) -> Value {
        let rows = request["rules"].as_array().unwrap();
        let refused: Vec<usize> = (0..rows.len())
            .filter(|index| {
                let value = rows[*index]["value"].as_str().unwrap();
                self.refuses.iter().any(|refused| refused == value)
            })
            .collect();
        json!({ "ok": { "refused": refused } })
    }

    pub(super) fn apply_parts(&mut self, request: &Value) {
        for part in ["sources", "pastedSources"] {
            let changes = &request[part];
            let rows = self.parts[part].as_array_mut().unwrap();
            let listed = |name: &str| changes[name].as_array().cloned().unwrap_or_default();
            rows.retain(|row| !listed("remove").contains(&row["id"]));
            for update in listed("update") {
                let row = rows.iter_mut().find(|row| row["id"] == update["id"]);
                *row.unwrap() = update;
            }
            for mut added in listed("add") {
                added["id"] = json!(format!("row-{}-{}", self.revision, rows.len()));
                rows.push(added);
            }
        }
        if request["rules"].is_array() {
            self.parts["rules"]["list"] = request["rules"].clone();
        }
        let dns = &request["dns"];
        for name in ["preset", "settings", "texts"] {
            if !dns[name].is_null() {
                self.parts["dns"][name] = dns[name].clone();
            }
        }
        let plugins = &request["plugins"];
        let urls = self.parts["plugins"].as_array_mut().unwrap();
        if let Some(removed) = plugins["remove"].as_array() {
            urls.retain(|url| !removed.contains(url));
        }
        urls.extend(plugins["add"].as_array().into_iter().flatten().cloned());
    }

    fn edit(&mut self, part: &str, value: Value) {
        self.parts[part] = value;
        self.revision += 1;
    }

    fn rules(&self) -> Vec<(String, bool)> {
        let list = self.parts["rules"]["list"].as_array().unwrap();
        list.iter()
            .map(|row| {
                let value = row["value"].as_str().unwrap().to_string();
                (value, row["enabled"].as_bool().unwrap())
            })
            .collect()
    }
}

fn dns_parts() -> Value {
    json!({
        "preset": "custom",
        "settings": {
            "servers": [{ "name": "ali", "url": "https://223.5.5.5/dns-query", "via": "direct" }],
            "hosts": { "nas.example": ["192.168.1.2"] },
        },
    })
}

fn filled(app: &mut Fake) {
    let source = json!({ "id": "s1", "url": "https://sub.example/a", "name": "Home" });
    app.edit("sources", json!([source]));
    let pasted = json!({ "id": "p1", "content": "ss://example", "replaces": [] });
    app.edit("pastedSources", json!([pasted]));
    let rules = [
        row("DOMAIN", "a.example", "DIRECT", true),
        row("DOMAIN", "off.example", "REJECT", false),
        row("RULE-SET", LIST, "PROXY", true),
    ];
    let kinds = empty_parts()["rules"]["kinds"].clone();
    app.edit("rules", json!({ "kinds": kinds, "list": rules }));
    app.edit("dns", dns_parts());
    app.edit("plugins", json!([PLUGIN]));
}

#[test]
fn every_mapped_kind_reaches_another_device_and_settles() {
    let server = MemoryStorage::new();
    let a = device("kinds-a", &server);
    filled(&mut a.fake());
    a.enable();
    let b = device("kinds-b", &server);
    b.enable();
    {
        let app = b.fake();
        assert_eq!(app.parts["sources"][0]["url"], "https://sub.example/a");
        assert_eq!(app.parts["sources"][0]["name"], "Home");
        assert_eq!(app.parts["pastedSources"][0]["content"], "ss://example");
        let expected = [("a.example", true), ("off.example", false), (LIST, true)];
        assert_eq!(app.rules(), expected.map(|(v, on)| (v.to_string(), on)));
        assert_eq!(app.parts["dns"]["preset"], "custom");
        assert_eq!(app.parts["dns"]["settings"]["servers"][0]["via"], "direct");
        // The address alone: nothing says it is on.
        assert_eq!(app.parts["plugins"], json!([PLUGIN]));
        let applies = app.applies.clone();
        assert_eq!(
            applies[0]["plugins"],
            json!({ "add": [PLUGIN], "remove": [] })
        );
    }
    let applied = b.fake().applies.len();
    b.sync();
    a.sync();
    assert_eq!(b.fake().applies.len(), applied);
    assert!(a.fake().applies.is_empty());
}

#[test]
fn a_reset_or_unreadable_part_deletes_nothing() {
    let server = MemoryStorage::new();
    let a = device("reset-a", &server);
    filled(&mut a.fake());
    a.enable();
    let b = device("reset-b", &server);
    b.enable();
    {
        // Sources read as empty from a store never saved, the rules are unreadable, DNS is left out.
        let mut app = b.fake();
        app.edit("sources", json!([]));
        app.edit("unsaved", json!(["source"]));
        app.edit("notLoaded", json!(["rule"]));
        app.edit("rules", json!({ "kinds": [], "list": [] }));
        app.edit("dns", Value::Null);
    }
    ok(anixops_sync_local_changed(b.handle));
    b.sync();
    a.sync();
    // The lost store is filled again.
    assert_eq!(b.fake().parts["sources"][0]["url"], "https://sub.example/a");
    let app = a.fake();
    assert!(app.applies.is_empty());
    assert_eq!(app.parts["sources"].as_array().unwrap().len(), 1);
    assert_eq!(app.rules().len(), 3);
    assert_eq!(app.parts["dns"], dns_parts());
}

#[test]
fn an_item_added_after_a_reset_deletes_nothing() {
    let server = MemoryStorage::new();
    let a = device("readded-a", &server);
    filled(&mut a.fake());
    a.enable();
    let b = device("readded-b", &server);
    b.enable();
    {
        let mut app = b.fake();
        app.edit("sources", json!([]));
        app.edit("unsaved", json!(["source"]));
        // Nothing is put back before the user adds something.
        app.edit_before_apply = true;
    }
    b.sync();
    assert_eq!(b.fake().parts["sources"], json!([]));
    {
        let mut app = b.fake();
        let added = json!({ "id": "s2", "url": "https://sub.example/b" });
        app.edit("sources", json!([added]));
        app.edit("unsaved", json!([]));
    }
    b.sync();
    a.sync();
    assert_eq!(a.fake().parts["sources"].as_array().unwrap().len(), 2);
    assert_eq!(b.fake().parts["sources"].as_array().unwrap().len(), 2);
}

#[test]
fn a_first_join_with_an_unsaved_dns_store_takes_the_settings() {
    let server = MemoryStorage::new();
    let a = device("unsaved-a", &server);
    filled(&mut a.fake());
    a.enable();
    let b = device("unsaved-b", &server);
    b.fake().edit("unsaved", json!(["setting"]));
    b.enable();
    assert_eq!(b.fake().parts["dns"]["preset"], "custom");
    assert_eq!(
        b.fake().parts["dns"]["settings"]["servers"][0]["name"],
        "ali"
    );
    b.sync();
    a.sync();
    assert!(a.fake().applies.is_empty());
}

#[test]
fn a_rule_the_app_refuses_or_cannot_hold_is_carried_along() {
    let server = MemoryStorage::new();
    let a = device("refused-a", &server);
    let kinds = ["DOMAIN", "DOMAIN-KEYWORD"];
    let rules = [
        row("DOMAIN", "good.example", "DIRECT", true),
        row("DOMAIN", "bad.example", "DIRECT", true),
        row("DOMAIN-KEYWORD", "ads", "REJECT", true),
    ];
    a.fake()
        .edit("rules", json!({ "kinds": kinds, "list": rules }));
    a.enable();
    let b = device("refused-b", &server);
    b.fake().refuses.push("bad.example".to_string());
    b.enable();
    assert_eq!(b.fake().rules(), [("good.example".to_string(), true)]);
    let status = b.sync().to_string();
    let left_out = |line: &str| status.contains(&record_id(kind::RULE, &[line]));
    assert!(left_out("DOMAIN,bad.example,DIRECT"));
    assert!(left_out("DOMAIN-KEYWORD,ads,REJECT"));
    assert!(!left_out("DOMAIN,good.example,DIRECT"));
    a.sync();
    assert_eq!(a.fake().rules().len(), 3);
    assert!(a.fake().applies.is_empty());
}

#[test]
fn dns_the_app_cannot_hold_is_not_taken() {
    let text = json!({
        "servers": "# mine\na = 1.1.1.1, fallback\nb = 8.8.8.8, fallback",
        "rules": "",
        "hosts": "",
    });
    let held = json!({ "preset": "custom", "settings": {} });
    let settings = |dns: Value| {
        let snapshot: crate::records::AppSnapshot = serde_json::from_value(json!({
            "revision": 0,
            "switches": { "blockQuic": false, "autoUpdate": true, "autoSelectFastest": false },
            "dns": dns,
        }))
        .unwrap();
        snapshot
    };
    let payload = json!({ "name": "dns-custom", "value": text });
    let record = LocalRecord::new(kind::SETTING, &["dns-custom"], payload);
    let mut replica = Document::default();
    let mut clock = Clock::new("other");
    let local = LocalSet::new(vec![record]);
    let managed = crate::records::managed();
    client_sync::join(&local, &mut replica, &[], &managed, &mut clock, 1).apply_to(&mut replica);
    let records: Vec<_> = replica.records().collect();
    let changes = settings(held).changes(&records, None, &BTreeSet::new(), &BTreeSet::new());
    assert!(changes.nothing());
    // Nor is the choice of them that came along.
    let payload = json!({ "name": "dns-preset", "value": "custom" });
    let preset = LocalRecord::new(kind::SETTING, &["dns-preset"], payload);
    let local = LocalSet::new(vec![preset]);
    client_sync::join(&local, &mut replica, &[], &managed, &mut clock, 2).apply_to(&mut replica);
    let records: Vec<_> = replica.records().collect();
    let unchosen = json!({ "preset": "system", "settings": {} });
    let changes = settings(unchosen).changes(&records, None, &BTreeSet::new(), &BTreeSet::new());
    assert!(changes.nothing());

    // A field of another type is not read as empty, which would clear the servers held here.
    let payload = json!({ "name": "dns-custom", "value": { "servers": 5 } });
    let record = LocalRecord::new(kind::SETTING, &["dns-custom"], payload);
    let mut other = Document::default();
    let local = LocalSet::new(vec![record]);
    client_sync::join(&local, &mut other, &[], &managed, &mut clock, 3).apply_to(&mut other);
    let records: Vec<_> = other.records().collect();
    let filled = settings(dns_parts());
    let changes = filled.changes(&records, None, &BTreeSet::new(), &BTreeSet::new());
    assert!(changes.nothing());

    // Two fallback servers cannot be written back either: the settings are unread, not empty.
    let unrepresentable = json!({ "settings": { "servers": [], "default": "gone" } });
    let snapshot = settings(unrepresentable).records(None, &BTreeSet::new());
    assert!(snapshot.not_loaded.contains(kind::SETTING));
}

#[test]
fn kept_dns_texts_are_sent_while_they_say_the_same() {
    let value = |texts: &str| {
        let mut dns = dns_parts();
        dns["texts"] = json!({
            "servers": texts,
            "rules": "",
            "hosts": "nas.example = 192.168.1.2",
        });
        let snapshot: crate::records::AppSnapshot = serde_json::from_value(json!({
            "revision": 0,
            "switches": { "blockQuic": false, "autoUpdate": true, "autoSelectFastest": false },
            "dns": dns,
        }))
        .unwrap();
        let id = record_id(kind::SETTING, &["dns-custom"]);
        let records = snapshot.records(None, &BTreeSet::new());
        records.items[&id].payload["value"]["servers"].clone()
    };
    let kept = "# home\nali = https://223.5.5.5/dns-query, direct";
    assert_eq!(value(kept), kept);
    let rendered = "ali = https://223.5.5.5/dns-query, direct\n";
    assert_eq!(value("ali = 1.1.1.1"), rendered);
}

#[test]
fn a_kept_rule_line_is_matched_without_regard_to_meaningless_case() {
    let sent = |value: &str, kind_of: &str| {
        let snapshot: crate::records::AppSnapshot = serde_json::from_value(json!({
            "revision": 0,
            "rules": { "kinds": [], "list": [{
                "kind": kind_of, "value": value, "policy": "DIRECT", "enabled": true,
                "text": format!("{kind_of},Example.COM,DIRECT"),
            }] },
        }))
        .unwrap();
        let records = snapshot.records(None, &BTreeSet::new());
        let item = records.items.into_values().next().unwrap();
        item.payload["line"].clone()
    };
    assert_eq!(sent("example.com", "DOMAIN"), "DOMAIN,Example.COM,DIRECT");
    // A user agent's case is part of it.
    assert_eq!(
        sent("example.com", "USER-AGENT"),
        "USER-AGENT,example.com,DIRECT"
    );
}
