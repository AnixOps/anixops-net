//! The native mesh protocol of a managed device (agent contract §7): consent per network, enrollment and renewal,
//! the certificate and the network graph. The bytes are only carried between Control and the engine; the shapes of the
//! routes, answers and commands are the kernel's (`outbound_mesh::control_device`, contract §7.7).
//!
//! Nothing here is sent unless the engine lists `mesh_native_protocol_v1`, the accepted configuration says
//! `preparing` or `active` and this device takes part (§7.9).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use outbound_mesh::control_device::{
    endpoint_path, native_content, parse_graph_notice, parse_native_head, parse_native_parameters,
    Endpoint, NativeContent, NativeFailure, NativeState, NativeStatus, Reply, NATIVE_CERTIFICATE,
    NATIVE_CERTIFICATE_REQUEST, NATIVE_HEAD, NATIVE_MANIFEST, NATIVE_PAGE, NATIVE_PARAMETERS,
    NATIVE_WITHDRAW,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::types::{
    Call, Effect, EngineRefused, Error, NativeCall, Request, Response, Row, Ticket,
};
use crate::{save, Schedule, Session, Unreachable, MAX_WAIT};

/// Between two certificate reads right after a request, then each minute (§7.5).
const AWAIT_FAST: Duration = Duration::from_secs(10);
const AWAIT_FAST_FOR: Duration = Duration::from_secs(120);
/// After this long without the new certificate the request is made again.
const AWAIT_LIMIT: Duration = Duration::from_secs(600);
/// The largest signed request (§7.5).
const MAX_REQUEST: usize = 317;

/// Failures of the engine under which a new request cannot help, and must not replace anything on its own (§7.8).
const NO_REQUEST: [&str; 3] = ["identity_lost", "ca_mismatch", "version_gap"];

/// What is kept per network, by region code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    /// The user's switch; `None` while never used.
    choice: Option<bool>,
    /// The engine took this network `active`: only an explicit `off` ends that (mesh-native.md §13.9).
    entered: bool,
    /// The user agreed since the last confirmed withdrawal, so a request of §7.5 may have been sent and leaving while
    /// `preparing` has to be told to Control. Saved with the switch, before the first request.
    asked: bool,
    /// The network ID of a withdrawal Control has not confirmed.
    withdraw: Option<String>,
    renewal: Option<Renewal>,
}

impl Member {
    /// A new device identity: only the user's switch stays.
    pub(crate) fn enrolled_anew(&mut self) {
        *self = Self {
            choice: self.choice,
            entered: self.entered,
            asked: self.choice == Some(true),
            ..Self::default()
        };
    }
}

/// When the certificate of `generation` is renewed, in Unix seconds: half way from when it was first seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Renewal {
    generation: u64,
    at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Parameters,
    Submit,
    Certificate,
    EngineRequest,
    EngineCertificate,
    Head,
    Manifest,
    Page,
    EngineGraph,
    Withdraw,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Enrolling {
    /// Read what Control holds first: after a start, and after an answer that was lost.
    Check,
    Idle,
    Parameters,
    /// Waiting for the engine.
    Engine,
    Submit(Vec<u8>),
    Await(Instant),
}

#[derive(Default)]
struct Graph {
    /// The engine was asked what it has.
    asked: bool,
    /// Waiting for the engine: no request meanwhile.
    busy: bool,
    adopted_version: u64,
    adopted_hash: Option<String>,
    /// A head names a manifest that is not here yet.
    manifest: bool,
    wanted: Vec<String>,
    /// The version and hash of the head being fetched.
    offered: Option<(u64, String)>,
    /// The version the engine last refused: only the head read every ten minutes tries it again.
    refused_version: u64,
    /// The page last handed to the engine.
    handed: Option<String>,
    schedule: Schedule,
}

struct Runtime {
    slot: u32,
    network_id: String,
    enrolling: Enrolling,
    certificate: Schedule,
    /// The generation the engine last confirmed or reported.
    generation: Option<u64>,
    /// The generation before the request that is awaited.
    before: Option<u64>,
    renew_at: Option<Instant>,
    nonce_retried: bool,
    /// The keys were replaced and no certificate for the new ones came yet.
    keys_replaced: bool,
    graph: Graph,
}

impl Runtime {
    fn new(slot: u32, network_id: String) -> Self {
        Self {
            slot,
            network_id,
            enrolling: Enrolling::Check,
            certificate: Schedule::default(),
            generation: None,
            before: None,
            renew_at: None,
            nonce_retried: false,
            keys_replaced: false,
            graph: Graph::default(),
        }
    }

