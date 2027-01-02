//! The driver of the managed mesh device: the one live [`client_mesh_device::Session`] of this client, its saved state
//! ([`super::device_state`]), the requests to Control and the managed rows in the engine.
//!
//! The session is held by the backend, so windows and the polling thread ([`crate::client`]) see the same one; only the
//! HTTPS request itself ([`send`]) runs with the backend let go. The effects of the session are performed at once, but
//! for those that need the engine ([`Backend::device_engine`]): the rows are kept until the engine takes them. The
//! engine's managed inventory goes with the engine, so a new one (another `mesh_managed_generation` epoch) gets the
//! accepted rows again.
//!
//! Nothing here logs or shows a credential, token, key or configuration: messages are fixed, or an engine error code.
//! A saved state that cannot be read is an error and is retried, never replaced.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use client_mesh_device::{
    Effect, EngineRefused, EnrollFailure, Error as Refusal, Link, NativeCall,
    NativeDeviceReportNetwork, Phase, Request, Response, Row, Session, Ticket, Unreachable,
    MAX_ANSWER,
};
use serde_json::{json, Map, Value};

use super::super::Backend;
use super::device_state::DeviceState;
use super::native::{confirm_rows, prepare_rows};
use app_log::Level as LogLevel;

/// Between two attempts to read a saved state that could not be read.
const REREAD: Duration = Duration::from_secs(60);
/// Between two status reports handed to the session (it wants one at least every minute).
const REPORT: Duration = Duration::from_secs(10);
/// How long a request to Control waits for its answer, and how long the answer may take to come in.
const TIMEOUT: Duration = Duration::from_secs(30);
/// An engine that stopped leaves its managed inventory to one that starts within the kernel's grace period (5 s); this
/// is longer, so that networks this device left are also withdrawn from that one.
const GRACE: Duration = Duration::from_secs(10);
/// The owner of the managed inventory in the engine.
const OWNER: &str = "anixops-net";

/// The live session and what the engine still has to be told.
#[derive(Default)]
pub(crate) struct Device {
    session: Option<Session>,
    /// Why the saved state was not read, and when.
    unreadable: Option<(String, Instant)>,
    /// The rows the engine should run.
    rows: Vec<Row>,
    /// Rows the engine has not been given yet; the session waits for `applied`.
    pending: Option<Vec<Row>>,
    retire: bool,
    /// Since when no engine runs, as far as it was looked at.
    stopped: Option<Instant>,
    native: Vec<NativeCall>,
    /// The engine instance (its generation's epoch) the rows were last offered to.
    epoch: Option<String>,
    /// The platform was told that the device wants the engine.
    announced: bool,
    reported: Option<Instant>,
    /// The last effect that could not be performed.
    fault: Option<String>,
    /// Changes with [`Device::reset`], so that an answer to the session before it is dropped.
    generation: u64,
}

