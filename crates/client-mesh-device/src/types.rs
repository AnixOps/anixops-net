//! What the session and its host exchange. Every type that can hold a credential, a token or a network secret has a
//! `Debug` that leaves it out.

use std::fmt;

use serde_json::{Map, Value};

use crate::native::Step;

/// One HTTPS request to Control. The host verifies the server's certificate and name, never falls back to plain HTTP,
/// follows no redirect, logs neither the headers nor a body, reads at most [`crate::MAX_ANSWER`] bytes of the answer and
/// hands the result to [`crate::Session::answered`] with the same [`Ticket`].
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub ticket: Ticket,
    pub method: &'static str,
    /// The whole URL, on the enrolled origin.
    pub url: String,
    /// The device token, for `Authorization: Bearer`.
    pub bearer: Option<String>,
    /// A JSON body, unless `content_type` says otherwise.
    pub body: Option<Vec<u8>>,
    /// The `Content-Type` of a body that is not JSON.
    pub content_type: Option<&'static str>,
    /// `If-None-Match`, as it is sent.
    pub if_none_match: Option<String>,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("ticket", &self.ticket)
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// Which request an answer belongs to. An answer of an earlier enrollment is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub(crate) epoch: u64,
    pub(crate) call: Call,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Enroll,
    Config,
    Report,
    /// A step of one native network.
    Native(u32, Step),
}

/// Control's answer.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Response {
    pub status: u16,
    /// `Retry-After` in seconds, when the answer has one.
    pub retry_after: Option<u64>,
    /// `AnixOps-Mesh-Native-Graph`, on a configuration read that has it.
    pub graph_notice: Option<String>,
    pub body: Vec<u8>,
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// No answer: the connection, TLS or the read failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreachable;

/// What the host has to do, in the order given, before it asks for the next request.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Keep these bytes as the device's whole saved state, replacing the earlier ones. They hold the device token and
    /// network secrets: sealed storage on this device only, never synced or backed up elsewhere.
    Save(Secret),
    /// Apply these networks as the whole managed inventory (`mesh_apply_managed_generation`), then tell
    /// [`crate::Session::applied`]. It can come every minute with only new address evidence, which the engine takes
    /// without a restart.
    Apply(Vec<Row>),
    /// Retire every managed network from the engine.
    Withdraw,
    /// Run a native protocol command of the engine and hand its answer to
    /// [`crate::Session::native_engine_answered`].
    Native(NativeCall),
    /// Make new native keys, durably, for the network of this region code, or for every network of this Control. Comes
    /// only where Control revoked the old ones, reset the identity or refuses them, never for a local reason.
    ReplaceKeys(Option<String>),
}

/// One engine command (agent contract §7.7).
#[derive(Clone, PartialEq)]
pub struct NativeCall {
    pub ticket: Ticket,
    /// The region code.
    pub network: String,
    /// `mesh_native_request`, `mesh_native_certificate`, `mesh_native_graph_wanted` or `mesh_native_graph_apply`.
    pub command: &'static str,
    pub input: Value,
}

impl fmt::Debug for NativeCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeCall")
            .field("network", &self.network)
            .field("command", &self.command)
            .finish_non_exhaustive()
    }
}

/// The engine refused a [`NativeCall`], or could not run it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineRefused;

/// Bytes that hold credentials.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub(crate) Vec<u8>);

impl Secret {
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// One managed network for the engine. The host adds `node.private_key` and `node.instance_id`.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub config: Map<String, Value>,
}

impl fmt::Debug for Row {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Row")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Where the device stands with Control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Never enrolled, or left.
    Idle,
    /// An enrollment is waiting for its answer.
    Enrolling,
    Enrolled,
    /// The last enrollment did not succeed.
    EnrollFailed(EnrollFailure),
    /// Control answered 401 to the device token: revoked or removed. A credential issued for this device enrolls it
    /// again.
    Revoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnrollFailure {
    /// 401: the credential is unknown, used or expired.
    Credential,
    /// 409: Control holds this device's identity already; it needs a credential issued for this device.
    Conflict,
    /// Any other 4xx: Control refused the request (among others, a credential without a region and no latencies).
    Refused,
    /// The answer could not be read.
    InvalidAnswer,
    /// No usable answer within the retry window.
    Unreachable,
}

/// How the configuration read of an enrolled device last went. The accepted networks stay in every case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Link {
    /// Not read yet since the start.
    #[default]
    Pending,
    Ok,
    /// No answer.
    Offline,
    RateLimited,
    /// 503: Control holds the configuration back for now.
    Held,
    /// Another status.
    Unexpected,
    /// The answer was refused as a whole (an unknown field or a wrong value).
    Invalid,
    /// The engine refused the new configuration.
    ApplyFailed,
}

/// What a window may show: no credential, token or secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The engine can run managed networks; without this nothing is sent.
    pub supported: bool,
    pub phase: Phase,
    pub link: Link,
    /// The Control origin.
    pub control: Option<String>,
    pub device_id: Option<u64>,
    /// Ids of the accepted networks.
    pub networks: Vec<String>,
}

/// Why a call of the host was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The engine lacks `mesh_native_keys`.
    Unsupported,
    /// Not `https://host[:port]`.
    ControlUrl,
    /// Not one `mse_` credential.
    Credential,
    /// More than 64 latencies, a wrong region code, or a latency that is not 0 to 600000 milliseconds.
    Latencies,
    /// Already enrolled: leave first.
    Enrolled,
    /// The saved state cannot be read. Never replaced by a new identity on its own.
    SavedState,
    /// The report evidence is not valid.
    Report,
    /// No such network, or it has no native protocol switch now.
    Native,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "the engine does not support managed mesh networks",
            Self::ControlUrl => "the control address must be https://host[:port]",
            Self::Credential => "not an enrollment credential",
            Self::Latencies => "the latencies are not valid",
            Self::Enrolled => "already enrolled",
            Self::SavedState => "the saved device state cannot be read",
            Self::Report => "the status report is not valid",
            Self::Native => "this network has no native protocol switch",
        })
    }
}

impl std::error::Error for Error {}
