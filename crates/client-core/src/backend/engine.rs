//! Subscription parsing and the in-process engine: the selected node, or every node with the subscription's
//! rules and policy groups, runs behind a local SOCKS5/HTTP listener, as in the Windows desktop mode, with no
//! external engine binary.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use config_core::routing_import::import_subscription_routing;
use config_core::CoreSubscriptionService;
use control_domain::{
    DiagnosticSeverity, MetadataEntry, NodeDescriptor, Protocol, RawSubscription,
    SubscriptionService, NODE_METADATA_ANX_LICENSE_ORIGIN, NODE_METADATA_PATH, NODE_PATH_TRUNK,
};
use engine_embedded::checkup::{run_checkup, CheckupOptions, CheckupReport};
use engine_embedded::config::RuntimeConfig;
use engine_embedded::delay::measure_delay;
use engine_embedded::local_proxy::LocalProxy;
use engine_embedded::nodes::{outbound_for_node, routing_envelope_with_sets, single_node_envelope};
use inbound_mixed::MixedSettings;

#[cfg(any(target_os = "android", target_os = "linux", windows))]
use super::tun::{self, TunEngine};
#[cfg(any(target_os = "android", target_os = "linux", windows))]
pub use super::tun::{attach as attach_tunnel, attached as tunnel_attached};
#[cfg(any(target_os = "android", target_os = "linux"))]
pub use super::tun::{
    expect_replacement as expect_tunnel_replacement,
    replacement_failed as tunnel_replacement_failed,
};
use serde_json::{json, Value};

/// The network the engine runs on, as its `set_network` command takes it, for `subnet` policy groups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkFacts {
    /// `wifi`, `wired` or `cellular`; none when unknown.
    pub kind: Option<&'static str>,
    /// The Wi-Fi name when the system gives it (1–32 bytes).
    pub ssid: Option<String>,
    /// The local addresses toward the internet.
    pub addresses: Vec<std::net::IpAddr>,
}

impl NetworkFacts {
    /// What the Wi-Fi rules read (`Platform::current_network`) plus `addresses`.
    pub fn new(network: Option<&on_demand::Network>, addresses: Vec<std::net::IpAddr>) -> Self {
        let (kind, ssid) = match network {
            Some(on_demand::Network::Wifi(ssid)) => (Some("wifi"), ssid.clone()),
            Some(on_demand::Network::WifiWithheld) => (Some("wifi"), None),
            Some(on_demand::Network::Cellular) => (Some("cellular"), None),
            _ => (None, None),
        };
        let ssid = ssid.filter(|ssid| !ssid.is_empty() && ssid.len() <= on_demand::MAX_SSID_BYTES);
        Self {
            kind,
            ssid,
            addresses,
        }
    }

    /// The engine control request; absent fields stay unknown.
    pub fn request(&self) -> Vec<u8> {
        let mut request = json!({"cmd": "set_network"});
        if let Some(kind) = self.kind {
            request["type"] = json!(kind);
        }
        if let Some(ssid) = &self.ssid {
            request["ssid"] = json!(ssid);
        }
        if !self.addresses.is_empty() {
            let addresses: Vec<String> = self.addresses.iter().map(ToString::to_string).collect();
            request["addresses"] = json!(addresses);
        }
        request.to_string().into_bytes()
    }
}

const PROFILE_ID: &str = "linux-gui";
pub const DELAY_TIMEOUT: Duration = Duration::from_secs(5);
/// Concurrent delay tests when picking the fastest node, as on Windows.
const DELAY_BATCH: usize = 16;

/// Parses subscription content (a URL's body, a file, or pasted share links) into its nodes.
pub fn parse_nodes(content: &str) -> Result<Vec<NodeDescriptor>, String> {
    let service = CoreSubscriptionService::new();
    let raw = RawSubscription {
        source_id: PROFILE_ID.to_string(),
        content: content.to_string(),
    };
    // The kernel's refusal keeps its code (`subscription.core.clash_yaml_unsupported: …`), so the window can say
    // what is wrong in its own language (`crate::refusal`).
    let document = service.parse(&raw).map_err(|error| error.to_string())?;
    let catalog = service
        .normalize(&document)
        .map_err(|error| error.to_string())?;
    if catalog.nodes.is_empty() {
        return Err(crate::refusal::coded(
            "error.no_nodes",
            "no nodes were found in the subscription",
        ));
    }
    Ok(catalog.nodes)
}

/// Lower-case protocol name, as the interface's protocol badges expect.
pub fn protocol_name(protocol: &Protocol) -> String {
    match protocol {
        Protocol::Other(name) => name.to_ascii_lowercase(),
        known => format!("{known:?}").to_ascii_lowercase(),
    }
}

/// Whether the embedded engine can run this node.
pub fn is_supported(node: &NodeDescriptor) -> bool {
    outbound_for_node(node).is_ok()
}

/// The node to run: the saved choice if it is still in the subscription and supported, else the first
/// supported node.
pub fn choose_node<'a>(
    nodes: &'a [NodeDescriptor],
    saved: Option<&str>,
) -> Option<&'a NodeDescriptor> {
    saved
        .and_then(|id| {
            nodes
                .iter()
                .find(|node| node.id == id && is_supported(node))
        })
        .or_else(|| {
            nodes
                .iter()
                .find(|node| is_trunk(node) && is_supported(node))
        })
        .or_else(|| nodes.iter().find(|node| is_supported(node)))
}

/// Whether the subscription marks the node as a domestic ingress on a shared trunk (`#anixops:path=trunk`).
/// Such a node is the default pick and wins the fastest-node search whenever one answers (anx
/// FUTURE-IMPROVEMENTS F-51); direct nodes stay available to pick by hand.
pub fn is_trunk(node: &NodeDescriptor) -> bool {
    node.metadata
        .iter()
        .any(|entry| entry.key == NODE_METADATA_PATH && entry.value.trim() == NODE_PATH_TRUNK)
}

/// The data directory whose `anx-license` folder holds this device's ANX keys and licenses ([`use_license_dir`]).
static LICENSE_DATA_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The ANX license directory (`anx_license`) of the client whose data directory is `dir`.
pub fn license_dir(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("anx-license")
}

/// Keeps the ANX licenses in the data directory `dir` (the backend's `Config.dir`), set when the backend opens.
/// Never `$HOME` or `$XDG_CONFIG_HOME`: a system service, the Linux daemon and the Android app have neither,
/// or one they cannot write. The first directory set stays, as with the other files the backend names.
pub fn use_license_dir(dir: &std::path::Path) {
    let _ = LICENSE_DATA_DIR.set(dir.to_path_buf());
}

/// This device's ANX license directory (`anx_license`), beside the saved state; none before the backend opened.
pub fn license_store() -> Option<anx_license::LicenseStore> {
    LICENSE_DATA_DIR
        .get()
        .map(|dir| anx_license::LicenseStore::new(license_dir(dir)))
}

/// Hands each subscription origin's device key and license file to the ANX outbounds of that origin's
/// nodes (`anx_license`, marked by [`mark_license_origin`]); an origin that does not offer ANX licensing
/// gives its nodes nothing, and no node ever carries another origin's key (anx spec §2.4.1).
pub fn sync_anx_license() {
    node_import::set_anx_license(None);
    node_import::set_anx_licenses(anx_licenses(license_store().as_ref()));
}

/// The licenses by origin as `node_import::set_anx_licenses` takes them.
pub fn anx_licenses(
    store: Option<&anx_license::LicenseStore>,
) -> std::collections::BTreeMap<String, node_import::AnxLicense> {
    store
        .and_then(|store| store.licenses().ok())
        .unwrap_or_default()
        .into_iter()
        .map(|license| {
            (
                license.origin,
                node_import::AnxLicense {
                    device_key: license.device.private_key_hex(),
                    device_alg: license.device.alg().to_string(),
                    license_cert_path: license.license_path.to_string_lossy().into_owned(),
                },
            )
        })
        .collect()
}

/// Marks the ANX nodes of the source at `location` with its origin (`anx.license_origin`), so each gets
/// that origin's license; a file or pasted links have none. Whatever the content itself put there is
/// dropped first: only where the client fetched it decides.
pub fn mark_license_origin(nodes: &mut [NodeDescriptor], location: &str) {
    let origin = anx_license::origin(location);
    for node in nodes {
        node.metadata
            .retain(|entry| entry.key != NODE_METADATA_ANX_LICENSE_ORIGIN);
        if let (Some(origin), Protocol::Anx) = (&origin, &node.protocol) {
            node.metadata.push(MetadataEntry {
                key: NODE_METADATA_ANX_LICENSE_ORIGIN.to_string(),
                value: origin.clone(),
            });
        }
    }
}

/// A profile with no node: everything leaves through the engine's `direct` outbound.
pub fn direct_envelope() -> String {
    serde_json::json!({
        "schema_version": 1,
        "profile_id": PROFILE_ID,
        "outbound": { "type": "direct" },
    })
    .to_string()
}

pub fn envelope(nodes: &[NodeDescriptor], node_id: &str) -> Result<String, String> {
    sync_anx_license();
    single_node_envelope(PROFILE_ID, nodes, Some(node_id))
        .map(|(envelope, _)| envelope)
        .map_err(str::to_string)
}