impl Device {
    /// Whether the engine should run for the managed networks.
    pub(crate) fn wants(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The live session, restored from the saved state on first use.
    pub(super) fn load(&mut self, dir: &Path, features: &[&str]) -> Result<&mut Session, String> {
        if self.session.is_none() {
            if let Some((error, at)) = &self.unreadable {
                if at.elapsed() < REREAD {
                    return Err(error.clone());
                }
            }
            match DeviceState::new(dir.to_path_buf()).open_session(features) {
                Ok((session, effects)) => {
                    self.session = Some(session);
                    self.unreadable = None;
                    self.fault = None;
                    self.perform(dir, effects)?;
                }
                Err(error) => {
                    self.unreadable = Some((error.clone(), Instant::now()));
                    return Err(error);
                }
            }
        }
        self.session
            .as_mut()
            .ok_or_else(|| "the managed device is not available".to_string())
    }

    /// Performs the effects in order. The ones for the engine are kept for [`Backend::device_engine`]. A failure does
    /// not stop the ones after it; the first is answered and kept for the status.
    fn perform(&mut self, dir: &Path, effects: Vec<Effect>) -> Result<(), String> {
        if effects.is_empty() {
            return Ok(());
        }
        let mut state = DeviceState::new(dir.to_path_buf());
        let mut outcome = Ok(());
        for effect in effects {
            let done = match effect {
                Effect::Save(bytes) => state.save_session(bytes.expose()),
                Effect::Apply(rows) => {
                    // Also where no engine runs now: the next one may take the earlier inventory over.
                    self.retire |= rows.is_empty() && !self.rows.is_empty();
                    self.rows.clone_from(&rows);
                    self.pending = Some(rows);
                    Ok(())
                }
                Effect::Withdraw => {
                    self.rows.clear();
                    self.pending = None;
                    self.native.clear();
                    self.retire = true;
                    Ok(())
                }
                Effect::Native(call) => {
                    self.native.push(call);
                    Ok(())
                }
                Effect::ReplaceKeys(network) => {
                    let control = self.session.as_ref().and_then(|s| s.status().control);
                    match control {
                        Some(control) => state.replace_keys(&control, network.as_deref()),
                        None => Err("there is no control address for new keys".to_string()),
                    }
                }
            };
            outcome = outcome.and(done);
        }
        self.fault = outcome.as_ref().err().cloned();
        outcome
    }

    /// Enrolls with a one-time credential; the request goes out with the next [`Backend::device_poll`]. What was
    /// typed can be refused (`Ok(Some(_))`), which changes nothing.
    pub(super) fn enroll(
        &mut self,
        dir: &Path,
        features: &[&str],
        control: &str,
        credential: &str,
        latencies: &BTreeMap<String, f64>,
    ) -> Result<Option<Refusal>, String> {
        let mut key = [0u8; 32];
        getrandom::getrandom(&mut key)
            .map_err(|_| "the device key could not be generated".to_string())?;
        let effects = match self
            .load(dir, features)?
            .enroll(control, credential, latencies, key)
        {
            Ok(effects) => effects,
            Err(refused) => return Ok(Some(refused)),
        };
        if let Err(error) = self.perform(dir, effects) {
            // The identity was not kept: the credential is not sent (`Session::enroll`).
            let undo = self.load(dir, features)?.leave();
            let _ = self.perform(dir, undo);
            return Err(error);
        }
        Ok(None)
    }

    pub(super) fn leave(&mut self, dir: &Path, features: &[&str]) -> Result<(), String> {
        let effects = self.load(dir, features)?.leave();
        self.perform(dir, effects)
    }

    /// Removes the saved state, readable or not: only on the user's explicit word ([`DeviceState::reset`]).
    pub(super) fn reset(&mut self, dir: &Path) -> Result<(), String> {
        DeviceState::new(dir.to_path_buf()).reset()?;
        *self = Self {
            retire: true,
            announced: self.announced,
            generation: self.generation + 1,
            ..Self::default()
        };
        Ok(())
    }

    /// Turns the native protocol switch of `network` in the live session.
    pub(super) fn choose(
        &mut self,
        dir: &Path,
        features: &[&str],
        network: &str,
        on: bool,
    ) -> Result<(), String> {
        let effects = self
            .load(dir, features)?
            .set_native_choice(network, on)
            .map_err(|error| error.to_string())?;
        self.perform(dir, effects)
    }
}

/// The HTTPS client for the device API: certificates and names verified, nothing but HTTPS, no redirect.
pub(crate) fn transport() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TIMEOUT)
        .user_agent(concat!("AnixOpsNet/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "the HTTPS client could not be set up".to_string())
}

/// Sends one request of the session. The reason of a failure is left out: it names the address.
pub(crate) fn send(
    client: &reqwest::blocking::Client,
    request: Request,
) -> Result<Response, Unreachable> {
    let method = reqwest::Method::from_bytes(request.method.as_bytes()).map_err(|_| Unreachable)?;
    let mut builder = client.request(method, &request.url);
    if let Some(token) = &request.bearer {
        builder = builder.bearer_auth(token);
    }
    if let Some(tag) = &request.if_none_match {
        builder = builder.header("If-None-Match", tag);
    }
    if let Some(body) = request.body {
        let kind = request.content_type.unwrap_or("application/json");
        builder = builder.header("Content-Type", kind).body(body);
    }
    let mut response = builder.send().map_err(|_| Unreachable)?;
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    };
    let status = response.status().as_u16();
    let retry_after = header("Retry-After").and_then(|value| value.trim().parse().ok());
    let graph_notice = header(outbound_mesh::control_device::NATIVE_GRAPH_HEADER);
    // The client's timeout holds for each read alone: an answer that trickles in must not hold the driver up.
    let started = Instant::now();
    let mut body = Vec::new();
    let mut chunk = [0u8; 8 * 1024];
    loop {
        let read = response.read(&mut chunk).map_err(|_| Unreachable)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
        if body.len() > MAX_ANSWER || started.elapsed() > TIMEOUT {
            return Err(Unreachable);
        }
    }
    Ok(Response {
        status,
        retry_after,
        graph_notice,
        body,
    })
}

