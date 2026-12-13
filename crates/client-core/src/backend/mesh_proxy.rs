//! 本地代理的组网能力与候选设置。宿主负责应用设置，共享层只处理当前实例的应答。

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::{Arc, Weak};
use std::time::Instant;

use serde::Deserialize;
use serde_json::{json, Value};

use super::{mesh, mesh_dns, mesh_only, Backend};

mod replay;
pub(super) use replay::departure_completed;
pub use replay::ReplayCleanup;

#[cfg(test)]
mod replay_tests;

pub(super) fn unsupported() -> Value {
    json!({"ok":false,"error":{"code":"unsupported"}})
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Idle,
    Starting,
    Ready,
    Failed,
}

#[derive(Deserialize)]
struct Adapter {
    state: State,
    error_code: Option<String>,
}

#[derive(Deserialize)]
pub struct Capabilities {
    mesh: bool,
    mesh_features: Vec<String>,
    mesh_commands: Vec<String>,
    mesh_local_proxy: bool,
    mesh_local_proxy_features: Vec<String>,
    mesh_adapter: Adapter,
}

pub(super) fn membership_command(command: Option<&str>) -> bool {
    matches!(
        command,
        Some("mesh_join" | "mesh_join_credential" | "mesh_leave")
    )
}

fn accepted(reply: &Value) -> bool {
    reply.is_object()
        && reply["error"].is_null()
        && reply.get("ok").is_none_or(|ok| ok.as_bool() == Some(true))
}

pub(super) fn succeeded(reply: &Value) -> bool {
    reply["ok"] == true && accepted(reply)
}

fn live_status(status: &Value) -> bool {
    let network = &status["network"];
    let enabled = |value: Option<&Value>| value.is_none_or(|v| v.as_bool() == Some(true));
    let id = network["id"].as_str().unwrap_or_default();
    accepted(status)
        && enabled(status.get("available"))
        && enabled(network.get("engineRunning"))
        && !id.trim().is_empty()
        && matches!(
            network["state"].as_str(),
            Some("joined" | "joining" | "partial" | "not_joined" | "failed")
        )
}

impl Capabilities {
    /// 旧应答、拒绝或相互矛盾的字段均不能授权组网操作。
    pub fn parse(reply: &Value) -> Option<Self> {
        let adapter = &reply["capabilities"]["mesh_adapter"];
        if !accepted(reply) || !adapter["state"].is_string() {
            return None;
        }
        let caps: Self = serde_json::from_value(reply.get("capabilities")?.clone()).ok()?;
        let valid_error = match caps.state() {
            State::Failed => client_view::mesh_adapter::reason(&adapter["error_code"]) != "other",
            _ => adapter.get("error_code").is_none(),
        };
        if !caps.mesh_local_proxy
            || caps.mesh != (caps.state() == State::Ready)
            || (caps.mesh && !(caps.allows("mesh_status") && caps.allows("mesh_leave")))
            || (!caps.mesh && (!caps.mesh_commands.is_empty() || !caps.mesh_features.is_empty()))
            || !valid_error
        {
            return None;
        }
        Some(caps)
    }

    pub fn state(&self) -> State {
        self.mesh_adapter.state
    }

    /// 首次暂存只使用已知配置节。调用方还须确认当前用户实例的授权及加入意图。
    pub fn can_stage(&self, required: &[&str]) -> bool {
        let features = &self.mesh_local_proxy_features;
        required.iter().all(|&feature| {
            feature == "mesh_region_info" && features.iter().any(|name| name == feature)
        })
    }

    pub fn allows(&self, command: &str) -> bool {
        self.mesh && self.mesh_commands.iter().any(|name| name == command)
    }

