use super::*;

const LINK: &str =
    "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.99:11111#HK";

/// AI tools (docs/mcp-desktop.md): nothing but the settings while reading is off, only the policy's engine
/// requests, never a window's command, and nodes without their addresses or credentials.
#[test]
fn ai_tools_read_only_what_the_user_allows() {
    use client_mcp::agent as wire;

    let dir = scratch("agent");
    let open = || {
        Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
        )
    };
    let client = open();
    client
        .invoke(
            "import_subscription_text",
            serde_json::json!({ "name": "Home", "content": LINK }),
        )
        .unwrap();

    // Off by default: the settings are answered, nothing else is.
    let access = client.agent(wire::ACCESS, serde_json::json!({})).unwrap();
    assert_eq!(
        access,
        serde_json::json!({ "read": false, "act": false, "content": "summary" })
    );
    for call in [wire::STATUS, wire::NODES, wire::LOGS, wire::ENGINE] {
        assert_eq!(
            client.agent(call, serde_json::json!({})),
            Err(client_mcp::ACCESS_OFF.to_string()),
            "{call}"
        );
    }

    // A tool the program refused itself while reading is off is in the access log once, as refused;
    // a name that is no tool is not.
    client.clear_agent_access_log();
    assert_eq!(
        client.agent(wire::REFUSED, serde_json::json!({ "tool": "get_status" })),
        Ok(serde_json::json!({}))
    );
    assert!(client
        .agent(wire::REFUSED, serde_json::json!({ "tool": "made up" }))
        .is_err());
    let log = client.agent_access_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].call, "get_status");
    assert_eq!(log[0].outcome, agent::Outcome::Refused);
    client.clear_agent_access_log();

    // Only a window turns it on; a level that does not exist is refused.
    assert!(client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": true, "content": "everything" })
        )
        .is_err());
    let set = client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": true, "content": "headers" }),
        )
        .unwrap();
    assert_eq!(
        set,
        serde_json::json!({ "read": true, "act": false, "content": "headers" })
    );
    assert_eq!(client.invoke("agent_access", Value::Null).unwrap(), set);

    let status = client.agent(wire::STATUS, serde_json::json!({})).unwrap();
    assert_eq!(status["connection"], "disconnected");
    assert_eq!(status["mode"], "rule");
    assert_eq!(status["subscription"], "Home");
    assert_eq!(status["node"], "HK");
    let nodes = client.agent(wire::NODES, serde_json::json!({})).unwrap();
    assert_eq!(
        nodes,
        serde_json::json!([{
            "name": "Home",
            "current": true,
            "nodes": [{ "name": "HK", "protocol": "shadowsocks", "latency_ms": null, "selected": true }]
        }])
    );
    let text = format!("{status}{nodes}");
    assert!(
        !text.contains("82.47.34.99") && !text.contains("YWVz"),
        "{text}"
    );

    // Engine requests: the policy first, then the engine, which does not run.
    assert_eq!(
        client.agent(
            wire::ENGINE,
            serde_json::json!({ "request": { "cmd": "set_capture", "enabled": true } })
        ),
        Err("set_capture is not available to AI tools.".to_string())
    );
    assert_eq!(
        client.agent(
            wire::ENGINE,
            serde_json::json!({ "request": { "cmd": "traffic" } })
        ),
        Err(client_mcp::NOT_CONNECTED.to_string())
    );
    // A filter on content needs the content level that shows it, whoever asks: the level here is `headers`.
    assert_eq!(
        client.agent(
            wire::ENGINE,
            serde_json::json!({ "request": { "cmd": "capture_requests", "filter": "body:a" } })
        ),
        Err("A body: filter is not available to AI tools.".to_string())
    );
    assert_eq!(
        client.agent_access_log().last().map(|entry| entry.outcome),
        Some(agent::Outcome::Refused)
    );
    assert_eq!(
        client.agent(
            wire::ENGINE,
            serde_json::json!({ "request": { "cmd": "capture_requests", "filter": "header:a" } })
        ),
        Err(client_mcp::NOT_CONNECTED.to_string())
    );
    // A window's command is not a request of an AI tool, whatever it is called.
    for call in [
        "set_agent_access",
        "agent.set_agent_access",
        "connect",
        "agent.",
    ] {
        assert!(client.agent(call, serde_json::json!({})).is_err(), "{call}");
    }
    let lines = client
        .agent(wire::LOGS, serde_json::json!({ "limit": 1 }))
        .unwrap();
    assert!(lines.as_array().is_some_and(|lines| lines.len() <= 1));

    // The settings are kept across runs.
    drop(client);
    let reopened = open();
    assert_eq!(
        reopened.agent(wire::ACCESS, serde_json::json!({})).unwrap(),
        set
    );
    drop(reopened);
    let _ = fs::remove_dir_all(dir);
}

