use std::collections::BTreeSet;

use super::*;

impl Backend {
    /// `envelope` with the joined mesh networks' outbounds ([`mesh::with_outbounds`]). Mesh is an extra, as HTTPS
    /// decryption is: an engine that would refuse the result (one without the mesh module) runs without them, and the
    /// log says why.
    pub(super) fn with_mesh(&self, envelope: String) -> String {
        let (envelope, left_out) = mesh::with_joined(self.store.dir(), envelope);
        if let Some(why) = left_out {
            self.log(LogLevel::Warn, &why);
        }
        envelope
    }

    /// The saved mesh networks, without their secrets.
    pub fn mesh_networks(&self) -> Result<Vec<mesh::NetworkSummary>, String> {
        mesh::load(self.store.dir()).map(|networks| mesh::summaries(&networks))
    }

    /// 本地代理的能力查询失败时拒绝请求，不能退回隧道的分派路径。
    fn mesh_request(
        &self,
        request: Value,
        caps: Option<&mesh_proxy::Capabilities>,
        send_proxy: impl FnOnce(&Engine, &Value) -> Result<Value, String>,
    ) -> Option<Value> {
        // The mesh alone beside the proxy (Linux) answers by itself: the proxy's capabilities do not apply.
        let beside = self.mesh_beside_proxy();
        let answer = if let Some(caps) = caps.filter(|_| !beside) {
            if caps.state() != mesh_proxy::State::Ready {
                return None;
            }
            caps.dispatch(&request, |request| send_proxy(&self.engine, request))
                .map(|reply| {
                    if request["cmd"] == "mesh_leave"
                        && reply["ok"] == false
                        && mesh_proxy::departure_completed(&reply)
                    {
                        serde_json::json!({ "ok": true })
                    } else {
                        reply
                    }
                })
        } else if self.engine.is_running() && !beside {
            if !self.engine.carries_mesh() {
                return Some(mesh_proxy::unsupported());
            }
            self.engine.request(&request)
        } else if self.mesh_only.is_running() {
            self.mesh_only.request(&request)
        } else {
            return None;
        };
        Some(answer.unwrap_or_else(|error| {
            serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
        }))
    }

    fn local_mesh_proxy(&self) -> bool {
        self.engine.mesh_proxy.host_participates()
            && self.engine.is_running()
            && !self.engine.carries_mesh()
    }

    fn mesh_saved_as_joined(&self, name: &str) -> Result<bool, String> {
        Ok(mesh::load(self.store.dir())?
            .iter()
            .any(|n| n.joined && n.name == name))
    }

    fn new_proxy_target(&self, name: &str) -> Result<bool, String> {
        Ok(self.local_mesh_proxy()
            && !self.mesh_join_cleanup_pending(name)
            && !self.mesh_saved_as_joined(name)?)
    }

    /// 保存会先写盘，切换网络还会生成退出命令，故须在写盘前核对整组操作。
    fn can_select_mesh(
        &self,
        caps: &mesh_proxy::Capabilities,
        name: &str,
        save: bool,
    ) -> Result<bool, String> {
        if caps.state() != mesh_proxy::State::Ready {
            return Ok(true);
        }
        if !caps.allows("mesh_join") || (save && !caps.allows("mesh_save_network")) {
            return Ok(false);
        }
        Ok(caps.allows("mesh_leave")
            || !mesh::load(self.store.dir())?
                .iter()
                .any(|n| n.joined && n.name != name && !self.engine.mesh_proxy.unsent(&n.name)))
    }

    /// 组合模式单独记录原网络的退出，暂缓目标网络的保存和加入。
    fn stage_mesh_request(
        &self,
        request: Value,
        caps: Option<&mesh_proxy::Capabilities>,
        leaving: &mut BTreeSet<String>,
    ) -> Option<Value> {
        let command = request["cmd"].as_str()?;
        // 保存先写盘。查询能力失败也须记住旧网络，待下次协调时重新授权。
        if command == "mesh_leave" && self.local_mesh_proxy() {
            if let Some(name) = request["network"].as_str() {
                leaving.insert(name.to_owned());
            }
            return None;
        }
        let Some(caps) = caps else {
            return self.mesh_request(request, None, Engine::request);
        };
        if caps.state() == mesh_proxy::State::Ready && !caps.allows(command) {
            return Some(mesh_proxy::unsupported());
        }
        None
    }

