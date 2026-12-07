//! The command-line tool `anixops` (`client_cli`) against the service over the real channel: the named pipe on
//! Windows, a Unix socket on Linux (docs/macos-cli.md). The core is a stand-in that writes down what reached it, so
//! that what the tool may and may not ask is checked on the wire, not only in the tool.
#![cfg(any(target_os = "linux", windows))]

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use client_cli::channel::IpcCore;
use client_cli::exit::TransportError;
use client_cli::run::Core as _;
use client_cli::wire::{self, ControlResponse};
use client_ipc::transport::{self, Listener};
use client_ipc::{Connection, Peer, Role};
use client_service::{Commands, Windows};
use serde_json::{json, Value};

const SOON: Duration = Duration::from_secs(10);

/// An endpoint no other test or program uses.
fn endpoint(name: &str) -> String {
    let id = std::process::id();
    if cfg!(windows) {
        format!(r"\\.\pipe\anixops-net-cli-test-{name}-{id}")
    } else {
        std::env::temp_dir()
            .join(format!("anixops-net-cli-test-{name}-{id}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Stands in for the core: answers the tool's requests as the real one shapes them, refuses what a window's
/// command or an AI tool's request would be, and writes down every call that reached each of the three doors.
#[derive(Default)]
struct Core {
    cli: Mutex<Vec<(String, Value)>>,
    elsewhere: Mutex<Vec<String>>,
}

impl Commands for Core {
    fn invoke(&self, command: &str, _args: Value) -> Result<Value, String> {
        self.elsewhere.lock().unwrap().push(command.to_string());
        Err(format!("a window's command {command} reached the core"))
    }

    fn agent(&self, call: &str, _args: Value) -> Result<Value, String> {
        self.elsewhere.lock().unwrap().push(call.to_string());
        Err(format!("an AI tool's request {call} reached the core"))
    }

    fn cli(&self, call: &str, args: Value) -> Result<Value, String> {
        self.cli.lock().unwrap().push((call.to_string(), args));
        Ok(json!({
            "ok": true,
            "status": {
                "connection": "connected", "mode": "rule", "appVersion": "1.2.0",
            },
        }))
    }
}

/// The service on `endpoint`, serving every connection as the Windows service and the Linux daemon do.
fn service(endpoint: &str, core: Arc<Core>) {
    let listener = Listener::bind(endpoint).unwrap();
    let windows = Windows::new();
    thread::spawn(move || loop {
        let Ok(stream) = listener.accept() else {
            return;
        };
        let windows = Arc::clone(&windows);
        let commands: Arc<dyn Commands> = core.clone();
        thread::spawn(move || {
            let _ = stream
                .try_clone()
                .and_then(|reader| windows.serve(commands, reader, stream, "1.2.0"));
        });
    });
}

/// A program that greets as the command-line tool and then asks `call`, however the real tool would not.
fn ask_as_cli(endpoint: &str, call: &str, args: Value) -> Result<Value, String> {
    let stream = transport::connect(endpoint).unwrap();
    let reader = stream.try_clone().unwrap();
    let mut connection = Connection::new(reader, stream);
    connection.greet(Role::Cli, "1.2.0", Role::Core).unwrap();
    let (reader, writer) = connection.into_parts();
    let peer = Peer::new(writer);
    let reading = Arc::clone(&peer);
    thread::spawn(move || {
        let _ = reading.run(reader, Arc::new(Silent));
    });
    peer.ask(call, args, SOON)
}

struct Silent;

impl client_ipc::Handler for Silent {
    fn request(&self, command: &str, _args: Value) -> Result<Value, String> {
        Err(format!("{command} is not asked of the tool"))
    }
}

#[test]
fn the_tool_gets_a_status_over_its_channel() {
    let endpoint = endpoint("status");
    let core = Arc::new(Core::default());
    service(&endpoint, Arc::clone(&core));

    let answer = IpcCore::new(&endpoint, "1.2.0")
        .call(wire::STATUS, json!({}), SOON)
        .unwrap();
    assert!(answer.ok);
    assert_eq!(answer.status.unwrap().connection, "connected");

    let asked = core.cli.lock().unwrap().clone();
    assert_eq!(asked, vec![(wire::STATUS.to_string(), json!({}))]);
    assert!(core.elsewhere.lock().unwrap().is_empty());
}

#[test]
fn every_command_of_the_tool_reaches_the_core_as_its_own_request() {
    let endpoint = endpoint("all");
    let core = Arc::new(Core::default());
    service(&endpoint, Arc::clone(&core));
    for call in wire::CALLS {
        let answer: ControlResponse = serde_json::from_value(
            ask_as_cli(&endpoint, call, json!({}))
                .unwrap_or_else(|error| panic!("{call}: {error}")),
        )
        .unwrap();
        assert!(answer.ok, "{call}");
    }
    let asked: Vec<String> = core
        .cli
        .lock()
        .unwrap()
        .iter()
        .map(|(call, _)| call.clone())
        .collect();
    assert_eq!(asked, wire::CALLS);
}

#[test]
fn the_tool_cannot_ask_a_window_command_or_an_ai_tool_request() {
    let endpoint = endpoint("refused");
    let core = Arc::new(Core::default());
    service(&endpoint, Arc::clone(&core));
    for command in [
        // A window's commands, settings and exports among them.
        "connect",
        "runtime_snapshot",
        "set_routing_mode",
        "set_agent_access",
        "set_tun_mode",
        "runtime_control",
        "node_share_link",
        "export_diagnostics",
        "import_subscription_text",
        "list_subscriptions",
        // An AI tool's requests, and the core's own questions to a window.
        "agent.status",
        "agent.engine",
        "agent.act",
        "session.apply_proxy",
        "session.confirm_action",
        // Near misses of the tool's own names.
        "cli",
        "cli.",
        "cli.set_mode",
        "cli.status ",
        "CLI.status",
    ] {
        let refused = ask_as_cli(&endpoint, command, json!({}));
        assert!(refused.is_err(), "{command} was answered: {refused:?}");
    }
    // None of them reached the core, by any door.
    assert!(core.cli.lock().unwrap().is_empty());
    assert!(core.elsewhere.lock().unwrap().is_empty());
}

#[test]
fn the_tool_is_never_asked_for_a_users_settings() {
    // A window that connects after the tool is the one the core asks; the tool never is, so the tool's
    // connection does not become a session however long it stays.
    let endpoint = endpoint("session");
    let core = Arc::new(Core::default());
    service(&endpoint, Arc::clone(&core));
    let stream = transport::connect(&endpoint).unwrap();
    let reader = stream.try_clone().unwrap();
    let mut connection = Connection::new(reader, stream);
    connection.greet(Role::Cli, "1.2.0", Role::Core).unwrap();
    let (reader, _writer) = connection.into_parts();
    let (sender, received) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut connection = Connection::new(reader, std::io::sink());
        let _ = sender.send(connection.receive());
    });
    // Nothing is sent to the tool: no question, no event.
    assert!(received.recv_timeout(Duration::from_millis(500)).is_err());
}

#[test]
fn a_core_that_is_not_there_is_not_running() {
    let nothing = endpoint("nothing");
    let error = IpcCore::new(&nothing, "1.2.0")
        .call(wire::STATUS, json!({}), SOON)
        .unwrap_err();
    assert_eq!(error, TransportError::NotRunning);
}

#[test]
fn a_core_that_refuses_the_call_is_told_to_the_user() {
    // The stand-in's `cli` is the only door; a core without it (`Commands::cli` default) says so.
    struct Bare;
    impl Commands for Bare {
        fn invoke(&self, command: &str, _args: Value) -> Result<Value, String> {
            Err(format!("{command} unknown"))
        }
    }
    let endpoint = endpoint("bare");
    let listener = Listener::bind(&endpoint).unwrap();
    let windows = Windows::new();
    thread::spawn(move || {
        let stream = listener.accept().unwrap();
        let commands: Arc<dyn Commands> = Arc::new(Bare);
        let _ = stream
            .try_clone()
            .and_then(|reader| windows.serve(commands, reader, stream, "1.2.0"));
    });
    let error = IpcCore::new(&endpoint, "1.2.0")
        .call(wire::STATUS, json!({}), SOON)
        .unwrap_err();
    assert!(matches!(error, TransportError::Refused(_)), "{error:?}");
}