/// The command-line tool (docs/macos-cli.md): only its own eight requests, answered as the macOS app answers,
/// whatever the user allowed AI tools; nodes without their addresses; a missing node is a data error.
#[test]
fn the_command_line_tool_asks_only_its_own_requests() {
    use client_cli::wire;

    let dir = scratch("cli");
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    let answer = |call: &str, args: Value| -> wire::ControlResponse {
        serde_json::from_value(client.cli(call, args).unwrap()).unwrap()
    };

    // Nothing imported yet: the state says so, and what needs a node cannot be done.
    let status = answer(wire::STATUS, serde_json::json!({}));
    assert!(status.ok);
    let status = status.status.unwrap();
    assert_eq!(status.connection, "unconfigured");
    assert_eq!(status.mode, "rule");
    let connect = answer(wire::CONNECT, serde_json::json!({}));
    assert!(!connect.ok);
    assert_eq!(connect.error, Some(wire::ErrorCode::Unavailable));
    assert_eq!(
        answer(wire::TEST, serde_json::json!({})).error,
        Some(wire::ErrorCode::Unavailable)
    );
    assert_eq!(
        answer(wire::NODES, serde_json::json!({})).groups,
        Some(Vec::new())
    );

    // An import as text; a link is read as node text too. Nothing about it comes back.
    let imported = answer(wire::IMPORT, serde_json::json!({ "text": LINK }));
    assert!(imported.ok, "{imported:?}");
    assert_eq!(imported.code.as_deref(), Some("imported"));
    assert_eq!(
        answer(wire::IMPORT, serde_json::json!({ "text": "   " })).error,
        Some(wire::ErrorCode::Usage)
    );
    assert_eq!(
        answer(
            wire::IMPORT,
            serde_json::json!({ "text": "not a node\nat all" })
        )
        .error,
        Some(wire::ErrorCode::InvalidData)
    );

    let nodes = answer(wire::NODES, serde_json::json!({}));
    let text = serde_json::to_string(&nodes).unwrap();
    assert!(
        !text.contains("82.47.34.99") && !text.contains("YWVz"),
        "{text}"
    );
    let groups = nodes.groups.unwrap();
    assert_eq!(groups.len(), 1);
    assert!(groups[0].active);
    assert_eq!(groups[0].nodes[0].name, "HK");
    assert_eq!(groups[0].nodes[0].protocol, "shadowsocks");
    assert!(groups[0].nodes[0].selected);

    // A node or a subscription that is not there is a data error; a node is found by name or by id.
    let missing = answer(wire::SELECT, serde_json::json!({ "node": "nope" }));
    assert_eq!(missing.error, Some(wire::ErrorCode::NotFound));
    assert_eq!(
        answer(wire::NODES, serde_json::json!({ "group": "nope" })).error,
        Some(wire::ErrorCode::NotFound)
    );
    let selected = answer(wire::SELECT, serde_json::json!({ "node": "HK" }));
    assert!(selected.ok, "{selected:?}");
    assert_eq!(selected.code.as_deref(), Some("selected"));
    let by_id = answer(
        wire::SELECT,
        serde_json::json!({ "node": groups[0].nodes[0].id, "group": groups[0].id }),
    );
    assert!(by_id.ok, "{by_id:?}");

    // The mode: read, switch, and one that does not exist.
    let mode = answer(wire::MODE, serde_json::json!({ "mode": "global" }));
    assert!(mode.ok);
    assert_eq!(mode.status.unwrap().mode, "global");
    assert_eq!(
        answer(wire::MODE, serde_json::json!({}))
            .status
            .unwrap()
            .mode,
        "global"
    );
    assert_eq!(
        answer(wire::MODE, serde_json::json!({ "mode": "fast" })).error,
        Some(wire::ErrorCode::Usage)
    );
    // Arguments that are not the request's are a usage error, not a crash.
    assert_eq!(
        answer(wire::SELECT, serde_json::json!({ "node": 7 })).error,
        Some(wire::ErrorCode::Usage)
    );

    // Nothing outside the eight: no window command, no AI tool request, no setting.
    for call in [
        "set_agent_access",
        "set_routing_mode",
        "set_tun_mode",
        "runtime_control",
        "node_share_link",
        "export_diagnostics",
        "app_logs",
        "connect",
        "agent.status",
        "agent.engine",
        "cli",
        "cli.",
        "cli.set_mode",
        "session.confirm_action",
    ] {
        assert!(client.cli(call, serde_json::json!({})).is_err(), "{call}");
    }
    // It does not depend on, or change, what AI tools may read.
    assert_eq!(
        client.agent("agent.status", serde_json::json!({})),
        Err(client_mcp::ACCESS_OFF.to_string())
    );
    drop(client);
    let _ = fs::remove_dir_all(dir);
}

