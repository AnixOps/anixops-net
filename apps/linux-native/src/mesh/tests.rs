use super::*;

mod demo_tests;
mod detail_tests;
mod monitors_tests;
mod paths_tests;
mod subnets_tests;

fn cases(command: &str) -> Vec<Value> {
    let cases: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../crates/client-view/fixtures/cases.json"
    ))
    .unwrap();
    cases
        .into_iter()
        .filter(|case| case["command"] == command)
        .collect()
}

fn en() -> Words {
    Words(Language::English)
}

fn zh() -> Words {
    Words(Language::Chinese)
}

/// The first sample list of members whose status snapshot has this text in it.
fn members_sample(marker: &str) -> Value {
    cases(Members::COMMAND)
        .into_iter()
        .find(|case| {
            case["args"].get("status").is_some()
                && case["args"]["status"].to_string().contains(marker)
        })
        .expect("a member sample")
}

fn answers(sample: &Value, online: i64, total: i64) -> Answers {
    Answers {
        status: Status::read(&sample["args"]["status"]),
        entry: Entry {
            available: true,
            network: None,
            state: "joined".into(),
            security: None,
            online,
            total,
            attention: false,
        },
        members: Members::read(&sample["answer"]),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    }
}

fn network(language: Language, answers: &Answers, query: &Query) -> Shown {
    shown(
        language,
        Link::Connected,
        false,
        Some(answers),
        false,
        query,
        None,
    )
}

#[test]
fn a_core_without_a_mesh_is_not_available() {
    assert!(!Status::read(&json!({"ok": false, "error": {"code": "unsupported"}})).available);
    assert!(!Status::read(&json!({"available": false})).available);
    assert!(!Status::read(&json!([])).available);
    assert!(Status::read(&json!({"available": true})).available);
    assert_eq!(
        Status::refusal_code(&json!({"ok": false, "error": {"code": "unsupported"}})).as_deref(),
        Some("unsupported")
    );
    assert_eq!(Status::refusal_code(&json!({"ok": true})), None);
    assert_eq!(
        Status::refusal_code(&json!({"ok": false})).as_deref(),
        Some("other")
    );
}

#[test]
fn the_requests_are_the_plans() {
    assert_eq!(Status::args()["request"]["cmd"], "mesh_status");
    assert_eq!(
        Status::join_args("office", true),
        json!({"network": "office", "joined": true})
    );
    let args = Query::default().args(&json!({"a": 1}));
    assert_eq!(args["groupBy"], "region");
    assert_eq!(args["filter"], "all");
    assert_eq!(args["sort"], "name");
    assert_eq!(args["query"], "");
    assert_eq!(args["devices"], json!([]));
    assert_eq!(args["status"], json!({"a": 1}));
    assert!(!Query::default().narrowed());
    let narrowed = Query {
        search: " x ".into(),
        ..Query::default()
    };
    assert!(narrowed.narrowed());
    let filtered = Query {
        filter: "online",
        ..Query::default()
    };
    assert!(filtered.narrowed());
}

#[test]
fn every_sample_entry_is_read() {
    let cases = cases(Entry::COMMAND);
    assert!(cases.len() >= 3, "the entry samples are missing");
    for case in &cases {
        let answer = &case["answer"];
        let read = Entry::read(answer);
        assert_eq!(
            Some(read.available),
            answer["available"].as_bool(),
            "{case}"
        );
        if let Some(online) = answer["online"].as_i64() {
            assert_eq!(read.online, online, "{case}");
            assert_eq!(Some(read.total), answer["total"].as_i64(), "{case}");
            assert_eq!(
                Some(read.attention),
                answer["attention"].as_bool(),
                "{case}"
            );
        }
    }
}

#[test]
fn the_latency_tones_are_the_shared_layers() {
    let cases = cases("view.mesh_latency_tone");
    assert!(cases.len() >= 3, "the tone samples are missing");
    for case in &cases {
        let ms = case["args"]["latencyMs"].as_i64();
        let unreachable = case["args"]["unreachable"].as_bool().unwrap_or(false);
        assert_eq!(
            case["answer"].as_str(),
            Some(tone_name(ms, unreachable)),
            "{case}"
        );
    }
    assert_eq!(latency_tone(Some(119), false), Tone::Good);
    assert_eq!(latency_tone(Some(120), false), Tone::Warning);
    assert_eq!(latency_tone(Some(250), false), Tone::Danger);
    assert_eq!(latency_tone(None, false), Tone::Neutral);
    assert_eq!(latency_tone(None, true), Tone::Neutral);
}

