//! AI tools on a paired computer (docs/mcp-mobile.md): pairing in two steps, listening only while switched on
//! and connected, and the gate with confirmations, grants and the access log per computer.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::Weak;

use client_mcp::agent::{self as wire, Answer, Confirmation};
use client_mcp::link::{Fingerprint, Identity, LinkBackend, PairedPhone, Pairing};
use client_mcp::{Action, Backend as _, Mode};

use super::*;

/// A phone whose user allows each action, for 15 minutes too. With `switch_off` set, the user switches the
/// link off while the confirmation is open.
#[derive(Default)]
struct PhonePlatform {
    /// The computer's name of each confirmation asked.
    asked: Mutex<VecDeque<String>>,
    switch_off: Mutex<Option<Weak<Client>>>,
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
        if let Some(client) = lock(&self.switch_off).take().and_then(|c| c.upgrade()) {
            client
                .invoke(
                    "phone_mcp_set_enabled",
                    serde_json::json!({ "enabled": false }),
                )
                .unwrap();
        }
        Ok(Confirmation {
            answer: Answer::Allowed,
            for_kind: true,
        })
    }
}

fn open(dir: &Path, platform: Arc<PhonePlatform>) -> Arc<Client> {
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

#[test]
fn switching_off_while_the_confirmation_is_open_stops_the_action() {
    let dir = scratch("phone-switch");
    let platform = Arc::new(PhonePlatform::default());
    let client = open(&dir, platform.clone());
    let (computer, _, id) = scan(&client, "laptop");
    confirm(&client, &id);
    allow_actions(&client);
    command(
        &client,
        "phone_mcp_set_enabled",
        serde_json::json!({ "enabled": true }),
    );
    client.backend().connect().unwrap();
    let computer: Fingerprint = computer.fingerprint();
    *lock(&platform.switch_off) = Some(Arc::downgrade(&client));
    let refused = client.phone_agent(
        computer,
        wire::ACT,
        serde_json::json!({ "action": { "action": "set_mode", "mode": "global" } }),
    );
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(lock(&platform.asked).len(), 1);
    assert_eq!(
        client.backend().agent_status().mode.as_deref(),
        Some("rule")
    );
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}
