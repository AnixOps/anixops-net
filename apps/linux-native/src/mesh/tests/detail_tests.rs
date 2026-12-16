//! Tests of the detail pane.

use super::*;

fn fact<'a>(detail: &'a DetailShown, key: &str) -> &'a DetailFact {
    detail
        .sections
        .iter()
        .flat_map(|section| section.facts.iter())
        .find(|fact| fact.key == key)
        .unwrap_or_else(|| panic!("a {key} line"))
}

fn direct_of(object: Value) -> Direct {
    Direct::read(&json!({ "id": "m-1", "direct": object })).expect("a direct object")
}

#[test]
fn a_direct_object_is_read_with_its_state_reason_failures_and_method() {
    assert_eq!(
        direct_of(
            json!({"state": "backoff", "reason": "punch_failed", "failures": 3, "method": null})
        ),
        Direct {
            state: "backoff".into(),
            reason: Some("punch_failed".into()),
            failures: 3,
            method: None,
        }
    );
    assert_eq!(
        direct_of(json!({"state": "connected", "reason": null, "failures": 0, "method": "punch"}))
            .method,
        Some("punch".into())
    );
    // A failure count that is missing or below zero reads as none.
    assert_eq!(direct_of(json!({"state": "trying"})).failures, 0);
    assert_eq!(
        direct_of(json!({"state": "backoff", "failures": -4})).failures,
        0
    );
}

#[test]
fn nothing_is_shown_when_the_kernel_does_not_say_or_says_something_unknown() {
    let words = Words(Language::English);
    // An older kernel: no `direct` at all.
    let older = json!({"id": "m-1", "name": "a", "connection": "relay"});
    assert_eq!(Direct::read(&older), None);
    assert!(direct_facts(&words, &older).is_empty());
    // Not an object, no state, or a state of a later version: no line, and no error.
    for direct in [
        json!(null),
        json!(3),
        json!("x"),
        json!({}),
        json!({"state": ""}),
        json!({"state": "paused"}),
    ] {
        assert!(
            direct_facts(&words, &json!({"id": "m-1", "direct": direct})).is_empty(),
            "{direct}"
        );
    }
}

#[test]
fn every_state_has_a_sentence_in_every_language() {
    let direct = |state: &str, method: Option<&str>, failures: i64| Direct {
        state: state.into(),
        reason: None,
        failures,
        method: method.map(str::to_owned),
    };
    for language in Language::ALL {
        let words = Words(language);
        let said = |direct: &Direct, id: &str| {
            assert_eq!(direct.state_text(&words), Some(words.get(id)), "{id}");
        };
        said(&direct("connected", None, 0), "mesh.direct.connected");
        said(
            &direct("connected", Some("other"), 0),
            "mesh.direct.connected",
        );
        said(
            &direct("connected", Some("listener"), 0),
            "mesh.direct.connected_listener",
        );
        said(
            &direct("connected", Some("punch"), 0),
            "mesh.direct.connected_punch",
        );
        said(&direct("trying", None, 0), "mesh.direct.trying");
        said(&direct("disabled", None, 0), "mesh.direct.disabled");
        said(
            &direct("not_attempted", None, 0),
            "mesh.direct.not_attempted",
        );
        said(&direct("backoff", None, 0), "mesh.direct.backoff_wait");
        assert_eq!(
            direct("backoff", None, 3).state_text(&words),
            Some(words.fmt("mesh.direct.backoff", &["3"]))
        );
    }
    let english = Words(Language::English);
    assert_eq!(
        direct("backoff", None, 3).state_text(&english).as_deref(),
        Some("Waiting to retry (failure 3)")
    );
    assert_eq!(
        direct("backoff", None, 3)
            .state_text(&Words(Language::Chinese))
            .as_deref(),
        Some("等待重试（第 3 次失败）")
    );
    assert_eq!(
        direct("backoff", None, 3)
            .state_text(&Words(Language::TraditionalChinese))
            .as_deref(),
        Some("等待重試（第 3 次失敗）")
    );
    assert_eq!(direct("paused", None, 0).state_text(&english), None);
}