#[test]
fn every_sample_list_of_members_is_read_and_shown_in_every_language() {
    let cases = cases(Members::COMMAND);
    assert!(cases.len() >= 7, "the member samples are missing");
    for case in &cases {
        let answer = &case["answer"];
        let read = Members::read(answer);
        assert_eq!(
            read.groups.len(),
            answer["groups"].as_array().unwrap().len(),
            "{case}"
        );
        for language in Language::ALL {
            let members = members_shown(&Words(language), &read, &Query::default());
            assert_eq!(members.groups.len(), read.groups.len());
            assert_eq!(members.empty.is_some(), read.groups.is_empty());
            for group in &members.groups {
                for row in &group.rows {
                    assert!(!row.address.is_empty() && !row.connection.is_empty());
                    assert!(row.visible <= row.children.len());
                    assert_eq!(row.remaining.is_some(), row.visible < row.children.len());
                }
            }
        }
    }
}

#[test]
fn a_region_group_and_its_rows_are_shown() {
    let sample = members_sample("par-laptop");
    let answers = answers(&sample, 2, 3);
    let page = network(Language::English, &answers, &Query::default());
    assert_eq!(page.kind, PageKind::Network);
    let members = page.members.unwrap();
    let group = &members.groups[0];
    assert_eq!(group.key, "eu");
    assert_eq!(group.title.as_deref(), Some("Europe"));
    assert_eq!(group.count.as_deref(), Some("3 members"));
    assert!(group.open);
    assert!(group.summary.is_none());
    assert_eq!(group.detail.as_deref(), Some("1 paths fallen back"));

    // This device: the role only (the connection column says it is this device); no latency, no colour.
    let own = &group.rows[0];
    assert_eq!(own.name, "par-laptop");
    assert_eq!(
        own.tags,
        vec![Tag {
            text: "Endpoint".into(),
            tone: Tone::Accent
        }]
    );
    assert_eq!(own.latency, UNKNOWN);
    assert_eq!(own.latency_tone, Tone::Neutral);
    assert_eq!(own.connection, "This device");
    assert_eq!(own.transport, UNKNOWN);
    assert_eq!(own.tooltip, "par-laptop\npar-laptop.eu.mesh.internal");

    // The gateway: R29, the address is not managed, comes from the shared layer's mark id.
    let gateway = &group.rows[1];
    assert_eq!(gateway.name, "ams-gw");
    let marks: Vec<&str> = gateway.tags.iter().map(|tag| tag.text.as_str()).collect();
    assert_eq!(marks, vec!["Gateway", "Address unmanaged", "Fallen back"]);
    assert_eq!(gateway.tags[1].tone, Tone::Warning);
    assert_eq!(gateway.contains.as_deref(), Some("1 subnets"));
    assert_eq!(gateway.latency, "130");
    assert_eq!(gateway.latency_tone, Tone::Warning);
    assert_eq!(gateway.connection, "Relayed (hops: 1)");
    assert_eq!(gateway.transport, "TCP");
    assert_eq!(gateway.children.len(), 2);
    assert_eq!(gateway.visible, 2);
    assert_eq!(gateway.remaining, None);
    assert_eq!(gateway.children[1].kind, "device");
    assert_eq!(gateway.children[1].detail.as_deref(), Some("192.168.20.9"));
}

#[test]
fn the_unmanaged_mark_reads_in_chinese() {
    assert_eq!(mark(&zh(), "unmanaged").as_deref(), Some("地址未受管"));
    assert_eq!(mark(&zh(), "something_new"), None);
}

