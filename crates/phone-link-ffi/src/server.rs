//! A listening phone as a queue: the threads of `client_mcp::link::PhoneServer` put a computer's request in it
//! and wait, the app takes requests out ([`Server::next_request`]) and replies ([`Server::reply`]). No call is
//! ever made into the app.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use client_mcp::agent::CONFIRMATION_TIMEOUT;
use client_mcp::link::{Fingerprint, Identity, PhoneServer};
use client_mcp::{ContentLevel, NO_ANSWER};
use serde_json::{json, Value};

use crate::answer::{self, Kind};

const NOT_ALLOWED: &str = "AnixOps Net on the phone does not allow this computer (any more).";
const STOPPED: &str = "AnixOps Net on the phone stopped listening.";
const TOO_SLOW: &str = "AnixOps Net on the phone did not answer in time.";
const NOT_REPORTED: &str =
    "AnixOps Net on the phone did not report the result of this action in time.";
const NO_REQUEST: &str = "the request is unknown or finished";

/// How long after the reply to an action [`Server::stop`] leaves the links open, so that the computer gets the
/// answer of an action after which the app stops listening (a disconnect). The desktop's phone gate gives the
/// same half second.
const SEND_GRACE: Duration = Duration::from_millis(500);
/// The most refused requests kept for the app's access log while it does not take them.
const MAX_NOTICES: usize = 32;
/// How often and how long a port still held by the server stopped just before is tried again.
const BIND_TRIES: u32 = 20;
const BIND_PAUSE: Duration = Duration::from_millis(50);

/// How long a computer's request waits for the app. Each stays under what `anixops-mcp` waits (30 s for a
/// request that reads, 150 s for an action).
#[derive(Clone, Copy)]
pub(crate) struct Timeouts {
    pub read: Duration,
    /// How long after its arrival an action may still be begun.
    pub confirm: Duration,
    /// How long the confirmation's last answer may take to arrive after `confirm`.
    pub slack: Duration,
    /// How long after its arrival an action that was begun may report its result.
    pub act: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            read: Duration::from_secs(25),
            confirm: CONFIRMATION_TIMEOUT,
            slack: Duration::from_secs(2),
            act: Duration::from_secs(140),
        }
    }
}

struct Request {
    computer: Fingerprint,
    call: String,
    args: Value,
    kind: Kind,
    since: Instant,
    /// The app is taking the action.
    begun: bool,
    answer: Option<Result<Value, String>>,
}

impl Request {
    fn deadline(&self, timeouts: Timeouts) -> Instant {
        self.since
            + match self.kind {
                Kind::Act if self.begun => timeouts.act,
                Kind::Act => timeouts.confirm + timeouts.slack,
                _ => timeouts.read,
            }
    }

    fn timed_out(&self) -> String {
        match self.kind {
            Kind::Act if self.begun => NOT_REPORTED,
            Kind::Act => NO_ANSWER,
            _ => TOO_SLOW,
        }
        .to_string()
    }
}

enum Queued {
    Request(u64),
    /// A request refused without asking the app, for its access log.
    Refused(Value),
}

struct State {
    paired: Vec<Fingerprint>,
    content: ContentLevel,
    stopped: bool,
    next: u64,
    queue: VecDeque<Queued>,
    requests: HashMap<u64, Request>,
    /// When the app last replied to an action.
    acted: Option<Instant>,
}

impl State {
    /// Answers every waiting request of `which` computers with `message`.
    fn release(&mut self, which: impl Fn(Fingerprint) -> bool, message: &str) {
        for request in self.requests.values_mut() {
            if which(request.computer) && request.answer.is_none() {
                request.answer = Some(Err(message.to_string()));
            }
        }
    }
}

