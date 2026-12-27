use super::*;

impl Backend {
    /// Live traffic and connections from the running engine. A mesh network's custom paths and default policy
    /// (`mesh_set_paths`, `mesh_set_policy`) are also written to the saved network, which every start injects into
    /// the profile ([`mesh::save_routing`]); an engine that took the change but a file that did not is undone. The
    /// switch for relaying (`mesh_set_relay`) is kept the same way ([`mesh::save_relay`]).
    pub fn runtime_control(
        &self,
        request: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        if let Some(mut edit) = mesh::routing_edit(request) {
            if let Some(paths) = edit.paths.take() {
                match mesh::prepare_paths(self.store.dir(), &edit.network, paths, || {
                    client_view::mesh::bidirectional::capability(
                        self.mesh_engine_capabilities().as_ref(),
                    )
                    .paths
                }) {
                    Ok(paths) => edit.paths = Some(paths),
                    Err(refusal) => return Ok(refusal),
                }
            }
            let answer = mesh::save_routing(
                self.store.dir(),
                &edit.network,
                edit.paths,
                edit.policy.as_deref(),
                |request| self.edit_engine(&request),
            );
            self.end_refusal_after(&edit.network, &answer);
            return answer;
        }
        if let Some(edit) = mesh::waypoint_edit(request) {
            let capable = client_view::mesh::bidirectional::capability(
                self.mesh_engine_capabilities().as_ref(),
            )
            .waypoint;
            let answer = mesh::save_waypoint(
                self.store.dir(),
                &edit.network,
                &edit.setting,
                capable,
                |request| self.edit_engine(&request),
            );
            self.end_refusal_after(&edit.network, &answer);
            return answer;
        }
        if let Some(edit) = mesh::relay_edit(request) {
            let answer =
                mesh::save_relay(self.store.dir(), &edit.network, edit.enabled, |request| {
                    self.edit_engine(&request)
                });
            self.end_refusal_after(&edit.network, &answer);
            return answer;
        }
        if let Some(edit) = mesh::dns_edit(request) {
            let answer = mesh::save_dns(self.store.dir(), &edit, |request| {
                self.edit_engine(&request)
            });
            self.end_refusal_after(&edit.network, &answer);
            return answer;
        }
        let mut answer = self.engine_control(request)?;
        if request.get("cmd").and_then(serde_json::Value::as_str) == Some("mesh_status") {
            mesh::mark_saved(self.store.dir(), &mut answer);
            self.with_mesh_refusals(&mut answer);
            #[cfg(any(target_os = "linux", windows))]
            {
                answer = self.with_local_issues(answer);
            }
        }
        Ok(answer)
    }

