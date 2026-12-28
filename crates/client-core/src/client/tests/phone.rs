//! AI tools on a paired computer (docs/mcp-mobile.md): pairing in two steps, listening only while switched on
//! and connected, and the gate with confirmations, grants and the access log per computer.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Weak;

use client_mcp::agent::{self as wire, Answer, Confirmation};
use client_mcp::link::{Fingerprint, Identity, LinkBackend, PairedPhone, Pairing};
use client_mcp::{Action, Backend as _, Mode};

use super::*;

/// A phone whose user allows each action, for 15 minutes too. With `during` set, the user runs that command
/// while the confirmation is open.
type During = (Weak<Client>, &'static str, Value);

#[derive(Default)]
struct PhonePlatform {
    /// The computer's name of each confirmation asked.
    asked: Mutex<VecDeque<String>>,
    during: Mutex<Option<During>>,
}

impl Platform for PhonePlatform {
    fn has_system_vpn(&self) -> bool {
        true
    }

    fn confirm_computer_action(
        &self,
        _computer_id: &str,
        computer_name: &str,
        _action: &Action,
    ) -> Result<Confirmation, String> {
        lock(&self.asked).push_back(computer_name.to_string());
        if let Some((client, name, args)) = lock(&self.during).take() {
            if let Some(client) = client.upgrade() {
                client.invoke(name, args).unwrap();
            }
        }
        Ok(Confirmation {
            answer: Answer::Allowed,
            for_kind: true,
        })
    }
}

/// A port for the phone below the ports the system hands out: a test running beside this one, which asks for
/// any port, cannot take it between the pairing and the listening.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = 20_000 + u16::try_from(std::process::id() % 5_000).unwrap();
    loop {
        let port = start + NEXT.fetch_add(1, Ordering::SeqCst);
        if TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok() {
            return port;
        }
    }
}