/// The envelope with every node and the subscription's rules and policy groups, when `content` carries them,
/// every node can run on the engine and the engine accepts the result. Otherwise one node runs at a time.
/// `parsed` are the subscription's nodes as served, which its rules and groups name; `nodes` are the ones to run,
/// with the user's edits (`node_edits`).
pub fn subscription_routing(
    content: &str,
    parsed: &[NodeDescriptor],
    nodes: &[NodeDescriptor],
) -> Option<String> {
    let imported = import_subscription_routing(content, parsed);
    let spec = imported.spec?;
    sync_anx_license();
    // The subscription's own rule sets go with its rules: without them the engine refuses every rule naming one.
    routing_envelope_with_sets(PROFILE_ID, nodes, &spec, &imported.rule_sets)
        .ok()
        .filter(|envelope| RuntimeConfig::from_json(envelope.as_bytes()).is_ok())
}

/// Most [`routing_warnings`] lines; one more says how many were left out.
const MAX_ROUTING_WARNINGS: usize = 32;

/// The code of the line [`routing_warnings`] adds when it leaves lines out.
pub const ROUTING_WARNINGS_MORE: &str = "routing_warnings.more";

/// What importing `content`'s rules leaves out (rules of unsupported types counted by type, Surge's built-in
/// `RULE-SET,SYSTEM`, targets that were not imported, ...), so the rules page can show it instead of the rules
/// silently matching less. One line each, `<kernel code>: <English>` as the kernel words it (`crate::refusal`):
/// the window names the kind of line (a rule, a policy group, a member, an option skipped) in its own language
/// and shows the English as its detail. Never a rule-set URL.
pub fn routing_warnings(content: &str, parsed: &[NodeDescriptor]) -> Vec<String> {
    let mut warnings = import_subscription_routing(content, parsed)
        .diagnostics
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning)
        .map(|diagnostic| format!("{}: {}", diagnostic.code, diagnostic.message))
        .collect::<Vec<_>>();
    if warnings.len() > MAX_ROUTING_WARNINGS {
        let more = warnings.len() - MAX_ROUTING_WARNINGS;
        warnings.truncate(MAX_ROUTING_WARNINGS);
        warnings.push(crate::refusal::coded(
            ROUTING_WARNINGS_MORE,
            format!("{more} more were left out"),
        ));
    }
    warnings
}

/// A saved source other than the selected one, with the nodes the engine can run.
#[derive(Debug, Clone)]
pub struct OtherSource {
    pub id: String,
    pub name: String,
    pub nodes: Vec<NodeDescriptor>,
}

impl OtherSource {
    /// The id node `node_id` of this source has in a linked profile and in the node list.
    pub fn outbound_id(&self, node_id: &str) -> String {
        format!("{}.{node_id}", self.id)
    }

    /// The select policy group this source becomes in the selected source's rules.
    pub fn group_id(&self) -> String {
        format!("订阅·{}", self.name.replace(',', " "))
    }
}

/// Adds every other source to a routed envelope as a select policy group of its nodes, and that group to
/// every select group. A source is left out when its ids clash or the
/// engine would reject the result (it allows 64 nodes and 64 groups).
pub fn link_sources(envelope: &str, others: &[OtherSource]) -> String {
    let Ok(mut profile) = serde_json::from_str::<Value>(envelope) else {
        return envelope.to_string();
    };
    for other in others {
        if let Some(linked) = linked(&profile, other) {
            profile = linked;
        }
    }
    profile.to_string()
}

fn linked(profile: &Value, other: &OtherSource) -> Option<Value> {
    let mut profile = profile.clone();
    let group_id = other.group_id();
    let routing = profile.get_mut("routing")?.as_object_mut()?;
    let outbounds = routing.get_mut("outbounds")?.as_object_mut()?;
    if outbounds.contains_key(&group_id) {
        return None;
    }
    let mut members = Vec::new();
    for node in &other.nodes {
        let id = other.outbound_id(&node.id);
        if outbounds.contains_key(&id) {
            return None;
        }
        outbounds.insert(id.clone(), outbound_for_node(node).ok()?);
        members.push(Value::String(id));
    }
    if members.is_empty() {
        return None;
    }
    let groups = routing.get_mut("groups")?.as_array_mut()?;
    if groups
        .iter()
        .any(|group| group.get("id").and_then(Value::as_str) == Some(group_id.as_str()))
    {
        return None;
    }
    for group in groups.iter_mut() {
        if group.get("type").and_then(Value::as_str) == Some("select") {
            group
                .get_mut("members")?
                .as_array_mut()?
                .push(Value::String(group_id.clone()));
        }
    }
    groups.push(json!({ "id": group_id, "type": "select", "members": members }));
    RuntimeConfig::from_json(profile.to_string().as_bytes())
        .is_ok()
        .then_some(profile)
}

/// Kernel control commands a window may send (`runtime_control`): reading traffic, connections and rule sets,
/// closing connections, refreshing remote rule sets, packet capture, the per-domain decryption results and the mesh
/// status, join and leave. Mode and group changes go through the saved profile instead. What only the backend
/// sends (the capture session storage and key, saved sessions, `reload_rules`, saving a mesh network) is not here:
/// it goes through [`Engine::request`]. The
/// Native desktop callers use the same activity request contract ([`activity_request`]).
pub const ACTIVITY_COMMANDS: [&str; 33] = [
    "traffic",
    "connections",
    "close_connection",
    "close_all",
    "rule_sets",
    "update_rule_sets",
    // The rule tester and per-rule hit counts on the rules page.
    "rule_hits",
    "clear_rule_hits",
    "test_route",
    "capture",
    "set_capture",
    "clear_capture",
    "capture_connection",
    "export_capture",
    "capture_requests",
    "capture_exchange",
    "capture_h2_frames",
    // Per-domain decryption results for the decryption list; they only read or clear counters.
    "mitm_hosts",
    "clear_mitm_hosts",
    // 组网 (docs/architecture/mesh-client.md): the status snapshot, joining and leaving a saved network, the
    // internal domain names and a subnet's local or mesh route. Saving and removing a network go through the backend,
    // which holds the secret.
    "mesh_status",
    "mesh_join",
    "mesh_leave",
    "mesh_set_dns",
    "mesh_set_subnet_route",
    // Kernel 0.4, full nodes: relaying, host mode, advertising a subnet and asking for another region; kernel 0.5:
    // the default path policy and the custom paths. An engine without them answers `unsupported`. The kernel 0.4
    // commands are also refused while `mesh::V04_ENABLED` is off.
    "mesh_set_relay",
    "mesh_set_host_mode",
    "mesh_advertise",
    "mesh_withdraw",
    "mesh_request_region",
    "mesh_withdraw_region_request",
    "mesh_set_policy",
    "mesh_set_paths",
    // A one-time credential from the panel that joins this computer (个人电脑用入网凭据加入).
    "mesh_join_credential",
];

/// Whether the mesh gates refuse `command`: any `mesh_*` while the 组网 gate is closed, the kernel 0.4 commands while
/// the 0.4 gate is. The gates are values so that a test sees the closed behaviour in a build that has them open.
fn mesh_command_gated(command: &str, enabled: bool, v04_enabled: bool) -> bool {
    command.starts_with("mesh_")
        && (!enabled || !v04_enabled && crate::backend::mesh::V04_COMMANDS.contains(&command))
}

/// The request bytes for an activity page command, or why it is refused.
pub fn activity_request(request: &serde_json::Value) -> Result<Vec<u8>, String> {
    let command = request
        .get("cmd")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if mesh_command_gated(
        command,
        crate::backend::mesh::ENABLED,
        crate::backend::mesh::V04_ENABLED,
    ) || !ACTIVITY_COMMANDS.contains(&command)
        && !desktop_mitm::phone::CONTROL_COMMANDS.contains(&command)
    {
        return Err(format!(
            "runtime control command {command:?} is not available"
        ));
    }
    serde_json::to_vec(request).map_err(|error| error.to_string())
}

/// The engine that runs for the mesh alone while the proxy is off (mesh-status.md, 只开组网): on Android's kept TUN
/// descriptor, on Windows on an adapter of its own that routes only the mesh, on the Linux desktop on a TUN device of its
/// own (the daemon makes it, as root). Apart from [`Engine`], so that nothing that asks whether the proxy is connected
/// sees it.
#[derive(Default)]
pub struct MeshOnly {
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    tunnel: Option<TunEngine>,
    /// The name resolution rules for the internal domain names while the engine runs ([`super::mesh_dns`]); on Linux
    /// the settings of the device's link in systemd-resolved.
    #[cfg(any(target_os = "linux", windows))]
    dns: super::mesh_dns::MeshDns,
    /// The engine's mesh routes the adapter does not carry ([`mesh_routes`]), so that each change is logged once.
    #[cfg(any(target_os = "linux", windows))]
    left_out_routes: Vec<String>,
    /// Where it logs.
    #[cfg(any(target_os = "linux", windows))]
    log: Option<std::path::PathBuf>,
    /// The failure code of the last start that failed (`network.failure.code`), `None` after one that worked. On
    /// Android only a configuration the engine refused is kept (`config_rejected`): the other failures there are the
    /// answer to the command that opened the VPN.
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    failure: Option<&'static str>,
    /// Counts the starts and stops of the engine: a write of the name resolution rules that began under an older one
    /// is not recorded ([`MeshOnly::finish_dns`]).
    #[cfg(any(target_os = "linux", windows))]
    generation: u64,
    /// What went wrong applying the routes, so that it is logged once and tried again after a growing wait.
    #[cfg(any(target_os = "linux", windows))]
    route_errors: super::mesh_only::ErrorBackoff,
    /// The mesh's routes left off because another adapter has the range, and when they were looked for
    /// ([`MeshOnly::without_overlaps`], Windows).
    #[cfg(windows)]
    overlaps: OverlapCheck,
    /// Why the mesh's own addresses could not be put on the adapter, so that it is logged once (Windows).
    #[cfg(windows)]
    address_error: Option<(Vec<(std::net::IpAddr, u8)>, String)>,
    /// Why the inbound guard is not in place while the engine runs (Linux), for the page.
    #[cfg(target_os = "linux")]
    guard_failure: Option<String>,
    /// The routes left out for overlapping the machine's own that were logged, so that each set is logged once.
    #[cfg(target_os = "linux")]
    overlap_logged: Vec<String>,
}