/// The outbounds of an engine that runs for managed networks alone: a profile needs one, and nothing is routed to it.
pub(crate) fn idle_outbounds() -> Map<String, Value> {
    let mut outbounds = Map::new();
    outbounds.insert("mesh-idle".to_string(), json!({ "type": "direct" }));
    outbounds
}

/// `envelope` with its one outbound as a routing section, which the engine needs to carry managed networks on a TUN
/// device; one that has a routing section, or that the engine would refuse, stays as it is.
pub(crate) fn with_routing(envelope: String) -> String {
    let routed = serde_json::from_str::<Value>(&envelope)
        .ok()
        .filter(|profile| profile.get("routing").is_none())
        .and_then(|profile| super::with_outbounds(&profile, &idle_outbounds()))
        .map(|profile| profile.to_string());
    match routed {
        Some(routed)
            if engine_embedded::config::RuntimeConfig::from_json(routed.as_bytes()).is_ok() =>
        {
            routed
        }
        _ => envelope,
    }
}

/// The engine's answer when it did what was asked; else its error code, never the detail.
fn accepted(answer: Result<Value, String>) -> Result<Value, String> {
    let answer = answer.map_err(|_| "the engine did not answer".to_string())?;
    if answer["ok"] == true {
        return Ok(answer);
    }
    let code = answer["error"]["code"].as_str().unwrap_or("other");
    Err(code.to_string())
}

/// The public half of a network key, as the report carries it.
fn public_key(private: &str) -> Option<String> {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    let bytes: [u8; 32] = STANDARD.decode(private).ok()?.try_into().ok()?;
    let pair = outbound_mesh::secure::noise::KeyPair::from_private_ref(&bytes);
    Some(outbound_mesh::config::encode_key(&pair.public()))
}

/// The configured virtual address, when it is written as the report wants it (`address/prefix`).
fn reported_address(row: &Row) -> Option<String> {
    let text = row.config.get("node")?.get("address")?.as_str()?;
    let net = outbound_mesh::IpNet::parse(text)?;
    (format!("{}/{}", net.address(), net.prefix()) == text).then(|| text.to_string())
}

impl Backend {
    /// Restores the saved session before anything starts, so that the first profile, the adapter's controller and the
    /// first decision about the engine know of the managed networks. Reads nothing more than whether the files are
    /// there when this device never enrolled.
    pub(crate) fn with_mesh_device(mut self) -> Self {
        let dir = self.data_dir();
        let loaded = self
            .mesh_device
            .load(&dir, engine_embedded::MESH_CONFIG_FEATURES)
            .map(|_| ());
        if let Err(error) = loaded {
            self.device_log_once(&error);
        }
        self
    }

    /// The engine that takes the managed networks: the proxy's TUN device, else the one for the mesh alone.
    pub(super) fn device_request(&self, request: &Value) -> Option<Result<Value, String>> {
        if self.engine.carries_mesh() {
            Some(self.engine.request(request))
        } else if self.mesh_only.is_running() {
            Some(self.mesh_only.request(request))
        } else {
            None
        }
    }

    fn device_engine_runs(&self) -> bool {
        self.engine.carries_mesh() || self.mesh_only.is_running()
    }

    /// Brings the engine's managed inventory in line with the session. Answers `true` when the platform has to start or
    /// stop the engine first ([`crate::client::Client::mesh_changed`]); it then calls this again.
    pub(crate) fn device_engine(&mut self) -> bool {
        let dir = self.data_dir();
        let loaded = self
            .mesh_device
            .load(&dir, engine_embedded::MESH_CONFIG_FEATURES)
            .map(|_| ());
        if let Err(error) = loaded {
            self.device_log_once(&error);
            return false;
        }
        let wants = self.mesh_device.wants();
        if wants && !self.mesh_device.announced {
            self.mesh_device.announced = true;
            if !self.device_engine_runs() {
                return true;
            }
        }
        if self.device_engine_runs() {
            self.mesh_device.stopped = None;
            self.device_update_engine(&dir);
        } else {
            // The inventory goes with the engine, after the grace period.
            let stopped = *self.mesh_device.stopped.get_or_insert_with(Instant::now);
            if stopped.elapsed() >= GRACE {
                self.mesh_device.retire = false;
            }
            self.mesh_device.epoch = None;
            if self.mesh_device.pending.is_some() {
                let ok = !self.mesh_device.wants();
                self.device_applied(&dir, ok);
            }
            // Refused, or the requests to Control would wait for an engine.
            self.device_native(&dir);
        }
        // Also when the engine did not withdraw them: one that runs for them alone is stopped.
        if !wants && self.mesh_device.announced {
            self.mesh_device.announced = false;
            return true;
        }
        false
    }

