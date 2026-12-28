//! AI tools on a paired computer (docs/mcp-mobile.md): the phone's side of `client_mcp::link`.
//!
//! Only where the platform has a system VPN (the phone apps); a desktop refuses every command here. The switch,
//! the phone's identity and the paired computers are kept in one file of the client's folder, readable by this
//! user (this app) only. The phone listens only while the switch is on, a computer is paired and the client is
//! connected. A paired computer's requests pass the same gate as a local AI tool's ([`Client::agent`]), with
//! confirmations, 15-minute grants and the access log kept apart for each computer.
//!
//! Pairing takes two steps, so that the user sees whom the scanned code belongs to before it is trusted:
//! `phone_mcp_pair` calls the computer and answers its name, and only `phone_mcp_confirm_pair` saves it. Until
//! then its certificate is not trusted here.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use client_mcp::link::{self, Fingerprint, Identity, PairCode, PhoneInfo, PhoneServer};
use client_mcp::phones::is_invisible;
use client_mcp::NOT_CONNECTED;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::handlers::Handler;
use super::{lock, parse, Client};
use crate::backend::state::Store;

/// The file in the client's folder.
const FILE: &str = "phone-mcp.json";
/// How long a computer that answered waits for the user to confirm it.
const PENDING: Duration = Duration::from_secs(5 * 60);
/// How often the link is matched against the switch and the connection.
const TICK: Duration = Duration::from_millis(500);
const NOT_AVAILABLE: &str = "AI tools on a computer are only available on a phone";
const NOT_ALLOWED: &str = "AnixOps Net on the phone does not allow this computer (any more).";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    enabled: bool,
    /// Where the phone listens; chosen at the first pairing and told to each computer then. `0`: none yet.
    port: u16,
    /// The phone's certificate and PKCS#8 key, DER as base64; empty before the first pairing.
    certificate: String,
    key: String,
    computers: Vec<SavedComputer>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedComputer {
    /// The fingerprint of its certificate.
    id: String,
    name: String,
}

/// The computer a request came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Computer {
    pub id: Fingerprint,
    pub name: String,
}

struct Pending {
    computer: Computer,
    since: Instant,
}

#[derive(Default)]
struct State {
    /// The saved file, once read.
    saved: Option<Saved>,
    pending: Option<Pending>,
    server: Option<PhoneServer>,
    /// The last tick already found the client disconnected.
    down: bool,
    /// The client is shutting down: the port is not opened again.
    stopped: bool,
    /// Why the phone does not listen although it should.
    error: Option<String>,
}

/// What a [`Client`] keeps about the link to paired computers.
#[derive(Default)]
pub(super) struct PhoneLink {
    state: Mutex<State>,
    /// Actions of paired computers being taken now.
    acting: AtomicUsize,
}

/// Held while an action a computer asked for is taken: an action that disconnects must not close the link
/// before its answer is sent.
pub(super) struct Acting<'a>(&'a AtomicUsize);

impl Drop for Acting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn load(dir: &Path) -> Result<Saved, String> {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("the paired computers cannot be read: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(error) => Err(format!("the paired computers cannot be read: {error}")),
    }
}

fn write(dir: PathBuf, saved: &Saved) -> Result<(), String> {
    let bytes = serde_json::to_vec(saved).map_err(|error| error.to_string())?;
    Store::new(dir)
        .write_file(FILE, &bytes)
        .map_err(|error| format!("the paired computers could not be saved: {error}"))
}

/// Saves `next` and then keeps it; a failure leaves the state as it was. What takes trust away keeps it
/// first and saves afterwards ([`Client::phone_save`]).
fn store(state: &mut State, dir: PathBuf, next: Saved) -> Result<(), String> {
    write(dir, &next)?;
    state.saved = Some(next);
    Ok(())
}

fn identity(saved: &Saved) -> Result<Identity, String> {
    let read = |text: &str| {
        STANDARD
            .decode(text)
            .map_err(|_| "the phone's identity cannot be read".to_string())
    };
    Ok(Identity::from_der(
        read(&saved.certificate)?,
        read(&saved.key)?,
    ))
}

/// Listens for both address families where one socket can (Android, iOS, Linux; Windows only runs the tests).
fn listen(port: u16) -> std::io::Result<TcpListener> {
    let v4 = || TcpListener::bind(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port));
    if cfg!(unix) {
        let any = IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED);
        TcpListener::bind(SocketAddr::new(any, port)).or_else(|_| v4())
    } else {
        v4()
    }
}