/// What the last look at the machine's other adapters found for the routes the engine named (Windows).
#[cfg(windows)]
#[derive(Default)]
struct OverlapCheck {
    /// The routes asked about, as the engine named them.
    asked: Vec<String>,
    /// When the other adapters were last read.
    at: Option<std::time::Instant>,
    /// Those of `asked` that overlap another adapter's range.
    found: Vec<super::mesh_only::OverlapNote>,
    /// What was logged, so that each change is logged once.
    logged: Vec<super::mesh_only::OverlapNote>,
}

/// How long a look at the machine's other adapters is good for while the routes asked about stay the same: a program
/// that comes or goes (Tailscale signing in) is noticed within this time.
#[cfg(windows)]
const OVERLAP_RECHECK: std::time::Duration = std::time::Duration::from_secs(30);

impl MeshOnly {
    /// Starts `envelope` (`mesh::only_profile`) on the kept descriptor (Windows: on a new adapter that routes
    /// nothing yet), after stopping one that runs.
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    pub fn start(&mut self, envelope: &str) -> Result<(), String> {
        // A refused start still stops the one that runs: no stale engine stays behind the error.
        self.stop();
        // The client's own gate, then the engine's: `allow_mesh` is the release gate in every envelope it gets.
        let envelope = super::mesh::start_envelope(envelope)?;
        // The guard first: it matches the device by name, so it needs none to be there, and from the moment the device
        // is up nothing from the mesh gets in unguarded.
        #[cfg(target_os = "linux")]
        self.put_guard();
        #[cfg(any(target_os = "linux", windows))]
        let tunnel = {
            // The rules a crash left for the internal domain names went before this, outside the backend's lock
            // (`Client::clear_mesh_leftovers`): a PowerShell is not run here.
            self.generation = self.generation.wrapping_add(1);
            self.route_errors = super::mesh_only::ErrorBackoff::default();
            #[cfg(windows)]
            {
                self.overlaps = OverlapCheck::default();
                self.address_error = None;
            }
            #[cfg(target_os = "linux")]
            self.overlap_logged.clear();
            self.failure = None;
            TunEngine::start_mesh_only(&envelope).map_err(|error| {
                // A start that failed for no system reason while the engine refuses the configuration itself:
                // the page words it as a rejected configuration, not as a join that has not finished.
                self.failure = Some(start_failure_code(error.code, &envelope));
                super::mesh::map_kernel_refusal(error.message)
            })
        };
        #[cfg(target_os = "android")]
        let tunnel = {
            self.failure = None;
            TunEngine::start(&envelope).map_err(|error| {
                // The mesh page shows the joined network as failed, not as joining, while the VPN for it is closed
                // again ([`MeshOnly::rejected`]).
                let code = start_failure_code("other", &envelope);
                self.failure = (code == "config_rejected").then_some(code);
                super::mesh::map_kernel_refusal(error)
            })
        };
        #[cfg(target_os = "linux")]
        if tunnel.is_err() {
            self.remove_guard();
        }
        self.tunnel = Some(tunnel?);
        Ok(())
    }

    /// Whether the last start failed because the engine refused the configuration (Android, where the page cannot
    /// ask a running engine: the VPN is closed again): `Some("config_rejected")`, else `None`.
    #[cfg(target_os = "android")]
    pub fn rejected(&self) -> Option<&'static str> {
        self.failure
    }

    #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
    pub fn start(&mut self, _envelope: &str) -> Result<(), String> {
        Err("this platform has no tunnel for the mesh alone".to_string())
    }

    /// Stops it; on Android the descriptor stays. Answers whether it ran. On Windows the name resolution rules go first,
    /// while the adapter is still there to find, and the adapter goes with it; on Linux the device goes with the engine,
    /// and with it its routes and the settings of its link in systemd-resolved, and the inbound guard is removed.
    pub fn stop(&mut self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        self.remove_name_rules();
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        if let Some(mut tunnel) = self.tunnel.take() {
            tunnel.stop();
            #[cfg(target_os = "linux")]
            self.remove_guard();
            return true;
        }
        false
    }

    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    pub fn is_running(&self) -> bool {
        self.running_tunnel().is_some()
    }

    #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
    pub fn is_running(&self) -> bool {
        false
    }

    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    pub(super) fn running_tunnel(&self) -> Option<&TunEngine> {
        self.tunnel.as_ref().filter(|tunnel| tunnel.is_running())
    }

    /// One control request while it runs.
    pub fn request(&self, request: &serde_json::Value) -> Result<serde_json::Value, String> {
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        if let Some(tunnel) = self.running_tunnel() {
            let request = serde_json::to_vec(request).map_err(|error| error.to_string())?;
            let answer = tunnel.control_json(&request)?;
            return serde_json::from_slice(&answer).map_err(|error| error.to_string());
        }
        let _ = request;
        Err("the engine is not running".to_string())
    }
}

