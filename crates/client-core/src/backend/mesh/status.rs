use super::*;

/// Removes the kernel 0.4 fields from a `mesh_status` answer (mesh-client.md, 发布闸门), so that the page reads as it
/// did on kernel 0.3: top-level `regions`, `links`, `regionRequests` and `externalBridge`; `self`'s `region`,
/// `regionBasis`, `regionState`, `regionRequest`, `regionSuggestion`, `backbone` and `hostMode`; each member's `region`,
/// `vms`, `externalBridge` and `bridgesExternal`; each subnet's `region`, `kind`, `hostGroup`, `bridge` and `name`.
pub fn strip_v04(status: &mut Value) {
    fn remove(value: &mut Value, names: &[&str]) {
        if let Some(object) = value.as_object_mut() {
            for name in names {
                object.remove(*name);
            }
        }
    }
    remove(
        status,
        &["regions", "links", "regionRequests", "externalBridge"],
    );
    if let Some(own) = status.get_mut("self") {
        remove(
            own,
            &[
                "region",
                "regionBasis",
                "regionState",
                "regionRequest",
                "regionSuggestion",
                "backbone",
                "hostMode",
            ],
        );
    }
    for (list, names) in [
        (
            "members",
            &["region", "vms", "externalBridge", "bridgesExternal"][..],
        ),
        (
            "subnets",
            &["region", "kind", "hostGroup", "bridge", "name"][..],
        ),
    ] {
        if let Some(items) = status.get_mut(list).and_then(Value::as_array_mut) {
            for item in items {
                remove(item, names);
            }
        }
    }
}

/// Adds `network.savedHere` to a `mesh_status` answer: whether the network the snapshot names is one of the saved
/// networks under `dir`. A network that runs but is not saved here came from the user's own profile (a
/// `{"type":"mesh"}` outbound); its configuration is the profile's, so a window shows its path settings read-only
/// (`view.mesh_paths`, `notSaved`). The saved file is left unmarked when it cannot be read: a window then offers the
/// edit and the write reports why it failed. The network's `canEdit` and `deviceManaged` are set with it ([`edit::mark`]).
pub fn mark_saved(dir: &Path, status: &mut Value) {
    let Some(id) = status["network"]["id"].as_str().map(str::to_owned) else {
        return;
    };
    let Ok(networks) = load(dir) else {
        return;
    };
    // Whether the network is saved is the shared rule (`view.mesh_mark_saved`); the file's content decides the rest.
    let names: Vec<&str> = networks.iter().map(|entry| entry.name.as_str()).collect();
    *status = client_view::mesh_direct::mark_saved(status, &names);
    let saved = networks.iter().find(|entry| entry.name == id);
    edit::mark(&mut status["network"], saved);
}

/// A `mesh_status` answer as a window may see it: without the 0.4 fields while [`V04_ENABLED`] is off.
pub fn gate_status(status: &mut Value) {
    if !V04_ENABLED {
        strip_v04(status);
    }
}

/// Whether this build runs mesh networks: [`ENABLED`], and its engine accepts a mesh-only profile. Known without an
/// engine running, so the 组网 entry shows while disconnected.
pub fn supported() -> bool {
    ENABLED && engine_runs_mesh()
}

fn engine_runs_mesh() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| runs_mesh(ENABLED))
}

/// Whether the engine builds a mesh-only profile with its gate `open` (a test's value; [`engine_runs_mesh`] passes the
/// release gate). The same answer the engine gives to `{"cmd":"capabilities"}`: its config builds with the mesh module
/// compiled in and `allow_mesh` true.
pub(super) fn runs_mesh(open: bool) -> bool {
    let probe = json!({
        "config_version": 1,
        "network": { "name": "probe", "secret": "probe", "kind": "managed", "secure_mode": true },
        "node": { "role": "access" },
        "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }],
    });
    let networks = [SavedNetwork {
        name: "probe".to_string(),
        joined: true,
        config: probe,
    }];
    only_profile(&outbounds(&networks)).is_some_and(|mut profile| {
        set_allow_mesh(&mut profile, open);
        engine_embedded::config::RuntimeConfig::from_json(profile.to_string().as_bytes()).is_ok()
    })
}

/// Whether this build's kernel takes a `legacy` network with no `node.address` (an automatic address). It asks the
/// kernel's own mesh configuration check, the one a network start runs when it builds the outbound, and starts
/// nothing. While that check refuses a blank address this is `false`, and a blank address stays `address_missing`.
pub fn auto_address_accepted() -> bool {
    static ACCEPTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ACCEPTED.get_or_init(|| kernel_accepts(None))
}

/// Whether the kernel's mesh configuration check passes a minimal `legacy` network with `address` (`None`: none).
pub(super) fn kernel_accepts(address: Option<&str>) -> bool {
    let mut node = json!({ "role": "access" });
    if let Some(address) = address {
        node["address"] = json!(address);
    }
    let probe = json!({
        "config_version": 1,
        "network": { "name": "probe", "secret": "probe", "kind": "legacy", "secure_mode": false },
        "node": node,
        "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }],
    });
    serde_json::from_value::<outbound_mesh::MeshConfig>(probe)
        .is_ok_and(|config| config.validate().is_ok())
}

