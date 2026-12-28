//! What an AI tool asks the desktop core over `client-ipc` (Windows and Linux, docs/mcp-desktop.md §3.2).
//!
//! The program greets the core as [`client_ipc::Role::Agent`]. The core then answers only the requests named
//! here, never a window's commands, and checks each against the user's access settings and, for engine
//! requests, against `policy.json` ([`crate::policy`]). Answers are the [`crate::backend`] types as JSON; a
//! refusal is one of the sentences of [`BackendError::message`], so this side can tell them apart.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::backend::{
    Access, Action, Backend, BackendError, LogLine, NodeGroup, Status, ACCESS_OFF, ACT_OFF, DENIED,
    NOT_CONNECTED, NO_ANSWER,
};

/// The user's access settings ([`crate::Access`]); answered whatever they are.
pub const ACCESS: &str = "agent.access";
/// The client's state ([`crate::Status`]).
pub const STATUS: &str = "agent.status";
/// Subscriptions and their nodes (a list of [`crate::NodeGroup`]).
pub const NODES: &str = "agent.nodes";
/// The newest lines of the log ([`LogsArgs`] in, a list of [`crate::LogLine`] out, oldest first).
pub const LOGS: &str = "agent.logs";
/// One engine request ([`EngineArgs`] in, the engine's answer out).
pub const ENGINE: &str = "agent.engine";
/// One action ([`ActArgs`] in, an empty object out once it is done). The core asks a window to confirm it first
/// ([`Confirmation`]), unless the user allowed actions of its kind for 15 minutes.
pub const ACT: &str = "agent.act";

/// A tool call this program refused itself, because the user's settings do not allow it (`{ "tool": name }`).
/// The core checks the settings again and, when they do refuse it, records it in the access log; it answers
/// nothing else.
pub const REFUSED: &str = "agent.refused";

/// Every request of an AI tool.
pub const CALLS: [&str; 7] = [ACCESS, STATUS, NODES, LOGS, ENGINE, ACT, REFUSED];