    fn wait(&mut self, now: Instant, delay: Duration, then: Enrolling) {
        self.enrolling = then;
        self.certificate.next = Some(now + delay);
    }

    fn renewal_due(&self, now: Instant) -> bool {
        self.renew_at.is_some_and(|at| now >= at)
    }
}

/// The running part; all of it is rebuilt after a start.
#[derive(Default)]
pub(crate) struct Flows {
    serial: u32,
    networks: BTreeMap<String, Runtime>,
    withdrawals: BTreeMap<String, (u32, Schedule)>,
    statuses: BTreeMap<String, NativeStatus>,
    /// The code of the last refused request, shown as `certificate_refused`.
    refusals: BTreeMap<String, String>,
}

/// The `native.state` and network ID of a kernel configuration.
fn section(config: &Map<String, Value>) -> Option<(&str, Option<&str>)> {
    let native = config.get("native")?;
    let state = native.get("state")?.as_str()?;
    Some((state, native.get("network_id").and_then(Value::as_str)))
}

/// The error code of a refusal, `{"error":{"code"}}`.
fn code(body: &[u8]) -> String {
    let value: Option<Value> = serde_json::from_slice(body).ok();
    let text = value
        .as_ref()
        .and_then(|value| value["error"]["code"].as_str())
        .filter(|text| {
            text.len() <= 64 && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        });
    text.unwrap_or_default().to_owned()
}

fn left_status() -> NativeStatus {
    NativeStatus {
        state: NativeState::Left,
        failure: None,
        certificate: None,
        graph: None,
        peers: Vec::new(),
    }
}

impl Session {
    /// Turns this device's switch of `network` (§7.9). On while `preparing` is consent; off withdraws it. Off while
    /// `active` leaves the network, which then runs on neither protocol.
    pub fn set_native_choice(&mut self, network: &str, on: bool) -> Result<Vec<Effect>, Error> {
        if !self.native_supported() {
            return Err(Error::Unsupported);
        }
        let (state, network_id) = self
            .accepted_rows()
            .into_iter()
            .find(|row| row.id == network)
            .and_then(|row| {
                let (state, id) = section(&row.config)?;
                Some((state.to_owned(), id.map(str::to_owned)))
            })
            .filter(|(state, _)| state != "off")
            .ok_or(Error::Native)?;
        let identity = self.identity.as_mut().ok_or(Error::Native)?;
        let member = identity.native.entry(network.to_owned()).or_default();
        member.choice = Some(on);
        member.asked |= on;
        member.withdraw = match network_id {
            Some(id) if !on && state == "preparing" && !member.entered && member.asked => Some(id),
            _ => None,
        };
        let mut effects = vec![save(identity)];
        self.native.networks.remove(network);
        self.native.withdrawals.remove(network);
        self.native.refusals.remove(network);
        // The accepted rows replace an offer the engine has not answered: its answer is no longer about that one.
        self.offered = None;
        effects.extend(self.apply_accepted());
        Ok(effects)
    }

    /// The accepted networks that name a `native.state`, before the user's switch: what `view.mesh_native` calls
    /// `configured`. Empty while the engine lacks the capability.
    pub fn native_configured(&self) -> Vec<(String, String)> {
        if !self.native_supported() {
            return Vec::new();
        }
        let rows = self.accepted_rows().into_iter();
        rows.filter_map(|row| {
            let state = section(&row.config)?.0.to_owned();
            Some((row.id, state))
        })
        .collect()
    }

    /// The user's saved switch of `network`, for `view.mesh_native`.
    pub fn native_choice(&self, network: &str) -> Option<bool> {
        self.identity.as_ref()?.native.get(network)?.choice
    }

    pub(crate) fn native_supported(&self) -> bool {
        self.features
            .iter()
            .any(|name| name == outbound_mesh::control_device::NATIVE_PROTOCOL_FEATURE)
    }

    /// Every network of the accepted configuration, before the user's switch is applied.
    fn accepted_rows(&self) -> Vec<Row> {
        let config = self
            .identity
            .as_ref()
            .and_then(|identity| identity.config.as_ref());
        config
            .and_then(|config| self.kernel_rows(config))
            .unwrap_or_default()
    }

