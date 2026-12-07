//! The gate for the command-line tool `anixops` (docs/macos-cli.md): what it may ask the core over its channel,
//! as `client_cli::wire` names it.
//!
//! The program at the other end is not trusted: any program of a signed-in user can connect and call itself the
//! tool. So every request is checked here, not there. Only the requests of `client_cli::wire::CALLS` exist, each
//! mapped to the code the window's command of the same meaning runs; nothing else is answered, so the tool can
//! change no setting, export nothing, send no engine command and read no password, token or key (a node is a name,
//! a protocol and a delay). Unlike an AI tool it needs no switch: it is as free as the window, for the users who
//! may connect to the core at all (docs/macos-cli.md, "安全边界"). It is never asked anything and never one of the
//! windows the core asks for a user's settings.
//!
//! A request that cannot be done is an answer with `ok: false` and an error code, so that the tool exits with the
//! right code; an `Err` is only for a call that does not exist.

use std::collections::HashMap;

use client_cli::wire::{
    self, ControlResponse, ControlStatus, ErrorCode, GroupArgs, ImportArgs, ModeArgs, SelectArgs,
};
use client_mcp::ConnectionState;
use serde_json::Value;

use super::{engine, json, lock, node_delays, Client, RoutingMode, DELAY_URL};
use crate::backend::cli::{opaque_node_id, Lookup};
use crate::refusal;

const BAD_ARGUMENTS: &str = "The request's arguments are not valid.";
const NO_NODES: &str = "No nodes are imported yet. Import a subscription first.";
/// The code of a link that holds no node this client can run (`backend::NO_SUPPORTED_NODES`).
const NO_SUPPORTED_NODES: &str = "error.no_supported_nodes";

impl Client {
    /// Answers one request of the command-line tool: `call` is one of `client_cli::wire::CALLS`, `args` its
    /// arguments.
    pub fn cli(&self, call: &str, args: Value) -> Result<Value, String> {
        if !wire::CALLS.contains(&call) {
            return Err(format!("{call} is not a request of the command-line tool"));
        }
        json(self.cli_answer(call, args))
    }

    fn cli_answer(&self, call: &str, args: Value) -> ControlResponse {
        match call {
            wire::STATUS => ControlResponse {
                ok: true,
                status: Some(self.cli_status()),
                ..ControlResponse::default()
            },
            wire::CONNECT => self.cli_connect(),
            wire::DISCONNECT => self.cli_disconnect(),
            wire::MODE => match cli_args::<ModeArgs>(args) {
                Ok(ModeArgs { mode }) => self.cli_mode(mode.as_deref()),
                Err(answer) => *answer,
            },
            wire::NODES => match cli_args::<GroupArgs>(args) {
                Ok(GroupArgs { group }) => self.cli_nodes(group.as_deref(), false),
                Err(answer) => *answer,
            },
            wire::TEST => match cli_args::<GroupArgs>(args) {
                Ok(GroupArgs { group }) => self.cli_nodes(group.as_deref(), true),
                Err(answer) => *answer,
            },
            wire::SELECT => match cli_args::<SelectArgs>(args) {
                Ok(SelectArgs { node, group }) => self.cli_select(&node, group.as_deref()),
                Err(answer) => *answer,
            },
            wire::IMPORT => match cli_args::<ImportArgs>(args) {
                Ok(ImportArgs { text }) => self.cli_import(&text),
                Err(answer) => *answer,
            },
            _ => ControlResponse::failure(ErrorCode::Usage, BAD_ARGUMENTS),
        }
    }