    /// Whether the engine should run for the mesh alone (mesh-status.md, 只开组网): the proxy is off, a saved
    /// network is joined and this build's engine runs mesh networks. Saved networks that cannot be read count as none
    /// here; [`Self::wants_mesh_only_checked`] tells them apart.
    pub fn wants_mesh_only(&self) -> bool {
        self.wants_mesh_only_checked().unwrap_or(false)
    }

    /// [`Self::wants_mesh_only`], or why the saved networks could not be read: a read that fails now (the sealed file
    /// is briefly unreadable) says nothing about what is wanted, and the caller keeps what runs.
    pub fn wants_mesh_only_checked(&self) -> Result<bool, String> {
        // A local proxy carries no mesh, but on the Linux daemon the engine for the mesh alone runs beside it; an
        // engine on a TUN device carries the mesh itself.
        if (self.engine.is_running() && !self.mesh_beside_proxy()) || !self.mesh_supported() {
            return Ok(false);
        }
        Ok(self.joined_networks()?.any)
    }

    /// What the saved mesh networks say that is asked for often ([`mesh_only::JoinedCache`]).
    fn joined_networks(&self) -> Result<mesh_only::Joined, String> {
        let dir = self.store.dir();
        let mut cache = self
            .mesh_joined
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.get(&mesh::path(dir), || {
            mesh::load(dir).map(|networks| mesh_only::Joined::of(&networks))
        })
    }

    /// The saved networks changed through this client: they are read again next time.
    fn mesh_networks_changed(&self) {
        self.mesh_joined
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .invalidate();
    }

    /// 组合模式在网卡就绪前也能读取保存的网络，命令另按当前实例的能力表开放。
    pub fn mesh_supported(&self) -> bool {
        mesh::supported()
            && (!self.engine.is_running()
                || self.engine.carries_mesh()
                || self.mesh_coexists()
                || self.mesh_proxy_capabilities().is_some())
    }