    /// The row the engine gets: without `native` while this device does not take part in a `preparing` network, and
    /// none at all for a network it left (never back to the compatible protocol).
    pub(crate) fn native_row(&self, mut row: Row) -> Option<Row> {
        let member = self
            .identity
            .as_ref()
            .and_then(|identity| identity.native.get(&row.id));
        let choice = member.and_then(|member| member.choice);
        let entered = member.is_some_and(|member| member.entered);
        match section(&row.config) {
            Some(("preparing", _)) if !entered && choice != Some(true) => {
                row.config.remove("native");
            }
            Some(("preparing" | "active", _)) if choice == Some(false) => return None,
            _ => {}
        }
        Some(row)
    }

    /// Networks this device left by its switch.
    fn left(&self) -> Vec<String> {
        self.accepted_rows()
            .into_iter()
            .filter(|row| section(&row.config).is_some_and(|(state, _)| state != "off"))
            .filter(|row| self.native_row(row.clone()).is_none())
            .map(|row| row.id)
            .collect()
    }

    /// After the engine took the accepted networks: what runs, and what is kept about it.
    pub(crate) fn native_applied(&mut self) -> Vec<Effect> {
        if !self.native_supported() {
            return Vec::new();
        }
        let rows = self.accepted_rows();
        let mut running = BTreeMap::new();
        let mut changed = false;
        for row in &rows {
            let Some((state, network_id)) = section(&row.config) else {
                continue;
            };
            let sent = self.native_row(row.clone());
            let Some(identity) = self.identity.as_mut() else {
                continue;
            };
            let member = identity.native.entry(row.id.clone()).or_default();
            let before = member.clone();
            if state == "off" {
                member.entered = false;
                member.withdraw = None;
            } else if state == "active" && sent.is_some() {
                member.entered = true;
            }
            changed |= *member != before;
            let takes_part = sent.is_some_and(|sent| section(&sent.config).is_some());
            if let (true, true, Some(id)) = (takes_part, state != "off", network_id) {
                running.insert(row.id.clone(), id.to_owned());
            }
        }
        self.native
            .networks
            .retain(|region, runtime| running.get(region) == Some(&runtime.network_id));
        let mut effects = Vec::new();
        for (region, network_id) in running {
            effects.extend(self.start_network(region, network_id));
        }
        if let (true, Some(identity)) = (changed, &self.identity) {
            effects.insert(0, save(identity));
        }
        effects
    }

    /// The runtime of a network, and the first question to the engine: what it has, which is never assumed.
    fn start_network(&mut self, region: String, network_id: String) -> Option<Effect> {
        let flows = &mut self.native;
        let serial = &mut flows.serial;
        let runtime = flows.networks.entry(region.clone()).or_insert_with(|| {
            *serial += 1;
            Runtime::new(*serial, network_id)
        });
        if runtime.graph.asked {
            return None;
        }
        runtime.graph.asked = true;
        runtime.graph.busy = true;
        let input = json!({ "network_id": runtime.network_id });
        let slot = runtime.slot;
        Some(self.engine_call(
            &region,
            slot,
            Step::EngineGraph,
            "mesh_native_graph_wanted",
            input,
        ))
    }

    fn engine_call(
        &self,
        region: &str,
        slot: u32,
        step: Step,
        command: &'static str,
        input: Value,
    ) -> Effect {
        Effect::Native(NativeCall {
            ticket: Ticket {
                epoch: self.epoch,
                call: Call::Native(slot, step),
            },
            network: region.to_owned(),
            command,
            input,
        })
    }

    fn region_of(&self, slot: u32) -> Option<String> {
        let mut networks = self.native.networks.iter();
        networks
            .find(|(_, runtime)| runtime.slot == slot)
            .map(|(region, _)| region.clone())
    }

    /// The engine's status of each network, from [`Session::set_report`]: certificates and when they are renewed.
    pub(crate) fn native_observed(
        &mut self,
        statuses: BTreeMap<String, NativeStatus>,
        now: Instant,
        unix: u64,
    ) -> Vec<Effect> {
        let mut changed = false;
        if let Some(identity) = self.identity.as_mut() {
            for (region, status) in &statuses {
                let Some(certificate) = status.certificate else {
                    continue;
                };
                let member = identity.native.entry(region.clone()).or_default();
                let known = member.renewal;
                let renewal = match known {
                    Some(renewal) if renewal.generation == certificate.generation => renewal,
                    _ => Renewal {
                        generation: certificate.generation,
                        at: unix + certificate.not_after.saturating_sub(unix) / 2,
                    },
                };
                member.renewal = Some(renewal);
                changed |= known != Some(renewal);
                if let Some(runtime) = self.native.networks.get_mut(region) {
                    let wait = Duration::from_secs(renewal.at.saturating_sub(unix));
                    runtime.generation = Some(certificate.generation);
                    runtime.renew_at = now.checked_add(wait);
                }
            }
        }
        self.native.statuses = statuses;
        match &self.identity {
            Some(identity) if changed => vec![save(identity)],
            _ => Vec::new(),
        }
    }

