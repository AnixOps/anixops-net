use super::*;

#[test]
fn a_subnet_kept_local_for_another_programs_route_names_it() {
    let status = json!({
        "subnets": [
            {
                "cidr": "100.64.5.0/24", "route": "local", "overlaps": true, "localOverlap": false,
                "overlapSource": {"kind": "route", "interface": "Tailscale", "prefix": "100.64.0.0/10"},
            },
            {
                "cidr": "100.65.8.0/24", "route": "local", "overlaps": true, "localOverlap": true,
                "overlapSource": {"kind": "interface_address", "interface": "WLAN", "prefix": "100.65.0.0/16"},
            },
            {
                "cidr": "10.100.0.0/24", "route": "mesh", "overlaps": false, "localOverlap": false,
                "overlapSource": null,
            },
            // A source without the interface's name cannot be put into a sentence.
            {
                "cidr": "192.168.7.0/24", "route": "local", "overlaps": true, "localOverlap": false,
                "overlapSource": {"kind": "route", "prefix": "192.168.0.0/16"},
            },
        ],
    });
    let rows = subnets(&status, "");
    let rows = rows["rows"].as_array().unwrap();
    assert_eq!(rows[0]["marks"], json!(["foreign_overlap"]));
    assert_eq!(
        rows[0]["overlapSource"],
        json!({"kind": "route", "interface": "Tailscale", "prefix": "100.64.0.0/10"})
    );
    assert_eq!(rows[1]["marks"], json!(["local_overlap"]));
    assert_eq!(rows[1]["overlapSource"]["kind"], "interface_address");
    assert_eq!(rows[1]["overlapSource"]["interface"], "WLAN");
    assert!(rows[2].get("overlapSource").is_none());
    assert_eq!(rows[2]["marks"], json!([]));
    assert!(rows[3].get("overlapSource").is_none());
    assert_eq!(rows[3]["marks"], json!([]));
}

#[test]
fn region_actions_require_live_capabilities_and_an_active_region() {
    let mut status = json!({
        "network": {"state": "joined"},
        "self": {"region": "eu"},
        "regions": [{"code": "eu", "local": true}, {"code": "ap"}],
    });
    let mut capabilities = json!({
        "capabilities": {"mesh": true, "mesh_features": ["mesh_region_requests"]},
    });
    assert_eq!(region(&status)["canRequest"], false);
    let actions =
        |status: &Value, capabilities: &Value| region_with_capabilities(status, Some(capabilities));
    assert_eq!(actions(&status, &capabilities)["canRequest"], true);
    capabilities["ok"] = json!(false);
    assert_eq!(actions(&status, &capabilities)["canRequest"], false);
    capabilities["ok"] = json!(true);
    capabilities["capabilities"]["mesh_features"] = json!(["mesh_region_requests", 1]);
    assert_eq!(actions(&status, &capabilities)["canRequest"], false);

    capabilities["capabilities"]["mesh_features"] =
        json!(["mesh_region_requests", "mesh_region_request_state"]);
    status["self"]["regionRequest"] = json!({"state": "pending", "region": "ap"});
    assert_eq!(actions(&status, &capabilities)["canRequest"], false);
    status["regions"] = json!([{"code": "eu", "local": true}]);
    assert_eq!(actions(&status, &capabilities)["canWithdraw"], true);
    status["network"]["state"] = json!("not_joined");
    assert_eq!(actions(&status, &capabilities)["canWithdraw"], false);
    status["network"]["state"] = json!("partial");
    status["self"]["region"] = Value::Null;
    assert_eq!(actions(&status, &capabilities)["canWithdraw"], false);
}