/// The failure code of a start that failed with `code` (the system's reason, `permission_denied` or `other`): a start
/// that failed for no system reason while the engine refuses the configuration itself is `config_rejected`, which the
/// page words as a rejected configuration, not as a join that has not finished.
#[cfg(any(target_os = "android", target_os = "linux", windows))]
fn start_failure_code(code: &'static str, envelope: &str) -> &'static str {
    if code == "other" && RuntimeConfig::from_json(envelope.as_bytes()).is_err() {
        "config_rejected"
    } else {
        code
    }
}

#[cfg(any(target_os = "linux", windows))]
impl MeshOnly {
    /// Where the engine logs what happens to its adapter, routes and rules (`app.log`).
    pub fn set_log(&mut self, path: std::path::PathBuf) {
        self.log = Some(path);
    }

    /// The code of why the last start failed, for the page (`network.failure.code`).
    pub fn failure_code(&self) -> &'static str {
        self.failure.unwrap_or("other")
    }

    /// Rebuilds its connections after a network change or a wake, as the proxy's engine does
    /// ([`Engine::reset_network`]); nothing while it is stopped.
    pub fn reset_network(&self, reset: network_watch::Reset) {
        if let Some(tunnel) = self.running_tunnel() {
            let _ = tunnel.control_json(&reset.request());
        }
    }

    /// Whether it was started and has since ended by itself.
    pub fn ended(&self) -> bool {
        self.tunnel
            .as_ref()
            .is_some_and(|tunnel| !tunnel.is_running())
    }

    /// The routes left off the adapter because another adapter has the range, for the 组网 page
    /// ([`super::mesh_only::with_overlap_notes`]); empty while no engine runs.
    #[cfg(windows)]
    pub fn overlap_notes(&self) -> Vec<super::mesh_only::OverlapNote> {
        if self.running_tunnel().is_none() {
            return Vec::new();
        }
        self.overlaps.found.clone()
    }

    /// `routes` (CIDR text, as the engine named them) without those that overlap a route or an address network of
    /// another adapter of the machine (Tailscale and the like, a LAN): the adapter for the mesh alone only ever adds
    /// exact prefixes to itself, and never one that would take traffic from another network (mesh-status.md, 与其他组网软件共存).
    /// The engine already keeps the subnets members advertise off the list; this also covers the mesh's own ranges and
    /// a read of the engine that is behind. The other adapters are read at most every [`OVERLAP_RECHECK`] while the
    /// routes stay the same; a read that fails leaves the routes alone (and the last answer stands). The adapter for the
    /// mesh alone is registered with the engine ([`TunEngine`]) and never counts. Logged once per change.
    #[cfg(windows)]
    fn without_overlaps(&mut self, routes: Vec<String>) -> Vec<String> {
        let now = std::time::Instant::now();
        let stale = self.overlaps.asked != routes
            || self
                .overlaps
                .at
                .is_none_or(|at| now.duration_since(at) >= OVERLAP_RECHECK);
        if stale {
            let answer = engine_embedded::mesh_host::route_conflicts(&routes);
            if self.overlaps.asked != routes {
                // Once per change of the routes asked about: what was asked and whether the other adapters could be
                // read, so that a range left on (or off) the adapter can be traced in app.log.
                write_log(
                    &self.log,
                    app_log::Level::Info,
                    &match &answer {
                        Some(found) => format!(
                            "other adapters checked for [{}]: {} overlap(s)",
                            routes.join(", "),
                            found.len()
                        ),
                        None => format!(
                            "other adapters could not be read for [{}]; the routes are applied unchecked",
                            routes.join(", ")
                        ),
                    },
                );
            }
            if let Some(found) = answer {
                self.overlaps.found = found
                    .into_iter()
                    .map(|conflict| super::mesh_only::OverlapNote {
                        route: conflict.route,
                        kind: conflict.kind.to_string(),
                        interface: conflict.interface,
                        prefix: conflict.prefix,
                    })
                    .collect();
            }
            self.overlaps.asked = routes.clone();
            self.overlaps.at = Some(now);
        }
        if self.overlaps.found != self.overlaps.logged {
            if !self.overlaps.found.is_empty() {
                let list: Vec<String> = self
                    .overlaps
                    .found
                    .iter()
                    .map(|note| {
                        format!(
                            "{} (overlaps {} of {})",
                            note.route, note.prefix, note.interface
                        )
                    })
                    .collect();
                write_log(
                    &self.log,
                    app_log::Level::Warn,
                    &format!(
                        "routes kept off the adapter (another adapter of this machine has the range): {}",
                        list.join(", ")
                    ),
                );
            }
            self.overlaps.logged = self.overlaps.found.clone();
        }
        let found = &self.overlaps.found;
        routes
            .into_iter()
            .filter(|route| !found.iter().any(|note| note.route == *route))
            .collect()
    }

    /// What keeps the internal domain names from resolving while it runs, for the 组网 page
    /// ([`super::mesh_dns::issues`]).
    pub fn dns_issues(&self) -> Vec<serde_json::Value> {
        if self.running_tunnel().is_none() {
            return Vec::new();
        }
        self.dns.issues()
    }

    fn remove_name_rules(&mut self) {
        self.left_out_routes.clear();
        #[cfg(windows)]
        {
            self.overlaps = OverlapCheck::default();
        }
        // A write that runs outside the lock meanwhile is out of date now.
        self.generation = self.generation.wrapping_add(1);
        let dns = std::mem::take(&mut self.dns);
        // Linux: the link's settings in systemd-resolved go with the device when the engine stops; nothing is left to
        // remove.
        #[cfg(target_os = "linux")]
        let _ = dns;
        #[cfg(windows)]
        {
            if !dns.in_place() {
                return;
            }
            let interface = self.tunnel.as_ref().and_then(TunEngine::interface_index);
            if let Err(error) = super::mesh_dns::apply(None, interface) {
                write_log(&self.log, app_log::Level::Warn, &error);
                // What stays is a leftover for the next start of an engine on the adapter to remove.
                super::mesh_dns::leftovers_possible();
            }
        }
    }

    /// Puts the inbound guard in place now that the device is up ([`super::mesh_device::install_guard`]). A guard that
    /// cannot be set does not stop the mesh: it is logged and shown on the page (`inbound_unprotected`).
    #[cfg(target_os = "linux")]
    fn put_guard(&mut self) {
        match super::mesh_device::install_guard() {
            Ok(()) => self.guard_failure = None,
            Err(error) => {
                write_log(&self.log, app_log::Level::Error, &error);
                self.guard_failure = Some(error);
            }
        }
    }

    /// Takes the inbound guard away after the device went.
    #[cfg(target_os = "linux")]
    fn remove_guard(&mut self) {
        self.guard_failure = None;
        if let Err(error) = super::mesh_device::remove_guard() {
            write_log(&self.log, app_log::Level::Warn, &error);
        }
    }

    /// Whether the inbound guard may be left (the daemon's start, after a crash): removed, once, before any engine
    /// starts. Nothing is there to remove on a clean machine.
    #[cfg(target_os = "linux")]
    pub fn clear_leftovers(log: &std::path::Path) {
        // Only root makes the guard, so only root has one to remove.
        // SAFETY: plain getter.
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        // The table has one name for the machine: while a mesh device is there, a daemon runs that owns it (started by
        // hand beside this one), and its guard is not a leftover.
        if !super::mesh_device::devices().is_empty() {
            return;
        }
        if let Err(error) = super::mesh_device::remove_guard() {
            let _ = app_log::append(log, app_log::Level::Warn, &format!("mesh only: {error}"));
        }
    }

    /// What is wrong on this device besides the name resolution (Linux), for `network.local_dns`: the inbound guard that is
    /// not in place, as it words it for the Windows firewall (`inbound_unprotected`), and routes of the mesh left out
    /// because the machine already has one that equals or overlaps them (`route_overlap`, `detail` names them).
    #[cfg(target_os = "linux")]
    pub fn device_issues(&self) -> Vec<serde_json::Value> {
        let Some(tunnel) = self.running_tunnel() else {
            return Vec::new();
        };
        let mut issues: Vec<serde_json::Value> = self
            .guard_failure
            .iter()
            .map(|_| serde_json::json!({ "code": "inbound_unprotected", "detail": "guard" }))
            .collect();
        let overlapping = tunnel.overlapping_routes();
        if !overlapping.is_empty() {
            issues.push(
                serde_json::json!({ "code": "route_overlap", "detail": overlapping.join(", ") }),
            );
        }
        issues
    }

    /// Records what a [`RouteWork::routes`] job did (Linux) and logs what stands out: the routes left out for overlapping
    /// the machine's own (once per set), the IPv6 routes left out, and what failed, which is answered once and tried
    /// again after a growing wait.
    #[cfg(target_os = "linux")]
    pub fn finish_routes(
        &mut self,
        job: &super::mesh_device::RouteJob,
        outcome: &super::mesh_device::RouteOutcome,
    ) -> Result<(), String> {
        if let Some(tunnel) = self.tunnel.as_mut() {
            tunnel.record_routes(job, outcome);
        }
        let overlapping = self
            .tunnel
            .as_ref()
            .map(TunEngine::overlapping_routes)
            .unwrap_or_default();
        if overlapping != self.overlap_logged {
            if !overlapping.is_empty() {
                write_log(
                    &self.log,
                    app_log::Level::Warn,
                    &format!(
                        "routes left out or overridden (the machine has a route that equals or overlaps them): {}",
                        overlapping.join(", ")
                    ),
                );
            }
            self.overlap_logged = overlapping;
        }
        if !outcome.no_ipv6.is_empty() {
            write_log(
                &self.log,
                app_log::Level::Warn,
                &format!(
                    "IPv6 routes left out (the device has no IPv6): {}",
                    outcome.no_ipv6.join(", ")
                ),
            );
        }
        if !outcome.added.is_empty() || !outcome.removed.is_empty() {
            write_log(
                &self.log,
                app_log::Level::Info,
                &format!(
                    "{} routes added, {} removed",
                    outcome.added.len(),
                    outcome.removed.len()
                ),
            );
        }
        let now = std::time::Instant::now();
        if outcome.errors.is_empty() {
            if self.route_errors.recovered() {
                write_log(
                    &self.log,
                    app_log::Level::Info,
                    "the routes are applied again",
                );
            }
            return Ok(());
        }
        let error = format!(
            "the TUN routes could not be applied: {}",
            outcome.errors.join("; ")
        );
        if self.route_errors.failed(now, &error) {
            Err(error)
        } else {
            Ok(())
        }
    }

    /// Reads the mesh's routes from the engine (`mesh_status`'s `tunnel`) and puts them on its adapter when the set
    /// changed (order and repeats do not matter, host bits are cleared, only private ranges are carried:
    /// [`super::mesh_only::carried_routes`]). The name resolution rules for the internal domain names (the mesh's
    /// suffixes and the reverse zones the engine names go to the mesh's DNS server, every other name keeps the
    /// device's DNS, [`super::mesh_dns`]) are not written here, which takes a PowerShell: what is to be written is
    /// answered ([`RouteWork::dns`]) for the caller to write with the backend let go ([`DnsWork::apply`]) and record
    /// ([`MeshOnly::finish_dns`]). A failure is answered once and tried again after a growing wait.
    pub fn apply_routes(&mut self) -> Result<RouteWork, String> {
        if self.running_tunnel().is_none() {
            return Ok(RouteWork::default());
        }
        let now = std::time::Instant::now();
        if self.route_errors.waiting(now) {
            return Ok(RouteWork::default());
        }
        match self.read_and_apply_routes() {
            Ok(work) => {
                // Linux: the routes are done outside the lock, and [`MeshOnly::finish_routes`] says how it went.
                #[cfg(windows)]
                {
                    if self.route_errors.recovered() {
                        write_log(
                            &self.log,
                            app_log::Level::Info,
                            "the routes are applied again",
                        );
                    }
                }
                Ok(work)
            }
            Err(error) => {
                if self.route_errors.failed(now, &error) {
                    Err(error)
                } else {
                    Ok(RouteWork::default())
                }
            }
        }
    }

    fn read_and_apply_routes(&mut self) -> Result<RouteWork, String> {
        let Some(running) = self.running_tunnel() else {
            return Ok(RouteWork::default());
        };
        let answer = running.control_json(br#"{"cmd":"mesh_status"}"#)?;
        let status: serde_json::Value =
            serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
        let tunnel = super::mesh::Tunnel::from_status(&status);
        let (routes, servers) = super::mesh::Tunnel::routes_and_dns(tunnel.as_ref());
        let domains = tunnel
            .as_ref()
            .map(|tunnel| tunnel.match_domains.clone())
            .unwrap_or_default();
        let own_domain = status
            .get("self")
            .and_then(|own| own.get("domain"))
            .and_then(serde_json::Value::as_str);
        let log = self.log.clone();
        let say = |message: &str| write_log(&log, app_log::Level::Warn, message);
        let (dns, dns_left_out) = super::mesh_dns::plan(&domains, &servers, own_domain);
        if dns_left_out != self.dns.left_out {
            if !dns_left_out.suffixes.is_empty() {
                say(&format!(
                    "internal domain names left out (neither a mesh's namespace under internal nor a reverse zone): {}",
                    dns_left_out.suffixes.join(", ")
                ));
            }
            if !dns_left_out.servers.is_empty() {
                say(&format!(
                    "DNS servers left out (neither a private address nor the tunnel's own): {}",
                    dns_left_out.servers.join(", ")
                ));
            }
            self.dns.left_out = dns_left_out;
        }
        let interface = self.tunnel.as_ref().and_then(adapter_id);
        let ipv6_unavailable = dns.as_ref().is_some_and(|plan| {
            super::mesh_dns::ipv6_only_unreachable(plan, super::mesh_dns::reachable)
        });
        if ipv6_unavailable && !self.dns.ipv6_unavailable {
            say("the mesh's DNS servers are IPv6 only and this device reaches none of them");
        }
        self.dns.ipv6_unavailable = ipv6_unavailable;
        #[cfg(windows)]
        let routes = self.without_overlaps(routes);
        let (routes, mut left_out) = mesh_routes(&routes, &servers);
        if let Some(tunnel) = &tunnel {
            left_out.extend(tunnel.refused.iter().cloned());
        }
        left_out.sort();
        left_out.dedup();
        if left_out != self.left_out_routes {
            if !left_out.is_empty() {
                say(&format!(
                    "routes left out (unreadable, or not wholly inside 10/8, 172.16/12, 192.168/16, 100.64/10 or fc00::/7): {}",
                    left_out.join(", ")
                ));
            }
            self.left_out_routes = left_out;
        }
        #[cfg(windows)]
        let applied = {
            let mut applied = None;
            if let Some(tun) = self.tunnel.as_mut() {
                if !super::mesh_only::same_routes(&tun.routes(), &routes) {
                    tun.set_routes(&routes)?;
                    applied = Some(routes.len());
                }
            }
            applied
        };
        #[cfg(windows)]
        self.apply_own_addresses(&status);
        // Linux: worked out here, done by the caller with the lock let go.
        #[cfg(target_os = "linux")]
        let (applied, job) = (
            None,
            self.tunnel
                .as_mut()
                .and_then(|tunnel| tunnel.plan_routes(&routes, std::time::Instant::now())),
        );
        // After the routes: the first lookup finds the way to the servers.
        let now = std::time::Instant::now();
        let dns = self.dns.due(&dns, now).then_some(DnsWork {
            generation: self.generation,
            plan: dns,
            interface,
        });
        Ok(RouteWork {
            applied,
            dns,
            #[cfg(target_os = "linux")]
            routes: job,
        })
    }

    /// Puts the mesh's own virtual addresses (with their prefix lengths, of every joined network) on the adapter, so
    /// that Windows answers a ping to them itself and sources the mesh's traffic from them. The full set is given each
    /// time and the adapter reconciles it; nothing is done while it is the set the adapter carries. A failure is
    /// logged once and does not stop the tunnel.
    #[cfg(windows)]
    fn apply_own_addresses(&mut self, status: &serde_json::Value) {
        let Some(running) = self.running_tunnel() else {
            return;
        };
        let mut statuses = vec![status.clone()];
        for id in super::mesh_only::other_network_ids(status) {
            let request = json!({ "cmd": "mesh_status", "network": id });
            let Ok(request) = serde_json::to_vec(&request) else {
                continue;
            };
            if let Some(other) = running
                .control_json(&request)
                .ok()
                .and_then(|answer| serde_json::from_slice(&answer).ok())
            {
                statuses.push(other);
            }
        }
        let wanted = super::mesh_only::own_addresses(&statuses);
        let Some(tun) = self.tunnel.as_mut() else {
            return;
        };
        if super::mesh_only::same_routes(&tun.extra_addresses(), &wanted) {
            return;
        }
        // A set that failed is not tried again until it changes.
        if self
            .address_error
            .as_ref()
            .is_some_and(|(failed, _)| *failed == wanted)
        {
            return;
        }
        match tun.set_extra_addresses(&wanted) {
            Ok(()) => {
                let listed: Vec<String> = wanted
                    .iter()
                    .map(|(address, length)| format!("{address}/{length}"))
                    .collect();
                write_log(
                    &self.log,
                    app_log::Level::Info,
                    &format!(
                        "mesh only: own addresses on the adapter: [{}]",
                        listed.join(", ")
                    ),
                );
                self.address_error = None;
            }
            Err(error) => {
                write_log(&self.log, app_log::Level::Warn, &error);
                self.address_error = Some((wanted, error));
            }
        }
    }

    /// Records what writing the rules of `work` (written with [`DnsWork::apply`], the backend let go) came to. Answers
    /// whether the rules may be there although this engine is no longer: the write ran while the engine stopped or
    /// started again, so its rules are out of date, and the caller removes them
    /// ([`super::mesh_dns::remove_rules`]), before it writes any new ones.
    pub fn finish_dns(
        &mut self,
        work: DnsWork,
        result: Result<super::mesh_dns::Applied, String>,
    ) -> bool {
        if work.generation != self.generation {
            return work.plan.is_some();
        }
        let log = self.log.clone();
        let say = |message: &str| write_log(&log, app_log::Level::Warn, message);
        self.dns
            .record(work.plan, std::time::Instant::now(), result, &say);
        false
    }
}

/// What [`MeshOnly::apply_routes`] did and what it leaves to be done with the backend let go.
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, Default)]
pub struct RouteWork {
    /// How many routes the adapter carries after a change; `None` when the set did not change.
    pub applied: Option<usize>,
    /// The name resolution rules to write, when they are to change.
    pub dns: Option<DnsWork>,
    /// The routes to put on, and take off, the device (Linux); the caller does it with the backend let go
    /// ([`super::mesh_device::RouteJob::run`]) and records it ([`MeshOnly::finish_routes`]).
    #[cfg(target_os = "linux")]
    pub routes: Option<super::mesh_device::RouteJob>,
}

