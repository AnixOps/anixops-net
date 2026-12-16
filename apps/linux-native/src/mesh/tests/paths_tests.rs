//! Tests of the paths segment.

use super::*;

fn paths_page(language: Language, answer: &Value) -> PathsShown {
    paths_shown(&Words(language), &Paths::read(answer))
}

#[test]
fn a_detoured_link_and_a_fallen_back_path_are_said_in_every_language() {
    let answer = answers_of(Paths::COMMAND)
        .into_iter()
        .find(|answer| answer["links"].is_array() && answer["custom"].is_array())
        .expect("a sample with links and custom paths");
    let page = paths_page(Language::English, &answer);
    assert_eq!(page.policy, "Lowest latency");
    let link = &page.links[0];
    assert_eq!(link.title, "Europe to Mainland China");
    assert_eq!(link.state, "Detoured");
    assert_eq!(link.state_tone, Tone::Warning);
    assert_eq!(link.via.as_deref(), Some("Via Asia Pacific"));
    assert_eq!(link.borders, "fra-border");
    assert_eq!(link.latency, "210");
    assert_eq!(link.latency_tone, Tone::Warning);
    assert_eq!(link.loss, "12%");
    assert!(page.links_empty.is_none());
    let path = &page.custom[0];
    assert_eq!(path.target, "192.168.20.0/24");
    assert!(path.mono);
    assert_eq!(path.detail.as_deref(), Some("Advertised by ams-gw"));
    assert_eq!(path.via, "This device → sha-host → 192.168.20.0/24");
    assert_eq!(path.state, "Fallen back");
    assert_eq!(path.state_tone, Tone::Warning);
    assert_eq!(path.problem.as_deref(), Some("sha-host unreachable"));

    let chinese = paths_page(Language::Chinese, &answer);
    assert_eq!(chinese.policy, "延迟最低");
    assert_eq!(chinese.links[0].title, "欧洲至中国大陆");
    assert_eq!(chinese.links[0].state, "已绕行");
    assert_eq!(chinese.links[0].via.as_deref(), Some("经亚太"));
    assert_eq!(
        chinese.custom[0].problem.as_deref(),
        Some("sha-host 不可达")
    );
    let traditional = paths_page(Language::TraditionalChinese, &answer);
    assert_eq!(traditional.policy, "延遲最低");
    assert_eq!(traditional.links[0].title, "歐洲至中國大陸");
}

#[test]
fn a_link_that_is_missing_is_a_dash_and_a_path_through_nobody_too() {
    let answer = json!({
        "policy": "hops",
        "links": [{ "from": "eu", "to": "ap", "borders": [], "latencyMs": null, "state": "down" }],
        "custom": [{ "id": "p", "targetKind": "member", "targetLabel": "ams-gw", "via": [], "state": "active" }],
    });
    let page = paths_page(Language::English, &answer);
    assert_eq!(page.policy, "Fewest hops");
    let link = &page.links[0];
    assert_eq!(link.state, "Down");
    assert_eq!(link.state_tone, Tone::Danger);
    assert_eq!(link.via, None);
    assert_eq!(link.borders, UNKNOWN);
    assert_eq!(link.latency, UNKNOWN);
    assert_eq!(link.loss, UNKNOWN);
    let path = &page.custom[0];
    assert!(!path.mono);
    assert_eq!(path.via, "This device → ams-gw");
    assert_eq!(path.state, "Active");
    assert_eq!(path.state_tone, Tone::Good);
    assert_eq!(path.problem, None);
}

#[test]
fn a_device_managed_network_lists_its_paths_without_a_way_to_change_them() {
    let managed = |flag: Option<bool>| {
        let mut answer = json!({
            "policy": "hops",
            "links": null,
            "custom": [{ "id": "p-1", "targetKind": "subnet", "target": "10.8.0.0/24", "via": [] }],
        });
        if let Some(flag) = flag {
            answer["deviceManaged"] = json!(flag);
        }
        paths_page(Language::Chinese, &answer)
    };
    let page = managed(Some(true));
    assert!(page.read_only);
    assert_eq!(
        page.managed_note.as_deref(),
        Some("此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。")
    );
    assert_eq!(page.custom.len(), 1);
    // Missing (an older engine) and `false` offer the actions.
    for page in [managed(Some(false)), managed(None)] {
        assert!(!page.read_only);
        assert_eq!(page.managed_note, None);
    }
    let answer = json!({ "policy": "latency", "deviceManaged": true });
    assert!(Paths::read(&answer).device_managed);
    // The refused change reads as the same sentence.
    assert_eq!(
        failure(&Words(Language::English), Some("managed_owner_conflict")),
        "This network is managed by device configuration. Routing policy and custom paths can be changed only in the management console."
    );
}