struct Queue {
    state: Mutex<State>,
    changed: Condvar,
    timeouts: Timeouts,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, until: Instant) -> MutexGuard<'a, State> {
        let left = until.saturating_duration_since(Instant::now());
        self.changed
            .wait_timeout(state, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    /// One request of a computer, on its connection's thread: queued, then waited for.
    fn gate(&self, computer: Fingerprint, call: &str, args: Value) -> Result<Value, String> {
        let mut state = self.lock();
        if state.stopped {
            return Err(STOPPED.to_string());
        }
        if !state.paired.contains(&computer) {
            return Err(NOT_ALLOWED.to_string());
        }
        let name = answer::log_name(call, &args);
        let (args, kind) = match answer::request(call, args, state.content) {
            Ok(asked) => asked,
            Err(message) => {
                self.refused(&mut state, computer, call, &name, &message);
                return Err(message);
            }
        };
        state.next += 1;
        let id = state.next;
        let request = Request {
            computer,
            call: call.to_string(),
            args,
            kind,
            since: Instant::now(),
            begun: false,
            answer: None,
        };
        state.requests.insert(id, request);
        state.queue.push_back(Queued::Request(id));
        self.changed.notify_all();
        loop {
            let Some(request) = state.requests.get_mut(&id) else {
                return Err(STOPPED.to_string());
            };
            let until = request.deadline(self.timeouts);
            let done = match request.answer.take() {
                Some(answer) => Some(answer),
                None if Instant::now() >= until => Some(Err(request.timed_out())),
                None => None,
            };
            if let Some(answer) = done {
                state.requests.remove(&id);
                state
                    .queue
                    .retain(|queued| !matches!(queued, Queued::Request(other) if *other == id));
                return answer;
            }
            state = self.wait(state, until);
        }
    }

    fn refused(
        &self,
        state: &mut State,
        computer: Fingerprint,
        call: &str,
        name: &str,
        message: &str,
    ) {
        let notices = state
            .queue
            .iter()
            .filter(|queued| matches!(queued, Queued::Refused(_)))
            .count();
        if notices >= MAX_NOTICES {
            return;
        }
        state.next += 1;
        state.queue.push_back(Queued::Refused(json!({
            "id": state.next,
            "computer": computer.to_string(),
            "call": call,
            "name": name,
            "refused": message,
        })));
        self.changed.notify_all();
    }

    /// The oldest request the app has not been given.
    fn take(&self, state: &mut State) -> Option<Value> {
        while let Some(queued) = state.queue.pop_front() {
            let id = match queued {
                Queued::Refused(notice) => return Some(notice),
                Queued::Request(id) => id,
            };
            let Some(request) = state.requests.get(&id).filter(|r| r.answer.is_none()) else {
                continue;
            };
            let left = request
                .deadline(self.timeouts)
                .saturating_duration_since(Instant::now());
            return Some(json!({
                "id": id,
                "computer": request.computer.to_string(),
                "call": request.call,
                "name": answer::log_name(&request.call, &request.args),
                "args": request.args,
                "expires_in_ms": u64::try_from(left.as_millis()).unwrap_or(u64::MAX),
            }));
        }
        None
    }
}

/// A phone that listens, until [`Server::stop`].
pub(crate) struct Server {
    queue: Arc<Queue>,
    link: Mutex<Option<PhoneServer>>,
    port: u16,
}

/// Both address families on one socket where that works (iOS, Linux; Windows only runs the tests).
fn bind(port: u16) -> io::Result<TcpListener> {
    let v4 = || TcpListener::bind(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port));
    if cfg!(unix) {
        let any = IpAddr::V6(Ipv6Addr::UNSPECIFIED);
        TcpListener::bind(SocketAddr::new(any, port)).or_else(|_| v4())
    } else {
        v4()
    }
}

/// [`bind`], tried again while the port is taken: a server stopped just before closes its port on its own thread.
fn listener(port: u16) -> io::Result<TcpListener> {
    let mut tries = 1;
    loop {
        match bind(port) {
            Err(error) if error.kind() == io::ErrorKind::AddrInUse && tries < BIND_TRIES => {
                tries += 1;
                thread::sleep(BIND_PAUSE);
            }
            bound => return bound,
        }
    }
}