/// A write of the name resolution rules, for the engine of one generation ([`MeshOnly::finish_dns`]).
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug)]
pub struct DnsWork {
    generation: u64,
    plan: Option<super::mesh_dns::Plan>,
    interface: Option<AdapterId>,
}

/// How the engine's adapter is named to the name resolution: the interface index on Windows, the device's name on Linux.
#[cfg(windows)]
type AdapterId = u32;
#[cfg(target_os = "linux")]
type AdapterId = (String, u32);

#[cfg(windows)]
fn adapter_id(tunnel: &TunEngine) -> Option<AdapterId> {
    tunnel.interface_index()
}

#[cfg(target_os = "linux")]
fn adapter_id(tunnel: &TunEngine) -> Option<AdapterId> {
    tunnel.interface_name()
}

#[cfg(any(target_os = "linux", windows))]
impl DnsWork {
    /// Writes the rules (Windows: PowerShell, [`super::mesh_dns::apply`]; Linux: `resolvectl`,
    /// [`super::mesh_device::apply_dns`]; both bounded). Holds nothing of the backend.
    #[cfg(windows)]
    pub fn apply(&self) -> Result<super::mesh_dns::Applied, String> {
        super::mesh_dns::apply(self.plan.as_ref(), self.interface)
    }

    /// The link is the device's own: without a device there is no link to put them on.
    #[cfg(target_os = "linux")]
    pub fn apply(&self) -> Result<super::mesh_dns::Applied, String> {
        match &self.interface {
            Some((name, index)) => super::mesh_device::apply_dns(name, *index, self.plan.as_ref()),
            None => Err("the TUN device is closed".to_string()),
        }
    }
}

/// Writes one line to the app log, if there is one.
#[cfg(any(target_os = "linux", windows))]
fn write_log(path: &Option<std::path::PathBuf>, level: app_log::Level, message: &str) {
    if let Some(path) = path {
        let _ = app_log::append(path, level, &format!("mesh only: {message}"));
    }
}

/// The engine's mesh routes (CIDR text, or a bare address for one host) as adapter routes, and those left out: what
/// cannot be read and anything not wholly inside the private ranges, a default route, its halves and anything wider
/// than a mesh among it ([`super::mesh_only::carried_routes`]; `mesh::Tunnel` already leaves the wide ones out, and
/// the adapter for the mesh alone, the device's only tunnel besides the proxy's, checks again). `dns_servers` are the
/// servers the engine names: the host route of an allowed one is carried too.
#[cfg(windows)]
pub fn mesh_routes(
    routes: &[String],
    dns_servers: &[String],
) -> (Vec<platform_windows::tun::CaptureRoute>, Vec<String>) {
    let (carried, mut left_out) = super::mesh_only::carried_routes(routes, dns_servers);
    let mut parsed = Vec::new();
    for route in carried {
        match platform_windows::tun::CaptureRoute::parse(&route) {
            Some(route) => parsed.push(route),
            None => left_out.push(route),
        }
    }
    (parsed, left_out)
}

/// The engine's mesh routes as the device for the mesh alone carries them (Linux): CIDR text in normal form, sorted, only
/// what [`super::mesh_only::carried_routes`] lets through, and those left out.
#[cfg(target_os = "linux")]
pub fn mesh_routes(routes: &[String], dns_servers: &[String]) -> (Vec<String>, Vec<String>) {
    super::mesh_only::carried_routes(routes, dns_servers)
}

/// The running engine, if any: a local proxy on the desktop, the VPN's TUN interface on Android, and on the Linux
/// desktop in TUN mode the device the polkit helper made ([`super::tun_helper`]).
#[derive(Default)]
pub struct Engine {
    #[cfg(not(target_os = "android"))]
    proxy: Option<LocalProxy>,
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    tunnel: Option<TunEngine>,
    /// The running configuration, for the exit address probe ([`Engine::probe_envelope`]).
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    envelope: Option<String>,
    node_id: Option<String>,
}

