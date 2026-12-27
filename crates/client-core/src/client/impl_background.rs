use super::*;
#[cfg(windows)]
use crate::backend::winhttp_leftover;

impl Client {
    /// Rebuilds the engine's connections when the network changes or the computer wakes (`network_watch`), and
    /// tells it the network for its `subnet` groups.
    pub(super) fn start_network_watch(&self) {
        let backend = self.backend.clone();
        let platform = self.platform.clone();
        thread::spawn(move || {
            let mut watch = network_watch::NetworkWatch::new();
            let mut last_path = None;
            let mut network = None;
            let mut router = None;
            let mut samples: u32 = 0;
            loop {
                let path = network_watch::current_path();
                // The Wi-Fi name can change without the addresses (Windows asks `netsh`, a process): read it
                // when the path changes and every thirty seconds.
                if path != last_path || samples.is_multiple_of(NETWORK_READ_EVERY) {
                    network = platform.current_network(false);
                    router = platform.router();
                }
                samples = samples.wrapping_add(1);
                last_path = path.clone();
                let reset = watch.observe(std::time::SystemTime::now(), path);
                let mut facts =
                    NetworkFacts::new(network.as_ref(), network_watch::current_addresses());
                // The routing table is cheap to read, so every sample reads it where the platform does not.
                facts.router = router.or_else(crate::backend::router::default_gateway);
                // Every sample, so an engine started since the last one learns the network too (the engine only
                // acts when it changed), and before the reset, so the rebuilt connections pick by the new one.
                let guard = lock(&backend);
                guard.set_network(&facts);
                if let Some(reset) = reset {
                    guard.reset_network(reset);
                }
                drop(guard);
                thread::sleep(network_watch::POLL);
            }
        });
    }

    /// Every five seconds counts the engine's traffic for the statistics (`traffic_stats`) and posts what
    /// there is to notify: an unexpected stop and what scripts posted.
    pub(super) fn start_monitor(self: &Arc<Self>) {
        let client = self.clone();
        thread::spawn(move || {
            // Starting again after an unexpected stop: the tries in a row since the engine last ran (it gives up after
            // `RECOVER_TRIES`, so that an engine that cannot start does not loop for ever), and when the nodes were
            // last tested for the fastest one.
            let mut failed_recoveries = 0u32;
            // The user's disconnect count when the engine stopped; a retry only goes on while it is unchanged.
            let mut recovering_since = 0u64;
            let mut last_fastest = Instant::now();
            loop {
                thread::sleep(Duration::from_secs(5));
                let (notices, recover, disconnects) = {
                    let mut backend = client.backend();
                    backend.count_traffic();
                    let notices = backend.take_notices();
                    let recover = backend.take_recover();
                    (notices, recover, backend.disconnect_count())
                };
                for notice in notices {
                    client.platform.post_notice(&notice);
                }
                if recover {
                    failed_recoveries = 0;
                    recovering_since = disconnects;
                }
                if (recover || failed_recoveries > 0) && failed_recoveries < RECOVER_TRIES {
                    match client.recover_once(recovering_since, &Client::open_tunnel) {
                        Recovery::Failed => failed_recoveries += 1,
                        // Started, already running, or given up because the user disconnected or switched the
                        // setting off: no retry either way.
                        Recovery::Done | Recovery::Abandoned => failed_recoveries = 0,
                    }
                    continue;
                }
                let (fastest, running, direct) = {
                    let backend = client.backend();
                    (
                        backend.auto_select_fastest(),
                        backend.engine_running(),
                        backend.snapshot().direct_egress,
                    )
                };
                if fastest && running && !direct && last_fastest.elapsed() >= AUTO_FASTEST_EVERY {
                    last_fastest = Instant::now();
                    // A failure (no node answered) leaves the connection as it is and is tried again in 30 minutes.
                    let _ = client.select_fastest_node();
                } else if !fastest {
                    // Switched on later: the first round is 30 minutes after that.
                    last_fastest = Instant::now();
                }
            }
        });
    }

    /// Windows service: turns on the look at the machine's WinHTTP proxy (`backend::winhttp_leftover`) and does it
    /// once now, on a thread of its own: the port probe takes seconds. The thread ends when [`Client::shutdown`]
    /// runs. `legacy_dir` is the earlier client's data folder, whose records are read and never changed;
    /// `data_dir` is this client's, where the records already used are kept. A proxy that was set right is told
    /// to the user once a window connects.
    #[cfg(windows)]
    pub fn settle_winhttp(
        self: &Arc<Self>,
        legacy_dir: Option<PathBuf>,
        data_dir: Option<PathBuf>,
    ) {
        self.backend().watch_winhttp(legacy_dir, data_dir);
        let client = self.clone();
        thread::spawn(move || {
            let looked = client.look_at_winhttp();
            if let Some(looked) = looked {
                let _ = client.backend().winhttp_apply(looked, true);
            }
        });
    }

