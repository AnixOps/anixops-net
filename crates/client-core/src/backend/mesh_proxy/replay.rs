use std::sync::Arc;
#[cfg(any(target_os = "linux", windows, test))]
use std::time::Instant;

#[cfg(any(target_os = "linux", windows, test))]
use serde_json::json;
use serde_json::Value;

#[cfg(any(target_os = "linux", windows, test))]
use super::{mesh, unsupported, Capabilities, Intent, State};
use super::{succeeded, Attempt, Backend, Generation};
#[cfg(any(target_os = "linux", windows, test))]
use crate::backend::Engine;

pub(in crate::backend) fn departure_completed(reply: &Value) -> bool {
    succeeded(reply) || (reply["ok"] == false && reply["error"]["code"] == "not_found")
}

/// 宿主据此保留可能已激活范围的保护。每次重放签发独立凭据。
pub struct ReplayCleanup {
    network: String,
    attempt: Attempt,
}

impl ReplayCleanup {
    pub fn network(&self) -> &str {
        &self.network
    }

    pub fn attempt(&self) -> &Attempt {
        &self.attempt
    }
}

impl Attempt {
    fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.prepared, &other.prepared)
    }
}

impl Generation {
    pub(in crate::backend) fn needs_cleanup(&self, name: &str) -> bool {
        self.cleanup
            .as_ref()
            .is_some_and(|duty| duty.network == name)
    }
}

impl Backend {
    /// 退出或回滚完成前，宿主继续保护相应范围。
    pub fn mesh_join_cleanup_pending(&self, name: &str) -> bool {
        let generation = &self.engine.mesh_proxy;
        generation.needs_cleanup(name) || generation.leaving.contains(name)
    }

    pub fn mesh_join_cleanup(&self, name: &str) -> Option<Arc<ReplayCleanup>> {
        self.engine
            .mesh_proxy
            .cleanup
            .as_ref()
            .filter(|duty| duty.network == name)
            .cloned()
    }

    /// 宿主仅在确认回滚完成且原命令无法再激活目标时调用。
    pub fn confirm_mesh_join_rollback(&mut self, receipt: &Arc<ReplayCleanup>) -> bool {
        let generation = &mut self.engine.mesh_proxy;
        let matched = generation
            .cleanup
            .as_ref()
            .is_some_and(|duty| Arc::ptr_eq(duty, receipt));
        if !matched {
            return false;
        }
        if let Some(pending) = generation.pending.get_mut(receipt.network()) {
            let same_attempt = pending
                .confirmed
                .as_ref()
                .is_some_and(|attempt| attempt.same_as(receipt.attempt()));
            if same_attempt {
                pending.cancel();
            }
        }
        generation.cleanup = None;
        true
    }

    /// 由桌面宿主的定期协调调用，使用当次能力表，失败时保留意图并退避。
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::backend) fn settle_proxy_join(&mut self, now: Instant) {
        let generation = &self.engine.mesh_proxy;
        if matches!(generation.intent, Intent::Settled)
            && generation.leaving.is_empty()
            && generation.cleanup.is_none()
        {
            return;
        }
        if let Some(caps) = self.mesh_proxy_capabilities() {
            self.apply_staged_join(&caps, now, |engine, request| engine.request(request));
        }
    }
}