    /// The Linux daemon and the Windows service run the engine for the mesh alone beside a local proxy (the adapter's
    /// controller is set up, [`Self::init_mesh_adapter`]).
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn mesh_coexists(&self) -> bool {
        self.mesh_coexist
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub(super) fn mesh_coexists(&self) -> bool {
        false
    }

    /// A local proxy runs and the mesh runs beside it, on the engine for the mesh alone: the mesh requests go there, the
    /// proxy answers none of them.
    pub(super) fn mesh_beside_proxy(&self) -> bool {
        self.mesh_coexists() && self.engine.is_running() && !self.engine.carries_mesh()
    }

    pub fn mesh_only_running(&self) -> bool {
        self.mesh_only.is_running()
    }

    /// Tells a freshly started engine to join every network saved as joined ([`mesh::join_saved`]): the engine may be
    /// the process's earlier one, which remembers a network the user left. A refusal is logged as a warning and never
    /// fails the start; `context` names the start in the log.
    pub(super) fn rejoin_saved(
        &self,
        networks: &[mesh::SavedNetwork],
        context: &str,
        request: impl FnMut(Value) -> Option<Value>,
    ) {
        for refusal in mesh::join_saved(networks, request) {
            self.log(
                LogLevel::Warn,
                &format!("{context}: the engine did not join {refusal}"),
            );
        }
    }

    /// Starts the engine for the mesh alone: the joined networks' outbounds, everything else direct
    /// ([`mesh::only_profile`]), with the chosen DNS. On the kept TUN descriptor, which the caller opened (Android);
    /// on Windows on an adapter of its own that routes nothing until the engine names the mesh's routes
    /// ([`Self::apply_mesh_routes`]).
    pub fn start_mesh_only(&mut self, state_dir: Option<std::path::PathBuf>) -> Result<(), String> {
        #[cfg(any(target_os = "linux", windows))]
        {
            let beside = self.mesh_beside_proxy();
            self.mesh_only.set_local_proxy(beside);
        }
        let networks = mesh::with_instance_ids(self.store.dir(), mesh::load(self.store.dir())?)?;
        let networks = mesh::with_listen_defaults(self.store.dir(), networks)?;
        // The adapter's firewall rules open the listen ports of the networks about to be joined (Windows).
        #[cfg(windows)]
        self.mesh_only
            .configure_adapter(mesh_only::joined_listen_ports(&networks));
        let profile = mesh::only_profile(&mesh::outbounds(&networks))
            .ok_or_else(|| "no mesh network is joined".to_string())?;
        let envelope = desktop_dns::apply(&profile.to_string(), self.state.dns_preset)?;
        // The caller's directory (Android's app-private one) or, where the platform gives none, the service's (Windows).
        let state_dir = state_dir.or_else(|| mesh_state_dir(self.store.dir()));
        let started = self.mesh_only.start(&envelope, state_dir.as_deref());
        if started.is_ok() {
            self.engine.mesh_proxy.mark_join_sent();
            self.rejoin_saved(&networks, "mesh only", |request| {
                Some(self.mesh_only.request(&request).unwrap_or_else(|error| {
                    serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
                }))
            });
        }
        match &started {
            Ok(()) => self.log(LogLevel::Info, "mesh only: started"),
            Err(error) => self.log(
                LogLevel::Error,
                &format!("mesh only: the engine did not start: {error}"),
            ),
        }
        started
    }

    /// Brings the engine for the mesh alone in line with the rest (Windows): it runs while the proxy is off and a
    /// network is joined, and stops otherwise ([`mesh_only::settle`]). One that ended by itself is stopped, and a start
    /// that failed or an engine that ended is tried again after a growing wait ([`mesh_only::StartRetry`]: a start
    /// that works does not make the wait start over, an engine that ran a minute does); `force` (the user saved,
    /// joined, left or removed a network) tries at once. The decision and the start are made under one hold of the
    /// backend (Linux), so that two callers do not both start it, and the stop of the service is read under it too
    /// ([`Self::shutdown`] sets it under the same hold), so that no engine starts once the service stops. On Windows the
    /// start is split: the first pass decides and plans the opening of the adapter, the caller waits and opens it with
    /// the backend let go, and the second pass decides again and starts; the opening is conditional on the drive not
    /// having changed since the plan ([`mesh_adapter_drive::Drive::open_ahead`]), so a stop or a TUN takeover in
    /// between opens nothing, and what the second pass decides is the same single-hold decision. Saved
    /// networks that cannot be read now change nothing: what runs keeps running, and the rules stay.
    #[cfg(any(target_os = "linux", windows))]
    pub fn settle_mesh_only(&mut self, force: bool, firewall_settled: bool) -> mesh_only::Settled {
        let settled = self.settle_mesh_only_step(force, firewall_settled);
        // The adapter that the first pass had opened ahead of a start is closed again when no start came (the network was
        // left, the proxy's TUN took over): the engine that runs on it, or a failed start, is not this.
        #[cfg(windows)]
        if firewall_settled {
            self.mesh_only.release_unused_adapter();
        }
        settled
    }

    #[cfg(any(target_os = "linux", windows))]
    fn settle_mesh_only_step(&mut self, force: bool, firewall_settled: bool) -> mesh_only::Settled {
        let now = std::time::Instant::now();
        if !self.mesh_ending {
            self.settle_proxy_join(now);
        }
        let ended = self.mesh_only.ended();
        let failed = self.mesh_only.adapter_failed();
        if ended || failed {
            self.log(
                LogLevel::Error,
                if ended {
                    "mesh only: the engine ended by itself"
                } else {
                    "mesh only: the adapter failed; the engine is started again on a new one"
                },
            );
            // The block of a failed adapter stays until a start works.
            self.mesh_only.stop_keeping_block();
            self.mesh_retry.failed(now, "other");
        }
        let wants = match self.wants_mesh_only_checked() {
            Ok(wants) => {
                self.mesh_read_failed
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                wants
            }
            Err(error) => {
                if !self
                    .mesh_read_failed
                    .swap(true, std::sync::atomic::Ordering::Relaxed)
                {
                    self.log(
                        LogLevel::Warn,
                        &format!("mesh only: the saved networks cannot be read, nothing changes: {error}"),
                    );
                }
                return mesh_only::Settled::Done;
            }
        };
        {
            let beside = self.mesh_beside_proxy();
            self.mesh_only.set_local_proxy(beside);
            if !wants {
                self.mesh_only.lift_idle_block();
            }
        }
        let situation = mesh_only::Situation {
            ending: self.mesh_ending,
            force,
            wants,
            running: self.mesh_only.is_running(),
        };
        match mesh_only::settle(&mut self.mesh_retry, now, situation) {
            mesh_only::Step::Idle => {}
            mesh_only::Step::Stop => {
                if self.engine.carries_mesh() {
                    // The proxy's TUN device carries the mesh now.
                    self.mesh_only.stop_keeping_block();
                    self.mesh_only.begin_tun();
                    self.mesh_only.tun_took_over();
                    self.log(
                        LogLevel::Info,
                        "mesh only: stopped, the TUN carries the mesh",
                    );
                    return mesh_only::Settled::Done;
                }
                self.stop_mesh_only();
            }
            mesh_only::Step::Start => {
                // A proxy engine in TUN mode that ended by itself still holds the adapter (same GUID) and its capture
                // routes: it is stopped completely first, or the new adapter would fail or share them.
                if self.engine.release_dead_tunnel() {
                    self.log(
                        LogLevel::Warn,
                        "mesh only: the proxy's TUN engine had ended; its adapter and routes are released",
                    );
                }
                // The kernel refuses rules for a network whose earlier rules are still being removed, and the start
                // waits for those removals for up to 30 s; the rules themselves (and the recovery of an earlier run's
                // leftovers before the first of them) are PowerShell calls that take as long. All of it is done by the
                // caller with the backend let go ([`mesh_only::settle_outside_lock`]: the wait, then the opening of the
                // adapter worked out here), not here, where every window's request would wait for it.
                #[cfg(windows)]
                if !firewall_settled {
                    self.prepare_adapter_open();
                    return mesh_only::Settled::AwaitFirewall;
                }
                let _ = firewall_settled;
                self.log(
                    LogLevel::Info,
                    &format!("mesh only: starting the engine (user action: {force})"),
                );
                match self.start_mesh_only(None) {
                    Ok(()) => self.mesh_retry.started(now),
                    Err(_) => self.mesh_retry.failed(now, self.mesh_only.failure_code()),
                }
            }
        }
        mesh_only::Settled::Done
    }

    /// What the opening of the adapter ahead of the start needs: the listen ports the firewall rules open are set as the
    /// start would set them ([`Self::start_mesh_only`]), and the opening is kept for the caller
    /// ([`Self::take_adapter_open`]). Networks that cannot be read leave it to the start, which fails with the reason.
    #[cfg(windows)]
    fn prepare_adapter_open(&mut self) {
        let dir = self.store.dir();
        let networks = mesh::load(dir)
            .and_then(|networks| mesh::with_instance_ids(dir, networks))
            .and_then(|networks| mesh::with_listen_defaults(dir, networks));
        let Ok(networks) = networks else {
            return;
        };
        self.mesh_only
            .configure_adapter(mesh_only::joined_listen_ports(&networks));
        self.mesh_only.prepare_adapter_open();
    }

    /// The opening of the adapter that [`Self::settle_mesh_only`] asked to be done with the backend let go.
    #[cfg(windows)]
    pub fn take_adapter_open(&mut self) -> Option<mesh_adapter_drive::AdapterOpen> {
        self.mesh_only.take_adapter_open()
    }

    /// Sets up the adapter's controller (the Linux daemon as root, the Windows service as LocalSystem, before anything
    /// runs): a block on the mesh's scope
    /// that an earlier run left is adopted and stays until the mesh is ready, and is lifted at once when the mesh is
    /// off ([`engine::MeshOnly::lift_idle_block`]). A block whose ranges cannot be read stands for the ranges of the
    /// networks saved now; with none saved it protects nothing and is lifted too.
    #[cfg(any(target_os = "linux", windows))]
    pub fn init_mesh_adapter(&mut self) {
        // Once: a second call (the first start settled before the supervisor began) would drop the adapter's state.
        if self.mesh_only.has_adapter() {
            return;
        }
        self.mesh_coexist = true;
        let saved = mesh::load(self.store.dir())
            .map(|networks| mesh_adapter_drive::saved_scope(&networks))
            .unwrap_or_default();
        let (adapter, existing) = mesh_adapter_drive::Adapter::system(&saved);
        match existing {
            Ok(Some(_)) => self.log(
                LogLevel::Warn,
                "mesh only: a block on the mesh's ranges from an earlier run stands until the mesh is ready",
            ),
            Ok(None) => {}
            Err(code) => self.log(
                LogLevel::Error,
                &format!(
                    "mesh only: a block from an earlier run could not be looked for ({})",
                    code.as_str()
                ),
            ),
        }
        self.mesh_only.set_adapter(adapter);
        // Mesh off (nothing joined, or this build runs none; with no network saved a block that cannot be read has no
        // range to stand for either): a block that stands is lifted. Saved networks that cannot be read now say nothing,
        // and the block stays.
        if self.wants_mesh_only_checked() == Ok(false) {
            self.mesh_only.lift_idle_block();
        }
    }

    /// Whether the adapter's controller is set up ([`Self::init_mesh_adapter`]).
    #[cfg(any(target_os = "linux", windows))]
    pub fn mesh_adapter_ready(&self) -> bool {
        self.mesh_only.has_adapter()
    }

    /// The proxy connects (Linux): in TUN mode the engine for the mesh alone gives way to the proxy's device, which
    /// carries the mesh itself (answers whether it is TUN mode; [`engine::MeshOnly::tun_took_over`] follows the start);
    /// a local proxy leaves it running where the daemon runs it beside the proxy, and stops it elsewhere.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn make_way_for_proxy(&mut self) -> bool {
        if tun::attached() {
            if self.mesh_only.stop_keeping_block() {
                self.log(
                    LogLevel::Info,
                    "mesh only: stopped, the TUN carries the mesh",
                );
            }
            self.mesh_only.begin_tun();
            return true;
        }
        if !self.mesh_coexists() {
            self.stop_mesh_only();
        }
        false
    }

