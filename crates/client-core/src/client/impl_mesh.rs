use super::*;

impl Client {
    /// After a network was saved, edited, joined, left or removed: where the platform runs the engine for the mesh alone
    /// ([`Platform::mesh_only_host`]), it starts when the proxy is off and a network is now joined, and stops when
    /// none is.
    pub(super) fn mesh_changed(&self, answer: Value) -> Value {
        match self.platform.mesh_only_host() {
            MeshOnlyHost::None => answer,
            MeshOnlyHost::SystemVpn => self.mesh_changed_in_vpn(answer),
            // A start that fails is not the answer to this command: the network is saved and joined, and the page
            // shows that the engine does not run (`network.failure`) while it is tried again.
            MeshOnlyHost::OwnAdapter => {
                self.settle_mesh(true);
                answer
            }
        }
    }

    /// [`Client::mesh_changed`] where the mesh alone runs in the system VPN: opened and closed with the engine. A
    /// start that failed is answered as the engine's refusal, in place of `answer`.
    fn mesh_changed_in_vpn(&self, answer: Value) -> Value {
        let (wants, running) = {
            let backend = self.backend();
            (backend.wants_mesh_only(), backend.mesh_only_running())
        };
        match mesh_only::step(wants, running) {
            mesh_only::Step::Idle => answer,
            mesh_only::Step::Stop => {
                self.close_tunnel();
                answer
            }
            mesh_only::Step::Start => match self.open_mesh_only() {
                Ok(()) => answer,
                Err(error) => {
                    self.release_system_tunnel();
                    serde_json::json!({ "ok": false, "error": { "code": "other", "detail": error } })
                }
            },
        }
    }

