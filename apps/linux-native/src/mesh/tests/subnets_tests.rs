//! Tests of the subnets segment.

use super::*;

fn subnet_page(language: Language, answer: &Value, search: &str) -> SubnetsShown {
    subnets_shown(
        &Words(language),
        &Subnets::read(answer),
        &Query {
            search: search.to_owned(),
            ..Query::default()
        },
    )
}

#[test]
fn the_subnets_are_read_and_said_in_every_language() {
    let samples = answers_of(Subnets::COMMAND);
    assert!(samples.len() >= 3);
    for language in Language::ALL {
        for answer in &samples {
            let read = Subnets::read(answer);
            let page = subnet_page(language, answer, "x");
            assert_eq!(page.rows.len(), read.rows.len());
            for (row, shown) in read.rows.iter().zip(&page.rows) {
                assert_eq!(shown.id, row.cidr);
                assert_eq!(shown.display, row.display);
                // Every sentence is ready: no placeholder is left, and nothing is empty.
                for text in [&shown.advertiser, &shown.region, &shown.latency] {
                    assert!(!text.is_empty() && !text.contains('{'), "{text}");
                }
                for text in shown.kind.iter().chain(&shown.marks) {
                    assert!(!text.is_empty() && !text.contains('{'), "{text}");
                }
            }
        }
    }
}

#[test]
fn a_host_group_says_how_many_machines_and_unfolds_into_them() {
    let answer = host_group_sample();
    let page = subnet_page(Language::English, &answer, "");
    let group = page
        .rows
        .iter()
        .find(|row| row.id == "10.127.3.0/24")
        .expect("the host group");
    assert_eq!(group.kind.as_deref(), Some("Host group · 2"));
    assert_eq!(group.children.len(), 2);
    assert!(group.children.iter().all(|child| child.kind == "vm"));
    assert_eq!(group.children[0].name, "build-1");
    assert_eq!(
        group.children[0].detail.as_deref(),
        Some("build-1.eu.mesh.internal")
    );
    // Two machines are under the fold of five.
    assert_eq!(group.visible, 2);
    assert!(group.remaining.is_none());
    let chinese = subnet_page(Language::Chinese, &answer, "");
    let group = chinese
        .rows
        .iter()
        .find(|row| row.id == "10.127.3.0/24")
        .unwrap();
    assert_eq!(group.kind.as_deref(), Some("宿主组 · 2"));
    // Its range cannot be reached now: the dot says so, and the latency is the timeout word.
    assert_eq!(group.state, Tone::Danger);
    assert_eq!(group.latency, "超时");
}

#[test]
fn external_and_summary_ranges_are_tagged_and_a_lan_range_is_not() {
    let answer = host_group_sample();
    let page = subnet_page(Language::English, &answer, "");
    let by = |id: &str| page.rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(
        by("100.101.2.3/32").kind.as_deref(),
        Some("External network")
    );
    // An external one-address network is listed without its prefix, under the name the panel gave it.
    assert_eq!(by("100.101.2.3/32").display, "100.101.2.3");
    assert_eq!(by("100.101.2.3/32").label.as_deref(), Some("nas"));
    assert_eq!(by("10.151.0.0/16").kind.as_deref(), Some("Summary"));
    assert_eq!(by("192.168.50.0/24").kind, None);
    assert_eq!(by("192.168.50.0/24").latency, "30");
    assert_eq!(by("192.168.50.0/24").latency_tone, Tone::Good);
    assert_eq!(by("192.168.50.0/24").region, "Europe");
}

