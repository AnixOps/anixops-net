//! The core's channel: the named pipe on Windows, the daemon's Unix socket on Linux, greeted as
//! [`Role::Cli`]. One connection per command, as the tool lives for one command.

use std::io::ErrorKind;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use client_ipc::{transport, Connection, Handler, Peer, Role};
use serde_json::Value;

use crate::exit::TransportError;
use crate::run::Core;
use crate::wire::ControlResponse;

/// The installed core's endpoint.
pub const DEFAULT_ENDPOINT: &str = transport::DEFAULT_ENDPOINT;

/// How long the core gets to greet the tool.
const GREETING: Duration = Duration::from_secs(10);

pub struct IpcCore {
    endpoint: String,
    version: String,
}

impl IpcCore {
    pub fn new(endpoint: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            version: version.into(),
        }
    }
}

/// The core never asks the tool anything.
struct Nothing;

impl Handler for Nothing {
    fn request(&self, command: &str, _args: Value) -> Result<Value, String> {
        Err(format!(
            "{command} is not a command of the command-line tool"
        ))
    }
}

impl Core for IpcCore {
    fn call(
        &self,
        call: &str,
        args: Value,
        patience: Duration,
    ) -> Result<ControlResponse, TransportError> {
        let stream = transport::connect(&self.endpoint).map_err(|error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => TransportError::NotRunning,
            _ => TransportError::System(error.to_string()),
        })?;
        let reader = stream
            .try_clone()
            .map_err(|error| TransportError::System(error.to_string()))?;
        let mut connection = Connection::new(reader, stream);
        let version = self.version.clone();
        // A core that does not know this role (an older one) closes the channel or says nothing: the tool
        // and the core do not speak the same version.
        run_within(GREETING, move || {
            connection
                .greet(Role::Cli, &version, Role::Core)
                .map(|_| connection)
        })
        .and_then(|greeted| greeted.map_err(|_| TransportError::Protocol))
        .and_then(|connection| {
            let (reader, writer) = connection.into_parts();
            let peer = Peer::new(writer);
            let reading = Arc::clone(&peer);
            thread::Builder::new()
                .name("core".to_string())
                .spawn(move || {
                    let _ = reading.run(reader, Arc::new(Nothing));
                })
                .map_err(|error| TransportError::System(error.to_string()))?;
            match peer.ask(call, args, patience) {
                Ok(answer) => serde_json::from_value(answer).map_err(|_| TransportError::Protocol),
                Err(message) if message == client_ipc::peer::NO_ANSWER => {
                    Err(TransportError::Timeout)
                }
                Err(message) if message.starts_with(client_ipc::peer::CLOSED) => {
                    Err(TransportError::Protocol)
                }
                Err(message) => Err(TransportError::Refused(message)),
            }
        })
    }
}

/// Runs `work` on a thread and waits at most `patience` for it: reading a greeting that never comes would
/// otherwise block for ever.
fn run_within<T: Send + 'static>(
    patience: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, TransportError> {
    let (sender, receiver) = std::sync::mpsc::channel();
    thread::Builder::new()
        .name("greeting".to_string())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .map_err(|error| TransportError::System(error.to_string()))?;
    receiver
        .recv_timeout(patience)
        .map_err(|_| TransportError::Timeout)
}