#[test]
fn the_reasons_are_said_only_where_they_explain_why_there_is_no_direct_link() {
    let english = Words(Language::English);
    let with = |state: &str, reason: &str| Direct {
        state: state.into(),
        reason: Some(reason.into()),
        failures: 1,
        method: None,
    };
    for language in Language::ALL {
        let words = Words(language);
        for (state, reason) in [
            ("disabled", "peer_disable_p2p"),
            ("disabled", "symmetric_nat"),
            ("backoff", "punch_failed"),
            ("backoff", "no_candidates"),
            ("backoff", "nat_unknown"),
            ("not_attempted", "on_demand_idle"),
        ] {
            assert_eq!(
                with(state, reason).reason_text(&words),
                Some(words.get(&format!("mesh.direct.reason.{reason}")))
            );
        }
    }
    assert_eq!(
        with("disabled", "peer_disable_p2p")
            .reason_text(&english)
            .as_deref(),
        Some("The member does not accept direct connections")
    );
    assert_eq!(
        with("disabled", "symmetric_nat")
            .reason_text(&Words(Language::Chinese))
            .as_deref(),
        Some("双方都在对称 NAT 后")
    );
    // A reason without a sentence, and a reason on a state that has nothing to explain, are left out.
    assert_eq!(
        with("backoff", "all_candidates_failed").reason_text(&english),
        None
    );
    assert_eq!(
        with("connected", "punch_failed").reason_text(&english),
        None
    );
    assert_eq!(with("trying", "no_candidates").reason_text(&english), None);
}

#[test]
fn the_pane_of_a_member_gets_the_direct_line_and_its_reason() {
    let words = Words(Language::English);
    let waiting = direct_facts(
        &words,
        &json!({"direct": {"state": "backoff", "reason": "punch_failed", "failures": 2, "method": null}}),
    );
    let keys: Vec<&str> = waiting.iter().map(|fact| fact.key).collect();
    assert_eq!(keys, ["direct", "direct_reason"]);
    assert_eq!(waiting[0].label, "Direct connection");
    assert_eq!(
        waiting[0].value.as_deref(),
        Some("Waiting to retry (failure 2)")
    );
    assert_eq!(waiting[1].label, "Reason");
    assert_eq!(waiting[1].value.as_deref(), Some("Hole punching failed"));
    let connected = direct_facts(
        &words,
        &json!({"direct": {"state": "connected", "method": "listener"}}),
    );
    assert_eq!(connected.len(), 1);
    assert_eq!(
        connected[0].value.as_deref(),
        Some("Connected directly (listening port)")
    );
}

#[test]
fn the_demo_pane_of_a_relayed_member_says_why_it_is_not_direct() {
    let snapshot = demo::status(Language::English, None);
    let status = Status::read(&snapshot);
    let members = Members::read(&json!({
        "groupBy": "none",
        "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
            "id": "m-2", "name": "ams-gw", "role": "gateway", "state": "online",
            "connection": "relay", "hops": 1, "transport": "udp", "latencyMs": 24, "tone": "fast",
        }] }],
    }));
    let row = members.groups[0].rows[0].clone();
    let detail = detail_for_member(&Words(Language::English), &row, &status);
    let path = detail
        .sections
        .iter()
        .find(|section| section.key == "path")
        .expect("the path section");
    let keys: Vec<&str> = path.facts.iter().map(|fact| fact.key).collect();
    assert_eq!(
        keys,
        [
            "connection",
            "path_state",
            "direct",
            "direct_reason",
            "latency"
        ]
    );
    assert_eq!(
        fact(&detail, "direct").value.as_deref(),
        Some("Waiting to retry (failure 2)")
    );
}

#[test]
fn the_nat_type_is_named_and_an_unknown_one_is_left_out() {
    for language in Language::ALL {
        let words = Words(language);
        for kind in ["open", "cone", "symmetric", "unknown"] {
            assert_eq!(
                nat_text(&words, Some(kind)),
                Some(words.get(&format!("mesh.nat.{kind}")))
            );
        }
    }
    assert_eq!(
        nat_text(&Words(Language::English), Some("open")).as_deref(),
        Some("Public")
    );
    assert_eq!(
        nat_text(&Words(Language::Chinese), Some("cone")).as_deref(),
        Some("锥形")
    );
    assert_eq!(nat_text(&Words(Language::English), Some("double")), None);
    assert_eq!(nat_text(&Words(Language::English), None), None);
}