    /// What the engine wants of the adapter now; applied by the caller with the backend let go
    /// ([`mesh_adapter_drive::AdapterWork::run`]).
    #[cfg(any(target_os = "linux", windows))]
    pub fn mesh_adapter_work(&mut self) -> Result<Option<mesh_adapter_drive::AdapterWork>, String> {
        self.mesh_only.adapter_work()
    }

    /// Reads the engine's mesh routes and puts them on the adapter for the mesh alone when the set changed (Windows;
    /// [`engine::MeshOnly::apply_routes`]). What it leaves, the write of the name resolution rules (a PowerShell),
    /// is for the caller to do with the backend let go ([`engine::DnsWork::apply`]) and to record under it again
    /// ([`Self::finish_mesh_dns`]).
    #[cfg(any(target_os = "linux", windows))]
    pub fn apply_mesh_routes(&mut self) -> Result<engine::RouteWork, String> {
        self.mesh_only.apply_routes()
    }

    /// Records the routes a [`engine::RouteWork`] job put on and took off the device (Linux), done outside the backend
    /// ([`engine::MeshOnly::finish_routes`]); an error is new and to be logged.
    #[cfg(target_os = "linux")]
    pub fn finish_mesh_routes(
        &mut self,
        job: &mesh_device::RouteJob,
        outcome: &mesh_device::RouteOutcome,
    ) -> Result<(), String> {
        self.mesh_only.finish_routes(job, outcome)
    }