#[test]
fn the_header_says_what_the_snapshot_says() {
    let sample = members_sample("par-laptop");
    let answers = answers(&sample, 2, 3);
    let page = network(Language::English, &answers, &Query::default());
    let header = page.header.unwrap();
    assert_eq!(header.name, "office");
    // The snapshot's state is `partial`: the entry's counts fill the sentence.
    assert_eq!(header.status, "Partly unreachable · 2/3 online");
    assert_eq!(header.status_tone, Tone::Warning);
    assert_eq!(header.security.as_deref(), Some("No forward secrecy"));
    assert_eq!(header.security_tone, Tone::Warning);
    assert_eq!(
        header.domain.as_deref(),
        Some("par-laptop.eu.mesh.internal")
    );
    assert_eq!(header.address.as_deref(), Some("10.144.144.5/24"));
    assert_eq!(header.region.as_deref(), Some("Europe"));
    assert!(header.joined);
}

#[test]
fn nothing_that_is_missing_is_made_up() {
    let status = Status::read(&json!({"network": {"id": "x", "state": "not_joined"}}));
    let entry = Entry::read(&json!({"available": true}));
    let answers = Answers {
        status,
        entry,
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    };
    let page = network(Language::English, &answers, &Query::default());
    let header = page.header.unwrap();
    assert_eq!(header.name, "x");
    assert_eq!(header.status, "Not joined");
    assert_eq!(header.security, None);
    assert_eq!(header.domain, None);
    assert_eq!(header.address, None);
    assert_eq!(header.region, None);
    assert!(!header.joined);
    assert_eq!(page.members.unwrap().empty.as_deref(), Some("No members"));
    let narrowed = Query {
        search: "zzz".into(),
        ..Query::default()
    };
    let page = network(Language::English, &answers, &narrowed);
    assert_eq!(
        page.members.unwrap().empty.as_deref(),
        Some("No matching members")
    );
}

#[test]
fn a_search_that_opens_a_row_and_marks_its_children() {
    let sample = cases(Members::COMMAND)
        .into_iter()
        .find(|case| case["answer"]["matched"] == 1 && case["answer"]["groupBy"] == "region")
        .expect("the search sample");
    let read = Members::read(&sample["answer"]);
    let members = members_shown(&en(), &read, &Query::default());
    let row = &members.groups[0].rows[0];
    assert!(row.open);
    assert!(row.children.iter().all(|child| child.matched));
}

#[test]
fn grouped_by_role_the_title_is_the_role() {
    let sample = cases(Members::COMMAND)
        .into_iter()
        .find(|case| {
            case["answer"]["groupBy"] == "role" && case["answer"]["groups"][0]["key"] == "host"
        })
        .expect("the role sample");
    let read = Members::read(&sample["answer"]);
    let members = members_shown(&zh(), &read, &Query::default());
    let group = &members.groups[0];
    assert_eq!(group.title.as_deref(), Some("宿主"));
    assert_eq!(group.detail.as_deref(), Some("1 台不可达"));
    let row = &group.rows[0];
    assert_eq!(row.state, Tone::Danger);
    assert_eq!(row.connection, "不可达");
    assert_eq!(row.latency, "超时");
    assert_eq!(row.latency_tone, Tone::Neutral);
    assert_eq!(row.contains.as_deref(), Some("1 台虚拟机"));
}

#[test]
fn no_grouping_has_one_group_without_a_title() {
    let sample = cases(Members::COMMAND)
        .into_iter()
        .find(|case| case["answer"]["groupBy"] == "none")
        .expect("the ungrouped sample");
    let read = Members::read(&sample["answer"]);
    let members = members_shown(&en(), &read, &Query::default());
    assert_eq!(members.groups.len(), 1);
    let group = &members.groups[0];
    assert_eq!(group.key, "");
    assert_eq!(group.title, None);
    assert_eq!(group.count, None);
    assert!(group.open);
    assert_eq!(group.rows.len(), 3);
    // Without a latency: the word for no answer, and no colour.
    assert_eq!(group.rows[2].latency, "Timed out");
    assert_eq!(group.rows[2].address, UNKNOWN);
    assert_eq!(group.rows[2].transport, UNKNOWN);
}

