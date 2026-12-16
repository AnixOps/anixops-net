use super::*;

impl Backend {
    pub(super) fn notifications_path(&self) -> PathBuf {
        self.store.dir().join("notifications.json")
    }

    /// The notification switches, changed to `update` first when given; `language` (the window's) sets the
    /// language of the texts.
    pub fn notification_settings(
        &mut self,
        update: Option<NotificationSettings>,
        language: &str,
    ) -> Result<NotificationSettings, String> {
        let mut next = update.unwrap_or_else(|| self.notifications.clone());
        if !language.is_empty() {
            next.language = language.to_string();
        }
        if next != self.notifications {
            next.save(&self.notifications_path()).map_err(|error| {
                format!("the notification settings could not be saved: {error}")
            })?;
            self.notifications = next;
        }
        Ok(self.notifications.clone())
    }

    /// What to notify since the last call: an unexpected stop of the engine, and what scripts posted. Called
    /// every few seconds.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        let mut notices = std::mem::take(&mut self.pending_notices);
        notices.extend(self.engine_notices());
        notices
    }

    fn engine_notices(&mut self) -> Vec<Notice> {
        let running = self.engine.is_running();
        if self.disconnect_watch.stopped_unexpectedly(running) {
            self.log(LogLevel::Error, "the connection stopped unexpectedly");
            self.recover_pending = self.state.preferences.auto_recover_core;
            return self.notifications.disconnected(false).into_iter().collect();
        }
        if !running {
            return Vec::new();
        }
        self.engine
            .script_notifications()
            .map(|answer| self.notifications.script_notices(&answer))
            .unwrap_or_default()
    }

    pub(super) fn on_demand_path(&self) -> PathBuf {
        self.store.dir().join("on-demand.json")
    }

    /// The Wi-Fi rules, changed to `update` first when given; changed rules apply to the current network at
    /// the next sample.
    pub fn on_demand_settings(
        &mut self,
        update: Option<OnDemandSettings>,
    ) -> Result<OnDemandSettings, String> {
        if let Some(update) = update {
            let next = update
                .checked()
                .map_err(|name| format!("\"{name}\" is not a Wi-Fi name (1 to 32 bytes)"))?;
            if next != self.on_demand {
                next.save(&self.on_demand_path())
                    .map_err(|error| format!("the Wi-Fi rules could not be saved: {error}"))?;
                self.on_demand = next;
                self.on_demand_watch.reset();
            }
        }
        Ok(self.on_demand.clone())
    }

    pub fn on_demand_enabled(&self) -> bool {
        self.on_demand.enabled
    }

    /// Whether the proxy's engine runs on a TUN device: the gateway's precondition.
    #[cfg(any(target_os = "linux", windows))]
    pub fn tun_engine_up(&self) -> bool {
        self.engine.is_running() && self.state.tun_mode && engine::tunnel_attached()
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub fn tun_engine_up(&self) -> bool {
        false
    }

    /// Whether the engine runs, for the Wi-Fi rules to tell that a failed connect no longer needs a retry.
    pub fn engine_running(&self) -> bool {
        self.engine.is_running()
    }

    /// Forgets the network the Wi-Fi rules acted on last, so that a connect they started and that failed is tried
    /// again on the same network at the next sample.
    pub fn retry_on_demand(&mut self) {
        self.on_demand_watch.reset();
    }

    /// The notice when a connect the Wi-Fi rules started failed with `error`; logged too.
    pub fn on_demand_failed_notice(&self, error: &str) -> Option<Notice> {
        self.log(
            LogLevel::Error,
            &format!("Wi-Fi rules: connecting failed: {error}"),
        );
        self.notifications.on_demand_failed(error)
    }

    /// The notice when the Wi-Fi rules stopped trying to connect on this network after `failures` failed connects
    /// in a row (`on_demand::retry`), the last with `error`; logged too.
    pub fn on_demand_stopped_notice(&self, error: &str, failures: u32) -> Option<Notice> {
        self.log(
            LogLevel::Error,
            &format!(
                "Wi-Fi rules: connecting failed {failures} times in a row, stopped trying on this network: {error}"
            ),
        );
        self.notifications.on_demand_stopped(error, failures)
    }

    /// What the rules want on `network` when it is new and the connection is not already that way.
    pub fn on_demand_action(&mut self, network: Network) -> Option<OnDemandAction> {
        let running = self.engine.is_running();
        match self.on_demand_watch.observe(&self.on_demand, network)? {
            OnDemandAction::Connect if !running => {
                self.log(LogLevel::Info, "Wi-Fi rules: connecting");
                Some(OnDemandAction::Connect)
            }
            OnDemandAction::Disconnect if running => {
                self.log(LogLevel::Info, "Wi-Fi rules: disconnecting");
                Some(OnDemandAction::Disconnect)
            }
            _ => None,
        }
    }

    /// The notice for a failed automatic update of source `id`.
    /// The notice for a failed automatic update of source `id`: only the first failure since its last success,
    /// so a subscription that keeps failing is reported once rather than at every retry.
    pub fn subscription_failed_notice(&self, id: &str, error: &str) -> Option<Notice> {
        let failures = self
            .state
            .sources
            .iter()
            .find(|source| source.id == id)?
            .failures;
        if !subscription_meta::notify_failure(failures) {
            return None;
        }
        self.notifications
            .subscription_failed(&self.source_name(id), error)
    }

    pub(super) fn source_name(&self, id: &str) -> String {
        self.state
            .sources
            .iter()
            .find(|source| source.id == id)
            .map(|source| subscription_meta::display_name(source.name.as_deref(), &source.location))
            .unwrap_or_default()
    }
}