#[test]
fn a_network_that_is_not_saved_lists_its_paths_read_only_with_its_own_note() {
    let page = |extra: Value| {
        let mut answer = json!({
            "policy": "hops",
            "links": null,
            "custom": [{ "id": "p-1", "targetKind": "subnet", "target": "10.8.0.0/24", "via": [] }],
        });
        for (name, value) in extra.as_object().unwrap() {
            answer[name] = value.clone();
        }
        paths_page(Language::Chinese, &answer)
    };
    let page_not_saved = page(json!({ "notSaved": true }));
    assert!(page_not_saved.read_only);
    assert_eq!(
        page_not_saved.managed_note.as_deref(),
        Some("此网络来自配置文件，选路策略与自定义路径需在配置文件中修改。")
    );
    // Device configuration wins when both hold; neither is editable.
    let both = page(json!({ "deviceManaged": true, "notSaved": true }));
    assert!(both.read_only);
    assert_eq!(
        both.managed_note.as_deref(),
        Some("此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。")
    );
    let editable = page(json!({ "notSaved": false }));
    assert!(!editable.read_only);
    assert_eq!(editable.managed_note, None);
    assert_eq!(read_only_note(false, false), None);
}

#[test]
fn no_links_and_no_custom_paths_are_empty_sections_with_a_reason() {
    let answer = answers_of(Paths::COMMAND)
        .into_iter()
        .find(|answer| answer["links"].is_null())
        .expect("a sample without links");
    let page = paths_page(Language::English, &answer);
    assert_eq!(page.policy, "Fewest hops");
    assert!(page.links.is_empty() && page.custom.is_empty());
    assert_eq!(page.links_empty.as_deref(), Some("No cross-region links"));
    assert_eq!(page.custom_empty.as_deref(), Some("No custom paths"));
    assert_eq!(
        paths_page(Language::Chinese, &answer)
            .links_empty
            .as_deref(),
        Some("暂无跨区链路")
    );
}

#[test]
fn custom_path_support_is_distinct_from_an_empty_table() {
    for answer in [json!({}), json!({"custom": null}), json!({"custom": 1})] {
        let shown = paths_page(Language::English, &answer);
        assert!(shown.custom.is_empty());
        assert!(!shown.custom_supported);
    }
    let empty = paths_page(Language::English, &json!({"custom": []}));
    assert!(empty.custom.is_empty());
    assert!(empty.custom_supported);
}

#[test]
fn the_tables_of_paths_sort_with_what_is_down_or_missing_last() {
    let base = demo::status(Language::English, Some("paths"));
    let page = paths_page(
        Language::English,
        &json!({ "policy": "latency", "links": base["links"], "custom": null }),
    );
    let titles =
        |rows: Vec<&LinkShown>| rows.iter().map(|row| row.title.clone()).collect::<Vec<_>>();
    // The link that is down is last whichever way the latency goes.
    let up = titles(page.sorted_links(Some("latency"), false));
    let down = titles(page.sorted_links(Some("latency"), true));
    assert_eq!(up.len(), 2);
    assert_eq!(up, down);
    assert!(page.sorted_links(Some("loss"), false)[1].down);
    assert_eq!(page.sorted_links(None, false)[0].title, page.links[0].title);

    let custom = |via: &str, target: &str| CustomShown {
        id: target.to_owned(),
        target: target.to_owned(),
        mono: false,
        detail: None,
        via: via.to_owned(),
        state: "Active".to_owned(),
        state_tone: Tone::Good,
        problem: None,
        note: None,
    };
    let mut page = page;
    page.custom = vec![custom(UNKNOWN, "b"), custom("m-3", "c"), custom("m-1", "a")];
    let ids = |rows: Vec<&CustomShown>| rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(page.sorted_custom(Some("via"), false)), ["a", "c", "b"]);
    assert_eq!(ids(page.sorted_custom(Some("via"), true)), ["c", "a", "b"]);
    assert_eq!(
        ids(page.sorted_custom(Some("target"), true)),
        ["c", "b", "a"]
    );
}

#[test]
fn a_question_that_failed_or_a_network_still_joining_is_said_not_left_blank() {
    let words = en();
    let failed = SubnetsShown::failed(words.get("mesh.error.subnets"));
    assert_eq!(
        failed.failure.as_deref(),
        Some("The subnets could not be read.")
    );
    assert!(failed.rows.is_empty() && failed.empty.is_none());
    let failed = PathsShown::failed(words.get("mesh.error.paths"));
    assert_eq!(
        failed.failure.as_deref(),
        Some("The paths could not be read.")
    );
    assert_eq!(Words(Language::Chinese).get("mesh.retry"), "重试");
}