fn open(dir: &Path, platform: Arc<PhonePlatform>) -> Arc<Client> {
    if !dir.join("phone-mcp.json").exists() {
        let saved = serde_json::json!({ "port": free_port() });
        fs::write(dir.join("phone-mcp.json"), saved.to_string()).unwrap();
    }
    let client = Client::open(
        Config {
            dir: dir.to_path_buf(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        platform,
    );
    {
        let mut backend = client.backend();
        backend.set_direct_egress(true).unwrap();
        backend.listen_on_any_port();
    }
    client
}

/// A computer called `name` pairs with the phone, up to the phone's confirmation: its identity, the phone as
/// it records it, and the computer's id on the phone.
fn scan(client: &Client, name: &'static str) -> (Identity, PairedPhone, String) {
    let identity = Identity::generate().unwrap();
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let listener = TcpListener::bind((loopback, 0)).unwrap();
    let pairing = Pairing::new(listener, identity.clone(), vec![loopback]).unwrap();
    let code = pairing.code().to_string();
    let waiting = thread::spawn(move || pairing.wait(name, Duration::from_secs(20)));
    let answer = client
        .invoke(
            "phone_mcp_pair",
            serde_json::json!({ "code": code, "name": "my phone" }),
        )
        .unwrap();
    assert_eq!(answer["name"], name);
    let phone = waiting.join().unwrap().unwrap();
    assert_eq!(phone.name, "my phone");
    let id = answer["id"].as_str().unwrap().to_string();
    (identity, phone, id)
}

fn confirm(client: &Client, id: &str) -> Value {
    client
        .invoke("phone_mcp_confirm_pair", serde_json::json!({ "id": id }))
        .unwrap()
}

fn command(client: &Client, command: &str, args: Value) -> Value {
    client.invoke(command, args).unwrap()
}

fn allow_actions(client: &Client) {
    command(
        client,
        "set_agent_access",
        serde_json::json!({ "read": true, "act": true, "content": "summary" }),
    );
}

fn status(client: &Client) -> Value {
    command(client, "phone_mcp_status", Value::Null)
}

#[test]
fn a_desktop_has_no_link_for_computers() {
    let dir = scratch("phone-desktop");
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    for name in [
        "phone_mcp_status",
        "phone_mcp_cancel_pair",
        "phone_mcp_remove",
    ] {
        assert!(
            client
                .invoke(name, serde_json::json!({ "id": "x" }))
                .is_err(),
            "{name}"
        );
    }
    assert!(client
        .invoke(
            "phone_mcp_set_enabled",
            serde_json::json!({ "enabled": true })
        )
        .is_err());
    assert!(!dir.join("phone-mcp.json").exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_computer_is_trusted_only_once_confirmed_and_heard_only_while_switched_on_and_connected() {
    let dir = scratch("phone-link");
    let platform = Arc::new(PhonePlatform::default());
    let client = open(&dir, platform.clone());

    let (computer, phone, id) = scan(&client, "laptop");
    assert_eq!(status(&client)["computers"], serde_json::json!([]));
    assert_eq!(status(&client)["pending"]["id"], id.as_str());
    assert!(client
        .invoke(
            "phone_mcp_confirm_pair",
            serde_json::json!({ "id": "other" })
        )
        .is_err());
    let paired = confirm(&client, &id);
    assert_eq!(
        paired["computers"],
        serde_json::json!([{ "id": id, "name": "laptop" }])
    );
    assert_eq!(paired["pending"], Value::Null);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.join("phone-mcp.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the phone's key is owner-only");
    }

    // Not while the switch is off, nor while disconnected.
    client.backend().connect().unwrap();
    client.phone_tick();
    assert_eq!(status(&client)["listening"], false);
    command(
        &client,
        "phone_mcp_set_enabled",
        serde_json::json!({ "enabled": true }),
    );
    let _ = client.backend().disconnect();
    client.phone_tick();
    assert_eq!(status(&client)["listening"], false);
    client.backend().connect().unwrap();
    client.phone_tick();
    let listening = status(&client);
    assert_eq!(listening["listening"], true, "{listening}");

    // The computer's requests pass the gate of the local AI tools.
    let fingerprint = computer.fingerprint();
    let link = LinkBackend::new(computer, "test", phone);
    assert!(link.status().is_err(), "reading is off");
    allow_actions(&client);
    assert!(link.status().is_ok());
    link.act(&Action::SetMode { mode: Mode::Global }).unwrap();
    link.act(&Action::SetMode { mode: Mode::Rule }).unwrap();
    assert_eq!(*lock(&platform.asked), ["laptop"], "the grant held");
    let log = command(&client, "agent_access_log", Value::Null);
    assert!(
        log.as_array()
            .is_some_and(|log| log.iter().all(|entry| entry["computer"] == "laptop")),
        "{log}"
    );

    // Another computer is asked about on its own, and so is this device's AI tool.
    let (second, _, second_id) = scan(&client, "desk");
    confirm(&client, &second_id);
    client
        .phone_agent(
            second.fingerprint(),
            wire::ACT,
            serde_json::json!({ "action": { "action": "set_mode", "mode": "direct" } }),
        )
        .unwrap();
    assert_eq!(*lock(&platform.asked), ["laptop", "desk"]);
    assert!(client
        .agent(
            wire::ACT,
            serde_json::json!({ "action": { "action": "set_mode", "mode": "rule" } })
        )
        .is_err());

    // Disconnecting closes the port at the second tick; nothing is answered meanwhile.
    let _ = client.backend().disconnect();
    client.phone_tick();
    assert_eq!(
        client.phone_agent(fingerprint, wire::STATUS, serde_json::json!({})),
        Err(client_mcp::NOT_CONNECTED.to_string())
    );
    client.phone_tick();
    assert_eq!(status(&client)["listening"], false);
    assert!(link.status().is_err());

    // A removed computer is refused, and the switch and the computers are kept across runs.
    client.backend().connect().unwrap();
    command(&client, "phone_mcp_remove", serde_json::json!({ "id": id }));
    client.phone_tick();
    assert!(client
        .phone_agent(fingerprint, wire::STATUS, serde_json::json!({}))
        .is_err());
    let _ = client.backend().disconnect();
    client.phone_stop();
    drop(client);
    let kept = status(&open(&dir, Arc::default()));
    assert_eq!(kept["enabled"], true);
    assert_eq!(
        kept["computers"],
        serde_json::json!([{ "id": second_id, "name": "desk" }])
    );
    let _ = fs::remove_dir_all(dir);
}

/// A phone listening for one paired computer called `laptop`, connected, actions allowed.
fn listening(
    name: &str,
) -> (
    PathBuf,
    Arc<PhonePlatform>,
    Arc<Client>,
    Fingerprint,
    String,
) {
    let dir = scratch(name);
    let platform = Arc::new(PhonePlatform::default());
    let client = open(&dir, platform.clone());
    let (computer, _, id) = scan(&client, "laptop");
    confirm(&client, &id);
    allow_actions(&client);
    switch(&client, true);
    client.backend().connect().unwrap();
    client.phone_tick();
    (dir, platform, client, computer.fingerprint(), id)
}

fn switch(client: &Client, enabled: bool) {
    command(
        client,
        "phone_mcp_set_enabled",
        serde_json::json!({ "enabled": enabled }),
    );
}

fn set_mode(client: &Client, computer: Fingerprint) -> Result<Value, String> {
    client.phone_agent(
        computer,
        wire::ACT,
        serde_json::json!({ "action": { "action": "set_mode", "mode": "global" } }),
    )
}

#[test]
fn ending_access_while_the_confirmation_is_open_stops_the_action_and_grants_nothing() {
    for ended in ["switch", "actions", "remove"] {
        let (dir, platform, client, computer, id) = listening(&format!("phone-ended-{ended}"));
        let (name, args) = match ended {
            "switch" => (
                "phone_mcp_set_enabled",
                serde_json::json!({ "enabled": false }),
            ),
            "actions" => (
                "set_agent_access",
                serde_json::json!({ "read": true, "act": false, "content": "summary" }),
            ),
            _ => ("phone_mcp_remove", serde_json::json!({ "id": id })),
        };
        *lock(&platform.during) = Some((Arc::downgrade(&client), name, args));
        assert!(set_mode(&client, computer).is_err(), "{ended}");
        assert_eq!(
            client.backend().agent_status().mode.as_deref(),
            Some("rule")
        );
        let log = command(&client, "agent_access_log", Value::Null);
        let entries: Vec<(&Value, &Value)> = log
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (&entry["outcome"], &entry["computer_id"]))
            .collect();
        assert_eq!(
            entries,
            [(&Value::from("refused"), &Value::from(id.as_str()))],
            "{ended}"
        );

        // Allowed again, the computer is asked about again: nothing was granted.
        if ended != "remove" {
            match ended {
                "switch" => switch(&client, true),
                _ => allow_actions(&client),
            }
            set_mode(&client, computer).unwrap();
            assert_eq!(lock(&platform.asked).len(), 2, "{ended}");
        }
        let _ = client.backend().disconnect();
        client.phone_stop();
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn what_takes_trust_away_holds_when_it_cannot_be_saved() {
    for name in ["phone_mcp_set_enabled", "phone_mcp_remove"] {
        let (dir, platform, client, computer, id) = listening(&format!("phone-unsaved-{name}"));
        set_mode(&client, computer).unwrap();
        // The temporary file of the next write cannot be made.
        fs::create_dir(dir.join("phone-mcp.tmp")).unwrap();
        let args = serde_json::json!({ "enabled": false, "id": id });
        assert!(client.invoke(name, args).is_err(), "{name}");
        assert_eq!(status(&client)["listening"], false, "{name}");
        assert!(set_mode(&client, computer).is_err(), "{name}");
        client.phone_tick();
        assert_eq!(status(&client)["listening"], false, "{name}");
        assert_eq!(lock(&platform.asked).len(), 1);
        let _ = client.backend().disconnect();
        client.phone_stop();
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn computers_of_one_name_are_told_apart() {
    let (dir, _, client, computer, id) = listening("phone-names");
    let (second, _, second_id) = scan(&client, "laptop");
    let paired = confirm(&client, &second_id);
    assert_eq!(
        paired["computers"],
        serde_json::json!([
            { "id": id, "name": "laptop" },
            { "id": second_id, "name": "laptop 2" },
        ])
    );
    for from in [computer, second.fingerprint()] {
        client
            .phone_agent(from, wire::STATUS, serde_json::json!({}))
            .unwrap();
    }
    let _ = client.agent(wire::STATUS, serde_json::json!({}));
    let log = command(&client, "agent_access_log", Value::Null);
    assert_eq!(log[0]["computer_id"], id.as_str());
    assert_eq!(log[1]["computer"], "laptop 2");
    assert_eq!(log[1]["computer_id"], second_id.as_str());
    assert!(log[2].get("computer_id").is_none(), "{log}");
    let _ = client.backend().disconnect();
    client.phone_stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_full_period_follows_an_action_and_nothing_listens_after_shutdown() {
    let (dir, _, client, _, _) = listening("phone-closing");
    assert_eq!(status(&client)["listening"], true);
    let acting = client.phone_acting();
    let _ = client.backend().disconnect();
    client.phone_tick();
    client.phone_tick();
    assert_eq!(status(&client)["listening"], true);
    drop(acting);
    client.phone_tick();
    assert_eq!(status(&client)["listening"], true, "the answer goes out");
    client.phone_tick();
    assert_eq!(status(&client)["listening"], false);

    client.shutdown();
    client.backend().connect().unwrap();
    client.phone_tick();
    assert_eq!(status(&client)["listening"], false);
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}
