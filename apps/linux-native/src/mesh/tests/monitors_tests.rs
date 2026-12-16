//! The group 「监测节点」 of the member list: read from the shared layer's `monitors`, shown after the other groups,
//! folded unless a search found one, and counted nowhere.

use super::*;

const ROW: &str = r#"{"id":"m-9","name":"HealthCheckNode","state":"online","connection":"relay","hops":1,"transport":"udp","latencyMs":58}"#;

fn read(text: &str) -> Members {
    Members::read(&serde_json::from_str::<Value>(text).unwrap())
}

#[test]
fn the_monitors_are_read_as_a_group_of_their_own() {
    let members = read(&format!(
        r#"{{"groupBy":"none","groups":[],"monitors":{{"count":2,"matched":1,"open":false,"rows":[{ROW}]}}}}"#
    ));
    let monitors = members.monitors.expect("a group");
    assert_eq!(monitors.count, 2);
    assert!(!monitors.open);
    assert_eq!(monitors.rows.len(), 1);
    assert_eq!(monitors.rows[0].id, "m-9");
    assert!(read(r#"{"groupBy":"none","groups":[]}"#).monitors.is_none());
}

#[test]
fn the_group_is_folded_titled_counted_and_apart_from_the_others() {
    let members = read(&format!(
        r#"{{"groupBy":"none","groups":[{{"key":null,"count":1,"rows":[{{"id":"m-1","name":"fra-border","state":"online","connection":"direct","address":"192.0.2.1/24"}}]}}],
            "monitors":{{"count":1,"matched":1,"open":false,"rows":[{ROW}]}}}}"#
    ));
    for (words, title, count) in [
        (zh(), "监测节点", "1 台"),
        (en(), "Monitor nodes", "1 members"),
    ] {
        let shown = members_shown(&words, &members, &Query::default());
        assert_eq!(shown.groups.len(), 1);
        assert_eq!(shown.groups[0].rows.len(), 1);
        assert_eq!(shown.groups[0].rows[0].name, "fra-border");
        let monitors = shown.monitors.expect("a group");
        assert_eq!(monitors.title.as_deref(), Some(title));
        assert_eq!(monitors.count.as_deref(), Some(count));
        assert_eq!(monitors.key, MONITORS_KEY);
        assert!(!monitors.open);
        assert_eq!(monitors.rows.len(), 1);
        assert_eq!(monitors.rows[0].name, "HealthCheckNode");
        assert!(shown.empty.is_none());
    }
}

#[test]
fn a_search_that_found_a_monitor_opens_the_group() {
    let members = read(&format!(
        r#"{{"groupBy":"none","groups":[],"monitors":{{"count":1,"matched":1,"open":true,"rows":[{ROW}]}}}}"#
    ));
    let shown = members_shown(&en(), &members, &Query::default());
    assert!(shown.monitors.expect("a group").open);
}

#[test]
fn a_list_of_only_monitors_is_not_empty_and_no_group_is_made_without_them() {
    let only = members_shown(
        &en(),
        &read(&format!(
            r#"{{"groupBy":"none","groups":[],"monitors":{{"count":1,"matched":1,"open":false,"rows":[{ROW}]}}}}"#
        )),
        &Query::default(),
    );
    assert!(only.empty.is_none() && only.groups.is_empty() && only.monitors.is_some());
    let none = members_shown(
        &en(),
        &read(r#"{"groupBy":"none","groups":[]}"#),
        &Query::default(),
    );
    assert!(none.monitors.is_none());
    assert_eq!(none.empty, Some(en().get("mesh.members.empty")));
}

#[test]
fn the_demo_variants_add_one_monitor_and_the_others_do_not() {
    let plain = demo::status(Language::English, None)["members"]
        .as_array()
        .unwrap()
        .len();
    for variant in ["monitors", "monitors-open"] {
        assert!(demo::VARIANTS.contains(&variant));
        let members = demo::status(Language::English, Some(variant))["members"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(members.len(), plain + 1);
        let monitor = members.last().unwrap();
        assert_eq!(monitor["name"], "HealthCheckNode");
        assert!(monitor.get("address").is_none());
        assert_eq!(monitor["connection"], "relay");
    }
    assert!(demo::status(Language::English, None)["members"]
        .as_array()
        .unwrap()
        .iter()
        .all(|member| member["name"] != "HealthCheckNode"));
}
