//! Tests of the parameters the mesh page shows and sends for this device.

use super::*;
use client_strings::Language;

fn words(language: Language) -> Words {
    Words(language)
}

fn demo(variant: Option<&str>) -> Value {
    mesh::demo::status(Language::English, variant)
}

fn region(request: Option<RegionChange>, suggestion: Option<&str>) -> Region {
    Region {
        code: Some("eu".into()),
        request,
        suggestion: suggestion.map(|region| RegionSuggestion {
            region: region.into(),
        }),
        targets: vec![
            RegionTarget {
                code: "ap".into(),
                latency_ms: Some(80),
            },
            RegionTarget {
                code: "na".into(),
                latency_ms: None,
            },
        ],
        can_request: true,
        can_withdraw: false,
        can_edit_paths: true,
        can_set_policy: true,
        can_set_relay: true,
        can_set_host_mode: true,
        can_advertise: true,
    }
}

fn shown_for(language: Language, region: Option<&Region>) -> OwnShown {
    let status = demo(None);
    own_shown(&words(language), Own::read(&status).as_ref(), region, None).unwrap()
}

fn form(name: &str, secret: &str, peers: &str, address: &str, standard: bool) -> NetworkForm {
    NetworkForm {
        name: name.into(),
        secret: secret.into(),
        peers: peers.into(),
        address: address.into(),
        range: String::new(),
        // The kernel is taken to accept a blank address here; the tests of the other answer set it off.
        auto_address: true,
        dns: true,
        listen: String::new(),
        standard: Some(standard),
    }
}

#[test]
fn the_listening_port_is_optional_and_checked() {
    let mut one = form("office", "s3cret", "hub.example.com", "10.0.0.5/24", false);
    assert_eq!(one.problem(), None);
    assert!(one.config().unwrap()["node"].get("listen").is_none());
    one.listen = " 12000 ".into();
    assert_eq!(one.problem(), None);
    assert_eq!(
        one.config().unwrap()["node"]["listen"],
        json!([
            {"transport": "tcp", "port": 12000},
            {"transport": "udp", "port": 12000},
        ])
    );
    for bad in ["0", "65536", "-1", "abc", "1.5", "１１"] {
        one.listen = bad.into();
        assert_eq!(one.problem(), Some(FormProblem::Port), "{bad}");
        assert_eq!(one.config(), None);
    }
    one.listen = "65535".into();
    assert_eq!(one.problem(), None);
}

#[test]
fn there_is_no_page_without_the_device() {
    assert_eq!(Own::read(&json!({"network": {"id": "x"}})), None);
    assert_eq!(own_shown(&words(Language::English), None, None, None), None);
}

#[test]
fn the_identity_is_name_domain_and_address_in_that_order() {
    for language in Language::ALL {
        let own = shown_for(language, None);
        let keys: Vec<&str> = own.identity.iter().map(|line| line.key).collect();
        assert_eq!(keys, ["name", "domain", "address"]);
        assert_eq!(own.identity[0].value, "par-pc");
        assert!(!own.identity[0].mono);
        assert_eq!(own.identity[0].copy, None);
        assert!(own.identity[1].mono && own.identity[2].mono);
        assert_eq!(own.identity[1].value, "par-pc.eu.mesh.internal");
        assert_eq!(own.identity[2].value, "10.144.144.5/24");
        assert_eq!(
            own.identity[1].copy.as_deref(),
            Some(words(language).get("mesh.domain.copy").as_str())
        );
        assert_eq!(
            own.identity[2].copy.as_deref(),
            Some(words(language).get("mesh.address.copy").as_str())
        );
    }
}

#[test]
fn the_domain_the_list_knows_stands_in_when_the_snapshot_has_none() {
    let mut status = demo(None);
    status["self"].as_object_mut().unwrap().remove("domain");
    let own = Own::read(&status);
    let shown = own_shown(
        &words(Language::English),
        own.as_ref(),
        None,
        Some("x.mesh.internal"),
    )
    .unwrap();
    assert_eq!(shown.identity[1].value, "x.mesh.internal");
    let bare = own_shown(&words(Language::English), own.as_ref(), None, None).unwrap();
    assert_eq!(bare.identity.len(), 2);
}

#[test]
fn the_region_says_where_and_why() {
    let own = shown_for(Language::English, None);
    let region = own.region.unwrap();
    assert_eq!(region.current, "Europe · Lowest latency to fra-border");
    assert_eq!(region.status, None);
    // Without the shared layer's answer nothing can be asked.
    assert!(!region.can_request && !region.can_withdraw);
}

#[test]
fn a_waiting_request_blocks_another_and_names_the_region() {
    let waiting = region(
        Some(RegionChange {
            region: "ap".into(),
            state: "pending".into(),
            reject_reason: None,
        }),
        None,
    );
    let mut waiting = waiting;
    waiting.can_withdraw = true;
    let shown = shown_for(Language::English, Some(&waiting)).region.unwrap();
    let status = shown.status.unwrap();
    assert_eq!(status.tone, Tone::Info);
    assert_eq!(
        status.text,
        words(Language::English).fmt("mesh.region.pending_request", &["Asia Pacific"])
    );
    assert_eq!(status.reason, None);
    assert!(!shown.can_request);
    assert!(shown.can_withdraw);
    assert_eq!(shown.preselected.as_deref(), Some("ap"));
}

#[test]
fn a_refused_request_is_a_warning_with_its_reason() {
    let refused = region(
        Some(RegionChange {
            region: "ap".into(),
            state: "rejected".into(),
            reject_reason: Some("Not now".into()),
        }),
        Some("na"),
    );
    for language in Language::ALL {
        let shown = shown_for(language, Some(&refused)).region.unwrap();
        let status = shown.status.unwrap();
        assert_eq!(status.tone, Tone::Warning);
        assert_eq!(
            status.text,
            words(language).get("mesh.notice.region_rejected")
        );
        assert_eq!(
            status.reason,
            Some(words(language).fmt("mesh.region.reason", &["Not now"]))
        );
        assert!(shown.can_request && !shown.can_withdraw);
        // The suggestion wins over the region asked for before.
        assert_eq!(shown.preselected.as_deref(), Some("na"));
    }
}

