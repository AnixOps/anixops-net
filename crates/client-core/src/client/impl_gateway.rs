use super::*;

impl Client {
    /// The host side of the gateway: the interfaces and settings of this machine. `None` where the platform has no
    /// gateway mode.
    #[cfg(target_os = "linux")]
    fn gateway_host() -> Option<Box<dyn crate::backend::gateway::Host>> {
        Some(Box::new(crate::backend::gateway_linux::LinuxHost))
    }

    #[cfg(windows)]
    fn gateway_host() -> Option<Box<dyn crate::backend::gateway::Host>> {
        Some(Box::new(crate::backend::gateway_windows::WindowsHost))
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn gateway_host() -> Option<Box<dyn crate::backend::gateway::Host>> {
        None
    }

    fn gateway_conditions(&self) -> crate::backend::gateway::Conditions {
        let backend = self.backend();
        crate::backend::gateway::Conditions {
            connected: backend.engine_running(),
            tun: backend.tun_engine_up(),
        }
    }

    /// What the gateway page shows (`gateway_status`).
    pub fn gateway_status(&self) -> Result<Value, String> {
        let host = Self::gateway_host().ok_or_else(|| UNAVAILABLE.to_string())?;
        self.gateway_reconcile();
        let conditions = self.gateway_conditions();
        // The firewall tools can take seconds: they run after the gateway's lock is let go.
        let (mut status, ask) =
            lock(&self.gateway).status_without_firewall(host.as_ref(), conditions);
        if let Some((lans, tunnels)) = ask {
            status.firewall = host.firewall(&lans, &tunnels);
        }
        Ok(status.to_json())
    }

    /// Turns the gateway on or off (`set_gateway`) and answers the status.
    pub fn set_gateway(&self, on: bool) -> Result<Value, String> {
        let host = Self::gateway_host().ok_or_else(|| UNAVAILABLE.to_string())?;
        self.backend().log(
            LogLevel::Info,
            &format!("gateway mode switch to {on} asked"),
        );
        let generation = self.gateway_generation.load(Ordering::Acquire);
        let result = if on {
            // Checked again with the gateway's lock held: a teardown (`gateway_off`) holds it while it bumps the
            // generation, so either it ran before this check and the generation shows it, or it runs after the gateway
            // is on and puts everything back.
            let mut gateway = lock(&self.gateway);
            let reason = if self.gateway_generation.load(Ordering::Acquire) != generation {
                Some("not_connected")
            } else {
                self.gateway_conditions().reason(host.privileged())
            };
            match reason {
                Some("not_connected") => Err(refusal::coded(
                    "error.gateway_not_connected",
                    "connect first: gateway mode needs a connection",
                )),
                Some("needs_tun") => Err(refusal::coded(
                    "error.gateway_needs_tun",
                    "gateway mode needs TUN mode",
                )),
                Some(_) => Err(refusal::coded(
                    "error.gateway_no_privilege",
                    "this program may not change the forwarding settings",
                )),
                None => gateway.enable(host.as_ref()),
            }
        } else {
            lock(&self.gateway).disable(host.as_ref())
        };
        let (level, outcome) = match &result {
            Ok(()) => (LogLevel::Info, format!("gateway mode switch to {on} done")),
            Err(error) => (
                LogLevel::Error,
                format!("gateway mode switch to {on} refused: {error}"),
            ),
        };
        self.backend().log(level, &outcome);
        result?;
        self.gateway_status()
    }

    /// Puts everything the gateway changed back (a disconnect, a TUN switch, the end of the service).
    pub(super) fn gateway_off(&self) {
        let Some(host) = Self::gateway_host() else {
            return;
        };
        let result = {
            let mut gateway = lock(&self.gateway);
            self.gateway_generation.fetch_add(1, Ordering::AcqRel);
            gateway.disable(host.as_ref())
        };
        if let Err(error) = result {
            self.backend().log(LogLevel::Error, &error);
        }
    }

    /// Ends the gateway when what it needs is gone (the engine stopped, TUN mode went off), takes up what a crash left,
    /// and applies it anew when the local interfaces or the TUN device changed.
    fn gateway_reconcile(&self) {
        let Some(host) = Self::gateway_host() else {
            return;
        };
        let conditions = self.gateway_conditions();
        let outcome = {
            let mut gateway = lock(&self.gateway);
            if !gateway.is_on() && !gateway.leftovers() {
                return;
            }
            if gateway.is_on() && conditions.reason(host.privileged()).is_none() {
                gateway.keep(host.as_ref()).map(|_| ())
            } else {
                gateway.disable(host.as_ref())
            }
        };
        if let Err(error) = outcome {
            self.backend().log(LogLevel::Error, &error);
        }
    }

    pub(super) fn start_gateway_watch(self: &Arc<Self>) {
        if Self::gateway_host().is_none() {
            return;
        }
        let client = self.clone();
        let _ = thread::Builder::new()
            .name("gateway".into())
            .spawn(move || loop {
                client.gateway_reconcile();
                thread::sleep(Duration::from_secs(2));
            });
    }
}