    /// Records a write of the name resolution rules made outside the backend ([`engine::MeshOnly::finish_dns`]);
    /// answers whether rules of an engine that is gone may stand, which the caller removes.
    #[cfg(any(target_os = "linux", windows))]
    pub fn finish_mesh_dns(
        &mut self,
        work: engine::DnsWork,
        result: Result<mesh_dns::Applied, String>,
    ) -> bool {
        self.mesh_only.finish_dns(work, result)
    }

    /// Whether an engine on the mesh adapter runs now: the one for the mesh alone, or the proxy's in TUN mode
    /// (Windows).
    #[cfg(windows)]
    pub fn mesh_adapter_up(&self) -> bool {
        self.mesh_only.is_running() || self.engine.carries_mesh()
    }

    /// The TCP and UDP ports of the joined networks, which the firewall rules open ([`mesh_firewall`], Windows). An
    /// error while they cannot be read: the caller keeps the rules it has.
    #[cfg(windows)]
    pub fn mesh_listen_ports(&self) -> Result<Vec<(String, Vec<u16>)>, String> {
        self.joined_networks().map(|joined| joined.ports)
    }

    /// `status` with what is wrong on this device while an engine on the mesh adapter runs (`network.local_dns`:
    /// the name resolution rules, the inbound firewall rules; Windows).
    #[cfg(windows)]
    pub(super) fn with_local_issues(&self, status: serde_json::Value) -> serde_json::Value {
        if !self.mesh_only.is_running() && !self.engine.carries_mesh() {
            return status;
        }
        let status = mesh_only::with_overlap_notes(status, &self.mesh_only.overlap_notes());
        let mut issues = self.mesh_only.dns_issues();
        issues.extend(mesh_firewall::issues());
        let status = mesh_only::with_local_issues(status, issues);
        if !self.mesh_only.is_running() {
            return status;
        }
        // Why the adapter does not carry the mesh, when it does not (the controller's fixed fault code).
        mesh_only::with_adapter_fault(
            status,
            self.mesh_only
                .adapter_snapshot()
                .fault
                .map(|fault| fault.as_str()),
        )
    }