/// How long a grant of 「15 分钟内允许此类操作」 lasts.
pub const GRANT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// How long a window's confirmation waits for the user before it counts as no answer.
pub const CONFIRMATION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedArgs {
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogsArgs {
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActArgs {
    pub action: Action,
}

/// What the user answered in a window's confirmation of an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Allowed,
    Denied,
    /// The confirmation closed itself after [`CONFIRMATION_TIMEOUT`].
    NoAnswer,
}

/// A window's answer to the core's `session.confirm_action` (`{ "action": … }`, an [`Action`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confirmation {
    pub answer: Answer,
    /// With [`Answer::Allowed`]: the user also allowed actions of this kind ([`Action::kind`]) for [`GRANT`].
    #[serde(default)]
    pub for_kind: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineArgs {
    /// The engine request: `cmd` and its fields.
    pub request: Value,
}

/// The core's answer to a refused or failed request, as this program reads it.
pub fn error_from_core(message: String) -> BackendError {
    if message == ACCESS_OFF {
        BackendError::AccessOff
    } else if message == NOT_CONNECTED {
        BackendError::NotConnected
    } else if message == ACT_OFF {
        BackendError::ActOff
    } else if message == DENIED {
        BackendError::Denied
    } else if message == NO_ANSWER {
        BackendError::NoAnswer
    } else {
        BackendError::Failed(message)
    }
}

/// How long the other side gets to answer: an engine request that waits on a busy engine still answers in
/// seconds, and a side that takes longer is not answering.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// How long an action may take: the confirmation waits a minute for the user, and connecting may take a while
/// after.
const ACT_PATIENCE: std::time::Duration = std::time::Duration::from_secs(150);

/// A channel that carries the requests of this module: the desktop core's (`IpcChannel`) or a paired phone's
/// ([`crate::link::LinkBackend`]). Each is a [`Backend`] through it.
#[doc(hidden)]
pub trait Ask {
    /// `call` with `args`, waiting `patience` for the answer, asked at most `tries` times when the connection
    /// turns out to have closed.
    fn ask_value(
        &self,
        call: &str,
        args: Value,
        patience: std::time::Duration,
        tries: u32,
    ) -> Result<Value, BackendError>;
}

fn read<T: serde::de::DeserializeOwned>(answer: Value) -> Result<T, BackendError> {
    serde_json::from_value(answer).map_err(|_| {
        BackendError::Failed(
            "This program cannot read the answer of AnixOps Net. Update AnixOps Net.".to_string(),
        )
    })
}

fn ask<T: serde::de::DeserializeOwned>(
    channel: &impl Ask,
    call: &str,
    args: Value,
) -> Result<T, BackendError> {
    read(channel.ask_value(call, args, PATIENCE, 2)?)
}

impl<C: Ask> Backend for C {
    fn access(&self) -> Result<Access, BackendError> {
        ask(self, ACCESS, json!({}))
    }

    fn status(&self) -> Result<Status, BackendError> {
        ask(self, STATUS, json!({}))
    }

    fn nodes(&self) -> Result<Vec<NodeGroup>, BackendError> {
        ask(self, NODES, json!({}))
    }

    fn logs(&self, limit: usize) -> Result<Vec<LogLine>, BackendError> {
        ask(self, LOGS, json!(LogsArgs { limit }))
    }

    fn engine(&self, request: &Value) -> Result<Value, BackendError> {
        ask(
            self,
            ENGINE,
            json!(EngineArgs {
                request: request.clone()
            }),
        )
    }

    fn refused(&self, tool: &str) {
        // Best effort: the tool is refused whether or not the other side could be told.
        let _: Result<Value, BackendError> = ask(
            self,
            REFUSED,
            json!(RefusedArgs {
                tool: tool.to_string()
            }),
        );
    }

    fn act(&self, action: &Action) -> Result<(), BackendError> {
        // Asked once: on a connection that closed while the other side worked on it, the action may have been
        // taken, and asking again would ask the user, or take it, a second time.
        self.ask_value(
            ACT,
            json!(ActArgs {
                action: action.clone()
            }),
            ACT_PATIENCE,
            1,
        )?;
        Ok(())
    }
}

#[cfg(any(target_os = "linux", windows))]
pub use channel::IpcChannel;

#[cfg(any(target_os = "linux", windows))]
mod channel {
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;
    use std::time::Duration;

    use client_ipc::{transport, Connection, Handler, Peer, Role};
    use serde_json::Value;

    use super::{error_from_core, Ask};
    use crate::backend::BackendError;

    /// The desktop core's channel as a [`Backend`]. One connection is kept open and made again when the core
    /// has gone away (a restart, an update).
    pub struct IpcChannel {
        endpoint: String,
        version: String,
        /// The open connection; its reader runs on a thread of its own until the core closes it.
        peer: Mutex<Option<Arc<Peer>>>,
    }

    /// The core never asks an AI tool anything.
    struct Nothing;

    impl Handler for Nothing {
        fn request(&self, command: &str, _args: Value) -> Result<Value, String> {
            Err(format!("{command} is not a command of an AI tool"))
        }
    }

    impl IpcChannel {
        /// The core at `endpoint` (`client_ipc::transport::DEFAULT_ENDPOINT` for the installed one);
        /// `version` is this program's, told to the core.
        pub fn new(endpoint: impl Into<String>, version: impl Into<String>) -> Self {
            Self {
                endpoint: endpoint.into(),
                version: version.into(),
                peer: Mutex::new(None),
            }
        }

        fn connect(&self) -> Result<Arc<Peer>, BackendError> {
            let stream =
                transport::connect(&self.endpoint).map_err(|_| BackendError::Unavailable)?;
            let reader = stream.try_clone().map_err(|_| BackendError::Unavailable)?;
            let mut connection = Connection::new(reader, stream);
            connection
                .greet(Role::Agent, &self.version, Role::Core)
                .map_err(|_| BackendError::Unavailable)?;
            let (reader, writer) = connection.into_parts();
            let peer = Peer::new(writer);
            let reading = Arc::clone(&peer);
            thread::Builder::new()
                .name("core".to_string())
                .spawn(move || {
                    let _ = reading.run(reader, Arc::new(Nothing));
                })
                .map_err(|_| BackendError::Unavailable)?;
            Ok(peer)
        }

        /// The open connection, made first when there is none or the last one closed.
        fn peer(&self) -> Result<Arc<Peer>, BackendError> {
            let mut kept = self.peer.lock().unwrap_or_else(PoisonError::into_inner);
            match kept.as_ref() {
                Some(peer) if !peer.is_closed() => Ok(Arc::clone(peer)),
                _ => {
                    let peer = self.connect()?;
                    *kept = Some(Arc::clone(&peer));
                    Ok(peer)
                }
            }
        }

        /// Drops `peer` as the connection to use, once it has closed.
        fn forget(&self, peer: &Arc<Peer>) {
            let mut kept = self.peer.lock().unwrap_or_else(PoisonError::into_inner);
            if kept.as_ref().is_some_and(|kept| Arc::ptr_eq(kept, peer)) {
                *kept = None;
            }
        }
    }

    impl Ask for IpcChannel {
        /// A connection the core closed since the last call is only noticed when asking on it: then the question
        /// is asked again on a new one.
        fn ask_value(
            &self,
            call: &str,
            args: Value,
            patience: Duration,
            tries: u32,
        ) -> Result<Value, BackendError> {
            let mut tried = 0;
            loop {
                tried += 1;
                let peer = self.peer()?;
                match peer.ask(call, args.clone(), patience) {
                    Ok(answer) => return Ok(answer),
                    Err(message)
                        if peer.is_closed() || message.starts_with(client_ipc::peer::CLOSED) =>
                    {
                        self.forget(&peer);
                        if tried >= tries {
                            return Err(BackendError::Unavailable);
                        }
                    }
                    Err(message) if message == client_ipc::peer::NO_ANSWER => {
                        return Err(BackendError::Failed(
                            "AnixOps Net did not answer in time.".to_string(),
                        ))
                    }
                    Err(message) => return Err(error_from_core(message)),
                }
            }
        }
    }
}