#[test]
fn a_members_detail_has_state_domain_address_role_region_and_path() {
    let snapshot = demo::status(Language::English, None);
    let status = Status::read(&snapshot);
    let members = Members::read(&json!({
        "groupBy": "none",
        "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
            "id": "m-2", "name": "ams-gw", "role": "gateway", "state": "online",
            "address": "10.144.144.2/24", "domain": "ams-gw.eu.mesh.internal",
            "connection": "relay", "hops": 1, "transport": "udp", "latencyMs": 24, "tone": "fast",
            "children": [{ "kind": "subnet", "name": "192.168.20.0/24" }],
            "marks": ["unmanaged"],
        }] }],
    }));
    let row = members.groups[0].rows[0].clone();
    let detail = detail_for_member(&Words(Language::English), &row, &status);
    assert_eq!(detail.key, "member:m-2");
    assert_eq!(detail.heading, "Member details");
    assert_eq!(detail.title, "ams-gw");
    let state = fact(&detail, "state");
    assert_eq!(state.value.as_deref(), Some("Online"));
    assert_eq!(state.dot, Some(Tone::Good));
    // The domain and the address are what the page copies, in the address font.
    let domain = fact(&detail, "domain");
    assert_eq!(domain.value.as_deref(), Some("ams-gw.eu.mesh.internal"));
    assert!(domain.mono && domain.stacked());
    assert_eq!(domain.copy.as_deref(), Some("Copy internal domain name"));
    let address = fact(&detail, "address");
    assert_eq!(address.value.as_deref(), Some("10.144.144.2/24"));
    assert_eq!(address.copy.as_deref(), Some("Copy virtual address"));
    assert_eq!(fact(&detail, "role").value.as_deref(), Some("Gateway"));
    // The region is the snapshot's, and another member's has no reason, only the name.
    assert_eq!(fact(&detail, "region").value.as_deref(), Some("Europe"));
    assert_eq!(fact(&detail, "mark").label, "Address unmanaged");
    assert!(fact(&detail, "mark").mark);
    // The current path: the connection, how it was chosen, the latency with its dot.
    assert_eq!(
        fact(&detail, "connection").value.as_deref(),
        Some("Relayed (hops: 1)")
    );
    assert_eq!(
        fact(&detail, "path_state").value.as_deref(),
        Some("Automatic")
    );
    let latency = fact(&detail, "latency");
    assert_eq!(latency.value.as_deref(), Some("24"));
    assert_eq!(latency.dot, Some(Tone::Good));
    // The hops, each with its region, and what the gateway advertises.
    let listed: Vec<(&str, Option<&str>)> = detail
        .sections
        .iter()
        .filter(|section| section.key == "hops")
        .flat_map(|section| section.facts.iter())
        .map(|fact| (fact.label.as_str(), fact.value.as_deref()))
        .collect();
    assert_eq!(
        listed,
        vec![
            ("Via", Some("fra-border · Europe")),
            ("Via", Some("ams-gw · Europe"))
        ]
    );
    let subnets = detail
        .sections
        .iter()
        .find(|section| section.key == "subnets")
        .expect("the advertised subnets");
    assert_eq!(subnets.title.as_deref(), Some("Advertised subnets"));
    assert_eq!(subnets.facts[0].label, "192.168.20.0/24");
    assert!(subnets.facts[0].mono);
}