    /// The capability reply of the engine that runs the mesh, `None` when no engine answers it.
    fn mesh_engine_capabilities(&self) -> Option<serde_json::Value> {
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        {
            let tunnel = self.engine.running_tunnel().or_else(|| {
                (!self.engine.is_running() || self.mesh_beside_proxy())
                    .then(|| self.mesh_only.running_tunnel())
                    .flatten()
            })?;
            let reply = tunnel.control_json(br#"{"cmd":"capabilities"}"#).ok()?;
            serde_json::from_slice(&reply).ok()
        }
        #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
        {
            None
        }
    }

    /// What a saved network's edit asks the running engine; `None` with no engine running, as only the saved network
    /// is there to change then.
    fn edit_engine(&self, request: &serde_json::Value) -> Option<serde_json::Value> {
        if !self.engine.is_running() && !self.mesh_only.is_running() {
            return None;
        }
        Some(self.engine_control(request).unwrap_or_else(|error| {
            serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
        }))
    }

    /// An edit the engine took ends an earlier refusal of this network.
    fn end_refusal_after(&self, network: &str, answer: &Result<serde_json::Value, String>) {
        if answer
            .as_ref()
            .is_ok_and(|answer| mesh::refusal_code(answer).is_none())
        {
            self.mesh_refusals().remove(network);
        }
    }

    /// [`Self::runtime_control`] without the saved network: the request goes to the engine that runs.
    fn engine_control(&self, request: &serde_json::Value) -> Result<serde_json::Value, String> {
        if !self.engine.is_running() {
            if let Some(answer) = self.mesh_control(request) {
                return answer;
            }
        } else if !self.engine.carries_mesh() {
            let command = request["cmd"].as_str().unwrap_or_default();
            if command.starts_with("mesh_") {
                // The Linux daemon runs the engine for the mesh alone beside the proxy: the request goes there.
                if self.mesh_beside_proxy() {
                    if let Some(answer) = self.mesh_control(request) {
                        return answer;
                    }
                }
                let caps = self.mesh_proxy_capabilities();
                if let Some(caps) = &caps {
                    if command == "mesh_status" {
                        return self.proxy_mesh_status(caps, request);
                    }
                    return caps.dispatch(request, |request| self.engine.control(request));
                }
                if command == "mesh_status" {
                    return Ok(self.legacy_proxy_status());
                }
                return Ok(mesh_proxy::unsupported());
            }
        }
        self.engine.control(request)
    }

    /// 未声明共存能力时，沿用已加入网络的暂停提示，不授予运行时命令。
    fn legacy_proxy_status(&self) -> Value {
        if !mesh::supported() {
            return mesh_proxy::unsupported();
        }
        mesh::load(self.store.dir())
            .ok()
            .and_then(|saved| mesh_only::paused_status(&saved))
            .unwrap_or_else(mesh_proxy::unsupported)
    }

    /// 组网页的状态和能力须来自同一运行实例。
    pub(crate) fn mesh_status_with_capabilities(
        &self,
    ) -> Result<mesh::StatusWithCapabilities, String> {
        let request = serde_json::json!({ "cmd": "mesh_status" });
        #[cfg(any(target_os = "android", target_os = "linux", windows))]
        {
            let tunnel = self.engine.running_tunnel().or_else(|| {
                (!self.engine.is_running() || self.mesh_beside_proxy())
                    .then(|| self.mesh_only.running_tunnel())
                    .flatten()
            });
            if let Some(tunnel) = tunnel {
                let request = engine::activity_request(&request)?;
                let answer = tunnel.control_json(&request)?;
                let mut status: serde_json::Value =
                    serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
                mesh::gate_status(&mut status);
                mesh::mark_saved(self.store.dir(), &mut status);
                self.with_mesh_refusals(&mut status);
                #[cfg(any(target_os = "linux", windows))]
                {
                    status = self.with_local_issues(status);
                }
                let capabilities = if mesh::V04_ENABLED
                    && status.is_object()
                    && status.get("ok").and_then(serde_json::Value::as_bool) != Some(false)
                    && status.get("available").and_then(serde_json::Value::as_bool) != Some(false)
                {
                    tunnel
                        .control_json(br#"{"cmd":"capabilities"}"#)
                        .ok()
                        .and_then(|reply| serde_json::from_slice(&reply).ok())
                } else {
                    None
                };
                // The Linux daemon and the Windows service run the mesh beside a local proxy.
                #[cfg(any(target_os = "linux", windows))]
                let capabilities = if self.mesh_coexists() {
                    mesh_only::with_local_proxy_feature(capabilities)
                } else {
                    capabilities
                };
                if !tunnel.is_running() {
                    return Err("the engine is not running".to_string());
                }
                return Ok(mesh::StatusWithCapabilities {
                    status,
                    capabilities,
                });
            }
        }
        if self.engine.is_running() && !self.engine.carries_mesh() {
            if let Some(caps) = self.mesh_proxy_capabilities() {
                return self.proxy_mesh_page(&caps, &request);
            }
            let mut status = self.legacy_proxy_status();
            mesh::mark_saved(self.store.dir(), &mut status);
            self.with_mesh_refusals(&mut status);
            return Ok(mesh::StatusWithCapabilities {
                status,
                capabilities: None,
            });
        }
        let status = self.runtime_control(&request)?;
        Ok(mesh::StatusWithCapabilities {
            status,
            capabilities: None,
        })
    }

    /// A window's `mesh_*` request while the proxy is off: to the engine for the mesh alone while it runs; else
    /// `mesh_status` is answered from the saved networks ([`mesh::offline_status`]) on a build whose engine runs
    /// mesh networks, so the 组网 entry shows and a network can be joined. `None` for any other request.
    pub(super) fn mesh_control(
        &self,
        request: &serde_json::Value,
    ) -> Option<Result<serde_json::Value, String>> {
        let command = request.get("cmd").and_then(serde_json::Value::as_str)?;
        if !command.starts_with("mesh_") {
            return None;
        }
        if self.mesh_only.is_running() {
            let status = command == "mesh_status";
            return Some(
                engine::activity_request(request)
                    .and_then(|_| self.mesh_only.request(request))
                    .map(|mut answer| {
                        if status {
                            mesh::gate_status(&mut answer);
                        }
                        answer
                    }),
            );
        }
        if command == "mesh_status" && self.mesh_supported() {
            return Some(
                mesh::load(self.store.dir()).map(|networks| self.offline_mesh_status(&networks)),
            );
        }
        None
    }

    /// The status of the saved networks while no engine runs ([`mesh::offline_status`]); on Windows and Linux with why
    /// the engine for the mesh alone does not run although a network is joined, while a start has failed, and on
    /// Android with the engine's refusal of the configuration.
    fn offline_mesh_status(&self, networks: &[mesh::SavedNetwork]) -> serde_json::Value {
        // The controller's fault names why the adapter does not carry the mesh, when it does not.
        #[cfg(any(target_os = "linux", windows))]
        let failure = self.mesh_retry.failure().map(|retry| {
            self.mesh_only
                .adapter_snapshot()
                .fault
                .map_or(retry, |fault| fault.as_str())
        });
        // Android does not try again: the VPN is closed after a refusal, and the page keeps saying why.
        #[cfg(target_os = "android")]
        let failure = self.mesh_only.rejected();
        #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
        let failure = None;
        // No engine is behind this snapshot: what a running one refused is over with it.
        self.mesh_refusals().clear();
        mesh_only::with_failure(mesh::offline_status(networks), failure)
    }

    /// One request the backend itself makes of the running engine, past the window's command list
    /// ([`Engine::request`]): the capture session storage and key, and the saved session commands
    /// (`Client::capture_session`). Never an invoke: a window's own requests go through [`Self::runtime_control`].
    pub(crate) fn engine_request(
        &self,
        request: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.engine.request(request)
    }

    /// The running engine's per-domain decryption results (`mitm_hosts`), cleared first with `clear`;
    /// `{"enabled": false, "hosts": []}` while there is no engine or it answers no such command.
    pub fn mitm_hosts(&self, clear: bool) -> serde_json::Value {
        let empty = serde_json::json!({ "enabled": false, "hosts": [] });
        if !self.engine.is_running() {
            return empty;
        }
        if clear {
            let _ = self
                .engine
                .request(&serde_json::json!({ "cmd": "clear_mitm_hosts" }));
        }
        self.engine
            .request(&serde_json::json!({ "cmd": "mitm_hosts" }))
            .ok()
            .filter(|answer| answer.get("hosts").is_some_and(serde_json::Value::is_array))
            .unwrap_or(empty)
    }

    /// What `path_latency` needs, taken in one short hold of the backend: the running engine to probe, the node
    /// in use, and whether traffic leaves directly. The probe itself runs after the caller lets go.
    pub(crate) fn path_probe(&self) -> (Option<engine::EngineHandle>, Option<String>, bool) {
        let node = self.current_node_id();
        let direct = self.state.direct_egress
            || self.state.routing_mode == state::RoutingMode::Direct
            || node.is_none();
        (self.engine.handle(), node, direct)
    }

    /// The running engine's answer to `{"cmd":"connections"}`; `null` while there is no engine to ask.
    pub fn connections(&self) -> serde_json::Value {
        if !self.engine.is_running() {
            return serde_json::Value::Null;
        }
        self.engine
            .control(&serde_json::json!({ "cmd": "connections" }))
            .unwrap_or(serde_json::Value::Null)
    }
}
