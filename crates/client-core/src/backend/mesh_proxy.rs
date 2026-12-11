//! 本地代理的组网能力与候选设置。宿主负责应用设置，共享层只处理当前实例的应答。

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Arc, Weak};
use std::time::Instant;

use serde::Deserialize;
use serde_json::{json, Value};

use super::{mesh, mesh_dns, mesh_only, Backend};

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

fn accepted(reply: &Value) -> bool {
    reply.is_object() && reply.get("ok").is_none_or(|ok| ok.as_bool() == Some(true))
}

fn live_status(status: &Value) -> bool {
    let available = status.get("available");
    accepted(status) && available.is_none_or(|v| v.as_bool() == Some(true))
}

impl Capabilities {
    /// 旧应答、拒绝或相互矛盾的字段均不能授权组网操作。
    pub fn parse(reply: &Value) -> Option<Self> {
        if !accepted(reply) || !reply["capabilities"]["mesh_adapter"]["state"].is_string() {
            return None;
        }
        let caps: Self = serde_json::from_value(reply.get("capabilities")?.clone()).ok()?;
        if !caps.mesh_local_proxy
            || caps.mesh != (caps.state() == State::Ready)
            || (caps.mesh && !caps.allows("mesh_status"))
            || (!caps.mesh && (!caps.mesh_commands.is_empty() || !caps.mesh_features.is_empty()))
            || (caps.state() != State::Failed && caps.mesh_adapter.error_code.is_some())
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

    fn live_capabilities(&self, status: &Value) -> Option<Value> {
        if !self.mesh || !mesh::V04_ENABLED {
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
    pending: BTreeMap<String, Pending>,
    intent: Intent,
    retry: mesh_only::StartRetry,
}

impl Generation {
    /// 保存或加入会隐式退出其余网络，原配置的候选也不再适用。
    pub(super) fn select(&mut self, name: &str, stage: bool) {
        self.pending.clear();
        self.retry.reset();
        self.intent = if stage {
            self.pending(name);
            Intent::Staged(name.to_owned())
        } else {
            Intent::Settled
        };
    }

    pub(super) fn forget(&mut self, name: &str) {
        self.pending.remove(name);
        if matches!(&self.intent, Intent::Staged(id) if id == name) {
            self.intent = Intent::Settled;
            self.retry.reset();
        }
    }

    fn pending(&mut self, name: &str) -> &mut Pending {
        let entry = self.pending.entry(name.to_owned());
        entry.or_insert_with(|| Pending {
            generation: Arc::downgrade(&self.id),
            current: None,
            retry: mesh_only::StartRetry::default(),
        })
    }
}

impl Backend {
    /// 宿主启动和确认候选时使用同一份按网络保存的状态。
    pub fn pending_mesh_join(&mut self, name: &str) -> &mut Pending {
        self.engine.mesh_proxy.pending(name)
    }

    /// 宿主从这里取得首次暂存所需的配置。仅供当前已授权的组合实例在进程内使用。
    pub fn staged_mesh_join(&mut self) -> Result<Option<mesh::SavedNetwork>, String> {
        if self.mesh_proxy_capabilities().is_none() {
            return Ok(None);
        }
        self.load_staged_join()
    }

    fn load_staged_join(&mut self) -> Result<Option<mesh::SavedNetwork>, String> {
        if !self.engine.is_running() || self.engine.carries_mesh() {
            return Ok(None);
        }
        let generation = &mut self.engine.mesh_proxy;
        if matches!(generation.intent, Intent::Settled) {
            return Ok(None);
        }
        let saved = mesh::load(self.store.dir())?.into_iter().find(|n| n.joined);
        match (&generation.intent, &saved) {
            (Intent::Restore, Some(network)) => generation.select(&network.name, true),
            (Intent::Staged(name), Some(network)) if name == &network.name => {}
            _ => {
                generation.intent = Intent::Settled;
                generation.pending.clear();
                return Ok(None);
            }
        }
        Ok(saved)
    }

    /// 由桌面宿主的定期协调调用，使用当次能力表，失败时保留意图并退避。
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn settle_proxy_join(&mut self, now: Instant) {
        if matches!(self.engine.mesh_proxy.intent, Intent::Settled) {
            return;
        }
        if let Some(caps) = self.mesh_proxy_capabilities() {
            self.apply_staged_join(&caps, now, |engine, request| engine.request(request));
        }
    }

    #[cfg(any(target_os = "linux", windows, test))]
    fn apply_staged_join(
        &mut self,
        caps: &Capabilities,
        now: Instant,
        mut send: impl FnMut(&super::Engine, &Value) -> Result<Value, String>,
    ) {
        if !self.engine.mesh_proxy.retry.due(now)
            || (caps.state() != State::Ready
                && matches!(self.engine.mesh_proxy.intent, Intent::Staged(_)))
        {
            return;
        }
        let network = match self.load_staged_join() {
            Ok(Some(network)) => network,
            Ok(None) => return,
            Err(_) => {
                self.engine.mesh_proxy.retry.failed(now, "other");
                return;
            }
        };
        if !caps.allows("mesh_join") {
            return;
        }
        let join = json!({"cmd":"mesh_join","network":network.name});
        // 只支持加入的实例已由宿主提交配置，不能再要求它执行未声明的保存命令。
        let answer = if caps.allows("mesh_save_network") {
            let save = json!({"cmd":"mesh_save_network","config":network.config});
            send(&self.engine, &save).and_then(|reply| {
                if reply["ok"] == true {
                    send(&self.engine, &join)
                } else {
                    Ok(reply)
                }
            })
        } else {
            send(&self.engine, &join)
        };
        self.note_mesh_answer(&network.name, &answer);
        if answer.is_ok_and(|reply| reply["ok"] == true) {
            self.engine.mesh_proxy.forget(&network.name);
        } else {
            self.engine.mesh_proxy.retry.failed(now, "other");
        }
    }

    /// 仅向当前代理查询，切换实例后不能复用上一次的能力。
    pub fn mesh_proxy_capabilities(&self) -> Option<Capabilities> {
        if !self.engine.is_running() || self.engine.carries_mesh() || !mesh::supported() {
            return None;
        }
        let request = json!({"cmd":"capabilities","include_mesh_adapter":true});
        Capabilities::parse(&self.engine.request(&request).ok()?)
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
        let mut status = self.engine.control(request)?;
        if live_status(&status) {
            status["meshAdapter"] = caps.snapshot();
        }
        Ok(status)
    }

    pub(super) fn proxy_mesh_page(
        &self,
        caps: &Capabilities,
        request: &Value,
    ) -> Result<mesh::StatusWithCapabilities, String> {
        let mut status = self.proxy_mesh_status(caps, request)?;
        mesh::mark_saved(self.store.dir(), &mut status);
        self.with_mesh_refusals(&mut status);
        if !self.engine.is_running() {
            return Err("the engine is not running".to_string());
        }
        let capabilities = if live_status(&status) {
            caps.live_capabilities(&status)
        } else {
            None
        };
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
                || servers.iter().any(|ip| ip.trim().parse::<IpAddr>().is_err())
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

/// 每次暂存独占一个标识，绑定当前实例和候选。宿主将它与内核凭据一同保存。
#[derive(Clone)]
pub struct Attempt {
    settings: Arc<Settings>,
    generation: Weak<()>,
}

impl Attempt {
    pub fn settings(&self) -> &Settings {
        &self.settings
    }
}

pub struct Pending {
    generation: Weak<()>,
    current: Option<Attempt>,
    retry: mesh_only::StartRetry,
}

impl Pending {
    /// 宿主按运行代次和网络持有，替换同一网络的候选前先取消旧候选。
    pub fn begin(&mut self, settings: Settings, now: Instant) -> Option<Attempt> {
        if self.current.is_some() || !self.retry.due(now) {
            return None;
        }
        let attempt = Attempt {
            settings: Arc::new(settings),
            generation: self.generation.clone(),
        };
        self.current = Some(attempt.clone());
        Some(attempt)
    }

    pub fn cancel(&mut self) {
        self.current = None;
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
            || !Arc::ptr_eq(&current.settings, &attempt.settings)
        {
            return None;
        }
        self.current = None;
        let result = applied
            .and_then(|checks| checks.check(attempt.settings().dns.is_some()))
            .and_then(|()| commit());
        match result {
            Ok(()) => self.retry.started(now),
            Err(code) => self.retry.failed(now, code),
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{backend, saved_mesh_network};
    use super::*;

    fn reply(state: &str) -> Value {
        json!({"capabilities":{
            "mesh":false, "mesh_commands":[], "mesh_features":[],
            "mesh_local_proxy":true,
            "mesh_local_proxy_features":["mesh_region_info","future"],
            "mesh_adapter":{"state":state}
        }})
    }

    #[test]
    fn staging_features_do_not_enable_runtime_commands() {
        let mut answer = reply("idle");
        let caps = Capabilities::parse(&answer).unwrap();
        assert!(caps.can_stage(&["mesh_region_info"]));
        assert!(!caps.can_stage(&["future"]));
        assert!(!caps.allows("mesh_status"));
        assert!(caps.live_capabilities(&Value::Null).is_none());
        answer["capabilities"]["mesh_local_proxy_features"] = json!([]);
        let caps = Capabilities::parse(&answer).unwrap();
        assert!(!caps.can_stage(&["mesh_region_info"]));
        assert!(caps.can_stage(&[]));
    }

    #[test]
    fn old_refused_and_inconsistent_replies_grant_nothing() {
        let old = json!({"capabilities":{"mesh":false,"mesh_commands":[],"mesh_features":[]}});
        assert!(Capabilities::parse(&old).is_none());
        assert!(Capabilities::parse(&reply("future")).is_none());
        assert!(Capabilities::parse(&reply("ready")).is_none());
        let mut answer = reply("starting");
        answer["capabilities"]["mesh_local_proxy"] = json!(false);
        assert!(Capabilities::parse(&answer).is_none());
        answer["capabilities"]["mesh_local_proxy"] = json!(true);
        answer["capabilities"]["mesh_commands"] = json!(["mesh_status"]);
        assert!(Capabilities::parse(&answer).is_none());
        answer["capabilities"]["mesh"] = json!(true);
        assert!(Capabilities::parse(&answer).is_none());
        answer["capabilities"]["mesh_adapter"]["state"] = json!("ready");
        let caps = Capabilities::parse(&answer).unwrap();
        assert!(caps.allows("mesh_status"));
        assert!(!caps.allows("mesh_set_paths"));
        assert!(!live_status(&json!({"available":false})));
        assert!(!live_status(&json!({"ok":false})));
        assert!(live_status(&json!({"network":{"state":"joined"}})));
        answer["ok"] = json!(false);
        assert!(Capabilities::parse(&answer).is_none());
        answer["ok"] = json!(true);
        answer["capabilities"]["mesh_commands"] = json!(["mesh_status", 1]);
        assert!(Capabilities::parse(&answer).is_none());
    }

    #[test]
    fn region_actions_require_their_own_proxy_command() {
        let mut answer = reply("ready");
        answer["capabilities"]["mesh"] = json!(true);
        answer["capabilities"]["mesh_features"] =
            json!(["mesh_region_requests", "mesh_region_request_state"]);
        let request = "mesh_request_region";
        let withdraw = "mesh_withdraw_region_request";
        for commands in [
            vec!["mesh_status"],
            vec!["mesh_status", request],
            vec!["mesh_status", withdraw],
            vec!["mesh_status", request, withdraw],
        ] {
            answer["capabilities"]["mesh_commands"] = json!(commands);
            let caps = Capabilities::parse(&answer).unwrap();
            let mut status = json!({
                "network":{"state":"joined"}, "self":{"region":"east"},
                "regions":[{"code":"east","local":true},{"code":"west"}]
            });
            let panel = |status: &Value| {
                let live = caps.live_capabilities(status).unwrap();
                client_view::mesh::region_with_capabilities(status, Some(&live))
            };
            assert_eq!(panel(&status)["canRequest"], commands.contains(&request));
            status["self"]["regionRequest"] = json!({"state":"pending","region":"west"});
            assert_eq!(panel(&status)["canWithdraw"], commands.contains(&withdraw));
        }
    }

    #[test]
    fn a_failed_adapter_preserves_intent_and_saved_configuration_errors() {
        let mut answer = reply("failed");
        answer["capabilities"]["mesh_adapter"]["error_code"] = json!("policy_override");
        let caps = Capabilities::parse(&answer).unwrap();
        let mut saved = [mesh::SavedNetwork {
            name: "orchard".into(),
            joined: false,
            config: json!({"node":{"address":"192.0.2.3"}}),
        }];
        assert!(caps.pending_status(&saved).get("meshAdapter").is_none());
        saved[0].joined = true;
        let status = caps.pending_status(&saved);
        assert_eq!(status["network"]["state"], "joining");
        assert_eq!(status["network"]["engineRunning"], false);
        let shown = client_view::mesh_adapter::display(&status);
        assert_eq!(shown["reason"], "policy_override");
        assert_eq!(shown["canRetry"], true);
        saved[0].config = json!({});
        let status = caps.pending_status(&saved);
        assert_eq!(status["network"]["failure"]["code"], "address_missing");
        assert!(caps.live_capabilities(&Value::Null).is_none());
    }

    fn empty() -> Settings {
        Settings::plan(&[], &[], &[]).unwrap()
    }

    #[test]
    fn no_dns_without_domains_and_no_partial_plan() {
        let servers = ["192.0.2.9".into()];
        assert_eq!(Settings::plan(&[], &[], &servers), Ok(empty()));
        let domains = ["orchard.invalid".into()];
        assert_eq!(Settings::plan(&[], &domains, &servers), Err("dns_failed"));
        for route in ["192.0.2.0/0", "2001:db8::/0", "203.0.113.0/24"] {
            let result = Settings::plan(&[route.into()], &[], &[]);
            assert_eq!(result, Err("route_failed"));
        }
    }

    fn applied() -> Applied {
        Applied {
            protected: true,
            adapter: true,
            inbound: true,
            routes: true,
            dns: None,
            dns_verified: true,
        }
    }

    #[test]
    fn policy_override_and_incomplete_protection_prevent_commit() {
        let mut checks = applied();
        checks.protected = false;
        assert_eq!(checks.check(false), Err("firewall_failed"));
        checks.protected = true;
        checks.adapter = false;
        assert_eq!(checks.check(false), Err("adapter_unavailable"));
        checks.adapter = true;
        checks.inbound = false;
        assert_eq!(checks.check(false), Err("firewall_failed"));
        checks.inbound = true;
        checks.routes = false;
        assert_eq!(checks.check(false), Err("route_failed"));
        checks.routes = true;
        checks.dns = Some(mesh_dns::Applied {
            policy_override: true,
        });
        assert_eq!(checks.check(true), Err("policy_override"));
        checks.dns = Some(mesh_dns::Applied {
            policy_override: false,
        });
        checks.dns_verified = false;
        assert_eq!(checks.check(true), Err("dns_failed"));
        checks.dns_verified = true;
        assert_eq!(checks.check(true), Ok(()));
        assert_eq!(checks.check(false), Err("dns_failed"));
    }

    fn proxy(label: &str) -> (Backend, std::path::PathBuf) {
        let (mut backend, dir) = backend(label);
        backend.set_direct_egress(true).unwrap();
        backend.state.listen_port = 0;
        backend.connect().unwrap();
        (backend, dir)
    }

    fn ready() -> Capabilities {
        let mut answer = reply("ready");
        answer["capabilities"]["mesh"] = json!(true);
        answer["capabilities"]["mesh_commands"] =
            json!(["mesh_status", "mesh_save_network", "mesh_join"]);
        Capabilities::parse(&answer).unwrap()
    }

    #[test]
    fn initial_join_stages_until_ready_and_replays_once() {
        let (mut backend, dir) = proxy("stage-join");
        saved_mesh_network(&backend, "orchard");
        let now = Instant::now();
        for state in ["idle", "starting", "failed"] {
            let caps = Capabilities::parse(&reply(state)).unwrap();
            let adapter = Some(caps.state());
            backend
                .set_mesh_joined_with_adapter("orchard", false, adapter)
                .unwrap();
            let answer = backend
                .set_mesh_joined_with_adapter("orchard", true, adapter)
                .unwrap();
            assert_eq!(answer["ok"], true);
            assert!(mesh::load(backend.store.dir()).unwrap()[0].joined);
            assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "orchard");
            backend.apply_staged_join(&caps, now, |_, _| unreachable!());
            let mut limited = ready();
            limited.mesh_commands.retain(|cmd| cmd != "mesh_join");
            backend.apply_staged_join(&limited, now, |_, _| unreachable!());
            let mut calls = Vec::new();
            backend.apply_staged_join(&ready(), now, |_, request| {
                calls.push(request["cmd"].as_str().unwrap().to_owned());
                if request["cmd"] == "mesh_join" {
                    assert_eq!(request["network"], "orchard");
                } else {
                    assert_eq!(request["config"]["network"]["name"], "orchard");
                }
                Ok(json!({"ok":true}))
            });
            assert_eq!(calls, ["mesh_save_network", "mesh_join"]);
            backend.apply_staged_join(&ready(), now, |_, _| unreachable!());
        }
        backend.engine.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    fn attempt(backend: &mut Backend, name: &str) -> Attempt {
        backend
            .pending_mesh_join(name)
            .begin(empty(), Instant::now())
            .unwrap()
    }

    fn stale(backend: &mut Backend, name: &str, old: &Attempt) {
        let pending = backend.pending_mesh_join(name);
        let result = pending.finish(old, Ok(&applied()), Instant::now(), || unreachable!());
        assert!(result.is_none());
    }

    #[test]
    fn persisted_replacement_implicit_leave_and_removal_revoke_attempts() {
        let (mut backend, dir) = proxy("replace-join");
        saved_mesh_network(&backend, "orchard");
        let mut config = mesh::load(backend.store.dir()).unwrap().remove(0).config;
        let old = attempt(&mut backend, "orchard");
        assert!(backend.save_mesh_network(Value::Null).is_err());
        assert!(backend.pending_mesh_join("orchard").current.is_some());
        config["node"]["address"] = json!("192.0.2.7");
        let adapter = Some(State::Starting);
        backend
            .save_mesh_network_with_adapter(config.clone(), adapter)
            .unwrap();
        stale(&mut backend, "orchard", &old);
        let replaced = attempt(&mut backend, "orchard");
        config["network"]["name"] = json!("grove");
        backend
            .save_mesh_network_with_adapter(config, adapter)
            .unwrap();
        stale(&mut backend, "orchard", &replaced);
        assert_eq!(backend.load_staged_join().unwrap().unwrap().name, "grove");
        let replaced = attempt(&mut backend, "grove");
        // 旧代理拒绝命令，已写盘的替换和删除仍应作废旧候选。
        let config = backend.load_staged_join().unwrap().unwrap().config;
        let answer = backend.save_mesh_network(config).unwrap();
        assert_eq!(answer["ok"], false);
        stale(&mut backend, "grove", &replaced);
        let removed = attempt(&mut backend, "grove");
        let answer = backend.remove_mesh_network("grove").unwrap();
        assert_eq!(answer["ok"], false);
        stale(&mut backend, "grove", &removed);
        assert!(backend.load_staged_join().unwrap().is_none());
        backend.engine.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_and_restart_revoke_receipts_and_restore_only_saved_intent() {
        let (mut backend, dir) = proxy("restart-join");
        let before_stop = attempt(&mut backend, "orchard");
        backend.engine.stop();
        stale(&mut backend, "orchard", &before_stop);
        backend.connect().unwrap();
        saved_mesh_network(&backend, "orchard");
        let before_restart = attempt(&mut backend, "orchard");
        let envelope = crate::backend::engine::direct_envelope();
        backend.engine.start(&envelope, "direct", 0).unwrap();
        assert!(before_restart.generation.upgrade().is_none());
        let staged = backend.load_staged_join().unwrap().unwrap();
        assert_eq!(staged.name, "orchard");
        let fresh = attempt(&mut backend, "orchard");
        stale(&mut backend, "orchard", &before_restart);
        let pending = backend.pending_mesh_join("orchard");
        let result = pending.finish(&fresh, Ok(&applied()), Instant::now(), || Ok(()));
        assert_eq!(result, Some(Ok(())));
        let mut caps = ready();
        caps.mesh_commands.retain(|cmd| cmd != "mesh_save_network");
        let now = Instant::now();
        backend.apply_staged_join(&caps, now, |_, request| {
            assert_eq!(request["cmd"], "mesh_join");
            Ok(json!({"ok":false}))
        });
        backend.apply_staged_join(&caps, now, |_, _| unreachable!());
        let later = now + mesh_dns::retry_wait(0);
        backend.apply_staged_join(&caps, later, |_, _| Ok(json!({"ok":true})));
        assert!(backend.load_staged_join().unwrap().is_none());
        backend.engine.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_current_attempt_commits_once_and_failures_back_off() {
        let mut generation = Generation::default();
        let pending = generation.pending("orchard");
        let now = Instant::now();
        let first = pending.begin(empty(), now).unwrap();
        assert!(pending.begin(empty(), now).is_none());
        pending.cancel();
        let second = pending.begin(empty(), now).unwrap();
        let checks = applied();
        let stale = pending.finish(&first, Ok(&checks), now, || unreachable!());
        assert!(stale.is_none());
        let denied = Err("permission_denied");
        let failure = pending.finish(&second, denied, now, || unreachable!());
        assert_eq!(failure, Some(Err("permission_denied")));
        assert!(pending.begin(empty(), now).is_none());
        let later = now + mesh_dns::retry_wait(0);
        let third = pending.begin(empty(), later).unwrap();
        let success = pending.finish(&third, Ok(&checks), later, || Ok(()));
        assert_eq!(success, Some(Ok(())));
        let repeated = pending.finish(&third, Ok(&checks), later, || unreachable!());
        assert!(repeated.is_none());
    }
}