    /// The look at the machine's WinHTTP proxy, made without the backend lock held (it probes ports for seconds);
    /// `None` while the check is off, and always off where there is no WinHTTP.
    #[cfg(windows)]
    fn look_at_winhttp(&self) -> Option<Result<Option<winhttp_leftover::Look>, String>> {
        let request = self.backend().winhttp_request();
        let (legacy_dir, data_dir, engine_running) = request?;
        Some(winhttp_leftover::machine::look(
            legacy_dir.as_deref(),
            data_dir.as_deref(),
            engine_running,
        ))
    }

    /// "Restore network settings": the machine's WinHTTP proxy is looked at first, without the lock, so that the
    /// port probe does not hold up every other request; the backend then acts on it under the lock.
    pub fn restore_network_settings(&self) -> Result<OperationResult, String> {
        #[cfg(windows)]
        let looked = self.look_at_winhttp();
        #[cfg(not(windows))]
        let looked = None;
        self.backend().restore_network_settings(looked)
    }

    /// Applies the Wi-Fi rules: samples the network every ten seconds while they are on and connects or
    /// disconnects once when it changes. Only where the platform has a system VPN and reads the network.
    pub(super) fn start_on_demand(self: &Arc<Self>) {
        if !self.platform.has_system_vpn() {
            return;
        }
        let client = self.clone();
        thread::spawn(move || {
            // A connect the rules started that failed: when to try again on the same network (`None` once they
            // stopped trying there, `on_demand::retry`), and how many failures in a row. The first failure is
            // notified, and so is the stop; the retries in between are not. A new network starts over.
            let mut retry: Option<(Option<Instant>, u32)> = None;
            loop {
                thread::sleep(Duration::from_secs(10));
                if !client.backend().on_demand_enabled() {
                    retry = None;
                    continue;
                }
                let Some(network) = client.platform.current_network(false) else {
                    continue;
                };
                let due = retry.is_some_and(|(at, _)| at.is_some_and(|at| Instant::now() >= at));
                if due {
                    client.backend().retry_on_demand();
                }
                let action = client.backend().on_demand_action(network);
                match action {
                    Some(OnDemandAction::Connect) => match client.connect_through_tunnel() {
                        Ok(_) => retry = None,
                        Err(error) => {
                            // A try the wait made counts on; a connect for a new network counts from one.
                            let earlier = if due {
                                retry.map_or(0, |(_, failures)| failures)
                            } else {
                                0
                            };
                            let failures = earlier + 1;
                            let next = on_demand_retry_wait(&error, failures);
                            retry = Some((next.map(|wait| Instant::now() + wait), failures));
                            let notice = if next.is_none() {
                                client.backend().on_demand_stopped_notice(&error, failures)
                            } else if failures == 1 {
                                client.backend().on_demand_failed_notice(&error)
                            } else {
                                None
                            };
                            if let Some(notice) = notice {
                                client.platform.post_notice(&notice);
                            }
                        }
                    },
                    Some(OnDemandAction::Disconnect) => {
                        retry = None;
                        // The gateway first: while the engine goes, nothing may be forwarded into a half-dead tunnel.
                        client.gateway_off();
                        let _ = client.backend().disconnect();
                        client.close_tunnel();
                    }
                    // Connected meanwhile (by hand, or the network now wants no connect): nothing to retry.
                    _ if due || client.backend().engine_running() => retry = None,
                    _ => {}
                }
            }
        });
    }

    /// Updates every subscription whose interval has passed, checking once a minute; a failed update is tried
    /// again after a wait that grows with each failure, and notified once until it works again.
    pub(super) fn start_subscription_updates(self: &Arc<Self>) {
        let client = self.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(60));
            let due = client.backend().due_sources();
            for (id, location) in due {
                let fetched = fetch(&location, false);
                let mut backend = client.backend();
                let (content, meta) = match fetched {
                    Ok((content, meta)) => (Ok(content), Some(meta)),
                    Err(error) => (Err(error), None),
                };
                match (backend.finish_refresh(&id, content), meta) {
                    // A failure to save is the last error already, which the window shows.
                    (Ok(_), Some(meta)) => {
                        let _ = backend.record_response(Some(&id), meta);
                    }
                    (Err(error), _) => {
                        if let Some(notice) = backend.subscription_failed_notice(&id, &error) {
                            drop(backend);
                            client.platform.post_notice(&notice);
                        }
                    }
                    _ => {}
                }
            }
        });
    }
}
