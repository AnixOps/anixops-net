use super::*;

/// One interface command: the client and the command's argument object in, the answer out.
pub(super) type Handler = fn(&Client, Value) -> Result<Value, String>;

/// The handler of the interface command `name`, `None` when this backend has no such command.
pub(super) fn handler(name: &str) -> Option<Handler> {
    let handler: Handler = match name {
        "runtime_snapshot" => |client, _| {
            let _settled = lock(&client.tun_switch);
            json(client.backend().snapshot())
        },
        "list_nodes" => |client, _| json(client.backend().nodes()),
        // The kernel's probe blocks for up to a second, so neither the backend nor the switch lock is held
        // across it: every other command goes on answering.
        "path_latency" => |client, _| {
            let (engine, node, direct) = {
                let _settled = lock(&client.tun_switch);
                client.backend().path_probe()
            };
            let answer = engine
                .and_then(|engine| engine.path_latency())
                .unwrap_or(Value::Null);
            let delay = node.and_then(|id| lock(&client.delays).get(&id).copied().flatten());
            Ok(client_view::path_latency::path_latency(
                &answer, delay, direct,
            ))
        },
        // The overview page in one answer, read under one lock so that its parts agree: the state, the node
        // in use, and the engine's counters while it runs. What they mean is `client-view`'s to say.
        "overview" => |client, _| {
            // Not while a TUN mode switch has the engine stopped between its two halves.
            let _settled = lock(&client.tun_switch);
            let backend = client.backend();
            let snapshot = json(backend.snapshot())?;
            let chosen = snapshot.get("selectedNode").and_then(Value::as_str);
            // The list can be thousands long; the page needs the node in use, which is one of these.
            let nodes = backend
                .nodes()
                .into_iter()
                .filter(|node| node.selected || chosen == Some(node.id.as_str()))
                .map(json)
                .collect::<Result<Vec<Value>, String>>()?;
            let traffic = if client_view::overview::state(&snapshot) == "connected" {
                backend
                    .runtime_control(&serde_json::json!({ "cmd": "traffic" }))
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            Ok(client_view::overview::overview(&snapshot, &nodes, &traffic))
        },
        // The proxies page in one answer: the nodes `query` leaves, split by subscription, each with what
        // its last delay test said.
        "proxies" => |client, args| {
            let query = query(args)?;
            let nodes = client.node_rows()?;
            Ok(client_view::proxies::proxies(
                &nodes,
                &client.known_delays(),
                &query,
            ))
        },
        // Tests the delay of the nodes the proxies page shows for `query` and remembers what each said.
        "test_proxies" => |client, args| {
            let query = query(args)?;
            let ids = client_view::proxies::shown_ids(&client.node_rows()?, &query);
            let nodes = client.backend().delay_nodes(&ids);
            let results = node_delays(engine::node_delays(&nodes, DELAY_URL));
            client.remember_delays(&results);
            let answered = results
                .iter()
                .filter(|result| result.delay_ms.is_some())
                .count();
            Ok(serde_json::json!({ "tested": results.len(), "answered": answered }))
        },
        // The subscriptions as the proxies page lists them: what each one's row says.
        "subscriptions" => |client, _| {
            let subscriptions: Vec<Value> = client
                .backend()
                .subscriptions()
                .into_iter()
                .map(json)
                .collect::<Result<_, _>>()?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            Ok(client_view::subscriptions::subscriptions(
                &subscriptions,
                now,
            ))
        },
        // The policy groups as the proxies page lists them: what each one's row says and offers.
        "groups" => |client, _| {
            let groups: Vec<Value> = client
                .backend()
                .groups()
                .into_iter()
                .map(json)
                .collect::<Result<_, _>>()?;
            Ok(client_view::groups::groups(&groups))
        },
        // The open connections as the overview page lists them, the newest first, searched or not; nothing
        // while the engine is not running.
        "connections" => |client, args| {
            let query = query(args)?;
            let nodes = client.node_rows()?;
            let list = client.backend().connections();
            Ok(client_view::connections::connections(&list, &nodes, &query))
        },
        "close_connection" => |client, args| {
            let ConnectionId { id } = parse(args)?;
            client
                .backend()
                .runtime_control(&serde_json::json!({ "cmd": "close_connection", "id": id }))
        },
        "close_connections" => |client, _| {
            client
                .backend()
                .runtime_control(&serde_json::json!({ "cmd": "close_all" }))
        },
        "list_native_groups" => |client, _| json(client.backend().groups()),
        "list_subscriptions" => |client, _| json(client.backend().subscriptions()),
        "connect" | "restart_service" => |client, _| json(client.connect_through_tunnel()?),
        "disconnect" => |client, _| {
            client.gateway_off();
            let result = client.backend().disconnect();
            client.close_tunnel();
            json(result?)
        },
        "validate_configuration" | "check_profile_runtime" => {
            |client, _| json(client.backend().validate()?)
        }
        "switch_node" => |client, args| {
            let NodeId { node_id } = parse(args)?;
            json(client.backend().switch_node(&node_id)?)
        },
        "select_native_group_outbound" => |client, args| {
            let GroupOutbound {
                group_tag,
                outbound_tag,
            } = parse(args)?;
            json(
                client
                    .backend()
                    .select_group_member(&group_tag, &outbound_tag)?,
            )
        },
        "runtime_control" => |client, args| {
            let Request { request } = parse(args)?;
            // Only the backend names where sessions go and the key that seals them (`capture_session`).
            if !desktop_mitm::sessions::window_may_send(&request) {
                return Err(
                    "runtime control command \"set_capture_storage\" is not available".to_string(),
                );
            }
            client.runtime_control(&request)
        },
        "mesh_status_with_capabilities" => {
            |client, _| json(client.backend().mesh_status_with_capabilities()?)
        }
        // The phone capture share: bound to the LAN only while on, always with the kept credentials
        // (`desktop_mitm::phone`), and counted as on only when the engine says it runs.
        "lan_share" => |client, _| json(client.lan_share()?),
        "start_lan_share" => |client, args| {
            let LanSharePort { port } = parse(args)?;
            json(client.start_lan_share(port)?)
        },
        "stop_lan_share" => |client, _| json(client.stop_lan_share()?),
        "lan_share_auth" => |client, _| json(client.lan_share_auth()?),
        "regenerate_lan_share_auth" => |client, _| json(client.change_lan_share_auth(None)?),
        "set_lan_share_auth_required" => |client, args| {
            let Required { required } = parse(args)?;
            json(client.change_lan_share_auth(Some(required))?)
        },
        "export_capture" => |client, args| {
            let ExportCapture {
                format,
                id,
                options,
            } = parse(args)?;
            json(client.export_capture(&format, id, options.unwrap_or_default())?)
        },
        "decode_body" => |_, args| {
            let DecodeBody { request } = parse(args)?;
            desktop_mitm::capture::decode_body(&request)
        },
        "save_body" => |client, args| {
            let Body { file } = parse(args)?;
            json(client.save_body(&file)?)
        },
        "open_body" => |_, args| {
            let Body { file } = parse(args)?;
            let path = desktop_mitm::capture::open_body(&file)?;
            json(SavedFile {
                location: path.display().to_string(),
            })
        },
        "capture_session" => |client, args| {
            let CaptureSession { action } = parse(args)?;
            client.capture_session(action)
        },
        "replay_request" => |client, args| {
            let Replay { request } = parse(args)?;
            let target = client.backend().replay_target()?;
            json(desktop_mitm::replay::send(&target, &request)?)
        },
        "list_debug_mappings" => |client, _| {
            let directory = client.backend().plugins_dir();
            json(mappings::list(&directory)?)
        },
        "save_debug_mapping" => |client, args| {
            let Mapping { entry } = parse(args)?;
            json(client.change_plugins(move |directory| {
                let saved = mappings::save(directory, entry)?;
                Ok(OperationResult::coded(
                    "mapping.saved",
                    format!("Mapping saved: {}", saved.pattern),
                )
                .with("pattern", &saved.pattern))
            })?)
        },
        "remove_debug_mapping" => |client, args| {
            let Id { id } = parse(args)?;
            json(client.change_plugins(move |directory| {
                mappings::remove(directory, &id)?;
                Ok(OperationResult::coded("mapping.removed", "Mapping removed"))
            })?)
        },
        // The patterns decrypted (the list's lines that are on, not exclusions), for the request list.
        "list_decrypt_hosts" => |client, _| {
            let directory = client.backend().plugins_dir();
            json(mappings::load(&directory)?.decrypted())
        },
        // The whole decryption list: `{pattern, exclude, enabled}` per line, in the order added.
        "list_decrypt_domains" => |client, _| {
            let directory = client.backend().plugins_dir();
            json(mappings::load(&directory)?.domains)
        },
        "add_decrypt_host" => |client, args| {
            let Host { host, exclude } = parse(args)?;
            json(client.change_plugins(move |directory| {
                mappings::add_host(directory, &host, exclude)?;
                let name = host.trim().trim_start_matches(['-', '!']);
                let result = if exclude || name.len() < host.trim().len() {
                    OperationResult::coded("decrypt.excluding", format!("Excluding {name}"))
                } else {
                    OperationResult::coded("decrypt.decrypting", format!("Decrypting {name}"))
                };
                Ok(result.with("host", name))
            })?)
        },
        "edit_decrypt_host" => |client, args| {
            let EditHost {
                pattern,
                host,
                exclude,
            } = parse(args)?;
            json(client.change_plugins(move |directory| {
                mappings::edit_host(directory, &pattern, &host, exclude)?;
                Ok(
                    OperationResult::coded("decrypt.saved", format!("Saved {host}"))
                        .with("host", &host),
                )
            })?)
        },
        "set_decrypt_host_enabled" => |client, args| {
            let HostEnabled { pattern, enabled } = parse(args)?;
            json(client.change_plugins(move |directory| {
                mappings::set_host_enabled(directory, &pattern, enabled)?;
                let result = if enabled {
                    OperationResult::coded("decrypt.on", format!("Turned on {pattern}"))
                } else {
                    OperationResult::coded("decrypt.paused", format!("Paused {pattern}"))
                };
                Ok(result.with("pattern", &pattern))
            })?)
        },
        "remove_decrypt_host" => |client, args| {
            let Host { host, .. } = parse(args)?;
            json(client.change_plugins(move |directory| {
                mappings::remove_host(directory, &host)?;
                Ok(
                    OperationResult::coded("decrypt.removed", format!("Removed {host}"))
                        .with("host", &host),
                )
            })?)
        },
        // What decryption did per domain since the engine started (`mitm_hosts`): decrypted and failed
        // connections and why; `enabled: false` with no hosts while nothing runs.
        "mitm_hosts" => |client, _| Ok(client.backend().mitm_hosts(false)),
        "clear_mitm_hosts" => |client, _| Ok(client.backend().mitm_hosts(true)),
        "test_node_delay" => |client, args| {
            let NodeDelayArgs { node_id, url } = parse(args)?;
            let (nodes, id, name) = client
                .backend()
                .delay_target(&node_id)
                .ok_or_else(crate::backend::node_missing)?;
            let delay = engine::node_delay(&nodes, &id, &url);
            // The proxies page shows what the last test of this node said.
            client.remember_delays(&node_delays(vec![(id.clone(), delay.clone())]));
            let delay = delay?;
            json(
                OperationResult::coded("delay.node", format!("{name}: {}", format_delay(delay)))
                    .with("node", &name)
                    .with("delay", format_delay(delay)),
            )
        },
        // Node checkup (节点体检): latency rounds and an optional download through one node. The
        // options are the kernel's `CheckupOptions`; unknown fields are rejected. The answer carries the
        // report and the rows every window shows (`client_view::checkup`).
        "node_checkup" => |client, args| {
            let NodeCheckupArgs { node_id, options } = parse(args)?;
            let (nodes, id, name) = client
                .backend()
                .delay_target(&node_id)
                .ok_or_else(crate::backend::node_missing)?;
            let report = engine::node_checkup(&nodes, &id, &options)?;
            let mut answer = json(NodeCheckup { name, report })?;
            let mut shown = client_view::checkup::checkup(&answer);
            answer["sections"] = shown["sections"].take();
            Ok(answer)
        },
        "test_node_delays" => |client, args| {
            let NodeDelaysArgs { node_ids, url } = parse(args)?;
            let nodes = client.backend().delay_nodes(&node_ids);
            let results = node_delays(engine::node_delays(&nodes, &url));
            client.remember_delays(&results);
            json(results)
        },
        "network_probe" => |client, args| {
            let Connected { connected } = parse(args)?;
            json(client.network_probe(connected))
        },
        "node_share_link" => |client, args| {
            let NodeId { node_id } = parse(args)?;
            json(client.backend().share_link(&node_id)?)
        },
        "traffic_stats" => |client, args| {
            let Clear { clear } = parse(args)?;
            json(client.backend().traffic_stats(clear))
        },
        "app_logs" => |client, args| {
            let Clear { clear } = parse(args)?;
            json(client.backend().logs(clear)?)
        },
        "notification_settings" => |client, args| {
            let Notifications { update, language } = parse(args)?;
            json(client.backend().notification_settings(update, &language)?)
        },
        "traffic_redirects" => |client, _| json(client.backend().traffic_redirects()),
        "plugin_redirects" => |client, _| json(client.backend().plugin_redirects()),
        "capture_limit" => |client, _| json(client.backend().capture_limit()),
        "set_capture_limit" => |client, args| {
            let CaptureLimit { bytes } = parse(args)?;
            json(client.set_capture_limit(bytes)?)
        },
        "routing_warnings" => |client, _| json(client.backend().routing_warnings()),
        "data_sources" => |client, _| json(client.backend().data_sources()),
        "save_data_source" => |client, args| {
            let DataSource { name, url } = parse(args)?;
            json(client.backend().save_data_source(&name, &url)?)
        },
        "remove_data_source" => |client, args| {
            let DataSourceName { name } = parse(args)?;
            json(client.backend().remove_data_source(&name)?)
        },
        // 组网 networks (`backend::mesh`): the saved ones without secrets, saving one with its secret, joining,
        // leaving and removing. They change a running engine at once and the saved profile for the next start.
        "mesh_network_form" => |client, args| {
            let MeshNetworkName { network } = parse(args)?;
            client.backend().mesh_network_form(&network)
        },
        "edit_mesh_network" => |client, args| {
            let answer = client.backend().edit_mesh_network(parse(args)?)?;
            // 与保存、加入、退出同一步：Android 的系统 VPN 等宿主也要在改动后对齐。
            if answer["ok"] == true && answer["unchanged"] != true {
                return Ok(client.mesh_changed(answer));
            }
            Ok(answer)
        },
        "mesh_networks" => |client, _| json(client.backend().mesh_networks()?),
        "save_mesh_network" => |client, args| {
            let MeshConfig { config } = parse(args)?;
            let answer = client.backend().save_mesh_network(config)?;
            Ok(client.mesh_changed(answer))
        },
        "set_mesh_joined" => |client, args| {
            let MeshJoined { network, joined } = parse(args)?;
            let answer = client.backend().set_mesh_joined(&network, joined)?;
            Ok(client.mesh_changed(answer))
        },
        // The native protocol switch of the managed networks (`backend::mesh::managed`). Apple keeps its own device
        // state, so its build does not answer these.
        #[cfg(not(target_vendor = "apple"))]
        "mesh_native" => |client, _| client.backend().mesh_native(),
        // The managed device (`backend::mesh::device`): joining with a one-time credential from the panel, leaving,
        // and starting over when the saved state cannot be used. The polling thread does the rest.
        #[cfg(not(target_vendor = "apple"))]
        "mesh_device" => |client, _| client.backend().mesh_device_status(),
        #[cfg(not(target_vendor = "apple"))]
        "mesh_device_enroll" => |client, args| {
            // The parser's message could quote the credential.
            let args: MeshEnroll =
                parse(args).map_err(|_| "invalid arguments: control, credential".to_string())?;
            client.mesh_device_command(|backend| {
                backend.enroll_mesh_device(&args.control, &args.credential, &args.latencies)
            })
        },
        #[cfg(not(target_vendor = "apple"))]
        "mesh_device_leave" => |client, _| client.mesh_device_command(Backend::leave_mesh_device),
        #[cfg(not(target_vendor = "apple"))]
        "mesh_device_reset" => |client, _| client.mesh_device_command(Backend::reset_mesh_device),
        #[cfg(not(target_vendor = "apple"))]
        "set_mesh_native" => |client, args| {
            let MeshNative { network, on } = parse(args)?;
            client.mesh_device_command(|backend| backend.set_mesh_native(&network, on))
        },
        "remove_mesh_network" => |client, args| {
            let MeshNetworkName { network } = parse(args)?;
            let answer = client.backend().remove_mesh_network(&network)?;
            Ok(client.mesh_changed(answer))
        },
        // The machines behind an advertised subnet (`subnet_scan`): scanned when the user asks, on a
        // thread of its own, so neither command waits for the scan. The backend is held only to read.
        "scan_subnet" => |client, args| {
            let Subnet { subnet } = parse(args)?;
            let dir = client.backend().data_dir();
            let backend = Arc::clone(&client.backend);
            // Asked again while the scan runs; the backend is let go between two questions.
            let status = move || {
                lock(&backend)
                    .runtime_control(&serde_json::json!({ "cmd": "mesh_status" }))
                    .unwrap_or(Value::Null)
            };
            client.scans.start(&dir, status, &subnet);
            Ok(serde_json::json!({ "ok": true }))
        },
        "subnet_devices" => |client, args| {
            let MeshSnapshot { status } = parse(args)?;
            let (named, dir) = {
                let backend = client.backend();
                (backend.devices(), backend.data_dir())
            };
            Ok(client.scans.answer(&dir, &status, &json(named)?))
        },
        "name_subnet_device" => |client, args| {
            let Device { address, name } = parse(args)?;
            client.backend().name_subnet_device(&address, &name)?;
            Ok(serde_json::json!({ "ok": true }))
        },
        "devices" => |client, _| json(client.backend().devices()),
        "save_device" => |client, args| {
            let Device { address, name } = parse(args)?;
            json(client.backend().save_device(&address, &name)?)
        },
        "remove_device" => |client, args| {
            let DeviceAddress { address } = parse(args)?;
            json(client.backend().remove_device(&address)?)
        },
        "add_traffic_redirect" => |client, args| {
            let RedirectDraft { draft, replacing } = parse(args)?;
            json(
                client
                    .backend()
                    .add_redirect(&draft, replacing.as_deref())?,
            )
        },
        "save_traffic_redirects" => |client, args| {
            let Redirects { entries } = parse(args)?;
            json(client.backend().save_redirects(entries)?)
        },
        "take_app_links" => |client, _| json(std::mem::take(&mut *lock(&client.links))),
        // The program the system starts for an `anixops://` link (it is not the window that is open) hands the links
        // over here; the window that is open reads them with `take_app_links`.
        "receive_app_links" => |client, args| {
            let Links { urls } = parse(args)?;
            Ok(serde_json::json!({ "accepted": client.receive_app_links(urls) }))
        },
        "on_demand_settings" => |client, args| {
            let OnDemandUpdate { update } = parse(args)?;
            json(client.backend().on_demand_settings(update)?)
        },
        "current_network" => |client, args| {
            let Ask { ask } = parse(args)?;
            json(
                client
                    .platform
                    .current_network(ask)
                    .map(|network| network.current())
                    .ok_or("this platform does not read the Wi-Fi network")?,
            )
        },
        // What the windows' node dialog shows: name, server and port, whether they can be changed or the
        // node removed, and the node as a share link and a QR code.
        "node_details" => |client, args| {
            let NodeId { node_id } = parse(args)?;
            json(client.backend().node_details(&node_id)?)
        },
        // Whether a name, server and port can be saved for a node, before `edit_node` is asked:
        // `{ "problem": null | "server.empty" | "server.invalid" | "port.invalid" }`.
        "check_node" => |_, args| {
            let CheckNode { name, server, port } = parse(args)?;
            let problem = match node_edits::check(&name, &server, &port) {
                Ok(_) => None,
                Err(node_edits::SERVER_EMPTY) => Some("server.empty"),
                Err(node_edits::SERVER_INVALID) => Some("server.invalid"),
                Err(_) => Some("port.invalid"),
            };
            Ok(serde_json::json!({ "problem": problem }))
        },
        "node_form" => |client, args| {
            let NodeId { node_id } = parse(args)?;
            json(client.backend().node_form(&node_id)?)
        },
        "edit_node" => |client, args| {
            let EditNode {
                node_id,
                name,
                server,
                port,
            } = parse(args)?;
            json(
                client
                    .backend()
                    .edit_node(&node_id, &name, &server, &port)?,
            )
        },
        "remove_node" => |client, args| {
            let NodeId { node_id } = parse(args)?;
            json(client.backend().remove_node(&node_id)?)
        },
        "select_fastest_node" => |client, _| json(client.select_fastest_node()?),
        "save_preferences" => |client, args| {
            let Preferences { preferences } = parse(args)?;
            json(client.backend().save_preferences(&preferences)?)
        },
        "create_diagnostics" => |client, _| json(client.create_diagnostics()?),
        "health_status" => |client, _| Ok(client.health.status()),
        "set_crash_reports" => |client, args| {
            let Enabled { enabled } = parse(args)?;
            json(client.set_crash_reports(enabled)?)
        },
        "set_metrics" => |client, args| {
            let Enabled { enabled } = parse(args)?;
            json(client.set_metrics(enabled)?)
        },
        "import_subscription" => |client, args| {
            let Location { location } = parse(args)?;
            json(client.import_subscription(&location)?)
        },
        // A subscription file the window read as the user, for a core that opens no path a window names.
        "import_subscription_text" => |client, args| {
            let SubscriptionText { name, content } = parse(args)?;
            json(client.import_subscription_text(&name, &content)?)
        },
        "update_subscription" => |client, _| {
            let (id, location) = client.backend().refreshable_location().ok_or_else(|| {
                refusal::coded(
                    NOT_UPDATABLE,
                    "the current subscription is not a link that can be updated",
                )
            })?;
            json(client.refresh_source(&id, &location)?)
        },
        "update_subscription_source" => |client, args| {
            let Id { id } = parse(args)?;
            let location = client.backend().source_location(&id).ok_or_else(|| {
                refusal::coded(
                    NOT_UPDATABLE,
                    "this subscription is not a link that can be updated",
                )
            })?;
            json(client.refresh_source(&id, &location)?)
        },
        "select_subscription" => |client, args| {
            let Id { id } = parse(args)?;
            json(client.backend().select_subscription(&id)?)
        },
        "remove_subscription" => |client, args| {
            let Id { id } = parse(args)?;
            json(client.backend().remove_subscription(&id)?)
        },
        "rename_subscription" => |client, args| {
            let Rename { id, name } = parse(args)?;
            json(client.backend().rename_subscription(&id, &name)?)
        },
        "set_subscription_interval" => |client, args| {
            let Interval { id, hours } = parse(args)?;
            json(client.backend().set_subscription_interval(&id, hours)?)
        },
        "restore_network_settings" => |client, _| json(client.restore_network_settings()?),
        "set_routing_mode" => |client, args| {
            let Mode { mode } = parse(args)?;
            let mode = RoutingMode::parse(&mode).ok_or("unknown routing mode")?;
            json(client.backend().set_routing_mode(mode)?)
        },
        "set_dns_preset" => |client, args| {
            let Preset { preset } = parse(args)?;
            let preset = DnsPreset::parse(&preset).ok_or("unknown DNS choice")?;
            json(client.backend().set_dns_preset(preset)?)
        },
        "set_tun_mode" => |client, args| {
            let Enabled { enabled } = parse(args)?;
            if !cfg!(any(target_os = "linux", windows)) {
                return Err(UNAVAILABLE.to_string());
            }
            json(client.set_tun_mode(enabled)?)
        },
        // What AI tools may read (设置 › 高级 › 外部工具访问): only a window reads and changes it here; an AI tool
        // reads it through `Client::agent`.
        "agent_access" => |client, _| json(client.backend().agent_access()),
        "agent_access_log" => |client, _| json(client.agent_access_log()),
        "clear_agent_access_log" => |client, _| {
            client.clear_agent_access_log();
            Ok(Value::Null)
        },
        "set_agent_access" => |client, args| {
            let AgentAccessArgs { read, act, content } = parse(args)?;
            let access = client.backend().set_agent_access(read, act, &content)?;
            if !access.act {
                client.end_agent_grants();
            }
            json(access)
        },
        // Gateway mode (设置 › 网络): other devices on the local network use this computer as their router. Never
        // saved; off after a disconnect.
        "gateway_status" => |client, _| client.gateway_status(),
        "set_gateway" => |client, args| {
            let Enabled { enabled } = parse(args)?;
            client.set_gateway(enabled)
        },
        // The manual check for a newer version (设置 › 通用 › 关于): one read of the download page's feed, sent only
        // when the user presses the button, nothing downloaded (docs/network-behavior.md "Windows 与 Linux 手动检查更新").
        "check_update" => |_, _| {
            if !cfg!(any(target_os = "linux", windows)) {
                return Err(UNAVAILABLE.to_string());
            }
            crate::update::check(env!("CARGO_PKG_VERSION"), &crate::update::fetch)
        },
        "set_block_quic" => |client, args| {
            let Enabled { enabled } = parse(args)?;
            json(client.backend().set_block_quic(enabled)?)
        },
        "set_direct_egress" => |client, args| {
            let Enabled { enabled } = parse(args)?;
            json(client.backend().set_direct_egress(enabled)?)
        },
        "my_rules" => |client, _| json(client.backend().my_rules()),
        "save_my_rules" => |client, args| {
            let RulesText { text, version } = parse(args)?;
            json(client.backend().edit_my_rules(&text, version.as_deref())?)
        },
        "custom_dns" => |client, _| json(client.backend().custom_dns()?),
        "save_custom_dns" => |client, args| {
            let DnsText { text } = parse(args)?;
            json(client.backend().save_custom_dns(&text)?)
        },
        "enable_https_mitm" => |client, _| json(client.enable_https_mitm()?),
        "disable_https_mitm" => |client, _| {
            // The root stays trusted, so turning decryption on again needs no new manual trust; the user
            // removes it with `remove_mitm_root_trust`.
            json(client.backend().set_https_decryption(false)?)
        },
        "mitm_root_status" => |client, _| json(client.mitm_root_status()?),
        "open_mitm_root" => |client, _| json(client.open_mitm_root()?),
        // Windows only (`WINDOWS_ONLY` answers the others); the current user's Root store, the app's root only.
        #[cfg(windows)]
        "install_certificate" => |client, _| json(client.install_certificate()?),
        #[cfg(windows)]
        "remove_certificate" => |client, args| {
            let Thumbprint { thumbprint } = parse(args)?;
            json(client.remove_certificate(&thumbprint)?)
        },
        "remove_mitm_root_trust" => |client, _| json(client.remove_mitm_root_trust()?),
        "list_mitm_plugins" => |client, _| {
            let directory = client.backend().plugins_dir();
            json(plugins::list(&directory)?)
        },
        "import_mitm_plugin" => |client, args| {
            let Url { url } = parse(args)?;
            let directory = client.backend().plugins_dir();
            let plugin = plugins::import(&directory, &url, plugins::download)?;
            json(client.plugin_imported(&plugin)?)
        },
        "import_mitm_plugin_text" => |client, args| {
            let PluginText { text, source } = parse(args)?;
            let directory = client.backend().plugins_dir();
            let plugin = plugins::import_text(&directory, &source, &text, plugins::download)?;
            json(client.plugin_imported(&plugin)?)
        },
        "mitm_plugin_details" => |client, args| {
            let Id { id } = parse(args)?;
            let directory = client.backend().plugins_dir();
            json(plugins::details(&directory, &id)?)
        },
        "set_mitm_plugin_enabled" => |client, args| {
            let PluginEnabled {
                id,
                enabled,
                approved_redirects,
            } = parse(args)?;
            json(client.change_plugins(move |directory| {
                // Approval first: a list that changed leaves the plugin as it was.
                if let Some(rules) = approved_redirects {
                    plugins::redirects::approve(directory, &id, &rules)?;
                }
                plugins::set_enabled(directory, &id, enabled)?;
                Ok(if enabled {
                    OperationResult::coded("plugins.enabled", "Plugin enabled")
                } else {
                    OperationResult::coded("plugins.disabled", "Plugin disabled")
                })
            })?)
        },
        "remove_mitm_plugin" => |client, args| {
            let Id { id } = parse(args)?;
            json(client.change_plugins(move |directory| {
                plugins::remove(directory, &id)?;
                Ok(OperationResult::coded("plugins.removed", "Plugin removed"))
            })?)
        },
        "phone_qr_code" => |_, args| {
            let Text { text } = parse(args)?;
            json(desktop_mitm::phone::qr_svg(&text)?)
        },
        "import_mitm_root" => |client, args| {
            let RootImport {
                certificate_pem,
                private_key_pem,
            } = parse(args)?;
            json(client.import_mitm_root(&certificate_pem, &private_key_pem)?)
        },
        "mitm_root_fingerprint" => |client, _| json(client.backend().mitm_root_fingerprint()),
        _ => return super::environments::handler(name).or_else(|| super::phone::handler(name)),
    };
    Some(handler)
}
