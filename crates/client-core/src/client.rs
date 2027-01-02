//! Shared client commands and background work for the native desktop services and the Android JNI bridge.
//! [`Client::invoke`] dispatches commands by name and accepts JSON arguments.
//!
//! What the platform does itself (the system VPN, the shared Downloads folder, the key store, the current
//! network, system notifications) sits behind [`Platform`].

pub mod agent;
pub mod cli;

mod environments;
mod handlers;
mod impl_background;
mod impl_capture;
mod impl_gateway;
mod impl_mesh;
#[cfg(not(target_vendor = "apple"))]
mod impl_mesh_device;
mod impl_mitm;
mod impl_nodes;
mod impl_sync;
mod impl_tunnel;
mod phone;
mod sync_service;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
#[cfg(any(target_os = "linux", windows))]
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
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

use self::handlers::handler;

pub use impl_sync::PlatformKeys;
/// The network a [`Platform`] reports.
pub use on_demand::Network;
pub use sync_service::SyncSetup;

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
const NO_SYNC_KEYS: &str = "this platform keeps the sync data key itself";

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
    /// The addresses the engine chose for itself (`tunnel.addresses`) follow the proxy's, so that a change of one is a
    /// change of the interface, which the route watch applies by opening the tunnel again.
    pub fn mesh(tunnel: Option<&mesh::Tunnel>) -> Self {
        let (routes, dns_servers) = mesh::Tunnel::routes_and_dns(tunnel);
        let mut base = Self::proxy();
        for address in tunnel.map(|tunnel| &tunnel.addresses).into_iter().flatten() {
            // The proxy's own addresses stay as they are: the same address twice is refused by a VPN.
            let host = address.split('/').next().unwrap_or_default();
            if !base
                .addresses
                .iter()
                .any(|known| known.split('/').next() == Some(host))
            {
                base.addresses.push(address.clone());
            }
        }
        Self {
            routes,
            dns_servers,
            ..base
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

    /// The data key of a sync vault, as base64, unwrapped by the platform's key store (Android: the Keystore);
    /// `None` when none is kept. Asked through [`PlatformKeys`].
    fn sync_key(&self, vault_id: &str) -> Result<Option<String>, String> {
        let _ = vault_id;
        Err(NO_SYNC_KEYS.to_string())
    }

    /// Keeps the data key of a sync vault in the platform's key store.
    fn store_sync_key(&self, vault_id: &str, key_base64: &str) -> Result<(), String> {
        let _ = (vault_id, key_base64);
        Err(NO_SYNC_KEYS.to_string())
    }

    /// Removes the data key of a sync vault; removing what is not there succeeds.
    fn delete_sync_key(&self, vault_id: &str) -> Result<(), String> {
        let _ = vault_id;
        Err(NO_SYNC_KEYS.to_string())
    }

    /// Certificate authorities only the platform can read (DER, as base64), which sync trusts besides the
    /// built-in and system ones (Android: `AndroidCAStore`). Desktop systems have none.
    fn ca_roots(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    /// The absolute path of the directory where the engine keeps the address it chose for itself (`mesh_state_dir`):
    /// private to the app and kept out of backups (Android: `noBackupFilesDir/mesh-state`). The engine makes it. An error:
    /// this platform has none (yet), and the engine then starts without one.
    fn mesh_state_dir(&self) -> Result<String, String> {
        Err("this platform has no directory for the mesh state".to_string())
    }

    /// The network the device is on, for the Wi-Fi rules; `ask` asks for the permission that reveals the
    /// Wi-Fi name when it is withheld. `None` where the platform does not read it (Linux desktop).
    fn current_network(&self, ask: bool) -> Option<Network> {
        let _ = ask;
        None
    }

    /// The default gateway of the physical network where the platform reads it (Android); `None` elsewhere, and the
    /// client reads the routing table itself (`backend::router`).
    fn router(&self) -> Option<std::net::IpAddr> {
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

    /// As [`Platform::confirm_action`], for an action a paired computer asked for (docs/mcp-mobile.md): the
    /// confirmation names the computer. The default refuses: a platform that cannot show which computer asks
    /// confirms nothing for one.
    ///
    /// It must return within `client_mcp::agent::CONFIRMATION_TIMEOUT` (60 seconds) of being called, with
    /// `Answer::NoAnswer` when the user has not chosen: the computer waits only so long for its action.
    /// Several computers may ask at once, on their own threads, so the interface has to queue the
    /// confirmations; the time one waits in that queue counts toward its 60 seconds.
    fn confirm_computer_action(
        &self,
        computer_id: &str,
        computer_name: &str,
        action: &client_mcp::Action,
    ) -> Result<client_mcp::agent::Confirmation, String> {
        let _ = (computer_id, computer_name, action);
        Err("this app cannot ask to confirm the action of a computer".to_string())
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
    /// AI tools on a paired computer (phones only, docs/mcp-mobile.md).
    phone: phone::PhoneLink,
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
    /// The scans of advertised subnets the user asked for.
    scans: subnet_scan::Scanner,
    /// Held for the whole of a TUN mode switch ([`Client::switch_tun_mode`]), which stops the engine and starts
    /// it again in steps with the backend let go between them. The snapshot and the overview wait for it, so
    /// that nobody reads the new switch beside the stopped engine; the switch answers only once connected again.
    tun_switch: Mutex<()>,
    /// Held while the engine is brought in line with the managed device ([`Client::mesh_device_engine`]).
    #[cfg(not(target_vendor = "apple"))]
    mesh_device_turn: Mutex<()>,
    /// One sync operation at a time ([`Client::sync_host`]).
    sync_round: Mutex<()>,
    /// The sync service, where the platform started one ([`Client::start_sync`]).
    sync: OnceLock<Arc<dyn sync_service::SyncCommands>>,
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
        #[cfg(not(target_vendor = "apple"))]
        let backend = backend.with_mesh_device();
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
            phone: Default::default(),
            shared_service,
            gateway: Mutex::new(crate::backend::gateway::Gateway::new(gateway_dir)),
            gateway_generation: AtomicU64::new(0),
            #[cfg(target_os = "android")]
            mesh_watch: Arc::new(AtomicU64::new(0)),
            #[cfg(any(target_os = "linux", windows))]
            mesh_connecting: AtomicUsize::new(0),
            #[cfg(any(target_os = "linux", windows))]
            mesh_ending: AtomicBool::new(false),
            scans: Default::default(),
            tun_switch: Mutex::new(()),
            #[cfg(not(target_vendor = "apple"))]
            mesh_device_turn: Mutex::new(()),
            sync_round: Mutex::new(()),
            sync: OnceLock::new(),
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
        #[cfg(not(target_vendor = "apple"))]
        self.start_mesh_device();
        self.start_gateway_watch();
        self.start_phone_watch();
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
        #[cfg(windows)]
        crate::backend::winhttp_leftover::machine::stop();
        #[cfg(any(target_os = "linux", windows))]
        self.mesh_ending.store(true, Ordering::Release);
        if let Some(sync) = self.sync.get() {
            sync.stop();
        }
        self.gateway_off();
        self.phone_stop();
        self.backend().shutdown();
        #[cfg(windows)]
        self.drop_mesh_firewall();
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
        // What every window decides the same way (`view.` commands) needs nothing of this client, but for whether the
        // kernel takes a blank virtual address, which only this build knows.
        let mut args = args;
        if command == "view.address_plan" && args.is_object() {
            args["autoAddress"] = Value::Bool(mesh::auto_address_accepted());
        }
        if let Some(answer) = client_view::invoke(command, &args) {
            return answer;
        }
        if command.starts_with("sync_") {
            let sync = self.sync.get();
            if let Some(answer) = sync.and_then(|sync| sync.invoke(self, command, args.clone())) {
                return answer;
            }
        }
        match handler(command) {
            Some(handler) => handler(self, args),
            None if WINDOWS_ONLY.contains(&command) => Err(UNAVAILABLE.to_string()),
            None => Err(format!("unknown command {command}")),
        }
    }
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

#[cfg(not(target_vendor = "apple"))]
#[derive(Deserialize)]
struct MeshNative {
    network: String,
    on: bool,
}

#[cfg(not(target_vendor = "apple"))]
#[derive(Deserialize)]
struct MeshEnroll {
    control: String,
    credential: String,
    /// Milliseconds by region code, for a credential without a region.
    #[serde(default)]
    latencies: std::collections::BTreeMap<String, f64>,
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
struct Subnet {
    subnet: String,
}

/// The `mesh_status` answer a window already has.
#[derive(Deserialize)]
struct MeshSnapshot {
    status: Value,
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
struct RulesText {
    text: String,
    version: Option<String>,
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
    /// The redirect lines the user approved with this change; empty takes the approval back, absent keeps it.
    #[serde(default, rename = "approvedRedirects")]
    approved_redirects: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct CaptureLimit {
    bytes: u64,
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