    /// `status` with what is wrong on this device while the engine for the mesh alone runs (`network.local_dns`: the
    /// name resolution in systemd-resolved, the inbound guard; Linux).
    #[cfg(target_os = "linux")]
    pub(super) fn with_local_issues(&self, status: serde_json::Value) -> serde_json::Value {
        if !self.mesh_only.is_running() {
            // The proxy's TUN device carries the joined networks in TUN mode; its guard is the daemon's, not the engine's.
            if self.engine.carries_mesh() {
                let issues =
                    mesh_only::tun_guard_issues(super::tun_helper::guard_failure().as_deref());
                return mesh_only::with_local_issues(status, issues);
            }
            return status;
        }
        let mut issues = self.mesh_only.dns_issues();
        issues.extend(self.mesh_only.device_issues());
        // Why the adapter does not carry the mesh, when it does not (the controller's fixed fault code).
        let fault = self.mesh_only.adapter_snapshot().fault;
        mesh_only::with_adapter_fault(
            mesh_only::with_local_issues(status, issues),
            fault.map(|fault| fault.as_str()),
        )
    }

    /// Stops the engine for the mesh alone; on Android the descriptor stays. Answers whether it ran.
    pub fn stop_mesh_only(&mut self) -> bool {
        let began = std::time::Instant::now();
        let ran = self.mesh_only.stop();
        if ran {
            self.log(
                LogLevel::Info,
                &format!("mesh only: stopped in {} ms", began.elapsed().as_millis()),
            );
        }
        ran
    }

    /// The `tunnel` section of the engine for the mesh alone; `None` while it does not answer one.
    pub fn mesh_only_tunnel(&self) -> Option<mesh::Tunnel> {
        self.mesh_only
            .request(&serde_json::json!({ "cmd": "mesh_status" }))
            .ok()
            .and_then(|status| mesh::Tunnel::from_status(&status))
    }

    pub(super) fn mesh_refusals(&self) -> std::sync::MutexGuard<'_, mesh::Refused> {
        self.mesh_refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keeps what the engine answered to a join or save of `name`: its refusal stays on the page as the network's
    /// failure until it is removed, left, edited, joined again successfully or run by the engine; any other answer
    /// ends it. Nothing is kept while no engine runs (the start's own failure is reported on its own).
    pub(super) fn note_mesh_answer(&self, name: &str, answer: &Result<Value, String>) {
        let running = self.engine.is_running() || self.mesh_only.is_running();
        let mut refused = self.mesh_refusals();
        match answer.as_ref().ok().and_then(mesh::refusal_code) {
            Some(code) if running => {
                refused.insert(name.to_string(), code);
            }
            _ => {
                refused.remove(name);
            }
        }
    }

    /// `status` with the networks the engine refused kept failed ([`mesh::with_refusals`]).
    pub(super) fn with_mesh_refusals(&self, status: &mut Value) {
        let mut refused = self.mesh_refusals();
        if refused.is_empty() {
            return;
        }
        if let Ok(networks) = mesh::load(self.store.dir()) {
            mesh::with_refusals(status, &networks, &mut refused);
        }
    }

    pub(crate) fn mesh_network_form(&self, name: &str) -> Result<Value, String> {
        let status = self.runtime_control(&serde_json::json!({"cmd": "mesh_status"}))?;
        mesh::edit::form(self.store.dir(), &status, name)
    }

    pub(crate) fn edit_mesh_network(&mut self, edit: mesh::edit::Edit) -> Result<Value, String> {
        let status = self.runtime_control(&serde_json::json!({"cmd": "mesh_status"}))?;
        let adapter = self.mesh_proxy_capabilities();
        self.edit_mesh_network_with_adapter(edit, &status, adapter.as_ref())
    }