    fn device_update_engine(&mut self, dir: &Path) {
        if self.mesh_device.retire {
            match self.device_apply(&[], true) {
                Err(error) if error != "unsupported" => {
                    self.device_log_once(&format!("the networks were not withdrawn: {error}"));
                    // Nothing new on top of them; tried again, and Control is still asked.
                    if self.mesh_device.pending.is_some() {
                        self.device_applied(dir, false);
                    }
                    return;
                }
                // `unsupported`: this engine routes no mesh, so it runs none of them.
                _ => {
                    self.mesh_device.retire = false;
                    self.mesh_device.epoch = None;
                    self.mesh_device.fault = None;
                }
            }
        }
        if self.mesh_device.pending.is_none() && self.mesh_device.wants() {
            // A new engine has none of them: the accepted ones again.
            let epoch = self.device_generation().ok().map(|(epoch, _)| epoch);
            if epoch.is_some() && epoch != self.mesh_device.epoch {
                let session = self.mesh_device.session.as_ref();
                if let Some(Effect::Apply(rows)) = session.and_then(Session::apply_accepted) {
                    self.mesh_device.pending = Some(rows);
                }
                self.mesh_device.epoch = epoch;
            }
        }
        if let Some(rows) = self.mesh_device.pending.clone() {
            let result = self.device_give_rows(dir, rows);
            if let Err(error) = &result {
                self.log(
                    LogLevel::Error,
                    &format!("managed mesh: the engine did not take the networks: {error}"),
                );
                // Not tried again on this engine until Control's next answer.
                if self.mesh_device.epoch.is_none() {
                    self.mesh_device.epoch = self.device_generation().ok().map(|(epoch, _)| epoch);
                }
            }
            self.device_applied(dir, result.is_ok());
        }
        self.device_native(dir);
    }

    /// Rows with this device's keys and instance ID, into the engine.
    fn device_give_rows(&mut self, dir: &Path, rows: Vec<Row>) -> Result<(), String> {
        let control = self
            .mesh_device
            .session
            .as_ref()
            .and_then(|session| session.status().control)
            .ok_or_else(|| "there is no control address".to_string())?;
        let mut state = DeviceState::new(dir.to_path_buf());
        let mut prepared = prepare_rows(&mut state, &control, rows)?;
        let instance = super::instance_id(dir)?;
        for row in &mut prepared {
            let key = state.compat_key(&control, &row.id)?;
            let node = row.config.entry("node").or_insert_with(|| json!({}));
            let node = node
                .as_object_mut()
                .ok_or_else(|| "a network's node section is not an object".to_string())?;
            node.insert("private_key".into(), key.into());
            node.insert("instance_id".into(), instance.clone().into());
        }
        if self.mesh_device.rows.is_empty() && self.mesh_device.epoch.is_none() {
            // Nothing there to replace with nothing.
            return Ok(());
        }
        let epoch = self.device_apply(&prepared, false)?;
        self.mesh_device.epoch = Some(epoch);
        confirm_rows(&mut state, &control, &prepared)
    }

    fn device_generation(&self) -> Result<(String, u64), String> {
        let request = json!({ "cmd": "mesh_managed_generation" });
        let answer = accepted(
            self.device_request(&request)
                .ok_or_else(|| "the engine is not running".to_string())?,
        )?;
        match (answer["epoch"].as_str(), answer["revision"].as_u64()) {
            (Some(epoch), Some(revision)) => Ok((epoch.to_string(), revision)),
            _ => Err("the engine's generation cannot be read".to_string()),
        }
    }

