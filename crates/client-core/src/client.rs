//! Shared client commands and background work for the native desktop services and the Android JNI bridge.
//! [`Client::invoke`] dispatches commands by name and accepts JSON arguments.
//!
//! What the platform does itself (the system VPN, the shared Downloads folder, the key store, the current
//! network, system notifications) sits behind [`Platform`].

pub mod agent;
pub mod cli;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
#[cfg(any(target_os = "linux", windows))]
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use app_log::Level as LogLevel;
use app_notifications::{Notice, Settings as NotificationSettings};
use client_health::Health;
use desktop_mitm::mappings;
use desktop_mitm::plugins;
use engine_embedded::checkup::{CheckupOptions, CheckupReport};
use on_demand::{Action as OnDemandAction, Settings as OnDemandSettings};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use subscription_meta::ResponseMeta;

use crate::backend::engine;
use crate::backend::engine::NetworkFacts;
use crate::backend::mesh;
#[cfg(windows)]
use crate::backend::mesh_dns;
#[cfg(windows)]
use crate::backend::mesh_firewall;
use crate::backend::mesh_only;
use crate::backend::session::{LocalSession, UserSession};
use crate::backend::state::{RoutingMode, Store};
use crate::backend::system_proxy::Desktop;
#[cfg(not(target_os = "android"))]
use crate::backend::trust;
use crate::backend::{
    autostart, format_delay, Backend, DnsPreset, OperationResult, PreferencesInput, PASTED_LOCATION,
};
use crate::refusal;

/// The network a [`Platform`] reports.
pub use on_demand::Network;

/// How often the nodes are tested for the fastest one while `auto_select_fastest` is on.
const AUTO_FASTEST_EVERY: Duration = Duration::from_secs(30 * 60);
/// How many times in a row the engine is started again after it stopped by itself.
const RECOVER_TRIES: u32 = 3;

/// How one automatic recovery try ended ([`Client::recover_once`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recovery {
    /// The engine runs again (or already did).
    Done,
    /// The engine could not be started; the next try may follow.
    Failed,
    /// The user disconnected or switched recovery off meanwhile: nothing was started and no try follows.
    Abandoned,
}
/// The URL the delay tests fetch, as on Windows.
const DELAY_URL: &str = "https://www.gstatic.com/generate_204";
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// The network watch reads the Wi-Fi name every this many samples (`network_watch::POLL` apart) besides on a
/// path change.
const NETWORK_READ_EVERY: u32 = 10;
const UNAVAILABLE: &str = if cfg!(target_os = "android") {
    "Not available on Android yet"
} else {
    "Not available on Linux yet"
};
/// A subscription from a file or pasted links has no link to update from.
const NOT_UPDATABLE: &str = "error.not_updatable";

const NO_DOWNLOADS: &str = "this platform has no shared Downloads folder";

/// How often the engine for the mesh alone is asked for its routes (R23: 2 s).
#[cfg(any(target_os = "android", target_os = "linux", windows))]
const MESH_ROUTES_POLL: Duration = Duration::from_secs(2);
/// The least time between two applications of new routes.
#[cfg(target_os = "android")]
const MESH_ROUTES_GAP: Duration = Duration::from_secs(1);

/// What the LAN share commands answer where there is no share (Android).
#[cfg(target_os = "android")]
const LAN_SHARE_UNAVAILABLE: &str = "LAN share is not available on this platform";

/// What the certificate commands answer where the session keeps no certificate store of the user's own.
#[cfg(all(any(windows, test), not(target_os = "android")))]
const NO_USER_STORE: &str = "this session keeps no certificate store of the current user";

/// Commands the Windows client has and this backend does not; the interface hides their controls.
const WINDOWS_ONLY: &[&str] = &[
    "configure_script_runtime",
    "clear_script_runtime",
    "install_certificate",
    "remove_certificate",
    "install_driver",
    "remove_driver",
];

/// Addresses, routes, DNS and MTU of the VPN interface, as the iOS client's `TunnelInterface.proxy`: the
/// userspace stack answers on any address, and DNS to 198.18.0.2 is answered by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelInterface {
    pub addresses: Vec<String>,
    pub routes: Vec<String>,
    pub dns_servers: Vec<String>,
    pub mtu: u32,
}

impl TunnelInterface {
    pub fn proxy() -> Self {
        let owned = |values: &[&str]| values.iter().map(|value| value.to_string()).collect();
        Self {
            addresses: owned(&["198.18.0.1/24", "fd00:4e43::1/64"]),
            routes: owned(&["0.0.0.0/0", "::/0"]),
            dns_servers: owned(&["198.18.0.2"]),
            mtu: 1500,
        }
    }

    /// The interface while the engine runs for the mesh alone (mesh-status.md, 只开组网): the proxy's addresses and
    /// MTU, only the mesh routes, and the tunnel's DNS while internal domain names are on
    /// ([`mesh::Tunnel::routes_and_dns`]). `None` (no answer yet, as right after the start) routes nothing.
    pub fn mesh(tunnel: Option<&mesh::Tunnel>) -> Self {
        let (routes, dns_servers) = mesh::Tunnel::routes_and_dns(tunnel);
        Self {
            routes,
            dns_servers,
            ..Self::proxy()
        }
    }
}

/// How a platform runs the engine for the mesh alone (组网 while the proxy is off, mesh-status.md 只开组网).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshOnlyHost {
    /// It does not: saving or joining a network starts nothing.
    None,
    /// The system VPN, kept open for the mesh alone with only the mesh's routes (Android).
    SystemVpn,
    /// An adapter or device of the engine's own, made by the core where it runs with the rights for that: the Windows
    /// service on a Wintun adapter, the Linux daemon (root) on a TUN device. On Windows the proxy and the mesh alone take
    /// turns on the one adapter; on Linux the device of the mesh alone is the engine's, apart from the proxy's.
    OwnAdapter,
}

/// What the platform does for the client. The defaults are a desktop without a system VPN, a key store or a
/// network reader; every method may be called from any thread.
pub trait Platform: Send + Sync + 'static {
    /// How the engine for the mesh alone runs here ([`MeshOnlyHost`]). The system VPN is the platform's own; on
    /// Windows and Linux the core makes the adapter or device itself, which only the platform that runs in the service
    /// or the daemon says ([`MeshOnlyHost::OwnAdapter`]: a platform that does not (a test's) must never make a Wintun
    /// adapter or a TUN device); elsewhere there is none.
    fn mesh_only_host(&self) -> MeshOnlyHost {
        if self.has_system_vpn() {
            MeshOnlyHost::SystemVpn
        } else {
            MeshOnlyHost::None
        }
    }

    /// Whether traffic goes through a system VPN ([`Platform::open_tunnel`]) instead of a local proxy. Not whether the
    /// mesh runs without the proxy: that is [`Platform::mesh_only_host`].
    fn has_system_vpn(&self) -> bool {
        false
    }

    /// Opens the system VPN and hands back its TUN descriptor (Android's VpnService). May wait for the user to
    /// allow the VPN.
    fn open_tunnel(&self, interface: &TunnelInterface) -> Result<i32, String> {
        let _ = interface;
        Err("this platform has no system VPN".to_string())
    }

    /// Closes the system VPN again.
    fn close_tunnel(&self) {}

    /// Closes the system VPN while the Wi-Fi rules are on, which may have to connect again by themselves on the
    /// next network: the platform keeps what lets them (Android: the VPN service stays in the foreground,
    /// waiting for the network, so the process is neither frozen nor stopped). As [`Platform::close_tunnel`]
    /// by default.
    fn close_tunnel_for_rules(&self) {
        self.close_tunnel();
    }

    /// Puts a text file where the user can open it from the system settings (Android: Downloads) and returns
    /// where it went.
    fn save_to_downloads(&self, name: &str, contents: &str) -> Result<String, String> {
        let _ = (name, contents);
        Err(NO_DOWNLOADS.to_string())
    }

    /// As [`Platform::save_to_downloads`], but a file of the same name the app saved earlier is replaced instead
    /// of kept next to the new one (the decryption root, saved again each time decryption is turned on).
    fn replace_in_downloads(&self, name: &str, contents: &str) -> Result<String, String> {
        self.save_to_downloads(name, contents)
    }

    /// Puts a binary file, given as base64, in the same place as [`Platform::save_to_downloads`] and returns
    /// where it went.
    fn save_base64_to_downloads(
        &self,
        name: &str,
        mime_type: &str,
        data_base64: &str,
    ) -> Result<String, String> {
        let _ = (name, mime_type, data_base64);
        Err(NO_DOWNLOADS.to_string())
    }

    /// The key that seals saved capture sessions, as base64, kept by the platform's key store (Android: the
    /// Keystore), made on first use.
    fn capture_session_key(&self) -> Result<String, String> {
        Err("this platform keeps the capture session key itself".to_string())
    }

    /// The key that seals the saved mesh networks file, as base64, kept by the platform's key store (Android: the
    /// Keystore, its own key beside the capture session key), made on first use.
    fn mesh_file_key(&self) -> Result<String, String> {
        Err("this platform keeps the mesh networks file key itself".to_string())
    }

    /// The network the device is on, for the Wi-Fi rules; `ask` asks for the permission that reveals the
    /// Wi-Fi name when it is withheld. `None` where the platform does not read it (Linux desktop).
    fn current_network(&self, ask: bool) -> Option<Network> {
        let _ = ask;
        None
    }

    /// Shows one system notification; one the system refuses is dropped.
    fn post_notice(&self, notice: &Notice) {
        let _ = notice;
    }

    /// Asks the user, in a window of the client, to confirm an action an AI tool asked for
    /// (docs/mcp-desktop.md §6). The window shows the confirmation and answers once the user chose, or after
    /// `client_mcp::agent::CONFIRMATION_TIMEOUT` without a choice. An error: no window can ask the user.
    fn confirm_action(
        &self,
        action: &client_mcp::Action,
    ) -> Result<client_mcp::agent::Confirmation, String> {
        let _ = action;
        Err("no window of AnixOps Net is open to confirm it".to_string())
    }
}

/// Where the client keeps its data and which program autostart starts.
pub struct Config {
    pub dir: PathBuf,
    pub executable: PathBuf,
    /// The client runs in a system service or daemon (as SYSTEM or root) that windows of other users drive,
    /// not in the user's own process. It then opens no path a window names (`import_subscription`): the
    /// window reads the file as the user and sends its content (`import_subscription_text`).
    pub shared_service: bool,
}

/// The backend, its health record and what the commands keep between calls.
pub struct Client {
    backend: Arc<Mutex<Backend>>,
    health: Arc<Health>,
    platform: Arc<dyn Platform>,
    /// The capture session key once read, so the key store is asked once per run.
    session_key: Mutex<Option<desktop_mitm::sessions::SessionKey>>,
    /// `anixops://` links the interface has not read yet (`take_app_links`).
    links: Mutex<Vec<String>>,
    /// What each node's last delay test said (`None`: no answer), by node id. Kept for as long as the core
    /// runs, so that every window shows the same delays and a window that is opened again still has them.
    delays: Mutex<HashMap<String, Option<u64>>>,
    /// AI tools: until when each kind of action is allowed without asking (「15 分钟内允许此类操作」), and the
    /// last requests with their outcome (`agent_access_log`). Kept while the core runs, never saved or sent.
    agent: Mutex<agent::AgentMemory>,
    /// See [`Config::shared_service`].
    shared_service: bool,
    /// Gateway mode (Windows, Linux): in memory only, off after every start and disconnect.
    gateway: Mutex<crate::backend::gateway::Gateway>,
    /// Bumped, under the gateway's lock, by every [`Client::gateway_off`]: a switch-on that began before one (and was
    /// checked against a connection that is going away) is refused instead of applying the gateway to a teardown.
    gateway_generation: AtomicU64,
    /// Counts the starts of the engine for the mesh alone; a route watch ends once a newer start began
    /// ([`Client::watch_mesh_routes`]).
    #[cfg(target_os = "android")]
    mesh_watch: Arc<AtomicU64>,
    /// Connects in flight (Windows, Linux): the engine for the mesh alone is not started meanwhile, since the proxy's
    /// engine is about to take its adapter ([`Client::settle_mesh`]).
    #[cfg(any(target_os = "linux", windows))]
    mesh_connecting: AtomicUsize,
    /// The service is stopping (Windows, Linux): the engine for the mesh alone is not started again.
    #[cfg(any(target_os = "linux", windows))]
    mesh_ending: AtomicBool,
    /// Held for the whole of a TUN mode switch ([`Client::switch_tun_mode`]), which stops the engine and starts
    /// it again in steps with the backend let go between them. The snapshot and the overview wait for it, so
    /// that nobody reads the new switch beside the stopped engine; the switch answers only once connected again.
    tun_switch: Mutex<()>,
}

/// The wait before the Wi-Fi rules try a connect again after its `failures`-th failure in a row, or `None` to stop:
/// a refusal that certainly repeats (the mesh release gate) is not retried.
fn on_demand_retry_wait(error: &str, failures: u32) -> Option<Duration> {
    if crate::backend::mesh::is_gated_refusal(error) {
        return None;
    }
    on_demand::retry::after(failures)
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A connect in flight, counted for as long as it is held (Windows, Linux; [`Client::settle_mesh`]).
#[cfg(any(target_os = "linux", windows))]
struct Connecting<'a>(&'a AtomicUsize);

#[cfg(any(target_os = "linux", windows))]
impl<'a> Connecting<'a> {
    fn enter(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}

#[cfg(any(target_os = "linux", windows))]
impl Drop for Connecting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What the supervisor last told the firewall rules (Windows), so that the kernel's slow calls run when an engine on
/// the mesh adapter starts or stops, when the joined networks or their ports change, and about every 30 s while
/// rules are missing ([`mesh_firewall::retry_due`]).
#[cfg(windows)]
#[derive(Default)]
struct MeshFirewallSync {
    up: bool,
    /// The joined networks could not be read the last time, and it was logged.
    read_failed: bool,
    ports: Vec<(String, Vec<u16>)>,
    polls: u32,
}

#[cfg(windows)]
impl MeshFirewallSync {
    fn sync(&mut self, client: &Client, up: bool, log_path: &Path) {
        if client.mesh_ending.load(Ordering::Acquire) {
            return;
        }
        let log = |message: &str| {
            let _ = app_log::append(log_path, app_log::Level::Info, &format!("mesh: {message}"));
        };
        if !up {
            if self.up {
                mesh_firewall::clear(&log);
                self.up = false;
                self.ports.clear();
            }
            self.polls = 0;
            return;
        }
        let retry = mesh_firewall::retry_due(&mut self.polls);
        let ports = match client.backend().mesh_listen_ports() {
            Ok(ports) => ports,
            Err(error) => {
                // A read that fails now says nothing about what is joined: the rules in place (the inbound block
                // above all) stay, and the networks are asked again at the next poll.
                if retry || !self.read_failed {
                    log(&format!(
                        "firewall rules: the networks are unreadable, the rules stay as they are: {error}"
                    ));
                }
                self.read_failed = true;
                return;
            }
        };
        self.read_failed = false;
        if self.up && !retry && ports == self.ports {
            return;
        }
        self.up = true;
        self.ports = ports;
        mesh_firewall::update(&self.ports, mesh_dns::ADAPTER_NAME, &log);
    }
}

impl Client {
    /// Opens the saved state, starts the health record and the metrics endpoint, connects when the user asked
    /// for that at start (only without a system VPN, which needs the user's consent in the window) and watches
    /// the network. Call [`Client::start_background`] once the platform can post notifications.
    pub fn open(config: Config, platform: Arc<dyn Platform>) -> Arc<Self> {
        let session = LocalSession::new(
            Desktop::from_env(),
            // Android has no login entries; the Windows one is not an XDG autostart file.
            if cfg!(any(target_os = "android", windows)) {
                None
            } else {
                autostart::autostart_dir()
            },
            config.executable.clone(),
        );
        Self::open_with_session(config, platform, Box::new(session))
    }