    pub(super) fn edit_mesh_network_with_adapter(
        &mut self,
        edit: mesh::edit::Edit,
        status: &Value,
        adapter: Option<&mesh_proxy::Capabilities>,
    ) -> Result<Value, String> {
        let name = edit.network.clone();
        // 与保存网络相同：本地代理承载组网时按能力表分派或暂存，未声明 mesh_save_network 则统一拒绝。
        let adapter = adapter.filter(|_| self.local_mesh_proxy());
        let unsent = self.new_proxy_target(&name)?;
        let mut leaving = BTreeSet::new();
        let answer = mesh::edit::save(self.store.dir(), status, edit, |request| {
            self.stage_mesh_request(request, adapter, &mut leaving)
        })?;
        if answer["ok"] == true && answer["unchanged"] != true {
            self.select_saved_mesh(&name, leaving, unsent);
            self.mesh_refusals().remove(&name);
            self.mesh_networks_changed();
        } else if answer["error"]["code"] == mesh::edit::OWNER_CONFLICT {
            self.mesh_refusals()
                .insert(name, mesh::edit::OWNER_CONFLICT.into());
        }
        Ok(answer)
    }

    /// 保存成功后记录组合模式的暂存意图，保存与编辑共用。
    fn select_saved_mesh(&mut self, name: &str, leaving: BTreeSet<String>, unsent: bool) {
        let stage = self.local_mesh_proxy();
        self.engine.mesh_proxy.select(name, stage, leaving);
        if unsent {
            self.engine.mesh_proxy.mark_join_unsent(name);
        }
    }

    /// 保存即加入。组合模式就绪前仅更新持久化意图。
    pub fn save_mesh_network(&mut self, config: Value) -> Result<Value, String> {
        let adapter = self.mesh_proxy_capabilities();
        self.save_mesh_network_with_adapter(config, adapter.as_ref())
    }

    pub(super) fn save_mesh_network_with_adapter(
        &mut self,
        config: Value,
        adapter: Option<&mesh_proxy::Capabilities>,
    ) -> Result<Value, String> {
        let adapter = adapter.filter(|_| self.local_mesh_proxy());
        self.mesh_networks_changed();
        let mut leaving = BTreeSet::new();
        let name = config
            .pointer("/network/name")
            .and_then(Value::as_str)
            .map(|name| name.trim().to_owned());
        if let (Some(caps), Some(name)) = (adapter, &name) {
            if !self.can_select_mesh(caps, name, true)? {
                return Ok(mesh_proxy::unsupported());
            }
        }
        let unsent = match &name {
            Some(name) => self.new_proxy_target(name)?,
            None => false,
        };
        let answer = mesh::save_network(self.store.dir(), config, |request| {
            self.stage_mesh_request(request, adapter, &mut leaving)
        });
        if let Some(name) = name {
            // save_network 在请求引擎前已写盘，即使引擎拒绝，旧候选也已失效。
            if answer.is_ok() {
                self.select_saved_mesh(&name, leaving, unsent);
            }
            self.note_mesh_answer(&name, &answer);
        }
        self.mesh_networks_changed();
        answer
    }

    /// 组合模式就绪前由宿主暂存或取消加入，其余情况沿用引擎的确认流程。
    pub fn set_mesh_joined(&mut self, name: &str, joined: bool) -> Result<Value, String> {
        let adapter = self.mesh_proxy_capabilities();
        self.set_mesh_joined_with_adapter(name, joined, adapter.as_ref())
    }

    pub(super) fn set_mesh_joined_with_adapter(
        &mut self,
        name: &str,
        joined: bool,
        adapter: Option<&mesh_proxy::Capabilities>,
    ) -> Result<Value, String> {
        self.set_mesh_joined_with_proxy_request(name, joined, adapter, Engine::request)
    }