#[test]
fn a_suggestion_is_an_information_line() {
    let suggested = region(None, Some("ap"));
    let shown = shown_for(Language::English, Some(&suggested))
        .region
        .unwrap();
    let status = shown.status.unwrap();
    assert_eq!(status.tone, Tone::Info);
    assert_eq!(
        status.text,
        words(Language::English).fmt("mesh.notice.region_suggestion", &["Asia Pacific"])
    );
    assert_eq!(shown.preselected.as_deref(), Some("ap"));
}

#[test]
fn the_roles_are_the_switches_the_snapshot_has() {
    let own = shown_for(Language::English, Some(&region(None, None)));
    assert_eq!(
        own.roles,
        Some(RolesShown {
            relay: Some(true),
            host_mode: Some(false)
        })
    );
    let mut status = demo(None);
    let own = status["self"].as_object_mut().unwrap();
    own.remove("relay");
    own.remove("hostMode");
    let shown = own_shown(
        &words(Language::English),
        Own::read(&status).as_ref(),
        Some(&region(None, None)),
        None,
    )
    .unwrap();
    assert_eq!(shown.roles, None);
}

#[test]
fn what_is_advertised_comes_first_then_what_could_be() {
    let own = shown_for(Language::English, Some(&region(None, None)));
    let rows = own.advertising.unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].cidr, "192.168.50.0/24");
    assert_eq!(rows[0].action, Some(Advertise::Stop));
    assert_eq!(rows[0].hint, None);
    assert_eq!(rows[1].cidr, "10.8.0.0/24");
    assert_eq!(rows[1].action, Some(Advertise::Start));
    assert_eq!(
        rows[1].hint.as_deref(),
        Some(
            words(Language::English)
                .fmt("mesh.advertise.suggested", &["en0"])
                .as_str()
        )
    );
    // A public range has a note and no button.
    assert_eq!(rows[2].cidr, "203.0.113.0/24");
    assert_eq!(rows[2].action, None);
    assert_eq!(
        rows[2].hint.as_deref(),
        Some(
            words(Language::English)
                .get("mesh.advertise.public")
                .as_str()
        )
    );
    assert_eq!(own.advertising_empty, None);
}

#[test]
fn an_advertised_range_is_not_suggested_twice() {
    let mut status = demo(None);
    status["self"]["advertised"] = json!([{"cidr": "10.8.0.0/24"}, "192.168.50.0/24"]);
    let shown = own_shown(
        &words(Language::English),
        Own::read(&status).as_ref(),
        Some(&region(None, None)),
        None,
    )
    .unwrap();
    let rows = shown.advertising.unwrap();
    let cidrs: Vec<&str> = rows.iter().map(|row| row.cidr.as_str()).collect();
    assert_eq!(cidrs, ["10.8.0.0/24", "192.168.50.0/24", "203.0.113.0/24"]);
}

#[test]
fn the_controls_the_engine_does_not_run_are_left_out() {
    // No reply, or a reply of kernel 0.4 (no `mesh_commands`): every flag is false.
    let mut closed = region(None, None);
    closed.can_edit_paths = false;
    closed.can_set_policy = false;
    closed.can_set_relay = false;
    closed.can_set_host_mode = false;
    closed.can_advertise = false;
    for region in [None, Some(&closed)] {
        let own = shown_for(Language::English, region);
        assert_eq!(own.roles, None);
        // The advertised range is listed without 停止通告; the suggestions are not shown.
        let rows = own.advertising.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cidr, "192.168.50.0/24");
        assert_eq!(rows[0].action, None);
    }
    // One command listed: only its switch.
    let mut relay = closed.clone();
    relay.can_set_relay = true;
    assert_eq!(
        shown_for(Language::English, Some(&relay)).roles,
        Some(RolesShown {
            relay: Some(true),
            host_mode: None
        })
    );
    // The shared answer maps the flags one to one; absent flags are false.
    let read = Region::read(&json!({"canEditPaths": true, "canSetRelay": true}));
    assert!(read.can_edit_paths && read.can_set_relay);
    assert!(!read.can_set_policy && !read.can_set_host_mode && !read.can_advertise);
    let none = Region::read(&json!({}));
    assert!(
        !none.can_edit_paths
            && !none.can_set_policy
            && !none.can_set_relay
            && !none.can_set_host_mode
            && !none.can_advertise
    );
}

