//! A client as a managed mesh device (a device without an Agent): it enrolls with a one-time credential, reads its
//! networks every minute with the device token, reports its status and leaves. The HTTPS contract and its checks are
//! the kernel's (`outbound_mesh::control_device`), so the client accepts exactly what the standalone node accepts.
//!
//! [`Session`] does no I/O and reads no clock. The host:
//!
//! 1. restores it from the saved bytes ([`Session::restore`]) and performs the effects;
//! 2. asks [`Session::poll`] for the request that is due, sends it and hands the answer to [`Session::answered`];
//! 3. performs every returned [`Effect`] in order, before the next poll. A failed [`Effect::Withdraw`] does not stop the
//!    save after it, or a device that left would join again; when the save of [`Session::enroll`] fails, the host calls
//!    [`Session::leave`] instead of sending the credential;
//! 4. tells [`Session::set_report`] what its engine runs.
//!
//! The native mesh protocol adds two effects, [`Effect::Native`] (an engine command, answered with
//! [`Session::native_engine_answered`]) and [`Effect::ReplaceKeys`], and the switch [`Session::set_native_choice`].
//!
//! Leaving is local: Control has no call for a device to remove itself, so its record stays until an administrator
//! removes it.

mod native;
mod saved;
mod types;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use outbound_mesh::config::encode_key;
use outbound_mesh::control_device::{
    enroll_request, enroll_token, kernel_config, native_report_body, parse_config, parse_enrolled,
    valid_region_code, Config, NativeDeviceReport, NativeDeviceReportFeature, Reply, ReplySections,
    Sections, CONFIG, ENROLL, NATIVE_PROTOCOL_FEATURE, REPORT,
};
pub use outbound_mesh::control_device::{NativeDeviceReportNetwork, NativeStatus, MAX_ANSWER};

use saved::Identity;
use types::Call;
pub use types::{
    Effect, EngineRefused, EnrollFailure, Error, Link, NativeCall, Phase, Request, Response, Row,
    Secret, Status, Ticket, Unreachable,
};

/// Between two configuration reads, and between two reports (contract §4 item 3).
pub const INTERVAL: Duration = Duration::from_secs(60);
/// The longest wait after failures or a `Retry-After`.
pub const MAX_WAIT: Duration = Duration::from_secs(600);
/// Control accepts the same credential and device key again this long, for an answer that was lost.
pub const ENROLL_RETRY_WINDOW: Duration = Duration::from_secs(600);
/// The highest latency Control accepts, in milliseconds.
const MAX_LATENCY_MS: f64 = 600_000.0;
/// A report on a change comes at most this often.
const CHANGE_INTERVAL: Duration = Duration::from_secs(10);

/// The kernel capabilities this client asks Control for. Region measurement and region change requests are not
/// implemented here, so they are never negotiated and Control leaves their fields out.
const FEATURES: [&str; 6] = [
    "mesh_native_keys",
    "mesh_address_allocations",
    "mesh_region_info",
    "mesh_dns",
    "mesh_resolver_address",
    NATIVE_PROTOCOL_FEATURE,
];
const REQUIRED: &str = "mesh_native_keys";

/// When one kind of request is next due.
#[derive(Default)]
struct Schedule {
    /// `None`: now.
    next: Option<Instant>,
    failures: u32,
    in_flight: bool,
    sent: Option<Instant>,
}

impl Schedule {
    fn due(&self, now: Instant) -> bool {
        !self.in_flight && self.next.is_none_or(|next| now >= next)
    }

    fn succeeded(&mut self, now: Instant) {
        self.failures = 0;
        self.next = Some(now + INTERVAL);
    }

    /// 60, 120, 240, 480 seconds, then ten minutes; a `Retry-After` can only lengthen the wait, up to ten minutes.
    fn failed(&mut self, now: Instant, retry_after: Option<u64>) {
        self.failures = self.failures.saturating_add(1);
        let shift = self.failures.saturating_sub(1).min(4);
        let wait = INTERVAL.saturating_mul(1 << shift);
        let asked = Duration::from_secs(retry_after.unwrap_or(0));
        self.next = Some(now + wait.max(asked).min(MAX_WAIT));
    }
}

/// An enrollment waiting for its answer. The credential is kept in memory only.
struct Enrollment {
    identity: Identity,
    body: Vec<u8>,
    first_sent: Option<Instant>,
}