#[test]
fn runtime_edit_controls_follow_the_commands_the_engine_lists() {
    let status = json!({
        "network": {"state": "joined"},
        "self": {"region": "eu"},
        "regions": [{"code": "eu", "local": true}],
    });
    let flags = [
        "canEditPaths",
        "canSetPolicy",
        "canSetRelay",
        "canSetHostMode",
        "canAdvertise",
    ];
    let panel = |capabilities: Option<&Value>| region_with_capabilities(&status, capabilities);
    let all_are = |panel: &Value, want: bool| flags.iter().all(|flag| panel[*flag] == json!(want));

    // No capability reply, or a kernel 0.4 reply without `mesh_commands`: none of them.
    assert!(all_are(&panel(None), false));
    let kernel_04 =
        json!({"capabilities": {"mesh": true, "mesh_features": ["mesh_region_requests"]}});
    assert!(all_are(&panel(Some(&kernel_04)), false));
    let empty = json!({"capabilities": {"mesh": true, "mesh_commands": []}});
    assert!(all_are(&panel(Some(&empty)), false));
    // A malformed list counts as absent; so does a reply of an engine without mesh.
    let malformed = json!({"capabilities": {"mesh": true, "mesh_commands": ["mesh_set_paths", 1]}});
    assert!(all_are(&panel(Some(&malformed)), false));
    let no_mesh = json!({"capabilities": {"mesh": false, "mesh_commands": ["mesh_set_paths"]}});
    assert!(all_are(&panel(Some(&no_mesh)), false));
    let refused =
        json!({"ok": false, "capabilities": {"mesh": true, "mesh_commands": ["mesh_set_paths"]}});
    assert!(all_are(&panel(Some(&refused)), false));

    // Listed: exactly the listed ones.
    let all = json!({"capabilities": {"mesh": true, "mesh_commands": [
        "mesh_set_paths", "mesh_set_policy", "mesh_set_relay", "mesh_set_host_mode",
        "mesh_advertise", "mesh_withdraw",
    ]}});
    assert!(all_are(&panel(Some(&all)), true));
    let some = json!({"capabilities": {"mesh": true, "mesh_commands": ["mesh_set_paths", "mesh_advertise"]}});
    let some = panel(Some(&some));
    assert_eq!(some["canEditPaths"], true);
    assert_eq!(some["canSetPolicy"], false);
    assert_eq!(some["canSetRelay"], false);
    assert_eq!(some["canSetHostMode"], false);
    // Advertising needs the withdraw command as well.
    assert_eq!(some["canAdvertise"], false);
}

#[test]
fn a_refused_handshake_has_its_own_notice_and_action() {
    // mesh-status.md (握手阶段被拒的记录): `detail` is the peer's underlay address, for people only.
    let cases = [
        ("secret_mismatch", Some("network_settings")),
        ("handshake_refused", Some("network_settings")),
        ("security_mismatch", Some("network_settings")),
        ("unencrypted_refused", None),
    ];
    for (code, action) in cases {
        let status = json!({
            "network": {
                "state": "joining",
                "failure": { "code": code, "detail": "203.0.113.7:11010" },
            },
        });
        let shown = notices(&status);
        assert_eq!(shown.as_array().map(Vec::len), Some(1), "{code}");
        assert_eq!(shown[0]["id"], format!("mesh.notice.{code}"), "{code}");
        assert_eq!(shown[0]["key"], format!("failure:{code}"), "{code}");
        assert_eq!(shown[0]["values"], json!(["203.0.113.7:11010"]), "{code}");
        assert_eq!(shown[0]["action"], json!(action), "{code}");
        assert_eq!(shown[0]["notify"], false, "{code}");
    }
    // An address the kernel could not tell is an empty string, shown as it is; no detail adds no value.
    let bare =
        json!({ "network": { "state": "joining", "failure": { "code": "handshake_refused" } } });
    assert_eq!(notices(&bare)[0]["values"], json!([]));
    // `unencrypted_refused` may come with neighbours: the network runs and the notice stays.
    let running = json!({
        "network": { "state": "joined", "failure": { "code": "unencrypted_refused", "detail": "203.0.113.7:11010" } },
    });
    assert_eq!(
        notices(&running)[0]["id"],
        "mesh.notice.unencrypted_refused"
    );
    // A code this client does not know still reads as a join failure.
    let unknown = json!({ "network": { "state": "joining", "failure": { "code": "later_code" } } });
    assert_eq!(notices(&unknown)[0]["id"], "mesh.notice.join_failed");
}