    /// As [`Client::open`], for a client that does not run in the user's own session (a system service):
    /// `session` reaches the user's proxy settings and login entry for it.
    pub fn open_with_session(
        config: Config,
        platform: Arc<dyn Platform>,
        session: Box<dyn UserSession>,
    ) -> Arc<Self> {
        let Config {
            dir,
            executable,
            shared_service,
        } = config;
        let health = Health::start(
            &dir,
            crate::backend::PLATFORM,
            env!("CARGO_PKG_VERSION"),
            std::env::current_exe().unwrap_or_else(|_| executable.clone()),
        );
        // Sessions expire after a week even when the engine does not run to delete them.
        desktop_mitm::sessions::purge(
            &crate::backend::capture_dir(&dir).join("sessions"),
            desktop_mitm::sessions::now_ms(),
        );
        // Android seals the saved mesh networks with a Keystore key; the backend may read them as it opens.
        #[cfg(target_os = "android")]
        {
            let platform = platform.clone();
            mesh::set_key_source(Box::new(move || {
                let key = desktop_mitm::capture::decode_base64(&platform.mesh_file_key()?)?;
                desktop_mitm::sessions::SessionKey::new(
                    &key,
                    desktop_mitm::sessions::Protection::Keystore,
                )
            }));
        }
        let backend = Backend::open(Store::new(dir), session);
        let gateway_dir = backend.lan_share_dir();
        let auto_connect = backend.auto_connect();
        let shared = Arc::new(Mutex::new(backend));
        // The endpoint skips the engine while another command holds the backend, rather than waiting on it.
        let probe = Arc::downgrade(&shared);
        health.serve_metrics(Arc::new(move || {
            let Some(backend) = probe.upgrade() else {
                return (None, false);
            };
            let guard = backend.try_lock();
            match guard {
                Ok(backend) => backend.metrics(),
                Err(_) => (None, false),
            }
        }));
        let client = Arc::new(Self {
            backend: shared,
            health,
            platform,
            session_key: Mutex::new(None),
            links: Mutex::new(Vec::new()),
            delays: Mutex::new(HashMap::new()),
            agent: Mutex::new(agent::AgentMemory::default()),
            shared_service,
            gateway: Mutex::new(crate::backend::gateway::Gateway::new(gateway_dir)),
            gateway_generation: AtomicU64::new(0),
            #[cfg(target_os = "android")]
            mesh_watch: Arc::new(AtomicU64::new(0)),
            #[cfg(any(target_os = "linux", windows))]
            mesh_connecting: AtomicUsize::new(0),
            #[cfg(any(target_os = "linux", windows))]
            mesh_ending: AtomicBool::new(false),
            tun_switch: Mutex::new(()),
        });
        if auto_connect && !client.platform.has_system_vpn() {
            let starting = client.clone();
            thread::spawn(move || {
                // TUN mode asks for the password at login; refused, the client stays disconnected.
                let _ = starting.connect_through_tunnel();
            });
        }
        client.start_network_watch();
        client
    }

    /// Starts the subscription updates, the Wi-Fi rules (where the platform reads the network) and the monitor
    /// that counts traffic and posts notifications.
    pub fn start_background(self: &Arc<Self>) {
        self.start_subscription_updates();
        self.start_on_demand();
        self.start_monitor();
        self.start_mesh_host();
        self.start_gateway_watch();
    }

    /// Call when the user's session becomes reachable after the client was opened (a window connected to
    /// the service): what was waiting for it, the system proxy of a connection made earlier, is done now.
    pub fn session_arrived(&self) {
        self.backend().session_arrived();
    }

    /// Puts the desktop's proxy settings back; call when the app exits. On Windows and Linux the engine for the mesh alone
    /// goes too, with its adapter or device, routes and name resolution; on Windows then the firewall rules of the joined
    /// networks (the service stops them last: while an engine runs they keep mesh members from its other services), on
    /// Linux the inbound guard goes with the engine.
    pub fn shutdown(&self) {
        #[cfg(any(target_os = "linux", windows))]
        self.mesh_ending.store(true, Ordering::Release);
        self.gateway_off();
        self.backend().shutdown();
        #[cfg(windows)]
        self.drop_mesh_firewall();
    }

    /// The host side of the gateway: the interfaces and settings of this machine. `None` where the platform has no
    /// gateway mode.
    #[cfg(target_os = "linux")]
    fn gateway_host() -> Option<Box<dyn crate::backend::gateway::Host>> {
        Some(Box::new(crate::backend::gateway_linux::LinuxHost))
    }

    #[cfg(windows)]
    fn gateway_host() -> Option<Box<dyn crate::backend::gateway::Host>> {
        Some(Box::new(crate::backend::gateway_windows::WindowsHost))
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn gateway_host() -> Option<Box<dyn crate::backend::gateway::Host>> {
        None
    }

    fn gateway_conditions(&self) -> crate::backend::gateway::Conditions {
        let backend = self.backend();
        crate::backend::gateway::Conditions {
            connected: backend.engine_running(),
            tun: backend.tun_engine_up(),
        }
    }

    /// What the gateway page shows (`gateway_status`).
    pub fn gateway_status(&self) -> Result<Value, String> {
        let host = Self::gateway_host().ok_or_else(|| UNAVAILABLE.to_string())?;
        self.gateway_reconcile();
        let conditions = self.gateway_conditions();
        // The firewall tools can take seconds: they run after the gateway's lock is let go.
        let (mut status, ask) =
            lock(&self.gateway).status_without_firewall(host.as_ref(), conditions);
        if let Some((lans, tunnels)) = ask {
            status.firewall = host.firewall(&lans, &tunnels);
        }
        Ok(status.to_json())
    }

    /// Turns the gateway on or off (`set_gateway`) and answers the status.
    pub fn set_gateway(&self, on: bool) -> Result<Value, String> {
        let host = Self::gateway_host().ok_or_else(|| UNAVAILABLE.to_string())?;
        self.backend().log(
            LogLevel::Info,
            &format!("gateway mode switch to {on} asked"),
        );
        let generation = self.gateway_generation.load(Ordering::Acquire);
        let result = if on {
            // Checked again with the gateway's lock held: a teardown (`gateway_off`) holds it while it bumps the
            // generation, so either it ran before this check and the generation shows it, or it runs after the gateway
            // is on and puts everything back.
            let mut gateway = lock(&self.gateway);
            let reason = if self.gateway_generation.load(Ordering::Acquire) != generation {
                Some("not_connected")
            } else {
                self.gateway_conditions().reason(host.privileged())
            };
            match reason {
                Some("not_connected") => Err(refusal::coded(
                    "error.gateway_not_connected",
                    "connect first: gateway mode needs a connection",
                )),
                Some("needs_tun") => Err(refusal::coded(
                    "error.gateway_needs_tun",
                    "gateway mode needs TUN mode",
                )),
                Some(_) => Err(refusal::coded(
                    "error.gateway_no_privilege",
                    "this program may not change the forwarding settings",
                )),
                None => gateway.enable(host.as_ref()),
            }
        } else {
            lock(&self.gateway).disable(host.as_ref())
        };
        let (level, outcome) = match &result {
            Ok(()) => (LogLevel::Info, format!("gateway mode switch to {on} done")),
            Err(error) => (
                LogLevel::Error,
                format!("gateway mode switch to {on} refused: {error}"),
            ),
        };
        self.backend().log(level, &outcome);
        result?;
        self.gateway_status()
    }

    /// Puts everything the gateway changed back (a disconnect, a TUN switch, the end of the service).
    fn gateway_off(&self) {
        let Some(host) = Self::gateway_host() else {
            return;
        };
        let result = {
            let mut gateway = lock(&self.gateway);
            self.gateway_generation.fetch_add(1, Ordering::AcqRel);
            gateway.disable(host.as_ref())
        };
        if let Err(error) = result {
            self.backend().log(LogLevel::Error, &error);
        }
    }

    /// Ends the gateway when what it needs is gone (the engine stopped, TUN mode went off), takes up what a crash left,
    /// and applies it anew when the local interfaces or the TUN device changed.
    fn gateway_reconcile(&self) {
        let Some(host) = Self::gateway_host() else {
            return;
        };
        let conditions = self.gateway_conditions();
        let outcome = {
            let mut gateway = lock(&self.gateway);
            if !gateway.is_on() && !gateway.leftovers() {
                return;
            }
            if gateway.is_on() && conditions.reason(host.privileged()).is_none() {
                gateway.keep(host.as_ref()).map(|_| ())
            } else {
                gateway.disable(host.as_ref())
            }
        };
        if let Err(error) = outcome {
            self.backend().log(LogLevel::Error, &error);
        }
    }

    fn start_gateway_watch(self: &Arc<Self>) {
        if Self::gateway_host().is_none() {
            return;
        }
        let client = self.clone();
        let _ = thread::Builder::new()
            .name("gateway".into())
            .spawn(move || loop {
                client.gateway_reconcile();
                thread::sleep(Duration::from_secs(2));
            });
    }

    /// Keeps the `anixops://` links among `urls` for the interface; answers whether there were any, so the
    /// caller can bring the window forward and tell the interface to read them.
    pub fn receive_app_links(&self, urls: Vec<String>) -> bool {
        let urls: Vec<String> = urls
            .into_iter()
            .filter(|url| url.to_ascii_lowercase().starts_with("anixops:"))
            .collect();
        if urls.is_empty() {
            return false;
        }
        lock(&self.links).extend(urls);
        true
    }

    fn backend(&self) -> MutexGuard<'_, Backend> {
        lock(&self.backend)
    }

    /// Answers one interface command: `args` is the command's argument object (`{}` or `null` when it takes
    /// none), the answer what the interface expects back. Blocks, sometimes for long (downloads, delay tests,
    /// the VPN consent dialog): call it off the UI thread.
    pub fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        let args = if args.is_null() {
            Value::Object(serde_json::Map::new())
        } else {
            args
        };
        // What every window decides the same way (`view.` commands) needs nothing of this client.
        if let Some(answer) = client_view::invoke(command, &args) {
            return answer;
        }
        match handler(command) {
            Some(handler) => handler(self, args),
            None if WINDOWS_ONLY.contains(&command) => Err(UNAVAILABLE.to_string()),
            None => Err(format!("unknown command {command}")),
        }
    }

    /// Where the platform carries traffic through a system VPN, or the desktop is in TUN mode, opens it
    /// first so the engine has its TUN device.
    fn open_tunnel(&self) -> Result<(), String> {
        if self.platform.has_system_vpn() {
            return self.open_system_tunnel();
        }
        if !self.backend().tun_mode() {
            return Ok(());
        }
        self.open_helper_tunnel()
    }

    /// Linux desktop TUN mode: the polkit helper makes the device (the desktop asks for the administrator
    /// password) and the engine runs on it. A device already open is kept.
    #[cfg(target_os = "linux")]
    fn open_helper_tunnel(&self) -> Result<(), String> {
        if engine::tunnel_attached() {
            return Ok(());
        }
        self.backend().stop_engine();
        // Fake-IP needs the system's DNS queries to reach the engine through the device.
        let fake_ip = desktop_dns::custom::current().is_ok_and(|saved| saved.fake_ip);
        let (fd, dns_warning) =
            crate::backend::tun_helper::open(TunnelInterface::proxy().mtu, fake_ip)?;
        // A failed DNS step leaves the TUN up; Fake-IP is then not in effect (`tun_helper::fake_ip_in_effect`).
        if let Some(warning) = dns_warning {
            self.backend().log(app_log::Level::Warn, &warning);
        }
        engine::attach_tunnel(fd);
        Ok(())
    }

    /// Windows TUN mode: nothing to open ahead, the engine makes its own Wintun adapter when it starts
    /// (`backend::tun`). The core runs in the system service, which may create one.
    #[cfg(windows)]
    fn open_helper_tunnel(&self) -> Result<(), String> {
        if engine::tunnel_attached() {
            return Ok(());
        }
        self.clear_mesh_leftovers();
        self.backend().stop_engine();
        engine::attach_tunnel();
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn open_helper_tunnel(&self) -> Result<(), String> {
        Err(UNAVAILABLE.to_string())
    }

    /// Keeps a live descriptor; one whose VPN was taken away (another VPN, or the system settings) is dropped
    /// and the VPN opened again.
    /// The interface the engine ran for the mesh alone on carries only the mesh routes: it is opened again for
    /// the proxy.
    #[cfg(target_os = "android")]
    fn open_system_tunnel(&self) -> Result<(), String> {
        let was_mesh_only = self.backend().stop_mesh_only();
        if engine::tunnel_attached() && !was_mesh_only {
            return Ok(());
        }
        self.backend().stop_engine();
        let fd = self.platform.open_tunnel(&TunnelInterface::proxy())?;
        engine::attach_tunnel(fd);
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn open_system_tunnel(&self) -> Result<(), String> {
        Err("this platform has no system VPN".to_string())
    }

    /// Stops the engine and closes the system VPN, if the platform has one, or the desktop's TUN mode device. With
    /// a mesh network joined, the system VPN stays for the mesh alone instead ([`Client::open_mesh_only`]).
    fn close_tunnel(&self) {
        self.gateway_off();
        if self.platform.has_system_vpn() {
            let mesh_only = {
                let mut backend = self.backend();
                backend.stop_engine();
                backend.stop_mesh_only();
                backend.wants_mesh_only()
            };
            if mesh_only && self.open_mesh_only().is_ok() {
                return;
            }
            self.release_system_tunnel();
        } else if self.backend().tun_mode() {
            self.backend().stop_engine();
        }
        // Windows, Linux: the proxy is off, so a joined network runs on the engine for the mesh alone.
        self.settle_mesh(true);
    }

    /// Lets go of the system VPN's descriptor and closes the VPN; while the Wi-Fi rules are on, the platform keeps
    /// what lets them connect again ([`Platform::close_tunnel_for_rules`]).
    fn release_system_tunnel(&self) {
        let rules_on = {
            let mut backend = self.backend();
            backend.stop_engine();
            backend.on_demand_enabled()
        };
        if rules_on {
            self.platform.close_tunnel_for_rules();
        } else {
            self.platform.close_tunnel();
        }
    }

    /// Opens the system VPN for the mesh alone, with no routes until the engine names them, and starts the engine
    /// for it; the routes then follow the engine ([`Client::watch_mesh_routes`]). A failure is logged.
    #[cfg(target_os = "android")]
    fn open_mesh_only(&self) -> Result<(), String> {
        let interface = TunnelInterface::mesh(None);
        let started = self.platform.open_tunnel(&interface).and_then(|fd| {
            engine::attach_tunnel(fd);
            self.backend().start_mesh_only()
        });
        match &started {
            Ok(()) => self.watch_mesh_routes(interface),
            Err(error) => self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the VPN did not open: {error}"),
            ),
        }
        started
    }

    /// Windows and Linux open no system VPN ([`Platform::has_system_vpn`]): the engine for the mesh alone makes its own
    /// adapter or device ([`Client::settle_mesh`]).
    #[cfg(not(target_os = "android"))]
    fn open_mesh_only(&self) -> Result<(), String> {
        Err("this platform has no system VPN".to_string())
    }

    /// After a network was saved, joined, left or removed: where the platform runs the engine for the mesh alone
    /// ([`Platform::mesh_only_host`]), it starts when the proxy is off and a network is now joined, and stops when
    /// none is.
    fn mesh_changed(&self, answer: Value) -> Value {
        match self.platform.mesh_only_host() {
            MeshOnlyHost::None => answer,
            MeshOnlyHost::SystemVpn => self.mesh_changed_in_vpn(answer),
            // A start that fails is not the answer to this command: the network is saved and joined, and the page
            // shows that the engine does not run (`network.failure`) while it is tried again.
            MeshOnlyHost::OwnAdapter => {
                self.settle_mesh(true);
                answer
            }
        }
    }

    /// [`Client::mesh_changed`] where the mesh alone runs in the system VPN: opened and closed with the engine. A
    /// start that failed is answered as the engine's refusal, in place of `answer`.
    fn mesh_changed_in_vpn(&self, answer: Value) -> Value {
        let (wants, running) = {
            let backend = self.backend();
            (backend.wants_mesh_only(), backend.mesh_only_running())
        };
        match mesh_only::step(wants, running) {
            mesh_only::Step::Idle => answer,
            mesh_only::Step::Stop => {
                self.close_tunnel();
                answer
            }
            mesh_only::Step::Start => match self.open_mesh_only() {
                Ok(()) => answer,
                Err(error) => {
                    self.release_system_tunnel();
                    serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
                }
            },
        }
    }

    /// Brings the engine for the mesh alone in line with the rest where the core makes its adapter itself
    /// ([`MeshOnlyHost::OwnAdapter`], Windows and the Linux daemon): it runs while the proxy is off and a network is
    /// joined, and stops otherwise; `force` (a network was saved, joined, left or removed, or the proxy went off) tries a
    /// start at once instead of after the wait that follows a failed one ([`Backend::settle_mesh_only`]). Nothing while a
    /// connect is in flight, which takes the adapter, and then settles by itself when it fails, nor once the service is
    /// stopping.
    #[cfg(any(target_os = "linux", windows))]
    fn settle_mesh(&self, force: bool) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter
            || self.mesh_ending.load(Ordering::Acquire)
            || self.mesh_connecting.load(Ordering::Acquire) > 0
        {
            return;
        }
        // A start is coming: the rules a crash left go first, with the backend let go (a PowerShell).
        #[cfg(windows)]
        {
            if mesh_dns::leftovers_pending() && self.backend().wants_mesh_only() {
                self.clear_mesh_leftovers();
            }
        }
        self.backend().settle_mesh_only(force);
    }