#[test]
fn nothing_to_advertise_says_so() {
    let mut status = demo(None);
    status["self"]["advertised"] = json!([]);
    status["self"]["suggestedSubnets"] = json!([]);
    let shown = own_shown(
        &words(Language::English),
        Own::read(&status).as_ref(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(shown.advertising, Some(Vec::new()));
    assert_eq!(
        shown.advertising_empty,
        Some(words(Language::English).get("mesh.advertise.none"))
    );
    status["self"].as_object_mut().unwrap().remove("advertised");
    status["self"]
        .as_object_mut()
        .unwrap()
        .remove("suggestedSubnets");
    let bare = own_shown(
        &words(Language::English),
        Own::read(&status).as_ref(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(bare.advertising, None);
    assert_eq!(bare.advertising_empty, None);
}

#[test]
fn the_nat_type_is_a_line_of_how_it_runs_only_when_the_kernel_gives_it() {
    let mut status = demo(None);
    let shown = |status: &Value| {
        own_shown(
            &words(Language::English),
            Own::read(status).as_ref(),
            None,
            None,
        )
        .unwrap()
    };
    assert!(shown(&status).running.iter().any(|line| line.key == "nat"));
    // An older kernel gives no `nat`, and a type of a later version is not shown: no line either way.
    status["self"].as_object_mut().unwrap().remove("nat");
    assert!(!shown(&status).running.iter().any(|line| line.key == "nat"));
    status["self"]["nat"] = json!({"type": "double"});
    assert!(!shown(&status).running.iter().any(|line| line.key == "nat"));
    status["self"]["nat"] = json!({"type": "symmetric"});
    let own = shown(&status);
    let line = own.running.iter().find(|line| line.key == "nat").unwrap();
    assert_eq!(line.label, "NAT type");
    assert_eq!(line.value, "Symmetric");
}

#[test]
fn how_it_runs_is_the_ports_the_nat_the_forwarding_and_the_backbone() {
    let own = shown_for(Language::English, None);
    let keys: Vec<&str> = own.running.iter().map(|line| line.key).collect();
    assert_eq!(keys, ["listen", "nat", "forwarding"]);
    assert_eq!(own.running[0].value, "TCP 11010 · UDP 11010");
    assert!(own.running[0].mono);
    assert_eq!(own.running[1].value, "Cone");
    assert!(!own.running[1].mono);
    assert_eq!(
        own.running[2].value,
        words(Language::English).get("mesh.forwarding.on")
    );
    let mut status = demo(None);
    status["self"]["backbone"] = json!({"state": "partial", "linksUp": 1, "linksTotal": 2});
    let shown = own_shown(
        &words(Language::English),
        Own::read(&status).as_ref(),
        None,
        None,
    )
    .unwrap();
    let backbone = shown.running.last().unwrap();
    assert_eq!(backbone.key, "backbone");
    assert_eq!(
        backbone.value,
        format!(
            "{} · {}",
            words(Language::English).fmt("mesh.backbone.links", &["1", "2"]),
            words(Language::English).get("mesh.backbone.partial")
        )
    );
    // Without counts the state stands alone; an unknown state is "unavailable".
    assert_eq!(
        backbone_text(
            &words(Language::English),
            &Backbone {
                state: "sideways".into(),
                links_up: None,
                links_total: None
            }
        ),
        words(Language::English).get("mesh.backbone.unavailable")
    );
    assert_eq!(
        ip_forwarding(&words(Language::English), Some("whatever")),
        None
    );
}

#[test]
fn the_reason_is_trimmed_and_cut() {
    assert_eq!(reason("   "), None);
    assert_eq!(
        reason("  closer to the office "),
        Some("closer to the office".into())
    );
    let long = "字".repeat(MAX_REASON + 20);
    assert_eq!(reason(&long).unwrap().chars().count(), MAX_REASON);
}

fn forms() -> Forms {
    let status = Status::read(&demo(Some("paths")));
    Forms::new(&status, None, None).unwrap()
}

#[test]
fn the_commands_go_inside_runtime_control() {
    let forms = forms();
    let relay = Change::Relay(false).request(&forms).unwrap();
    assert_eq!(relay.command, "runtime_control");
    assert!(relay.changes);
    assert_eq!(
        relay.args,
        json!({"request": {"cmd": "mesh_set_relay", "network": "office", "enabled": false}})
    );
    let region = Change::RequestRegion {
        region: "ap".into(),
        reason: None,
    }
    .request(&forms)
    .unwrap();
    // No reason, no field.
    assert_eq!(
        region.args,
        json!({"request": {"cmd": "mesh_request_region", "network": "office", "region": "ap"}})
    );
    let with = Change::RequestRegion {
        region: "ap".into(),
        reason: Some("closer".into()),
    }
    .request(&forms)
    .unwrap();
    assert_eq!(with.args["request"]["reason"], "closer");
    assert_eq!(
        Change::WithdrawRegion.request(&forms).unwrap().args["request"]["cmd"],
        "mesh_withdraw_region_request"
    );
    assert_eq!(
        Change::HostMode(true).request(&forms).unwrap().args["request"]["cmd"],
        "mesh_set_host_mode"
    );
    let advertise = Change::Advertise("10.8.0.0/24".into())
        .request(&forms)
        .unwrap();
    assert_eq!(advertise.args["request"]["cmd"], "mesh_advertise");
    assert_eq!(advertise.args["request"]["cidr"], "10.8.0.0/24");
    assert_eq!(
        Change::Withdraw("10.8.0.0/24".into())
            .request(&forms)
            .unwrap()
            .args["request"]["cmd"],
        "mesh_withdraw"
    );
    // The domain names switch of a network names it, so that the core saves the choice with that network.
    let dns = Change::Dns {
        enabled: true,
        suffix: "mesh.internal".into(),
    }
    .request(&forms)
    .unwrap();
    assert_eq!(
        dns.args,
        json!({"request": {
            "cmd": "mesh_set_dns", "network": "office", "enabled": true, "suffix": "mesh.internal"
        }})
    );
    let policy = Change::Policy("hops".into()).request(&forms).unwrap();
    assert_eq!(policy.args["request"]["policy"], "hops");
    assert_eq!(policy.args["request"]["network"], "office");
}

#[test]
fn saving_and_removing_are_the_cores_own_commands() {
    let forms = forms();
    let saved = Change::Save(json!({"config_version": 1}))
        .request(&forms)
        .unwrap();
    assert_eq!(saved.command, "save_mesh_network");
    assert_eq!(saved.args, json!({"config": {"config_version": 1}}));
    let removed = Change::Remove("office".into()).request(&forms).unwrap();
    assert_eq!(removed.command, "remove_mesh_network");
    assert_eq!(removed.args, json!({"network": "office"}));
    assert!(removed.changes);
    let names = networks_request();
    assert_eq!(names.command, "mesh_networks");
    assert!(!names.changes);
    assert_eq!(
        saved_names(&json!([{"name": "a"}, {"id": "x"}, {"name": "b"}])),
        ["a", "b"]
    );
    assert!(saved_names(&json!({"a": 1})).is_empty());
}

#[test]
fn the_settings_are_read_from_the_network() {
    let settings = Settings::read(&demo(None)).unwrap();
    assert_eq!(settings.dns_enabled, Some(true));
    assert_eq!(settings.suffix.as_deref(), Some("mesh.internal"));
    assert_eq!(settings.policy.as_deref(), Some("latency"));
    let bare = Settings::read(&json!({"network": {"id": "x"}})).unwrap();
    assert_eq!(
        bare,
        Settings {
            dns_enabled: None,
            suffix: None,
            policy: None,
            device_managed: false,
            not_saved: false,
            engine_running: true
        }
    );
    let offline = Settings::read(&json!({"network": {"id": "x", "engineRunning": false}}));
    assert!(!offline.unwrap().engine_running);
    // Values left in a placeholder are not offered as settings while no engine runs.
    let stale = Settings::read(&json!({"network": {
        "id": "x", "dnsEnabled": true, "routingPolicy": "hops", "engineRunning": false
    }}))
    .unwrap();
    assert_eq!((stale.dns_enabled, stale.policy), (None, None));
    let managed =
        Settings::read(&json!({"network": {"routingPolicy": "hops", "deviceManaged": true}}));
    assert!(managed.unwrap().device_managed);
    let foreign =
        Settings::read(&json!({"network": {"routingPolicy": "hops", "savedHere": false}})).unwrap();
    assert!(foreign.not_saved && !foreign.device_managed);
    assert_eq!(Settings::read(&json!({})), None);
}

#[test]
fn a_suffix_has_two_labels_and_ends_in_internal() {
    for good in ["mesh.internal", "office.mesh.INTERNAL", "a-b.c1.internal"] {
        assert!(Settings::valid_suffix(good), "{good}");
    }
    for bad in [
        "internal",
        "mesh.local",
        "mesh..internal",
        ".internal",
        "mesh internal",
        "mésh.internal",
        "",
    ] {
        assert!(!Settings::valid_suffix(bad), "{bad}");
    }
    let long = format!("{}.internal", "a".repeat(200));
    assert!(!Settings::valid_suffix(&long));
}

#[test]
fn the_form_wants_a_name_a_secret_and_a_peer() {
    let good = form(
        "office",
        "s3cret",
        "203.0.113.10:11010",
        "10.0.0.5/24",
        false,
    );
    assert_eq!(good.problem(), None);
    assert_eq!(
        form("  ", "s", "a.example", "10.0.0.5/24", false).problem(),
        Some(FormProblem::Name)
    );
    assert_eq!(
        form("a/b", "s", "a.example", "10.0.0.5/24", false).problem(),
        Some(FormProblem::Name)
    );
    assert_eq!(
        form(&"n".repeat(65), "s", "a.example", "10.0.0.5/24", false).problem(),
        Some(FormProblem::Name)
    );
    assert_eq!(
        form(&"名".repeat(64), "s", "a.example", "10.0.0.5/24", false).problem(),
        None
    );
    assert_eq!(
        form("office", "", "a.example", "10.0.0.5/24", false).problem(),
        Some(FormProblem::Secret)
    );
    assert_eq!(
        form("office", "s", " \n\r\n ", "10.0.0.5/24", false).problem(),
        Some(FormProblem::Peers)
    );
    assert_eq!(
        form(
            "office",
            "s",
            "a.example\nnot a peer\n",
            "10.0.0.5/24",
            false
        )
        .problem(),
        Some(FormProblem::Peer("not a peer".into()))
    );
    assert_eq!(
        form("office", "s", "a.example", "10.0.0.5", false).problem(),
        Some(FormProblem::Address)
    );
    assert_eq!(
        form("office", "s", "a.example", " 10.0.0.5/24 ", false).problem(),
        None
    );
}

#[test]
fn a_blank_address_is_automatic_and_only_the_standard_mode_takes_it() {
    // Standard mode (the kernel's `legacy` kind): blank means automatic, with no `node.address` written.
    for empty in ["", "   "] {
        let form = form("office", "s", "a.example", empty, true);
        assert_eq!(form.problem(), None);
        let config = form.config().unwrap();
        assert_eq!(config["node"], json!({}));
        assert_eq!(config["network"]["kind"], "legacy");
    }
    // Forward secrecy needs a fixed address.
    let secure = form("office", "s", "a.example", "", false);
    assert_eq!(secure.problem(), Some(FormProblem::AutoNeedsStandard));
    assert_eq!(secure.config(), None);
}

#[test]
fn a_blank_address_is_required_while_the_kernel_does_not_take_one() {
    for standard in [true, false] {
        for empty in ["", "   "] {
            let mut blank = form("office", "s", "a.example", empty, standard);
            blank.auto_address = false;
            assert_eq!(blank.problem(), Some(FormProblem::AddressMissing));
            assert_eq!(blank.config(), None);
            blank.range = "10.9.0.0/24".into();
            assert_eq!(blank.problem(), Some(FormProblem::AddressMissing));
        }
    }
    // A fixed address is taken either way.
    let mut fixed = form("office", "s", "a.example", "10.0.0.5/24", true);
    fixed.auto_address = false;
    assert_eq!(fixed.problem(), None);
    assert_eq!(fixed.config().unwrap()["node"]["address"], "10.0.0.5/24");
    // The sentence is the required one, and the note under the field follows the same answer.
    let words = words(Language::ALL[0]);
    assert_eq!(
        NetworkForm::problem_text(&words, &FormProblem::AddressMissing),
        words.get("mesh.add.problem_address_missing")
    );
    assert_eq!(
        client_view::mesh_address::address_hint(false),
        "mesh.add.address_hint_required"
    );
}

#[test]
fn the_service_answer_decides_whether_a_blank_address_is_offered() {
    assert!(auto_address_of(&json!({"autoAddress": true})));
    for answer in [
        json!({"autoAddress": false}),
        json!({}),
        json!([]),
        json!(null),
    ] {
        assert!(!auto_address_of(&answer), "{answer}");
    }
    assert_eq!(auto_address_request().command, "view.address_plan");
    // The demo service is built with the kernel feature, so it offers the blank address.
    let mut answer = crate::mesh::demo::answer("mesh_network_form");
    let (prefill, _) = NetworkForm::prefill(&answer, "office").unwrap();
    assert!(prefill.auto_address);
    answer["autoAddress"] = json!(false);
    let (prefill, _) = NetworkForm::prefill(&answer, "office").unwrap();
    assert!(!prefill.auto_address);
    answer.as_object_mut().unwrap().remove("autoAddress");
    let (prefill, _) = NetworkForm::prefill(&answer, "office").unwrap();
    assert!(!prefill.auto_address);
}

#[test]
fn the_range_belongs_to_the_automatic_address_and_is_a_private_canonical_range() {
    let mut auto = form("office", "s", "a.example", "", true);
    auto.range = " 198.51.100.0/24 ".into();
    // 198.51.100.0/24 is a documentation range, not a private one.
    assert_eq!(auto.problem(), Some(FormProblem::Range));
    for good in ["10.9.0.0/24", " 192.168.50.0/24 "] {
        auto.range = good.into();
        assert_eq!(auto.problem(), None, "{good}");
        assert_eq!(
            auto.config().unwrap()["node"],
            json!({"auto_network": good.trim()})
        );
    }
    for bad in [
        "10.9.0.1/24",
        "10.9.0.0",
        "10.9.0.0/31",
        "fd00::/8",
        "192.0.2.0/24",
    ] {
        auto.range = bad.into();
        assert_eq!(auto.problem(), Some(FormProblem::Range), "{bad}");
        assert_eq!(auto.config(), None);
    }
    // A fixed address and a range together are refused.
    let mut fixed = form("office", "s", "a.example", "10.9.0.5/24", true);
    fixed.range = "10.9.0.0/24".into();
    assert_eq!(fixed.problem(), Some(FormProblem::RangeWithAddress));
    fixed.range.clear();
    assert_eq!(fixed.problem(), None);
    assert_eq!(
        fixed.config().unwrap()["node"],
        json!({"address": "10.9.0.5/24"})
    );
}

#[test]
fn the_virtual_address_must_be_an_ipv4_address_with_a_prefix_when_it_is_written() {
    for bad in [
        "10.0.0.5",
        "10.0.0.5/31",
        "10.0.0.300/24",
        "fd00::1/64",
        "auto",
    ] {
        assert_eq!(
            form("office", "s", "a.example", bad, false).problem(),
            Some(FormProblem::Address),
            "{bad}"
        );
    }
    assert_eq!(
        form("office", "s", "a.example", "10.144.144.5/24", false).problem(),
        None
    );
}

#[test]
fn the_domain_names_switch_is_written_as_dns_enabled() {
    let mut one = form("office", "s", "a.example", "10.0.0.5/24", false);
    assert_eq!(one.config().unwrap()["dns"], json!({"enabled": true}));
    one.dns = false;
    assert_eq!(one.config().unwrap()["dns"], json!({"enabled": false}));
}

#[test]
fn the_encryption_mode_is_chosen_by_the_user() {
    // The form starts without a mode and never picks one.
    let mut none = form("office", "s", "a.example", "10.0.0.5/24", false);
    none.standard = None;
    assert_eq!(none.problem(), Some(FormProblem::EncryptionMissing));
    assert_eq!(none.config(), None);
    for mode in [false, true] {
        none.standard = Some(mode);
        assert_eq!(none.problem(), None);
        assert!(none.config().is_some());
    }
    // Every earlier problem is still said first.
    let mut early = form("office", "s", "a.example", "10.0.0.5", false);
    early.standard = None;
    assert_eq!(early.problem(), Some(FormProblem::Address));
}

#[test]
fn every_problem_has_a_sentence_in_every_language() {
    for language in Language::ALL {
        let words = words(language);
        for problem in [
            FormProblem::Name,
            FormProblem::Secret,
            FormProblem::Peers,
            FormProblem::Peer("x y".into()),
            FormProblem::Address,
            FormProblem::AddressMissing,
            FormProblem::Range,
            FormProblem::RangeWithAddress,
            FormProblem::AutoNeedsStandard,
            FormProblem::EncryptionMissing,
            FormProblem::Port,
        ] {
            let sentence = NetworkForm::problem_text(&words, &problem);
            assert!(!sentence.is_empty());
        }
        assert!(
            NetworkForm::problem_text(&words, &FormProblem::Peer("x y".into())).contains("x y")
        );
    }
}

#[test]
fn a_peer_is_a_host_with_a_scheme_and_a_port_that_may_be_left_out() {
    let peer = |line: &str| read_peer(line).map(|peer| (peer.server, peer.port, peer.transport));
    assert_eq!(peer("a.example"), Some(("a.example".into(), 11010, "tcp")));
    assert_eq!(
        peer("udp://a.example:9"),
        Some(("a.example".into(), 9, "udp"))
    );
    assert_eq!(
        peer("TCP://203.0.113.10:65535"),
        Some(("203.0.113.10".into(), 65535, "tcp"))
    );
    assert_eq!(peer("[fd00::1]"), Some(("fd00::1".into(), 11010, "tcp")));
    assert_eq!(peer("[fd00::1]:7"), Some(("fd00::1".into(), 7, "tcp")));
    for bad in [
        "",
        "tcp://",
        ":11010",
        "a.example:0",
        "a.example:65536",
        "a.example:+80",
        "a.example:80:90",
        "fd00::1",
        "[fd00::1",
        "[fd00::1]x",
        "[fd00::1]:",
        "[not-an-address]",
        "a_b.example",
        "ä.example",
    ] {
        assert_eq!(peer(bad), None, "{bad}");
    }
}

#[test]
fn a_virtual_address_has_a_prefix_of_8_to_30() {
    for good in ["10.0.0.5/24", "192.168.1.1/8", "10.1.2.3/30"] {
        assert!(valid_address(good), "{good}");
    }
    for bad in [
        "10.0.0.5",
        "10.0.0.5/7",
        "10.0.0.5/31",
        "10.0.0/24",
        "1/24",
        "fd00::1/64",
        "10.0.0.5/+24",
        "10.0.0.5/",
    ] {
        assert!(!valid_address(bad), "{bad}");
    }
}

#[test]
fn the_configuration_is_the_cores_with_the_secret() {
    let config = form(
        " office ",
        "s3cret",
        "203.0.113.10\nudp://b.example:9",
        "10.0.0.5/24",
        false,
    )
    .config()
    .unwrap();
    assert_eq!(config["config_version"], 1);
    assert_eq!(config["network"]["name"], "office");
    assert_eq!(config["network"]["secret"], "s3cret");
    assert_eq!(config["network"]["kind"], "managed");
    assert_eq!(config["network"]["secure_mode"], true);
    assert_eq!(config["node"], json!({"address": "10.0.0.5/24"}));
    assert_eq!(
        config["peers"],
        json!([
            {"server": "203.0.113.10", "port": 11010, "transport": "tcp"},
            {"server": "b.example", "port": 9, "transport": "udp"}
        ])
    );
    let standard = form("office", "s", "a.example", "10.0.0.5/24", true)
        .config()
        .unwrap();
    assert_eq!(standard["network"]["kind"], "legacy");
    assert_eq!(standard["network"]["secure_mode"], false);
    assert_eq!(standard["node"]["address"], "10.0.0.5/24");
    assert_eq!(
        form("", "s", "a.example", "10.0.0.5/24", false).config(),
        None
    );
}

#[test]
fn the_paths_of_the_snapshot_are_drafts_by_member_id() {
    let status = demo(Some("paths"));
    let slots = current_paths(&status);
    assert_eq!(slots.len(), 4);
    assert_eq!(slots[0].id, "p-1");
    assert_eq!(
        slots[0].draft,
        PathDraft {
            is_member: false,
            target: "192.0.2.0/24".into(),
            via: vec!["m-1".into()],
            bidirectional: false,
        }
    );
    assert_eq!(
        slots[1].draft,
        PathDraft {
            is_member: true,
            target: "m-3".into(),
            via: vec!["m-1".into()],
            bidirectional: false,
        }
    );
    // Several waypoints keep their order.
    let mut several = status.clone();
    several["paths"][1] = json!({
        "id": "p-2", "target": {"peer": "m-5"}, "via": ["m-1", "m-3"], "state": "active"
    });
    assert_eq!(
        current_paths(&several)[1].draft,
        PathDraft {
            is_member: true,
            target: "m-5".into(),
            via: vec!["m-1".into(), "m-3".into()],
            bidirectional: false,
        }
    );
    assert_eq!(
        routing(&several, None, None).unwrap()[1],
        json!({"to_peer": "10.144.144.6", "via": ["10.144.144.1", "10.144.144.3"]})
    );
    assert!(current_paths(&demo(None)).is_empty());
    let members = path_members(&status);
    assert_eq!(members.len(), 4);
    assert_eq!(members[0].name, "fra-border");
}

#[test]
fn a_draft_needs_a_target_and_one_to_six_waypoints() {
    let draft = |is_member: bool, target: &str, via: &[&str]| PathDraft {
        is_member,
        target: target.into(),
        via: via.iter().map(|id| (*id).to_owned()).collect(),
        bidirectional: false,
    };
    assert_eq!(path_problem(&draft(true, "m-5", &["m-1"])), None);
    assert_eq!(
        path_problem(&draft(false, "192.168.20.0/24", &["m-1"])),
        None
    );
    assert_eq!(
        path_problem(&draft(true, " ", &["m-1"])),
        Some("mesh.path.problem_target")
    );
    assert_eq!(
        path_problem(&draft(false, "192.168.20.0", &["m-1"])),
        Some("mesh.path.problem_subnet")
    );
    assert_eq!(
        path_problem(&draft(true, "m-5", &[])),
        Some("mesh.path.problem_waypoints")
    );
    assert_eq!(
        path_problem(&draft(true, "m-5", &["a", "b", "c", "d", "e", "f", "g"])),
        Some("mesh.path.problem_waypoints")
    );
    assert!(
        path_problem_text(&words(Language::English), "mesh.path.problem_waypoints").contains('6')
    );
}

#[test]
fn a_subnet_is_an_address_with_a_prefix() {
    for good in ["192.168.20.0/24", "fd00::/8", "10.0.0.0/0", "::1/128"] {
        assert!(is_subnet(good), "{good}");
    }
    for bad in [
        "1/8",
        "192.168.20.0",
        "192.168.20.0/33",
        "fd00::/129",
        "fd00::/",
        "x/8",
        "10.0.0.0/-1",
    ] {
        assert!(!is_subnet(bad), "{bad}");
    }
}

#[test]
fn a_path_write_requires_a_supported_snapshot_but_not_existing_rows() {
    let mut status = demo(Some("paths"));
    let change = Change::Paths {
        remove: None,
        add: Some(PathDraft {
            is_member: true,
            target: "m-3".into(),
            via: vec!["m-1".into()],
            bidirectional: false,
        }),
    };
    status.as_object_mut().unwrap().remove("paths");
    let make_forms = |raw: &Value| Forms::new(&Status::read(raw), None, None).unwrap();
    assert_eq!(change.request(&make_forms(&status)), Err("unsupported"));
    status["paths"] = json!([]);
    let request = change.request(&make_forms(&status)).unwrap();
    assert_eq!(request.command, "runtime_control");
    assert_eq!(request.args["request"]["cmd"], "mesh_set_paths");
    assert_eq!(request.args["request"]["network"], "office");
    assert_eq!(
        request.args["request"]["paths"],
        json!([{"to_peer": "10.144.144.3", "via": ["10.144.144.1"]}])
    );
}

#[test]
fn the_whole_list_of_paths_goes_by_virtual_address() {
    let mut status = demo(Some("paths"));
    let [a, b, c] = ["192.0.2.1", "192.0.2.2", "192.0.2.3"];
    for (index, ip) in [a, b, c].iter().enumerate() {
        status["members"][index]["address"] = json!(format!("{ip}/24"));
    }
    let kept = routing(&status, None, None).unwrap();
    assert_eq!(kept.len(), 4);
    assert_eq!(kept[0], json!({"to_subnet": "192.0.2.0/24", "via": [a]}));
    assert_eq!(kept[1], json!({"to_peer": c, "via": [a]}));
    assert_eq!(
        kept[2],
        json!({"to_subnet": "198.51.100.0/24", "via": [a, c]})
    );
    assert_eq!(kept[3], json!({"to_subnet": "203.0.113.0/24", "via": [c]}));
    let rest = routing(&status, Some("p-1"), None).unwrap();
    assert_eq!(rest, kept[1..]);
    // A path to the same target is replaced, not repeated.
    let draft = PathDraft {
        is_member: true,
        target: "m-3".into(),
        via: vec!["m-2".into()],
        bidirectional: false,
    };
    let replaced = routing(&status, None, Some(&draft)).unwrap();
    assert_eq!(replaced.len(), 4);
    assert_eq!(replaced[3], json!({"to_peer": c, "via": [b]}));
    // The last one removed leaves an empty list, which the core takes.
    status["paths"].as_array_mut().unwrap().truncate(1);
    assert_eq!(routing(&status, Some("p-1"), None), Some(Vec::new()));
}

/// The snapshot names a node that is not a member now by its address: it is sent back as it is, so that the paths
/// through it can still be removed.
#[test]
fn a_path_through_a_node_that_left_does_not_block_removal() {
    let mut status = demo(Some("paths"));
    status["paths"] = json!([
        {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["192.0.2.9"]},
        {"id": "p-2", "target": {"peer": "192.0.2.8"}, "via": ["192.0.2.9"]},
    ]);
    assert_eq!(
        routing(&status, Some("p-1"), None),
        Some(vec![json!({"to_peer": "192.0.2.8", "via": ["192.0.2.9"]})])
    );
}

#[test]
fn a_member_without_an_address_stops_the_list() {
    let mut status = demo(Some("paths"));
    status["members"][2]
        .as_object_mut()
        .unwrap()
        .remove("address");
    assert_eq!(routing(&status, None, None), None);
    // Taking the path that names it out is fine.
    let without = routing(&status, Some("p-1"), None);
    assert_eq!(without.map(|rows| rows.len()), None);
    let forms = Forms::new(&Status::read(&status), None, None).unwrap();
    assert_eq!(
        Change::Paths {
            remove: None,
            add: None
        }
        .request(&forms),
        Err("path_address")
    );
    // A draft with no waypoint is not sent.
    assert_eq!(
        routing(
            &demo(Some("paths")),
            None,
            Some(&PathDraft {
                is_member: true,
                target: "m-2".into(),
                via: Vec::new(),
                bidirectional: false,
            })
        ),
        None
    );
}

#[test]
fn the_preview_runs_from_this_device_to_the_target() {
    let status = demo(Some("paths"));
    let members = path_members(&status);
    let preview = path_preview(
        &words(Language::English),
        &PathDraft {
            is_member: true,
            target: "m-5".into(),
            via: vec!["m-1".into(), "m-3".into()],
            bidirectional: false,
        },
        &members,
    );
    assert_eq!(preview, "This device → fra-border → lon-host → pve-home");
    let subnet = path_preview(
        &words(Language::English),
        &PathDraft {
            is_member: false,
            target: "192.168.20.0/24".into(),
            via: vec!["m-3".into()],
            bidirectional: false,
        },
        &members,
    );
    assert_eq!(subnet, "This device → lon-host → 192.168.20.0/24");
    let open = path_preview(
        &words(Language::English),
        &PathDraft {
            is_member: true,
            target: String::new(),
            via: Vec::new(),
            bidirectional: false,
        },
        &members,
    );
    assert_eq!(open, "This device");
}

#[test]
fn the_region_answer_is_read_as_the_shared_layer_gives_it() {
    let region = Region::read(&json!({
        "code": "eu",
        "request": {"region": "ap", "state": "rejected", "rejectReason": "No"},
        "suggestion": {"region": "na"},
        "targets": [{"code": "ap", "latencyMs": 80}, {"latencyMs": 3}, {"code": "na"}],
        "canRequest": true,
    }));
    assert_eq!(region.code.as_deref(), Some("eu"));
    assert_eq!(region.request.unwrap().reject_reason.as_deref(), Some("No"));
    assert_eq!(region.suggestion.unwrap().region, "na");
    assert_eq!(region.targets.len(), 2);
    assert_eq!(region.targets[0].latency_ms, Some(80));
    assert_eq!(region.targets[1].latency_ms, None);
    assert!(region.can_request && !region.can_withdraw);
    let empty = Region::read(&json!({}));
    assert!(empty.request.is_none() && empty.targets.is_empty() && !empty.can_request);
}

#[test]
fn the_forms_hold_what_the_dialogs_choose_from() {
    let mut subnets = Vec::new();
    for (cidr, state) in [("192.168.20.0/24", "ok"), ("8.8.8.0/24", "refused")] {
        subnets.push(SubnetRow {
            cidr: cidr.into(),
            display: cidr.into(),
            kind: "lan".into(),
            label: None,
            gateway: None,
            has_backup: false,
            bridge: None,
            vms: Vec::new(),
            region: None,
            advertiser: Some("ams-gw".into()),
            advertisers: Vec::new(),
            path: Vec::new(),
            latency_ms: None,
            tone: None,
            state: state.into(),
            route: "mesh".into(),
            overlaps: Vec::new(),
            marks: Vec::new(),
        });
    }
    let status = Status::read(&demo(Some("paths")));
    let region = region(None, None);
    let forms = Forms::new(&status, Some(&region), Some(&subnets)).unwrap();
    assert_eq!(forms.network_id, "office");
    assert_eq!(forms.targets.len(), 2);
    assert_eq!(forms.path_subnets.len(), 1);
    assert_eq!(forms.path_subnets[0].advertiser.as_deref(), Some("ams-gw"));
    assert_eq!(forms.paths.len(), 4);
    assert_eq!(
        forms.settings.as_ref().unwrap().policy.as_deref(),
        Some("latency")
    );
    // Without mesh_set_policy (no reply, or kernel 0.4) the default routing is not offered; the rest stays.
    let mut closed = region.clone();
    closed.can_set_policy = false;
    for region in [None, Some(&closed)] {
        let forms = Forms::new(&status, region, Some(&subnets)).unwrap();
        let settings = forms.settings.unwrap();
        assert_eq!(settings.policy, None);
        assert!(settings.dns_enabled.is_some());
    }
    assert_eq!(
        Forms::new(&Status::read(&json!({"available": true})), None, None),
        None
    );
}

#[test]
fn the_region_question_says_this_is_a_desktop_window() {
    // The shared layer offers the relay switch only to a desktop's full node, so the window must say what it is.
    let status = json!({"network": {"state": "joined"}, "self": {"role": "server"}});
    let capabilities = json!({"capabilities": {"mesh": true, "mesh_commands": ["mesh_set_relay"]}});
    let args = Region::args(&status, &capabilities);
    assert_eq!(args["platform"], "desktop");
    assert_eq!(args["status"], status);
    assert_eq!(args["capabilities"], capabilities);
}

#[test]
fn the_relay_switch_is_named_for_forwarding_and_explained_in_words_of_every_language() {
    for language in [
        Language::Chinese,
        Language::TraditionalChinese,
        Language::English,
    ] {
        let words = words(language);
        assert!(words.has("mesh.role.relay"));
        assert!(words.has("mesh.role.relay_note"));
        assert_ne!(
            words.get("mesh.role.relay"),
            words.get("mesh.role.relay_note")
        );
    }
    let chinese = words(Language::Chinese);
    assert_eq!(chinese.get("mesh.role.relay"), "为其他成员转发");
    // The refusal while the network configuration relays for waypoints has a sentence of its own.
    for code in [
        "relay_waypoint_on",
        "relay_not_full",
        "relay_not_saved",
        "relay_not_restored",
    ] {
        assert!(chinese.has(&format!("mesh.failure.{code}")), "{code}");
    }
    // A role the engine switches while the saved value is kept: the switch is off until the user turns it on.
    let off = json!({"self": {"relay": false}});
    assert_eq!(Own::read(&off).unwrap().relay, Some(false));
}

#[test]
fn a_bidirectional_path_keeps_its_flag_and_turning_it_off_says_so() {
    // 10.144.x.x are mesh virtual addresses (the mesh network's own range), not addresses of a real host.
    let status = json!({
        "self": {"id": "m-self", "address": "10.144.144.5/24"},
        "members": [
            {"id": "m-1", "address": "10.144.144.1/24"},
            {"id": "m-3", "address": "10.144.144.3/24"},
        ],
        "paths": [
            {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "state": "active", "bidirectional": true},
            {"id": "p-2", "target": {"peer": "m-3"}, "via": ["m-1"], "state": "active", "bidirectional": false},
            {"id": "p-3", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-3"], "state": "active"},
        ],
    });
    let slots = current_paths(&status);
    assert!(slots[0].draft.bidirectional);
    assert!(!slots[1].draft.bidirectional && !slots[2].draft.bidirectional);
    // A list that is only passed on keeps the flag where it is on and says nothing elsewhere.
    let kept = routing(&status, None, None).unwrap();
    assert_eq!(
        kept[0],
        json!({"to_subnet": "192.0.2.0/24", "via": ["10.144.144.1"], "bidirectional": true})
    );
    assert_eq!(
        kept[1],
        json!({"to_peer": "10.144.144.3", "via": ["10.144.144.1"]})
    );
    assert_eq!(
        kept[2],
        json!({"to_subnet": "198.51.100.0/24", "via": ["10.144.144.3"]})
    );
    // Turning it off for the path that had it is written out; another path's removal leaves the rest as it was.
    let off = PathDraft {
        is_member: false,
        target: "192.0.2.0/24".into(),
        via: vec!["m-1".into()],
        bidirectional: false,
    };
    let list = routing(&status, None, Some(&off)).unwrap();
    assert_eq!(
        list[2],
        json!({"to_subnet": "192.0.2.0/24", "via": ["10.144.144.1"], "bidirectional": false})
    );
    let removed = routing(&status, Some("p-2"), None).unwrap();
    assert_eq!(removed.len(), 2);
    assert_eq!(removed[0]["bidirectional"], json!(true));
    // A new path asks for it with the draft.
    let new = PathDraft {
        is_member: false,
        target: "203.0.113.0/24".into(),
        via: vec!["m-1".into()],
        bidirectional: true,
    };
    let added = routing(&status, None, Some(&new)).unwrap();
    assert_eq!(added[3]["bidirectional"], json!(true));
}

#[test]
fn a_grant_is_a_verified_member_and_one_address_or_subnet() {
    // 10.144.x.x are mesh virtual addresses (the mesh network's own range), not addresses of a real host.
    let member = VerifiedMember {
        key: "a2V5".into(),
        name: "fra-gw".into(),
    };
    let peer = new_grant(Some(&member), " 10.144.144.2 ").unwrap();
    assert_eq!(
        (peer.kind.as_str(), peer.target.as_str()),
        ("peer", "10.144.144.2")
    );
    let subnet = new_grant(Some(&member), "192.0.2.0/24").unwrap();
    assert_eq!(subnet.kind, "subnet");
    // No member, or nothing typed, is no grant; the core says what else is wrong with one.
    assert!(new_grant(None, "192.0.2.0/24").is_none());
    assert!(new_grant(Some(&member), "  ").is_none());
    // The whole setting is sent, with the key the handshake verified.
    let setting = waypoint_setting(true, &[peer, subnet]);
    assert_eq!(
        setting,
        json!({
            "enabled": true,
            "grants": [
                {"member_key": "a2V5", "to_peer": "10.144.144.2"},
                {"member_key": "a2V5", "to_subnet": "192.0.2.0/24"},
            ],
        })
    );
    assert_eq!(
        waypoint_setting(false, &[]),
        json!({"enabled": false, "grants": []})
    );
    let request = Change::Waypoint(setting.clone()).request(&forms()).unwrap();
    assert_eq!(
        request.args["request"]["cmd"],
        "mesh_set_bidirectional_waypoint"
    );
    assert_eq!(request.args["request"]["bidirectional_waypoint"], setting);
}

#[test]
fn a_grant_taken_back_is_put_back_at_its_place_and_never_twice() {
    let grant = |key: &str, name: &str, target: &str| GrantShown {
        key: key.into(),
        name: name.into(),
        kind: "peer".into(),
        target: target.into(),
    };
    let first = grant("k1", "fra-border", "192.0.2.7");
    let second = grant("k2", "ams-gw", "198.51.100.7");
    let rest = vec![second.clone()];
    let back = grants_with(&rest, &first, 0);
    assert_eq!(back, vec![first.clone(), second.clone()]);
    // Undone again, or after the grant was added anew: nothing is doubled.
    assert_eq!(grants_with(&back, &first, 0), back);
    // A place past the end (the list got shorter meanwhile) puts it last.
    assert_eq!(grants_with(&rest, &first, 9), vec![second, first]);
    // The setting that undoes a removal is the whole list again.
    assert_eq!(
        waypoint_setting(true, &back)["grants"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
}

#[test]
fn grants_fold_beyond_five_rows() {
    assert_eq!(grants_visible(0, false), 0);
    assert_eq!(grants_visible(5, false), 5);
    assert_eq!(grants_visible(6, false), GRANTS_FOLDED);
    assert_eq!(grants_visible(6, true), 6);
}