impl Engine {
    /// Starts (or restarts) the engine. The desktop listens on `port`; on a kept TUN descriptor (Android's VPN,
    /// Linux TUN mode) it runs on the interface and returns the interface address.
    pub fn start(
        &mut self,
        envelope: &str,
        node_id: &str,
        port: u16,
    ) -> Result<SocketAddr, String> {
        self.start_gated(envelope, node_id, port, super::mesh::ENABLED)
    }

    /// [`Engine::start`] with the mesh release gate as a value, so that a test sees both values reach the engine.
    /// Only `start` calls it, with the release gate.
    pub(crate) fn start_gated(
        &mut self,
        envelope: &str,
        node_id: &str,
        port: u16,
        open: bool,
    ) -> Result<SocketAddr, String> {
        // A refused start still stops the engine that runs: no stale engine stays behind the error.
        self.stop_runtime();
        // The client's own gate, then the engine's: `allow_mesh` is the release gate in every envelope it gets.
        let envelope = match super::mesh::prepared_start(envelope, open) {
            Ok(envelope) => envelope,
            Err(refusal) => {
                self.node_id = None;
                return Err(refusal);
            }
        };
        let address = self
            .start_runtime(&envelope, port)
            .map_err(super::mesh::map_kernel_refusal)?;
        self.node_id = Some(node_id.to_string());
        // The lists read the new engine now; a session the viewer held after the last stop is let go.
        desktop_mitm::sessions::close_viewer();
        Ok(address)
    }

    #[cfg(target_os = "android")]
    fn start_runtime(&mut self, envelope: &str, port: u16) -> Result<SocketAddr, String> {
        let _ = port;
        self.start_tunnel(envelope)
    }

    #[cfg(not(target_os = "android"))]
    fn start_runtime(&mut self, envelope: &str, port: u16) -> Result<SocketAddr, String> {
        #[cfg(any(target_os = "linux", windows))]
        if tun::attached() {
            return self.start_tunnel(envelope);
        }
        let listen = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let proxy = LocalProxy::start(envelope.as_bytes(), listen, MixedSettings::default())
            .map_err(|error| error.message.to_string())?;
        let address = proxy.local_addr();
        self.proxy = Some(proxy);
        Ok(address)
    }

    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    fn start_tunnel(&mut self, envelope: &str) -> Result<SocketAddr, String> {
        self.tunnel = Some(TunEngine::start(envelope)?);
        self.envelope = Some(envelope.to_string());
        Ok(SocketAddr::from((Ipv4Addr::new(198, 18, 0, 1), 0)))
    }

    fn stop_runtime(&mut self) {
        #[cfg(not(target_os = "android"))]
        if let Some(mut proxy) = self.proxy.take() {
            proxy.stop();
        }
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        if let Some(mut tunnel) = self.tunnel.take() {
            tunnel.stop();
        }
    }

    /// Stops the engine; a kept TUN descriptor is closed too, which takes the interface (and on the Linux
    /// desktop its routes) down.
    pub fn stop(&mut self) {
        self.stop_runtime();
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        tun::detach();
        #[cfg(target_os = "linux")]
        super::tun_helper::release();
        self.node_id = None;
    }

    pub fn is_running(&self) -> bool {
        self.tunnel_running() || self.proxy_running()
    }

    /// Lets go of a TUN engine that ended by itself (Windows): its adapter, with the capture routes `0/1` and
    /// `128/1`, stays until it is stopped, and the one for the mesh alone makes an adapter with the same GUID. Answers
    /// whether there was one. A running engine, and the user's choice of TUN mode, stay as they are.
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    pub fn release_dead_tunnel(&mut self) -> bool {
        if self
            .tunnel
            .as_ref()
            .is_some_and(|tunnel| !tunnel.is_running())
        {
            self.stop_runtime();
            return true;
        }
        false
    }

    /// Whether the running engine carries mesh networks: one on a TUN interface does, the local proxy never does (its
    /// `capabilities.mesh` is false and it answers every `mesh_*` command with `unsupported`).
    pub fn carries_mesh(&self) -> bool {
        self.tunnel_running()
    }

    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    fn tunnel_running(&self) -> bool {
        self.running_tunnel().is_some()
    }

    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    pub(super) fn running_tunnel(&self) -> Option<&TunEngine> {
        self.tunnel.as_ref().filter(|tunnel| tunnel.is_running())
    }

    #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
    fn tunnel_running(&self) -> bool {
        false
    }

    #[cfg(not(target_os = "android"))]
    fn proxy_running(&self) -> bool {
        self.proxy.as_ref().is_some_and(LocalProxy::is_running)
    }

    #[cfg(target_os = "android")]
    fn proxy_running(&self) -> bool {
        false
    }

    /// One kernel control request to the running engine. With no engine running, the capture commands go to the
    /// kernel's capture viewer (`desktop_mitm::sessions::viewer_control`), so saved sessions open, and the session
    /// saved at the last stop stays on screen, while disconnected.
    fn control_bytes(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        if let Some(tunnel) = self.running_tunnel() {
            return tunnel.control_json(request);
        }
        if !self.is_running() {
            if let Some(answer) = desktop_mitm::sessions::viewer_control(request) {
                return answer;
            }
        }
        self.proxy_control(request)
    }

    #[cfg(not(target_os = "android"))]
    fn proxy_control(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        self.proxy
            .as_ref()
            .filter(|proxy| proxy.is_running())
            .ok_or("the engine is not running")?
            .control_json(request)
            .map_err(|error| error.message.to_string())
    }

    #[cfg(target_os = "android")]
    fn proxy_control(&self, _request: &[u8]) -> Result<Vec<u8>, String> {
        Err("the engine is not running".to_string())
    }

    /// Answers one activity page request (see [`activity_request`]) while the engine runs.
    /// A `mesh_status` answer loses the kernel 0.4 fields while that gate is closed
    /// ([`crate::backend::mesh::gate_status`]).
    pub fn control(&self, request: &serde_json::Value) -> Result<serde_json::Value, String> {
        let status = request.get("cmd").and_then(serde_json::Value::as_str) == Some("mesh_status");
        let request = activity_request(request)?;
        let answer = self.control_bytes(&request)?;
        let mut answer: serde_json::Value =
            serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
        if status {
            crate::backend::mesh::gate_status(&mut answer);
        }
        Ok(answer)
    }

    /// Answers one request the backend itself makes while the engine runs: the capture session storage and
    /// key, saved sessions, `reload_rules` and the decryption results. It skips [`activity_request`], so it
    /// must never carry a window's request as it came; windows go through [`Engine::control`].
    pub(crate) fn request(&self, request: &serde_json::Value) -> Result<serde_json::Value, String> {
        let request = serde_json::to_vec(request).map_err(|error| error.to_string())?;
        let answer = self.control_bytes(&request)?;
        serde_json::from_slice(&answer).map_err(|error| error.to_string())
    }

    /// The replay proxy's state (`start` none), or starts it afresh with HTTPS decryption on or off. Not one of the
    /// window's activity commands: only the backend asks, and the credentials stay in it.
    pub fn replay_proxy(&self, start: Option<bool>) -> Result<serde_json::Value, String> {
        let request = match start {
            None => serde_json::json!({ "cmd": "replay_proxy" }),
            Some(decrypt) => serde_json::json!({ "cmd": "start_replay_proxy", "decrypt": decrypt }),
        };
        let request = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        let answer = self.control_bytes(&request)?;
        serde_json::from_slice(&answer).map_err(|error| error.to_string())
    }