    /// Removes the name resolution rules and the connection suffix a crash left (once; again after a failed removal)
    /// while no engine runs on the mesh adapter, with the backend let go: a PowerShell is bounded but slow, and what
    /// waits for the backend meanwhile is every window. Called before any engine on the adapter starts, the proxy's
    /// in TUN mode included, since the connection suffix kept for the adapter's GUID would pass to its adapter.
    #[cfg(windows)]
    fn clear_mesh_leftovers(&self) {
        if !mesh_dns::leftovers_pending() {
            return;
        }
        let path = {
            let backend = self.backend();
            if backend.mesh_adapter_up() {
                // The engine that runs removes its own rules when it stops.
                return;
            }
            backend.log_path()
        };
        mesh_dns::clear_leftovers(&|message| {
            let _ = app_log::append(
                &path,
                app_log::Level::Warn,
                &format!("mesh only: {message}"),
            );
        });
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn settle_mesh(&self, _force: bool) {}

    /// Windows: what keeps the joined networks running beside the engines, every [`MESH_ROUTES_POLL`]. It settles
    /// the engine for the mesh alone (start at boot and after a failed one, stop when it was left), puts the engine's
    /// mesh routes and the name resolution rules for the internal domain names on its adapter, and keeps the
    /// inbound firewall rules of the joined networks in line with the engines that run them ([`mesh_firewall`]). It
    /// does nothing where the core does not make its own adapter.
    #[cfg(windows)]
    fn start_mesh_host(self: &Arc<Self>) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter {
            return;
        }
        let client = self.clone();
        let spawned = thread::Builder::new()
            .name("mesh-host".into())
            .spawn(move || {
                loop {
                    // At the service's start, before anything runs on the adapter, and again after a removal that
                    // failed: rules and the connection suffix a crash left, whatever is joined.
                    client.clear_mesh_leftovers();
                    client.settle_mesh(false);
                    if client.mesh_ending.load(Ordering::Acquire) {
                        return;
                    }
                    // Routes while the engine for the mesh alone runs: put on the adapter with the backend held (a
                    // native call). The name resolution rules are a PowerShell, written with it let go, and recorded
                    // under it again, so that a connect, a window or the stop of the service never waits for one.
                    let work = {
                        let mut backend = client.backend();
                        if client.mesh_connecting.load(Ordering::Acquire) == 0 {
                            match backend.apply_mesh_routes() {
                                Ok(done) => {
                                    if let Some(count) = done.applied {
                                        backend.log(
                                            app_log::Level::Info,
                                            &format!("mesh only: {count} routes applied"),
                                        );
                                    }
                                    done.dns
                                }
                                Err(error) => {
                                    backend.log(
                                        app_log::Level::Error,
                                        &format!(
                                            "mesh only: the routes could not be applied: {error}"
                                        ),
                                    );
                                    None
                                }
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(work) = work {
                        let result = work.apply();
                        let stale = client.backend().finish_mesh_dns(work, result);
                        if stale {
                            // The engine stopped or started again while the rules were written: they are out of
                            // date. Removed here, on the one thread that writes, before any newer write.
                            if let Err(error) = mesh_dns::remove_rules() {
                                mesh_dns::leftovers_possible();
                                client
                                    .backend()
                                    .log(app_log::Level::Warn, &format!("mesh only: {error}"));
                            }
                        }
                    }
                    thread::sleep(MESH_ROUTES_POLL);
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the supervisor did not start: {error}"),
            );
        }
        // The firewall rules run on a thread of their own: the first update recovers what an earlier run left (about
        // 45 s on Windows) and every later one waits for removals, so inline in the loop above the routes of a
        // network joined meanwhile (after another was left) would wait for them. The rules follow what the engines
        // do (`up`, the listen ports) and do not gate the routes. They were already driven by the polled `up`, not
        // by the engine's stop, so no ordering with the adapter's removal changes; the service's stop still clears
        // them after every engine has stopped.
        let client = self.clone();
        let spawned = thread::Builder::new()
            .name("mesh-firewall".into())
            .spawn(move || {
                let mut firewall = MeshFirewallSync::default();
                loop {
                    if client.mesh_ending.load(Ordering::Acquire) {
                        return;
                    }
                    let (up, log_path) = {
                        let backend = client.backend();
                        (backend.mesh_adapter_up(), backend.log_path())
                    };
                    // The firewall's calls are slow, so the backend is not held for them.
                    firewall.sync(&client, up, &log_path);
                    thread::sleep(MESH_ROUTES_POLL);
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the firewall supervisor did not start: {error}"),
            );
        }
    }

    /// Linux: what keeps the joined networks running beside the engines, every [`MESH_ROUTES_POLL`], in the daemon
    /// (`OwnAdapter`, root). It settles the engine for the mesh alone (start at boot and after a failed one, stop when it
    /// was left), puts the engine's mesh routes on its TUN device, and writes the internal domain names into the device's
    /// link in systemd-resolved with the backend let go (`resolvectl` is bounded, but a lock held for it would hold every
    /// window). A guard (nftables) a crash left is removed before the first engine starts. It does nothing where the core
    /// does not make its own device.
    #[cfg(target_os = "linux")]
    fn start_mesh_host(self: &Arc<Self>) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter {
            return;
        }
        let log_path = self.backend().log_path();
        engine::MeshOnly::clear_leftovers(&log_path);
        let client = self.clone();
        let spawned = thread::Builder::new()
            .name("mesh-host".into())
            .spawn(move || loop {
                client.settle_mesh(false);
                if client.mesh_ending.load(Ordering::Acquire) {
                    return;
                }
                // What the engine for the mesh alone needs of the device is worked out with the backend held and done with
                // it let go (`ip` and `resolvectl` are bounded, but a lock held for them would hold every window), then
                // recorded under it again.
                let (job, work) = {
                    let mut backend = client.backend();
                    if client.mesh_connecting.load(Ordering::Acquire) == 0 {
                        match backend.apply_mesh_routes() {
                            Ok(done) => (done.routes, done.dns),
                            Err(error) => {
                                backend.log(
                                    app_log::Level::Error,
                                    &format!("mesh only: the routes could not be applied: {error}"),
                                );
                                (None, None)
                            }
                        }
                    } else {
                        (None, None)
                    }
                };
                if let Some(job) = job {
                    let outcome = job.run();
                    let mut backend = client.backend();
                    if let Err(error) = backend.finish_mesh_routes(&job, &outcome) {
                        backend.log(app_log::Level::Error, &format!("mesh only: {error}"));
                    }
                }
                if let Some(work) = work {
                    let result = work.apply();
                    // A write that ran while the engine stopped or started again is refused or taken back where it
                    // would have landed on the device that came after (the write checks the device's index).
                    let _ = client.backend().finish_mesh_dns(work, result);
                }
                thread::sleep(MESH_ROUTES_POLL);
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the supervisor did not start: {error}"),
            );
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn start_mesh_host(self: &Arc<Self>) {}

    /// The service stops: drops the inbound firewall rules of the joined networks, once every engine has stopped, and
    /// waits for the kernel to remove them ([`mesh_firewall::EXIT_WAIT`]); what is left is removed by the next start.
    #[cfg(windows)]
    fn drop_mesh_firewall(&self) {
        let path = self.backend().log_path();
        let log = move |message: &str| {
            let _ = app_log::append(&path, app_log::Level::Info, &format!("mesh: {message}"));
        };
        mesh_firewall::clear(&log);
        mesh_firewall::finish(mesh_firewall::EXIT_WAIT, &log);
    }

    /// Re-applies the VPN's routes and DNS while the engine runs for the mesh alone: reads the engine's `tunnel`
    /// section every [`MESH_ROUTES_POLL`] and, when what the interface needs changed, opens the interface again
    /// with it, at most once per [`MESH_ROUTES_GAP`] (mesh-status.md, 隧道生命周期). The new descriptor replaces the
    /// old one under the running engine, so the mesh keeps its connections. Ends with the engine, or when a newer
    /// start began.
    #[cfg(target_os = "android")]
    fn watch_mesh_routes(&self, applied: TunnelInterface) {
        let generation = self.mesh_watch.fetch_add(1, Ordering::AcqRel) + 1;
        let watch = self.mesh_watch.clone();
        let backend = self.backend.clone();
        let platform = self.platform.clone();
        let spawned = thread::Builder::new()
            .name("mesh-routes".into())
            .spawn(move || {
                let mut applied = applied;
                let mut since = Instant::now();
                loop {
                    thread::sleep(MESH_ROUTES_POLL);
                    // Held while the interface is replaced, so a connect waits for it rather than cross it.
                    let guard = lock(backend.as_ref());
                    if watch.load(Ordering::Acquire) != generation || !guard.mesh_only_running() {
                        return;
                    }
                    let tunnel = guard.mesh_only_tunnel();
                    let next = TunnelInterface::mesh(tunnel.as_ref());
                    if next == applied || since.elapsed() < MESH_ROUTES_GAP {
                        continue;
                    }
                    if let Some(refused) = tunnel
                        .as_ref()
                        .map(|tunnel| &tunnel.refused)
                        .filter(|refused| !refused.is_empty())
                    {
                        guard.log(
                            app_log::Level::Error,
                            &format!(
                                "mesh only: routes wider than a mesh refused: {}",
                                refused.join(", ")
                            ),
                        );
                    }
                    engine::expect_tunnel_replacement();
                    match platform.open_tunnel(&next) {
                        Ok(fd) => {
                            engine::attach_tunnel(fd);
                            guard.log(
                                app_log::Level::Info,
                                &format!("mesh only: {} routes applied", next.routes.len()),
                            );
                            applied = next;
                        }
                        Err(error) => {
                            engine::tunnel_replacement_failed();
                            guard.log(
                                app_log::Level::Error,
                                &format!("mesh only: the routes could not be applied: {error}"),
                            );
                        }
                    }
                    since = Instant::now();
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the route watch did not start: {error}"),
            );
        }
    }

    /// Connects, through the system VPN where the platform has one; a failed start closes that VPN again.
    fn connect_through_tunnel(&self) -> Result<OperationResult, String> {
        let result = {
            // The proxy's engine takes the adapter of the one for the mesh alone: it is not started again meanwhile
            // ([`Client::settle_mesh`]); a failed connect settles it below, once this is let go.
            #[cfg(any(target_os = "linux", windows))]
            let _connecting = Connecting::enter(&self.mesh_connecting);
            if let Err(error) = self.open_tunnel() {
                self.backend().record_error(&error);
                return Err(error);
            }
            self.backend().connect()
        };
        if result.is_err() {
            self.close_tunnel();
        }
        result
    }

    /// One try at starting the engine again after an unexpected stop. `since` is the disconnect count when it
    /// stopped. Before the tunnel is opened and again, in one step with the start, before the connection is made,
    /// it is checked that the user has not disconnected meanwhile and the setting is still on; otherwise nothing
    /// is started and a tunnel opened for it is closed again. `open` makes the tunnel (a value, for tests).
    fn recover_once(&self, since: u64, open: &dyn Fn(&Client) -> Result<(), String>) -> Recovery {
        {
            let backend = self.backend();
            if !backend.recovery_allowed(since) {
                return Recovery::Abandoned;
            }
            if backend.engine_running() {
                return Recovery::Done;
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        let _connecting = Connecting::enter(&self.mesh_connecting);
        if let Err(error) = open(self) {
            self.backend().record_error(&error);
            self.close_tunnel();
            return if self.backend().recovery_allowed(since) {
                Recovery::Failed
            } else {
                Recovery::Abandoned
            };
        }
        let result = self.backend().connect_for_recovery(since);
        match result {
            None => {
                // The user disconnected (or switched recovery off) while the tunnel was being opened.
                self.close_tunnel();
                Recovery::Abandoned
            }
            Some(Ok(_)) => Recovery::Done,
            Some(Err(_)) => {
                self.close_tunnel();
                Recovery::Failed
            }
        }
    }

    /// Turns desktop TUN mode on or off. Disconnected, the switch is saved for the next connection. Connected,
    /// it is saved and the connection is opened again the new way as one step; when that does not work (the
    /// adapter cannot be made, the password is refused), the switch goes back and the connection is opened
    /// again the way it was, and the refusal says why.
    pub fn set_tun_mode(&self, on: bool) -> Result<OperationResult, String> {
        // The app log says what was asked and how it ended, so a switch that did not take explains itself.
        self.backend()
            .log(LogLevel::Info, &format!("TUN mode switch to {on} asked"));
        // The device is made again: the gateway goes off first, and is switched on again by the user.
        self.gateway_off();
        let result = self.switch_tun_mode(on, &Client::open_tunnel);
        let outcome = match &result {
            Ok(done) => format!("TUN mode switch to {on} done: {}", done.message),
            Err(error) => format!("TUN mode switch to {on} refused: {error}"),
        };
        let level = if result.is_ok() {
            LogLevel::Info
        } else {
            LogLevel::Error
        };
        self.backend().log(level, &outcome);
        result
    }

    /// [`Client::set_tun_mode`] with the step that opens the TUN device as a value, so that a test makes it fail.
    fn switch_tun_mode(
        &self,
        on: bool,
        open: &dyn Fn(&Client) -> Result<(), String>,
    ) -> Result<OperationResult, String> {
        let _switching = lock(&self.tun_switch);
        let previous = {
            let mut backend = self.backend();
            if !backend.engine_running() {
                return backend.set_tun_mode(on);
            }
            backend.tun_mode()
        };
        let applied = || {
            if on {
                OperationResult::coded("tun.on", "TUN mode is on")
            } else {
                OperationResult::coded("tun.off", "TUN mode is off")
            }
        };
        if previous == on {
            return Ok(applied());
        }
        self.backend().stage_tun_mode(on)?;
        let cause = match self.reconnect_for_tun(on, open) {
            Ok(()) => return Ok(applied()),
            Err(cause) => cause,
        };
        // The switch goes back and the connection runs on as it was.
        let mut restored = self.backend().stage_tun_mode(previous);
        if restored.is_ok() {
            restored = self.reconnect_for_tun(previous, open);
        }
        let cause = refusal::split(&cause).map_or(cause.as_str(), |(_, english)| english);
        let (code, message) = match (on, restored) {
            (true, Ok(())) => (
                "error.tun_on_failed",
                format!("TUN mode could not be turned on, the connection is as before: {cause}"),
            ),
            (false, Ok(())) => (
                "error.tun_off_failed",
                format!("TUN mode could not be turned off, the connection is as before: {cause}"),
            ),
            (_, Err(again)) => (
                "error.tun_switch_lost",
                format!("TUN mode could not be switched ({cause}), and the connection did not come back: {again}"),
            ),
        };
        if code == "error.tun_switch_lost" {
            self.backend().record_error(&message);
        }
        Err(refusal::coded(code, message))
    }

    /// Stops the running engine and starts it again the way `to_tun` says: the TUN device opened first, or none.
    fn reconnect_for_tun(
        &self,
        to_tun: bool,
        open: &dyn Fn(&Client) -> Result<(), String>,
    ) -> Result<(), String> {
        self.backend().stop_for_tun_switch(to_tun);
        let result = open(self).and_then(|()| self.backend().connect().map(|_| ()));
        if result.is_err() {
            self.close_tunnel();
        }
        result
    }

    /// Saved capture sessions: list, save what capture holds, load one for viewing, delete. The engine is told
    /// where sessions go and the key before every action, since it forgets both when it restarts.
    fn capture_session(
        &self,
        action: desktop_mitm::sessions::SessionAction,
    ) -> Result<Value, String> {
        let request = action.request()?;
        let capture_dir = self.backend().capture_dir();
        let key = self.session_key(&capture_dir)?;
        let storage = desktop_mitm::sessions::storage_request(&capture_dir.join("sessions"), &key);
        let protection = key.protection;
        // Not `runtime_control`: these are not window commands, and its list refuses them.
        let answer = {
            let backend = self.backend();
            // Both are the backend's own requests: the window's command list leaves them out on purpose.
            backend.engine_request(&storage)?;
            backend.engine_request(&request)?
        };
        Ok(desktop_mitm::sessions::with_protection(answer, protection))
    }

    /// The capture session key, read from the platform's key store once per run. Never called with the backend
    /// locked: the key store can be slow or ask the user.
    fn session_key(
        &self,
        capture_dir: &Path,
    ) -> Result<desktop_mitm::sessions::SessionKey, String> {
        if let Some(key) = lock(&self.session_key).clone() {
            return Ok(key);
        }
        let key = self.load_session_key(capture_dir)?;
        *lock(&self.session_key) = Some(key.clone());
        Ok(key)
    }

    /// A window command for the engine. Turning capture on first hands the backend the session key, read here
    /// outside the backend's lock, so a restart or a disconnect can save what capture holds as a session.
    fn runtime_control(&self, request: &Value) -> Result<Value, String> {
        let turns_capture_on = request.get("cmd").and_then(Value::as_str) == Some("set_capture")
            && request.get("enabled").and_then(Value::as_bool) == Some(true);
        if turns_capture_on {
            let capture_dir = self.backend().capture_dir();
            match self.session_key(&capture_dir) {
                Ok(key) => self.backend().remember_capture_key(key),
                // Capture still turns on; it is only not saved when the engine stops.
                Err(error) => self.backend().log(
                    app_log::Level::Warn,
                    &format!("the capture session key could not be read: {error}"),
                ),
            }
        }
        // The share starts with the kept credentials, never with what the window put in (`desktop_mitm::phone`).
        if desktop_mitm::phone::is_start(request) {
            let auth = self.lan_share_auth()?;
            let request = desktop_mitm::phone::authorized_start(request, &auth)?;
            return self.backend().runtime_control(&request);
        }
        self.backend().runtime_control(request)
    }

    /// The phone capture share as the page shows it: the engine's answer (whether it runs, the port, the addresses to
    /// point a phone at) with the user's own setting (`enabled`) next to it. With no engine, the setting alone.
    #[cfg(not(target_os = "android"))]
    fn lan_share(&self) -> Result<Value, String> {
        let setting = crate::backend::lan_share::load(&self.backend().lan_share_dir());
        let mut answer = if self.backend().engine_running() {
            self.runtime_control(&serde_json::json!({ "cmd": "lan_share" }))
                .ok()
        } else {
            None
        }
        .filter(Value::is_object)
        .unwrap_or_else(|| {
            serde_json::json!({
                "running": false,
                "port": setting.port,
                "addresses": [],
            })
        });
        answer["enabled"] = Value::Bool(setting.enabled);
        Ok(answer)
    }

    /// Switches the share on, on `port` (`0`: a free one). The setting is kept, so a window started again and the
    /// engine that starts next read it. A running engine opens the share at once, always with the kept credentials
    /// (`runtime_control`), and a share it does not open puts the setting back to off and says why: the page never
    /// shows a share that does not run. Bound to the LAN only here, and refused when the credentials the share
    /// requires cannot be used.
    #[cfg(not(target_os = "android"))]
    fn start_lan_share(&self, port: u64) -> Result<Value, String> {
        let request = desktop_mitm::phone::start_request(port)?;
        let dir = self.backend().lan_share_dir();
        // Refused before anything is kept or bound when the pair the share requires is unusable.
        desktop_mitm::phone::authorized_start(&request, &self.lan_share_auth()?)?;
        let port =
            u16::try_from(port).map_err(|_| "the LAN share port is too large".to_string())?;
        let on = crate::backend::lan_share::LanShareSetting {
            enabled: true,
            port,
        };
        crate::backend::lan_share::save(&dir, on)?;
        if self.backend().engine_running() {
            let started = self
                .runtime_control(&request)
                .and_then(desktop_mitm::phone::started);
            if let Err(error) = started {
                crate::backend::lan_share::save(
                    &dir,
                    crate::backend::lan_share::LanShareSetting {
                        enabled: false,
                        ..on
                    },
                )?;
                return Err(error);
            }
        }
        self.lan_share()
    }

    /// Switches the share off, and closes it in a running engine.
    #[cfg(not(target_os = "android"))]
    fn stop_lan_share(&self) -> Result<Value, String> {
        let dir = self.backend().lan_share_dir();
        let setting = crate::backend::lan_share::load(&dir);
        crate::backend::lan_share::save(
            &dir,
            crate::backend::lan_share::LanShareSetting {
                enabled: false,
                ..setting
            },
        )?;
        if self.backend().engine_running() {
            self.runtime_control(&serde_json::json!({ "cmd": "stop_lan_share" }))?;
        }
        self.lan_share()
    }

    #[cfg(target_os = "android")]
    fn lan_share(&self) -> Result<Value, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    #[cfg(target_os = "android")]
    fn start_lan_share(&self, _port: u64) -> Result<Value, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    #[cfg(target_os = "android")]
    fn stop_lan_share(&self) -> Result<Value, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    /// The LAN share's proxy credentials, made and kept on first use. Read outside the backend's lock: the
    /// key store can be slow or ask the user.
    #[cfg(not(target_os = "android"))]
    fn lan_share_auth(&self) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        let dir = self.backend().lan_share_dir();
        crate::backend::lan_share_auth::load(&dir)
    }

    /// Android offers no LAN share, so it keeps no credentials and starts none.
    #[cfg(target_os = "android")]
    fn lan_share_auth(&self) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    /// New LAN share credentials, or the switch that requires them changed.
    #[cfg(not(target_os = "android"))]
    fn change_lan_share_auth(
        &self,
        required: Option<bool>,
    ) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        let dir = self.backend().lan_share_dir();
        match required {
            Some(required) => crate::backend::lan_share_auth::set_required(&dir, required),
            None => crate::backend::lan_share_auth::regenerate(&dir),
        }
    }

    #[cfg(target_os = "android")]
    fn change_lan_share_auth(
        &self,
        _required: Option<bool>,
    ) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    /// Android: the Keystore keeps the key, through the platform.
    #[cfg(target_os = "android")]
    fn load_session_key(&self, _dir: &Path) -> Result<desktop_mitm::sessions::SessionKey, String> {
        let key = desktop_mitm::capture::decode_base64(&self.platform.capture_session_key()?)?;
        desktop_mitm::sessions::SessionKey::new(&key, desktop_mitm::sessions::Protection::Keystore)
    }

    /// Linux: the Secret Service, or a file only this user can read.
    #[cfg(not(target_os = "android"))]
    fn load_session_key(&self, dir: &Path) -> Result<desktop_mitm::sessions::SessionKey, String> {
        crate::backend::session_key::load(dir)
    }

    /// Exports the packet capture (`format` zip, pcapng or har; one connection with `id`, else all) to Downloads
    /// without replacing an older file, and answers where it went.
    fn export_capture(
        &self,
        format: &str,
        id: Option<u64>,
        options: desktop_mitm::capture::ExportOptions,
    ) -> Result<SavedFile, String> {
        let request = desktop_mitm::capture::export_request(format, id, options);
        let answer = self.backend().runtime_control(&request)?;
        let export = desktop_mitm::capture::Export::from_answer(&answer)?;
        let location = self.save_export(&export)?;
        Ok(SavedFile { location })
    }

    /// Android keeps files the user opens elsewhere in the shared Downloads folder, which only the platform can
    /// write.
    #[cfg(target_os = "android")]
    fn save_export(&self, export: &desktop_mitm::capture::Export) -> Result<String, String> {
        self.platform.save_base64_to_downloads(
            &export.file_name,
            &export.content_type,
            &export.data_base64,
        )
    }

    /// Saves a body as the inspector shows it (decoded) where exports go, and answers where it went.
    fn save_body(&self, file: &desktop_mitm::capture::BodyFile) -> Result<SavedFile, String> {
        let name = desktop_mitm::capture::body_file_name(&file.name, &file.content_type);
        let export = desktop_mitm::capture::Export {
            file_name: name,
            content_type: file.content_type.clone(),
            data_base64: file.data_base64.clone(),
        };
        let location = self.save_export(&export)?;
        Ok(SavedFile { location })
    }

    #[cfg(not(target_os = "android"))]
    fn save_export(&self, export: &desktop_mitm::capture::Export) -> Result<String, String> {
        let dir = desktop_mitm::capture::downloads_dir()
            .ok_or("the Downloads folder could not be found")?;
        let path = desktop_mitm::capture::save_new_file(&dir, &export.file_name, &export.bytes()?)?;
        Ok(path.display().to_string())
    }

    /// The exit address and the direct delay for the overview; `connected` says whether the engine is up.
    fn network_probe(&self, connected: bool) -> NetworkProbe {
        let (port, envelope) = {
            let backend = self.backend();
            (backend.listen_port(), backend.probe_envelope())
        };
        match envelope.filter(|_| connected) {
            // Android: the exit through a short-lived local proxy on the running configuration.
            Some(envelope) => {
                engine::through_temporary_proxy(&envelope, |port| probe_network(Some(port)))
                    .unwrap_or_else(|_| probe_network(None))
            }
            None => probe_network(connected.then_some(port)),
        }
    }

    /// The node list as the interface gets it from `list_nodes`.
    fn node_rows(&self) -> Result<Vec<Value>, String> {
        self.backend().nodes().into_iter().map(json).collect()
    }

    /// Keeps what a round of delay tests said, over what was known about those nodes.
    fn remember_delays(&self, results: &[NodeDelay]) {
        let mut delays = lock(&self.delays);
        for result in results {
            delays.insert(result.node_id.clone(), result.delay_ms);
        }
    }

    /// The delays known so far, in the shape `client-view` reads: `{ id: { "delayMs": … } }`, without
    /// `delayMs` for a test that got no answer.
    fn known_delays(&self) -> Value {
        lock(&self.delays)
            .iter()
            .map(|(id, delay)| {
                let entry = match delay {
                    Some(delay) => serde_json::json!({ "delayMs": delay }),
                    None => serde_json::json!({}),
                };
                (id.clone(), entry)
            })
            .collect::<serde_json::Map<String, Value>>()
            .into()
    }

    fn select_fastest_node(&self) -> Result<OperationResult, String> {
        let nodes = self.backend().node_list();
        let (id, delay) = engine::fastest_node(&nodes, DELAY_URL).ok_or_else(|| {
            refusal::coded("error.no_delay_answer", "no node answered the delay test")
        })?;
        let switched = self.backend().switch_node(&id)?;
        // Switching to a node of another subscription whose policy groups choose names that subscription.
        let node = switched
            .params
            .get("node")
            .or_else(|| switched.params.get("name"))
            .cloned()
            .unwrap_or_default();
        Ok(OperationResult::coded(
            "fastest.selected_delay",
            format!("{} ({})", switched.message, format_delay(delay)),
        )
        .with("node", node)
        .with("delay", format_delay(delay)))
    }

    fn create_diagnostics(&self) -> Result<SavedFileResult, String> {
        let section = self.health.diagnostics();
        // Android: the app's own directory is out of the user's reach, so the report goes to Downloads.
        if self.platform.has_system_vpn() {
            let report = self.backend().diagnostics_report(&section);
            let name = format!("anixops-net-diagnostics-{}.log", unix_seconds());
            let saved = self.platform.save_to_downloads(&name, &report)?;
            return Ok(SavedFileResult {
                message: format!("Diagnostics report saved to {saved}"),
                code: Some("diagnostics.saved"),
                params: [("path", saved.clone())].into_iter().collect(),
                location: Some(saved),
                ..SavedFileResult::default()
            });
        }
        self.backend()
            .diagnostics(&section)
            .map(|result| SavedFileResult {
                message: result.message,
                code: result.code,
                params: result.params,
                ..SavedFileResult::default()
            })
    }

    fn set_crash_reports(&self, enabled: bool) -> Result<OperationResult, String> {
        self.health
            .set_crash_reports(enabled)
            .map_err(|error| format!("the setting could not be saved: {error}"))?;
        Ok(if enabled {
            OperationResult::coded("crash_reports.on", "Crash reports on")
        } else {
            OperationResult::coded(
                "crash_reports.off",
                "Crash reports off; kept reports deleted",
            )
        })
    }

    /// Turns the local Prometheus endpoint on or off (off by default).
    fn set_metrics(&self, enabled: bool) -> Result<OperationResult, String> {
        self.health
            .set_metrics(enabled)
            .map_err(|error| format!("the setting could not be saved: {error}"))?;
        Ok(if enabled {
            OperationResult::coded("metrics.on", "Prometheus metrics on")
        } else {
            OperationResult::coded("metrics.off", "Prometheus metrics off")
        })
    }

    fn import_subscription(&self, location: &str) -> Result<OperationResult, String> {
        let location = location.trim();
        if location.is_empty() {
            return Err(refusal::coded(
                "error.import_input_required",
                "enter a subscription link, share links or a file path",
            ));
        }
        let label = if location.contains("://") && !location.starts_with("http") {
            PASTED_LOCATION.to_string()
        } else {
            location.to_string()
        };
        let (content, meta) = fetch(location, !self.shared_service)?;
        let mut backend = self.backend();
        let result = backend.import(&label, &content)?;
        backend.record_response(None, meta)?;
        Ok(result)
    }

    /// Imports a file the window read as the user (`import_subscription_text`): a core in a system service
    /// never opens a path a window names. `name` is the file's name, kept as the source's label; the source
    /// cannot be updated, as one imported from a path could not.
    fn import_subscription_text(
        &self,
        name: &str,
        content: &str,
    ) -> Result<OperationResult, String> {
        if content.len() as u64 > MAX_SUBSCRIPTION_FILE_BYTES {
            return Err(too_large());
        }
        self.backend().import(&file_label(name), content)
    }

    /// Downloads source `id` again outside the lock and records the result.
    fn refresh_source(&self, id: &str, location: &str) -> Result<OperationResult, String> {
        // Only links are updated: a source from a file or pasted links has no location to read again.
        let (content, meta) = match fetch(location, false) {
            Ok((content, meta)) => (Ok(content), Some(meta)),
            Err(error) => (Err(error), None),
        };
        let mut backend = self.backend();
        let result = backend.finish_refresh(id, content)?;
        if let Some(meta) = meta {
            backend.record_response(Some(id), meta)?;
        }
        Ok(result)
    }

    /// Changes the plugin library outside the lock, then applies it to a running engine. `change` answers what
    /// was changed, coded; the window words that, then what it did to the connection (`follow`).
    fn change_plugins<F>(&self, change: F) -> Result<OperationResult, String>
    where
        F: FnOnce(&Path) -> Result<OperationResult, String>,
    {
        let directory = self.backend().plugins_dir();
        let changed = change(&directory)?;
        let applied = self.backend().plugins_changed()?;
        Ok(OperationResult {
            message: format!("{}; {}", changed.message, applied.message),
            follow: applied.code,
            note: applied.note,
            ..changed
        })
    }

    /// What importing `plugin` did. A new plugin is saved off and changes nothing the engine runs; one that
    /// replaced a plugin which was on is applied like any other change.
    fn plugin_imported(&self, plugin: &plugins::PluginSummary) -> Result<OperationResult, String> {
        let result = plugin_imported(plugin);
        if plugin.enabled || plugin.replaced_one_on {
            return self.change_plugins(move |_| Ok(result));
        }
        Ok(result)
    }

    /// Generates the root on first use and restarts a running engine with decryption on. The root is not
    /// trusted here: the user does that with `open_mitm_root` (TERMS.md section 4).
    #[cfg(not(target_os = "android"))]
    fn enable_https_mitm(&self) -> Result<OperationResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let trusted = self.root_trusted(&root);
        let result = self.backend().set_https_decryption(true)?;
        if trusted {
            return Ok(result);
        }
        // The window words what turning it on did (now, or with the next connection), then what is still to do.
        Ok(result.followed_by(
            "mitm.root_untrusted",
            "The root certificate is not trusted yet: choose Trust root certificate under Extensions",
        ))
    }

    /// Android has no trust store an app may change: the root is saved to Downloads, the user installs it in
    /// the system settings, and only apps that trust user certificates (most browsers) accept it.
    ///
    /// The file is named after the root's fingerprint, so a new root (after the app's data was cleared) never
    /// takes the name of an old one left in Downloads, and saving the same root again replaces its file. The
    /// answer carries where it went (`location`), the fingerprint the user can compare in the system's list of
    /// certificates, and why it was not saved (`saveError`), for the app to say in its own language.
    #[cfg(target_os = "android")]
    fn enable_https_mitm(&self) -> Result<SavedFileResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let fingerprint = root.fingerprint().ok();
        let saved = fs::read_to_string(&root.certificate_path)
            .map_err(|error| format!("the root certificate could not be read: {error}"))
            .and_then(|pem| {
                let name = root_download_name(fingerprint.as_deref().unwrap_or_default());
                self.platform.replace_in_downloads(&name, &pem)
            });
        let result = self.backend().set_https_decryption(true)?;
        let install = match &saved {
            Ok(location) => format!(
                "The root certificate is saved as {location}; install it under Settings > Security > \
                 Encryption & credentials > Install a certificate > CA certificate"
            ),
            Err(error) => {
                format!("The root certificate could not be saved to Downloads: {error}")
            }
        };
        let (location, save_error) = match saved {
            Ok(location) => (Some(location), None),
            Err(error) => (None, Some(error)),
        };
        Ok(SavedFileResult {
            message: format!(
                "{}. {install}. Apps that ignore user certificates are not decrypted",
                result.message
            ),
            location,
            fingerprint,
            save_error,
            ..SavedFileResult::default()
        })
    }

    /// Whether the root exists and a browser database or the system store holds it. Read only.
    #[cfg(not(target_os = "android"))]
    fn mitm_root_status(&self) -> Result<MitmRootStatus, String> {
        let root = self.backend().mitm_root();
        let generated = root.exists();
        let trusted = generated && self.root_trusted(&root);
        let thumbprint = fs::read_to_string(&root.certificate_path)
            .ok()
            .and_then(|pem| desktop_mitm::thumbprint(&pem).ok());
        Ok(MitmRootStatus {
            generated,
            trusted,
            thumbprint,
        })
    }

    /// Android: the user installs the root in the system settings; there is nothing to read or open here.
    #[cfg(target_os = "android")]
    fn mitm_root_status(&self) -> Result<MitmRootStatus, String> {
        Err(UNAVAILABLE.to_string())
    }

    /// Whether the root is trusted: in the user's own store where the session keeps one (the core runs in
    /// a service and the window answers), otherwise in a browser database or the system store.
    #[cfg(not(target_os = "android"))]
    fn root_trusted(&self, root: &desktop_mitm::Root) -> bool {
        // The session is asked without the backend held: its window may be busy with the user.
        let session = self.backend().session();
        let Ok(pem) = fs::read_to_string(&root.certificate_path) else {
            return false;
        };
        session
            .trusts_root(&pem)
            .unwrap_or_else(|| trust::is_trusted(&pem))
    }

    /// The user's own request to trust the root. Where the session keeps the user's store, the window adds
    /// it there and the system asks the user to confirm; otherwise the browsers' databases and, after
    /// polkit asks, the system store.
    #[cfg(not(target_os = "android"))]
    fn open_mitm_root(&self) -> Result<OperationResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let session = self.backend().session();
        let pem = fs::read_to_string(&root.certificate_path)
            .map_err(|error| format!("the root certificate could not be read: {error}"))?;
        if session.trusts_root(&pem).is_none() {
            let trusted = trust::install(&root.certificate_path);
            return Ok(trust_result(&trusted, false));
        }
        let thumbprint = desktop_mitm::thumbprint(&pem)?;
        // Noted before the user answers: a root that was noted and then refused costs nothing, one that
        // was trusted and not noted would stay behind when the client is removed.
        self.backend().note_trusted_root(&thumbprint);
        session.trust_root(&pem)?;
        Ok(OperationResult::coded(
            "root.trusted_user",
            "Root certificate trusted for this user",
        ))
    }

    /// Windows certificate window, install: puts the app's HTTPS decryption root into the current user's Root
    /// store, never the machine's. The user's window does it and the system asks the user to confirm, so this
    /// takes as long as the user does. Refused where the session keeps no store of the user's own.
    #[cfg(all(any(windows, test), not(target_os = "android")))]
    fn install_certificate(&self) -> Result<OperationResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let session = self.backend().session();
        let pem = fs::read_to_string(&root.certificate_path)
            .map_err(|error| format!("the root certificate could not be read: {error}"))?;
        match session.trusts_root(&pem) {
            None => return Err(NO_USER_STORE.to_string()),
            Some(true) => {
                return Ok(OperationResult::coded(
                    "root.trusted_user",
                    "Root certificate trusted for this user",
                ))
            }
            Some(false) => {}
        }
        let thumbprint = desktop_mitm::thumbprint(&pem)?;
        // Noted before the user answers, as `open_mitm_root` does, so a trusted root is never left behind.
        self.backend().note_trusted_root(&thumbprint);
        session.trust_root(&pem)?;
        Ok(OperationResult::coded(
            "root.trusted_user",
            "Root certificate trusted for this user",
        ))
    }

    /// Windows certificate window, remove: takes a certificate out of the current user's Root store by its
    /// thumbprint. Only the root this app installed can be named; any other thumbprint is refused, so the
    /// command cannot be used to delete the user's other certificates.
    #[cfg(all(any(windows, test), not(target_os = "android")))]
    fn remove_certificate(&self, thumbprint: &str) -> Result<OperationResult, String> {
        let root = self.backend().mitm_root();
        let pem = fs::read_to_string(&root.certificate_path)
            .map_err(|_| "this app has no certificate to remove".to_string())?;
        let ours = desktop_mitm::thumbprint(&pem)?;
        let wanted: String = thumbprint
            .chars()
            .filter(char::is_ascii_hexdigit)
            .collect::<String>()
            .to_ascii_uppercase();
        if wanted != ours {
            return Err("only the certificate this app installed can be removed".to_string());
        }
        let session = self.backend().session();
        if session.trusts_root(&pem).is_none() {
            return Err(NO_USER_STORE.to_string());
        }
        session.untrust_root(&pem)?;
        Ok(OperationResult::coded(
            "root.removed_user",
            "Root certificate removed for this user",
        ))
    }

    /// Replaces the root with the user's own CA. Stores that trusted the earlier root do not trust this one:
    /// where nothing here trusts it yet the answer says to trust it again.
    fn import_mitm_root(
        &self,
        certificate_pem: &str,
        private_key_pem: &str,
    ) -> Result<OperationResult, String> {
        let result = self
            .backend()
            .import_mitm_root(certificate_pem, private_key_pem)?;
        // The window words what was saved, then what is still to do (`mitm.root_untrusted`).
        Ok(match self.imported_root_note() {
            Some(note) => result.followed_by("mitm.root_untrusted", note),
            None => result,
        })
    }

    #[cfg(not(target_os = "android"))]
    fn imported_root_note(&self) -> Option<&'static str> {
        let root = self.backend().mitm_root();
        if self.root_trusted(&root) {
            None
        } else {
            Some("This computer does not trust it yet: choose Trust root certificate under Extensions")
        }
    }

    /// Android: the user installs the root in the system settings, as the answer already says.
    #[cfg(target_os = "android")]
    fn imported_root_note(&self) -> Option<&'static str> {
        None
    }

    /// The user's own request to stop trusting the root: the user's own store where the session keeps
    /// one, otherwise the browsers' databases and, after polkit asks, the system store.
    #[cfg(not(target_os = "android"))]
    fn remove_mitm_root_trust(&self) -> Result<OperationResult, String> {
        let root = self.backend().mitm_root();
        let session = self.backend().session();
        let pem = fs::read_to_string(&root.certificate_path).ok();
        match pem.filter(|pem| session.trusts_root(pem).is_some()) {
            Some(pem) => {
                session.untrust_root(&pem)?;
                Ok(OperationResult::coded(
                    "root.removed_user",
                    "Root certificate removed for this user",
                ))
            }
            None => Ok(trust_result(&trust::remove(), true)),
        }
    }

    #[cfg(target_os = "android")]
    fn remove_mitm_root_trust(&self) -> Result<OperationResult, String> {
        Err(UNAVAILABLE.to_string())
    }

    #[cfg(target_os = "android")]
    fn open_mitm_root(&self) -> Result<OperationResult, String> {
        Err(UNAVAILABLE.to_string())
    }

    /// Rebuilds the engine's connections when the network changes or the computer wakes (`network_watch`), and
    /// tells it the network for its `subnet` groups.
    fn start_network_watch(&self) {
        let backend = self.backend.clone();
        let platform = self.platform.clone();
        thread::spawn(move || {
            let mut watch = network_watch::NetworkWatch::new();
            let mut last_path = None;
            let mut network = None;
            let mut samples: u32 = 0;
            loop {
                let path = network_watch::current_path();
                // The Wi-Fi name can change without the addresses (Windows asks `netsh`, a process): read it
                // when the path changes and every thirty seconds.
                if path != last_path || samples.is_multiple_of(NETWORK_READ_EVERY) {
                    network = platform.current_network(false);
                }
                samples = samples.wrapping_add(1);
                last_path = path.clone();
                let reset = watch.observe(std::time::SystemTime::now(), path);
                let facts = NetworkFacts::new(network.as_ref(), network_watch::current_addresses());
                // Every sample, so an engine started since the last one learns the network too (the engine only
                // acts when it changed), and before the reset, so the rebuilt connections pick by the new one.
                let guard = lock(&backend);
                guard.set_network(&facts);
                if let Some(reset) = reset {
                    guard.reset_network(reset);
                }
                drop(guard);
                thread::sleep(network_watch::POLL);
            }
        });
    }

    /// Every five seconds counts the engine's traffic for the statistics (`traffic_stats`) and posts what
    /// there is to notify: an unexpected stop and what scripts posted.
    fn start_monitor(self: &Arc<Self>) {
        let client = self.clone();
        thread::spawn(move || {
            // Starting again after an unexpected stop: the tries in a row since the engine last ran (it gives up after
            // `RECOVER_TRIES`, so that an engine that cannot start does not loop for ever), and when the nodes were
            // last tested for the fastest one.
            let mut failed_recoveries = 0u32;
            // The user's disconnect count when the engine stopped; a retry only goes on while it is unchanged.
            let mut recovering_since = 0u64;
            let mut last_fastest = Instant::now();
            loop {
                thread::sleep(Duration::from_secs(5));
                let (notices, recover, disconnects) = {
                    let mut backend = client.backend();
                    backend.count_traffic();
                    let notices = backend.take_notices();
                    let recover = backend.take_recover();
                    (notices, recover, backend.disconnect_count())
                };
                for notice in notices {
                    client.platform.post_notice(&notice);
                }
                if recover {
                    failed_recoveries = 0;
                    recovering_since = disconnects;
                }
                if (recover || failed_recoveries > 0) && failed_recoveries < RECOVER_TRIES {
                    match client.recover_once(recovering_since, &Client::open_tunnel) {
                        Recovery::Failed => failed_recoveries += 1,
                        // Started, already running, or given up because the user disconnected or switched the
                        // setting off: no retry either way.
                        Recovery::Done | Recovery::Abandoned => failed_recoveries = 0,
                    }
                    continue;
                }
                let (fastest, running, direct) = {
                    let backend = client.backend();
                    (
                        backend.auto_select_fastest(),
                        backend.engine_running(),
                        backend.snapshot().direct_egress,
                    )
                };
                if fastest && running && !direct && last_fastest.elapsed() >= AUTO_FASTEST_EVERY {
                    last_fastest = Instant::now();
                    // A failure (no node answered) leaves the connection as it is and is tried again in 30 minutes.
                    let _ = client.select_fastest_node();
                } else if !fastest {
                    // Switched on later: the first round is 30 minutes after that.
                    last_fastest = Instant::now();
                }
            }
        });
    }

    /// Applies the Wi-Fi rules: samples the network every ten seconds while they are on and connects or
    /// disconnects once when it changes. Only where the platform has a system VPN and reads the network.
    fn start_on_demand(self: &Arc<Self>) {
        if !self.platform.has_system_vpn() {
            return;
        }
        let client = self.clone();
        thread::spawn(move || {
            // A connect the rules started that failed: when to try again on the same network (`None` once they
            // stopped trying there, `on_demand::retry`), and how many failures in a row. The first failure is
            // notified, and so is the stop; the retries in between are not. A new network starts over.
            let mut retry: Option<(Option<Instant>, u32)> = None;
            loop {
                thread::sleep(Duration::from_secs(10));
                if !client.backend().on_demand_enabled() {
                    retry = None;
                    continue;
                }
                let Some(network) = client.platform.current_network(false) else {
                    continue;
                };
                let due = retry.is_some_and(|(at, _)| at.is_some_and(|at| Instant::now() >= at));
                if due {
                    client.backend().retry_on_demand();
                }
                let action = client.backend().on_demand_action(network);
                match action {
                    Some(OnDemandAction::Connect) => match client.connect_through_tunnel() {
                        Ok(_) => retry = None,
                        Err(error) => {
                            // A try the wait made counts on; a connect for a new network counts from one.
                            let earlier = if due {
                                retry.map_or(0, |(_, failures)| failures)
                            } else {
                                0
                            };
                            let failures = earlier + 1;
                            let next = on_demand_retry_wait(&error, failures);
                            retry = Some((next.map(|wait| Instant::now() + wait), failures));
                            let notice = if next.is_none() {
                                client.backend().on_demand_stopped_notice(&error, failures)
                            } else if failures == 1 {
                                client.backend().on_demand_failed_notice(&error)
                            } else {
                                None
                            };
                            if let Some(notice) = notice {
                                client.platform.post_notice(&notice);
                            }
                        }
                    },
                    Some(OnDemandAction::Disconnect) => {
                        retry = None;
                        // The gateway first: while the engine goes, nothing may be forwarded into a half-dead tunnel.
                        client.gateway_off();
                        let _ = client.backend().disconnect();
                        client.close_tunnel();
                    }
                    // Connected meanwhile (by hand, or the network now wants no connect): nothing to retry.
                    _ if due || client.backend().engine_running() => retry = None,
                    _ => {}
                }
            }
        });
    }

    /// Updates every subscription whose interval has passed, checking once a minute; a failed update is tried
    /// again after a wait that grows with each failure, and notified once until it works again.
    fn start_subscription_updates(self: &Arc<Self>) {
        let client = self.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(60));
            let due = client.backend().due_sources();
            for (id, location) in due {
                let fetched = fetch(&location, false);
                let mut backend = client.backend();
                let (content, meta) = match fetched {
                    Ok((content, meta)) => (Ok(content), Some(meta)),
                    Err(error) => (Err(error), None),
                };
                match (backend.finish_refresh(&id, content), meta) {
                    // A failure to save is the last error already, which the window shows.
                    (Ok(_), Some(meta)) => {
                        let _ = backend.record_response(Some(&id), meta);
                    }
                    (Err(error), _) => {
                        if let Some(notice) = backend.subscription_failed_notice(&id, &error) {
                            drop(backend);
                            client.platform.post_notice(&notice);
                        }
                    }
                    _ => {}
                }
            }
        });
    }
}