#[test]
fn another_region_is_one_summary_line() {
    let sample = cases(Members::COMMAND)
        .into_iter()
        .find(|case| case["answer"]["groups"][0]["summary"].is_object())
        .expect("the summary sample");
    let read = Members::read(&sample["answer"]);
    let members = members_shown(&en(), &read, &Query::default());
    let group = &members.groups[0];
    assert_eq!(group.key, "ap");
    assert_eq!(group.title.as_deref(), Some("Asia Pacific"));
    assert_eq!(group.count, None);
    let summary = group.summary.as_ref().unwrap();
    assert_eq!(summary.state, "Reachable");
    assert_eq!(summary.state_tone, Tone::Good);
    assert_eq!(summary.via, None);
    assert_eq!(summary.latency, "190");
    assert_eq!(summary.latency_tone, Tone::Warning);
    assert_eq!(
        summary.detail.as_deref(),
        Some("Exit border fra-border · Loss 1%")
    );
    assert_eq!(summary.ranges.len(), 1);
    assert_eq!(summary.ranges[0].text, "10.151.0.0/16");
    assert_eq!(
        summary.ranges[0]
            .kind
            .as_ref()
            .map(|kind| kind.text.as_str()),
        Some("Summary")
    );
    assert_eq!(summary.ranges[0].state, Tone::Good);
}

#[test]
fn a_loss_has_at_most_one_decimal() {
    assert_eq!(loss_text(0.012), "1.2%");
    assert_eq!(loss_text(0.01), "1%");
    assert_eq!(loss_text(0.0), "0%");
    assert_eq!(loss_text(0.125), "12.5%");
}

#[test]
fn the_regions_are_named_in_the_window_s_language() {
    assert_eq!(region_name(&zh(), Some("eu")), "欧洲");
    assert_eq!(region_name(&en(), Some("cn")), "Mainland China");
    assert_eq!(region_name(&en(), Some("oc")), "oc");
    assert_eq!(region_name(&en(), None), "");
    assert_eq!(
        region_line(&en(), "eu", Some("auto"), Some("fra-border")),
        "Europe · Lowest latency to fra-border"
    );
    assert_eq!(
        region_line(&en(), "ap", Some("pending"), None),
        "Asia Pacific · Pending approval"
    );
    assert_eq!(
        region_line(&en(), "ap", Some("pinned"), None),
        "Asia Pacific · Pinned"
    );
}

#[test]
fn the_notices_are_the_catalogues_sentences() {
    let cases = cases(Notice::COMMAND);
    assert!(cases.len() >= 5, "the notice samples are missing");
    for case in &cases {
        for language in Language::ALL {
            for notice in Notice::read(&case["answer"]) {
                let sentence = notice_text(&Words(language), &notice);
                assert!(!sentence.is_empty(), "{case}");
                assert!(!sentence.contains('{'), "{case}: {sentence}");
            }
        }
    }
    let port = Notice {
        id: "mesh.notice.port_in_use".into(),
        key: "failure:port_in_use".into(),
        values: vec![json!("11010")],
        action: None,
        notify: false,
    };
    assert_eq!(
        notice_text(&en(), &port),
        "Mesh cannot start: the listening port is in use."
    );
    assert_eq!(notice_detail(&port).as_deref(), Some("11010"));
    let hop = Notice {
        id: "mesh.notice.path_hop_limit".into(),
        key: "fallback:subnet:x".into(),
        values: vec![json!("192.168.30.0/24")],
        action: None,
        notify: true,
    };
    assert_eq!(notice_detail(&hop), None);
    assert!(notice_text(&en(), &hop).contains("192.168.30.0/24"));
    let partial = Notice {
        id: "mesh.notice.partial".into(),
        key: "partial".into(),
        values: vec![json!(2), json!(["a", "b"])],
        action: None,
        notify: false,
    };
    assert_eq!(notice_text(&en(), &partial), "2 members unreachable: a, b.");
    assert_eq!(notice_text(&zh(), &partial), "2 台成员不可达：a、b。");
}

