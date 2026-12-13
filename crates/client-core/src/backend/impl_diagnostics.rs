use super::*;

impl Backend {
    pub(crate) fn log_path(&self) -> PathBuf {
        self.store.dir().join("logs").join("app.log")
    }

    /// Records an event in the app's log (the log viewer, `logs`).
    pub fn log(&self, level: LogLevel, message: &str) {
        let _ = app_log::append(&self.log_path(), level, message);
    }

    /// The last lines of the app's log, oldest first; emptied first with `clear`.
    pub fn logs(&self, clear: bool) -> Result<Vec<LogEntry>, String> {
        let files = [("app", self.log_path())];
        if clear {
            app_log::clear(&files)
                .map_err(|error| format!("the log could not be cleared: {error}"))?;
        }
        Ok(app_log::read(&files, LOG_LINES))
    }

    pub(super) fn traffic_path(&self) -> PathBuf {
        self.store.dir().join("traffic-stats.json")
    }

    /// Counts what the running engine's connections moved since the last call; the statistics are saved at most
    /// once a minute and when the app closes.
    pub fn count_traffic(&mut self) {
        if !self.engine.is_running() {
            self.traffic_counter.reset();
            return;
        }
        let Ok(list) = self
            .engine
            .control(&serde_json::json!({ "cmd": "connections" }))
        else {
            return;
        };
        let now = now();
        if self.traffic_counter.ingest(&list, &mut self.traffic, now) {
            self.traffic_unsaved = true;
        }
        // Traffic counted earlier is written even when this round added nothing: a connection that went quiet
        // before the minute was up is not left in memory only.
        if self.traffic_unsaved && now >= self.traffic_saved_at + 60 {
            self.save_traffic();
        }
    }

    /// Writes the statistics. Only a successful write clears the unsaved mark and starts the next minute; a failed
    /// one is tried again at the next count.
    pub(super) fn save_traffic(&mut self) {
        if self.traffic.save(&self.traffic_path()).is_ok() {
            self.traffic_unsaved = false;
            self.traffic_saved_at = now();
        }
    }

    /// The traffic statistics, emptied first with `clear`.
    pub fn traffic_stats(&mut self, clear: bool) -> TrafficStats {
        if clear {
            self.traffic.clear();
            self.save_traffic();
        }
        self.traffic.prune(now());
        self.traffic.clone()
    }

    /// The engine's metrics text while it runs, and whether the client is connected.
    pub fn metrics(&self) -> (Option<String>, bool) {
        (self.engine.metrics(), self.engine.is_running())
    }

    /// Writes a report without node addresses, names or credentials. `health` is the client health section
    /// (integrity, cold start, redacted crash reports), appended as it is.
    pub fn diagnostics(&self, health: &str) -> Result<OperationResult, String> {
        let report = self.diagnostics_report(health);
        let path = self
            .store
            .write_report(&format!("diagnostics-{}.log", now()), &report)
            .map_err(|error| format!("the report could not be written: {error}"))?;
        Ok(OperationResult::coded(
            "diagnostics.saved",
            format!("Diagnostics report saved to {}", path.display()),
        )
        .with("path", path.display()))
    }

    /// The diagnostics report: the client's state, `health`, and the last lines of the app's log.
    pub fn diagnostics_report(&self, health: &str) -> String {
        let snapshot = self.snapshot();
        let mut protocols: Vec<String> = self
            .nodes
            .iter()
            .map(|node| engine::protocol_name(&node.protocol))
            .collect();
        protocols.sort();
        protocols.dedup();
        let report = format!(
            "AnixOps Net (Linux) {}\nconnection: {}\ncore: {}\nsystem proxy: {} ({})\ndesktop: {}\nsources: {}\nnodes: {} ({} supported)\nprotocols: {}\nlast error: {}\nconfiguration error: {}\n",
            env!("CARGO_PKG_VERSION"),
            snapshot.connection,
            snapshot.core.label,
            snapshot.proxy.label,
            snapshot.proxy.detail.as_deref().unwrap_or("-"),
            self.session.proxy_settings().unwrap_or("unsupported"),
            self.state.sources.len(),
            self.nodes.len(),
            self.nodes.iter().filter(|node| engine::is_supported(node)).count(),
            protocols.join(", "),
            snapshot.last_error.as_deref().unwrap_or("none"),
            snapshot.configuration_error.as_deref().unwrap_or("none"),
        );
        let log = self
            .logs(false)
            .unwrap_or_default()
            .iter()
            .rev()
            .take(DIAGNOSTIC_LOG_LINES)
            .rev()
            .map(|entry| format!("{} {:?} {}", entry.time_ms, entry.level, entry.message))
            .collect::<Vec<_>>()
            .join("\n");
        format!("{report}\n{health}\n\n--- app log ---\n{log}\n")
    }
}