    /// The status to report for `region`: the engine's, with a refused request named.
    pub(crate) fn native_reported(&self, region: &str, mut status: NativeStatus) -> NativeStatus {
        if let Some(code) = self.native.refusals.get(region) {
            let pending = status
                .failure
                .as_ref()
                .is_none_or(|failure| failure.code == "certificate_pending");
            if pending {
                status.failure = Some(NativeFailure {
                    code: "certificate_refused".into(),
                    detail: code.clone(),
                });
            }
        }
        status
    }

    /// Report entries for the networks this device left, which the engine does not run.
    pub(crate) fn native_left(&self) -> Vec<(String, NativeStatus)> {
        let left = self.left().into_iter();
        left.map(|region| (region, left_status())).collect()
    }

    /// The graph versions announced on a configuration read.
    pub(crate) fn native_notice(&mut self, notice: Option<&str>) {
        let Some(Ok(graphs)) = notice.map(parse_graph_notice) else {
            return;
        };
        for (network_id, version) in graphs {
            for runtime in self.native.networks.values_mut() {
                let graph = &mut runtime.graph;
                if runtime.network_id == network_id
                    && version > graph.adopted_version.max(graph.refused_version)
                    && graph.schedule.failures == 0
                {
                    graph.schedule.next = None;
                }
            }
        }
    }

    /// The native request that is due, if any.
    pub(crate) fn native_poll(&mut self, now: Instant) -> Option<Request> {
        if !self.native_supported() {
            return None;
        }
        if let Some(request) = self.poll_withdrawal(now) {
            return Some(request);
        }
        let regions: Vec<String> = self.native.networks.keys().cloned().collect();
        regions.iter().find_map(|region| {
            self.poll_certificate(region, now)
                .or_else(|| self.poll_graph(region, now))
        })
    }

    fn poll_withdrawal(&mut self, now: Instant) -> Option<Request> {
        let members = &self.identity.as_ref()?.native;
        let flows = &mut self.native;
        let (slot, network_id) = members.iter().find_map(|(region, member)| {
            let network_id = member.withdraw.clone()?;
            let serial = &mut flows.serial;
            let (slot, schedule) = flows.withdrawals.entry(region.clone()).or_insert_with(|| {
                *serial += 1;
                (*serial, Schedule::default())
            });
            if !schedule.due(now) {
                return None;
            }
            schedule.in_flight = true;
            Some((*slot, network_id))
        })?;
        self.native_request(NATIVE_WITHDRAW, slot, Step::Withdraw, &network_id, None)
    }

    fn poll_certificate(&mut self, region: &str, now: Instant) -> Option<Request> {
        let status = self.native.statuses.get(region);
        let blocked = status
            .and_then(|status| status.failure.as_ref())
            .is_some_and(|failure| NO_REQUEST.contains(&failure.code.as_str()));
        let missing = status.is_some_and(|status| status.certificate.is_none());
        let runtime = self.native.networks.get_mut(region)?;
        if blocked || !runtime.certificate.due(now) {
            return None;
        }
        if runtime.enrolling == Enrolling::Idle && (missing || runtime.renewal_due(now)) {
            runtime.enrolling = Enrolling::Check;
        }
        let (endpoint, step, body) = match &runtime.enrolling {
            Enrolling::Check | Enrolling::Await(_) => (NATIVE_CERTIFICATE, Step::Certificate, None),
            Enrolling::Parameters => (NATIVE_PARAMETERS, Step::Parameters, None),
            Enrolling::Submit(bytes) => (
                NATIVE_CERTIFICATE_REQUEST,
                Step::Submit,
                Some(bytes.clone()),
            ),
            Enrolling::Idle | Enrolling::Engine => return None,
        };
        runtime.certificate.in_flight = true;
        let (slot, network_id) = (runtime.slot, runtime.network_id.clone());
        self.native_request(endpoint, slot, step, &network_id, body)
    }

