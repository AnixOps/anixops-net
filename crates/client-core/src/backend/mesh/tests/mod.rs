use super::*;

pub(super) fn config(name: &str, secret: &str) -> Value {
    json!({
        "config_version": 1,
        "network": { "name": name, "secret": secret, "kind": "managed", "secure_mode": true },
        "node": {},
        "peers": [{ "server": "203.0.113.10", "port": 11010, "transport": "tcp" }],
    })
}

/// The engine outlives a runtime and remembers a leave; a network joined again while no engine ran is told to join
/// when the next engine starts, or it would stay `not_joined`.
#[test]
fn a_network_left_and_joined_again_while_no_engine_ran_is_joined_by_the_next_engine() {
    let dir = std::env::temp_dir().join(format!("mesh-rejoin-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    save_network(&dir, config("a", "s"), |_| Some(json!({ "ok": true }))).unwrap();
    // Left while the engine runs: it keeps the network left.
    let mut sent = Vec::new();
    set_joined(&dir, "a", false, |request| {
        sent.push(request["cmd"].as_str().unwrap().to_string());
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(sent, ["mesh_leave"]);
    // Joined again with no engine running (the request finds none): only the saved choice changes.
    let mut asked = Vec::new();
    set_joined(&dir, "a", true, |request| {
        asked.push(request["cmd"].as_str().unwrap_or_default().to_string());
        None
    })
    .unwrap();
    assert!(asked.iter().all(|cmd| cmd == "mesh_join"), "{asked:?}");
    // The next engine is told to join what is saved as joined, and nothing that is not.
    let mut sent = Vec::new();
    let refused = join_saved(&load(&dir).unwrap(), |request| {
        sent.push((
            request["cmd"].as_str().unwrap().to_string(),
            request["network"].as_str().unwrap().to_string(),
        ));
        Some(json!({ "ok": true }))
    });
    assert!(refused.is_empty());
    assert_eq!(sent, [("mesh_join".to_string(), "a".to_string())]);
    set_joined(&dir, "a", false, |_| None).unwrap();
    assert!(join_saved(&load(&dir).unwrap(), |_| panic!("nothing is joined")).is_empty());
    // A refusal is answered, not swallowed.
    set_joined(&dir, "a", true, |_| None).unwrap();
    let refused = join_saved(&load(&dir).unwrap(), |_| {
        Some(json!({ "ok": false, "error": { "code": "mesh.join_failed" } }))
    });
    assert_eq!(refused.len(), 1);
    assert!(refused[0].starts_with("a: "));
    let _ = fs::remove_dir_all(&dir);
}

pub(super) fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mesh-sealed-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn key(byte: u8) -> desktop_mitm::sessions::SessionKey {
    desktop_mitm::sessions::SessionKey::new(
        &[byte; desktop_mitm::sessions::KEY_LEN],
        desktop_mitm::sessions::Protection::Keystore,
    )
    .unwrap()
}

pub(super) fn saved_one() -> Vec<SavedNetwork> {
    vec![SavedNetwork {
        name: "office".into(),
        joined: true,
        config: config("office", "s3cret"),
    }]
}

#[test]
fn sealed_file_round_trips_and_hides_the_secret() {
    let dir = test_dir("round");
    let key = key(1);
    store_sealed(&dir, &saved_one(), Some(&key)).unwrap();
    let raw = fs::read(dir.join(SEALED_FILE)).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("s3cret"));
    assert!(serde_json::from_slice::<Value>(&raw).is_err());
    assert_eq!(load_sealed(&dir, Some(&key)).unwrap(), saved_one());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_plain_file_is_read_sealed_and_deleted() {
    let dir = test_dir("legacy");
    let plain = serde_json::to_vec_pretty(&saved_one()).unwrap();
    assert!(is_legacy_plain(&plain));
    assert!(is_legacy_plain(b"  \n[]"));
    assert!(!is_legacy_plain(b"{}"));
    fs::write(dir.join(FILE), &plain).unwrap();
    let key = key(1);
    assert_eq!(load_sealed(&dir, Some(&key)).unwrap(), saved_one());
    assert!(!dir.join(FILE).exists());
    assert_eq!(load_sealed(&dir, Some(&key)).unwrap(), saved_one());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_plain_file_stays_when_there_is_no_key() {
    let dir = test_dir("legacy-nokey");
    let plain = serde_json::to_vec_pretty(&saved_one()).unwrap();
    fs::write(dir.join(FILE), &plain).unwrap();
    assert_eq!(load_sealed(&dir, None).unwrap(), saved_one());
    assert_eq!(fs::read(dir.join(FILE)).unwrap(), plain);
    assert!(!dir.join(SEALED_FILE).exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wrong_or_missing_key_is_an_error_and_changes_nothing() {
    let dir = test_dir("wrong");
    store_sealed(&dir, &saved_one(), Some(&key(1))).unwrap();
    let before = fs::read(dir.join(SEALED_FILE)).unwrap();
    assert!(load_sealed(&dir, Some(&key(2))).is_err());
    assert!(load_sealed(&dir, None).is_err());
    assert!(store_sealed(&dir, &[], None).is_err());
    assert_eq!(fs::read(dir.join(SEALED_FILE)).unwrap(), before);
    let _ = fs::remove_dir_all(&dir);
    let dir = test_dir("nokey-store");
    assert!(store_sealed(&dir, &saved_one(), None).is_err());
    assert!(!dir.join(SEALED_FILE).exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn validates_version_name_and_secret() {
    assert_eq!(validate(&config(" office ", "k")).unwrap(), "office");
    let mut old = config("office", "k");
    old["config_version"] = json!(2);
    assert!(validate(&old)
        .unwrap_err()
        .starts_with("mesh.config_version:"));
    assert!(validate(&config("", "k"))
        .unwrap_err()
        .starts_with("mesh.name:"));
    assert!(validate(&config("a/b", "k"))
        .unwrap_err()
        .starts_with("mesh.name:"));
    assert!(validate(&config(&"a".repeat(65), "k")).is_err());
    assert!(validate(&config("办公室", "k")).is_ok());
    assert!(validate(&config("office", ""))
        .unwrap_err()
        .starts_with("mesh.secret:"));
}

fn full_config() -> Value {
    // No `role`: the kernel's default for this platform, a full node on a personal computer.
    json!({
        "config_version": 1,
        "network": { "name": "a", "secret": "k", "kind": "managed", "secure_mode": true },
        "node": { "address": "10.0.0.5/24" },
        "peers": [{ "server": "203.0.113.10", "port": 11010, "transport": "tcp" }],
    })
}

#[test]
fn a_full_node_without_listen_gets_the_default_port_on_tcp_and_udp() {
    let config = default_listen(full_config(), true, &[], |_| true);
    assert_eq!(
        config["node"]["listen"],
        json!([
            { "transport": "tcp", "port": 11010 },
            { "transport": "udp", "port": 11010 },
        ])
    );
    // The rest of the configuration stays.
    assert_eq!(config["node"]["address"], "10.0.0.5/24");
    // An explicit full role listens as well.
    let mut full = full_config();
    full["node"]["role"] = json!("full");
    assert!(default_listen(full, true, &[], |_| true)["node"]["listen"].is_array());
    // No `node` section: one is made.
    let bare = default_listen(json!({ "config_version": 1 }), true, &[], |_| true);
    assert_eq!(bare["node"]["listen"][0]["port"], 11010);
}

#[test]
fn what_the_user_or_the_platform_decides_is_left_alone() {
    // An empty `listen` is the user's choice not to listen (the relay default still applies).
    let mut none = full_config();
    none["node"]["listen"] = json!([]);
    none["node"]["relay"] = json!(true);
    // The role is written out as `full` (the kernel's platform default never decides); nothing else changes.
    let mut none_written = none.clone();
    none_written["node"]["role"] = json!("full");
    assert_eq!(default_listen(none, true, &[], |_| true), none_written);
    // A port that is written stays.
    let mut own = full_config();
    own["node"]["listen"] = json!([{ "transport": "tcp", "port": 12000 }]);
    own["node"]["relay"] = json!(false);
    let mut own_written = own.clone();
    own_written["node"]["role"] = json!("full");
    assert_eq!(default_listen(own, true, &[], |_| true), own_written);
    // An access node that listens (or explicitly does not) is the user's: the configuration is not touched.
    let mut access = full_config();
    access["node"]["role"] = json!("access");
    access["node"]["listen"] = json!([]);
    assert_eq!(default_listen(access.clone(), true, &[], |_| true), access);
    // The phones: nothing is added, whatever the configuration says.
    assert_eq!(
        default_listen(full_config(), false, &[], |_| true),
        full_config()
    );
    // Not a configuration the function can read.
    assert_eq!(default_listen(json!("x"), true, &[], |_| true), json!("x"));
    let odd = json!({ "node": 3 });
    assert_eq!(default_listen(odd.clone(), true, &[], |_| true), odd);
}

#[test]
fn a_desktop_does_not_relay_for_others_unless_the_configuration_says_so() {
    let config = default_listen(full_config(), true, &[], |_| true);
    assert_eq!(config["node"]["relay"], json!(false));
    // An explicit value, true or false, stays.
    for value in [true, false] {
        let mut explicit = full_config();
        explicit["node"]["relay"] = json!(value);
        let config = default_listen(explicit, true, &[], |_| true);
        assert_eq!(config["node"]["relay"], json!(value));
    }
    // The phones: nothing is added.
    let phone = default_listen(full_config(), false, &[], |_| true);
    assert!(phone["node"].get("relay").is_none());
}

#[test]
fn a_saved_network_from_the_old_form_becomes_a_full_node_and_the_migration_is_idempotent() {
    let mut old = full_config();
    old["node"]["role"] = json!("access");
    let migrated = default_listen(old.clone(), true, &[], |_| true);
    assert_eq!(migrated["node"]["role"], json!("full"));
    assert_eq!(migrated["node"]["relay"], json!(false));
    assert_eq!(migrated["node"]["listen"][0]["port"], 11010);
    assert_eq!(migrated["node"]["address"], "10.0.0.5/24");
    // Again: nothing changes.
    assert_eq!(
        default_listen(migrated.clone(), true, &[], |_| true),
        migrated
    );
    // The phones do not migrate.
    assert_eq!(default_listen(old.clone(), false, &[], |_| true), old);
    // Another explicit role stays.
    let mut other = full_config();
    other["node"]["role"] = json!("relay");
    assert_eq!(default_listen(other.clone(), true, &[], |_| true), other);
}

#[test]
fn the_port_skips_those_taken_by_other_networks_and_by_other_programs() {
    let port = |config: &Value| config["node"]["listen"][0]["port"].as_u64().unwrap();
    assert_eq!(
        port(&default_listen(full_config(), true, &[11010], |_| true)),
        11011
    );
    assert_eq!(
        port(&default_listen(full_config(), true, &[11010, 11012], |p| p != 11011)),
        11013
    );
    // Held by another program: the next port.
    assert_eq!(
        port(&default_listen(full_config(), true, &[], |p| p != 11010)),
        11011
    );
    // Nothing is free: nothing is added.
    assert!(default_listen(full_config(), true, &[], |_| false)["node"]
        .get("listen")
        .is_none());
}

#[test]
fn taken_ports_are_those_of_the_other_joined_networks() {
    let with_port = |name: &str, joined: bool, port: u16| SavedNetwork {
        name: name.to_string(),
        joined,
        config: json!({ "node": { "listen": [{ "transport": "tcp", "port": port }] } }),
    };
    let networks = [
        with_port("a", true, 11010),
        with_port("b", true, 11011),
        with_port("c", false, 11012),
    ];
    assert_eq!(taken_ports(&networks, "a"), vec![11011]);
    assert_eq!(taken_ports(&networks, "c"), vec![11010, 11011]);
}

#[test]
fn saving_and_joining_write_the_chosen_port_back_and_keep_it() {
    let dir = std::env::temp_dir().join(format!("mesh-listen-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    save_network(&dir, full_config(), |_| Some(json!({ "ok": true }))).unwrap();
    let saved_config = load(&dir).unwrap().remove(0).config;
    if LISTENS_BY_DEFAULT {
        let port = saved_config["node"]["listen"][0]["port"].as_u64().unwrap();
        assert!(port >= 11010);
        // Saving again without a port keeps the chosen one stable through the next join.
        set_joined(&dir, "a", false, |_| None).unwrap();
        set_joined(&dir, "a", true, |_| None).unwrap();
        assert_eq!(
            load(&dir).unwrap()[0].config["node"]["listen"],
            saved_config["node"]["listen"]
        );
    } else {
        assert!(saved_config["node"].get("listen").is_none());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_network_without_a_policy_runs_with_the_one_the_pages_show() {
    let dir = std::env::temp_dir().join(format!("mesh-policy-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    save_network(&dir, full_config(), |_| Some(json!({ "ok": true }))).unwrap();
    let mut networks = load(&dir).unwrap();
    assert_eq!(networks[0].config["routing"]["policy"], DEFAULT_POLICY);
    // One saved before this default gets it when the engine takes it; a chosen policy stays.
    networks[0]
        .config
        .as_object_mut()
        .unwrap()
        .remove("routing");
    let next = with_listen_defaults(&dir, networks).unwrap();
    assert_eq!(next[0].config["routing"]["policy"], DEFAULT_POLICY);
    let mut chosen = next;
    chosen[0].config["routing"] = json!({ "policy": "hops" });
    let kept = with_listen_defaults(&dir, chosen).unwrap();
    assert_eq!(kept[0].config["routing"]["policy"], "hops");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_network_saved_before_the_default_gets_its_port_when_it_is_joined() {
    let dir = std::env::temp_dir().join(format!("mesh-listen-old-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let old = vec![SavedNetwork {
        name: "a".to_string(),
        joined: true,
        config: full_config(),
    }];
    store(&dir, &old).unwrap();
    let next = with_listen_defaults(&dir, old).unwrap();
    assert_eq!(
        next[0].config["node"].get("listen").is_some(),
        LISTENS_BY_DEFAULT
    );
    // Written back.
    assert_eq!(load(&dir).unwrap(), next);
    let _ = fs::remove_dir_all(&dir);
}

fn key_of(config: &Value) -> String {
    config["node"]["private_key"].as_str().unwrap().to_string()
}

#[test]
fn a_new_network_gets_a_random_32_byte_key() {
    let first = with_private_key(config("a", "k"), None).unwrap();
    let second = with_private_key(config("a", "k"), None).unwrap();
    assert_eq!(STANDARD.decode(key_of(&first)).unwrap().len(), 32);
    assert_ne!(key_of(&first), key_of(&second));
    assert!(first["node"].get("role").is_none());
    // Without a node section, one is made.
    let bare = with_private_key(json!({ "config_version": 1 }), None).unwrap();
    assert!(has_private_key(&bare));
}

#[test]
fn saving_again_keeps_the_saved_key() {
    let saved_config = with_private_key(config("a", "k"), None).unwrap();
    let kept = with_private_key(config("a", "k2"), Some(&saved_config)).unwrap();
    assert_eq!(key_of(&kept), key_of(&saved_config));
    assert_eq!(kept["network"]["secret"], "k2");
    // Even when the new configuration brings a different valid key.
    let other = with_private_key(config("a", "k"), None).unwrap();
    let kept = with_private_key(other, Some(&saved_config)).unwrap();
    assert_eq!(key_of(&kept), key_of(&saved_config));
}

#[test]
fn a_valid_incoming_key_stays_and_an_invalid_one_is_replaced() {
    let key = STANDARD.encode([7u8; 32]);
    let mut incoming = config("a", "k");
    incoming["node"]["private_key"] = json!(key);
    let kept = with_private_key(incoming, None).unwrap();
    assert_eq!(key_of(&kept), key);
    // A saved configuration without a valid key does not count.
    let mut old = config("a", "k");
    old["node"]["private_key"] = json!("not base64");
    let mut incoming = config("a", "k");
    incoming["node"]["private_key"] = json!(key);
    assert_eq!(
        key_of(&with_private_key(incoming, Some(&old)).unwrap()),
        key
    );
    for bad in [
        json!("not base64!"),
        json!(STANDARD.encode([1u8; 31])),
        json!(STANDARD.encode([1u8; 33])),
        json!(5),
    ] {
        let mut incoming = config("a", "k");
        incoming["node"]["private_key"] = bad.clone();
        let fixed = with_private_key(incoming, None).unwrap();
        assert!(has_private_key(&fixed));
        assert_ne!(fixed["node"]["private_key"], bad);
    }
}

#[test]
fn the_instance_id_is_a_lowercase_uuid_v4() {
    let first = uuid_v4([0xff; 16]);
    assert_eq!(first, "ffffffff-ffff-4fff-bfff-ffffffffffff");
    assert!(is_instance_id(&first));
    let mut one = [0u8; 16];
    let mut two = [0u8; 16];
    getrandom::getrandom(&mut one).unwrap();
    getrandom::getrandom(&mut two).unwrap();
    let (one, two) = (uuid_v4(one), uuid_v4(two));
    assert_ne!(one, two);
    for id in [&one, &two] {
        assert!(is_instance_id(id));
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4');
        assert!(matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        assert_eq!(id.to_lowercase(), **id);
    }
}

#[test]
fn the_instance_id_format_is_checked() {
    assert!(is_instance_id("a"));
    assert!(is_instance_id("0-A-z"));
    assert!(is_instance_id(&"a".repeat(64)));
    assert!(!is_instance_id(""));
    assert!(!is_instance_id("-abc"));
    assert!(!is_instance_id(&"a".repeat(65)));
    assert!(!is_instance_id("abc_def"));
    assert!(!is_instance_id("abc def"));
    assert!(!is_instance_id("设备"));
    assert!(!is_instance_id("abc\u{e9}"));
}

#[test]
fn injecting_the_instance_id_overwrites_a_foreign_one_and_keeps_the_rest() {
    let mut incoming = config("a", "s");
    incoming["node"] = json!({ "instance_id": "someone-else", "address": "10.0.0.2" });
    let fixed = with_instance_id(incoming, "mine-1");
    assert_eq!(fixed["node"]["instance_id"], "mine-1");
    assert_eq!(fixed["node"]["address"], "10.0.0.2");
    assert_eq!(fixed["network"]["name"], "a");
    let bare = with_instance_id(json!({ "config_version": 1 }), "mine-1");
    assert_eq!(bare["node"]["instance_id"], "mine-1");
}

#[test]
fn the_instance_id_file_is_made_once_and_a_bad_one_is_an_error() {
    let dir = std::env::temp_dir().join(format!("mesh-instance-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let first = instance_id(&dir).unwrap();
    assert!(is_instance_id(&first));
    assert_eq!(instance_id(&dir).unwrap(), first);
    fs::write(dir.join(INSTANCE_FILE), b"-bad").unwrap();
    assert!(instance_id(&dir).is_err());
    assert_eq!(fs::read(dir.join(INSTANCE_FILE)).unwrap(), b"-bad");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_keeps_one_instance_id_in_every_network() {
    let dir = std::env::temp_dir().join(format!("mesh-iid-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut foreign = config("a", "s");
    foreign["node"] = json!({ "instance_id": "someone-else" });
    save_network(&dir, foreign, |_| None).unwrap();
    save_network(&dir, config("b", "s"), |_| None).unwrap();
    save_network(&dir, config("a", "s2"), |_| None).unwrap();
    let id = instance_id(&dir).unwrap();
    for network in load(&dir).unwrap() {
        assert_eq!(network.config["node"]["instance_id"], id.as_str());
    }
    // A network saved before the ID existed gets it when joined and in the engine's profile.
    let mut old = config("old", "s");
    old["node"] = json!({ "instance_id": "stale" });
    let old = SavedNetwork {
        name: "old".into(),
        joined: true,
        config: old,
    };
    let carried = with_instance_ids(&dir, vec![old]).unwrap();
    assert_eq!(carried[0].config["node"]["instance_id"], id.as_str());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_and_joining_store_one_key_per_network() {
    let dir = std::env::temp_dir().join(format!("mesh-key-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let first = key_of(&load(&dir).unwrap()[0].config);
    save_network(&dir, config("a", "s2"), |_| None).unwrap();
    assert_eq!(key_of(&load(&dir).unwrap()[0].config), first);
    // An old network without a key gets one when it is joined, and the engine hears of it.
    store(
        &dir,
        &[SavedNetwork {
            name: "old".into(),
            joined: false,
            config: config("old", "s"),
        }],
    )
    .unwrap();
    let mut sent = Vec::new();
    set_joined(&dir, "old", true, |request| {
        sent.push(request["cmd"].as_str().unwrap().to_string());
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert!(has_private_key(&load(&dir).unwrap()[0].config));
    assert_eq!(sent, ["mesh_save_network", "mesh_join"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_network_with_no_key_is_known_before_it_is_joined() {
    let old = config("old", "s");
    assert!(!has_private_key(&old));
    let keyed = with_private_key(old, None).unwrap();
    assert!(has_private_key(&keyed));
    let again = with_private_key(keyed.clone(), None).unwrap();
    assert_eq!(key_of(&again), key_of(&keyed));
}

#[test]
fn summaries_and_the_offline_status_leave_the_key_out() {
    let keyed = with_private_key(config("a", "s3cret"), None).unwrap();
    let key = key_of(&keyed);
    let networks = [SavedNetwork {
        name: "a".into(),
        joined: true,
        config: keyed,
    }];
    assert!(!serde_json::to_string(&summaries(&networks))
        .unwrap()
        .contains(&key));
    assert!(!offline_status(&networks).to_string().contains(&key));
}

#[test]
fn one_network_is_joined_at_a_time() {
    let networks = saved(&[], "a", config("a", "k"));
    let networks = saved(&networks, "b", config("b", "k"));
    let joined_names = |networks: &[SavedNetwork]| {
        networks
            .iter()
            .filter(|network| network.joined)
            .map(|network| network.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(joined_names(&networks), ["b"]);
    let networks = joined(&networks, "a", true).unwrap();
    assert_eq!(joined_names(&networks), ["a"]);
    let networks = joined(&networks, "a", false).unwrap();
    assert!(joined_names(&networks).is_empty());
    assert!(joined(&networks, "c", true).is_none());
    // Saving again under the same name replaces it.
    assert_eq!(saved(&networks, "a", config("a", "k2")).len(), 2);
}

#[test]
fn summaries_leave_the_secret_out() {
    let mut standard = config("b", "k");
    standard["network"]["secure_mode"] = json!(false);
    standard["node"]["address"] = json!("10.144.144.5/24");
    let mut open = config("c", "k");
    open["network"]["cipher"] = json!("none");
    let networks = [
        SavedNetwork {
            name: "a".into(),
            joined: true,
            config: config("a", "s3cret"),
        },
        SavedNetwork {
            name: "b".into(),
            joined: false,
            config: standard,
        },
        SavedNetwork {
            name: "c".into(),
            joined: false,
            config: open,
        },
    ];
    let summaries = summaries(&networks);
    assert!(!serde_json::to_string(&summaries)
        .unwrap()
        .contains("s3cret"));
    assert_eq!(summaries[0].security, "forward_secrecy");
    assert_eq!(summaries[0].peers, 1);
    assert_eq!(summaries[1].security, "standard");
    assert_eq!(summaries[1].address.as_deref(), Some("10.144.144.5/24"));
    assert_eq!(summaries[2].security, "none");
}

#[test]
fn outbound_keys_match_the_apple_clients() {
    assert_eq!(outbound_key("office-1.lab_a"), "mesh-office-1.lab_a");
    assert_eq!(outbound_key("a b"), "mesh-x612062");
    assert_ne!(outbound_key("a b"), outbound_key("a_b"));
    assert!(outbound_key("办公室")
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')));
}

#[test]
fn only_joined_networks_become_outbounds() {
    let networks = [
        SavedNetwork {
            name: "a".into(),
            joined: true,
            config: config("a", "k"),
        },
        SavedNetwork {
            name: "b".into(),
            joined: false,
            config: config("b", "k"),
        },
    ];
    let outbounds = outbounds(&networks);
    assert_eq!(outbounds.keys().collect::<Vec<_>>(), ["mesh-a"]);
    assert_eq!(outbounds["mesh-a"]["type"], "mesh");
    assert_eq!(outbounds["mesh-a"]["network"]["secret"], "k");
}

#[test]
fn adds_outbounds_beside_a_routing_section() {
    let profile = json!({
        "schema_version": 1,
        "routing": { "outbounds": { "n1": { "type": "shadowsocks" } }, "rules": ["FINAL,n1"], "groups": [] },
    });
    let mut mesh = Map::new();
    mesh.insert("mesh-a".into(), json!({ "type": "mesh" }));
    mesh.insert("n1".into(), json!({ "type": "mesh" }));
    let meshed = with_outbounds(&profile, &mesh).unwrap();
    assert_eq!(meshed["routing"]["outbounds"]["mesh-a"]["type"], "mesh");
    assert_eq!(meshed["routing"]["outbounds"]["n1"]["type"], "shadowsocks");
    assert_eq!(meshed["routing"]["rules"], json!(["FINAL,n1"]));
    assert!(with_outbounds(&profile, &Map::new()).is_none());
}

#[test]
fn gives_a_single_node_a_routing_section() {
    let profile = json!({ "schema_version": 1, "outbound": { "type": "direct" } });
    let mut mesh = Map::new();
    mesh.insert("mesh-a".into(), json!({ "type": "mesh" }));
    let meshed = with_outbounds(&profile, &mesh).unwrap();
    assert!(meshed.get("outbound").is_none());
    assert_eq!(meshed["routing"]["outbounds"]["node"]["type"], "direct");
    assert_eq!(meshed["routing"]["rules"], json!(["FINAL,node"]));
    assert_eq!(meshed["routing"]["global"], "node");
}

#[test]
fn a_missing_file_is_no_networks_and_a_broken_one_an_error() {
    let dir = std::env::temp_dir().join(format!("mesh-load-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    assert!(load(&dir).unwrap().is_empty());
    fs::write(path(&dir), b"{").unwrap();
    assert!(load(&dir).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_joining_and_removing_keep_the_file_and_tell_a_running_engine() {
    let dir = std::env::temp_dir().join(format!("mesh-change-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut sent = Vec::new();
    let mut engine = |request: Value| {
        sent.push(request["cmd"].as_str().unwrap().to_string());
        Some(json!({ "ok": true }))
    };
    assert_eq!(
        save_network(&dir, config("a", "s"), &mut engine).unwrap(),
        json!({ "ok": true })
    );
    assert_eq!(
        save_network(&dir, config("b", "s"), &mut engine).unwrap(),
        json!({ "ok": true })
    );
    // A device joins one network at a time: saving b left a.
    let joined: Vec<_> = load(&dir)
        .unwrap()
        .into_iter()
        .map(|network| (network.name, network.joined))
        .collect();
    assert_eq!(joined, [("a".to_string(), false), ("b".to_string(), true)]);
    assert_eq!(
        sent,
        [
            "mesh_save_network",
            "mesh_join",
            "mesh_leave",
            "mesh_save_network",
            "mesh_join"
        ]
    );

    // A refusal changes nothing that was saved.
    let refused = json!({ "ok": false, "error": { "code": "mesh.join_failed" } });
    assert_eq!(
        set_joined(&dir, "a", true, |_| Some(refused.clone())).unwrap(),
        refused
    );
    assert!(load(&dir)
        .unwrap()
        .iter()
        .any(|network| network.name == "b" && network.joined));
    // With no engine running only the saved choice changes.
    assert_eq!(
        set_joined(&dir, "a", true, |_| None).unwrap(),
        json!({ "ok": true })
    );
    assert!(load(&dir)
        .unwrap()
        .iter()
        .all(|network| network.joined == (network.name == "a")));
    assert!(set_joined(&dir, "c", true, |_| None)
        .unwrap_err()
        .starts_with("mesh.not_found"));

    assert_eq!(
        remove_network(&dir, "a", |_| None).unwrap(),
        json!({ "ok": true })
    );
    assert_eq!(load(&dir).unwrap().len(), 1);
    assert!(remove_network(&dir, "a", |_| None).is_err());
    assert!(save_network(&dir, json!({ "config_version": 2 }), |_| None).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

fn one_path() -> Value {
    json!([{ "to_subnet": "192.168.20.0/24", "via": ["10.144.0.1"] }])
}

fn saved_routing(dir: &Path, name: &str) -> (Value, Value) {
    let network = load(dir)
        .unwrap()
        .into_iter()
        .find(|network| network.name == name)
        .unwrap();
    (
        network.config["routing"]["paths"].clone(),
        network.config["routing"]["policy"].clone(),
    )
}

#[test]
fn a_routing_edit_is_stored_exactly_as_the_engine_took_it() {
    if !ENABLED {
        return;
    }
    let dir = test_dir("routing-stored");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let mut sent = Vec::new();
    let answer = save_routing(&dir, "a", Some(one_path()), None, |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer, json!({ "ok": true }));
    assert_eq!(
        sent,
        [json!({ "cmd": "mesh_set_paths", "network": "a", "paths": one_path() })]
    );
    assert_eq!(
        saved_routing(&dir, "a"),
        (one_path(), json!(DEFAULT_POLICY))
    );

    let mut sent = Vec::new();
    save_routing(&dir, "a", None, Some("hops"), |request| {
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(
        sent,
        [json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" })]
    );
    // The paths stay, and the rest of the configuration with them.
    assert_eq!(saved_routing(&dir, "a"), (one_path(), json!("hops")));
    let config = load(&dir).unwrap().remove(0).config;
    assert_eq!(config["network"]["secret"], "s");
    assert_eq!(config["peers"].as_array().unwrap().len(), 1);

    // The saved copy is what a start injects into the profile (`outbounds`).
    let entries = outbounds(&load(&dir).unwrap());
    let entry = &entries["mesh-a"];
    assert_eq!(entry["routing"]["paths"], one_path());
    assert_eq!(entry["routing"]["policy"], "hops");

    // An empty list clears the paths; with no engine only the file changes.
    save_routing(&dir, "a", Some(json!([])), None, |_| None).unwrap();
    assert_eq!(saved_routing(&dir, "a"), (json!([]), json!("hops")));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_routing_edit_saves_nothing_and_a_half_taken_one_is_undone() {
    if !ENABLED {
        return;
    }
    let dir = test_dir("routing-refused");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    save_routing(&dir, "a", Some(one_path()), Some("hops"), |_| None).unwrap();
    let refused = json!({ "ok": false, "error": { "code": "managed_owner_conflict" } });
    assert_eq!(
        save_routing(&dir, "a", Some(json!([])), None, |_| Some(refused.clone())).unwrap(),
        refused
    );
    assert_eq!(saved_routing(&dir, "a"), (one_path(), json!("hops")));

    // Both at once: the policy was refused after the paths were taken, so the old paths go back.
    let mut sent = Vec::new();
    let answer = save_routing(&dir, "a", Some(json!([])), Some("latency"), |request| {
        sent.push(request.clone());
        Some(if request["cmd"] == "mesh_set_policy" {
            refused.clone()
        } else {
            json!({ "ok": true })
        })
    })
    .unwrap();
    assert_eq!(answer, refused);
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2]["cmd"], "mesh_set_paths");
    assert_eq!(sent[2]["paths"], one_path());
    assert_eq!(saved_routing(&dir, "a"), (one_path(), json!("hops")));
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn a_routing_edit_the_file_cannot_hold_is_sent_back_to_the_engine() {
    if !ENABLED {
        return;
    }
    let dir = test_dir("routing-rollback");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    save_routing(&dir, "a", Some(one_path()), Some("hops"), |_| None).unwrap();
    let mut sent = Vec::new();
    let answer = save_routing(&dir, "a", Some(json!([])), Some("latency"), |request| {
        // The engine takes the first command; then the file is gone and a folder is in its place.
        if sent.is_empty() {
            fs::remove_file(path(&dir)).unwrap();
            fs::create_dir(path(&dir)).unwrap();
        }
        sent.push(request);
        Some(json!({ "ok": true }))
    })
    .unwrap();
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["error"]["code"], "routing_not_saved");
    assert!(answer["error"]["detail"]
        .as_str()
        .unwrap()
        .contains("could not be saved"));
    // The engine took both and was told the old values after the write failed.
    assert_eq!(sent.len(), 4);
    assert_eq!(
        sent[2],
        json!({ "cmd": "mesh_set_paths", "network": "a", "paths": one_path() })
    );
    assert_eq!(
        sent[3],
        json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" })
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_undo_the_engine_refuses_is_not_called_restored() {
    if !ENABLED {
        return;
    }
    let dir = test_dir("routing-undo-refused");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    // The paths are taken, the policy is refused, and the engine refuses to take the paths back.
    let mut sent = Vec::new();
    let answer = save_routing(&dir, "a", Some(one_path()), Some("hops"), |request| {
        sent.push(request);
        Some(match sent.len() {
            1 => json!({ "ok": true }),
            _ => json!({ "ok": false, "error": { "code": "invalid_argument" } }),
        })
    })
    .unwrap();
    assert_eq!(answer["error"]["code"], "routing_not_restored");
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2]["cmd"], "mesh_set_paths");
    assert_eq!(
        saved_routing(&dir, "a"),
        (Value::Null, json!(DEFAULT_POLICY))
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn an_edit_the_file_cannot_hold_and_the_engine_cannot_undo_is_not_called_restored() {
    if !ENABLED {
        return;
    }
    for undo_fails in [0, 1] {
        let dir = test_dir(&format!("routing-not-restored-{undo_fails}"));
        save_network(&dir, config("a", "s"), |_| None).unwrap();
        let mut sent = Vec::new();
        let answer = save_routing(&dir, "a", Some(one_path()), Some("hops"), |request| {
            if sent.is_empty() {
                fs::remove_file(path(&dir)).unwrap();
                fs::create_dir(path(&dir)).unwrap();
            }
            sent.push(request);
            // Both edits are taken; of the two undos, the one at `undo_fails` is refused.
            if sent.len() > 2 && sent.len() - 3 == undo_fails {
                Some(json!({ "ok": false, "error": { "code": "other" } }))
            } else {
                Some(json!({ "ok": true }))
            }
        })
        .unwrap();
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"]["code"], "routing_not_restored");
        assert!(answer["error"]["detail"]
            .as_str()
            .unwrap()
            .contains("could not be saved"));
        // Both undos were tried, whichever one failed.
        assert_eq!(sent.len(), 4);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_routing_edit_of_an_unknown_network_or_bad_value_is_refused_before_the_engine() {
    if !ENABLED {
        return;
    }
    let dir = test_dir("routing-unknown");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let mut asked = false;
    let mut engine = |_: Value| {
        asked = true;
        Some(json!({ "ok": true }))
    };
    assert!(save_routing(&dir, "b", Some(one_path()), None, &mut engine)
        .unwrap_err()
        .starts_with("mesh.not_found"));
    assert!(save_routing(&dir, "a", Some(json!({})), None, &mut engine)
        .unwrap_err()
        .starts_with("error.invalid_routing"));
    assert!(save_routing(&dir, "a", None, Some("fastest"), &mut engine)
        .unwrap_err()
        .starts_with("error.invalid_routing"));
    assert!(!asked);
    assert_eq!(
        saved_routing(&dir, "a"),
        (Value::Null, json!(DEFAULT_POLICY))
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn routing_edits_are_read_from_the_engine_commands() {
    let paths = json!({ "cmd": "mesh_set_paths", "network": "a", "paths": one_path() });
    assert_eq!(
        routing_edit(&paths),
        Some(RoutingEdit {
            network: "a".into(),
            paths: Some(one_path()),
            policy: None
        })
    );
    let policy = json!({ "cmd": "mesh_set_policy", "network": "a", "policy": "hops" });
    assert_eq!(
        routing_edit(&policy).unwrap().policy.as_deref(),
        Some("hops")
    );
    assert_eq!(
        routing_edit(&json!({ "cmd": "mesh_set_paths", "network": "a" })),
        None
    );
    assert_eq!(
        routing_edit(&json!({ "cmd": "mesh_join", "network": "a" })),
        None
    );
}

#[test]
fn the_status_says_whether_its_network_is_saved_here() {
    if !ENABLED {
        return;
    }
    let dir = test_dir("saved-here");
    save_network(&dir, config("a", "s"), |_| None).unwrap();
    let mut saved = json!({ "network": { "id": "a" } });
    mark_saved(&dir, &mut saved);
    assert_eq!(saved["network"]["savedHere"], true);
    let mut foreign = json!({ "network": { "id": "from-profile" } });
    mark_saved(&dir, &mut foreign);
    assert_eq!(foreign["network"]["savedHere"], false);
    // No network or no answer: left as it is.
    let mut none = json!({ "ok": false });
    mark_saved(&dir, &mut none);
    assert_eq!(none, json!({ "ok": false }));
    // An unreadable file marks nothing.
    fs::write(path(&dir), b"{").unwrap();
    let mut unknown = json!({ "network": { "id": "a" } });
    mark_saved(&dir, &mut unknown);
    assert!(unknown["network"].get("savedHere").is_none());
    fs::remove_dir_all(&dir).unwrap();
}