    /// Replaces the managed inventory (`retire`: removes it); answers the epoch it went to.
    fn device_apply(&self, rows: &[Row], retire: bool) -> Result<String, String> {
        let (epoch, revision) = self.device_generation()?;
        let mut id = [0u8; 16];
        getrandom::getrandom(&mut id).map_err(|_| "no random bytes".to_string())?;
        let id: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
        let networks: Vec<Value> = rows
            .iter()
            .map(|row| json!({ "id": row.id, "config": row.config }))
            .collect();
        let request = json!({
            "cmd": "mesh_apply_managed_generation",
            "epoch": epoch,
            "owner": OWNER,
            "expected_revision": revision,
            "request_id": id,
            "retire": retire,
            "networks": networks,
        });
        accepted(
            self.device_request(&request)
                .ok_or_else(|| "the engine is not running".to_string())?,
        )?;
        Ok(epoch)
    }

    fn device_applied(&mut self, dir: &Path, ok: bool) {
        self.mesh_device.pending = None;
        let Some(session) = self.mesh_device.session.as_mut() else {
            return;
        };
        let effects = session.applied(ok);
        if let Err(error) = self.mesh_device.perform(dir, effects) {
            self.device_log_once(&error);
        }
    }

    /// The native protocol commands the session asked for.
    fn device_native(&mut self, dir: &Path) {
        for call in std::mem::take(&mut self.mesh_device.native) {
            let mut request = call.input;
            if let Some(object) = request.as_object_mut() {
                object.insert("cmd".into(), call.command.into());
            }
            let answer = self
                .device_request(&request)
                .map(accepted)
                .and_then(Result::ok)
                .ok_or(EngineRefused);
            self.device_native_answered(dir, call.ticket, answer);
        }
    }

    fn device_native_answered(
        &mut self,
        dir: &Path,
        ticket: Ticket,
        answer: Result<Value, EngineRefused>,
    ) {
        let Some(session) = self.mesh_device.session.as_mut() else {
            return;
        };
        let effects = session.native_engine_answered(ticket, answer, Instant::now());
        if let Err(error) = self.mesh_device.perform(dir, effects) {
            self.device_log_once(&error);
        }
    }

    fn device_log_once(&mut self, error: &str) {
        if self.mesh_device.fault.as_deref() != Some(error) {
            self.mesh_device.fault = Some(error.to_string());
            self.log(LogLevel::Error, &format!("managed mesh: {error}"));
        }
    }

    /// Tells the session what the engine runs, every [`REPORT`].
    pub(crate) fn device_report(&mut self) {
        let recent = self
            .mesh_device
            .reported
            .is_some_and(|at| at.elapsed() < REPORT);
        let Some(session) = &self.mesh_device.session else {
            return;
        };
        let status = session.status();
        let Some(control) = status.control.filter(|_| status.phase == Phase::Enrolled) else {
            return;
        };
        if recent {
            return;
        }
        self.mesh_device.reported = Some(Instant::now());
        let dir = self.data_dir();
        let mut state = DeviceState::new(dir.clone());
        let mut networks = Vec::new();
        for row in &self.mesh_device.rows {
            let name = row.config.get("network").and_then(|n| n.get("name"));
            let answer = name
                .and_then(|name| {
                    self.device_request(&json!({ "cmd": "mesh_status", "network": name }))
                })
                .and_then(Result::ok)
                .unwrap_or(Value::Null);
            let network = &answer["network"];
            let ours = name.is_some_and(|name| network["id"] == *name);
            let running = ours
                && network["engineRunning"] != false
                && matches!(network["state"].as_str(), Some("joined" | "partial"));
            // The key the network was applied with; only its public half leaves.
            let key = state.compat_key(&control, &row.id).ok();
            networks.push(NativeDeviceReportNetwork {
                id: row.id.clone(),
                running,
                address: reported_address(row).filter(|_| running),
                static_key: key.as_deref().and_then(public_key),
                native: ours
                    .then(|| serde_json::from_value(network["native"].clone()).ok())
                    .flatten(),
            });
        }
        let instance = super::instance_id(&dir).ok();
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let Some(session) = self.mesh_device.session.as_mut() else {
            return;
        };
        match session.set_report(instance, networks, Instant::now(), unix) {
            Ok(effects) => {
                if let Err(error) = self.mesh_device.perform(&dir, effects) {
                    self.device_log_once(&error);
                }
            }
            Err(error) => self.device_log_once(&error.to_string()),
        }
    }

    /// The request that is due, with the generation its answer is given back with. Nothing while the engine still has
    /// to be told something.
    pub(crate) fn device_poll(&mut self) -> Option<(u64, Request)> {
        let device = &mut self.mesh_device;
        if device.pending.is_some() || !device.native.is_empty() {
            return None;
        }
        let request = device.session.as_mut()?.poll(Instant::now())?;
        Some((device.generation, request))
    }