#[test]
fn the_region_notices_are_not_banners() {
    let sample = members_sample("par-laptop");
    let mut answers = answers(&sample, 2, 3);
    answers.notices = vec![
        Notice {
            id: "mesh.notice.region_suggestion".into(),
            key: "region_suggestion".into(),
            values: vec![json!("ap")],
            action: Some("request_region".into()),
            notify: false,
        },
        Notice {
            id: "mesh.notice.link_down".into(),
            key: "link_down:cn".into(),
            values: vec![json!("cn")],
            action: None,
            notify: false,
        },
    ];
    let page = network(Language::English, &answers, &Query::default());
    assert_eq!(page.notices.len(), 1);
    assert_eq!(page.notices[0].key, "link_down:cn");
}

#[test]
fn a_refused_press_is_a_sentence() {
    let sample = members_sample("par-laptop");
    let answers = answers(&sample, 2, 3);
    let page = shown(
        Language::English,
        Link::Connected,
        false,
        Some(&answers),
        false,
        &Query::default(),
        Some("secret_mismatch"),
    );
    assert_eq!(
        page.refusal.as_deref(),
        Some("Join failed: the network name or network secret differs from the peer's.")
    );
    assert_eq!(failure(&en(), Some("nonsense")), "Operation not completed.");
    assert_eq!(failure(&en(), None), "Operation not completed.");
}

#[test]
fn what_stands_in_place_of_the_page() {
    let query = Query::default();
    let page = shown(
        Language::English,
        Link::Connecting,
        false,
        None,
        false,
        &query,
        None,
    );
    assert_eq!(
        (page.kind, page.message.as_str()),
        (PageKind::Message, "Connecting to the core service")
    );
    let page = shown(
        Language::English,
        Link::Unavailable,
        false,
        None,
        false,
        &query,
        None,
    );
    assert_eq!(page.message, "The core service is not running");
    let page = shown(
        Language::English,
        Link::Connected,
        false,
        None,
        false,
        &query,
        None,
    );
    assert_eq!(page.kind, PageKind::Waiting);
    let page = shown(
        Language::English,
        Link::Connected,
        false,
        None,
        true,
        &query,
        None,
    );
    assert_eq!(
        page.message,
        "The current engine does not support this operation."
    );
    let none = Answers {
        status: Status::read(&json!({"available": true})),
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    };
    let page = shown(
        Language::English,
        Link::Connected,
        true,
        Some(&none),
        false,
        &query,
        None,
    );
    assert_eq!(page.kind, PageKind::NoNetwork);
    assert_eq!(page.message, "No networks");
    assert_eq!(page.demo.as_deref(), Some("Demo data, not a real network."));
}

#[test]
fn the_demo_snapshot_is_the_windows_one() {
    let base = demo::status(Language::English, None);
    let status = Status::read(&base);
    assert!(status.available);
    assert_eq!(
        status.network.as_ref().map(|network| network.name.as_str()),
        Some("office")
    );
    assert_eq!(
        status.own.as_ref().and_then(|own| own.region.as_deref()),
        Some("eu")
    );
    assert!(base["self"].get("regionSuggestion").is_some());

    let pending = demo::status(Language::English, Some("pending"));
    assert_eq!(pending["self"]["regionState"], "pending");
    assert_eq!(pending["self"]["regionRequest"]["state"], "pending");
    assert!(pending["self"].get("regionSuggestion").is_none());

    let rejected = demo::status(Language::English, Some("rejected"));
    assert_eq!(
        rejected["self"]["regionRequest"]["rejectReason"],
        "Asia Pacific is not accepting new members."
    );
    // A variant that is not known is the base snapshot.
    assert_eq!(demo::status(Language::English, Some("sideways")), base);
}

#[test]
fn a_border_without_a_name_is_not_shown_by_its_id() {
    assert_eq!(
        border_name(&json!({ "id": "m-1", "name": "fra-border" })),
        Some("fra-border".to_owned())
    );
    assert_eq!(border_name(&json!({ "id": "m-1", "name": "m-1" })), None);
    assert_eq!(border_name(&json!({ "id": "m-1" })), None);
}