/// One interface command: the client and the command's argument object in, the answer out.
type Handler = fn(&Client, Value) -> Result<Value, String>;

/// The handler of the interface command `name`, `None` when this backend has no such command.
fn handler(name: &str) -> Option<Handler> {
    let handler: Handler = match name {
        "runtime_snapshot" => |client, _| {
            let _settled = lock(&client.tun_switch);
            json(client.backend().snapshot())
        },
        "list_nodes" => |client, _| json(client.backend().nodes()),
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
        "remove_mesh_network" => |client, args| {
            let MeshNetworkName { network } = parse(args)?;
            let answer = client.backend().remove_mesh_network(&network)?;
            Ok(client.mesh_changed(answer))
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
        "restore_network_settings" => {
            |client, _| json(client.backend().restore_network_settings()?)
        }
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
            let Text { text } = parse(args)?;
            json(client.backend().save_my_rules(&text)?)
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
            let PluginEnabled { id, enabled } = parse(args)?;
            json(client.change_plugins(move |directory| {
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
        _ => return None,
    };
    Some(handler)
}

/// The name the decryption root gets in Downloads: the first eight hex digits of its SHA-256 fingerprint
/// (`AB:CD:…`) keep two roots apart; without a fingerprint the plain name.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn root_download_name(fingerprint: &str) -> String {
    let digits: String = fingerprint
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(8)
        .collect::<String>()
        .to_ascii_uppercase();
    if digits.is_empty() {
        "AnixOps-Net-HTTPS-root.crt".to_string()
    } else {
        format!("AnixOps-Net-HTTPS-root-{digits}.crt")
    }
}

/// What a command that saves a file answers: the message the other clients show, plus, where a file went to
/// Downloads (Android), its location, so the app can say it in its own language. The extra fields are left out
/// when absent, so the answer reads as an [`OperationResult`] everywhere else.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFileResult {
    pub message: String,
    /// The code and its values a window words the result by, as in [`OperationResult`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub params: std::collections::BTreeMap<&'static str, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_error: Option<String>,
}

fn json<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|error| format!("invalid arguments: {error}"))
}