    pub(crate) fn device_answered(
        &mut self,
        generation: u64,
        ticket: Ticket,
        answer: Result<Response, Unreachable>,
    ) {
        if generation != self.mesh_device.generation {
            return;
        }
        let dir = self.data_dir();
        let Some(session) = self.mesh_device.session.as_mut() else {
            return;
        };
        let effects = session.answered(ticket, answer, Instant::now());
        if let Err(error) = self.mesh_device.perform(&dir, effects) {
            self.device_log_once(&error);
        }
    }

    /// `mesh_device`: where this device stands with Control, without any credential, token or key.
    pub(crate) fn mesh_device_status(&mut self) -> Result<Value, String> {
        let dir = self.data_dir();
        // The status is taken out first, so that the session is not borrowed while the error is looked at.
        let loaded = self
            .mesh_device
            .load(&dir, engine_embedded::MESH_CONFIG_FEATURES)
            .map(|session| session.status());
        let status = match loaded {
            Ok(status) => status,
            // A saved state that cannot be read: the window says so and offers to start over.
            Err(_) if self.mesh_device.unreadable.is_some() => {
                return Ok(json!({
                    "ok": true,
                    "supported": true,
                    "phase": "unreadable",
                    "failure": null,
                    "link": "pending",
                    "control": null,
                    "deviceId": null,
                    "networks": [],
                    "fault": null,
                }));
            }
            Err(error) => return Err(error),
        };
        let (phase, failure) = phase_words(status.phase);
        Ok(json!({
            "ok": true,
            "supported": status.supported,
            "phase": phase,
            "failure": failure,
            "link": link_word(status.link),
            "control": status.control,
            "deviceId": status.device_id,
            "networks": status.networks,
            "fault": self.mesh_device.fault,
        }))
    }

    pub(crate) fn enroll_mesh_device(
        &mut self,
        control: &str,
        credential: &str,
        latencies: &BTreeMap<String, f64>,
    ) -> Result<Value, String> {
        let dir = self.data_dir();
        let features = engine_embedded::MESH_CONFIG_FEATURES;
        let refused = self
            .mesh_device
            .enroll(&dir, features, control, credential, latencies)?;
        if let Some(refused) = refused {
            return Ok(json!({ "ok": false, "error": { "code": refusal_word(refused) } }));
        }
        self.mesh_device_status()
    }

    pub(crate) fn leave_mesh_device(&mut self) -> Result<Value, String> {
        let dir = self.data_dir();
        self.mesh_device
            .leave(&dir, engine_embedded::MESH_CONFIG_FEATURES)?;
        self.mesh_device_status()
    }

    pub(crate) fn reset_mesh_device(&mut self) -> Result<Value, String> {
        let dir = self.data_dir();
        self.mesh_device.reset(&dir)?;
        self.mesh_device_status()
    }
}

/// `mesh.managed.error.<code>` words these.
fn refusal_word(refused: Refusal) -> &'static str {
    match refused {
        Refusal::ControlUrl => "control_url",
        Refusal::Credential => "credential",
        Refusal::Enrolled => "enrolled",
        Refusal::Unsupported => "unsupported",
        _ => "other",
    }
}

fn phase_words(phase: Phase) -> (&'static str, Option<&'static str>) {
    match phase {
        Phase::Idle => ("idle", None),
        Phase::Enrolling => ("enrolling", None),
        Phase::Enrolled => ("enrolled", None),
        Phase::Revoked => ("revoked", None),
        Phase::EnrollFailed(failure) => (
            "enroll_failed",
            Some(match failure {
                EnrollFailure::Credential => "credential",
                EnrollFailure::Conflict => "conflict",
                EnrollFailure::Refused => "refused",
                EnrollFailure::InvalidAnswer => "invalid_answer",
                EnrollFailure::Unreachable => "unreachable",
            }),
        ),
    }
}

fn link_word(link: Link) -> &'static str {
    match link {
        Link::Pending => "pending",
        Link::Ok => "ok",
        Link::Offline => "offline",
        Link::RateLimited => "rate_limited",
        Link::Held => "held",
        Link::Unexpected => "unexpected",
        Link::Invalid => "invalid",
        Link::ApplyFailed => "apply_failed",
    }
}

#[cfg(test)]
#[path = "tests/device.rs"]
mod tests;