/// The device's whole state. See the crate documentation for how to drive it.
pub struct Session {
    features: Vec<String>,
    identity: Option<Identity>,
    enrollment: Option<Enrollment>,
    failure: Option<EnrollFailure>,
    /// A configuration handed to the engine and not yet confirmed.
    offered: Option<Config>,
    /// The engine refused the last networks: offer the next ones even if they are the accepted ones.
    reapply: bool,
    link: Link,
    report: Option<NativeDeviceReport>,
    /// The report changed while the earlier one was on its way.
    report_changed: bool,
    config_schedule: Schedule,
    report_schedule: Schedule,
    enroll_schedule: Schedule,
    native: native::Flows,
    /// Changes with every enrollment, revocation and leaving.
    epoch: u64,
}

impl Session {
    /// A device that was never enrolled. `runtime_features` is the engine's `capabilities.mesh_features`.
    pub fn new(runtime_features: &[&str]) -> Self {
        let features = FEATURES
            .iter()
            .filter(|name| runtime_features.contains(name))
            .map(|name| (*name).to_owned())
            .collect();
        Self {
            features,
            identity: None,
            enrollment: None,
            failure: None,
            offered: None,
            reapply: false,
            link: Link::Pending,
            report: None,
            report_changed: false,
            config_schedule: Schedule::default(),
            report_schedule: Schedule::default(),
            enroll_schedule: Schedule::default(),
            native: native::Flows::default(),
            epoch: 0,
        }
    }

    /// The session of the bytes of the last [`Effect::Save`], with the effects that bring the engine back to the
    /// accepted networks. Bytes that cannot be read are an error: the host keeps them and shows it. Only networks that
    /// this version cannot read are dropped; the next read brings them again.
    pub fn restore(runtime_features: &[&str], bytes: &[u8]) -> Result<(Self, Vec<Effect>), Error> {
        let mut session = Self::new(runtime_features);
        // A file written while the engine had region information may hold it.
        session.identity = Some(saved::decode(
            bytes,
            ReplySections::from_features(&["mesh_region_info", NATIVE_PROTOCOL_FEATURE]),
        )?);
        let effects = session.apply_accepted().into_iter().collect();
        Ok((session, effects))
    }

    /// The accepted networks again, for an engine that was started anew; tell [`Session::applied`] as for any other.
    pub fn apply_accepted(&self) -> Option<Effect> {
        let identity = self.identity.as_ref()?;
        identity.token.as_ref()?;
        let config = identity.config.as_ref().filter(|_| self.supported())?;
        self.rows(config).map(Effect::Apply)
    }

    /// Enrolls with `credential` at `control`. `new_key` is 32 fresh random bytes, used only when this device has no
    /// identity at that Control yet. `latencies` are milliseconds by region code, for a credential without a region;
    /// leave a region that did not answer out.
    /// The returned effects keep the identity before the credential is first sent.
    pub fn enroll(
        &mut self,
        control: &str,
        credential: &str,
        latencies: &BTreeMap<String, f64>,
        new_key: [u8; 32],
    ) -> Result<Vec<Effect>, Error> {
        if !self.supported() {
            return Err(Error::Unsupported);
        }
        let control = control_origin(control)?;
        let credential = enroll_token(credential).map_err(|_| Error::Credential)?;
        // JSON has no NaN or infinity: they would reach Control as null, which it reads as 0, the best latency.
        let measured = latencies.iter().all(|(code, milliseconds)| {
            valid_region_code(code) && (0.0..=MAX_LATENCY_MS).contains(milliseconds)
        });
        if !measured {
            return Err(Error::Latencies);
        }
        let identity = match &self.identity {
            Some(known) if known.token.is_some() => return Err(Error::Enrolled),
            Some(known) => known.at(control, &new_key),
            None => Identity {
                control,
                device_key: encode_key(&new_key),
                ..Identity::default()
            },
        };
        let body = enroll_request(&credential, &identity.device_key, latencies, &self.names())
            .map_err(|_| Error::Latencies)?;
        let effects = vec![save(&identity)];
        self.identity = Some(identity.clone());
        self.enrollment = Some(Enrollment {
            identity,
            body: serde_json::to_vec(&body).unwrap_or_default(),
            first_sent: None,
        });
        self.failure = None;
        self.restart();
        Ok(effects)
    }

    /// Leaves the network: the token and the networks are dropped, the identity stays. Also cancels a pending
    /// enrollment and clears a failed one.
    pub fn leave(&mut self) -> Vec<Effect> {
        self.enrollment = None;
        self.failure = None;
        self.restart();
        let Some(identity) = &mut self.identity else {
            return Vec::new();
        };
        identity.token = None;
        identity.device_id = None;
        identity.config = None;
        identity.revoked = false;
        vec![Effect::Withdraw, save(identity)]
    }

