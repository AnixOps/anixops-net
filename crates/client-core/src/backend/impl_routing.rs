use super::*;
use desktop_dns::redirects::{
    Draft as RedirectDraft, Entry as RedirectEntry, Redirects, View as Redirect,
};

impl Backend {
    /// Switches the routing mode. A running engine restarts on it.
    pub fn set_routing_mode(&mut self, mode: RoutingMode) -> Result<OperationResult, String> {
        let previous = self.state.routing_mode;
        self.state.routing_mode = mode;
        if let Err(error) = self.restart_if_running() {
            self.state.routing_mode = previous;
            return Err(error);
        }
        self.save()?;
        done(
            match mode {
                RoutingMode::Rule => "routing.set_rule",
                RoutingMode::Global => "routing.set_global",
                RoutingMode::Direct => "routing.set_direct",
            },
            format!("Routing mode set to {}", mode.as_str()),
        )
    }

    /// Switches the DNS choice. A running engine restarts on it.
    pub fn set_dns_preset(&mut self, preset: DnsPreset) -> Result<OperationResult, String> {
        let previous = self.state.dns_preset;
        self.state.dns_preset = preset;
        if let Err(error) = self.restart_if_running() {
            self.state.dns_preset = previous;
            return Err(error);
        }
        self.save()?;
        done(
            match preset.as_str() {
                "system" => "dns.set_system",
                "encrypted" => "dns.set_encrypted",
                _ => "dns.set_custom",
            },
            format!("DNS set to {}", preset.as_str()),
        )
    }

    /// The "自定义" DNS text and the Fake-IP switch as saved.
    pub fn custom_dns(&self) -> Result<desktop_dns::custom::DnsText, String> {
        desktop_dns::custom::text()
    }

    /// Checks and saves the "自定义" DNS text and the Fake-IP switch. A running engine restarts when the custom
    /// choice is selected or Fake-IP changed; otherwise the text is kept for later.
    pub fn save_custom_dns(
        &mut self,
        text: &desktop_dns::custom::DnsText,
    ) -> Result<OperationResult, String> {
        // Fake-IP is offered on every platform. It answers DNS with addresses from 198.18.0.0/15 only when the
        // system's queries reach the engine, which is so in TUN mode (Windows announces the engine as the
        // adapter's DNS server and blocks DNS elsewhere; Linux points systemd-resolved at it when the device is
        // opened with Fake-IP on) and in the mobile VPNs. With the system proxy applications send domain names
        // themselves, so the switch is accepted but does nothing there, and the proxy keeps working as before.
        let settings = text.parse().map_err(|english| dns_refusal(text, english))?;
        let fake_ip_changed = !matches!(desktop_dns::custom::current(), Ok(saved) if saved.fake_ip == settings.fake_ip);
        let in_use = self.state.dns_preset == DnsPreset::Custom || fake_ip_changed;
        desktop_dns::custom::replace(text, || {
            // Without a profile there is nothing to check the settings against yet.
            if self.envelope_with_rules(&[]).is_ok() {
                let envelope = self.envelope()?;
                mesh::check_envelope(&envelope, |error| {
                    format!("the engine rejected the DNS settings: {error}")
                })?;
            }
            Ok(())
        })?;
        let missing = self.missing_dns_rule_sets(&settings);
        let (code, message) = if in_use && self.restart_if_running()? {
            (
                "dns.settings_saved_restarted",
                "DNS settings saved; the engine restarted with them",
            )
        } else if in_use {
            ("dns.settings_saved_next", "DNS settings saved")
        } else {
            (
                "dns.settings_saved_custom",
                "DNS settings saved; choose Custom to use them",
            )
        };
        if missing.is_empty() {
            return done(code, message);
        }
        Ok(dns_rule_sets_missing(&missing).followed_by(code, message))
    }

    /// The `RULE-SET` names of the DNS settings the rule-mode profile does not define: their lines are left out of
    /// the engine's DNS, which saving says. None in direct mode or debug mode, where no rule set is meant to be.
    fn missing_dns_rule_sets(&self, settings: &desktop_dns::custom::DnsSettings) -> Vec<String> {
        if self.state.direct_egress || self.state.routing_mode != RoutingMode::Rule {
            return Vec::new();
        }
        self.envelope_with_rules(&desktop_dns::rules::load_lines(&self.my_rules_path()))
            .ok()
            .and_then(|envelope| serde_json::from_str::<Value>(&envelope).ok())
            .map(|envelope| settings.missing_rule_sets(&envelope))
            .unwrap_or_default()
    }

    /// Whether a connect opens the TUN device first (desktop TUN mode).
    pub fn tun_mode(&self) -> bool {
        self.state.tun_mode
    }