impl Server {
    pub(crate) fn start(
        identity: Identity,
        port: u16,
        paired: Vec<Fingerprint>,
        timeouts: Timeouts,
    ) -> Result<Self, String> {
        identity.check().map_err(|error| error.to_string())?;
        let queue = Arc::new(Queue {
            state: Mutex::new(State {
                paired,
                content: ContentLevel::Summary,
                stopped: false,
                next: 0,
                queue: VecDeque::new(),
                requests: HashMap::new(),
                acted: None,
            }),
            changed: Condvar::new(),
            timeouts,
        });
        let listener = listener(port)
            .map_err(|error| format!("port {port} cannot be listened on: {error}"))?;
        let (known, asked) = (Arc::clone(&queue), Arc::clone(&queue));
        let link = PhoneServer::start(
            listener,
            identity,
            env!("CARGO_PKG_VERSION"),
            Box::new(move || known.lock().paired.clone()),
            Box::new(move |computer, call, args| asked.gate(computer, call, args)),
        )
        .map_err(|error| format!("the phone cannot listen: {error}"))?;
        Ok(Self {
            port: link.port(),
            queue,
            link: Mutex::new(Some(link)),
        })
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// The next request, waiting at most `patience`; `None` when none came.
    pub(crate) fn next_request(&self, patience: Duration) -> Result<Option<Value>, String> {
        let until = Instant::now() + patience;
        let mut state = self.queue.lock();
        loop {
            if state.stopped {
                return Err(STOPPED.to_string());
            }
            if let Some(request) = self.queue.take(&mut state) {
                return Ok(Some(request));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            state = self.queue.wait(state, until);
        }
    }

    /// Whether the action of request `id` may be taken now, once: it still waits, its computer is still paired
    /// and it was not too long in being confirmed.
    pub(crate) fn begin_action(&self, id: u64) -> bool {
        let mut state = self.queue.lock();
        let State {
            stopped,
            paired,
            requests,
            ..
        } = &mut *state;
        let Some(request) = requests.get_mut(&id) else {
            return false;
        };
        let may = !*stopped
            && matches!(request.kind, Kind::Act)
            && !request.begun
            && request.answer.is_none()
            && paired.contains(&request.computer)
            && request.since.elapsed() < self.queue.timeouts.confirm;
        request.begun |= may;
        may
    }

    /// The app's reply to request `id`: its answer, or a code or sentence saying why there is none. An answer
    /// that cannot be passed on is an error here and for the computer.
    pub(crate) fn reply(&self, id: u64, reply: Result<Value, String>) -> Result<(), String> {
        let mut state = self.queue.lock();
        let content = state.content;
        let request = state
            .requests
            .get_mut(&id)
            .filter(|request| request.answer.is_none())
            .ok_or_else(|| NO_REQUEST.to_string())?;
        let (sent, told) = match reply {
            Ok(value) => match answer::answer(&request.kind, value, content) {
                Ok(value) => (Ok(value), Ok(())),
                Err(message) => (Err(message.clone()), Err(message)),
            },
            Err(error) => (Err(answer::error_sentence(&error)), Ok(())),
        };
        let action = matches!(request.kind, Kind::Act);
        request.answer = Some(sent);
        if action {
            state.acted = Some(Instant::now());
        }
        self.queue.changed.notify_all();
        told
    }

    pub(crate) fn set_content(&self, content: ContentLevel) {
        self.queue.lock().content = content;
    }

    /// The computers accepted from now on; the links of those no longer named are closed.
    pub(crate) fn set_paired(&self, paired: Vec<Fingerprint>) {
        let removed: Vec<Fingerprint> = {
            let mut state = self.queue.lock();
            let removed = state
                .paired
                .iter()
                .filter(|known| !paired.contains(known))
                .copied()
                .collect();
            state.paired = paired;
            removed
        };
        for computer in removed {
            self.disconnect(computer);
        }
    }

    /// Closes the links of `computer` and releases its requests.
    pub(crate) fn disconnect(&self, computer: Fingerprint) {
        self.queue
            .lock()
            .release(|other| other == computer, NOT_ALLOWED);
        self.queue.changed.notify_all();
        if let Some(link) = lock(&self.link).as_ref() {
            link.disconnect(computer);
        }
    }

    /// Releases every waiter and request, then closes the port and every link.
    pub(crate) fn stop(&self) {
        let grace = {
            let mut state = self.queue.lock();
            state.stopped = true;
            state.queue.clear();
            state.release(|_| true, STOPPED);
            state
                .acted
                .and_then(|at| SEND_GRACE.checked_sub(at.elapsed()))
        };
        self.queue.changed.notify_all();
        if let Some(grace) = grace {
            thread::sleep(grace);
        }
        drop(lock(&self.link).take());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The servers the app holds handles of.
struct Servers {
    open: BTreeMap<u64, Arc<Server>>,
    last: u64,
}

static SERVERS: Mutex<Servers> = Mutex::new(Servers {
    open: BTreeMap::new(),
    last: 0,
});

/// Keeps `server` and answers its handle.
pub(crate) fn keep(server: Server) -> u64 {
    let mut servers = lock(&SERVERS);
    servers.last += 1;
    let handle = servers.last;
    servers.open.insert(handle, Arc::new(server));
    handle
}

pub(crate) fn server(handle: u64) -> Result<Arc<Server>, String> {
    lock(&SERVERS)
        .open
        .get(&handle)
        .cloned()
        .ok_or_else(|| "no such server: it was stopped".to_string())
}

pub(crate) fn remove(handle: u64) -> Option<Arc<Server>> {
    lock(&SERVERS).open.remove(&handle)
}