    /// The request that is due at `now`, if any. Call until it answers `None`.
    pub fn poll(&mut self, now: Instant) -> Option<Request> {
        if !self.supported() {
            return None;
        }
        if self.enrollment.is_some() {
            return self.poll_enrollment(now);
        }
        let identity = self.identity.as_ref()?;
        let token = identity.token.clone()?;
        let control = identity.control.clone();
        if self.offered.is_none() && self.config_schedule.due(now) {
            self.config_schedule.in_flight = true;
            let query = self.features.join(",");
            let url = format!("{control}{}?features={query}", CONFIG.path);
            return Some(self.request(Call::Config, CONFIG.method, url, Some(token), None));
        }
        // Nothing is reported before a configuration is accepted.
        let report = self.report.as_ref().filter(|_| identity.config.is_some());
        let Some(report) = report.filter(|_| self.report_schedule.due(now)) else {
            return self.native_poll(now);
        };
        let body = serde_json::to_vec(&native_report_body(report).ok()?).ok()?;
        self.report_schedule.in_flight = true;
        self.report_schedule.sent = Some(now);
        let url = format!("{control}{}", REPORT.path);
        Some(self.request(Call::Report, REPORT.method, url, Some(token), Some(body)))
    }

    /// The answer to a request of [`Session::poll`].
    pub fn answered(
        &mut self,
        ticket: Ticket,
        answer: Result<Response, Unreachable>,
        now: Instant,
    ) -> Vec<Effect> {
        if ticket.epoch != self.epoch {
            return Vec::new();
        }
        match ticket.call {
            Call::Enroll => self.enrolled(answer, now),
            Call::Config => self.configured(answer, now),
            Call::Report => self.reported(answer, now),
            Call::Native(slot, step) => self.native_answered(slot, step, answer, now),
        }
    }

    /// Whether the engine took the networks of the last [`Effect::Apply`]. A configuration is kept only when it did.
    pub fn applied(&mut self, ok: bool) -> Vec<Effect> {
        let offered = self.offered.take();
        self.reapply = !ok;
        if !ok {
            self.link = Link::ApplyFailed;
            return Vec::new();
        }
        let mut effects = Vec::new();
        if let (Some(config), Some(identity)) = (offered, &mut self.identity) {
            // Control renews the address evidence of a network every minute, and it is not part of the saved state.
            let before = saved::encode(identity);
            identity.config = Some(config);
            if saved::encode(identity) != before {
                effects.push(save(identity));
            }
        }
        effects.extend(self.native_applied());
        effects
    }

    /// What the engine runs now: the instance id and, per accepted network, its state, public key and native status.
    /// A change is reported early. Only these typed fields leave the device. `unix` is the wall clock in seconds, by
    /// which certificates are renewed; call this at least every minute, also when nothing changed.
    pub fn set_report(
        &mut self,
        instance_id: Option<String>,
        mut networks: Vec<NativeDeviceReportNetwork>,
        now: Instant,
        unix: u64,
    ) -> Result<Vec<Effect>, Error> {
        let effects = self.observe(&mut networks, now, unix);
        let report = NativeDeviceReport {
            instance_id,
            features: self.report_features(),
            networks,
        };
        let body = native_report_body(&report).map_err(|_| Error::Report)?;
        let changed = self
            .report
            .as_ref()
            .and_then(|old| native_report_body(old).ok())
            .is_none_or(|old| old != body);
        self.report = Some(report);
        let schedule = &mut self.report_schedule;
        if changed && schedule.in_flight {
            self.report_changed = true;
        } else if changed && schedule.failures == 0 {
            schedule.next = schedule.sent.map(|sent| sent + CHANGE_INTERVAL);
        }
        Ok(effects)
    }

    /// Takes the native statuses for renewal, names refused requests in them and adds the networks this device left.
    fn observe(
        &mut self,
        networks: &mut Vec<NativeDeviceReportNetwork>,
        now: Instant,
        unix: u64,
    ) -> Vec<Effect> {
        if !self.native_supported() {
            return Vec::new();
        }
        let statuses = networks
            .iter()
            .filter_map(|network| Some((network.id.clone(), network.native.clone()?)))
            .collect();
        let effects = self.native_observed(statuses, now, unix);
        for network in networks.iter_mut() {
            network.native = network
                .native
                .take()
                .map(|status| self.native_reported(&network.id, status));
        }
        for (id, status) in self.native_left() {
            networks.retain(|network| network.id != id);
            networks.push(NativeDeviceReportNetwork {
                id,
                running: false,
                address: None,
                static_key: None,
                native: Some(status),
            });
        }
        effects
    }