/// A window that answers each confirmation with the next of `answers` (`None`: no window to ask).
struct Confirming {
    answers: Mutex<std::collections::VecDeque<Option<client_mcp::agent::Confirmation>>>,
    asked: Mutex<Vec<client_mcp::Action>>,
}

impl Platform for Confirming {
    fn confirm_action(
        &self,
        action: &client_mcp::Action,
    ) -> Result<client_mcp::agent::Confirmation, String> {
        lock(&self.asked).push(action.clone());
        lock(&self.answers)
            .pop_front()
            .flatten()
            .ok_or_else(|| "no window".to_string())
    }
}

/// AI tools' actions (docs/mcp-desktop.md §6): only with the switch for actions, only once a window asked the
/// user, never without a window, and of the kinds the user allowed for 15 minutes without asking again.
#[test]
fn ai_tools_act_only_with_the_users_confirmation() {
    use client_mcp::agent::{self as wire, Answer, Confirmation};
    use client_mcp::Action;

    let dir = scratch("agent-act");
    let window = Arc::new(Confirming {
        answers: Mutex::new(std::collections::VecDeque::new()),
        asked: Mutex::new(Vec::new()),
    });
    let client = Client::open(
        Config {
            dir: dir.clone(),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        window.clone(),
    );
    client
        .invoke(
            "import_subscription_text",
            serde_json::json!({ "name": "Home", "content": LINK }),
        )
        .unwrap();
    let act = |action: serde_json::Value| {
        client.agent(wire::ACT, serde_json::json!({ "action": action }))
    };
    let answer = |answer: Option<(Answer, bool)>| {
        lock(&window.answers)
            .push_back(answer.map(|(answer, for_kind)| Confirmation { answer, for_kind }));
    };
    let mode = || client.agent(wire::STATUS, serde_json::json!({})).unwrap()["mode"].clone();

    // Reading does not allow actions, and nothing reached the window.
    client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": true, "content": "summary" }),
        )
        .unwrap();
    assert_eq!(
        act(serde_json::json!({ "action": "set_mode", "mode": "global" })),
        Err(client_mcp::ACT_OFF.to_string())
    );
    let set = client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": true, "act": true, "content": "summary" }),
        )
        .unwrap();
    assert_eq!(set["act"], true);
    assert!(lock(&window.asked).is_empty());

    // No window, a refusal and no answer: nothing changes.
    answer(None);
    let refused = act(serde_json::json!({ "action": "set_mode", "mode": "global" })).unwrap_err();
    assert!(refused.contains("could not ask the user"), "{refused}");
    answer(Some((Answer::Denied, true)));
    assert_eq!(
        act(serde_json::json!({ "action": "set_mode", "mode": "global" })),
        Err(client_mcp::DENIED.to_string())
    );
    answer(Some((Answer::NoAnswer, false)));
    assert_eq!(
        act(serde_json::json!({ "action": "set_mode", "mode": "global" })),
        Err(client_mcp::NO_ANSWER.to_string())
    );
    assert_eq!(mode(), "rule");

    // Allowed for 15 minutes: the next action of that kind is not asked about, another kind is.
    answer(Some((Answer::Allowed, true)));
    assert_eq!(
        act(serde_json::json!({ "action": "set_mode", "mode": "global" })),
        Ok(serde_json::json!({}))
    );
    assert_eq!(mode(), "global");
    let asked = lock(&window.asked).len();
    act(serde_json::json!({ "action": "set_mode", "mode": "direct" })).unwrap();
    assert_eq!(mode(), "direct");
    assert_eq!(lock(&window.asked).len(), asked, "granted, not asked");
    answer(Some((Answer::Allowed, false)));
    act(serde_json::json!({ "action": "select_node", "node": "HK", "group": "Home" })).unwrap();
    assert_eq!(
        lock(&window.asked).last(),
        Some(&Action::SelectNode {
            node: "HK".to_string(),
            group: Some("Home".to_string())
        })
    );

    // A node that does not exist and what needs the engine are refused before the user is asked; nonsense
    // is refused too.
    let asked = lock(&window.asked).len();
    let missing = act(serde_json::json!({ "action": "select_node", "node": "JP" })).unwrap_err();
    assert!(missing.contains("No node is named"), "{missing}");
    assert_eq!(
        act(serde_json::json!({ "action": "close_connection", "id": 1 })),
        Err(client_mcp::NOT_CONNECTED.to_string())
    );
    assert!(act(serde_json::json!({ "action": "import_subscription", "url": "x" })).is_err());
    assert!(act(serde_json::json!({ "action": "select_node", "node": " " })).is_err());
    assert_eq!(lock(&window.asked).len(), asked);

    // Turning reading off turns actions off and ends the grants; reading on again keeps actions off.
    client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": false, "content": "summary" }),
        )
        .unwrap();
    let access = client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": true, "content": "summary" }),
        )
        .unwrap();
    assert_eq!(access["act"], false);
    client
        .invoke(
            "set_agent_access",
            serde_json::json!({ "read": true, "act": true, "content": "summary" }),
        )
        .unwrap();
    answer(Some((Answer::Denied, false)));
    assert_eq!(
        act(serde_json::json!({ "action": "set_mode", "mode": "rule" })),
        Err(client_mcp::DENIED.to_string()),
        "the grant ended with the switch"
    );

    // The access log: each request and what came of it, the newest last, at most 200.
    let log = client.invoke("agent_access_log", Value::Null).unwrap();
    let entries = log.as_array().unwrap();
    let outcomes: Vec<(&str, &str)> = entries
        .iter()
        .map(|entry| {
            (
                entry["call"].as_str().unwrap(),
                entry["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(outcomes.contains(&("set_mode", "granted")), "{outcomes:?}");
    assert!(
        outcomes.contains(&("set_mode", "no_answer")),
        "{outcomes:?}"
    );
    assert!(
        outcomes.contains(&("select_node", "allowed")),
        "{outcomes:?}"
    );
    assert_eq!(outcomes.last(), Some(&("set_mode", "denied")));
    for _ in 0..250 {
        let _ = client.agent(wire::STATUS, serde_json::json!({}));
    }
    let log = client.invoke("agent_access_log", Value::Null).unwrap();
    assert_eq!(log.as_array().unwrap().len(), agent::ACCESS_LOG_LIMIT);
    client
        .invoke("clear_agent_access_log", Value::Null)
        .unwrap();
    assert_eq!(
        client.invoke("agent_access_log", Value::Null).unwrap(),
        serde_json::json!([])
    );
    drop(client);
    let _ = fs::remove_dir_all(dir);
}

/// A loopback HTTP server for subscription downloads; what it answers is set through the returned mode
/// (0: [`LINK`] with a length, 1: one byte over the limit without a length, 2: a `Content-Length` over the limit,
/// 3: exactly the limit without a length).
fn subscription_server() -> (String, Arc<std::sync::atomic::AtomicU8>) {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::Ordering;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/sub?token=s3cret-token",
        listener.local_addr().unwrap()
    );
    let mode = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let serving = mode.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 0) && line != "\r\n" {
                line.clear();
            }
            let limit = usize::try_from(MAX_SUBSCRIPTION_FILE_BYTES).unwrap();
            let _ = match serving.load(Ordering::SeqCst) {
                0 => write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{LINK}",
                    LINK.len()
                ),
                1 | 3 => {
                    let size = if serving.load(Ordering::SeqCst) == 1 {
                        limit + 1
                    } else {
                        limit
                    };
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                    let chunk = vec![b'#'; 64 * 1024];
                    let mut left = size;
                    while left > 0 {
                        let take = left.min(chunk.len());
                        if stream.write_all(&chunk[..take]).is_err() {
                            break;
                        }
                        left -= take;
                    }
                    Ok(())
                }
                _ => write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{LINK}",
                    MAX_SUBSCRIPTION_FILE_BYTES * 4
                ),
            };
            // Close gracefully on every platform: closing a socket with unread received bytes or a pending
            // send buffer makes Windows send RST, which discards body bytes the client has not read yet.
            // So send FIN first, then wait for the client to finish and close its side.
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let mut sink = [0u8; 4096];
            while std::io::Read::read(&mut stream, &mut sink).is_ok_and(|read| read > 0) {}
        }
    });
    (url, mode)
}

