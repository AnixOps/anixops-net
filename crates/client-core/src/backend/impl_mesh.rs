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

    /// One mesh request to a running engine; `None` while none runs, else the engine's answer (`{"ok":true}` or its
    /// refusal, `{"ok":false,"error":{code,detail}}`).
    fn mesh_request(&self, request: Value) -> Option<Value> {
        let answer = if self.engine.is_running() && !self.mesh_beside_proxy() {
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

    /// Whether mesh networks run here now: this build's engine runs them ([`mesh::supported`]) and the engine that
    /// runs, if one does, carries them (the local proxy does not, as `capabilities.mesh` says). Both callers
    /// ([`Self::wants_mesh_only`], [`Self::mesh_control`]) ask only while no engine runs, where this is
    /// `mesh::supported()`; the running-engine clause is a safeguard for a caller that asks otherwise.
    pub fn mesh_supported(&self) -> bool {
        mesh::supported()
            && (!self.engine.is_running() || self.engine.carries_mesh() || self.mesh_coexists())
    }

    /// The Linux daemon runs the engine for the mesh alone beside a local proxy (the adapter's controller is set up,
    /// [`Self::init_mesh_adapter`]).
    #[cfg(target_os = "linux")]
    pub(super) fn mesh_coexists(&self) -> bool {
        self.mesh_coexist
    }

    #[cfg(not(target_os = "linux"))]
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
    pub fn start_mesh_only(&mut self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            let beside = self.mesh_beside_proxy();
            self.mesh_only.set_local_proxy(beside);
        }
        let networks = mesh::with_instance_ids(self.store.dir(), mesh::load(self.store.dir())?)?;
        let networks = mesh::with_listen_defaults(self.store.dir(), networks)?;
        let profile = mesh::only_profile(&mesh::outbounds(&networks))
            .ok_or_else(|| "no mesh network is joined".to_string())?;
        let envelope = desktop_dns::apply(&profile.to_string(), self.state.dns_preset)?;
        let started = self.mesh_only.start(&envelope);
        if started.is_ok() {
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
    /// backend, so that two callers do not both start it, and the stop of the service is read under it too
    /// ([`Self::shutdown`] sets it under the same hold), so that no engine starts once the service stops. Saved
    /// networks that cannot be read now change nothing: what runs keeps running, and the rules stay.
    #[cfg(any(target_os = "linux", windows))]
    pub fn settle_mesh_only(&mut self, force: bool) {
        let now = std::time::Instant::now();
        let ended = self.mesh_only.ended();
        #[cfg(target_os = "linux")]
        let failed = self.mesh_only.adapter_failed();
        #[cfg(not(target_os = "linux"))]
        let failed = false;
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
            #[cfg(target_os = "linux")]
            self.mesh_only.stop_keeping_block();
            #[cfg(not(target_os = "linux"))]
            self.mesh_only.stop();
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
                return;
            }
        };
        #[cfg(target_os = "linux")]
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
                #[cfg(target_os = "linux")]
                if self.engine.carries_mesh() {
                    // The proxy's TUN device carries the mesh now.
                    self.mesh_only.stop_keeping_block();
                    self.mesh_only.begin_tun();
                    self.mesh_only.tun_took_over();
                    self.log(
                        LogLevel::Info,
                        "mesh only: stopped, the TUN carries the mesh",
                    );
                    return;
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
                self.log(
                    LogLevel::Info,
                    &format!("mesh only: starting the engine (user action: {force})"),
                );
                match self.start_mesh_only() {
                    Ok(()) => self.mesh_retry.started(now),
                    Err(_) => self.mesh_retry.failed(now, self.mesh_only.failure_code()),
                }
            }
        }
    }

    /// Sets up the adapter's controller (the Linux daemon, as root, before anything runs): a block on the mesh's scope
    /// that an earlier run left is adopted and stays until the mesh is ready, and is lifted at once when the mesh is
    /// off ([`engine::MeshOnly::lift_idle_block`]). A block whose ranges cannot be read stands for the ranges of the
    /// networks saved now; with none saved it protects nothing and is lifted too.
    #[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
    pub fn mesh_adapter_ready(&self) -> bool {
        self.mesh_only.has_adapter()
    }

    /// The proxy connects (Linux): in TUN mode the engine for the mesh alone gives way to the proxy's device, which
    /// carries the mesh itself (answers whether it is TUN mode; [`engine::MeshOnly::tun_took_over`] follows the start);
    /// a local proxy leaves it running where the daemon runs it beside the proxy, and stops it elsewhere.
    #[cfg(target_os = "linux")]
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

    /// What the engine wants of the adapter now (Linux); applied by the caller with the backend let go
    /// ([`mesh_adapter_drive::AdapterWork::run`]).
    #[cfg(target_os = "linux")]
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
        mesh_only::with_local_issues(status, issues)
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
    fn note_mesh_answer(&self, name: &str, answer: &Result<Value, String>) {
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
        let name = edit.network.clone();
        let answer = mesh::edit::save(self.store.dir(), &status, edit, |request| {
            self.mesh_request(request)
        })?;
        if answer["ok"] == true && answer["unchanged"] != true {
            self.mesh_refusals().remove(&name);
            self.mesh_networks_changed();
        } else if answer["error"]["code"] == mesh::edit::OWNER_CONFLICT {
            self.mesh_refusals()
                .insert(name, mesh::edit::OWNER_CONFLICT.into());
        }
        Ok(answer)
    }

    /// Saves a network and joins it ([`mesh::save_network`]), in a running engine at once.
    pub fn save_mesh_network(&mut self, config: Value) -> Result<Value, String> {
        self.mesh_networks_changed();
        let name = config
            .pointer("/network/name")
            .and_then(Value::as_str)
            .map(str::to_string);
        let answer = mesh::save_network(self.store.dir(), config, |request| {
            self.mesh_request(request)
        });
        if let Some(name) = name {
            self.note_mesh_answer(&name, &answer);
        }
        self.mesh_networks_changed();
        answer
    }

    /// Joins or leaves a saved network ([`mesh::set_joined`]), in a running engine at once.
    pub fn set_mesh_joined(&mut self, name: &str, joined: bool) -> Result<Value, String> {
        self.mesh_networks_changed();
        let answer = mesh::set_joined(self.store.dir(), name, joined, |request| {
            self.mesh_request(request)
        });
        if joined {
            self.note_mesh_answer(name, &answer);
        } else if answer
            .as_ref()
            .is_ok_and(|answer| mesh::refusal_code(answer).is_none())
        {
            self.mesh_refusals().remove(name);
        }
        self.mesh_networks_changed();
        answer
    }

    /// Removes a saved network and its secret ([`mesh::remove_network`]), from a running engine too.
    pub fn remove_mesh_network(&mut self, name: &str) -> Result<Value, String> {
        self.mesh_networks_changed();
        let answer =
            mesh::remove_network(self.store.dir(), name, |request| self.mesh_request(request));
        self.mesh_refusals().remove(name);
        self.mesh_networks_changed();
        answer
    }
}
