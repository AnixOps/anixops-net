use super::*;

impl Client {
    /// Where the platform carries traffic through a system VPN, or the desktop is in TUN mode, opens it
    /// first so the engine has its TUN device.
    pub(super) fn open_tunnel(&self) -> Result<(), String> {
        if self.platform.has_system_vpn() {
            return self.open_system_tunnel();
        }
        if !self.backend().tun_mode() {
            return Ok(());
        }
        self.open_helper_tunnel()
    }

    /// Linux desktop TUN mode: the polkit helper makes the device (the desktop asks for the administrator
    /// password) and the engine runs on it. A device already open is kept.
    #[cfg(target_os = "linux")]
    fn open_helper_tunnel(&self) -> Result<(), String> {
        if engine::tunnel_attached() {
            return Ok(());
        }
        self.backend().stop_engine();
        // Fake-IP needs the system's DNS queries to reach the engine through the device.
        let fake_ip = desktop_dns::custom::current().is_ok_and(|saved| saved.fake_ip);
        let (fd, dns_warning) =
            crate::backend::tun_helper::open(TunnelInterface::proxy().mtu, fake_ip)?;
        // A failed DNS step leaves the TUN up; Fake-IP is then not in effect (`tun_helper::fake_ip_in_effect`).
        if let Some(warning) = dns_warning {
            self.backend().log(app_log::Level::Warn, &warning);
        }
        engine::attach_tunnel(fd);
        Ok(())
    }