/// Audit 2026-11-25 NET-02: a download is read at most 16 MiB, with or without a `Content-Length`; a larger
/// answer fails the manual and the scheduled update without the URL in the error, and the last good
/// subscription stays.
#[test]
fn subscription_downloads_are_bounded_and_keep_the_last_good_one() {
    use std::sync::atomic::Ordering;

    let (url, mode) = subscription_server();
    // The boundary: exactly the limit, without a length, is downloaded whole.
    mode.store(3, Ordering::SeqCst);
    let (body, _) = fetch(&url, false).unwrap();
    assert_eq!(body.len() as u64, MAX_SUBSCRIPTION_FILE_BYTES);

    let dir = scratch("download-limit");
    let client = Client::open(
        Config {
            dir: dir.join("data"),
            executable: dir.join("anixops-net"),
            shared_service: false,
        },
        Arc::new(NoPlatform),
    );
    mode.store(0, Ordering::SeqCst);
    client
        .invoke(
            "import_subscription",
            serde_json::json!({ "location": url }),
        )
        .unwrap();
    let nodes = |client: &Client| client.backend().nodes().len();
    assert_eq!(nodes(&client), 1);

    for oversized in [1, 2] {
        mode.store(oversized, Ordering::SeqCst);
        // Manual update.
        let error = client
            .invoke("update_subscription", Value::Null)
            .unwrap_err();
        assert!(error.contains("larger than 16 MiB"), "{error}");
        assert!(
            !error.contains("s3cret") && !error.contains("127.0.0.1"),
            "{error}"
        );
        // The scheduled update takes the same download and the same refusal.
        let (id, location) = client.backend().refreshable_location().unwrap();
        let fetched = fetch(&location, false).map(|(content, _)| content);
        let error = fetched.clone().unwrap_err();
        assert!(error.contains("larger than 16 MiB"), "{error}");
        assert!(!error.contains("s3cret"), "{error}");
        assert!(client.backend().finish_refresh(&id, fetched).is_err());
        assert_eq!(nodes(&client), 1, "the last good subscription stays");
    }
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

/// A core in a system service reads no path a window names, as SYSTEM or root (client-core-ipc-02): the
/// window sends the file's content instead.
#[test]
fn a_shared_service_opens_no_path_a_window_names() {
    let dir = scratch("shared");
    let file = dir.join("nodes.txt");
    fs::write(&file, LINK).unwrap();
    let client = Client::open(
        Config {
            dir: dir.join("data"),
            executable: dir.join("anixops-net"),
            shared_service: true,
        },
        Arc::new(NoPlatform),
    );
    let import = |location: &str| {
        client.invoke(
            "import_subscription",
            serde_json::json!({ "location": location }),
        )
    };
    // A file that exists and one that does not get the same answer: nothing is learnt about either.
    let readable = import(&file.display().to_string()).unwrap_err();
    let missing = import(&dir.join("missing.txt").display().to_string()).unwrap_err();
    assert_eq!(readable, NO_PATHS_IN_SERVICE);
    assert_eq!(missing, NO_PATHS_IN_SERVICE);
    assert_eq!(
        import("\\\\host\\share\\x.yaml").unwrap_err(),
        NO_PATHS_IN_SERVICE
    );
    assert_eq!(import("~/nodes.txt").unwrap_err(), NO_PATHS_IN_SERVICE);
    assert!(client.backend().subscriptions().is_empty());
    // Pasted share links still work.
    import(LINK).unwrap();
    assert_eq!(client.backend().subscriptions().len(), 1);

    // The window read the file as the user: its name labels the source, which cannot be updated.
    client
        .invoke(
            "import_subscription_text",
            serde_json::json!({ "name": "/home/someone/nodes.txt", "content": LINK.replace("#HK", "#JP") }),
        )
        .unwrap();
    let subscriptions = client.backend().subscriptions();
    let from_file = subscriptions
        .iter()
        .find(|subscription| subscription.location == "nodes.txt")
        .expect("the file's source");
    assert!(!from_file.refreshable);
    let oversized = "x".repeat(usize::try_from(MAX_SUBSCRIPTION_FILE_BYTES).unwrap() + 1);
    assert!(client
        .invoke(
            "import_subscription_text",
            serde_json::json!({ "name": "big.txt", "content": oversized }),
        )
        .unwrap_err()
        .contains("larger than"));
    client.shutdown();
    let _ = fs::remove_dir_all(dir);
}

#[cfg(not(target_os = "android"))]
#[test]
fn trusting_the_root_is_coded_unless_a_store_left_a_note() {
    let both = trust::Outcome {
        browsers: 2,
        system: true,
        notes: Vec::new(),
    };
    let result = trust_result(&both, false);
    assert_eq!(result.code, Some("root.trusted_browsers_system"));
    assert_eq!(result.params.get("count").map(String::as_str), Some("2"));
    assert_eq!(
        trust_result(&trust::Outcome::default(), true).code,
        Some("root.removed_nowhere")
    );
    let noted = trust::Outcome {
        notes: vec!["certutil is not installed".to_string()],
        ..both
    };
    assert_eq!(trust_result(&noted, false).code, None);
}

#[test]
fn a_file_label_never_reads_as_a_link() {
    assert_eq!(file_label("C:\\Users\\a\\nodes.yaml"), "nodes.yaml");
    assert_eq!(file_label("/home/a/nodes.yaml"), "nodes.yaml");
    assert_eq!(file_label("https://panel.example/s"), "s");
    assert_eq!(file_label("https://"), "subscription file");
    assert_eq!(file_label("  "), "subscription file");
    assert_eq!(file_label(PASTED_LOCATION), "subscription file");
}

/// In the user's own process a path is still read, but only a regular file and not without limit.
#[test]
fn only_regular_files_of_a_sane_size_are_read() {
    let dir = scratch("files");
    let file = dir.join("nodes.txt");
    fs::write(&file, LINK).unwrap();
    let (content, _) = fetch(&file.display().to_string(), true).unwrap();
    assert_eq!(content, LINK);
    // The same path is refused when files are not read, before the disk is touched.
    assert_eq!(
        fetch(&file.display().to_string(), false).unwrap_err(),
        NO_PATHS_IN_SERVICE
    );
    // A folder is not a file.
    assert!(fetch(&dir.display().to_string(), true)
        .unwrap_err()
        .contains("is not a file"));
    // A device would never end.
    #[cfg(unix)]
    assert!(fetch("/dev/zero", true)
        .unwrap_err()
        .contains("is not a file"));
    // A file past the limit is refused; a sparse one costs no disk.
    let big = dir.join("big.txt");
    fs::File::create(&big)
        .unwrap()
        .set_len(MAX_SUBSCRIPTION_FILE_BYTES + 1)
        .unwrap();
    assert!(fetch(&big.display().to_string(), true)
        .unwrap_err()
        .contains("larger than"));
    let _ = fs::remove_dir_all(dir);
}