/// A name the other side chose, as it may be shown: one line of at most 64 characters, without control,
/// direction or zero-width characters.
fn shown_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|character| !character.is_control() && !is_invisible(*character))
        .take(64)
        .collect();
    match name.trim() {
        "" => "?".to_string(),
        name => name.to_string(),
    }
}

impl Client {
    fn phone_available(&self) -> Result<(), String> {
        if self.platform.has_system_vpn() {
            Ok(())
        } else {
            Err(NOT_AVAILABLE.to_string())
        }
    }

    /// The link's state, the saved file read, and the client's folder. The backend is not held together with
    /// the state.
    fn phone_state(&self) -> Result<(MutexGuard<'_, State>, PathBuf), String> {
        let dir = self.backend().data_dir();
        let mut state = lock(&self.phone.state);
        if state.saved.is_none() {
            state.saved = Some(load(&dir)?);
        }
        Ok((state, dir))
    }

    /// Window command `phone_mcp_status`.
    fn phone_status(&self) -> Result<Value, String> {
        self.phone_available()?;
        let access = self.backend().agent_access();
        let (state, _) = self.phone_state()?;
        let saved = state.saved.clone().unwrap_or_default();
        let pending = state
            .pending
            .as_ref()
            .filter(|pending| pending.since.elapsed() < PENDING)
            .map(|pending| {
                json!({ "id": pending.computer.id.to_string(), "name": pending.computer.name })
            });
        Ok(json!({
            "enabled": saved.enabled,
            "listening": state.server.is_some(),
            "port": state.server.as_ref().map(PhoneServer::port),
            "computers": saved.computers,
            "access": access,
            "pending": pending,
            "error": state.error,
        }))
    }

    /// Writes what is kept now, after a change that took trust away: it holds whether or not this succeeds.
    fn phone_save(&self) -> Result<(), String> {
        let (state, dir) = self.phone_state()?;
        write(dir, &state.saved.clone().unwrap_or_default())
    }

    /// Window command `phone_mcp_set_enabled`. Off closes the port and every link at once, even when the
    /// switch cannot be saved; on, the watch opens the port as soon as the client is connected.
    fn phone_set_enabled(&self, enabled: bool) -> Result<Value, String> {
        self.phone_available()?;
        let server = {
            let (mut state, dir) = self.phone_state()?;
            let mut next = state.saved.clone().unwrap_or_default();
            next.enabled = enabled;
            state.error = None;
            if enabled {
                store(&mut state, dir, next)?;
                None
            } else {
                state.saved = Some(next);
                state.server.take()
            }
        };
        drop(server);
        if !enabled {
            self.end_computer_grants(None);
            self.phone_save()?;
        }
        self.phone_status()
    }

    /// Window command `phone_mcp_pair`: calls the computer of a scanned code and answers who it is. Nothing is
    /// trusted until [`Client::phone_confirm`].
    fn phone_pair(&self, code: &str, name: &str, addresses: Vec<IpAddr>) -> Result<Value, String> {
        self.phone_available()?;
        let code: PairCode = code
            .parse()
            .map_err(|error: std::io::Error| error.to_string())?;
        let (identity, port) = {
            let (mut state, dir) = self.phone_state()?;
            let mut next = state.saved.clone().unwrap_or_default();
            if next.certificate.is_empty() {
                let identity = Identity::generate().map_err(|error| error.to_string())?;
                next.certificate = STANDARD.encode(identity.certificate_der());
                next.key = STANDARD.encode(identity.key_der());
            }
            if next.port == 0 {
                next.port = listen(0)
                    .and_then(|listener| listener.local_addr())
                    .map_err(|error| format!("no port to listen on: {error}"))?
                    .port();
            }
            let answer = (identity(&next)?, next.port);
            store(&mut state, dir, next)?;
            answer
        };
        let phone = PhoneInfo {
            name: shown_name(name),
            port,
            addresses,
        };
        // Not under any lock: the computer may be slow, or not there.
        let computer = link::join(&code, &identity, &phone)
            .map_err(|error| format!("the computer could not be paired: {error}"))?;
        let computer = Computer {
            id: computer.fingerprint,
            name: shown_name(&computer.name),
        };
        let answer = json!({ "id": computer.id.to_string(), "name": computer.name });
        lock(&self.phone.state).pending = Some(Pending {
            computer,
            since: Instant::now(),
        });
        Ok(answer)
    }