#[cfg(any(target_os = "linux", windows, test))]
impl Backend {
    pub(super) fn apply_staged_join(
        &mut self,
        caps: &Capabilities,
        now: Instant,
        mut send: impl FnMut(&Engine, &Value) -> Result<Value, String>,
    ) {
        if !self.engine.mesh_proxy.host_participates()
            || !self.engine.is_running()
            || self.engine.carries_mesh()
            || caps.state() != State::Ready
        {
            return;
        }
        if !self.engine.mesh_proxy.retry.due(now) {
            return;
        }
        let previous_left = self.reconcile_departures(caps, &mut send);
        let activation_cleaned = self.reconcile_activation(caps, &mut send);
        if !previous_left || !activation_cleaned {
            self.engine.mesh_proxy.retry.failed(now, "other");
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
        let generation = &mut self.engine.mesh_proxy;
        let Some(attempt) = generation.pending(&network.name).confirmed().cloned() else {
            return;
        };
        let answer = self.replay_join(caps, &network, attempt, send);
        self.note_mesh_answer(&network.name, &answer);
        if answer.is_ok_and(|reply| succeeded(&reply)) {
            self.engine.mesh_proxy.forget(&network.name);
        } else {
            self.engine.mesh_proxy.retry.failed(now, "other");
        }
    }

    fn leave_confirmed(
        &self,
        name: &str,
        caps: &Capabilities,
        send: &mut impl FnMut(&Engine, &Value) -> Result<Value, String>,
    ) -> bool {
        let leave = json!({"cmd":"mesh_leave","network":name});
        caps.dispatch(&leave, |r| send(&self.engine, r))
            .as_ref()
            .is_ok_and(departure_completed)
    }

    fn reconcile_departures(
        &mut self,
        caps: &Capabilities,
        send: &mut impl FnMut(&Engine, &Value) -> Result<Value, String>,
    ) -> bool {
        if self.engine.mesh_proxy.leaving.is_empty() {
            return true;
        }
        let mut settled = Vec::new();
        for name in &self.engine.mesh_proxy.leaving {
            let Ok(saved) = mesh::load(self.store.dir()) else {
                continue;
            };
            let selected = saved.iter().any(|n| n.joined && &n.name == name);
            let left = !selected && self.leave_confirmed(name, caps, send);
            if selected || left {
                settled.push((name.clone(), left));
            }
        }
        let generation = &mut self.engine.mesh_proxy;
        for (name, left) in settled {
            generation.leaving.remove(&name);
            if left && generation.needs_cleanup(&name) {
                generation.cleanup = None;
            }
        }
        let all_left = generation.leaving.is_empty();
        if all_left {
            generation.retry.reset();
        }
        all_left
    }

    fn reconcile_activation(
        &mut self,
        caps: &Capabilities,
        send: &mut impl FnMut(&Engine, &Value) -> Result<Value, String>,
    ) -> bool {
        let Some(duty) = &self.engine.mesh_proxy.cleanup else {
            return true;
        };
        if self.engine.mesh_proxy.leaving.contains(&duty.network) {
            return false;
        }
        // 进程内控制命令同步完成并串行处理。退出可在此前的激活请求之后确认清理。
        if !self.leave_confirmed(&duty.network, caps, send) {
            return false;
        }
        self.engine.mesh_proxy.cleanup = None;
        true
    }

    fn replay_current(&mut self, network: &str, attempt: &Attempt) -> bool {
        let pending = self.engine.mesh_proxy.pending(network);
        let same_attempt = pending
            .confirmed()
            .is_some_and(|current| current.same_as(attempt));
        if !same_attempt {
            return false;
        }
        if attempt
            .config
            .upgrade()
            .is_some_and(|config| config.current())
        {
            return true;
        }
        pending.cancel();
        false
    }

    fn replay_join(
        &mut self,
        caps: &Capabilities,
        network: &mesh::SavedNetwork,
        attempt: Attempt,
        mut send: impl FnMut(&Engine, &Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        if !self.replay_current(&network.name, &attempt) {
            return Ok(unsupported());
        }
        // 保存就可能启动网络。收到明确应答前，按可能激活处理。
        self.engine.mesh_proxy.cleanup = Some(Arc::new(ReplayCleanup {
            network: network.name.clone(),
            attempt: attempt.clone(),
        }));
        self.engine.mesh_proxy.mark_join_sent();
        if caps.allows("mesh_save_network") {
            let save = json!({"cmd":"mesh_save_network","config":network.config});
            let answer = caps.dispatch(&save, |r| send(&self.engine, r));
            if !self.replay_current(&network.name, &attempt) {
                return Ok(unsupported());
            }
            if !answer.as_ref().is_ok_and(succeeded) {
                return answer;
            }
        }
        let join = json!({"cmd":"mesh_join","network":network.name});
        let answer = caps.dispatch(&join, |r| send(&self.engine, r));
        if !self.replay_current(&network.name, &attempt) {
            return Ok(unsupported());
        }
        if answer.as_ref().is_ok_and(succeeded) {
            self.engine.mesh_proxy.cleanup = None;
        }
        answer
    }
}