    fn poll_graph(&mut self, region: &str, now: Instant) -> Option<Request> {
        let runtime = self.native.networks.get_mut(region)?;
        let graph = &mut runtime.graph;
        if !graph.asked || graph.busy || !graph.schedule.due(now) {
            return None;
        }
        let (endpoint, step, hash) = if let Some(hash) = graph.wanted.first() {
            (NATIVE_PAGE, Step::Page, Some(hash.clone()))
        } else if graph.manifest {
            (NATIVE_MANIFEST, Step::Manifest, None)
        } else {
            (NATIVE_HEAD, Step::Head, None)
        };
        graph.schedule.in_flight = true;
        let adopted = graph.adopted_hash.clone();
        let (slot, network_id) = (runtime.slot, runtime.network_id.clone());
        let path = endpoint_path(endpoint, Some(&network_id), hash.as_deref()).ok()?;
        let mut request = self.bearer_request(endpoint, path, Call::Native(slot, step), None)?;
        if step == Step::Manifest {
            request.if_none_match = adopted.map(|hash| format!("\"{hash}\""));
        }
        Some(request)
    }

    fn native_request(
        &self,
        endpoint: Endpoint,
        slot: u32,
        step: Step,
        network_id: &str,
        body: Option<Vec<u8>>,
    ) -> Option<Request> {
        let path = endpoint_path(endpoint, Some(network_id), None).ok()?;
        self.bearer_request(endpoint, path, Call::Native(slot, step), body)
    }

    fn bearer_request(
        &self,
        endpoint: Endpoint,
        path: String,
        call: Call,
        body: Option<Vec<u8>>,
    ) -> Option<Request> {
        let identity = self.identity.as_ref()?;
        let token = identity.token.clone()?;
        let url = format!("{}{path}", identity.control);
        let octets = body.is_some();
        let mut request = self.request(call, endpoint.method, url, Some(token), body);
        request.content_type = octets.then_some("application/octet-stream");
        Some(request)
    }

    pub(crate) fn native_answered(
        &mut self,
        slot: u32,
        step: Step,
        answer: Result<Response, Unreachable>,
        now: Instant,
    ) -> Vec<Effect> {
        if step == Step::Withdraw {
            return self.withdrawn(slot, answer, now);
        }
        let Some(region) = self.region_of(slot) else {
            return Vec::new();
        };
        match step {
            Step::Parameters | Step::Submit | Step::Certificate => {
                self.certificate_answered(&region, step, answer, now)
            }
            Step::Head | Step::Manifest | Step::Page => {
                self.graph_answered(&region, step, answer, now)
            }
            _ => Vec::new(),
        }
    }