    fn report_features(&self) -> Vec<NativeDeviceReportFeature> {
        use NativeDeviceReportFeature as Feature;
        let mut features = vec![Feature::Mesh];
        for name in &self.features {
            match name.as_str() {
                "mesh_native_keys" => features.push(Feature::MeshNativeKeys),
                "mesh_address_allocations" => features.push(Feature::MeshAddressAllocations),
                "mesh_region_info" => features.push(Feature::MeshRegionInfo),
                NATIVE_PROTOCOL_FEATURE => features.push(Feature::MeshNativeProtocolV1),
                _ => {}
            }
        }
        features
    }

    pub fn status(&self) -> Status {
        let identity = self.identity.as_ref();
        let phase = if self.enrollment.is_some() {
            Phase::Enrolling
        } else if let Some(failure) = self.failure {
            Phase::EnrollFailed(failure)
        } else {
            match identity {
                Some(identity) if identity.revoked => Phase::Revoked,
                Some(identity) if identity.token.is_some() => Phase::Enrolled,
                _ => Phase::Idle,
            }
        };
        Status {
            supported: self.supported(),
            phase,
            link: self.link,
            control: identity.map(|identity| identity.control.clone()),
            device_id: identity.and_then(|identity| identity.device_id),
            networks: identity
                .and_then(|identity| identity.config.as_ref())
                .map(|config| config.networks.iter().map(|n| n.id.clone()).collect())
                .unwrap_or_default(),
        }
    }

    fn supported(&self) -> bool {
        self.features.iter().any(|name| name == REQUIRED)
    }

    fn names(&self) -> Vec<&str> {
        self.features.iter().map(String::as_str).collect()
    }

    /// Earlier requests no longer count, and everything is due again.
    fn restart(&mut self) {
        self.epoch += 1;
        self.offered = None;
        self.reapply = false;
        self.link = Link::Pending;
        self.report = None;
        self.report_changed = false;
        self.config_schedule = Schedule::default();
        self.report_schedule = Schedule::default();
        self.enroll_schedule = Schedule::default();
        self.native = native::Flows::default();
    }

    fn request(
        &self,
        call: Call,
        method: &'static str,
        url: String,
        bearer: Option<String>,
        body: Option<Vec<u8>>,
    ) -> Request {
        Request {
            ticket: Ticket {
                epoch: self.epoch,
                call,
            },
            method,
            url,
            bearer,
            body,
            content_type: None,
            if_none_match: None,
        }
    }

    fn poll_enrollment(&mut self, now: Instant) -> Option<Request> {
        if !self.enroll_schedule.due(now) {
            return None;
        }
        let pending = self.enrollment.as_mut()?;
        let first = *pending.first_sent.get_or_insert(now);
        if now.duration_since(first) >= ENROLL_RETRY_WINDOW {
            self.enrollment = None;
            self.failure = Some(EnrollFailure::Unreachable);
            return None;
        }
        let url = format!("{}{}", pending.identity.control, ENROLL.path);
        let body = pending.body.clone();
        self.enroll_schedule.in_flight = true;
        Some(self.request(Call::Enroll, ENROLL.method, url, None, Some(body)))
    }

    fn enrolled(&mut self, answer: Result<Response, Unreachable>, now: Instant) -> Vec<Effect> {
        self.enroll_schedule.in_flight = false;
        let response = match answer {
            Ok(response) => response,
            Err(Unreachable) => {
                self.enroll_schedule.failed(now, None);
                return Vec::new();
            }
        };
        let failure = match ENROLL.reply(response.status) {
            Reply::Success => {
                let sections = ReplySections::from_features(&self.names());
                match parse_enrolled(&response.body, sections) {
                    Ok(enrolled) => return self.accept_enrollment(enrolled, now),
                    Err(_) => EnrollFailure::InvalidAnswer,
                }
            }
            _ if response.status == 401 => EnrollFailure::Credential,
            _ if response.status == 409 => EnrollFailure::Conflict,
            _ if response.status == 429 || response.status >= 500 => {
                self.enroll_schedule.failed(now, response.retry_after);
                return Vec::new();
            }
            _ => EnrollFailure::Refused,
        };
        self.enrollment = None;
        self.failure = Some(failure);
        Vec::new()
    }

