//! What the tool and the core say to each other over `client-ipc`, as `Role::Cli` (docs/macos-cli.md).
//!
//! The tool sends one request of [`CALLS`]; the core answers every one of them with a [`ControlResponse`], the
//! same shape the macOS app answers on its socket, so that the text, the `--json` output and the exit codes are
//! the same on every system. A request the core cannot or will not do is a response with `ok: false` and an
//! [`ErrorCode`], never a transport error: only the channel itself failing is one.
//!
//! The core checks the call name itself (`client_core::Client::cli`); what the tool calls itself decides
//! nothing.

use serde::{Deserialize, Serialize};

pub const STATUS: &str = "cli.status";
pub const CONNECT: &str = "cli.connect";
pub const DISCONNECT: &str = "cli.disconnect";
pub const MODE: &str = "cli.mode";
pub const NODES: &str = "cli.nodes";
pub const SELECT: &str = "cli.select";
pub const TEST: &str = "cli.test";
pub const IMPORT: &str = "cli.import";

/// Every request of the command-line tool. Nothing else is answered to it: no setting, no export, no engine
/// command, no password or subscription token.
pub const CALLS: [&str; 8] = [
    STATUS, CONNECT, DISCONNECT, MODE, NODES, SELECT, TEST, IMPORT,
];

/// The largest text the tool sends to import: as on macOS, half of the 4 MiB a message may hold.
pub const MAX_IMPORT_BYTES: usize = 2 << 20;

/// `cli.mode`: the mode to switch to; none only reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// `cli.nodes`, `cli.test`: the subscription, by id or name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// `cli.select`: the node, by id or name, in the subscription `group` names when given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectArgs {
    pub node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// `cli.import`: a subscription link, a node link or node list text. A file is read by the tool, as the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportArgs {
    pub text: String,
}

/// Why a request failed; each maps to one exit code of the tool ([`crate::exit::Exit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The request is malformed or not valid in the current state, for example `mode rule` with a single node.
    Usage,
    /// No such group or node.
    NotFound,
    /// The import text or link holds no usable node.
    InvalidData,
    /// The core tried and failed, for example the tunnel did not come up.
    Failed,
    /// The core did not finish in time.
    Timeout,
    /// The core cannot do it now, for example nothing is imported yet.
    Unavailable,
    /// The tool and the core speak different protocol versions.
    UnsupportedVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlStatus {
    /// connected, connecting, reasserting, disconnecting, disconnected or unconfigured.
    pub connection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// rule, global or direct.
    pub mode: String,
    /// ISO 8601; the core does not keep it on this system, so it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_since: Option<String>,
    pub app_version: String,
}

impl ControlStatus {
    pub fn is_connected(&self) -> bool {
        self.connection == "connected"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlNode {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub selected: bool,
    /// The last delay test: milliseconds, or none with `latency` saying why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    /// measuring, timeout, failed or unsupported; none when untested or measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlGroup {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub nodes: Vec<ControlNode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorCode>,
    /// A sentence for the log and for a tool that does not know `code`; English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What was done, as a stable word (`connected`, `selected`, …) the tool words in its own language. Not part
    /// of the `--json` output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ControlStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<ControlGroup>>,
}

impl ControlResponse {
    pub fn failure(error: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(error),
            message: Some(message.into()),
            ..Self::default()
        }
    }

    pub fn done(code: &str, message: impl Into<String>, status: Option<ControlStatus>) -> Self {
        Self {
            ok: true,
            message: Some(message.into()),
            code: Some(code.to_string()),
            status,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_calls_are_the_eight_commands() {
        assert_eq!(CALLS.len(), 8);
        assert!(CALLS.iter().all(|call| call.starts_with("cli.")));
        // No window command, and none of the AI tool's, is among them.
        assert!(CALLS.iter().all(|call| !call.starts_with("agent.")));
    }

    #[test]
    fn a_response_reads_as_the_mac_app_writes_it() {
        let response: ControlResponse = serde_json::from_value(json!({
            "ok": true,
            "status": {
                "connection": "connected",
                "node": "HK 01",
                "mode": "rule",
                "appVersion": "1.2.0"
            },
            "groups": [{
                "id": "a", "name": "Provider", "active": true,
                "nodes": [{ "id": "n1", "name": "HK 01", "protocol": "vless", "selected": true, "latencyMs": 42 }]
            }]
        }))
        .unwrap();
        assert!(response.status.unwrap().is_connected());
        assert_eq!(response.groups.unwrap()[0].nodes[0].latency_ms, Some(42));
    }

    #[test]
    fn error_codes_use_the_mac_names() {
        assert_eq!(
            serde_json::to_value(ErrorCode::NotFound).unwrap(),
            json!("notFound")
        );
        assert_eq!(
            serde_json::to_value(ErrorCode::UnsupportedVersion).unwrap(),
            json!("unsupportedVersion")
        );
    }
}