    /// What scripts posted since the last read (the kernel's `script_notifications`), while the engine runs.
    pub fn script_notifications(&self) -> Option<serde_json::Value> {
        let answer = self
            .control_bytes(br#"{"cmd":"script_notifications"}"#)
            .ok()?;
        serde_json::from_slice(&answer).ok()
    }

    /// The engine's Prometheus text (the kernel's `metrics` command) while it runs.
    pub fn metrics(&self) -> Option<String> {
        let answer = self.control_bytes(br#"{"cmd":"metrics"}"#).ok()?;
        let answer: serde_json::Value = serde_json::from_slice(&answer).ok()?;
        answer
            .get("text")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    }

    /// Sends the engine a `reset_network` request (see `network_watch`) while it runs; not an activity page
    /// command, so it skips [`activity_request`].
    pub fn reset_network(&self, reset: network_watch::Reset) -> Result<(), String> {
        self.control_bytes(&reset.request()).map(|_| ())
    }

    /// Reports the network under the engine (`set_network`, see `network_watch`) for its `subnet` groups.
    /// Engines without the command answer an error, which is ignored.
    pub fn set_network(&self, network: &NetworkFacts) -> Result<(), String> {
        self.control_bytes(&network.request()).map(|_| ())
    }

    /// The local proxy's address; none through a TUN interface, where traffic comes in through the device.
    #[cfg(not(target_os = "android"))]
    pub fn address(&self) -> Option<SocketAddr> {
        self.proxy.as_ref().map(LocalProxy::local_addr)
    }

    /// Android has no local proxy: traffic comes in through the VPN.
    #[cfg(target_os = "android")]
    pub fn address(&self) -> Option<SocketAddr> {
        None
    }

    /// The running configuration where the exit address cannot be probed through the engine's own listener: on
    /// a TUN interface the probe runs a short-lived local proxy on it ([`through_temporary_proxy`]).
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    pub fn probe_envelope(&self) -> Option<String> {
        self.envelope.clone().filter(|_| self.tunnel_running())
    }

    #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
    pub fn probe_envelope(&self) -> Option<String> {
        None
    }

    pub fn node_id(&self) -> Option<&str> {
        self.node_id.as_deref()
    }
}

/// Runs `probe` with the port of a local proxy started on `envelope` for as long as it takes, on a free
/// loopback port, then stops the proxy.
pub fn through_temporary_proxy<T>(
    envelope: &str,
    probe: impl FnOnce(u16) -> T,
) -> Result<T, String> {
    through_proxy_gated(envelope, super::mesh::ENABLED, probe)
}

/// [`through_temporary_proxy`] with the mesh release gate as a value (a test's). The running envelope may hold a mesh
/// outbound while the gate is open, so the probe's own engine needs `allow_mesh` true then.
pub(crate) fn through_proxy_gated<T>(
    envelope: &str,
    open: bool,
    probe: impl FnOnce(u16) -> T,
) -> Result<T, String> {
    let listen = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let envelope = super::mesh::allow_mesh_text(envelope, open)?;
    let mut proxy = LocalProxy::start(envelope.as_bytes(), listen, MixedSettings::default())
        .map_err(|error| error.message.to_string())
        .map_err(super::mesh::map_kernel_refusal)?;
    let result = probe(proxy.local_addr().port());
    proxy.stop();
    Ok(result)
}

/// Measures `url` through one node.
pub fn node_delay(nodes: &[NodeDescriptor], node_id: &str, url: &str) -> Result<Duration, String> {
    let envelope = envelope(nodes, node_id)?;
    measure_delay(envelope.as_bytes(), url, DELAY_TIMEOUT).map_err(|error| error.to_string())
}

/// Node checkup (节点体检) through one node: latency rounds and, when `options.throughput` is set, a
/// download with the latency under load. Only runs when the user starts it (docs/network-behavior.md).
pub fn node_checkup(
    nodes: &[NodeDescriptor],
    node_id: &str,
    options: &CheckupOptions,
) -> Result<CheckupReport, String> {
    let envelope = envelope(nodes, node_id)?;
    run_checkup(envelope.as_bytes(), options).map_err(|error| error.to_string())
}

/// The link other clients import for `node`; Snell gives a Surge proxy line.
pub fn share_link(node: &NodeDescriptor) -> Result<String, String> {
    node_import::outbound_json(node)
        .and_then(|outbound| node_import::share_link(&node.name, &outbound))
        .map_err(|error| format!("This node cannot be shared: {error}"))
}

/// Tests each listed node on its own, `DELAY_BATCH` at a time, in the order given.
pub fn node_delays(
    nodes: &[(String, Option<NodeDescriptor>)],
    url: &str,
) -> Vec<(String, Result<Duration, String>)> {
    let mut results = Vec::with_capacity(nodes.len());
    for batch in nodes.chunks(DELAY_BATCH) {
        let delays: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|(_, node)| {
                    scope.spawn(move || {
                        let node = node.as_ref().ok_or("the node is not in any subscription")?;
                        node_delay(std::slice::from_ref(node), &node.id, url)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|_| Err("delay test stopped".to_string()))
                })
                .collect()
        });
        results.extend(batch.iter().map(|(id, _)| id.clone()).zip(delays));
    }
    results
}