#[test]
fn this_devices_detail_says_why_it_is_in_its_region_and_has_no_path() {
    let status = Status::read(&demo::status(Language::English, None));
    let members = Members::read(&json!({
        "groupBy": "none",
        "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
            "id": "m-self", "name": "par-pc", "self": true, "role": "server", "state": "online",
            "address": "10.144.144.5/24", "domain": "par-pc.eu.mesh.internal",
            "connection": "self", "hops": 0,
        }] }],
    }));
    let row = members.groups[0].rows[0].clone();
    let detail = detail_for_member(&Words(Language::English), &row, &status);
    assert_eq!(
        fact(&detail, "region").value.as_deref(),
        Some("Europe · Lowest latency to fra-border")
    );
    assert!(fact(&detail, "region").stacked());
    assert!(detail
        .sections
        .iter()
        .all(|section| section.key == "identity"));
    let chinese = detail_for_member(&Words(Language::Chinese), &row, &status);
    assert_eq!(fact(&chinese, "state").value.as_deref(), Some("在线"));
    assert_eq!(
        fact(&chinese, "region").value.as_deref(),
        Some("欧洲 · 到 fra-border 延迟最低")
    );
    assert_eq!(chinese.heading, "成员详情");
}

#[test]
fn a_host_s_detail_lists_its_virtual_machines_and_an_unreachable_member_is_offline() {
    let status = Status::read(&demo::status(Language::English, None));
    let members = Members::read(&json!({
        "groupBy": "none",
        "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
            "id": "m-3", "name": "lon-host", "role": "host", "state": "unreachable",
            "address": "10.144.144.3/24", "connection": "unreachable", "hops": 0,
            "children": [
                { "kind": "vm", "name": "build-1", "domain": "build-1.eu.mesh.internal", "address": "10.127.3.2" },
                { "kind": "vm", "name": "db-1", "address": "10.127.3.3" },
            ],
        }] }],
    }));
    let row = members.groups[0].rows[0].clone();
    let detail = detail_for_member(&Words(Language::English), &row, &status);
    assert_eq!(fact(&detail, "state").value.as_deref(), Some("Unreachable"));
    assert_eq!(fact(&detail, "state").dot, Some(Tone::Danger));
    // A member without a domain has no such line, rather than a made-up one.
    assert!(detail
        .sections
        .iter()
        .flat_map(|section| section.facts.iter())
        .all(|fact| fact.key != "domain"));
    let vms = detail
        .sections
        .iter()
        .find(|section| section.key == "vms")
        .expect("the virtual machines");
    assert_eq!(vms.title.as_deref(), Some("Virtual machines"));
    assert_eq!(
        vms.facts[0].value.as_deref(),
        Some("build-1.eu.mesh.internal")
    );
    // Without a domain the address stands in.
    assert_eq!(vms.facts[1].value.as_deref(), Some("10.127.3.3"));
    assert_eq!(fact(&detail, "latency").value.as_deref(), Some("Timed out"));
    assert_eq!(fact(&detail, "latency").dot, None);
}

#[test]
fn a_hop_into_another_region_is_the_cross_region_link() {
    let mut snapshot = demo::status(Language::English, None);
    // The snapshot's second member is ams-gw; its path now goes on to lon-host, which is in another region.
    snapshot["members"][2]["region"] = json!("ap");
    snapshot["members"][1]["path"] = json!(["m-1", "m-3"]);
    let element = snapshot["members"][1].clone();
    let found = hops(&Words(Language::English), &snapshot, Some(&element));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].label, "Via");
    assert_eq!(found[0].value.as_deref(), Some("fra-border · Europe"));
    assert_eq!(found[1].label, "Via");
    assert_eq!(
        found[1].value.as_deref(),
        Some("lon-host · Asia Pacific · Cross-region link")
    );
    let chinese = hops(&Words(Language::Chinese), &snapshot, Some(&element));
    assert_eq!(chinese[1].label, "经过");
    assert_eq!(
        chinese[1].value.as_deref(),
        Some("lon-host · 亚太 · 跨区链路")
    );
    // What the snapshot does not know is not made up: a member it has no record of is shown by its id.
    let unknown = json!({ "path": ["m-404"] });
    let lone = hops(&Words(Language::English), &snapshot, Some(&unknown));
    assert_eq!(lone[0].value.as_deref(), Some("m-404"));
}