    /// 发送前以实际命令名核对当前实例的声明，包括保存流程生成的附带命令。
    pub(super) fn dispatch(
        &self,
        request: &Value,
        send: impl FnOnce(&Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        match request["cmd"].as_str() {
            Some(command) if self.allows(command) => {
                let reply = send(request)?;
                if command == "mesh_leave" && reply["ok"] == true && !accepted(&reply) {
                    return Ok(unsupported());
                }
                Ok(reply)
            }
            _ => Ok(unsupported()),
        }
    }

    fn snapshot(&self) -> Value {
        match self.state() {
            State::Idle => json!({"state":"idle"}),
            State::Starting => json!({"state":"starting"}),
            State::Ready => json!({"state":"ready"}),
            State::Failed => {
                let code = json!(self.mesh_adapter.error_code);
                json!({"state":"failed","errorCode":client_view::mesh_adapter::reason(&code)})
            }
        }
    }

    fn pending_status(&self, saved: &[mesh::SavedNetwork]) -> Value {
        let mut status = mesh::offline_status(saved);
        if saved.iter().any(|network| network.joined) {
            status["meshAdapter"] = self.snapshot();
        }
        status
    }

    fn attach_live(&self, mut status: Value) -> Value {
        if let Some(object) = status.as_object_mut() {
            object.remove("meshAdapter");
        }
        if live_status(&status) {
            status["meshAdapter"] = self.snapshot();
        }
        status
    }

    fn live_capabilities(&self, status: &Value) -> Option<Value> {
        if !self.mesh || !mesh::V04_ENABLED || !live_status(status) {
            return None;
        }
        // 申请与撤回共用功能标志，但同一份状态快照只会提供其中一个操作。
        let pending = status["self"]["regionRequest"]["state"] == "pending";
        let withdraw = self.allows("mesh_withdraw_region_request");
        let requests = if pending {
            withdraw
        } else {
            self.allows("mesh_request_region")
        };
        let features: Vec<_> = self
            .mesh_features
            .iter()
            .filter(|feature| match feature.as_str() {
                "mesh_region_requests" => requests,
                "mesh_region_request_state" => withdraw,
                _ => true,
            })
            .collect();
        Some(json!({"capabilities":{
            "mesh":true, "mesh_commands":self.mesh_commands, "mesh_features":features
        }}))
    }
}

/// 每次启动均重新读取持久化意图。仅在本代次保存网络名，配置以磁盘为准。
#[derive(Default)]
enum Intent {
    #[default]
    Restore,
    Staged(String),
    Settled,
}

#[derive(Default)]
pub(super) struct Generation {
    id: Arc<()>,
    host_participates: bool,
    pending: BTreeMap<String, Pending>,
    intent: Intent,
    leaving: BTreeSet<String>,
    cleanup: Option<Arc<ReplayCleanup>>,
    switch_target: Option<String>,
    retry: mesh_only::StartRetry,
}

impl Generation {
    pub(super) fn restart(&mut self) {
        *self = Self {
            host_participates: self.host_participates,
            leaving: std::mem::take(&mut self.leaving),
            cleanup: self.cleanup.take(),
            switch_target: self.switch_target.take(),
            ..Self::default()
        };
    }

    pub(super) fn host_participates(&self) -> bool {
        self.host_participates
    }

    pub(super) fn unsent(&self, name: &str) -> bool {
        self.switch_target.as_deref() == Some(name)
    }

    pub(super) fn defer_leave(&mut self, name: &str) {
        self.leaving.insert(name.to_owned());
    }

    pub(super) fn forget_departure(&mut self, name: &str) {
        self.leaving.remove(name);
    }

    pub(super) fn mark_join_sent(&mut self) {
        self.switch_target = None;
    }

    pub(super) fn mark_join_unsent(&mut self, name: &str) {
        self.switch_target = Some(name.to_owned());
    }

    /// 保留各网络的待退出意图，未发送激活命令的中间目标无需退出。
    pub(super) fn select(&mut self, name: &str, stage: bool, leaving: BTreeSet<String>) {
        let reselected = self.leaving.remove(name);
        if stage {
            for old in &leaving {
                if old != name && !self.unsent(old) {
                    self.defer_leave(old);
                }
            }
        }
        if reselected {
            self.switch_target = None;
        } else if stage && !leaving.is_empty() {
            self.mark_join_unsent(name);
        } else if !stage || !self.unsent(name) {
            self.switch_target = None;
        }
        self.pending.clear();
        self.retry.reset();
        self.intent = if stage {
            Intent::Staged(name.to_owned())
        } else {
            Intent::Settled
        };
    }