    /// Window command `phone_mcp_confirm_pair`: the user confirmed the computer [`Client::phone_pair`] named.
    fn phone_confirm(&self, id: &str) -> Result<Value, String> {
        self.phone_available()?;
        let computer = {
            let (mut state, dir) = self.phone_state()?;
            let mut computer = state
                .pending
                .as_ref()
                .filter(|pending| pending.since.elapsed() < PENDING)
                .filter(|pending| pending.computer.id.to_string() == id)
                .map(|pending| pending.computer.clone())
                .ok_or("no computer is waiting to be confirmed; scan its code again")?;
            let mut next = state.saved.clone().unwrap_or_default();
            next.computers.retain(|known| known.id != id);
            // Two computers of one name are numbered, so that confirmations and the log tell them apart.
            let own = computer.name.clone();
            let mut number = 1;
            while next
                .computers
                .iter()
                .any(|known| known.name == computer.name)
            {
                number += 1;
                computer.name = format!("{own} {number}");
            }
            next.computers.push(SavedComputer {
                id: id.to_string(),
                name: computer.name.clone(),
            });
            store(&mut state, dir, next)?;
            state.pending = None;
            computer
        };
        self.end_computer_grants(Some(computer.id));
        self.phone_status()
    }

    /// Window command `phone_mcp_cancel_pair`.
    fn phone_cancel(&self) -> Result<Value, String> {
        self.phone_available()?;
        lock(&self.phone.state).pending = None;
        self.phone_status()
    }

    /// Window command `phone_mcp_remove`: the computer is forgotten and its links are closed.
    fn phone_remove(&self, id: &str) -> Result<Value, String> {
        self.phone_available()?;
        let computer: Fingerprint = id
            .parse()
            .map_err(|error: std::io::Error| error.to_string())?;
        let server = {
            let (mut state, _) = self.phone_state()?;
            let mut next = state.saved.clone().unwrap_or_default();
            next.computers.retain(|known| known.id != id);
            let none_left = next.computers.is_empty();
            state.saved = Some(next);
            if let Some(server) = &state.server {
                server.disconnect(computer);
            }
            if none_left {
                state.server.take()
            } else {
                None
            }
        };
        drop(server);
        self.end_computer_grants(Some(computer));
        self.phone_save()?;
        self.phone_status()
    }