    fn certificate_answered(
        &mut self,
        region: &str,
        step: Step,
        answer: Result<Response, Unreachable>,
        now: Instant,
    ) -> Vec<Effect> {
        let endpoint = match step {
            Step::Parameters => NATIVE_PARAMETERS,
            Step::Submit => NATIVE_CERTIFICATE_REQUEST,
            _ => NATIVE_CERTIFICATE,
        };
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return Vec::new();
        };
        runtime.certificate.in_flight = false;
        let Ok(response) = answer else {
            runtime.certificate.failed(now, None);
            // A request that may have arrived: look before asking again.
            if step == Step::Submit {
                runtime.enrolling = Enrolling::Check;
            }
            return Vec::new();
        };
        match endpoint.reply(response.status) {
            Reply::CredentialRefused => return self.revoked(),
            Reply::Success
                if step == Step::Parameters && self.identity_reset(region, &response.body) =>
            {
                return self.replace_keys(region, now);
            }
            Reply::Success => return self.certificate_step(region, step, &response, now),
            Reply::Pending => self.certificate_pending(region, now),
            _ => return self.certificate_refused(region, step, &response, now),
        }
        Vec::new()
    }

    /// 204: Control has no certificate to deliver yet.
    fn certificate_pending(&mut self, region: &str, now: Instant) {
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return;
        };
        match runtime.enrolling {
            Enrolling::Await(since) => {
                let waited = now.duration_since(since);
                if waited >= AWAIT_LIMIT {
                    runtime.wait(now, Duration::ZERO, Enrolling::Parameters);
                } else if waited >= AWAIT_FAST_FOR {
                    runtime.certificate.succeeded(now);
                } else {
                    runtime.certificate.next = Some(now + AWAIT_FAST);
                }
            }
            _ => runtime.wait(now, Duration::ZERO, Enrolling::Parameters),
        }
    }

    fn certificate_step(
        &mut self,
        region: &str,
        step: Step,
        response: &Response,
        now: Instant,
    ) -> Vec<Effect> {
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return Vec::new();
        };
        let (slot, network_id) = (runtime.slot, runtime.network_id.clone());
        runtime.certificate.failures = 0;
        runtime.certificate.next = None;
        let (next, command, input) = match step {
            Step::Submit => {
                runtime.before = runtime.generation;
                runtime.nonce_retried = false;
                runtime.wait(now, AWAIT_FAST, Enrolling::Await(now));
                // The certificate comes after the graph that lists it.
                runtime.graph.schedule.next = None;
                self.native.refusals.remove(region);
                return Vec::new();
            }
            Step::Parameters => (
                Step::EngineRequest,
                "mesh_native_request",
                parse_native_parameters(&network_id, &response.body),
            ),
            _ => (
                Step::EngineCertificate,
                "mesh_native_certificate",
                native_content(&network_id, NativeContent::Certificate, &response.body),
            ),
        };
        let Ok(input) = input else {
            runtime.wait(now, MAX_WAIT, Enrolling::Check);
            return Vec::new();
        };
        if next == Step::EngineRequest {
            runtime.enrolling = Enrolling::Engine;
        }
        // While the engine has it, no certificate request.
        runtime.certificate.in_flight = true;
        vec![self.engine_call(region, slot, next, command, input)]
    }

    /// The refusals of contract §7.6.
    fn certificate_refused(
        &mut self,
        region: &str,
        step: Step,
        response: &Response,
        now: Instant,
    ) -> Vec<Effect> {
        let code = code(&response.body);
        let conflict = step == Step::Submit && response.status == 409 && code == "key_conflict";
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return Vec::new();
        };
        // After new keys a second refusal only waits.
        if conflict && !runtime.keys_replaced {
            return self.replace_keys(region, now);
        }
        match (response.status, code.as_str()) {
            (429 | 503, _) => {
                runtime.certificate.failed(now, response.retry_after);
                if step == Step::Submit {
                    // The nonce may be gone by then.
                    runtime.enrolling = Enrolling::Parameters;
                }
                return Vec::new();
            }
            // Wait for the next configuration.
            (404, _) => runtime.wait(now, crate::INTERVAL, Enrolling::Check),
            (409, "nonce_invalid") if !runtime.nonce_retried => {
                runtime.nonce_retried = true;
                runtime.wait(now, Duration::ZERO, Enrolling::Parameters);
                return Vec::new();
            }
            (409, "generation_conflict") => {
                runtime.wait(now, crate::INTERVAL, Enrolling::Check);
            }
            _ => runtime.wait(now, MAX_WAIT, Enrolling::Check),
        }
        if !code.is_empty() {
            self.native.refusals.insert(region.to_owned(), code);
        }
        Vec::new()
    }

    /// Whether these parameters are for a first enrollment although this device holds a certificate: Control reset the
    /// identity and revoked that certificate (mesh-native.md §2.9 item 5).
    fn identity_reset(&self, region: &str, body: &[u8]) -> bool {
        let Some(runtime) = self.native.networks.get(region) else {
            return false;
        };
        let member = self
            .identity
            .as_ref()
            .and_then(|identity| identity.native.get(region));
        let held =
            runtime.generation.is_some() || member.is_some_and(|member| member.renewal.is_some());
        held && !runtime.keys_replaced
            && parse_native_parameters(&runtime.network_id, body).is_ok_and(|input| {
                input["parameters"]["credential_id"]
                    .as_str()
                    .is_some_and(|id| id.bytes().any(|byte| byte != b'0'))
            })
    }

    /// Control said that it takes the old keys no longer, by `key_conflict` or by resetting the identity: new ones, as
    /// contract §7.6 asks. Never for a reason found on this device, and once until a certificate for them came. The
    /// refusal is shown until Control accepts a request.
    fn replace_keys(&mut self, region: &str, now: Instant) -> Vec<Effect> {
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return Vec::new();
        };
        runtime.generation = None;
        runtime.before = None;
        runtime.renew_at = None;
        runtime.keys_replaced = true;
        runtime.wait(now, crate::INTERVAL, Enrolling::Parameters);
        self.native
            .refusals
            .insert(region.to_owned(), "key_conflict".into());
        let mut effects = vec![Effect::ReplaceKeys(Some(region.to_owned()))];
        if let Some(identity) = self.identity.as_mut() {
            if let Some(member) = identity.native.get_mut(region) {
                member.renewal = None;
            }
            effects.push(save(identity));
        }
        effects.extend(self.apply_accepted());
        effects
    }

    fn withdrawn(
        &mut self,
        slot: u32,
        answer: Result<Response, Unreachable>,
        now: Instant,
    ) -> Vec<Effect> {
        let mut withdrawals = self.native.withdrawals.iter_mut();
        let Some((region, (_, schedule))) = withdrawals.find(|(_, entry)| entry.0 == slot) else {
            return Vec::new();
        };
        let region = region.clone();
        schedule.in_flight = false;
        let Ok(response) = answer else {
            schedule.failed(now, None);
            return Vec::new();
        };
        let done = match NATIVE_WITHDRAW.reply(response.status) {
            Reply::Success => true,
            Reply::CredentialRefused => return self.revoked(),
            // Not a member, or already `active`: nothing to withdraw.
            Reply::Refused => false,
            _ => {
                schedule.failed(now, response.retry_after);
                return Vec::new();
            }
        };
        self.native.withdrawals.remove(&region);
        let Some(identity) = self.identity.as_mut() else {
            return Vec::new();
        };
        let member = identity.native.entry(region.clone()).or_default();
        member.withdraw = None;
        if done {
            // Control revoked the certificate: joining again is a first enrollment, with new keys (§7.6).
            member.asked = false;
            member.renewal = None;
            return vec![Effect::ReplaceKeys(Some(region)), save(identity)];
        }
        vec![save(identity)]
    }

    /// The engine's answer to a [`NativeCall`].
    pub fn native_engine_answered(
        &mut self,
        ticket: Ticket,
        answer: Result<Value, EngineRefused>,
        now: Instant,
    ) -> Vec<Effect> {
        let Call::Native(slot, step) = ticket.call else {
            return Vec::new();
        };
        let Some(region) = self.region_of(slot).filter(|_| ticket.epoch == self.epoch) else {
            return Vec::new();
        };
        match step {
            Step::EngineRequest => self.engine_request(&region, answer, now),
            Step::EngineCertificate => self.engine_certificate(&region, answer, now),
            Step::EngineGraph => self.engine_graph(&region, answer, now),
            _ => {}
        }
        Vec::new()
    }

    fn engine_request(&mut self, region: &str, answer: Result<Value, EngineRefused>, now: Instant) {
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return;
        };
        runtime.certificate.in_flight = false;
        let bytes = answer
            .ok()
            .and_then(|value| STANDARD.decode(value["request"].as_str()?).ok())
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= MAX_REQUEST);
        match bytes {
            Some(bytes) => runtime.enrolling = Enrolling::Submit(bytes),
            None => runtime.wait(now, MAX_WAIT, Enrolling::Check),
        }
    }

    fn engine_certificate(
        &mut self,
        region: &str,
        answer: Result<Value, EngineRefused>,
        now: Instant,
    ) {
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return;
        };
        runtime.certificate.in_flight = false;
        let generation = answer.ok().and_then(|value| value["generation"].as_u64());
        match (generation, runtime.enrolling.clone()) {
            (Some(new), Enrolling::Await(since)) => {
                if runtime.before.is_none_or(|before| new > before) {
                    runtime.generation = Some(new);
                    runtime.renew_at = None;
                    runtime.keys_replaced = false;
                    runtime.wait(now, crate::INTERVAL, Enrolling::Idle);
                    runtime.graph.schedule.next = None;
                } else if now.duration_since(since) >= AWAIT_LIMIT {
                    runtime.wait(now, Duration::ZERO, Enrolling::Parameters);
                } else {
                    runtime.certificate.next = Some(now + AWAIT_FAST);
                }
            }
            (Some(held), _) => {
                runtime.generation = Some(held);
                runtime.keys_replaced = false;
                if runtime.renewal_due(now) {
                    runtime.wait(now, Duration::ZERO, Enrolling::Parameters);
                } else {
                    runtime.wait(now, crate::INTERVAL, Enrolling::Idle);
                }
            }
            // Not one of this device's keys (§7.6): ask anew.
            (None, Enrolling::Check) => runtime.wait(now, AWAIT_FAST, Enrolling::Parameters),
            (None, _) => runtime.wait(now, MAX_WAIT, Enrolling::Check),
        }
    }

    fn engine_graph(&mut self, region: &str, answer: Result<Value, EngineRefused>, now: Instant) {
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return;
        };
        let graph = &mut runtime.graph;
        graph.busy = false;
        let handed = graph.handed.take();
        let Ok(value) = answer else {
            // Refused: the engine keeps the old graph and says so in its status.
            graph.wanted.clear();
            graph.schedule.next = Some(now + MAX_WAIT);
            return;
        };
        graph.adopted_version = value["adopted"]["version"].as_u64().unwrap_or(0);
        graph.adopted_hash = value["adopted"]["manifest_hash"]
            .as_str()
            .map(str::to_owned);
        let wanted = value["wanted"].as_array().map_or(&[][..], Vec::as_slice);
        graph.wanted = wanted
            .iter()
            .filter_map(|hash| hash.as_str().map(str::to_owned))
            .collect();
        // A page it was just given and still wants would be fetched for ever.
        if handed.is_some_and(|hash| graph.wanted.contains(&hash)) {
            graph.wanted.clear();
            graph.schedule.next = Some(now + MAX_WAIT);
        }
        if !graph.wanted.is_empty() {
            return;
        }
        // Everything was delivered and the old graph is still in use: refused. Asking again at once would fetch the
        // same graph for ever.
        if let Some((version, hash)) = graph.offered.take() {
            if graph.adopted_hash.as_ref() != Some(&hash) {
                graph.refused_version = version;
                graph.schedule.next = Some(now + MAX_WAIT);
            }
        }
    }

    fn graph_answered(
        &mut self,
        region: &str,
        step: Step,
        answer: Result<Response, Unreachable>,
        now: Instant,
    ) -> Vec<Effect> {
        let endpoint = match step {
            Step::Head => NATIVE_HEAD,
            Step::Manifest => NATIVE_MANIFEST,
            _ => NATIVE_PAGE,
        };
        let Some(runtime) = self.native.networks.get_mut(region) else {
            return Vec::new();
        };
        let (slot, network_id) = (runtime.slot, runtime.network_id.clone());
        let graph = &mut runtime.graph;
        graph.schedule.in_flight = false;
        let Ok(response) = answer else {
            graph.schedule.failed(now, None);
            return Vec::new();
        };
        // 304: the manifest named by `If-None-Match` is the adopted one.
        if step == Step::Manifest && response.status == 304 {
            graph.manifest = false;
            graph.schedule.failures = 0;
            graph.schedule.next = Some(now + MAX_WAIT);
            return Vec::new();
        }
        match endpoint.reply(response.status) {
            Reply::Success => {}
            Reply::CredentialRefused => return self.revoked(),
            Reply::Refused => {
                // No graph yet, or a page that is gone: the head says what there is now.
                graph.manifest = false;
                graph.wanted.clear();
                graph.schedule.next = Some(now + crate::INTERVAL);
                return Vec::new();
            }
            _ => {
                graph.schedule.failed(now, response.retry_after);
                return Vec::new();
            }
        }
        graph.schedule.failures = 0;
        graph.schedule.next = None;
        let kind = match step {
            Step::Head => {
                head_read(graph, &response.body, now);
                return Vec::new();
            }
            Step::Manifest => {
                graph.manifest = false;
                graph.schedule.next = Some(now);
                NativeContent::Manifest
            }
            _ => {
                if !graph.wanted.is_empty() {
                    graph.handed = Some(graph.wanted.remove(0));
                }
                NativeContent::Page
            }
        };
        let Ok(input) = native_content(&network_id, kind, &response.body) else {
            graph.schedule.next = Some(now + MAX_WAIT);
            return Vec::new();
        };
        graph.busy = true;
        vec![self.engine_call(
            region,
            slot,
            Step::EngineGraph,
            "mesh_native_graph_apply",
            input,
        )]
    }
}

/// A head: fetch the manifest when it is not the adopted one, else look again in ten minutes.
fn head_read(graph: &mut Graph, body: &[u8], now: Instant) {
    let head = parse_native_head(body).ok().and_then(|head| {
        let hash = head["manifest_hash"].as_str()?;
        Some((head["version"].as_u64()?, hash.to_owned()))
    });
    match head {
        Some((version, hash)) if graph.adopted_hash.as_ref() != Some(&hash) => {
            graph.manifest = true;
            graph.offered = Some((version, hash));
        }
        _ => graph.schedule.next = Some(now + MAX_WAIT),
    }
}