    pub(super) fn forget(&mut self, name: &str) {
        self.pending.remove(name);
        if self.unsent(name) {
            self.switch_target = None;
        }
        if matches!(&self.intent, Intent::Staged(id) if id == name) {
            self.intent = Intent::Settled;
            self.retry.reset();
        }
    }

    fn pending(&mut self, name: &str) -> &mut Pending {
        let entry = self.pending.entry(name.to_owned());
        entry.or_insert_with(|| Pending {
            generation: Arc::downgrade(&self.id),
            preparation: None,
            current: None,
            confirmed: None,
            config: None,
            retry: mesh_only::StartRetry::default(),
        })
    }
}

impl Backend {
    /// 宿主接通候选设置及确认回调后注册。同一宿主的运行时重启保留注册状态。
    pub fn enable_mesh_proxy_host(&mut self) {
        let generation = &mut self.engine.mesh_proxy;
        if !generation.host_participates {
            generation.host_participates = true;
            generation.intent = Intent::Restore;
        }
    }

    /// 宿主启动和确认候选时使用同一份按网络保存的状态。
    pub fn pending_mesh_join(&mut self, name: &str) -> &mut Pending {
        self.engine.mesh_proxy.pending(name)
    }

    /// 宿主从这里取得首次暂存所需的配置。仅供当前已授权的组合实例在进程内使用。
    pub fn staged_mesh_join(&mut self) -> Result<Option<StagedJoin>, String> {
        if self.mesh_proxy_capabilities().is_none() {
            return Ok(None);
        }
        self.prepare_staged_join()
    }

    pub(super) fn prepare_staged_join(&mut self) -> Result<Option<StagedJoin>, String> {
        let Some(network) = self.load_staged_join()? else {
            return Ok(None);
        };
        let pending = self.pending_mesh_join(&network.name);
        if pending.current.is_some() || pending.confirmed.is_some() {
            return Ok(None);
        }
        let token = pending.preparation.insert(Arc::new(()));
        Ok(Some(StagedJoin {
            network,
            token: Arc::downgrade(token),
        }))
    }

    fn load_staged_join(&mut self) -> Result<Option<mesh::SavedNetwork>, String> {
        if !self.engine.mesh_proxy.host_participates()
            || !self.engine.is_running()
            || self.engine.carries_mesh()
        {
            return Ok(None);
        }
        let generation = &mut self.engine.mesh_proxy;
        if matches!(generation.intent, Intent::Settled) {
            return Ok(None);
        }
        let saved = mesh::load(self.store.dir())?.into_iter().find(|n| n.joined);
        let Some(network) = saved else {
            generation.intent = Intent::Settled;
            generation.pending.clear();
            generation.switch_target = None;
            return Ok(None);
        };
        if !matches!(&generation.intent, Intent::Staged(id) if id == &network.name) {
            generation.select(&network.name, true, BTreeSet::new());
        }
        // 同名网络也可能在暂存后被修改。新配置必须重新确认，不能复用旧回执。
        let pending = generation.pending(&network.name);
        if pending.config.as_ref().is_none_or(|c| c.network != network) {
            pending.cancel();
            pending.config = Some(Arc::new(Snapshot {
                dir: self.store.dir().to_owned(),
                network: network.clone(),
            }));
        }
        Ok(Some(network))
    }

    /// 仅向当前代理查询，切换实例后不能复用上一次的能力。
    pub fn mesh_proxy_capabilities(&self) -> Option<Capabilities> {
        self.query_mesh_proxy_capabilities(|request| {
            if !mesh::supported() {
                return None;
            }
            self.engine.request(request).ok()
        })
    }