    /// The computers the listening phone accepts now.
    fn phone_paired(&self) -> Vec<Fingerprint> {
        lock(&self.phone.state)
            .saved
            .as_ref()
            .filter(|saved| saved.enabled)
            .map(|saved| {
                saved
                    .computers
                    .iter()
                    .filter_map(|computer| computer.id.parse().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether `id` may be answered now: the switch is on, it is paired and the client is connected.
    pub(super) fn phone_check(&self, id: Fingerprint) -> Result<Computer, String> {
        if !self.backend().engine_running() {
            return Err(NOT_CONNECTED.to_string());
        }
        let text = id.to_string();
        lock(&self.phone.state)
            .saved
            .as_ref()
            .filter(|saved| saved.enabled)
            .and_then(|saved| saved.computers.iter().find(|known| known.id == text))
            .map(|known| Computer {
                id,
                name: known.name.clone(),
            })
            .ok_or_else(|| NOT_ALLOWED.to_string())
    }

    /// One request of a paired computer.
    pub(super) fn phone_agent(
        &self,
        computer: Fingerprint,
        call: &str,
        args: Value,
    ) -> Result<Value, String> {
        let computer = self.phone_check(computer)?;
        self.agent_for(Some(&computer), call, args)
    }

    pub(super) fn phone_acting(&self) -> Acting<'_> {
        self.phone.acting.fetch_add(1, Ordering::SeqCst);
        Acting(&self.phone.acting)
    }

    /// Opens or closes the port as the switch, the paired computers and the connection say. A disconnect closes
    /// it at the second tick that finds it, counted from the end of any action a computer asked for, so that
    /// the computer that asked to disconnect still gets its answer; nothing is answered meanwhile
    /// ([`Client::phone_check`]).
    pub(super) fn phone_tick(self: &Arc<Self>) {
        if !self.platform.has_system_vpn() {
            return;
        }
        let wanted = match self.phone_state() {
            Ok((state, _)) => {
                let wanted = state
                    .saved
                    .as_ref()
                    .is_some_and(|saved| saved.enabled && !saved.computers.is_empty());
                if !wanted && state.server.is_none() {
                    return;
                }
                wanted
            }
            Err(error) => {
                lock(&self.phone.state).error = Some(error);
                return;
            }
        };
        let connected = self.backend().engine_running();
        let server = {
            let mut state = lock(&self.phone.state);
            // Read again under this lock: the switch may have gone off meanwhile.
            let saved = state.saved.clone().unwrap_or_default();
            let wanted = wanted && saved.enabled && !saved.computers.is_empty();
            if wanted && connected && !state.stopped {
                state.down = false;
                if state.server.is_none() {
                    match self.phone_server(&saved) {
                        Ok(server) => {
                            state.server = Some(server);
                            state.error = None;
                        }
                        Err(error) => state.error = Some(error),
                    }
                }
                None
            } else {
                let acting = self.phone.acting.load(Ordering::SeqCst) > 0;
                let close = !wanted || state.stopped || (state.down && !acting);
                // While an action is taken the count does not start: a full period follows it, in which
                // its answer is sent.
                state.down = !connected && !acting;
                if close {
                    state.server.take()
                } else {
                    None
                }
            }
        };
        drop(server);
    }

    fn phone_server(self: &Arc<Self>, saved: &Saved) -> Result<PhoneServer, String> {
        let identity = identity(saved)?;
        let listener = listen(saved.port)
            .map_err(|error| format!("port {} cannot be listened on: {error}", saved.port))?;
        // Weak: the client owns the server, which must not keep the client alive.
        let (known, asked) = (Arc::downgrade(self), Arc::downgrade(self));
        PhoneServer::start(
            listener,
            identity,
            env!("CARGO_PKG_VERSION"),
            Box::new(move || {
                known
                    .upgrade()
                    .map(|client| client.phone_paired())
                    .unwrap_or_default()
            }),
            Box::new(move |computer, call, args| match asked.upgrade() {
                Some(client) => client.phone_agent(computer, call, args),
                None => Err(NOT_ALLOWED.to_string()),
            }),
        )
        .map_err(|error| format!("the phone cannot listen: {error}"))
    }

    /// Closes the port and every link, for good: the client is shutting down.
    pub(super) fn phone_stop(&self) {
        let server = {
            let mut state = lock(&self.phone.state);
            state.stopped = true;
            state.server.take()
        };
        drop(server);
    }

    pub(super) fn start_phone_watch(self: &Arc<Self>) {
        if !self.platform.has_system_vpn() {
            return;
        }
        let client = self.clone();
        thread::spawn(move || loop {
            thread::sleep(TICK);
            client.phone_tick();
        });
    }
}

#[derive(Deserialize)]
struct SetEnabled {
    enabled: bool,
}

#[derive(Deserialize)]
struct Pair {
    code: String,
    /// The phone's name, as the computer lists it.
    name: String,
    /// Further addresses of the phone, besides the one it calls from.
    #[serde(default)]
    addresses: Vec<IpAddr>,
}

#[derive(Deserialize)]
struct ComputerId {
    id: String,
}

/// The window commands of this module.
pub(super) fn handler(name: &str) -> Option<Handler> {
    let handler: Handler = match name {
        "phone_mcp_status" => |client, _| client.phone_status(),
        "phone_mcp_set_enabled" => |client, args| {
            let SetEnabled { enabled } = parse(args)?;
            client.phone_set_enabled(enabled)
        },
        "phone_mcp_pair" => |client, args| {
            let Pair {
                code,
                name,
                addresses,
            } = parse(args)?;
            client.phone_pair(&code, &name, addresses)
        },
        "phone_mcp_confirm_pair" => |client, args| {
            let ComputerId { id } = parse(args)?;
            client.phone_confirm(&id)
        },
        "phone_mcp_cancel_pair" => |client, _| client.phone_cancel(),
        "phone_mcp_remove" => |client, args| {
            let ComputerId { id } = parse(args)?;
            client.phone_remove(&id)
        },
        _ => return None,
    };
    Some(handler)
}