#[test]
fn the_paths_variant_of_the_demo_has_the_links_and_paths_the_view_needs() {
    let base = demo::status(Language::English, None);
    // Every demo has the two links; the variant adds the custom paths.
    assert_eq!(base["links"].as_array().map(Vec::len), Some(2));
    assert_eq!(base["paths"], Value::Null);
    let paths = demo::status(Language::English, Some("paths"));
    assert_eq!(paths["links"].as_array().map(Vec::len), Some(2));
    assert_eq!(paths["paths"].as_array().map(Vec::len), Some(4));
    let first_target = &paths["paths"][0]["target"]["subnet"];
    assert_eq!(&paths["members"][1]["subnets"][1], first_target);
    assert!(demo::VARIANTS.contains(&"paths"));
}

#[test]
fn bidirectional_paths_are_marked_and_say_what_became_of_new_connections() {
    use serde_json::json;
    let words = Words(Language::Chinese);
    let mut snapshot = json!({
        "network": {"id": "office", "state": "joined", "security": "forward_secrecy"},
        "self": {"id": "m-self", "name": "par-pc", "role": "server"},
        "members": [
            {"id": "m-1", "name": "fra-gw", "role": "server", "state": "online", "connection": "direct"},
        ],
        "paths": [
            {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "state": "fallback",
             "reason": "bidirectional_capacity", "unreachable": "m-1", "bidirectional": true},
            {"id": "p-2", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-1"], "state": "active"},
            {"id": "p-3", "target": {"subnet": "203.0.113.0/24"}, "via": ["m-1"], "state": "first_hop_only",
             "reason": "unsupported", "unreachable": "m-1", "bidirectional": true},
        ],
    });
    let caps = json!({"capabilities": {"mesh": true, "mesh_features": ["mesh_path_bidirectional"],
        "mesh_commands": ["mesh_set_paths"]}});
    let answer = json!({
        "policy": "latency", "links": null,
        "custom": [
            {"id": "p-1", "targetKind": "subnet", "target": "192.0.2.0/24", "via": ["fra-gw"], "state": "fallback",
             "reason": "bidirectional_capacity", "unreachable": "fra-gw"},
            {"id": "p-2", "targetKind": "subnet", "target": "198.51.100.0/24", "via": ["fra-gw"], "state": "active"},
            {"id": "p-3", "targetKind": "subnet", "target": "203.0.113.0/24", "via": ["fra-gw"], "state": "first_hop_only",
             "reason": "unsupported", "unreachable": "fra-gw"},
        ],
    });
    crate::mesh::bidirectional::attach(&mut snapshot, Some(&caps));
    let mut page = paths_shown(&words, &Paths::read(&answer));
    let one_way = page.custom[1].clone();
    crate::mesh::bidirectional::apply(&words, &mut page, &snapshot);
    // A one-way path is left as it was.
    assert_eq!(page.custom[1], one_way);
    let capacity = &page.custom[0];
    assert_eq!(capacity.state, "双向不可用");
    assert!(capacity.detail.as_deref().unwrap().ends_with("双向"));
    let problem = capacity.problem.as_deref().unwrap();
    assert!(problem.contains("fra-gw 的转换容量不足"), "{problem}");
    assert!(
        problem.contains("新连接被拒，已有映射继续使用"),
        "{problem}"
    );
    // First hop only is never drawn as in effect.
    let first = &page.custom[2];
    assert_eq!(first.state, words.get("mesh.mark.first_hop_only"));
    assert_ne!(first.state_tone, Tone::Good);
    assert!(!first.state.contains("双向已生效"));
}

#[test]
fn a_bidirectional_path_lists_each_destination_result_and_the_notes_in_its_detail() {
    use serde_json::json;
    let words = Words(Language::Chinese);
    let mut snapshot = json!({
        "network": {"id": "office", "state": "joined", "security": "forward_secrecy"},
        "self": {"id": "m-self", "name": "par-pc", "role": "server"},
        "members": [
            {"id": "m-1", "name": "fra-gw", "role": "server", "state": "online", "connection": "direct"},
        ],
        // 192.0.2.9 is an external host behind a bridge: the path to its subnet gets the bridge note.
        "subnets": [{"cidr": "192.0.2.9/32", "kind": "external", "state": "ok", "route": "mesh"}],
        "paths": [
            {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "state": "mixed", "bidirectional": true,
             "destinationStates": [
                {"gateway": "m-1", "state": "fallback", "reason": "bidirectional_capacity", "unreachable": "m-1", "count": 2},
                {"gateway": "m-1", "state": "fallback", "reason": "bidirectional_denied", "unreachable": "m-1", "count": 1},
             ]},
            {"id": "p-2", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-1"], "state": "active", "bidirectional": true},
        ],
    });
    let caps = json!({"capabilities": {"mesh": true, "mesh_features": ["mesh_path_bidirectional"],
        "mesh_commands": ["mesh_set_paths"]}});
    let answer = json!({
        "policy": "latency", "links": null,
        "custom": [
            {"id": "p-1", "targetKind": "subnet", "target": "192.0.2.0/24", "via": ["fra-gw"], "state": "active"},
            {"id": "p-2", "targetKind": "subnet", "target": "198.51.100.0/24", "via": ["fra-gw"], "state": "active"},
        ],
    });
    crate::mesh::bidirectional::attach(&mut snapshot, Some(&caps));
    let mut page = paths_shown(&words, &Paths::read(&answer));
    crate::mesh::bidirectional::apply(&words, &mut page, &snapshot);
    let problem = page.custom[0].problem.as_deref().unwrap();
    assert!(problem.contains("双向不可用"), "{problem}");
    assert!(
        problem.contains("新连接被拒，已有映射继续使用"),
        "{problem}"
    );
    assert!(problem.contains("新连接改用默认路径"), "{problem}");
    let note = page.custom[0].note.as_deref().unwrap();
    for key in [
        "mesh.path.bidirectional_source",
        "mesh.path.bidirectional_bridge",
        "mesh.path.bidirectional_reply",
        "mesh.path.bidirectional_mtu",
    ] {
        assert!(note.contains(&words.get(key)), "{key}: {note}");
    }
    // Without a bridge the bridge note is left out.
    let plain = page.custom[1].note.as_deref().unwrap();
    let bridge = words.get("mesh.path.bidirectional_bridge");
    assert!(!plain.contains(&bridge), "{plain}");
    let mtu = words.get("mesh.path.bidirectional_mtu");
    assert!(plain.contains(&mtu), "{plain}");
}

#[test]
fn the_bidirectional_demo_has_a_path_in_effect_one_that_fell_back_and_two_grants() {
    use serde_json::json;
    let words = Words(Language::Chinese);
    assert!(demo::VARIANTS.contains(&"bidirectional"));
    let mut snapshot = demo::status(Language::Chinese, Some("bidirectional"));
    let caps = json!({"capabilities": {"mesh": true, "mesh_features": ["mesh_path_bidirectional"],
        "mesh_commands": ["mesh_set_paths", "mesh_set_bidirectional_waypoint"]}});
    crate::mesh::bidirectional::attach(&mut snapshot, Some(&caps));
    let view = crate::mesh::bidirectional::view(&snapshot);
    let rows = view["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["stateKey"], "mesh.path.bidirectional_active");
    assert_eq!(rows[1]["stateKey"], "mesh.path.bidirectional_fallback");
    assert_eq!(
        rows[1]["problem"]["key"],
        "mesh.path.bidirectional_unavailable"
    );
    let offered = crate::mesh_own::waypoint_shown(&words, &snapshot);
    let waypoint = offered.expect("the setting is offered");
    assert!(waypoint.enabled && waypoint.can_edit);
    let named: Vec<(&str, &str)> = waypoint
        .grants
        .iter()
        .map(|grant| (grant.name.as_str(), grant.target.as_str()))
        .collect();
    assert_eq!(
        named,
        [("fra-border", "192.0.2.0/24"), ("ams-gw", "10.144.144.12")]
    );
    assert_eq!(waypoint.members.len(), 2);
}

#[test]
fn the_empty_bidirectional_demo_has_the_setting_and_no_grant() {
    use serde_json::json;
    let words = Words(Language::Chinese);
    assert!(demo::VARIANTS.contains(&"bidirectional-empty"));
    let mut snapshot = demo::status(Language::Chinese, Some("bidirectional-empty"));
    let caps = json!({"capabilities": {"mesh": true, "mesh_features": ["mesh_path_bidirectional"],
        "mesh_commands": ["mesh_set_paths", "mesh_set_bidirectional_waypoint"]}});
    crate::mesh::bidirectional::attach(&mut snapshot, Some(&caps));
    let waypoint =
        crate::mesh_own::waypoint_shown(&words, &snapshot).expect("the setting is offered");
    assert!(waypoint.enabled && waypoint.can_edit);
    assert!(waypoint.grants.is_empty());
    // Members with a verified key are there to be granted: the first grant can be added.
    assert_eq!(waypoint.members.len(), 2);
}