/// What trusting or removing the root reached, coded by the stores (`count` browser stores, the system store) so
/// the window words it. A note (a store that could not be changed) is in English only, so with one the whole
/// sentence stays the backend's.
#[cfg(not(target_os = "android"))]
fn trust_result(outcome: &trust::Outcome, removed: bool) -> OperationResult {
    let message = outcome.summary(if removed { "removed" } else { "trusted" });
    if !outcome.notes.is_empty() {
        return OperationResult::plain(message);
    }
    let code = match (removed, outcome.browsers > 0, outcome.system) {
        (false, true, true) => "root.trusted_browsers_system",
        (false, true, false) => "root.trusted_browsers",
        (false, false, true) => "root.trusted_system",
        (false, false, false) => "root.trusted_nowhere",
        (true, true, true) => "root.removed_browsers_system",
        (true, true, false) => "root.removed_browsers",
        (true, false, true) => "root.removed_system",
        (true, false, false) => "root.removed_nowhere",
    };
    OperationResult::coded(code, message).with("count", outcome.browsers)
}

/// What importing a plugin did, coded: its name, how many scripts it brought, and its id, by which the window opens
/// the plugin for the user to look at before turning it on. A plugin is saved off unless it is one the user had on
/// and nothing in it changed (`plugins::import`).
fn plugin_imported(plugin: &plugins::PluginSummary) -> OperationResult {
    let result = if plugin.enabled {
        OperationResult::coded(
            "plugins.imported",
            format!(
                "Plugin imported: {} ({} scripts)",
                plugin.name, plugin.script_count
            ),
        )
    } else {
        OperationResult::coded(
            "plugins.imported_off",
            format!(
                "Plugin imported: {} ({} scripts); it is off until you look at what it does and turn it on",
                plugin.name, plugin.script_count
            ),
        )
    };
    result
        .with("name", &plugin.name)
        .with("scripts", plugin.script_count)
        .with("id", &plugin.id)
}