    /// Brings the engine for the mesh alone in line with the rest where the core makes its adapter itself
    /// ([`MeshOnlyHost::OwnAdapter`], Windows and the Linux daemon): it runs while the proxy is off and a network is
    /// joined, and stops otherwise; `force` (a network was saved, edited, joined, left or removed, or the proxy went off)
    /// tries a start at once instead of after the wait that follows a failed one ([`Backend::settle_mesh_only`]).
    /// Nothing while a connect is in flight, which takes the adapter, and then settles by itself when it fails, nor
    /// once the service is stopping.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn settle_mesh(&self, force: bool) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter
            || self.mesh_ending.load(Ordering::Acquire)
            || self.mesh_connecting.load(Ordering::Acquire) > 0
        {
            return;
        }
        // A start is coming: the rules a crash left go first, with the backend let go (a PowerShell).
        #[cfg(windows)]
        {
            if mesh_dns::leftovers_pending() && self.backend().wants_mesh_only() {
                self.clear_mesh_leftovers();
            }
        }
        // Every start goes through the adapter's controller: one that is asked before the supervisor set it up (a
        // network saved right at start, or a client without the supervisor) sets it up here, or the start would
        // fail as "not set up" in place of the system's own refusal.
        self.backend().init_mesh_adapter();
        mesh_only::settle_outside_lock(
            |firewall_settled| self.backend().settle_mesh_only(force, firewall_settled),
            || self.await_mesh_firewall_removals(),
        );
    }

    /// What a start of the engine needs that takes long, done with the backend let go (Windows; the other platforms have
    /// nothing like it): the removals of the firewall rules of an engine that just stopped are waited for, and then the
    /// adapter is opened (device, firewall rules, routes, names) so that the start under the backend only puts the
    /// engine on it. A fault of the opening is logged; the start tries it again and fails with the reason.
    #[cfg(any(target_os = "linux", windows))]
    fn await_mesh_firewall_removals(&self) {
        #[cfg(windows)]
        {
            let (path, open) = {
                let mut backend = self.backend();
                (backend.log_path(), backend.take_adapter_open())
            };
            mesh_firewall::finish(mesh_firewall::REPLACE_WAIT, &|message: &str| {
                let _ = app_log::append(
                    &path,
                    app_log::Level::Warn,
                    &format!("mesh only: {message}"),
                );
            });
            if let Some(open) = open {
                // Read under the drive's hold: a service that stops or a connect that starts meanwhile opens nothing.
                let proceed = || {
                    !self.mesh_ending.load(Ordering::Acquire)
                        && self.mesh_connecting.load(Ordering::Acquire) == 0
                };
                if let Err(code) = open.run(proceed) {
                    let _ = app_log::append(
                        &path,
                        app_log::Level::Warn,
                        &format!(
                            "mesh only: the adapter could not be opened ahead of the start ({}); the start tries again",
                            code.as_str()
                        ),
                    );
                }
            }
        }
    }

    /// Removes the name resolution rules and the connection suffix a crash left (once; again after a failed removal)
    /// while no engine runs on the mesh adapter, with the backend let go: a PowerShell is bounded but slow, and what
    /// waits for the backend meanwhile is every window. Called before any engine on the adapter starts, the proxy's
    /// in TUN mode included, since the connection suffix kept for the adapter's GUID would pass to its adapter.
    #[cfg(windows)]
    pub(super) fn clear_mesh_leftovers(&self) {
        if !mesh_dns::leftovers_pending() {
            return;
        }
        let path = {
            let backend = self.backend();
            if backend.mesh_adapter_up() {
                // The engine that runs removes its own rules when it stops.
                return;
            }
            backend.log_path()
        };
        mesh_dns::clear_leftovers(&|message| {
            let _ = app_log::append(
                &path,
                app_log::Level::Warn,
                &format!("mesh only: {message}"),
            );
        });
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub(super) fn settle_mesh(&self, _force: bool) {}

    /// Windows: what keeps the joined networks running beside the engines, every [`MESH_ROUTES_POLL`], in the service
    /// (`OwnAdapter`, LocalSystem). It settles the engine for the mesh alone (start at boot and after a failed one,
    /// stop when it was left), hands the engine's mesh routes and internal domain names to the adapter's controller with
    /// the backend let go (the name resolution rules are a PowerShell, bounded but slow, and a lock held for it would
    /// hold every window), and keeps the inbound firewall rules of the joined networks in line with the engines that run
    /// them ([`mesh_firewall`]). A block (WFP filters) an earlier run left is adopted before the first engine starts.
    /// The engine runs beside a local proxy too. It does nothing where the core does not make its own adapter.
    #[cfg(windows)]
    pub(super) fn start_mesh_host(self: &Arc<Self>) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter {
            return;
        }
        // The adapter's controller, with the block an earlier run left adopted (or lifted when the mesh is off).
        self.backend().init_mesh_adapter();
        let client = self.clone();
        let spawned = thread::Builder::new()
            .name("mesh-host".into())
            .spawn(move || {
                loop {
                    // At the service's start, before anything runs on the adapter, and again after a removal that
                    // failed: rules and the connection suffix a crash left, whatever is joined.
                    client.clear_mesh_leftovers();
                    client.settle_mesh(false);
                    if client.mesh_ending.load(Ordering::Acquire) {
                        return;
                    }
                    // What the engine for the mesh alone needs of the adapter is worked out with the backend held and
                    // done with it let go: the controller applies it in order (open, firewall, routes, names) and keeps
                    // the mesh's scope blocked while it fails.
                    let work = {
                        let mut backend = client.backend();
                        if client.mesh_connecting.load(Ordering::Acquire) == 0 {
                            match backend.mesh_adapter_work() {
                                Ok(work) => work,
                                Err(error) => {
                                    let message =
                                        format!("mesh only: the routes could not be read: {error}");
                                    backend.log(app_log::Level::Error, &message);
                                    None
                                }
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(work) = work {
                        let result = work.run(Instant::now());
                        let backend = client.backend();
                        match result {
                            Ok(true) => backend.log(
                                app_log::Level::Info,
                                "mesh only: the adapter carries the engine's routes and names",
                            ),
                            Ok(false) => {}
                            Err(error) => backend.log(
                                app_log::Level::Error,
                                &format!(
                                    "mesh only: the adapter could not be updated ({error:?}): {}",
                                    work.detail().unwrap_or_default()
                                ),
                            ),
                        }
                    }
                    thread::sleep(MESH_ROUTES_POLL);
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the supervisor did not start: {error}"),
            );
        }
        // The firewall rules run on a thread of their own: the first update recovers what an earlier run left (about
        // 45 s on Windows) and every later one waits for removals, so inline in the loop above the routes of a
        // network joined meanwhile (after another was left) would wait for them. The rules follow what the engines
        // do (`up`, the listen ports) and do not gate the routes. They were already driven by the polled `up`, not
        // by the engine's stop, so no ordering with the adapter's removal changes; the service's stop still clears
        // them after every engine has stopped.
        let client = self.clone();
        let spawned = thread::Builder::new()
            .name("mesh-firewall".into())
            .spawn(move || {
                let mut firewall = MeshFirewallSync::default();
                loop {
                    if client.mesh_ending.load(Ordering::Acquire) {
                        return;
                    }
                    let (up, log_path) = {
                        let backend = client.backend();
                        (backend.mesh_adapter_up(), backend.log_path())
                    };
                    // The firewall's calls are slow, so the backend is not held for them.
                    firewall.sync(&client, up, &log_path);
                    thread::sleep(MESH_ROUTES_POLL);
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the firewall supervisor did not start: {error}"),
            );
        }
    }

    /// Linux: what keeps the joined networks running beside the engines, every [`MESH_ROUTES_POLL`], in the daemon
    /// (`OwnAdapter`, root). It settles the engine for the mesh alone (start at boot and after a failed one, stop when it
    /// was left) and hands the engine's mesh routes and internal domain names to the adapter's controller with the
    /// backend let go (`ip`, `resolvectl` and `nft` are bounded, but a lock held for them would hold every window). A
    /// guard (nftables) a crash left is removed before the first engine starts, and a block on the mesh's scope is
    /// adopted. The engine runs beside a local proxy too. It does nothing where the core does not make its own device.
    #[cfg(target_os = "linux")]
    pub(super) fn start_mesh_host(self: &Arc<Self>) {
        if self.platform.mesh_only_host() != MeshOnlyHost::OwnAdapter {
            return;
        }
        let log_path = self.backend().log_path();
        engine::MeshOnly::clear_leftovers(&log_path);
        // The adapter's controller, with the block an earlier run left adopted (or lifted when the mesh is off).
        self.backend().init_mesh_adapter();
        let client = self.clone();
        let spawned = thread::Builder::new()
            .name("mesh-host".into())
            .spawn(move || loop {
                client.settle_mesh(false);
                if client.mesh_ending.load(Ordering::Acquire) {
                    return;
                }
                // What the engine for the mesh alone needs of the adapter is worked out with the backend held and done
                // with it let go (`ip`, `resolvectl` and `nft` are bounded, but a lock held for them would hold every
                // window): the controller applies it in order (open, firewall, routes, names) and keeps the mesh's scope
                // blocked while it fails.
                let work = {
                    let mut backend = client.backend();
                    if client.mesh_connecting.load(Ordering::Acquire) == 0 {
                        match backend.mesh_adapter_work() {
                            Ok(work) => work,
                            Err(error) => {
                                backend.log(
                                    app_log::Level::Error,
                                    &format!("mesh only: the routes could not be read: {error}"),
                                );
                                None
                            }
                        }
                    } else {
                        None
                    }
                };
                if let Some(work) = work {
                    let result = work.run(Instant::now());
                    let backend = client.backend();
                    match result {
                        Ok(true) => backend.log(
                            app_log::Level::Info,
                            "mesh only: the adapter carries the engine's routes and names",
                        ),
                        Ok(false) => {}
                        Err(error) => backend.log(
                            app_log::Level::Error,
                            &format!(
                                "mesh only: the adapter could not be updated ({error:?}): {}",
                                work.detail().unwrap_or_default()
                            ),
                        ),
                    }
                    drop(backend);
                    // The mesh's own addresses: after the device is open and has its routes, with the backend let go.
                    if let Some(result) = work.run_addresses() {
                        let backend = client.backend();
                        match result {
                            Ok((0, 0)) => {}
                            Ok((added, removed)) => backend.log(
                                app_log::Level::Info,
                                &format!(
                                    "mesh only: own addresses on the device: {added} added, {removed} removed"
                                ),
                            ),
                            Err(code) => backend.log(
                                app_log::Level::Warn,
                                &format!(
                                    "mesh only: the mesh addresses could not be put on the device ({}): {}",
                                    code.as_str(),
                                    work.adapter.host.last_detail().unwrap_or_default()
                                ),
                            ),
                        }
                    }
                }
                thread::sleep(MESH_ROUTES_POLL);
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the supervisor did not start: {error}"),
            );
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub(super) fn start_mesh_host(self: &Arc<Self>) {}

    /// The service stops: drops the inbound firewall rules of the joined networks, once every engine has stopped, and
    /// waits for the kernel to remove them ([`mesh_firewall::EXIT_WAIT`]); what is left is removed by the next start.
    #[cfg(windows)]
    pub(super) fn drop_mesh_firewall(&self) {
        let path = self.backend().log_path();
        let log = move |message: &str| {
            let _ = app_log::append(&path, app_log::Level::Info, &format!("mesh: {message}"));
        };
        mesh_firewall::clear(&log);
        mesh_firewall::finish(mesh_firewall::EXIT_WAIT, &log);
    }

    /// Re-applies the VPN's routes and DNS while the engine runs for the mesh alone: reads the engine's `tunnel`
    /// section every [`MESH_ROUTES_POLL`] and, when what the interface needs changed, opens the interface again
    /// with it, at most once per [`MESH_ROUTES_GAP`] (mesh-status.md, 隧道生命周期). The new descriptor replaces the
    /// old one under the running engine, so the mesh keeps its connections. Ends with the engine, or when a newer
    /// start began.
    #[cfg(target_os = "android")]
    pub(super) fn watch_mesh_routes(&self, applied: TunnelInterface) {
        let generation = self.mesh_watch.fetch_add(1, Ordering::AcqRel) + 1;
        let watch = self.mesh_watch.clone();
        let backend = self.backend.clone();
        let platform = self.platform.clone();
        let spawned = thread::Builder::new()
            .name("mesh-routes".into())
            .spawn(move || {
                let mut applied = applied;
                let mut since = Instant::now();
                let mut unanswered = false;
                loop {
                    thread::sleep(MESH_ROUTES_POLL);
                    // Held while the interface is replaced, so a connect waits for it rather than cross it.
                    let guard = lock(backend.as_ref());
                    if watch.load(Ordering::Acquire) != generation || !guard.mesh_only_running() {
                        return;
                    }
                    let tunnel = guard.mesh_only_tunnel();
                    // A poll without a `tunnel` section (it failed, or the engine did not answer) changes nothing:
                    // opening the VPN again from it would drop the routes and the addresses the engine chose.
                    if tunnel.is_some() {
                        // Any poll that read the tunnel ends the run of misses, so the next one is logged again.
                        unanswered = false;
                    }
                    let Some(next) = interface_to_apply(tunnel.as_ref(), &applied) else {
                        if tunnel.is_none() && !unanswered {
                            unanswered = true;
                            guard.log(
                                app_log::Level::Warn,
                                "mesh only: the engine's tunnel was not read, the interface stays as it is",
                            );
                        }
                        continue;
                    };
                    if since.elapsed() < MESH_ROUTES_GAP {
                        continue;
                    }
                    if let Some(refused) = tunnel
                        .as_ref()
                        .map(|tunnel| &tunnel.refused)
                        .filter(|refused| !refused.is_empty())
                    {
                        guard.log(
                            app_log::Level::Error,
                            &format!(
                                "mesh only: routes wider than a mesh refused: {}",
                                refused.join(", ")
                            ),
                        );
                    }
                    engine::expect_tunnel_replacement();
                    match platform.open_tunnel(&next) {
                        Ok(fd) => {
                            engine::attach_tunnel(fd);
                            guard.log(
                                app_log::Level::Info,
                                &format!(
                                    "mesh only: {} routes and {} addresses applied",
                                    next.routes.len(),
                                    next.addresses.len()
                                ),
                            );
                            applied = next;
                        }
                        Err(error) => {
                            engine::tunnel_replacement_failed();
                            guard.log(
                                app_log::Level::Error,
                                &format!(
                                    "mesh only: the routes and addresses could not be applied: {error}"
                                ),
                            );
                        }
                    }
                    since = Instant::now();
                }
            });
        if let Err(error) = spawned {
            self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the route watch did not start: {error}"),
            );
        }
    }
}

/// The interface the route watch opens the VPN with next: `None` when the poll has no `tunnel` section (a failed or
/// unanswered `mesh_status` says nothing about the interface, so it is neither emptied nor reopened without the
/// addresses the engine chose) or when it is what is applied already.
#[cfg(any(target_os = "android", test))]
pub(super) fn interface_to_apply(
    tunnel: Option<&mesh::Tunnel>,
    applied: &TunnelInterface,
) -> Option<TunnelInterface> {
    let next = TunnelInterface::mesh(Some(tunnel?));
    (next != *applied).then_some(next)
}