#[test]
fn a_refused_handshake_of_a_forward_secrecy_network_advises_the_standard_mode() {
    let refused = |security: Value, managed: Value| {
        json!({
            "network": {
                "state": "joining",
                "security": security,
                "deviceManaged": managed,
                "failure": { "code": "handshake_refused" },
            },
        })
    };
    // The default mode of the add form: the advice names the other mode, under a key of its own.
    let shown = notices(&refused(json!("forward_secrecy"), json!(false)));
    assert_eq!(shown[0]["id"], "mesh.notice.handshake_refused_secrecy");
    assert_eq!(shown[0]["key"], "failure:handshake_refused_secrecy");
    assert_eq!(shown[0]["action"], "network_settings");
    // The standard mode, an unknown mode and a network that device configuration manages keep the plain sentence.
    for (security, managed) in [
        (json!("standard"), json!(false)),
        (json!(null), json!(false)),
        (json!("forward_secrecy"), json!(true)),
    ] {
        let shown = notices(&refused(security, managed));
        assert_eq!(shown[0]["id"], "mesh.notice.handshake_refused");
        assert_eq!(shown[0]["key"], "failure:handshake_refused");
    }
}

#[test]
fn a_configuration_the_engine_cannot_start_is_a_failure_with_a_reason() {
    // The client puts these in while no engine answers: a saved network without `node.address`, and a
    // configuration the engine refused at start.
    for code in [
        "address_missing",
        "config_rejected",
        "credentials_unavailable",
    ] {
        let status = json!({
            "network": { "state": "failed", "failure": { "code": code } },
        });
        let shown = notices(&status);
        assert_eq!(shown.as_array().map(Vec::len), Some(1), "{code}");
        assert_eq!(shown[0]["id"], format!("mesh.notice.{code}"), "{code}");
        assert_eq!(shown[0]["key"], format!("failure:{code}"), "{code}");
        assert_eq!(shown[0]["values"], json!([]), "{code}");
        assert_eq!(shown[0]["action"], "network_settings", "{code}");
        assert_eq!(shown[0]["notify"], false, "{code}");
    }
}

#[test]
fn a_refused_peer_is_named_while_the_network_keeps_running() {
    // mesh-status.md: `peer_not_native` leaves `network.state` as it is; `detail` is the
    // refused peer's node ID.
    let status = json!({
        "network": {
            "state": "joined",
            "failure": { "code": "peer_not_native", "detail": "node-7f3a" },
        },
    });
    let notices = notices(&status);
    assert_eq!(notices.as_array().map(Vec::len), Some(1));
    assert_eq!(notices[0]["id"], "mesh.notice.peer_not_native");
    assert_eq!(notices[0]["key"], "failure:peer_not_native:node-7f3a");
    assert_eq!(notices[0]["values"], json!(["node-7f3a"]));
    assert_eq!(entry(&status)["attention"], true);

    // A listed member is named; another refused peer is a notice of its own.
    let listed = json!({
        "network": {
            "state": "joined",
            "failure": { "code": "peer_not_native", "detail": "node-9b1c" },
        },
        "members": [{ "id": "node-9b1c", "name": "lon-host" }],
    });
    let named = super::notices(&listed);
    assert_eq!(named[0]["key"], "failure:peer_not_native:node-9b1c");
    assert_eq!(named[0]["values"], json!(["lon-host (node-9b1c)"]));
}

#[test]
fn a_paused_managed_network_waits_for_its_key_without_naming_the_reason_code() {
    let status = json!({
        "network": {
            "state": "not_joined",
            "failure": { "code": "native_keys_pending", "detail": "self_missing" },
        },
    });
    let notices = notices(&status);
    assert_eq!(notices[0]["id"], "mesh.notice.native_keys_pending");
    assert_eq!(notices[0]["values"], json!([]));
}

#[test]
fn a_device_managed_network_shows_its_paths_read_only() {
    let managed = |flag: Value| json!({ "network": { "kind": "standard", "deviceManaged": flag } });
    assert_eq!(paths(&managed(json!(true)))["deviceManaged"], true);
    assert_eq!(paths(&managed(json!(false)))["deviceManaged"], false);
    // Missing (an engine before the field) and anything but a boolean are not managed.
    assert_eq!(paths(&json!({ "network": {} }))["deviceManaged"], false);
    assert_eq!(paths(&managed(json!("true")))["deviceManaged"], false);
    // `kind == "managed"` is forward secrecy and has nothing to do with it.
    let secrecy = json!({ "network": { "kind": "managed" } });
    assert_eq!(paths(&secrecy)["deviceManaged"], false);
}