/// The search of a command that takes one; no arguments at all is the empty search.
fn query(args: Value) -> Result<String, String> {
    if args.is_null() {
        return Ok(String::new());
    }
    let Query { query } = parse(args)?;
    Ok(query)
}

fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

// Argument objects, keyed as the interface sends them (camelCase).

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeId {
    node_id: String,
}

#[derive(Deserialize)]
struct ConnectionId {
    id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupOutbound {
    group_tag: String,
    outbound_tag: String,
}

#[derive(Deserialize)]
struct Request {
    request: Value,
}

#[derive(Deserialize)]
struct LanSharePort {
    /// `0`, or absent, picks a free port.
    #[serde(default)]
    port: u64,
}

#[cfg(windows)]
#[derive(Deserialize)]
struct Thumbprint {
    thumbprint: String,
}

#[derive(Deserialize)]
struct Required {
    required: bool,
}

#[derive(Deserialize)]
struct DecodeBody {
    request: desktop_mitm::capture::DecodeRequest,
}

#[derive(Deserialize)]
struct Body {
    file: desktop_mitm::capture::BodyFile,
}

#[derive(Deserialize)]
struct ExportCapture {
    format: String,
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    options: Option<desktop_mitm::capture::ExportOptions>,
}

#[derive(Deserialize)]
struct CaptureSession {
    action: desktop_mitm::sessions::SessionAction,
}

#[derive(Deserialize)]
struct Replay {
    request: desktop_mitm::replay::ReplayRequest,
}

#[derive(Deserialize)]
struct Mapping {
    entry: mappings::Entry,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Host {
    host: String,
    /// Add it as an exclusion; a leading `-` in `host` says the same.
    #[serde(default)]
    exclude: bool,
}

#[derive(Deserialize)]
struct EditHost {
    pattern: String,
    host: String,
    #[serde(default)]
    exclude: bool,
}

#[derive(Deserialize)]
struct HostEnabled {
    pattern: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeDelayArgs {
    node_id: String,
    // The default probe address when a window names none.
    #[serde(default = "default_delay_url")]
    url: String,
}

fn default_delay_url() -> String {
    DELAY_URL.to_string()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NodeCheckupArgs {
    node_id: String,
    #[serde(default)]
    options: CheckupOptions,
}

#[derive(Serialize)]
struct NodeCheckup {
    name: String,
    report: CheckupReport,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeDelaysArgs {
    node_ids: Vec<String>,
    url: String,
}

#[derive(Deserialize)]
struct Connected {
    connected: bool,
}

#[derive(Deserialize)]
struct Clear {
    clear: bool,
}

#[derive(Deserialize)]
struct Notifications {
    #[serde(default)]
    update: Option<NotificationSettings>,
    language: String,
}

#[derive(Deserialize)]
struct OnDemandUpdate {
    #[serde(default)]
    update: Option<OnDemandSettings>,
}

#[derive(Deserialize)]
struct RedirectDraft {
    draft: desktop_dns::redirects::Draft,
    #[serde(default)]
    replacing: Option<String>,
}

#[derive(Deserialize)]
struct DataSource {
    name: String,
    url: String,
}

#[derive(Deserialize)]
struct DataSourceName {
    name: String,
}

#[derive(Deserialize)]
struct MeshConfig {
    config: Value,
}

#[derive(Deserialize)]
struct MeshJoined {
    network: String,
    joined: bool,
}

#[derive(Deserialize)]
struct MeshNetworkName {
    network: String,
}

#[derive(Deserialize)]
struct Device {
    address: String,
    name: String,
}

#[derive(Deserialize)]
struct DeviceAddress {
    address: String,
}

#[derive(Deserialize)]
struct Redirects {
    entries: Vec<desktop_dns::redirects::Entry>,
}

#[derive(Deserialize)]
struct Ask {
    ask: bool,
}

#[derive(Deserialize)]
struct CheckNode {
    name: String,
    server: String,
    port: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditNode {
    node_id: String,
    name: String,
    server: String,
    port: String,
}

#[derive(Deserialize)]
struct Preferences {
    preferences: PreferencesInput,
}

/// A search, for the commands that take one; no `query` is the empty search.
#[derive(Deserialize)]
struct Query {
    #[serde(default)]
    query: String,
}

#[derive(Deserialize)]
struct Enabled {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentAccessArgs {
    read: bool,
    /// Unset keeps the saved switch (a window that does not show it yet).
    #[serde(default)]
    act: Option<bool>,
    content: String,
}

#[derive(Deserialize)]
struct Links {
    urls: Vec<String>,
}

#[derive(Deserialize)]
struct Location {
    location: String,
}

#[derive(Deserialize)]
struct SubscriptionText {
    name: String,
    content: String,
}

#[derive(Deserialize)]
struct Rename {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Interval {
    id: String,
    hours: u32,
}

#[derive(Deserialize)]
struct Mode {
    mode: String,
}

#[derive(Deserialize)]
struct Preset {
    preset: String,
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

#[derive(Deserialize)]
struct DnsText {
    text: desktop_dns::custom::DnsText,
}

#[derive(Deserialize)]
struct Url {
    url: String,
}

#[derive(Deserialize)]
struct PluginText {
    text: String,
    source: String,
}

#[derive(Deserialize)]
struct PluginEnabled {
    id: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RootImport {
    certificate_pem: String,
    private_key_pem: String,
}

// Answers.

/// Where a capture export was saved.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedFile {
    location: String,
}

/// One node's result in a batch delay test, as the Windows backend reports it.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeDelay {
    node_id: String,
    delay_ms: Option<u64>,
    error: Option<String>,
}

fn node_delays(results: Vec<(String, Result<Duration, String>)>) -> Vec<NodeDelay> {
    results
        .into_iter()
        .map(|(node_id, delay)| match delay {
            Ok(delay) => NodeDelay {
                node_id,
                delay_ms: Some(u64::try_from(delay.as_millis()).unwrap_or(u64::MAX)),
                error: None,
            },
            Err(error) => NodeDelay {
                node_id,
                delay_ms: None,
                error: Some(error),
            },
        })
        .collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MitmRootStatus {
    generated: bool,
    trusted: bool,
    /// The root's SHA-1 thumbprint as the Windows certificate store names it, for `remove_certificate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    thumbprint: Option<String>,
}

/// What the overview shows about the path: the address websites see through the proxy, and how long a mainland
/// site takes to answer without it.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct NetworkProbe {
    exit_ip: Option<String>,
    /// The exit's two-letter country code.
    exit_location: Option<String>,
    direct_ms: Option<u64>,
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(6);
const EXIT_TRACE_URL: &str = "https://www.cloudflare.com/cdn-cgi/trace";
const DIRECT_PROBE_URL: &str = "https://www.baidu.com/";

/// `ip` and `loc` from Cloudflare's `key=value` trace lines.
fn parse_trace(body: &str) -> (Option<String>, Option<String>) {
    let field = |name: &str| {
        body.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    (field("ip"), field("loc"))
}

/// Asks through the local proxy on `proxy_port` (when connected) which address the exit has, and times one
/// request to a mainland site that goes around the proxy. A probe that fails leaves its fields empty.
fn probe_network(proxy_port: Option<u16>) -> NetworkProbe {
    let (exit_ip, exit_location) = proxy_port
        .and_then(|port| {
            let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).ok()?;
            let body = reqwest::blocking::Client::builder()
                .timeout(PROBE_TIMEOUT)
                .proxy(proxy)
                .build()
                .ok()?
                .get(EXIT_TRACE_URL)
                .send()
                .ok()?
                .text()
                .ok()?;
            Some(parse_trace(&body))
        })
        .unwrap_or((None, None));
    let direct_ms = reqwest::blocking::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .no_proxy()
        .build()
        .ok()
        .and_then(|client| {
            let started = std::time::Instant::now();
            client.head(DIRECT_PROBE_URL).send().ok()?;
            Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX))
        });
    NetworkProbe {
        exit_ip,
        exit_location,
        direct_ms,
    }
}

/// The body and what the subscription headers say about it. A panel that licenses ANX gets this device's
/// key and answers with its license (`anx_license`); the first time it says so, the request goes once more.
fn http_get_with_meta(url: &str) -> Result<(String, ResponseMeta), String> {
    let licenses = engine::license_store();
    let (body, meta, offered) = http_get_once(url, licenses.as_ref())?;
    if offered {
        if let Ok((body, meta, _)) = http_get_once(url, licenses.as_ref()) {
            return Ok((body, meta));
        }
    }
    Ok((body, meta))
}

/// One download. Errors are [`download_failure`]'s or [`crate::download::LimitedReadError::describe`]'s text,
/// without the URL. The body is read at most [`MAX_SUBSCRIPTION_FILE_BYTES`] (audit 2026-11-25 NET-02): a larger
/// answer fails the download, and the caller keeps the last good subscription.
fn http_get_once(
    url: &str,
    licenses: Option<&anx_license::LicenseStore>,
) -> Result<(String, ResponseMeta, bool), String> {
    // The panel picks the subscription format by User-Agent (same token as the iOS app).
    let mut request = reqwest::blocking::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .user_agent(concat!("AnixOpsNet/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| download_failure(&error))?
        .get(url);
    if let Some(device) = licenses.and_then(|store| store.request_header(url).ok().flatten()) {
        request = request.header(anx_license::HEADER_DEVICE, device);
    }
    let response = request
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| download_failure(&error))?;
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    };
    let meta = ResponseMeta::from_headers(header);
    // A license problem never fails the subscription.
    let offered = licenses
        .and_then(|store| store.record(url, header).ok())
        .unwrap_or(false);
    let declared = response.content_length();
    let body = crate::download::read_subscription_text(response, declared)
        .map_err(|error| error.describe())?;
    Ok((body, meta, offered))
}

/// The largest subscription read, from a file or a download: far above any real one, and what keeps `/dev/zero`,
/// a huge file or an endless answer from filling memory.
const MAX_SUBSCRIPTION_FILE_BYTES: u64 = crate::download::MAX_SUBSCRIPTION_BYTES;

fn too_large() -> String {
    format!(
        "the file is larger than {} MiB, which no subscription is",
        MAX_SUBSCRIPTION_FILE_BYTES / (1024 * 1024)
    )
}

/// What a core in a system service answers for a path: it reads no file for a window.
const NO_PATHS_IN_SERVICE: &str =
    "the core service does not open files: import the file from the window, which reads it as you";

/// The label of a source imported from a file's content: the file's name without its folder, never one that
/// reads as a link (which would make the source updatable) or as pasted links.
fn file_label(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() || name.contains("://") || name == PASTED_LOCATION {
        "subscription file".to_string()
    } else {
        name.chars().take(128).collect()
    }
}

/// A URL's body with its headers' meta, the pasted share links themselves, or, with `read_files`, a local file.
/// Without `read_files` (a core in a system service, and the updates, which only fetch links) a path is refused
/// before anything on disk is touched, so a window cannot learn whether a file exists either.
fn fetch(location: &str, read_files: bool) -> Result<(String, ResponseMeta), String> {
    if location.starts_with("https://") || location.starts_with("http://") {
        return http_get_with_meta(location)
            .map_err(|reason| format!("the subscription could not be downloaded: {reason}"));
    }
    if location.contains("://") {
        return Ok((location.to_string(), ResponseMeta::default()));
    }
    if !read_files {
        return Err(NO_PATHS_IN_SERVICE.to_string());
    }
    read_subscription_file(location).map(|content| (content, ResponseMeta::default()))
}

/// Why a download failed, without the address: reqwest's own text names the full URL, and a subscription URL
/// carries its token, while this text reaches the window, the notification, the saved state and the log. Same
/// reasons as the Windows client's `describe_download_error`.
fn download_failure(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "the download timed out".to_string()
    } else if let Some(status) = error.status() {
        format!("the server answered HTTP status {}", status.as_u16())
    } else if error.is_connect() {
        "the server could not be reached".to_string()
    } else if error.is_body() || error.is_decode() {
        "the answer could not be read".to_string()
    } else {
        "the download failed".to_string()
    }
}

/// A local subscription file, in the user's own process: only a regular file, at most
/// [`MAX_SUBSCRIPTION_FILE_BYTES`]. Network and device paths (`\\server\share`, `\\.\`) are not opened on
/// Windows.
fn read_subscription_file(location: &str) -> Result<String, String> {
    use std::io::Read;

    if cfg!(windows) && (location.starts_with("\\\\") || location.starts_with("//")) {
        return Err(
            "network and device paths are not opened: copy the file to this computer first"
                .to_string(),
        );
    }
    let path = match location.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map_or_else(
            || PathBuf::from(location),
            |home| PathBuf::from(home).join(rest),
        ),
        None => PathBuf::from(location),
    };
    let unreadable =
        |error: std::io::Error| format!("{} could not be read: {error}", path.display());
    let not_a_file = || format!("{} is not a file", path.display());
    // Checked before opening: opening a FIFO would wait for a writer.
    if !fs::metadata(&path).map_err(unreadable)?.is_file() {
        return Err(not_a_file());
    }
    let file = fs::File::open(&path).map_err(unreadable)?;
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(not_a_file());
    }
    let mut content = String::new();
    file.take(MAX_SUBSCRIPTION_FILE_BYTES + 1)
        .read_to_string(&mut content)
        .map_err(unreadable)?;
    if content.len() as u64 > MAX_SUBSCRIPTION_FILE_BYTES {
        return Err(too_large());
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mesh_gate_refusal_is_not_retried() {
        let gated = crate::refusal::coded(crate::backend::mesh::GATED_CODE, "gated");
        assert_eq!(super::on_demand_retry_wait(&gated, 1), None);
        assert!(super::on_demand_retry_wait("the VPN is not on", 1).is_some());
    }

    use super::*;

    #[test]
    fn the_mesh_alone_routes_only_the_mesh() {
        let tunnel = mesh::Tunnel {
            routes: vec!["10.144.144.0/24".to_string()],
            routes_version: 1,
            dns_servers: vec!["198.18.0.2".to_string()],
            match_domains: vec!["office.internal".to_string()],
            refused: Vec::new(),
        };
        let interface = TunnelInterface::mesh(Some(&tunnel));
        let proxy = TunnelInterface::proxy();
        assert_eq!(interface.addresses, proxy.addresses);
        assert_eq!(interface.mtu, proxy.mtu);
        assert_eq!(interface.routes, ["10.144.144.0/24", "198.18.0.2/32"]);
        assert_eq!(interface.dns_servers, ["198.18.0.2"]);
        // Before the engine answers, nothing is routed and the device keeps its DNS.
        let empty = TunnelInterface::mesh(None);
        assert!(empty.routes.is_empty() && empty.dns_servers.is_empty());
    }

    #[test]
    fn the_root_file_is_named_after_its_fingerprint() {
        assert_eq!(
            root_download_name("ab:cd:01:23:45:67:89:EF:00"),
            "AnixOps-Net-HTTPS-root-ABCD0123.crt"
        );
        // A new root never takes an old root's name.
        assert_ne!(
            root_download_name("AB:CD:01:23:45:67:89:EF"),
            root_download_name("AB:CD:01:24:45:67:89:EF")
        );
        assert_eq!(root_download_name(""), "AnixOps-Net-HTTPS-root.crt");
    }

    #[test]
    fn saved_file_answers_read_as_operation_results() {
        let plain = json(SavedFileResult {
            message: "Saved".to_string(),
            ..SavedFileResult::default()
        })
        .unwrap();
        assert_eq!(plain, serde_json::json!({"message": "Saved"}));
        let located = json(SavedFileResult {
            message: "Saved".to_string(),
            location: Some("Download/a.log".to_string()),
            save_error: Some("denied".to_string()),
            ..SavedFileResult::default()
        })
        .unwrap();
        assert_eq!(
            located,
            serde_json::json!({"message": "Saved", "location": "Download/a.log", "saveError": "denied"})
        );
    }

    #[test]
    fn trace_gives_the_exit_address_and_country() {
        let body = "fl=1\nip=203.0.113.7\nts=1\nloc=JP\n";
        assert_eq!(
            parse_trace(body),
            (Some("203.0.113.7".to_string()), Some("JP".to_string()))
        );
        assert_eq!(parse_trace("ip=\n"), (None, None));
    }

    #[test]
    fn batch_delays_keep_the_interface_shape() {
        let answer = json(node_delays(vec![
            ("a".to_string(), Ok(Duration::from_millis(42))),
            ("b".to_string(), Err("timed out".to_string())),
        ]))
        .unwrap();
        assert_eq!(
            answer,
            serde_json::json!([
                {"nodeId": "a", "delayMs": 42, "error": null},
                {"nodeId": "b", "delayMs": null, "error": "timed out"},
            ])
        );
    }

    /// A client whose engine can run without a node or a device: direct connections on any free port.
    fn direct_client(name: &str) -> (Arc<Client>, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-client-tun-{name}-{}-{}",
            std::process::id(),
            unix_seconds()
        ));
        let client = Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
        );
        {
            let mut backend = client.backend();
            backend.set_direct_egress(true).unwrap();
            backend.listen_on_any_port();
        }
        (client, dir)
    }