#[test]
fn how_a_path_was_chosen_is_a_word() {
    let words = en();
    assert_eq!(path_state(&words, None), "Automatic");
    assert_eq!(path_state(&words, Some("auto")), "Automatic");
    assert_eq!(path_state(&words, Some("custom")), "Custom");
    assert_eq!(path_state(&words, Some("active")), "Custom");
    assert_eq!(path_state(&words, Some("fallback")), "Fallen back");
    assert_eq!(
        path_state(&words, Some("first_hop_only")),
        "First hop only guaranteed"
    );
    assert_eq!(path_state(&zh(), Some("custom")), "自定义");
}

#[test]
fn a_subnet_s_detail_has_its_type_advertisers_and_machines() {
    let answer = host_group_sample();
    let read = Subnets::read(&answer);
    let row = read
        .rows
        .iter()
        .find(|row| row.cidr == "10.127.3.0/24")
        .unwrap();
    let detail = detail_for_subnet(&Words(Language::English), row);
    assert_eq!(detail.key, "subnet:10.127.3.0/24");
    assert_eq!(detail.heading, "Subnet details");
    assert_eq!(detail.title, "10.127.3.0/24");
    let subnet = fact(&detail, "subnet");
    assert!(subnet.mono);
    assert_eq!(subnet.copy.as_deref(), Some("Copy subnet"));
    assert_eq!(
        fact(&detail, "type").value.as_deref(),
        Some("Host group · 2")
    );
    assert_eq!(fact(&detail, "gateway").value.as_deref(), Some("lon-host"));
    assert_eq!(fact(&detail, "backup").label, "Backup gateway configured");
    assert_eq!(fact(&detail, "latency").value.as_deref(), Some("Timed out"));
    let vms = detail
        .sections
        .iter()
        .find(|section| section.key == "vms")
        .unwrap();
    assert_eq!(vms.facts.len(), 2);

    let external = read
        .rows
        .iter()
        .find(|row| row.cidr == "100.101.2.3/32")
        .unwrap();
    let detail = detail_for_subnet(&Words(Language::Chinese), external);
    assert_eq!(detail.title, "100.101.2.3");
    assert_eq!(fact(&detail, "label").value.as_deref(), Some("nas"));
    assert_eq!(fact(&detail, "bridge").value.as_deref(), Some("pve-home"));
    assert_eq!(fact(&detail, "type").value.as_deref(), Some("外部网络"));
    assert_eq!(detail.heading, "子网详情");
}

#[test]
fn every_member_and_subnet_of_the_answers_has_a_detail() {
    let sample = members_sample("par-laptop");
    let mut with = answers(&sample, 2, 3);
    with.subnets = Some(Subnets::read(&host_group_sample()));
    let page = network(Language::English, &with, &Query::default());
    let members: usize = with
        .members
        .groups
        .iter()
        .map(|group| group.rows.len())
        .sum();
    let subnets = with
        .subnets
        .as_ref()
        .map_or(0, |subnets| subnets.rows.len());
    assert!(members > 0 && subnets > 0);
    assert_eq!(page.details.len(), members + subnets);
    for group in &with.members.groups {
        for row in &group.rows {
            assert!(
                page.details
                    .iter()
                    .any(|detail| detail.key == member_key(&row.id)),
                "{}",
                row.id
            );
        }
    }
    assert!(page
        .details
        .iter()
        .any(|detail| detail.key == subnet_key("10.127.3.0/24")));
    // A page that was not given the subnets or the paths has none of those views.
    assert!(page.subnets.is_some() && page.paths.is_none());
    let bare = network(
        Language::English,
        &answers(&sample, 2, 3),
        &Query::default(),
    );
    assert!(bare.subnets.is_none() && bare.paths.is_none());
}

#[test]
fn a_detail_value_that_is_long_goes_under_its_label() {
    let short = DetailFact::new("role", "Role", Some("Gateway".to_owned()));
    assert!(!short.stacked());
    let long = DetailFact::new(
        "region",
        "Region",
        Some("Europe · Lowest latency to fra-border".to_owned()),
    );
    assert!(long.stacked());
    let copyable =
        DetailFact::new("domain", "Domain", Some("a.b".to_owned())).copyable("Copy".to_owned());
    assert!(copyable.stacked());
    let none = DetailFact::new("mark", "Address unmanaged", None);
    assert!(!none.stacked());
}