    fn query_mesh_proxy_capabilities(
        &self,
        query: impl FnOnce(&Value) -> Option<Value>,
    ) -> Option<Capabilities> {
        if !self.engine.mesh_proxy.host_participates()
            || !self.engine.is_running()
            || self.engine.carries_mesh()
        {
            return None;
        }
        let request = json!({"cmd":"capabilities","include_mesh_adapter":true});
        Capabilities::parse(&query(&request)?)
    }

    pub(super) fn proxy_mesh_status(
        &self,
        caps: &Capabilities,
        request: &Value,
    ) -> Result<Value, String> {
        if caps.state() != State::Ready {
            let mut saved = mesh::load(self.store.dir())?;
            if let Some(id) = request.get("network").and_then(Value::as_str) {
                saved.retain(|network| network.name == id);
            }
            return Ok(caps.pending_status(&saved));
        }
        let status = caps.dispatch(request, |request| self.engine.control(request))?;
        Ok(caps.attach_live(status))
    }

    pub(super) fn proxy_mesh_page(
        &self,
        caps: &Capabilities,
        request: &Value,
    ) -> Result<mesh::StatusWithCapabilities, String> {
        let mut status = self.proxy_mesh_status(caps, request)?;
        let capabilities = caps.live_capabilities(&status);
        mesh::mark_saved(self.store.dir(), &mut status);
        self.with_mesh_refusals(&mut status);
        if !self.engine.is_running() {
            return Err("the engine is not running".to_string());
        }
        Ok(mesh::StatusWithCapabilities {
            status,
            capabilities,
        })
    }
}

/// 仅含候选范围，宿主另行排除本机重叠并向内核确认最终范围。
#[derive(Debug, PartialEq, Eq)]
pub struct Settings {
    routes: Vec<String>,
    dns: Option<mesh_dns::Plan>,
}

impl Settings {
    pub fn routes(&self) -> &[String] {
        &self.routes
    }

    pub fn dns(&self) -> Option<&mesh_dns::Plan> {
        self.dns.as_ref()
    }

    /// 沿用仅组网的地址和后缀限制。不得静默提交只应用了一部分的候选。
    pub fn plan(
        routes: &[String],
        domains: &[String],
        servers: &[String],
    ) -> Result<Self, &'static str> {
        let dns = if domains.is_empty() {
            None
        } else {
            let (plan, rejected) = mesh_dns::plan(domains, servers, None);
            if rejected != mesh_dns::LeftOut::default()
                || domains.iter().any(|name| name.trim().is_empty())
                || servers
                    .iter()
                    .any(|ip| ip.trim().parse::<IpAddr>().is_err())
            {
                return Err("dns_failed");
            }
            Some(plan.ok_or("dns_failed")?)
        };
        let servers = match &dns {
            Some(plan) => plan.servers.as_slice(),
            None => &[],
        };
        let mut desired = routes.to_vec();
        desired.extend_from_slice(servers);
        let (routes, rejected) = mesh_only::carried_routes(&desired, servers);
        if !rejected.is_empty() {
            return Err("route_failed");
        }
        Ok(Self { routes, dns })
    }
}

/// 宿主确认的实际结果，分域配置写入成功后仍须核对解析路径。
#[derive(Default)]
pub struct Applied {
    pub protected: bool,
    pub adapter: bool,
    pub inbound: bool,
    pub routes: bool,
    pub dns: Option<mesh_dns::Applied>,
    pub dns_verified: bool,
}

impl Applied {
    fn check(&self, needs_dns: bool) -> Result<(), &'static str> {
        if !self.protected {
            return Err("firewall_failed");
        }
        if !self.adapter {
            return Err("adapter_unavailable");
        }
        if !self.inbound {
            return Err("firewall_failed");
        }
        if !self.routes {
            return Err("route_failed");
        }
        if needs_dns && self.dns.is_some_and(|dns| dns.policy_override) {
            return Err("policy_override");
        }
        if !self.dns_verified || needs_dns != self.dns.is_some() {
            return Err("dns_failed");
        }
        Ok(())
    }
}

/// 宿主从此快照读取配置，异步返回的设置只能由原快照签发。
pub struct StagedJoin {
    network: mesh::SavedNetwork,
    token: Weak<()>,
}