    pub(super) fn set_mesh_joined_with_proxy_request(
        &mut self,
        name: &str,
        joined: bool,
        adapter: Option<&mesh_proxy::Capabilities>,
        mut send: impl FnMut(&Engine, &Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let adapter = adapter.filter(|_| self.local_mesh_proxy());
        self.mesh_networks_changed();
        let mut leaving = BTreeSet::new();
        if let Some(caps) = adapter {
            if joined && !self.can_select_mesh(caps, name, false)? {
                return Ok(mesh_proxy::unsupported());
            }
        }
        // 撤销待重放的加入意图后，由协调流程确认已发出的激活命令完成清理。
        let revoke = self.local_mesh_proxy()
            && (self.engine.mesh_proxy.unsent(name) || self.engine.mesh_proxy.needs_cleanup(name));
        let unsent = joined && self.new_proxy_target(name)?;
        let defer_leave = !joined
            && self.local_mesh_proxy()
            && !revoke
            && adapter.is_some_and(|caps| caps.state() != mesh_proxy::State::Ready)
            && self.mesh_saved_as_joined(name)?;
        let confirm_leave =
            !revoke && adapter.is_some_and(|caps| caps.state() == mesh_proxy::State::Ready);
        let answer = mesh::set_joined(self.store.dir(), name, joined, |request| {
            if joined {
                self.stage_mesh_request(request, adapter, &mut leaving)
            } else if revoke {
                None
            } else {
                self.mesh_request(request, adapter, &mut send)
            }
        });
        let persisted = answer.as_ref().is_ok_and(|answer| answer["ok"] == true);
        if joined {
            if persisted {
                self.engine
                    .mesh_proxy
                    .select(name, adapter.is_some(), leaving);
                if unsent {
                    self.engine.mesh_proxy.mark_join_unsent(name);
                }
            }
            self.note_mesh_answer(name, &answer);
        } else if persisted {
            if defer_leave {
                self.engine.mesh_proxy.defer_leave(name);
            } else if confirm_leave {
                self.engine.mesh_proxy.forget_departure(name);
            }
            self.engine.mesh_proxy.forget(name);
            self.mesh_refusals().remove(name);
        }
        self.mesh_networks_changed();
        answer
    }

    /// Removes a saved network and its secret ([`mesh::remove_network`]), from a running engine too.
    pub fn remove_mesh_network(&mut self, name: &str) -> Result<Value, String> {
        let adapter = self.mesh_proxy_capabilities();
        self.remove_mesh_network_with_adapter(name, adapter.as_ref())
    }

    pub(super) fn remove_mesh_network_with_adapter(
        &mut self,
        name: &str,
        adapter: Option<&mesh_proxy::Capabilities>,
    ) -> Result<Value, String> {
        let adapter = adapter.filter(|_| self.local_mesh_proxy());
        let unsent = self.local_mesh_proxy() && self.engine.mesh_proxy.unsent(name);
        let cleanup = self.local_mesh_proxy() && self.engine.mesh_proxy.needs_cleanup(name);
        if let Some(caps) = adapter {
            if !unsent
                && !cleanup
                && caps.state() == mesh_proxy::State::Ready
                && !caps.allows("mesh_remove_network")
            {
                return Ok(mesh_proxy::unsupported());
            }
        }
        self.mesh_networks_changed();
        let active =
            self.local_mesh_proxy() && !unsent && !cleanup && self.mesh_saved_as_joined(name)?;
        let answer = mesh::remove_network(self.store.dir(), name, |request| {
            if cleanup || (unsent && adapter.is_some()) {
                None
            } else {
                self.mesh_request(request, adapter, Engine::request)
            }
        });
        if let Ok(reply) = &answer {
            let confirmed = adapter.is_some_and(|c| c.state() == mesh_proxy::State::Ready)
                && mesh_proxy::succeeded(reply);
            if active && !confirmed {
                self.engine.mesh_proxy.defer_leave(name);
            }
            self.engine.mesh_proxy.forget(name);
            self.mesh_refusals().remove(name);
        }
        self.mesh_networks_changed();
        answer
    }
}

/// The directory under the data directory where the engine keeps the virtual address it chose for itself (an automatic
/// address survives a restart there), or `None` where this platform does not give one. Windows: the service's data
/// directory, which only SYSTEM and Administrators can open (`windows_data::data_dir::secure`), so the folder inherits
/// that protection. Linux: the daemon's data directory (`/var/lib/anixops-net` by default), which the daemon closes to
/// everyone but its owner (mode 0700, `private_dir`); the engine creates `mesh-state` in it with the same owner and no
/// group or other bits, as its own check demands. Android passes its own to `start_mesh_only`.
fn mesh_state_dir(data_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    cfg!(any(windows, target_os = "linux")).then(|| data_dir.join("mesh-state"))
}

#[cfg(test)]
mod mesh_state_dir_tests {
    use super::mesh_state_dir;
    use std::path::Path;

    #[test]
    fn the_desktop_service_names_a_state_directory_under_its_data_directory() {
        let root = if cfg!(windows) { "C:\\data" } else { "/data" };
        let found = mesh_state_dir(Path::new(root));
        if cfg!(any(windows, target_os = "linux")) {
            let dir = found.expect("the desktop service names a directory");
            assert!(dir.is_absolute());
            assert_eq!(dir, Path::new(root).join("mesh-state"));
        } else {
            // Android hands its own directory to `start_mesh_only`; other platforms have none.
            assert_eq!(found, None);
        }
    }
}