    /// Turns desktop TUN mode (Linux, Windows) on or off while disconnected: the next connection opens (or
    /// skips) the device. While the engine runs, the device belongs to the engine, so the switch goes through
    /// `Client::set_tun_mode`, which reconnects as one step; this refuses it.
    pub fn set_tun_mode(&mut self, on: bool) -> Result<OperationResult, String> {
        if self.engine.is_running() {
            return Err(refusal::coded(
                "error.disconnect_first",
                "Disconnect before switching TUN mode",
            ));
        }
        self.state.tun_mode = on;
        self.save()?;
        if !on {
            done(
                "tun.off_next",
                "TUN mode is off; the next connection uses the system proxy",
            )
        } else if cfg!(windows) {
            done(
                "tun.on_next",
                "TUN mode is on; the next connection carries every application",
            )
        } else {
            done(
                "tun.on_next_password",
                "TUN mode is on; the next connection asks for the administrator password",
            )
        }
    }

    /// Saves the TUN mode switch for a running engine that `Client::set_tun_mode` is about to reconnect, or puts
    /// the earlier value back when that did not work. The saved file is the one that changes; a failed save
    /// leaves the switch as it was.
    pub fn stage_tun_mode(&mut self, on: bool) -> Result<(), String> {
        let previous = self.state.tun_mode;
        self.state.tun_mode = on;
        if let Err(error) = self.save() {
            self.state.tun_mode = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Stops the engine for a TUN mode switch that connects again at once: capture is kept as a session, no
    /// "stopped unexpectedly" notice follows, and a system proxy left in place is given back where the
    /// connection goes on through the TUN device (the engine has no local proxy to point it at then).
    pub fn stop_for_tun_switch(&mut self, to_tun: bool) {
        self.stop_engine();
        self.disconnect_watch.disconnected();
        if to_tun {
            // A failure is logged and kept by `restore_proxy`; the switch goes on.
            let _ = self.restore_proxy();
        }
    }

    /// Lets a test engine listen on any free port: tests run side by side.
    #[cfg(test)]
    pub(crate) fn listen_on_any_port(&mut self) {
        self.state.listen_port = 0;
    }

    /// Runs the engine on a test's own envelope, past the ones the client builds.
    #[cfg(test)]
    pub(crate) fn start_envelope(&mut self, envelope: &str) -> Result<(), String> {
        self.engine.start(envelope, "direct", 0).map(|_| ())
    }

    /// Turns QUIC blocking on or off. A running engine restarts on it.
    pub fn set_block_quic(&mut self, on: bool) -> Result<OperationResult, String> {
        let previous = self.state.block_quic;
        self.state.block_quic = on;
        if let Err(error) = self.restart_if_running() {
            self.state.block_quic = previous;
            return Err(error);
        }
        self.save()?;
        if on {
            done("quic.blocked", "QUIC is blocked")
        } else {
            done("quic.allowed", "QUIC is allowed")
        }
    }

    /// What importing the selected subscription's rules left out ([`engine::routing_warnings`]), for the rules
    /// page; empty without a subscription or when its text cannot be read.
    pub fn routing_warnings(&self) -> Vec<String> {
        let Some(source) = self.state.selected_source() else {
            return Vec::new();
        };
        let Ok(content) = self.store.read_source(&source.id) else {
            return Vec::new();
        };
        match engine::parse_nodes(&content) {
            Ok(nodes) => engine::routing_warnings(&content, &nodes),
            Err(_) => Vec::new(),
        }
    }

    /// The data lists the user added for `GEOIP` and `IP-ASN` rules, by name.
    pub fn data_sources(&self) -> Vec<desktop_dns::data_sources::DataSource> {
        desktop_dns::data_sources::current()
    }

    /// Adds the data list `name` (`geoip-<cc>` or `asn-<number>`) at `url`, or points it at `url`.
    pub fn save_data_source(&mut self, name: &str, url: &str) -> Result<OperationResult, String> {
        let next =
            desktop_dns::data_sources::setting(&desktop_dns::data_sources::current(), name, url)?;
        self.replace_data_sources(&next)
    }

    /// Removes the data list `name`.
    pub fn remove_data_source(&mut self, name: &str) -> Result<OperationResult, String> {
        let next = desktop_dns::data_sources::removing(&desktop_dns::data_sources::current(), name);
        self.replace_data_sources(&next)
    }

    /// Saves `next` once the engine accepts it, as for the redirects; a running engine restarts with it and
    /// downloads the new lists.
    fn replace_data_sources(
        &mut self,
        next: &[desktop_dns::data_sources::DataSource],
    ) -> Result<OperationResult, String> {
        let restarted = desktop_dns::data_sources::replace(next, || {
            if self.envelope_with_rules(&[]).is_ok() {
                let envelope = self.envelope()?;
                mesh::check_envelope(&envelope, |error| {
                    format!("the engine rejected the data lists: {error}")
                })?;
            }
            self.restart_if_running()
        })?;
        if restarted {
            done(
                "data_lists.downloading",
                "Data lists saved; the engine is downloading them",
            )
        } else {
            done(
                "data_lists.next",
                "Data lists saved; they download on the next connection",
            )
        }
    }

    /// The client's data folder.
    pub(crate) fn data_dir(&self) -> std::path::PathBuf {
        self.store.dir().to_path_buf()
    }

    /// The names given to local network devices for `DEVICE-NAME` rules, by address.
    pub fn devices(&self) -> Vec<desktop_dns::devices::Device> {
        desktop_dns::devices::current()
    }

    /// Calls the device at `address` `name`, replacing its earlier name.
    pub fn save_device(&mut self, address: &str, name: &str) -> Result<OperationResult, String> {
        let next = desktop_dns::devices::setting(&desktop_dns::devices::current(), address, name)?;
        self.replace_devices(&next)
    }

    /// Forgets the name of the device at `address`.
    pub fn remove_device(&mut self, address: &str) -> Result<OperationResult, String> {
        let next = desktop_dns::devices::removing(&desktop_dns::devices::current(), address);
        self.replace_devices(&next)
    }

    /// The name of a machine behind an advertised mesh subnet, removed when `name` is empty. It is saved with the
    /// other device names, and a running engine is not restarted (which would drop the mesh): the engine, and with it
    /// `DEVICE-NAME` rules, gets it only when it next restarts.
    pub fn name_subnet_device(&mut self, address: &str, name: &str) -> Result<(), String> {
        let current = desktop_dns::devices::current();
        let next = if name.trim().is_empty() {
            desktop_dns::devices::removing(&current, address)
        } else {
            desktop_dns::devices::setting(&current, address, name)?
        };
        desktop_dns::devices::replace(&next, || Ok(()))
    }

    /// Saves `next` once the engine accepts it, as for the data lists; a running engine restarts with it.
    fn replace_devices(
        &mut self,
        next: &[desktop_dns::devices::Device],
    ) -> Result<OperationResult, String> {
        let restarted = desktop_dns::devices::replace(next, || {
            if self.envelope_with_rules(&[]).is_ok() {
                let envelope = self.envelope()?;
                mesh::check_envelope(&envelope, |error| {
                    format!("the engine rejected the device names: {error}")
                })?;
            }
            self.restart_if_running()
        })?;
        if restarted {
            done(
                "devices.restarted",
                "Device names saved; the engine restarted with them",
            )
        } else {
            done(
                "devices.next",
                "Device names saved; they apply on the next connection",
            )
        }
    }

    /// The destination rewrites, as the window lists them.
    pub fn traffic_redirects(&self) -> Vec<Redirect> {
        desktop_dns::redirects::views(&desktop_dns::redirects::current())
    }

    /// Adds a rewrite from the editor's fields, or changes the one with id `replacing`.
    pub fn add_redirect(
        &mut self,
        draft: &RedirectDraft,
        replacing: Option<&str>,
    ) -> Result<OperationResult, String> {
        let next = desktop_dns::redirects::current().adding(draft, replacing)?;
        self.replace_redirects(true, |check| desktop_dns::redirects::replace(&next, check))
    }

    /// Saves the list as the window changed it: switches, order and deletions.
    pub fn save_redirects(
        &mut self,
        entries: Vec<RedirectEntry>,
    ) -> Result<OperationResult, String> {
        let next = Redirects { entries }.checked()?;
        self.replace_redirects(true, |check| desktop_dns::redirects::replace(&next, check))
    }

    /// Runs `save` (which keeps the redirects or the environments only when the check it is given passes) with
    /// that check: the engine's, against the profile when there is one, then, with `restart`, a restart of a
    /// running engine with the new lines. A refused change leaves the saved file as it was.
    pub(super) fn replace_redirects(
        &mut self,
        restart: bool,
        save: impl FnOnce(&mut dyn FnMut() -> Result<bool, String>) -> Result<bool, String>,
    ) -> Result<OperationResult, String> {
        let restarted = save(&mut || {
            if self.envelope_with_rules(&[]).is_ok() {
                let envelope = self.envelope()?;
                mesh::check_envelope(&envelope, |error| {
                    format!("the engine rejected the redirects: {error}")
                })?;
            }
            if restart {
                self.restart_if_running()
            } else {
                Ok(false)
            }
        })?;
        if restarted {
            done("redirects.applied", "Redirects saved and applied")
        } else {
            done(
                "redirects.next",
                "Redirects saved; they apply on the next connection",
            )
        }
    }

    /// Runs debug mode's node-less profile (`on`) or the nodes and rules again. A running engine restarts on it.
    pub fn set_direct_egress(&mut self, on: bool) -> Result<OperationResult, String> {
        if self.state.direct_egress == on {
            return done("egress.unchanged", "Egress unchanged");
        }
        let previous = self.state.direct_egress;
        self.state.direct_egress = on;
        if let Err(error) = self.restart_if_running() {
            self.state.direct_egress = previous;
            return Err(error);
        }
        self.save()?;
        if on {
            done("egress.direct", "Traffic leaves directly")
        } else {
            done("egress.node", "Traffic leaves through the selected node")
        }
    }
}