#[test]
fn a_network_that_is_still_joining_is_loading_not_empty() {
    let joining = demo::status(Language::English, Some("joining"));
    let status = Status::read(&joining);
    let network = status.network.as_ref().unwrap();
    assert_eq!(network.state, "joining");
    assert_eq!(network.joining_stage.as_deref(), Some("assigning_address"));
    // Nothing of this device or of the other members is known yet.
    for key in ["self", "members", "regions", "subnets", "links"] {
        assert!(joining.get(key).is_none(), "{key}");
    }

    let answers = Answers {
        status,
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    };
    let page = shown(
        Language::English,
        Link::Connected,
        true,
        Some(&answers),
        false,
        &Query::default(),
        None,
    );
    // The address is still being acquired: the dash, not a value.
    let header = page.header.as_ref().unwrap();
    assert_eq!(header.address.as_deref(), Some(UNKNOWN));
    assert_eq!(header.domain.as_deref(), Some(UNKNOWN));
    let members = page.members.unwrap();
    assert!(members.loading);
    assert!(members.empty.is_none());
    assert!(members.groups.is_empty());

    // Joined and still without members: the list is empty, not loading.
    let mut joined = demo::status(Language::English, Some("joining"));
    joined["network"]["state"] = json!("joined");
    let answers = Answers {
        status: Status::read(&joined),
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    };
    let page = shown(
        Language::English,
        Link::Connected,
        true,
        Some(&answers),
        false,
        &Query::default(),
        None,
    );
    let members = page.members.unwrap();
    assert!(!members.loading);
    assert_eq!(members.empty.as_deref(), Some("No members"));
}

#[test]
fn the_placeholder_with_no_engine_is_not_loading_and_says_so() {
    let offline = demo::status(Language::English, Some("offline"));
    let status = Status::read(&offline);
    assert!(!status.network.as_ref().unwrap().engine_running);
    let answers = Answers {
        status,
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    };
    for language in [Language::English, Language::Chinese] {
        let words = Words(language);
        let page = shown(
            language,
            Link::Connected,
            false,
            Some(&answers),
            false,
            &Query::default(),
            None,
        );
        let members = page.members.unwrap();
        assert!(!members.loading);
        assert_eq!(members.empty, Some(words.get("mesh.members.offline")));
        let header = page.header.unwrap();
        assert_eq!(header.status, words.get("mesh.state.offline"));
        assert_eq!(header.status_tone, Tone::Neutral);
        assert_eq!(page.notices.len(), 1);
        assert_eq!(page.notices[0].text, words.get("mesh.offline"));
    }
    // A live answer that is still joining keeps the skeleton and has no such notice.
    let mut live = demo::status(Language::English, Some("joining"));
    assert!(live["network"].get("engineRunning").is_none());
    live["network"]["state"] = json!("joining");
    let answers = Answers {
        status: Status::read(&live),
        ..answers
    };
    let page = shown(
        Language::English,
        Link::Connected,
        false,
        Some(&answers),
        false,
        &Query::default(),
        None,
    );
    assert!(page.members.unwrap().loading);
    assert!(page.notices.is_empty());
}