/// Tests every supported node and returns the fastest one with its delay: the fastest trunk node when one
/// answers, otherwise the fastest node.
pub fn fastest_node(nodes: &[NodeDescriptor], url: &str) -> Option<(String, Duration)> {
    let candidates: Vec<&NodeDescriptor> = nodes.iter().filter(|node| is_supported(node)).collect();
    let mut best: Option<(String, Duration)> = None;
    let mut best_trunk: Option<(String, Duration)> = None;
    for batch in candidates.chunks(DELAY_BATCH) {
        let (sender, receiver) = mpsc::channel();
        thread::scope(|scope| {
            for node in batch {
                let sender = sender.clone();
                scope.spawn(move || {
                    let result = node_delay(nodes, &node.id, url).ok();
                    let _ = sender.send((node.id.clone(), result));
                });
            }
        });
        drop(sender);
        for (id, delay) in receiver {
            if let Some(delay) = delay {
                let trunk = nodes.iter().any(|node| node.id == id && is_trunk(node));
                if trunk
                    && best_trunk
                        .as_ref()
                        .is_none_or(|(_, current)| delay < *current)
                {
                    best_trunk = Some((id.clone(), delay));
                }
                if best.as_ref().is_none_or(|(_, current)| delay < *current) {
                    best = Some((id, delay));
                }
            }
        }
    }
    best_trunk.or(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_engine_names_the_mesh_routes_the_adapter_carries() {
        use platform_windows::tun::CaptureRoute;
        let (routes, left_out) = mesh_routes(
            &[
                "10.144.144.5/24".to_string(),
                "198.18.0.2".to_string(),
                "not a route".to_string(),
                "10.0.0.0/8".to_string(),
                "fc00::/7".to_string(),
                "1.1.1.1/32".to_string(),
            ],
            &["198.18.0.2".to_string()],
        );
        assert_eq!(
            routes,
            [
                CaptureRoute::V4("10.0.0.0".parse().unwrap(), 8),
                CaptureRoute::V4("10.144.144.0".parse().unwrap(), 24),
                CaptureRoute::V4("198.18.0.2".parse().unwrap(), 32),
                CaptureRoute::V6("fc00::".parse().unwrap(), 7),
            ]
        );
        assert_eq!(left_out, ["1.1.1.1/32", "not a route"]);
    }

    /// Whatever the engine names, the adapter for the mesh alone never takes the machine's traffic: no default
    /// route, none of its halves, nothing wider than a mesh.
    #[cfg(windows)]
    #[test]
    fn the_adapter_for_the_mesh_alone_never_carries_a_default_route_or_its_halves() {
        let wide = [
            "0.0.0.0/0",
            "0.0.0.0/1",
            "128.0.0.0/1",
            "0.0.0.0/7",
            "::/0",
            "::/1",
            "8000::/1",
            "2000::/3",
            "fc00::/6",
        ]
        .map(String::from);
        let (routes, mut left_out) = mesh_routes(&wide, &[]);
        assert!(routes.is_empty(), "{routes:?}");
        left_out.sort();
        let mut expected = wide.to_vec();
        expected.sort();
        assert_eq!(left_out, expected);
    }

    /// The device for the mesh alone (Linux) takes the same routes as the Windows adapter, as CIDR text.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_engine_names_the_mesh_routes_the_device_carries() {
        let (routes, left_out) = mesh_routes(
            &[
                "10.144.144.5/24".to_string(),
                "198.18.0.2".to_string(),
                "not a route".to_string(),
                "10.0.0.0/8".to_string(),
                "fc00::/7".to_string(),
                "1.1.1.1/32".to_string(),
                "0.0.0.0/1".to_string(),
            ],
            &["198.18.0.2".to_string()],
        );
        assert_eq!(
            routes,
            ["10.0.0.0/8", "10.144.144.0/24", "198.18.0.2/32", "fc00::/7"]
        );
        assert_eq!(left_out, ["0.0.0.0/1", "1.1.1.1/32", "not a route"]);
    }

    /// Whatever the engine names, the device for the mesh alone never takes the machine's traffic (Linux).
    #[cfg(target_os = "linux")]
    #[test]
    fn the_device_for_the_mesh_alone_never_carries_a_default_route_or_its_halves() {
        let wide = [
            "0.0.0.0/0",
            "0.0.0.0/1",
            "128.0.0.0/1",
            "0.0.0.0/7",
            "::/0",
            "::/1",
            "8000::/1",
            "2000::/3",
            "fc00::/6",
        ]
        .map(String::from);
        let (routes, mut left_out) = mesh_routes(&wide, &[]);
        assert!(routes.is_empty(), "{routes:?}");
        left_out.sort();
        let mut expected = wide.to_vec();
        expected.sort();
        assert_eq!(left_out, expected);
    }

    /// An engine for the mesh alone that was never started answers nothing, changes nothing and has nothing to stop.
    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn a_mesh_only_engine_that_never_ran_does_nothing() {
        let mut mesh_only = MeshOnly::default();
        assert!(!mesh_only.is_running());
        assert!(!mesh_only.ended());
        assert!(mesh_only.dns_issues().is_empty());
        assert!(mesh_only
            .apply_routes()
            .is_ok_and(|work| work.applied.is_none() && work.dns.is_none()));
        assert!(mesh_only.request(&json!({ "cmd": "mesh_status" })).is_err());
        assert!(!mesh_only.stop());
        assert_eq!(mesh_only.failure_code(), "other");
    }

    /// A start that fails while the engine refuses the configuration is `config_rejected` (on Android too, where it is
    /// kept for the page); a system reason, or a configuration the engine takes, keeps its own code.
    #[cfg(any(target_os = "android", target_os = "linux", windows))]
    #[test]
    fn a_start_the_engine_refuses_is_a_rejected_configuration() {
        let refused = r#"{"schema_version":1,"unknown_field":true}"#;
        assert_eq!(start_failure_code("other", refused), "config_rejected");
        assert_eq!(start_failure_code("other", "not json"), "config_rejected");
        assert_eq!(
            start_failure_code("permission_denied", refused),
            "permission_denied"
        );
        let accepted = r#"{"schema_version":1,"profile_id":"p","outbound":{"type":"direct"}}"#;
        assert_eq!(start_failure_code("other", accepted), "other");
    }

    #[test]
    fn the_network_request_carries_what_is_known() {
        let addresses = vec![
            "192.168.1.5".parse().unwrap(),
            "2001:db8::5".parse().unwrap(),
        ];
        let wifi = on_demand::Network::Wifi(Some("Home \"5G\"".to_string()));
        let request: Value =
            serde_json::from_slice(&NetworkFacts::new(Some(&wifi), addresses).request()).unwrap();
        assert_eq!(
            request,
            json!({"cmd": "set_network", "type": "wifi", "ssid": "Home \"5G\"",
                   "addresses": ["192.168.1.5", "2001:db8::5"]})
        );
        let unknown = NetworkFacts::new(Some(&on_demand::Network::Other), Vec::new());
        assert_eq!(unknown.request(), br#"{"cmd":"set_network"}"#.to_vec());
        let hidden = NetworkFacts::new(Some(&on_demand::Network::Wifi(None)), Vec::new());
        assert_eq!(
            hidden.request(),
            br#"{"cmd":"set_network","type":"wifi"}"#.to_vec()
        );
        let withheld = NetworkFacts::new(Some(&on_demand::Network::WifiWithheld), Vec::new());
        assert_eq!(withheld, hidden);
    }

    #[test]
    fn anx_nodes_are_marked_with_the_origin_they_came_from() {
        let node = |protocol: Protocol, stamped: Option<&str>| NodeDescriptor {
            id: "n".into(),
            name: "n".into(),
            protocol,
            endpoint: control_domain::Endpoint {
                host: "203.0.113.7".into(),
                port: 443,
            },
            tags: Vec::new(),
            metadata: stamped
                .map(|value| MetadataEntry {
                    key: NODE_METADATA_ANX_LICENSE_ORIGIN.into(),
                    value: value.into(),
                })
                .into_iter()
                .collect(),
        };
        let origin_of = |node: &NodeDescriptor| {
            node.metadata
                .iter()
                .filter(|entry| entry.key == NODE_METADATA_ANX_LICENSE_ORIGIN)
                .map(|entry| entry.value.clone())
                .collect::<Vec<_>>()
        };
        // What the content claims is replaced by where it was fetched from.
        let mut nodes = vec![
            node(Protocol::Anx, Some("https://other.example")),
            node(Protocol::Shadowsocks, None),
        ];
        mark_license_origin(&mut nodes, "https://Panel.Example/s/token");
        assert_eq!(origin_of(&nodes[0]), ["https://panel.example"]);
        assert!(origin_of(&nodes[1]).is_empty());
        // A file or pasted links: no origin, so no license.
        mark_license_origin(&mut nodes, "/home/user/nodes.txt");
        assert!(origin_of(&nodes[0]).is_empty());
    }

    #[test]
    fn no_licenses_without_a_store() {
        assert!(anx_licenses(None).is_empty());
    }

    #[test]
    fn licenses_live_in_the_data_directory() {
        let dir = std::path::Path::new("/var/lib/anixops-net");
        assert_eq!(
            license_dir(dir),
            std::path::PathBuf::from("/var/lib/anixops-net/anx-license")
        );
    }

    const LINK: &str = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.99:11111#HK";

    #[test]
    fn reports_a_missing_node_in_a_batch_delay_test() {
        let results = node_delays(&[("gone".to_string(), None)], "http://127.0.0.1:9/");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].0, "gone");
        assert!(results[0].1.is_err());
    }

    #[test]
    fn picks_the_marked_trunk_node_by_default() {
        let text = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.99:11111#JP%20direct\n\
            #anixops:path=trunk\n\
            ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.9:11111#SH%20CN2";
        let nodes = parse_nodes(text).unwrap();
        let trunk: Vec<_> = nodes.iter().map(is_trunk).collect();
        assert_eq!(trunk, [false, true]);
        assert_eq!(choose_node(&nodes, None).unwrap().id, nodes[1].id);
        assert_eq!(choose_node(&nodes, Some("gone")).unwrap().id, nodes[1].id);
        // A node the user picked stays picked.
        assert_eq!(
            choose_node(&nodes, Some(&nodes[0].id)).unwrap().id,
            nodes[0].id
        );
        // Without a mark the first node stays the default.
        let plain = parse_nodes(LINK).unwrap();
        assert_eq!(choose_node(&plain, None).unwrap().id, plain[0].id);
    }

    #[test]
    fn shares_a_node_as_the_link_it_came_from() {
        let node = &parse_nodes(LINK).unwrap()[0];
        let link = share_link(node).unwrap();
        assert!(link.starts_with("ss://"), "{link}");
        assert_eq!(parse_nodes(&link).unwrap()[0].endpoint, node.endpoint);
    }

    #[test]
    fn activity_requests_only_read_and_close_connections() {
        assert!(activity_request(&serde_json::json!({"cmd": "connections"})).is_ok());
        assert!(activity_request(&serde_json::json!({"cmd": "close_all"})).is_ok());
        assert!(activity_request(&serde_json::json!({"cmd": "rule_sets"})).is_ok());
        assert!(
            activity_request(&serde_json::json!({"cmd": "export_capture", "format": "har"}))
                .is_ok()
        );
        assert!(activity_request(&serde_json::json!({"cmd": "select", "group": "a"})).is_err());
        // The mesh gates, closed: nothing `mesh_*` with the 组网 gate closed, the 0.4 commands alone with the 0.4 gate.
        assert!(mesh_command_gated("mesh_status", false, false));
        assert!(mesh_command_gated("mesh_join", false, true));
        assert!(!mesh_command_gated("mesh_status", true, false));
        assert!(!mesh_command_gated("mesh_set_paths", true, false));
        assert!(!mesh_command_gated("traffic", false, false));
        for command in crate::backend::mesh::V04_COMMANDS {
            assert!(mesh_command_gated(command, true, false), "{command}");
            assert!(!mesh_command_gated(command, true, true), "{command}");
        }
        // 组网 as the build has it (`mesh::ENABLED`).
        assert_eq!(
            activity_request(&serde_json::json!({"cmd": "mesh_status"})).is_ok(),
            crate::backend::mesh::ENABLED
        );
        assert_eq!(
            activity_request(&serde_json::json!({"cmd": "mesh_join", "network": "office"})).is_ok(),
            crate::backend::mesh::ENABLED
        );
        // Kernel 0.4 commands need the second gate as well.
        for command in crate::backend::mesh::V04_COMMANDS {
            assert!(ACTIVITY_COMMANDS.contains(&command), "{command}");
            assert_eq!(
                activity_request(&serde_json::json!({ "cmd": command })).is_ok(),
                crate::backend::mesh::V04_ENABLED,
                "{command}"
            );
        }
        // The secret is the backend's: a window never saves a network itself.
        assert!(activity_request(&serde_json::json!({"cmd": "mesh_save_network"})).is_err());
        assert!(activity_request(&serde_json::json!({"cmd": "mesh_remove_network"})).is_err());
        assert!(Engine::default()
            .control(&serde_json::json!({"cmd": "traffic"}))
            .is_err());
    }

    #[test]
    fn windows_may_read_decryption_results_but_not_backend_commands() {
        // The decryption list asks through `runtime_control` on the Linux desktop.
        assert!(activity_request(&json!({"cmd": "mitm_hosts"})).is_ok());
        assert!(activity_request(&json!({"cmd": "clear_mitm_hosts"})).is_ok());
        // Only the backend names the session storage and key, picks saved sessions and reloads rules.
        for command in [
            desktop_mitm::sessions::STORAGE_COMMAND,
            "capture_sessions",
            "save_capture",
            "load_capture",
            "delete_capture",
            "reload_rules",
            "replay_proxy",
            "start_replay_proxy",
        ] {
            assert!(
                activity_request(&json!({ "cmd": command })).is_err(),
                "{command}"
            );
        }
    }

    #[test]
    fn backend_requests_reach_the_engine_without_the_window_list() {
        // A stopped engine answers that it is not running, not that the command is unavailable.
        let error = Engine::default()
            .request(&json!({"cmd": "reload_rules", "rules": []}))
            .unwrap_err();
        assert_eq!(error, "the engine is not running");
        let refused = Engine::default()
            .control(&json!({"cmd": "reload_rules", "rules": []}))
            .unwrap_err();
        assert!(refused.contains("is not available"), "{refused}");
    }

    #[test]
    fn parses_pasted_links_and_names_protocols() {
        let nodes = parse_nodes(LINK).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(protocol_name(&nodes[0].protocol), "shadowsocks");
        assert_eq!(
            protocol_name(&Protocol::Other("Mieru2".to_string())),
            "mieru2"
        );
        assert!(parse_nodes("not a subscription").is_err());
    }

    #[test]
    fn chooses_a_supported_node() {
        let nodes = parse_nodes(LINK).unwrap();
        let chosen = choose_node(&nodes, Some("missing")).map(|node| node.id.clone());
        if is_supported(&nodes[0]) {
            assert_eq!(chosen, Some(nodes[0].id.clone()));
            assert!(envelope(&nodes, &nodes[0].id)
                .unwrap()
                .contains("\"outbound\""));
        } else {
            assert_eq!(chosen, None);
        }
        assert!(envelope(&nodes, "missing").is_err());
    }

    #[test]
    fn a_stopped_engine_reports_nothing() {
        let mut engine = Engine::default();
        assert!(!engine.is_running());
        engine.stop();
        assert_eq!(engine.address(), None);
        assert_eq!(engine.node_id(), None);
    }
}