pub struct Prepared {
    settings: Settings,
    token: Weak<()>,
}

impl StagedJoin {
    pub fn network(&self) -> &mesh::SavedNetwork {
        &self.network
    }

    pub fn plan(
        &self,
        routes: &[String],
        domains: &[String],
        servers: &[String],
    ) -> Result<Prepared, &'static str> {
        Ok(Prepared {
            settings: Settings::plan(routes, domains, servers)?,
            token: self.token.clone(),
        })
    }
}

struct Snapshot {
    dir: std::path::PathBuf,
    network: mesh::SavedNetwork,
}

impl Snapshot {
    fn current(&self) -> bool {
        mesh::load(&self.dir)
            .is_ok_and(|saved| saved.iter().find(|n| n.joined) == Some(&self.network))
    }
}

/// 每次暂存独占一个标识，绑定当前实例和候选。宿主将它与内核凭据一同保存。
#[derive(Clone)]
pub struct Attempt {
    prepared: Arc<Prepared>,
    generation: Weak<()>,
    config: Weak<Snapshot>,
}

impl Attempt {
    pub fn settings(&self) -> &Settings {
        &self.prepared.settings
    }
}

pub struct Pending {
    generation: Weak<()>,
    preparation: Option<Arc<()>>,
    current: Option<Attempt>,
    confirmed: Option<Attempt>,
    config: Option<Arc<Snapshot>>,
    retry: mesh_only::StartRetry,
}

impl Pending {
    #[cfg(any(target_os = "linux", windows, test))]
    fn confirmed(&self) -> Option<&Attempt> {
        let attempt = self.confirmed.as_ref()?;
        let config = self.config.as_ref()?;
        (Weak::ptr_eq(&self.generation, &attempt.generation)
            && attempt.generation.upgrade().is_some()
            && Weak::ptr_eq(&Arc::downgrade(config), &attempt.config))
        .then_some(attempt)
    }

    /// 宿主按运行代次和网络持有，替换同一网络的候选前先取消旧候选。
    pub fn begin(&mut self, prepared: Prepared, now: Instant) -> Option<Attempt> {
        if self.current.is_some() || self.confirmed.is_some() || !self.retry.due(now) {
            return None;
        }
        let _generation = self.generation.upgrade()?;
        if !Arc::ptr_eq(self.preparation.as_ref()?, &prepared.token.upgrade()?) {
            return None;
        }
        self.preparation = None;
        let config = self.config.as_ref()?;
        if !config.current() {
            self.config = None;
            return None;
        }
        let attempt = Attempt {
            prepared: Arc::new(prepared),
            generation: self.generation.clone(),
            config: Arc::downgrade(config),
        };
        self.current = Some(attempt.clone());
        Some(attempt)
    }

    pub fn cancel(&mut self) {
        self.preparation = None;
        self.current = None;
        self.confirmed = None;
        self.retry.reset();
    }

    /// 仅当前回执可触发一次提交。过期回执不影响新候选及其退避。
    pub fn finish(
        &mut self,
        attempt: &Attempt,
        applied: Result<&Applied, &'static str>,
        now: Instant,
        commit: impl FnOnce() -> Result<(), &'static str>,
    ) -> Option<Result<(), &'static str>> {
        let current = self.current.as_ref()?;
        let _generation = attempt.generation.upgrade()?;
        if !Weak::ptr_eq(&self.generation, &attempt.generation)
            || !Weak::ptr_eq(&current.config, &attempt.config)
            || !Arc::ptr_eq(&current.prepared, &attempt.prepared)
        {
            return None;
        }
        self.current = None;
        let config = attempt.config.upgrade()?;
        if !config.current() {
            self.config = None;
            self.retry.reset();
            return None;
        }
        let result = applied
            .and_then(|checks| checks.check(attempt.settings().dns.is_some()))
            .and_then(|()| commit());
        match result {
            Ok(()) => {
                self.confirmed = Some(attempt.clone());
                self.retry.started(now);
            }
            Err(code) => self.retry.failed(now, code),
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests;