/// Whether `config` has no `node.address` and is not asking for an automatic one. The kernel gives an automatic
/// address only to a `legacy` network ([`auto_address_accepted`]); a panel's `address_allocations` are display
/// evidence only and do not stand in for an address. Such a network never starts, whatever the engine says, so the
/// page names it at once (`address_missing`).
pub fn address_missing(config: &Value) -> bool {
    let blank = !config
        .get("node")
        .and_then(|node| node.get("address"))
        .and_then(Value::as_str)
        .is_some_and(|address| !address.trim().is_empty());
    blank && !(config["network"]["kind"] == "legacy" && auto_address_accepted())
}

/// The snapshot a window shows while no engine runs, on a build whose engine runs mesh networks: the joined
/// network, else the first saved one, without members; `{}` with none saved. As the Apple clients' (`MeshModel`).
/// A joined network whose configuration has no address is `failed` with `address_missing` ([`address_missing`]).
pub fn offline_status(networks: &[SavedNetwork]) -> Value {
    let Some(network) = networks
        .iter()
        .find(|network| network.joined)
        .or_else(|| networks.first())
    else {
        return json!({});
    };
    let security = summaries(std::slice::from_ref(network))
        .first()
        .map(|summary| summary.security);
    let mut status = json!({
        "network": {
            "id": network.name,
            "name": network.name,
            // Joined while the engine is down: the VPN is on its way up for it.
            "state": if network.joined { "joining" } else { "not_joined" },
            "security": security,
            // No engine is behind this snapshot: it is the saved record, not a live answer.
            "engineRunning": false,
        }
    });
    // A joined network without an address cannot start: say why instead of waiting for an engine that refuses it.
    if network.joined && address_missing(&network.config) {
        if let Some(shown) = status.get_mut("network").and_then(Value::as_object_mut) {
            shown.insert("state".into(), json!("failed"));
            shown.insert(
                "failure".into(),
                json!({ "code": "address_missing", "detail": null }),
            );
        }
    }
    status
}

/// The networks the running engine refused to join or save, by name, with the failure code the page shows
/// ([`refusal_code`]). Kept by the backend for as long as the cause stays: the engine itself reports such a network
/// as absent or still joining.
pub type Refused = std::collections::BTreeMap<String, String>;

/// The failure codes an engine answer may already carry that the page words itself.
const KNOWN_FAILURES: [&str; 9] = [
    edit::OWNER_CONFLICT,
    "address_missing",
    "config_rejected",
    "security_mismatch",
    "secret_mismatch",
    "handshake_refused",
    "port_in_use",
    "tun_in_use",
    "address_in_use",
];

/// The failure code for an engine `answer` that refused to join or save a network: a code the page words itself
/// stays, any other refusal is `config_rejected`. `None` for an answer that took effect, and for `unsupported` (the
/// engine has no mesh command, which says nothing about the network).
pub fn refusal_code(answer: &Value) -> Option<String> {
    if took_effect(answer) || answer.get("ok") != Some(&Value::Bool(false)) {
        return None;
    }
    let code = answer
        .get("error")
        .and_then(|error| error.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match code {
        "unsupported" => None,
        known if KNOWN_FAILURES.contains(&known) => Some(known.to_string()),
        _ => Some("config_rejected".to_string()),
    }
}

/// Puts the refusals in `refused` into a live `mesh_status` answer, so a network the engine refused stays `failed`
/// with its reason: the engine reports it as absent, `not_joined` or `joining`. A saved network without an address
/// says `address_missing`. The engine's own failure, and a network it runs (`joined`, `partial`), are kept; the
/// latter also ends the refusal. A status without a network shows the first failing saved one. As the Apple
/// clients' `TunnelMeshOutcome.merged`.
/// A refusal for an ownership conflict ([`edit::OWNER_CONFLICT`]) outranks a missing address, keeps the network
/// shown as device-managed and is not cleared by a same-name instance that runs.
pub fn with_refusals(status: &mut Value, networks: &[SavedNetwork], refused: &mut Refused) {
    if refused.is_empty() || !status.is_object() || status.get("ok") == Some(&Value::Bool(false)) {
        return;
    }
    let shown = &status["network"];
    let absent = shown.as_object().is_none_or(Map::is_empty);
    let id = shown["id"].as_str().unwrap_or_default();
    let state = shown["state"].as_str().unwrap_or_default();
    // A same-name managed instance can be running while the local record is refused.
    let owner_conflict = refused.get(id).map(String::as_str) == Some(edit::OWNER_CONFLICT);
    let running = matches!(state, "joined" | "partial");
    if running && (!owner_conflict || shown["deviceManaged"] == false) {
        refused.remove(id);
        return;
    }
    let Some((entry, code)) = networks.iter().find_map(|entry| {
        if !absent && entry.name != id {
            return None;
        }
        refused.get(&entry.name).map(|code| (entry, code.as_str()))
    }) else {
        return;
    };
    let conflict = code == edit::OWNER_CONFLICT;
    let code = if !conflict && address_missing(&entry.config) {
        "address_missing"
    } else {
        code
    };
    let pending = matches!(state, "joining" | "not_joined");
    let failed = absent || (pending && shown["failure"].is_null());
    if absent {
        let summary = summaries(std::slice::from_ref(entry));
        status["network"] = json!({
            "id": entry.name,
            "name": entry.name,
            "security": summary[0].security,
        });
    }
    let network = &mut status["network"];
    if failed {
        network["state"] = json!("failed");
        network["failure"] = json!({"code": code, "detail": null});
    }
    if conflict {
        network["deviceManaged"] = json!(true);
    }
    network["savedHere"] = json!(true);
    edit::mark(network, Some(entry));
}

/// The `tunnel` section of a `mesh_status` answer (mesh-status.md, 隧道生命周期): the networks the tunnel carries
/// and the DNS for the internal domain names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tunnel {
    /// CIDR ranges, in the engine's order.
    pub routes: Vec<String>,
    /// Goes up by one each time `routes` change; 1 after the engine starts.
    pub routes_version: u64,
    /// The tunnel's DNS address for the internal domain names; empty without them.
    pub dns_servers: Vec<String>,
    /// The suffixes those servers answer.
    pub match_domains: Vec<String>,
    /// The engine's routes the tunnel does not carry because they are wider than a mesh's ([`too_wide`]).
    pub refused: Vec<String>,
    /// The interface addresses the engine chose itself (`tunnel.addresses`, mesh-status.md), as `address/length` in
    /// normal form, sorted. Only what [`client_view::interface_addresses`] accepts (a private range, a readable
    /// length); absent in an answer of an engine that never chooses one. A fixed address is not listed.
    pub addresses: Vec<String>,
}

