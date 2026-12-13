use super::*;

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

/// The sample list of subnets that has a host group in it.
fn host_group_sample() -> Value {
    answers_of(Subnets::COMMAND)
        .into_iter()
        .find(|answer| answer.to_string().contains("host_group"))
        .expect("a sample with a host group")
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
    assert_eq!(path_state(&words, Some("first_hop_only")), "First hop only");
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

/// A round of answers for the demo network, with what the test needs changed.
fn demo_answers(variant: Option<&str>, region: Option<crate::mesh_own::Region>) -> Answers {
    Answers {
        status: Status::read(&demo::status(Language::English, variant)),
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region,
        failed: Failed::default(),
    }
}

fn demo_page(language: Language, answers: &Answers) -> Shown {
    shown(
        language,
        Link::Connected,
        true,
        Some(answers),
        false,
        &Query::default(),
        None,
    )
}

#[test]
fn members_the_core_did_not_answer_are_an_error_not_old_data() {
    for language in Language::ALL {
        let mut answers = demo_answers(None, None);
        answers.failed.members = true;
        let members = demo_page(language, &answers).members.unwrap();
        let text = members.failure.expect("an error");
        assert_eq!(text, Words(language).get("mesh.error.members"));
        assert!(!text.is_empty() && !text.contains('{'));
        // Neither rows nor the sentence of an empty list stand beside it, and it is not the loading state.
        assert!(members.groups.is_empty() && members.empty.is_none() && !members.loading);
    }
    // An answered question has no error.
    let answers = demo_answers(None, None);
    assert_eq!(
        demo_page(Language::English, &answers)
            .members
            .unwrap()
            .failure,
        None
    );
    // The error does not hide the rest of the page.
    let mut failed = demo_answers(None, None);
    failed.failed.members = true;
    let page = demo_page(Language::English, &failed);
    assert!(page.header.is_some() && page.own.is_some());
}

#[test]
fn the_paths_are_editable_only_when_the_engine_runs_the_command() {
    let can_edit = |region: Option<crate::mesh_own::Region>| {
        let mut answers = demo_answers(Some("paths"), region);
        answers.paths = Some(Paths::read(
            &json!({"policy": "latency", "links": [], "custom": []}),
        ));
        demo_page(Language::English, &answers)
            .paths
            .expect("the paths")
            .can_edit
    };
    // No answer about the region, or one without the flag (kernel 0.4): read-only.
    assert!(!can_edit(None));
    assert!(!can_edit(Some(crate::mesh_own::Region::read(
        &json!({"code": "eu"})
    ))));
    assert!(!can_edit(Some(crate::mesh_own::Region::read(
        &json!({"canEditPaths": false})
    ))));
    assert!(can_edit(Some(crate::mesh_own::Region::read(
        &json!({"canEditPaths": true})
    ))));
}

#[test]
fn the_page_of_this_device_is_built_from_the_snapshot_and_the_region() {
    let region = crate::mesh_own::Region::read(&json!({
        "code": "eu",
        "request": {"region": "ap", "state": "pending"},
        "targets": [{"code": "ap", "latencyMs": 80}],
        "canRequest": true,
        "canWithdraw": true,
        "canSetRelay": true,
        "canSetHostMode": true,
        "canAdvertise": true,
    }));
    let answers = demo_answers(Some("pending"), Some(region));
    let page = demo_page(Language::English, &answers);
    let own = page.own.expect("the device");
    assert_eq!(own.identity.len(), 3);
    let region = own.region.expect("the region");
    assert!(region.status.is_some() && region.can_withdraw && !region.can_request);
    assert!(own.roles.is_some() && own.advertising.is_some() && !own.running.is_empty());
    // The dialogs have the network, the targets and the settings.
    let forms = page.forms.expect("the forms");
    assert_eq!(forms.network_id, "office");
    assert_eq!(forms.targets.len(), 1);
    assert_eq!(
        forms.settings.and_then(|settings| settings.dns_enabled),
        Some(true)
    );
    // The notices of the region belong to the device's page, not to the banners.
    assert!(page
        .notices
        .iter()
        .all(|notice| !notice.text.contains("Awaiting")));
}

#[test]
fn a_page_without_a_network_or_a_device_has_no_page_of_this_device() {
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
    let page = demo_page(Language::English, &none);
    assert!(page.own.is_none() && page.forms.is_none());
    // A network the snapshot gives no device for: the dialogs work, the page of the device is not drawn.
    let mut status = demo::status(Language::English, None);
    status.as_object_mut().unwrap().remove("self");
    let mut answers = demo_answers(None, None);
    answers.status = Status::read(&status);
    let page = demo_page(Language::English, &answers);
    assert!(page.own.is_none() && page.forms.is_some());
}

#[test]
fn a_region_the_core_did_not_answer_leaves_the_region_without_actions() {
    let answers = demo_answers(None, None);
    let own = demo_page(Language::English, &answers).own.unwrap();
    let region = own.region.unwrap();
    assert!(!region.can_request && !region.can_withdraw && region.status.is_none());
    assert!(demo_page(Language::English, &answers)
        .forms
        .unwrap()
        .targets
        .is_empty());
}
