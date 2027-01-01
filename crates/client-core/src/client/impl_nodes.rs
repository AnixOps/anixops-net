use super::*;

impl Client {
    /// The exit address and the direct delay for the overview; `connected` says whether the engine is up.
    pub(super) fn network_probe(&self, connected: bool) -> NetworkProbe {
        let (port, envelope) = {
            let backend = self.backend();
            (backend.listen_port(), backend.probe_envelope())
        };
        match envelope.filter(|_| connected) {
            // Android: the exit through a short-lived local proxy on the running configuration.
            Some(envelope) => {
                engine::through_temporary_proxy(&envelope, |port| probe_network(Some(port)))
                    .unwrap_or_else(|_| probe_network(None))
            }
            None => probe_network(connected.then_some(port)),
        }
    }

    /// The node list as the interface gets it from `list_nodes`.
    pub(super) fn node_rows(&self) -> Result<Vec<Value>, String> {
        self.backend().nodes().into_iter().map(json).collect()
    }

    /// Keeps what a round of delay tests said, over what was known about those nodes.
    pub(super) fn remember_delays(&self, results: &[NodeDelay]) {
        let mut delays = lock(&self.delays);
        for result in results {
            delays.insert(result.node_id.clone(), result.delay_ms);
        }
    }

    /// The delays known so far, in the shape `client-view` reads: `{ id: { "delayMs": … } }`, without
    /// `delayMs` for a test that got no answer.
    pub(super) fn known_delays(&self) -> Value {
        lock(&self.delays)
            .iter()
            .map(|(id, delay)| {
                let entry = match delay {
                    Some(delay) => serde_json::json!({ "delayMs": delay }),
                    None => serde_json::json!({}),
                };
                (id.clone(), entry)
            })
            .collect::<serde_json::Map<String, Value>>()
            .into()
    }

    pub(super) fn select_fastest_node(&self) -> Result<OperationResult, String> {
        let nodes = self.backend().node_list();
        let (id, delay) = engine::fastest_node(&nodes, DELAY_URL).ok_or_else(|| {
            refusal::coded("error.no_delay_answer", "no node answered the delay test")
        })?;
        let switched = self.backend().switch_node(&id)?;
        // Switching to a node of another subscription whose policy groups choose names that subscription.
        let node = switched
            .params
            .get("node")
            .or_else(|| switched.params.get("name"))
            .cloned()
            .unwrap_or_default();
        Ok(OperationResult::coded(
            "fastest.selected_delay",
            format!("{} ({})", switched.message, format_delay(delay)),
        )
        .with("node", node)
        .with("delay", format_delay(delay)))
    }

    pub(super) fn create_diagnostics(&self) -> Result<SavedFileResult, String> {
        let section = self.health.diagnostics();
        // Android: the app's own directory is out of the user's reach, so the report goes to Downloads.
        if self.platform.has_system_vpn() {
            let report = self.backend().diagnostics_report(&section);
            let name = format!("anixops-net-diagnostics-{}.log", unix_seconds());
            let saved = self.platform.save_to_downloads(&name, &report)?;
            return Ok(SavedFileResult {
                message: format!("Diagnostics report saved to {saved}"),
                code: Some("diagnostics.saved"),
                params: [("path", saved.clone())].into_iter().collect(),
                location: Some(saved),
                ..SavedFileResult::default()
            });
        }
        self.backend()
            .diagnostics(&section)
            .map(|result| SavedFileResult {
                message: result.message,
                code: result.code,
                params: result.params,
                ..SavedFileResult::default()
            })
    }

    pub(super) fn set_crash_reports(&self, enabled: bool) -> Result<OperationResult, String> {
        self.health
            .set_crash_reports(enabled)
            .map_err(|error| format!("the setting could not be saved: {error}"))?;
        Ok(if enabled {
            OperationResult::coded("crash_reports.on", "Crash reports on")
        } else {
            OperationResult::coded(
                "crash_reports.off",
                "Crash reports off; kept reports deleted",
            )
        })
    }

    /// Turns the local Prometheus endpoint on or off (off by default).
    pub(super) fn set_metrics(&self, enabled: bool) -> Result<OperationResult, String> {
        self.health
            .set_metrics(enabled)
            .map_err(|error| format!("the setting could not be saved: {error}"))?;
        Ok(if enabled {
            OperationResult::coded("metrics.on", "Prometheus metrics on")
        } else {
            OperationResult::coded("metrics.off", "Prometheus metrics off")
        })
    }

    pub(super) fn import_subscription(&self, location: &str) -> Result<OperationResult, String> {
        let location = location.trim();
        if location.is_empty() {
            return Err(refusal::coded(
                "error.import_input_required",
                "enter a subscription link, share links or a file path",
            ));
        }
        let label = if location.contains("://") && !location.starts_with("http") {
            PASTED_LOCATION.to_string()
        } else {
            location.to_string()
        };
        let (content, meta) = fetch(location, !self.shared_service)?;
        let mut backend = self.backend();
        let result = backend.import(&label, &content)?;
        backend.record_response(None, meta)?;
        Ok(result)
    }

    /// Imports a file the window read as the user (`import_subscription_text`): a core in a system service
    /// never opens a path a window names. `name` is the file's name, kept as the source's label; the source
    /// cannot be updated, as one imported from a path could not.
    pub(super) fn import_subscription_text(
        &self,
        name: &str,
        content: &str,
    ) -> Result<OperationResult, String> {
        if content.len() as u64 > MAX_SUBSCRIPTION_FILE_BYTES {
            return Err(too_large());
        }
        self.backend().import(&file_label(name), content)
    }

    /// Downloads source `id` again outside the lock and records the result.
    pub(super) fn refresh_source(
        &self,
        id: &str,
        location: &str,
    ) -> Result<OperationResult, String> {
        // Only links are updated: a source from a file or pasted links has no location to read again.
        let (content, meta) = match fetch(location, false) {
            Ok((content, meta)) => (Ok(content), Some(meta)),
            Err(error) => (Err(error), None),
        };
        let mut backend = self.backend();
        let result = backend.finish_refresh(id, content)?;
        if let Some(meta) = meta {
            backend.record_response(Some(id), meta)?;
        }
        Ok(result)
    }

    /// Changes the plugin library outside the lock, then applies it to a running engine. `change` answers what
    /// was changed, coded; the window words that, then what it did to the connection (`follow`).
    pub(super) fn change_plugins<F>(&self, change: F) -> Result<OperationResult, String>
    where
        F: FnOnce(&Path) -> Result<OperationResult, String>,
    {
        let directory = self.backend().plugins_dir();
        let redirects = self.backend().plugin_redirects();
        let changed = change(&directory)?;
        // Redirects need no HTTPS decryption: a running engine takes a changed list either way.
        let redirected = redirects != self.backend().plugin_redirects();
        let applied = self.backend().plugins_changed(redirected)?;
        Ok(OperationResult {
            message: format!("{}; {}", changed.message, applied.message),
            follow: applied.code,
            note: applied.note,
            ..changed
        })
    }

    /// What importing `plugin` did. A new plugin is saved off and changes nothing the engine runs; one that
    /// replaced a plugin which was on is applied like any other change.
    pub(super) fn plugin_imported(
        &self,
        plugin: &plugins::PluginSummary,
    ) -> Result<OperationResult, String> {
        let result = plugin_imported(plugin);
        if plugin.enabled || plugin.replaced_one_on {
            return self.change_plugins(move |_| Ok(result));
        }
        Ok(result)
    }
}