    fn accept_enrollment(
        &mut self,
        enrolled: outbound_mesh::control_device::Enrolled,
        now: Instant,
    ) -> Vec<Effect> {
        let Some(pending) = self.enrollment.take() else {
            return Vec::new();
        };
        let mut identity = pending.identity;
        identity.device_id = Some(enrolled.device_id);
        identity.token = Some(enrolled.device_token);
        identity.revoked = false;
        for member in identity.native.values_mut() {
            member.enrolled_anew();
        }
        // The credential is used up: the token is kept before the engine is asked.
        let mut effects = vec![save(&identity)];
        self.identity = Some(identity);
        self.restart();
        self.config_schedule.succeeded(now);
        self.link = Link::Ok;
        // A device enrolled with a credential starts with new native keys (contract §7.6).
        if self.native_supported() {
            effects.push(Effect::ReplaceKeys(None));
        }
        effects.extend(self.offer(enrolled.config));
        effects
    }

    fn configured(&mut self, answer: Result<Response, Unreachable>, now: Instant) -> Vec<Effect> {
        self.config_schedule.in_flight = false;
        let Ok(response) = answer else {
            self.link = Link::Offline;
            self.config_schedule.failed(now, None);
            return Vec::new();
        };
        match CONFIG.reply(response.status) {
            Reply::Success => {}
            Reply::CredentialRefused => return self.revoked(),
            _ => {
                self.link = match response.status {
                    429 => Link::RateLimited,
                    503 => Link::Held,
                    _ => Link::Unexpected,
                };
                self.config_schedule.failed(now, response.retry_after);
                return Vec::new();
            }
        }
        self.config_schedule.succeeded(now);
        let sections = ReplySections::from_features(&self.names());
        match parse_config(&response.body, sections) {
            Ok(config) => {
                self.link = Link::Ok;
                self.native_notice(response.graph_notice.as_deref());
                self.offer(config).into_iter().collect()
            }
            Err(_) => {
                self.link = Link::Invalid;
                Vec::new()
            }
        }
    }

    fn reported(&mut self, answer: Result<Response, Unreachable>, now: Instant) -> Vec<Effect> {
        self.report_schedule.in_flight = false;
        let changed = std::mem::take(&mut self.report_changed);
        match answer {
            Ok(response) if REPORT.reply(response.status) == Reply::Success => {
                self.report_schedule.succeeded(now);
                if changed {
                    self.report_schedule.next = Some(now + CHANGE_INTERVAL);
                }
            }
            Ok(response) if REPORT.reply(response.status) == Reply::CredentialRefused => {
                return self.revoked();
            }
            Ok(response) => self.report_schedule.failed(now, response.retry_after),
            Err(Unreachable) => self.report_schedule.failed(now, None),
        }
        Vec::new()
    }

    /// 401: the networks go, the token with them; the identity stays for a credential issued for this device.
    fn revoked(&mut self) -> Vec<Effect> {
        self.restart();
        let Some(identity) = &mut self.identity else {
            return Vec::new();
        };
        identity.token = None;
        identity.config = None;
        identity.revoked = true;
        vec![Effect::Withdraw, save(identity)]
    }

    /// Hands a configuration to the engine, unless it is the accepted one.
    fn offer(&mut self, config: Config) -> Option<Effect> {
        let accepted = self.identity.as_ref()?.config.as_ref();
        if accepted == Some(&config) && !self.reapply {
            return None;
        }
        let Some(rows) = self.rows(&config) else {
            self.link = Link::Invalid;
            return None;
        };
        self.offered = Some(config);
        Some(Effect::Apply(rows))
    }

    /// The rows the engine gets: [`Session::kernel_rows`] after the user's native switches.
    fn rows(&self, config: &Config) -> Option<Vec<Row>> {
        let rows = self.kernel_rows(config)?.into_iter();
        Some(rows.filter_map(|row| self.native_row(row)).collect())
    }

    fn kernel_rows(&self, config: &Config) -> Option<Vec<Row>> {
        let sections = Sections::from_features(&self.names());
        config
            .networks
            .iter()
            .map(|network| {
                let config = kernel_config(network, sections).ok()?;
                Some(Row {
                    id: network.id.clone(),
                    config,
                })
            })
            .collect()
    }
}

fn save(identity: &Identity) -> Effect {
    Effect::Save(Secret(saved::encode(identity)))
}

/// `https://host[:port]` and nothing else; a trailing `/` is dropped.
pub fn control_origin(text: &str) -> Result<String, Error> {
    let url = url::Url::parse(text.trim()).map_err(|_| Error::ControlUrl)?;
    let plain = url.scheme() == "https"
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    if !plain {
        return Err(Error::ControlUrl);
    }
    Ok(url.origin().ascii_serialization())
}