#[test]
fn a_refused_range_has_no_latency_and_comes_last() {
    let answer = answers_of(Subnets::COMMAND)
        .into_iter()
        .find(|answer| answer.to_string().contains("refused"))
        .unwrap();
    let page = subnet_page(Language::English, &answer, "");
    let refused = page.rows.last().unwrap();
    assert!(refused.refused);
    assert_eq!(refused.latency, UNKNOWN);
    assert_eq!(refused.latency_tone, Tone::Neutral);
    assert_eq!(refused.marks, vec!["Refused".to_owned()]);
    assert_eq!(
        page.refused.as_deref(),
        Some("Public ranges refused: 1. No routes installed.")
    );
    let chinese = subnet_page(Language::Chinese, &answer, "");
    assert_eq!(
        chinese.refused.as_deref(),
        Some("已拒绝公网网段 1 个，未安装路由。")
    );
    // A range advertised by two members unfolds into both, the one in use first as the core lists them.
    let first = &page.rows[0];
    assert_eq!(first.marks, vec!["Multiple sources".to_owned()]);
    assert_eq!(first.children.len(), 2);
    assert_eq!(first.children[0].detail.as_deref(), Some("In use"));
    assert_eq!(first.children[1].detail.as_deref(), Some("Standby"));
    // One that overlaps says with what.
    let second = &page.rows[1];
    assert_eq!(
        second.marks,
        vec![
            "Overlap".to_owned(),
            "Overlaps this device's network".to_owned()
        ]
    );
    assert_eq!(
        second.children.last().map(|child| child.name.as_str()),
        Some("Overlaps 192.168.0.0/16")
    );
}

#[test]
fn an_empty_list_of_subnets_says_why() {
    let none = json!({ "rows": [], "refused": 0 });
    assert_eq!(
        subnet_page(Language::English, &none, "").empty.as_deref(),
        Some("No subnets")
    );
    assert_eq!(
        subnet_page(Language::English, &none, "zzz")
            .empty
            .as_deref(),
        Some("No matching subnets")
    );
    assert_eq!(
        subnet_page(Language::Chinese, &none, "zzz")
            .empty
            .as_deref(),
        Some("无匹配的子网")
    );
    assert!(subnet_page(Language::English, &none, "").refused.is_none());
}

#[test]
fn the_subnets_sort_by_a_column_and_keep_what_is_missing_last() {
    let page = subnet_page(Language::English, &host_group_sample(), "");
    let ids = |rows: Vec<&SubnetShown>| -> Vec<String> {
        rows.into_iter().map(|row| row.id.clone()).collect()
    };
    // No sort: the shared layer's order.
    assert_eq!(
        ids(page.sorted(None, false)),
        page.rows
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>()
    );
    // By address, as numbers: 10.127 comes before 10.151 and before 100.101.
    let by_subnet = ids(page.sorted(Some("subnet"), false));
    let at = |id: &str| by_subnet.iter().position(|found| found == id).unwrap();
    assert!(at("10.127.3.0/24") < at("10.151.0.0/16"));
    assert!(at("10.151.0.0/16") < at("100.101.2.3/32"));
    assert!(at("100.101.2.3/32") < at("192.168.50.0/24"));
    let reversed = ids(page.sorted(Some("subnet"), true));
    assert_eq!(
        reversed.first().map(String::as_str),
        Some("192.168.50.0/24")
    );
    // By latency: a range without one (timed out) is last in either direction.
    for descending in [false, true] {
        let rows = page.sorted(Some("latency"), descending);
        let last = rows.last().unwrap();
        assert_eq!(last.latency_ms, None, "descending {descending}");
    }
    let fastest = page.sorted(Some("latency"), false);
    assert_eq!(fastest[0].latency_ms, Some(30));
    // By type: a LAN range has none, so it is after the typed ones.
    let by_type = page.sorted(Some("type"), false);
    assert_eq!(by_type.last().unwrap().kind, None);
}

#[test]
fn a_refused_range_stays_last_whatever_the_sort() {
    let answer = answers_of(Subnets::COMMAND)
        .into_iter()
        .find(|answer| answer.to_string().contains("refused"))
        .unwrap();
    let page = subnet_page(Language::English, &answer, "");
    for by in SUBNET_SORTS {
        for descending in [false, true] {
            let rows = page.sorted(Some(by), descending);
            assert!(rows.last().unwrap().refused, "{by} {descending}");
        }
    }
}