#[test]
fn a_network_that_is_not_saved_shows_its_paths_read_only() {
    let shown = |network: Value| paths(&json!({ "network": network }));
    let not_saved = shown(json!({ "savedHere": false }));
    assert_eq!(not_saved["notSaved"], true);
    assert_eq!(not_saved["deviceManaged"], false);
    assert_eq!(not_saved["note"], "not_saved");
    // Saved, missing (a status the client did not mark) and anything but a boolean: editable.
    for network in [
        json!({ "savedHere": true }),
        json!({}),
        json!({ "savedHere": "false" }),
    ] {
        let answer = shown(network);
        assert_eq!(answer["notSaved"], false);
        assert_eq!(answer["note"], Value::Null);
    }
    // Device-managed and not saved stay apart; the note follows `deviceManaged`.
    let both = shown(json!({ "deviceManaged": true, "savedHere": false }));
    assert_eq!(
        (both["deviceManaged"].clone(), both["notSaved"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(both["note"], "managed");
    assert_eq!(shown(json!({ "deviceManaged": true }))["note"], "managed");
}

#[test]
fn a_path_that_fell_back_names_why() {
    // mesh-status.md: `pending` (capability check) is no notice; `reason` picks the sentence.
    let path = |state: &str, reason: Option<&str>| {
        json!({
            "id": "subnet:192.168.30.0/24",
            "target": { "subnet": "192.168.30.0/24" },
            "via": ["m-1"],
            "state": state,
            "reason": reason,
            "unreachable": "m-4",
        })
    };
    let status = |path: Value| {
        json!({
            "members": [{ "id": "m-4", "name": "tyo-border" }],
            "paths": [path],
        })
    };
    assert_eq!(notices(&status(path("pending", None))), json!([]));
    let unsupported = notices(&status(path("fallback", Some("unsupported"))));
    assert_eq!(unsupported[0]["id"], "mesh.notice.path_unsupported");
    assert_eq!(
        unsupported[0]["values"],
        json!(["tyo-border", "192.168.30.0/24"])
    );
    let not_relay = notices(&status(path("fallback", Some("not_relay"))));
    assert_eq!(not_relay[0]["id"], "mesh.notice.path_unsupported");
    let hops = notices(&status(path("fallback", Some("hop_limit"))));
    assert_eq!(hops[0]["id"], "mesh.notice.path_hop_limit");
    assert_eq!(hops[0]["values"], json!(["192.168.30.0/24"]));
    let silent = notices(&status(path("fallback", Some("no_echo"))));
    assert_eq!(silent[0]["id"], "mesh.notice.path_no_echo");
    assert_eq!(
        silent[0]["values"],
        json!(["tyo-border", "192.168.30.0/24"])
    );
    let late = notices(&status(path("fallback", Some("pending_timeout"))));
    assert_eq!(late[0]["id"], "mesh.notice.path_pending_timeout");
    assert_eq!(late[0]["values"], json!(["tyo-border", "192.168.30.0/24"]));
    // An unknown reason reads as unreachable.
    let unknown = notices(&status(path("fallback", Some("later_reason"))));
    assert_eq!(unknown[0]["id"], "mesh.notice.path_fallback");
    let gone = notices(&status(path("fallback", Some("unreachable"))));
    assert_eq!(gone[0]["id"], "mesh.notice.path_fallback");
    // An engine before `reason` still says unreachable.
    let older = notices(&status(path("fallback", None)));
    assert_eq!(older[0]["id"], "mesh.notice.path_fallback");
    let row = &paths(&status(path("fallback", Some("not_relay"))))["custom"][0];
    assert_eq!(row["reason"], "not_relay");
    assert_eq!(row["unreachable"], "tyo-border");
    assert_eq!(
        paths(&status(path("pending", None)))["custom"][0]["state"],
        "pending"
    );
}

#[test]
fn a_network_without_a_failure_has_no_failure_notice() {
    let status = json!({ "network": { "state": "joined", "failure": null } });
    assert_eq!(notices(&status), json!([]));
    let failed = json!({ "network": { "state": "failed" } });
    assert_eq!(notices(&failed)[0]["id"], "mesh.notice.join_failed");
}

#[test]
fn addresses_fall_inside_their_networks() {
    let net = Cidr::parse("192.168.20.0/24").unwrap();
    assert!(net.contains("192.168.20.9".parse().unwrap()));
    assert!(!net.contains("192.168.21.9".parse().unwrap()));
    assert!(!net.contains("fd00::1".parse().unwrap()));
    let all = Cidr::parse("10.0.0.0/0").unwrap();
    assert!(all.contains("10.1.2.3".parse().unwrap()));
    let v6 = Cidr::parse("fd00:aa::/64").unwrap();
    assert!(v6.contains("fd00:aa::5".parse().unwrap()));
    assert!(!v6.contains("fd00:ab::5".parse().unwrap()));
    assert_eq!(Cidr::parse("10.0.0.0/33"), None);
    assert_eq!(Cidr::parse("example"), None);
}

#[test]
fn a_relayed_member_without_a_latency_is_not_a_timeout() {
    let relayed = json!({ "state": "online", "connection": "relay", "latencyMs": null });
    assert!(!member_unreachable(&relayed));
    assert_eq!(
        latency_tone(latency(&relayed), member_unreachable(&relayed)),
        "none"
    );
    let down = json!({ "state": "unreachable", "connection": "unreachable", "latencyMs": null });
    assert!(member_unreachable(&down));
    assert_eq!(
        latency_tone(latency(&down), member_unreachable(&down)),
        "timeout"
    );
}

#[test]
fn latency_tones_follow_the_node_list() {
    assert_eq!(latency_tone(Some(119), false), "fast");
    assert_eq!(latency_tone(Some(120), false), "medium");
    assert_eq!(latency_tone(Some(250), false), "slow");
    // Not measured (a relayed member) is not a timeout; only an unreachable one is.
    assert_eq!(latency_tone(None, false), "none");
    assert_eq!(latency_tone(None, true), "timeout");
}

#[test]
fn region_domain_drops_the_host_name() {
    assert_eq!(
        region_domain("par-host.eu.mesh.internal"),
        Some("eu.mesh.internal")
    );
    assert_eq!(region_domain("par-host"), None);
}

#[test]
fn children_fold_after_five_unless_a_later_one_matches() {
    let subnets: Vec<String> = (1..=7).map(|n| format!("192.168.{n}.0/24")).collect();
    let gateway = json!({ "id": "g", "name": "gw", "role": "gateway", "state": "online", "subnets": subnets });
    let row = member_row(&gateway, &[], "", None, false).unwrap();
    assert_eq!(row["visibleChildren"], 5);
    assert_eq!(row["contains"], json!({ "noun": "subnets", "count": 7 }));
    let address = query_address("192.168.7.4");
    let row = member_row(&gateway, &[], "192.168.7.4", address, false).unwrap();
    assert_eq!(row["visibleChildren"], 7);
    assert_eq!(row["open"], true);
    assert_eq!(row["children"][6]["match"], true);
}

#[test]
fn a_name_another_network_answers_marks_the_member() {
    let status = json!({
        "network": { "id": "office", "dnsSuffix": "mesh.internal" },
        "self": { "id": "m-self", "name": "Par-Laptop", "domain": "Par-Laptop.lon.mesh.internal" },
        "members": [
            { "id": "m-1", "name": "nas", "domain": "nas.lon.mesh.internal", "state": "online" },
            { "id": "m-2", "name": "tv", "domain": "tv.lon.mesh.internal" },
            { "id": "m-3", "name": "nas", "domain": "nas.par.mesh.internal" },
            { "id": "m-4", "name": "cam" },
        ],
        "networks": [{ "id": "home", "name": "Home" }],
        "names": [
            { "name": "par-laptop.lon", "addresses": ["10.0.0.5"], "source": "member", "duplicate": true,
              "answerable": true, "duplicateNetworks": ["lab", "home"] },
            { "name": "nas.lon", "addresses": ["10.0.0.6"], "source": "member", "duplicate": true,
              "answerable": true, "duplicateNetworks": ["home"] },
            { "name": "tv.lon", "addresses": ["10.0.0.7"], "source": "member", "duplicate": true,
              "answerable": true },
            { "name": "cam.lon", "addresses": ["10.0.0.8"], "source": "member", "duplicate": true,
              "answerable": true, "duplicateNetworks": ["home"] },
        ],
    });
    let everyone = all_members(&status);
    let own = member_row(&everyone[0], &[], "", None, false).unwrap();
    assert_eq!(own["marks"], json!(["duplicate"]));
    // Network names where `networks[]` has them, else ids.
    assert_eq!(own["duplicateNetworks"], json!(["lab", "Home"]));
    let nas = member_row(&everyone[1], &[], "", None, false).unwrap();
    assert_eq!(nas["marks"], json!(["duplicate"]));
    assert_eq!(nas["duplicateNetworks"], json!(["Home"]));
    assert!(nas.get("duplicateInRegion").is_none());
    // Core also reports duplicate records without a `duplicateOf` member list.
    let tv = member_row(&everyone[2], &[], "", None, false).unwrap();
    assert_eq!(tv["marks"], json!(["duplicate"]));
    assert_eq!(tv["duplicateInNetwork"], true);
    assert!(tv.get("duplicateNetworks").is_none());
    // The same host name in another region is another entry (`nas.par`), not `nas.lon`.
    let other_region = member_row(&everyone[3], &[], "", None, false).unwrap();
    assert_eq!(other_region["marks"], json!([]));
    // Without a domain the member has no entry to match.
    let no_domain = member_row(&everyone[4], &[], "", None, false).unwrap();
    assert_eq!(no_domain["marks"], json!([]));
}

#[test]
fn accepts_only_an_unambiguous_answerable_member_name_in_the_selected_network() {
    let status = json!({
        "network": { "id": "office", "dnsEnabled": true, "dnsSuffix": "mesh.internal" },
        "self": { "id": "local", "name": "LOCAL", "address": "10.144.0.1" },
        "members": [
            { "id": "printer", "name": "Printer", "address": "10.144.0.2/24" },
            { "id": "alias", "name": "Alias", "address": "10.144.0.3" },
            { "id": "other", "name": "Other", "address": "10.144.0.4" },
            { "id": "ambiguous", "name": "Ambiguous", "address": "10.144.0.5" },
            { "id": "partial", "name": "Partial", "address": "10.144.0.6" },
        ],
        "names": [
            { "name": "local.lon", "source": "member", "addresses": ["10.144.0.1"], "answerable": true },
            { "name": "printer.lon", "source": "member", "addresses": ["10.144.0.2"], "answerable": true,
                "duplicate": true, "duplicateNetworks": ["lab"] },
            { "name": "printer.par", "source": "panel", "addresses": ["10.144.0.8"], "answerable": true },
            { "name": "alias.lon", "source": "panel", "addresses": ["10.144.0.3"], "answerable": true },
            { "name": "somebody.lon", "source": "member", "addresses": ["10.144.0.4"], "answerable": true },
            { "name": "ambiguous.lon", "source": "member", "addresses": ["10.144.0.5"], "answerable": true },
            { "name": "ambiguous.par", "source": "member", "addresses": ["10.144.0.5"], "answerable": true },
            { "name": "partial.lon", "source": "member", "addresses": ["10.144.0.6"], "answerable": false },
        ],
        "networks": [{ "id": "lab", "name": "Lab" }],
    });
    let view = members(&status, "none", "all", "name", "", &[]);
    let rows = view["groups"][0]["rows"].as_array().unwrap();
    let row = |id: &str| rows.iter().find(|row| row["id"] == id).unwrap();
    assert_eq!(view["ownDomain"], "local.lon.mesh.internal");
    assert_eq!(row("printer")["domain"], "printer.lon.mesh.internal");
    assert_eq!(row("printer")["duplicateAcrossRegions"], true);
    assert_eq!(row("printer")["duplicateNetworks"], json!(["Lab"]));
    assert!(row("printer").get("duplicateInNetwork").is_none());
    for id in ["alias", "other", "ambiguous", "partial"] {
        assert!(row(id)["domain"].is_null());
        assert!(row(id)["address"].is_string());
        assert_eq!(row(id)["marks"], json!([]));
    }
    let view = members(
        &status,
        "none",
        "all",
        "name",
        "printer.lon.mesh.internal",
        &[],
    );
    assert_eq!(view["matched"], 1);
    assert_eq!(view["ownDomain"], "local.lon.mesh.internal");

    let mut status = status;
    status["network"]["dnsSuffix"] = json!("mesh.internal.");
    assert_eq!(
        members(&status, "none", "all", "name", "", &[])["ownDomain"],
        "local.lon.mesh.internal"
    );
    status["network"]["dnsSuffix"] = json!("mesh.internal..");
    let invalid = members(&status, "none", "all", "name", "", &[]);
    assert!(invalid.get("ownDomain").is_none());
    assert!(invalid["groups"][0]["rows"][0]["domain"].is_null());
}

#[test]
fn without_a_known_suffix_the_entry_is_the_first_two_labels() {
    let status = json!({
        "members": [{ "id": "m-1", "name": "nas", "domain": "nas.lon.corp.internal" }],
        "names": [{ "name": "nas.lon", "addresses": [], "source": "member", "duplicate": true,
                    "answerable": true, "duplicateNetworks": ["lab"] }],
    });
    let everyone = all_members(&status);
    assert_eq!(
        member_row(&everyone[0], &[], "", None, false).unwrap()["duplicateNetworks"],
        json!(["lab"])
    );
}

#[test]
fn without_names_the_duplicate_mark_comes_from_duplicate_of_only() {
    let status = json!({
        "members": [
            { "id": "m-1", "name": "nas", "duplicateOf": ["m-2"] },
            { "id": "m-2", "name": "nas" },
        ],
    });
    let everyone = all_members(&status);
    let first = member_row(&everyone[0], &[], "", None, false).unwrap();
    assert_eq!(first["marks"], json!(["duplicate"]));
    assert_eq!(first["duplicateInRegion"], true);
    assert!(first.get("duplicateNetworks").is_none());
    let second = member_row(&everyone[1], &[], "", None, false).unwrap();
    assert_eq!(second["marks"], json!([]));
    assert!(second.get("duplicateInRegion").is_none());
}

#[test]
fn scanned_and_named_devices_stand_under_their_gateway() {
    let status = json!({
        "members": [{ "id": "gw", "name": "gw", "role": "gateway", "subnets": ["192.168.1.0/24"] }],
    });
    let named = [
        json!({ "address": "192.168.1.9", "name": "printer" }),
        json!({ "address": "192.168.1.30", "name": "Living room TV" }),
    ];
    let scanned = [
        json!({ "address": "192.168.1.30", "name": "tv.lan", "online": true, "lastSeen": 7 }),
        json!({ "address": "192.168.1.4", "online": false, "lastSeen": 3 }),
    ];
    let devices = merged_devices(&named, &scanned);
    let shown = members(&status, "none", "all", "name", "", &devices);
    let children = &shown["groups"][0]["rows"][0]["children"];
    assert_eq!(
        children.as_array().unwrap()[1..],
        [
            json!({ "kind": "device", "name": "192.168.1.4", "address": "192.168.1.4",
                "unnamed": true, "online": false, "match": false }),
            json!({ "kind": "device", "name": "printer", "address": "192.168.1.9", "named": true,
                "match": false }),
            json!({ "kind": "device", "name": "Living room TV", "address": "192.168.1.30",
                "named": true, "online": true, "match": false }),
        ]
    );
    let found = members(&status, "none", "all", "name", "living", &devices);
    assert_eq!(found["groups"][0]["rows"][0]["open"], true);
    let only_named = merged_devices(&named, &[]);
    assert_eq!(only_named.len(), 2);
    assert!(only_named.iter().all(|device| device["named"] == true));
}