#[test]
fn every_id_the_page_uses_has_wording_in_every_language() {
    let mut ids: Vec<String> = [
        "nav.mesh",
        "page.mesh.summary",
        "core.connecting",
        "core.unavailable",
        "mesh.demo",
        "mesh.empty",
        "mesh.empty.detail",
        "mesh.entry.attention",
        "mesh.action.network_settings",
        "mesh.search",
        "mesh.group",
        "mesh.filter",
        "mesh.sort",
        "mesh.view",
        "mesh.join",
        "mesh.security",
        "mesh.domain",
        "mesh.address",
        "mesh.region",
        "mesh.expanded",
        "mesh.collapsed",
        "mesh.column.member",
        "mesh.column.connection",
        "mesh.column.transport",
        "mesh.column.latency",
        "mesh.members.empty",
        "mesh.members.no_match",
        "mesh.members.offline",
        "mesh.offline",
        "mesh.settings.offline",
        "mesh.state.offline",
        "mesh.more",
        "mesh.count",
        "mesh.count.subnets",
        "mesh.error.members",
        "mesh.error.subnets",
        "mesh.error.paths",
        "mesh.own.identity",
        "mesh.own.roles",
        "mesh.own.advertised",
        "mesh.own.running",
        "mesh.own.none",
        "mesh.region.request",
        "mesh.region.withdraw",
        "mesh.region.submit",
        "mesh.role.relay",
        "mesh.role.host_mode",
        "mesh.network.add",
        "mesh.network.remove",
        "mesh.network.removed",
        "mesh.path.add",
        "mesh.path.edit",
        "mesh.path.remove",
        "mesh.settings.dns_enabled",
        "mesh.settings.suffix",
        "mesh.settings.suffix_invalid",
        "form.discard_title",
        "form.discard_body",
        "action.discard",
        "action.keep_editing",
        "mesh.retry",
        "mesh.self",
        "mesh.detail",
        "proxies.delay.ms",
        "mesh.failure.unsupported",
        "mesh.failure.managed_owner_conflict",
        "mesh.paths.managed",
        "mesh.paths.not_saved",
        "mesh.failure.other",
        "mesh.view.members",
        "mesh.view.subnets",
        "mesh.view.paths",
        "mesh.view.own",
        "mesh.advertiser.in_use",
        "mesh.advertiser.standby",
        "mesh.column.advertiser",
        "mesh.column.border",
        "mesh.column.link",
        "mesh.column.loss",
        "mesh.column.state",
        "mesh.column.subnet",
        "mesh.column.target",
        "mesh.column.type",
        "column.path",
        "mesh.detail.close",
        "mesh.detail.copy_subnet",
        "mesh.detail.cross_region",
        "mesh.detail.devices",
        "mesh.detail.hops",
        "mesh.detail.member",
        "mesh.detail.overlaps",
        "mesh.detail.path",
        "mesh.detail.path_state",
        "mesh.detail.role",
        "mesh.detail.state",
        "mesh.detail.via",
        "mesh.detail.subnet",
        "mesh.detail.subnets",
        "mesh.detail.vms",
        "mesh.direct",
        "mesh.direct.reason",
        "mesh.host_group.backup",
        "mesh.nat",
        "mesh.kind.host_group_count",
        "mesh.mark.local_overlap",
        "mesh.mark.multi_source",
        "mesh.mark.overlap",
        "mesh.mark.refused",
        "mesh.member.offline",
        "mesh.member.online",
        "mesh.path.active",
        "mesh.path.advertiser",
        "mesh.path.unreachable",
        "mesh.path_state.auto",
        "mesh.path_state.custom",
        "mesh.paths.custom",
        "mesh.paths.custom_none",
        "mesh.paths.default",
        "mesh.paths.links",
        "mesh.paths.links_none",
        "mesh.paths.pair",
        "mesh.paths.policy",
        "mesh.policy.hops",
        "mesh.policy.latency",
        "mesh.subnet.overlap",
        "mesh.subnets.empty",
        "mesh.subnets.no_match",
        "mesh.subnets.refused",
        "node.copied",
    ]
    .iter()
    .map(|id| (*id).to_owned())
    .collect();
    ids.extend(Query::GROUP_BYS.iter().map(|id| format!("mesh.group.{id}")));
    ids.extend(Query::FILTERS.iter().map(|id| match *id {
        "gateway" | "host" | "border" => format!("mesh.role.{id}"),
        other => format!("mesh.filter.{other}"),
    }));
    ids.extend(Query::SORTS.iter().map(|id| format!("mesh.sort.{id}")));
    for language in Language::ALL {
        for id in &ids {
            assert!(
                client_strings::find(language, id).is_some_and(|sentence| !sentence.is_empty()),
                "{id} in {}",
                language.id()
            );
        }
    }
}

// -----------------------------------------------------------------------------------------------------------
// Subnets, paths and the detail pane.

/// The sample answers of one shared question, in the order of the fixtures.
fn answers_of(command: &str) -> Vec<Value> {
    cases(command)
        .into_iter()
        .map(|case| case["answer"].clone())
        .collect()
}

/// The sample list of subnets that has a host group in it.
fn host_group_sample() -> Value {
    answers_of(Subnets::COMMAND)
        .into_iter()
        .find(|answer| answer.to_string().contains("host_group"))
        .expect("a sample with a host group")
}