/// The widest IPv4 and IPv6 prefixes a mesh route may have (intranet-mesh §15.4, U2): /8 and /7.
pub const ROUTE_MIN_PREFIX_V4: u8 = 8;
pub const ROUTE_MIN_PREFIX_V6: u8 = 7;

/// Whether `route` (CIDR text, or a bare address for one host) is wider than any mesh network: a default route, one
/// of its halves, or any other IPv4 range wider than /8 or IPv6 range wider than /7. The tunnel never carries such a
/// route whatever the engine names, so a fault or a tampered configuration cannot take the device's traffic into the
/// mesh. What does not read as a route is not judged here.
pub fn too_wide(route: &str) -> bool {
    let Some((address, length)) = route.trim().split_once('/') else {
        return false;
    };
    let Ok(length) = length.trim().parse::<u8>() else {
        return false;
    };
    match address.trim().parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(_)) => length < ROUTE_MIN_PREFIX_V4,
        Ok(std::net::IpAddr::V6(_)) => length < ROUTE_MIN_PREFIX_V6,
        Err(_) => false,
    }
}

impl Tunnel {
    /// The section of an answer; `None` for a refusal or an answer without one.
    pub fn from_status(status: &Value) -> Option<Self> {
        let tunnel = status.get("tunnel")?.as_object()?;
        let strings = |value: Option<&Value>| -> Vec<String> {
            value
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let dns = tunnel.get("dns");
        let (addresses, _) = client_view::interface_addresses::wanted_of(
            client_view::interface_addresses::tunnel_sources(status),
            client_view::interface_addresses::Mode::AsGiven,
        );
        let (refused, routes) = strings(tunnel.get("routes"))
            .into_iter()
            .partition(|route| too_wide(route));
        Some(Self {
            routes,
            refused,
            routes_version: tunnel
                .get("routesVersion")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            dns_servers: strings(dns.and_then(|dns| dns.get("servers"))),
            match_domains: strings(dns.and_then(|dns| dns.get("matchDomains"))),
            addresses: addresses
                .iter()
                .map(|(address, length)| format!("{address}/{length}"))
                .collect(),
        })
    }

    /// The routes and DNS servers of the interface that carries the mesh alone: these routes, and, while internal
    /// domain names are on, each DNS server, as a host route so its queries reach the tunnel. A phone's VPN has
    /// no per-suffix DNS, so the engine then answers every name, the internal ones from the mesh.
    pub fn routes_and_dns(tunnel: Option<&Self>) -> (Vec<String>, Vec<String>) {
        let Some(tunnel) = tunnel else {
            return (Vec::new(), Vec::new());
        };
        let servers = if tunnel.match_domains.is_empty() {
            Vec::new()
        } else {
            tunnel.dns_servers.clone()
        };
        let mut routes = tunnel.routes.clone();
        for server in &servers {
            let host = if server.contains(':') {
                format!("{server}/128")
            } else {
                format!("{server}/32")
            };
            if !routes.contains(&host) && !routes.contains(server) {
                routes.push(host);
            }
        }
        (routes, servers)
    }
}