    fn code_of(result: &Result<OperationResult, String>) -> String {
        match result {
            Ok(done) => done.code.unwrap_or_default().to_string(),
            Err(refusal) => refusal::split(refusal)
                .map(|(code, _)| code.to_string())
                .unwrap_or_default(),
        }
    }

    #[test]
    fn tun_mode_switched_while_disconnected_is_kept_for_the_next_connection() {
        let (client, dir) = direct_client("off");
        let never = |_: &Client| -> Result<(), String> { Err("no device".to_string()) };
        let result = client.switch_tun_mode(true, &never);
        assert!(code_of(&result).starts_with("tun.on_next"), "{result:?}");
        assert!(client.backend().tun_mode());
        assert!(!client.backend().engine_running());
        let result = client.switch_tun_mode(false, &never);
        assert_eq!(code_of(&result), "tun.off_next");
        assert!(!client.backend().tun_mode());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_gateway_is_off_and_refused_while_disconnected() {
        let (client, dir) = direct_client("gateway");
        let status = client.invoke("gateway_status", Value::Null);
        if cfg!(any(target_os = "linux", windows)) {
            let status = status.unwrap();
            assert_eq!(status["on"], false);
            assert_eq!(status["available"], false);
            assert_eq!(status["reason"], "not_connected");
            assert_eq!(status["dns"], "198.18.0.2");
            let refused = client
                .invoke("set_gateway", serde_json::json!({ "enabled": true }))
                .unwrap_err();
            assert!(
                refused.starts_with("error.gateway_not_connected: "),
                "{refused}"
            );
            // Off is always allowed, and changes nothing.
            let off = client
                .invoke("set_gateway", serde_json::json!({ "enabled": false }))
                .unwrap();
            assert_eq!(off["on"], false);
        } else {
            assert!(status.is_err());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tun_mode_switched_while_connected_reconnects_in_one_step() {
        let (client, dir) = direct_client("live");
        client.backend().connect().unwrap();
        assert!(client.backend().engine_running());
        let opened = std::cell::Cell::new(0);
        let open = |_: &Client| -> Result<(), String> {
            opened.set(opened.get() + 1);
            Ok(())
        };
        let result = client.switch_tun_mode(true, &open);
        assert_eq!(code_of(&result), "tun.on", "{result:?}");
        assert!(client.backend().tun_mode());
        assert!(client.backend().engine_running());
        assert_eq!(opened.get(), 1);
        // The same value again changes nothing and does not reconnect.
        assert_eq!(code_of(&client.switch_tun_mode(true, &open)), "tun.on");
        assert_eq!(opened.get(), 1);
        let result = client.switch_tun_mode(false, &open);
        assert_eq!(code_of(&result), "tun.off", "{result:?}");
        assert!(!client.backend().tun_mode());
        assert!(client.backend().engine_running());
        let _ = client.backend().disconnect();
        let _ = fs::remove_dir_all(dir);
    }

    fn auto_recover(on: bool) -> crate::backend::PreferencesInput {
        crate::backend::PreferencesInput {
            start_after_login: false,
            auto_connect: false,
            auto_subscription_refresh: None,
            auto_recover_core: Some(on),
            auto_select_fastest_node: None,
        }
    }

    #[test]
    fn recovery_starts_the_engine_when_nothing_changed() {
        let (client, dir) = direct_client("recover-ok");
        client
            .backend()
            .save_preferences(&auto_recover(true))
            .unwrap();
        let since = client.backend().disconnect_count();
        assert_eq!(client.recover_once(since, &|_| Ok(())), Recovery::Done);
        assert!(client.backend().engine_running());
        let _ = client.backend().disconnect();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_disconnect_in_the_retry_window_stops_the_recovery() {
        let (client, dir) = direct_client("recover-disconnect");
        client
            .backend()
            .save_preferences(&auto_recover(true))
            .unwrap();
        let since = client.backend().disconnect_count();
        // The first try fails; the user disconnects before the retry.
        assert_eq!(
            client.recover_once(since, &|_| Err("no device".to_string())),
            Recovery::Failed
        );
        let _ = client.backend().disconnect();
        let opened = std::cell::Cell::new(0);
        let open = |_: &Client| {
            opened.set(opened.get() + 1);
            Ok(())
        };
        assert_eq!(client.recover_once(since, &open), Recovery::Abandoned);
        assert_eq!(opened.get(), 0, "the tunnel must not be opened again");
        assert!(!client.backend().engine_running());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_disconnect_while_the_tunnel_opens_stops_the_recovery() {
        let (client, dir) = direct_client("recover-during-open");
        client
            .backend()
            .save_preferences(&auto_recover(true))
            .unwrap();
        let since = client.backend().disconnect_count();
        let open = |client: &Client| {
            let _ = client.backend().disconnect();
            Ok(())
        };
        assert_eq!(client.recover_once(since, &open), Recovery::Abandoned);
        assert!(!client.backend().engine_running());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn turning_the_setting_off_in_the_retry_window_stops_the_recovery() {
        let (client, dir) = direct_client("recover-off");
        client
            .backend()
            .save_preferences(&auto_recover(true))
            .unwrap();
        let since = client.backend().disconnect_count();
        assert_eq!(
            client.recover_once(since, &|_| Err("no device".to_string())),
            Recovery::Failed
        );
        client
            .backend()
            .save_preferences(&auto_recover(false))
            .unwrap();
        assert_eq!(client.recover_once(since, &|_| Ok(())), Recovery::Abandoned);
        assert!(!client.backend().engine_running());
        // Switched off while the tunnel opens: nothing is started either.
        client
            .backend()
            .save_preferences(&auto_recover(true))
            .unwrap();
        let open = |client: &Client| {
            client
                .backend()
                .save_preferences(&auto_recover(false))
                .unwrap();
            Ok(())
        };
        assert_eq!(client.recover_once(since, &open), Recovery::Abandoned);
        assert!(!client.backend().engine_running());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn recovery_is_off_for_a_config_without_the_key() {
        let preferences: crate::backend::state::Preferences =
            serde_json::from_str(r#"{"auto_connect":true}"#).unwrap();
        assert!(!preferences.auto_recover_core);
        assert!(preferences.auto_connect);
    }

    #[test]
    fn snapshot_and_overview_wait_for_a_tun_switch_to_finish() {
        let (client, dir) = direct_client("settled");
        client.backend().connect().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let shared = Arc::clone(&client);
        let open = move |_: &Client| -> Result<(), String> {
            // Readers ask while the engine is stopped and the switch already saved: they must not answer yet.
            for command in ["runtime_snapshot", "overview"] {
                let (sender, client) = (sender.clone(), Arc::clone(&shared));
                std::thread::spawn(move || {
                    let _ = sender.send((command, client.invoke(command, Value::Null)));
                });
            }
            Ok(())
        };
        // `open` ends inside the switch; the readers are let through when it has connected again.
        let result = client.switch_tun_mode(true, &open);
        assert_eq!(code_of(&result), "tun.on", "{result:?}");
        let mut answered = 0;
        while let Ok((command, answer)) = receiver.recv_timeout(Duration::from_secs(10)) {
            let answer = answer.unwrap();
            if command == "runtime_snapshot" {
                assert_eq!(answer["tunModeEnabled"], true, "{answer}");
            } else {
                assert_eq!(answer["state"], "connected", "{answer}");
            }
            answered += 1;
            if answered == 2 {
                break;
            }
        }
        assert_eq!(answered, 2);
        let _ = client.backend().disconnect();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tun_mode_that_cannot_open_goes_back_and_the_connection_runs_on() {
        let (client, dir) = direct_client("rollback");
        client.backend().connect().unwrap();
        // The device cannot be made whenever TUN mode is asked for.
        let open = |client: &Client| -> Result<(), String> {
            if client.backend().tun_mode() {
                Err("wintun.dll could not be loaded".to_string())
            } else {
                Ok(())
            }
        };
        let result = client.switch_tun_mode(true, &open);
        assert_eq!(code_of(&result), "error.tun_on_failed", "{result:?}");
        let message = result.unwrap_err();
        assert!(
            message.contains("wintun.dll could not be loaded"),
            "{message}"
        );
        assert!(!client.backend().tun_mode(), "the switch went back");
        assert!(
            client.backend().engine_running(),
            "the engine runs as before"
        );
        // What is saved is the old value as well.
        let saved = client.backend().snapshot();
        assert!(!saved.tun_mode_enabled);
        assert_eq!(saved.connection, "Connected");
        let _ = client.backend().disconnect();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn arguments_are_read_as_the_interface_sends_them() {
        let NodeDelaysArgs { node_ids, url } =
            parse(serde_json::json!({"nodeIds": ["a", "b"], "url": "https://x"})).unwrap();
        assert_eq!(node_ids, ["a", "b"]);
        assert_eq!(url, "https://x");
        let ExportCapture { id, options, .. } =
            parse(serde_json::json!({"format": "har", "id": null})).unwrap();
        assert_eq!(id, None);
        assert!(options.is_none());
        let OnDemandUpdate { update } = parse(serde_json::json!({})).unwrap();
        assert!(update.is_none());
        assert!(parse::<NodeId>(serde_json::json!({"node_id": "a"})).is_err());
    }

    struct NoPlatform;

    impl Platform for NoPlatform {}

    /// A platform with a system VPN, as Android's.
    struct Vpn;

    impl Platform for Vpn {
        fn has_system_vpn(&self) -> bool {
            true
        }
    }

    /// A platform that makes the adapter for the mesh alone itself, as the Windows service does.
    struct OwnAdapter;

    impl Platform for OwnAdapter {
        fn mesh_only_host(&self) -> MeshOnlyHost {
            MeshOnlyHost::OwnAdapter
        }
    }

    #[test]
    fn the_platform_says_how_the_mesh_alone_runs() {
        // The VPN is the platform's own: Android runs the mesh alone in it, and nothing else changes for it.
        assert_eq!(Vpn.mesh_only_host(), MeshOnlyHost::SystemVpn);
        // Windows makes the adapter itself, without having a system VPN, where its platform says so; no other desktop
        // runs the mesh alone yet.
        assert!(!NoPlatform.has_system_vpn());
        // Windows' platform in the service says `OwnAdapter` itself (client-service `WindowPlatform`): a platform that
        // says nothing never makes an adapter.
        assert_eq!(NoPlatform.mesh_only_host(), MeshOnlyHost::None);
        // Having an adapter of its own does not make traffic go through a system VPN: the proxy, the Wi-Fi rules and
        // the diagnostics report keep asking [`Platform::has_system_vpn`].
        assert!(!OwnAdapter.has_system_vpn());
    }

    /// A network saved, joined, left or removed answers what the engine answered, whatever the platform does about
    /// the mesh alone; with no network joined there is nothing to start or to stop.
    #[test]
    fn a_mesh_change_answers_what_the_engine_answered() {
        let answer = serde_json::json!({ "ok": true });
        for (number, platform) in [
            Arc::new(NoPlatform) as Arc<dyn Platform>,
            Arc::new(OwnAdapter),
        ]
        .into_iter()
        .enumerate()
        {
            let dir = std::env::temp_dir().join(format!(
                "anixops-net-mesh-change-{}-{}-{number}",
                std::process::id(),
                unix_seconds()
            ));
            let client = Client::open(
                Config {
                    dir: dir.clone(),
                    executable: dir.join("anixops-net"),
                    shared_service: false,
                },
                platform,
            );
            assert_eq!(client.mesh_changed(answer.clone()), answer);
            assert!(!client.backend().mesh_only_running());
            let _ = fs::remove_dir_all(dir);
        }
    }

    /// The bug this replaced: a saved network with the proxy off showed "joining" for ever on Linux, because nothing
    /// ever started the engine for the mesh alone. Where the daemon cannot make its TUN device (not root, no
    /// `/dev/net/tun`) the page now says the network failed and why; where it can (root), the engine runs and leaving
    /// the network stops it again.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_joined_network_with_the_proxy_off_runs_or_fails_visibly() {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-mesh-linux-{}-{}",
            std::process::id(),
            unix_seconds()
        ));
        let client = Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(OwnAdapter),
        );
        let config = serde_json::json!({ "config": {
            "config_version": 1,
            "network": { "name": "linux-mesh-only", "secret": "linux-mesh-only-secret", "kind": "legacy" },
            "node": { "role": "access", "address": "10.144.144.5/24" },
            "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }]
        } });
        client.invoke("save_mesh_network", config).unwrap();
        let status = client
            .backend()
            .runtime_control(&serde_json::json!({ "cmd": "mesh_status" }))
            .unwrap();
        // SAFETY: plain getter.
        let root = unsafe { libc::geteuid() } == 0;
        if client.backend().mesh_only_running() {
            // Root with the device: the engine answers (so the placeholder's marker is not there) and its device is up.
            assert!(root, "a process that is not root made a TUN device");
            assert!(status["network"].get("engineRunning").is_none(), "{status}");
            assert_eq!(crate::backend::mesh_device::devices().len(), 1);
        } else {
            let network = &status["network"];
            assert_eq!(network["state"], "failed", "{status}");
            assert_eq!(network["engineRunning"], false, "{status}");
            let code = network["failure"]["code"].as_str().unwrap_or_default();
            // Not root: the system refuses the device, and says so by its error code, not by anything that went wrong
            // otherwise. Without /dev/net/tun at all (a container) it is `other`.
            let expected = if root || !Path::new("/dev/net/tun").exists() {
                "other"
            } else {
                "permission_denied"
            };
            assert_eq!(code, expected, "{status}");
        }
        client
            .invoke(
                "remove_mesh_network",
                serde_json::json!({ "network": "linux-mesh-only" }),
            )
            .unwrap();
        assert!(!client.backend().mesh_only_running());
        assert!(crate::backend::mesh_device::devices().is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn commands_answer_by_name() {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-client-test-{}-{}",
            std::process::id(),
            unix_seconds()
        ));
        let client = Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
        );
        let snapshot = client.invoke("runtime_snapshot", Value::Null).unwrap();
        assert!(snapshot.get("connection").is_some());
        // The overview page's answer: a client that was never given anything is not connected.
        let overview = client.invoke("overview", Value::Null).unwrap();
        assert_eq!(overview["state"], "disconnected");
        assert_eq!(overview["node"], Value::Null);
        assert_eq!(overview["error"], Value::Null);
        assert_eq!(overview["traffic"], Value::Null);
        assert!(overview["canConnect"].is_boolean());
        // The proxies page's answer: no subscription, so no node, searched or not.
        for args in [
            serde_json::json!({}),
            serde_json::json!({ "query": "tokyo" }),
        ] {
            let proxies = client.invoke("proxies", args).unwrap();
            assert_eq!(
                proxies,
                serde_json::json!({ "total": 0, "shown": 0, "sections": [] })
            );
        }
        assert_eq!(
            client
                .invoke("subscriptions", serde_json::json!({}))
                .unwrap(),
            serde_json::json!({ "subscriptions": [] })
        );
        assert_eq!(
            client.invoke("groups", serde_json::json!({})).unwrap(),
            serde_json::json!({ "groups": [] })
        );
        // No engine runs: there is nothing to list, searched or not, and nothing to close.
        for args in [Value::Null, serde_json::json!({ "query": "google" })] {
            assert_eq!(
                client.invoke("connections", args).unwrap(),
                serde_json::json!({ "running": false, "total": 0, "connections": [] })
            );
        }
        assert!(client
            .invoke("close_connection", serde_json::json!({ "id": 1 }))
            .is_err());
        assert!(client
            .invoke("close_connection", serde_json::json!({}))
            .is_err());
        assert!(client.invoke("close_connections", Value::Null).is_err());
        for (server, port, problem) in [
            ("hk.example", "443", None),
            ("", "443", Some("server.empty")),
            ("hk example", "443", Some("server.invalid")),
            ("hk.example", "0", Some("port.invalid")),
        ] {
            assert_eq!(
                client
                    .invoke(
                        "check_node",
                        serde_json::json!({ "name": "HK", "server": server, "port": port })
                    )
                    .unwrap(),
                serde_json::json!({ "problem": problem })
            );
        }
        assert_eq!(
            client
                .invoke("test_proxies", serde_json::json!({}))
                .unwrap(),
            serde_json::json!({ "tested": 0, "answered": 0 })
        );
        // The windows' shared logic answers through the same door.
        assert_eq!(
            client.invoke(
                "view.parse_app_link",
                serde_json::json!({ "link": "anixops://connect" })
            ),
            Ok(serde_json::json!({ "action": "connect" }))
        );
        assert_eq!(
            client
                .invoke("list_subscriptions", serde_json::json!({}))
                .unwrap(),
            serde_json::json!([])
        );
        assert_eq!(
            client.invoke("install_driver", Value::Null),
            Err(UNAVAILABLE.to_string())
        );
        assert_eq!(
            client.invoke("no_such_command", Value::Null),
            Err("unknown command no_such_command".to_string())
        );
        assert!(client
            .invoke("switch_node", serde_json::json!({}))
            .unwrap_err()
            .starts_with("invalid arguments"));
        // Node checkup: unknown nodes and unknown options are refused before anything is sent.
        assert_eq!(
            client.invoke("node_checkup", serde_json::json!({ "nodeId": "gone" })),
            Err("error.node_missing: the node is not in any subscription".to_string())
        );
        assert!(client
            .invoke(
                "node_checkup",
                serde_json::json!({ "nodeId": "gone", "options": { "rounds": 3 } })
            )
            .unwrap_err()
            .starts_with("invalid arguments"));
        // A change to the decryption list says what was changed, then what that did to the connection.
        assert_eq!(
            client
                .invoke(
                    "add_decrypt_host",
                    serde_json::json!({ "host": "-ads.example.com" })
                )
                .unwrap(),
            serde_json::json!({
                "message": "Excluding ads.example.com; turn on HTTPS decryption for it to take effect",
                "code": "decrypt.excluding",
                "params": { "host": "ads.example.com" },
                "follow": "plugins.need_decryption",
            })
        );
        assert!(!client.receive_app_links(vec!["https://example.com".to_string()]));
        assert!(client.receive_app_links(vec!["anixops://connect".to_string()]));
        assert_eq!(
            client.invoke("take_app_links", Value::Null).unwrap(),
            serde_json::json!(["anixops://connect"])
        );
        assert_eq!(
            client.invoke("take_app_links", Value::Null).unwrap(),
            serde_json::json!([])
        );
        // The program the system starts for a link hands it over by the command.
        assert_eq!(
            client
                .invoke(
                    "receive_app_links",
                    serde_json::json!({ "urls": ["anixops://toggle", "https://example.com"] })
                )
                .unwrap(),
            serde_json::json!({ "accepted": true })
        );
        assert_eq!(
            client.invoke("take_app_links", Value::Null).unwrap(),
            serde_json::json!(["anixops://toggle"])
        );
        client.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    /// The LAN share commands answer the kept credentials and change them. Linux keeps them in a file here (one is
    /// already there, so the test never reaches the runner's keyring).
    #[cfg(all(not(windows), not(target_os = "android")))]
    #[test]
    fn lan_share_credentials_are_kept_shown_and_changed() {
        let dir = scratch("lan-share");
        let kept = desktop_mitm::phone::LanShareAuth {
            required: true,
            username: "anx-abcdef".to_string(),
            password: "abcdefghjkmnpqrstuvw".to_string(),
        };
        desktop_mitm::sessions::write_private(
            &dir.join("lan-share-auth.json"),
            &kept.to_bytes().unwrap(),
        )
        .unwrap();
        let client = Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
        );
        assert_eq!(
            client.invoke("lan_share_auth", Value::Null).unwrap(),
            serde_json::json!({
                "required": true,
                "username": "anx-abcdef",
                "password": "abcdefghjkmnpqrstuvw",
            })
        );
        let off = client
            .invoke(
                "set_lan_share_auth_required",
                serde_json::json!({ "required": false }),
            )
            .unwrap();
        assert_eq!(off["required"], false);
        assert_eq!(off["password"], kept.password);
        let fresh = client
            .invoke("regenerate_lan_share_auth", Value::Null)
            .unwrap();
        assert_eq!(fresh["required"], false);
        assert_ne!(fresh["password"], kept.password);
        assert_eq!(client.invoke("lan_share_auth", Value::Null).unwrap(), fresh);
        client.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    /// The share's switch is the user's setting: kept without an engine, refused on bad ports, never counted as
    /// running without the engine, and put back to off by stop. Linux keeps the credentials in a file here (one is
    /// already there, so the test never reaches the runner's keyring).
    #[cfg(all(not(windows), not(target_os = "android")))]
    #[test]
    fn lan_share_is_a_kept_setting_that_runs_only_with_the_engine() {
        let dir = scratch("lan-share-start");
        let kept = desktop_mitm::phone::LanShareAuth {
            required: true,
            username: "anx-abcdef".to_string(),
            password: "abcdefghjkmnpqrstuvw".to_string(),
        };
        desktop_mitm::sessions::write_private(
            &dir.join("lan-share-auth.json"),
            &kept.to_bytes().unwrap(),
        )
        .unwrap();
        let client = Client::open(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
        );
        for port in [80, 1023, 65536] {
            let error = client
                .invoke("start_lan_share", serde_json::json!({ "port": port }))
                .unwrap_err();
            assert!(error.contains("between 1024 and 65535"), "{error}");
        }
        let off = client.invoke("lan_share", Value::Null).unwrap();
        assert_eq!(off["enabled"], false);
        assert_eq!(off["running"], false);
        assert_eq!(off["port"], 8899);
        // Switched on without an engine: kept, but nothing runs and no address is offered.
        let on = client
            .invoke("start_lan_share", serde_json::json!({ "port": 9000 }))
            .unwrap();
        assert_eq!(on["enabled"], true);
        assert_eq!(on["running"], false);
        assert_eq!(on["port"], 9000);
        assert_eq!(on["addresses"], serde_json::json!([]));
        let kept = crate::backend::lan_share::load(&dir);
        assert!(kept.enabled);
        assert_eq!(kept.port, 9000);
        let off = client.invoke("stop_lan_share", Value::Null).unwrap();
        assert_eq!(off["enabled"], false);
        assert!(!crate::backend::lan_share::load(&dir).enabled);
        client.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    /// A user session that keeps a certificate store of its own, in memory.
    struct StoreSession {
        trusted: Arc<Mutex<Vec<String>>>,
    }

    impl UserSession for StoreSession {
        fn proxy_settings(&self) -> Option<&'static str> {
            None
        }
        fn apply_proxy(
            &self,
            _port: u16,
        ) -> Result<crate::backend::system_proxy::ProxyBackup, String> {
            Err("no proxy".to_string())
        }
        fn restore_proxy(
            &self,
            _backup: &crate::backend::system_proxy::ProxyBackup,
        ) -> Result<(), String> {
            Ok(())
        }
        fn starts_after_login(&self) -> bool {
            false
        }
        fn set_start_after_login(&self, _enabled: bool) -> Result<(), String> {
            Ok(())
        }
        fn trusts_root(&self, pem: &str) -> Option<bool> {
            Some(self.trusted.lock().unwrap().iter().any(|held| held == pem))
        }
        fn trust_root(&self, pem: &str) -> Result<(), String> {
            self.trusted.lock().unwrap().push(pem.to_string());
            Ok(())
        }
        fn untrust_root(&self, pem: &str) -> Result<(), String> {
            self.trusted.lock().unwrap().retain(|held| held != pem);
            Ok(())
        }
    }

    /// Install puts the app's own root into the user's store; removal names it by thumbprint and refuses any other.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn certificate_install_and_removal_touch_only_the_apps_root_in_the_users_store() {
        let dir = scratch("certificate");
        let trusted = Arc::new(Mutex::new(Vec::new()));
        let client = Client::open_with_session(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
            Box::new(StoreSession {
                trusted: trusted.clone(),
            }),
        );
        let root = client.backend().ensure_mitm_root().unwrap();
        let pem = fs::read_to_string(&root.certificate_path).unwrap();
        let thumbprint = desktop_mitm::thumbprint(&pem).unwrap();
        // A thumbprint that is not the app's root is refused and nothing changes.
        assert!(client.remove_certificate(&"AB".repeat(20)).is_err());
        client.install_certificate().unwrap();
        assert_eq!(*trusted.lock().unwrap(), vec![pem.clone()]);
        // Installing again asks nothing more.
        client.install_certificate().unwrap();
        assert_eq!(trusted.lock().unwrap().len(), 1);
        assert!(client.remove_certificate(&"AB".repeat(20)).is_err());
        assert_eq!(trusted.lock().unwrap().len(), 1);
        // Colons and lower case, as the Windows certificate window shows them, name the same root.
        let shown: Vec<String> = thumbprint
            .as_bytes()
            .chunks(2)
            .map(|pair| String::from_utf8_lossy(pair).to_lowercase())
            .collect();
        client.remove_certificate(&shown.join(":")).unwrap();
        assert!(trusted.lock().unwrap().is_empty());
        client.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    /// With no store of the user's own (the session of the process itself), the certificate commands refuse.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn certificate_commands_refuse_without_a_user_store() {
        let dir = scratch("certificate-none");
        let client = Client::open_with_session(
            Config {
                dir: dir.clone(),
                executable: dir.join("anixops-net"),
                shared_service: false,
            },
            Arc::new(NoPlatform),
            Box::new(LocalSession::new(None, None, dir.join("anixops-net"))),
        );
        let error = client.install_certificate().unwrap_err();
        assert!(error.contains("no certificate store"), "{error}");
        client.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    const LINK: &str = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@82.47.34.99:11111#HK";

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
        let refused =
            act(serde_json::json!({ "action": "set_mode", "mode": "global" })).unwrap_err();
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
        let missing =
            act(serde_json::json!({ "action": "select_node", "node": "JP" })).unwrap_err();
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

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-client-{name}-{}-{}",
            std::process::id(),
            unix_seconds()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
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
}