    fn cli_status(&self) -> ControlStatus {
        let backend = self.backend();
        let status = backend.agent_status();
        let connection = match status.connection {
            ConnectionState::Connected => "connected",
            ConnectionState::Connecting => "connecting",
            ConnectionState::Disconnecting => "disconnecting",
            ConnectionState::Disconnected if backend.nodes().is_empty() => "unconfigured",
            ConnectionState::Disconnected => "disconnected",
        };
        ControlStatus {
            connection: connection.to_string(),
            node: status.node,
            group: status.subscription,
            mode: status.mode.unwrap_or_else(|| "rule".to_string()),
            connected_since: None,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    fn cli_connect(&self) -> ControlResponse {
        if self.backend().nodes().is_empty() {
            return ControlResponse::failure(ErrorCode::Unavailable, NO_NODES);
        }
        match self.connect_through_tunnel() {
            Ok(done) => ControlResponse::done("connected", done.message, Some(self.cli_status())),
            Err(error) => ControlResponse::failure(ErrorCode::Failed, tun_hint(error)),
        }
    }

    fn cli_disconnect(&self) -> ControlResponse {
        let result = self.backend().disconnect();
        self.close_tunnel();
        match result {
            Ok(done) => {
                ControlResponse::done("disconnected", done.message, Some(self.cli_status()))
            }
            Err(error) => ControlResponse::failure(ErrorCode::Failed, error),
        }
    }

    fn cli_mode(&self, mode: Option<&str>) -> ControlResponse {
        let Some(text) = mode else {
            return ControlResponse {
                ok: true,
                status: Some(self.cli_status()),
                ..ControlResponse::default()
            };
        };
        let Some(mode) = RoutingMode::parse(text) else {
            return ControlResponse::failure(
                ErrorCode::Usage,
                "The mode must be rule, global or direct.",
            );
        };
        let result = self.backend().set_routing_mode(mode);
        match result {
            Ok(done) => ControlResponse::done("mode_set", done.message, Some(self.cli_status())),
            Err(error) => ControlResponse::failure(ErrorCode::Failed, error),
        }
    }

    /// The nodes by subscription; with `run_tests` after a delay test of those of `group` (or all).
    fn cli_nodes(&self, group: Option<&str>, run_tests: bool) -> ControlResponse {
        let ids = match self.backend().cli_node_ids(group) {
            Ok(ids) => ids,
            Err(lookup) => return lookup_failure(lookup),
        };
        let mut errors = HashMap::new();
        if run_tests {
            if ids.is_empty() {
                return ControlResponse::failure(ErrorCode::Unavailable, NO_NODES);
            }
            // The tests run with the backend unlocked, as the window's test does.
            let nodes = self.backend().delay_nodes(&ids);
            let results = node_delays(engine::node_delays(&nodes, DELAY_URL));
            self.remember_delays(&results);
            for result in &results {
                if let Some(error) = &result.error {
                    errors.insert(result.node_id.clone(), error.clone());
                }
            }
        }
        let delays = lock(&self.delays).clone();
        let mut groups = self.backend().cli_groups(&delays, &errors);
        if group.is_some() {
            let shown_ids: Vec<String> = ids.iter().map(|id| opaque_node_id(id)).collect();
            groups.retain(|shown| shown.nodes.iter().any(|node| shown_ids.contains(&node.id)));
        }
        ControlResponse {
            ok: true,
            groups: Some(groups),
            ..ControlResponse::default()
        }
    }

    fn cli_select(&self, node: &str, group: Option<&str>) -> ControlResponse {
        let mut backend = self.backend();
        let id = match backend.cli_find_node(node, group) {
            Ok(id) => id,
            Err(lookup) => return lookup_failure(lookup),
        };
        match backend.switch_node(&id) {
            Ok(done) => {
                drop(backend);
                ControlResponse::done("selected", done.message, Some(self.cli_status()))
            }
            Err(error) => ControlResponse::failure(ErrorCode::Failed, error),
        }
    }

    /// A subscription link is downloaded as the window's import does it; node links and a node list are taken as
    /// pasted. The text is never logged or answered: it may hold a subscription token.
    fn cli_import(&self, text: &str) -> ControlResponse {
        if text.len() >= wire::MAX_IMPORT_BYTES {
            return ControlResponse::failure(ErrorCode::InvalidData, "The import is too large.");
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return ControlResponse::failure(ErrorCode::Usage, "There is nothing to import.");
        }
        let one_link = !trimmed.contains(['\n', '\r']) && trimmed.contains("://");
        let result = if one_link {
            self.import_subscription(trimmed)
        } else {
            self.backend().import(crate::backend::PASTED_LOCATION, text)
        };
        match result {
            Ok(done) => ControlResponse::done("imported", done.message, Some(self.cli_status())),
            Err(error) => {
                let unusable =
                    refusal::split(&error).is_some_and(|(code, _)| code == NO_SUPPORTED_NODES);
                // Text that is not a node list is data the core could not read; a link that did not download
                // is a failure of the core's.
                let code = if unusable || !one_link {
                    ErrorCode::InvalidData
                } else {
                    ErrorCode::Failed
                };
                ControlResponse::failure(code, error)
            }
        }
    }
}

fn cli_args<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, Box<ControlResponse>> {
    serde_json::from_value(args)
        .map_err(|_| Box::new(ControlResponse::failure(ErrorCode::Usage, BAD_ARGUMENTS)))
}

fn lookup_failure(lookup: Lookup) -> ControlResponse {
    match lookup {
        Lookup::NotFound(message) => ControlResponse::failure(ErrorCode::NotFound, message),
        Lookup::Ambiguous(message) => ControlResponse::failure(ErrorCode::Usage, message),
    }
}

/// A refusal of TUN mode said for a command line, where no one sees a dialog.
fn tun_hint(error: String) -> String {
    if error == "TUN mode was not allowed" {
        format!("{error}. TUN mode needs authorisation in a graphical session; over a terminal alone, use the system proxy mode.")
    } else {
        error
    }
}