    /// Windows TUN mode: nothing to open ahead, the engine makes its own Wintun adapter when it starts
    /// (`backend::tun`). The core runs in the system service, which may create one.
    #[cfg(windows)]
    fn open_helper_tunnel(&self) -> Result<(), String> {
        if engine::tunnel_attached() {
            return Ok(());
        }
        self.clear_mesh_leftovers();
        self.backend().stop_engine();
        engine::attach_tunnel();
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn open_helper_tunnel(&self) -> Result<(), String> {
        Err(UNAVAILABLE.to_string())
    }

    /// Keeps a live descriptor; one whose VPN was taken away (another VPN, or the system settings) is dropped
    /// and the VPN opened again.
    /// The interface the engine ran for the mesh alone on carries only the mesh routes: it is opened again for
    /// the proxy.
    #[cfg(target_os = "android")]
    fn open_system_tunnel(&self) -> Result<(), String> {
        let was_mesh_only = self.backend().stop_mesh_only();
        if engine::tunnel_attached() && !was_mesh_only {
            return Ok(());
        }
        self.backend().stop_engine();
        let fd = self.platform.open_tunnel(&TunnelInterface::proxy())?;
        engine::attach_tunnel(fd);
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn open_system_tunnel(&self) -> Result<(), String> {
        Err("this platform has no system VPN".to_string())
    }

    /// Stops the engine and closes the system VPN, if the platform has one, or the desktop's TUN mode device. With
    /// a mesh network joined, the system VPN stays for the mesh alone instead ([`Client::open_mesh_only`]).
    pub(super) fn close_tunnel(&self) {
        self.gateway_off();
        if self.platform.has_system_vpn() {
            let mesh_only = {
                let mut backend = self.backend();
                backend.stop_engine();
                backend.stop_mesh_only();
                backend.wants_mesh_only()
            };
            if mesh_only && self.open_mesh_only().is_ok() {
                return;
            }
            self.release_system_tunnel();
        } else if self.backend().tun_mode() {
            self.backend().stop_engine();
        }
        // Windows, Linux: the proxy is off, so a joined network runs on the engine for the mesh alone.
        self.settle_mesh(true);
    }

    /// Lets go of the system VPN's descriptor and closes the VPN; while the Wi-Fi rules are on, the platform keeps
    /// what lets them connect again ([`Platform::close_tunnel_for_rules`]).
    pub(super) fn release_system_tunnel(&self) {
        let rules_on = {
            let mut backend = self.backend();
            backend.stop_engine();
            backend.on_demand_enabled()
        };
        if rules_on {
            self.platform.close_tunnel_for_rules();
        } else {
            self.platform.close_tunnel();
        }
    }

    /// Opens the system VPN for the mesh alone, with no routes until the engine names them, and starts the engine
    /// for it; the routes then follow the engine ([`Client::watch_mesh_routes`]). A failure is logged.
    #[cfg(target_os = "android")]
    pub(super) fn open_mesh_only(&self) -> Result<(), String> {
        let interface = TunnelInterface::mesh(None);
        // The directory where the engine keeps the address it chose, asked once for this start; without one the engine
        // holds no automatic address and the start goes on (the mesh page shows the network as unavailable).
        let state_dir = match self.platform.mesh_state_dir() {
            Ok(dir) if std::path::Path::new(&dir).is_absolute() => {
                Some(std::path::PathBuf::from(dir))
            }
            Ok(_) => {
                self.backend().log(
                    app_log::Level::Warn,
                    "mesh only: the directory for the engine's own address is not an absolute path",
                );
                None
            }
            Err(error) => {
                self.backend().log(
                    app_log::Level::Warn,
                    &format!("mesh only: no directory for the engine's own address: {error}"),
                );
                None
            }
        };
        let started = self.platform.open_tunnel(&interface).and_then(|fd| {
            engine::attach_tunnel(fd);
            self.backend().start_mesh_only(state_dir)
        });
        match &started {
            Ok(()) => self.watch_mesh_routes(interface),
            Err(error) => self.backend().log(
                app_log::Level::Error,
                &format!("mesh only: the VPN did not open: {error}"),
            ),
        }
        started
    }

    /// Windows and Linux open no system VPN ([`Platform::has_system_vpn`]): the engine for the mesh alone makes its own
    /// adapter or device ([`Client::settle_mesh`]).
    #[cfg(not(target_os = "android"))]
    pub(super) fn open_mesh_only(&self) -> Result<(), String> {
        Err("this platform has no system VPN".to_string())
    }

    /// Connects, through the system VPN where the platform has one; a failed start closes that VPN again.
    pub(super) fn connect_through_tunnel(&self) -> Result<OperationResult, String> {
        let result = {
            // The proxy's engine takes the adapter of the one for the mesh alone: it is not started again meanwhile
            // ([`Client::settle_mesh`]); a failed connect settles it below, once this is let go.
            #[cfg(any(target_os = "linux", windows))]
            let _connecting = Connecting::enter(&self.mesh_connecting);
            if let Err(error) = self.open_tunnel() {
                self.backend().record_error(&error);
                return Err(error);
            }
            self.backend().connect()
        };
        if result.is_err() {
            self.close_tunnel();
        }
        result
    }

    /// One try at starting the engine again after an unexpected stop. `since` is the disconnect count when it
    /// stopped. Before the tunnel is opened and again, in one step with the start, before the connection is made,
    /// it is checked that the user has not disconnected meanwhile and the setting is still on; otherwise nothing
    /// is started and a tunnel opened for it is closed again. `open` makes the tunnel (a value, for tests).
    pub(super) fn recover_once(
        &self,
        since: u64,
        open: &dyn Fn(&Client) -> Result<(), String>,
    ) -> Recovery {
        {
            let backend = self.backend();
            if !backend.recovery_allowed(since) {
                return Recovery::Abandoned;
            }
            if backend.engine_running() {
                return Recovery::Done;
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        let _connecting = Connecting::enter(&self.mesh_connecting);
        if let Err(error) = open(self) {
            self.backend().record_error(&error);
            self.close_tunnel();
            return if self.backend().recovery_allowed(since) {
                Recovery::Failed
            } else {
                Recovery::Abandoned
            };
        }
        let result = self.backend().connect_for_recovery(since);
        match result {
            None => {
                // The user disconnected (or switched recovery off) while the tunnel was being opened.
                self.close_tunnel();
                Recovery::Abandoned
            }
            Some(Ok(_)) => Recovery::Done,
            Some(Err(_)) => {
                self.close_tunnel();
                Recovery::Failed
            }
        }
    }

    /// Turns desktop TUN mode on or off. Disconnected, the switch is saved for the next connection. Connected,
    /// it is saved and the connection is opened again the new way as one step; when that does not work (the
    /// adapter cannot be made, the password is refused), the switch goes back and the connection is opened
    /// again the way it was, and the refusal says why.
    pub fn set_tun_mode(&self, on: bool) -> Result<OperationResult, String> {
        // The app log says what was asked and how it ended, so a switch that did not take explains itself.
        self.backend()
            .log(LogLevel::Info, &format!("TUN mode switch to {on} asked"));
        // The device is made again: the gateway goes off first, and is switched on again by the user.
        self.gateway_off();
        let result = self.switch_tun_mode(on, &Client::open_tunnel);
        let outcome = match &result {
            Ok(done) => format!("TUN mode switch to {on} done: {}", done.message),
            Err(error) => format!("TUN mode switch to {on} refused: {error}"),
        };
        let level = if result.is_ok() {
            LogLevel::Info
        } else {
            LogLevel::Error
        };
        self.backend().log(level, &outcome);
        result
    }

    /// [`Client::set_tun_mode`] with the step that opens the TUN device as a value, so that a test makes it fail.
    pub(super) fn switch_tun_mode(
        &self,
        on: bool,
        open: &dyn Fn(&Client) -> Result<(), String>,
    ) -> Result<OperationResult, String> {
        let _switching = lock(&self.tun_switch);
        let previous = {
            let mut backend = self.backend();
            if !backend.engine_running() {
                return backend.set_tun_mode(on);
            }
            backend.tun_mode()
        };
        let applied = || {
            if on {
                OperationResult::coded("tun.on", "TUN mode is on")
            } else {
                OperationResult::coded("tun.off", "TUN mode is off")
            }
        };
        if previous == on {
            return Ok(applied());
        }
        self.backend().stage_tun_mode(on)?;
        let cause = match self.reconnect_for_tun(on, open) {
            Ok(()) => return Ok(applied()),
            Err(cause) => cause,
        };
        // The switch goes back and the connection runs on as it was.
        let mut restored = self.backend().stage_tun_mode(previous);
        if restored.is_ok() {
            restored = self.reconnect_for_tun(previous, open);
        }
        let cause = refusal::split(&cause).map_or(cause.as_str(), |(_, english)| english);
        let (code, message) = match (on, restored) {
            (true, Ok(())) => (
                "error.tun_on_failed",
                format!("TUN mode could not be turned on, the connection is as before: {cause}"),
            ),
            (false, Ok(())) => (
                "error.tun_off_failed",
                format!("TUN mode could not be turned off, the connection is as before: {cause}"),
            ),
            (_, Err(again)) => (
                "error.tun_switch_lost",
                format!("TUN mode could not be switched ({cause}), and the connection did not come back: {again}"),
            ),
        };
        if code == "error.tun_switch_lost" {
            self.backend().record_error(&message);
        }
        Err(refusal::coded(code, message))
    }

    /// Stops the running engine and starts it again the way `to_tun` says: the TUN device opened first, or none.
    fn reconnect_for_tun(
        &self,
        to_tun: bool,
        open: &dyn Fn(&Client) -> Result<(), String>,
    ) -> Result<(), String> {
        self.backend().stop_for_tun_switch(to_tun);
        let result = open(self).and_then(|()| self.backend().connect().map(|_| ()));
        if result.is_err() {
            self.close_tunnel();
        }
        result
    }
}
