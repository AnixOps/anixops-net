use super::*;
use desktop_mitm::Root;

impl Backend {
    fn mitm_dir(&self) -> PathBuf {
        self.store.dir().join("mitm")
    }

    /// Where the LAN share's proxy credentials are kept (`lan_share_auth`): the data folder itself.
    pub fn lan_share_dir(&self) -> PathBuf {
        self.store.dir().to_path_buf()
    }

    /// Opens the phone capture share in the engine that has just started, when the user switched it on: with the
    /// kept credentials, on the saved port. A share the engine refuses (the port is taken) stays off and says why
    /// in the log; the setting is kept for the next start.
    #[cfg(not(target_os = "android"))]
    pub(super) fn apply_lan_share(&self) {
        let dir = self.lan_share_dir();
        let setting = lan_share::load(&dir);
        if !setting.enabled {
            return;
        }
        let started = desktop_mitm::phone::start_request(u64::from(setting.port))
            .and_then(|request| {
                let auth = lan_share_auth::load(&dir)?;
                desktop_mitm::phone::authorized_start(&request, &auth)
            })
            .and_then(|request| self.engine.request(&request))
            .and_then(desktop_mitm::phone::started);
        if let Err(error) = started {
            self.log(LogLevel::Warn, &error);
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn apply_lan_share(&self) {}

    /// Saved capture sessions and, without a Secret Service, their key (`desktop_mitm::sessions`).
    pub fn capture_dir(&self) -> PathBuf {
        capture_dir(self.store.dir())
    }

    /// Where the HTTPS decryption root is kept, whether or not it exists yet.
    pub fn mitm_root(&self) -> Root {
        Root::at(&self.mitm_dir())
    }

    /// The redirect lines of the enabled plugins the user approved, after the test environment in use and the user's
    /// own, which count toward the same limit.
    pub fn plugin_redirects(&self) -> Vec<desktop_mitm::plugins::redirects::PluginRedirect> {
        let used = desktop_dns::environments::current()
            .lines(&desktop_dns::redirects::current())
            .len();
        desktop_mitm::plugins::redirects::listed(&self.plugins_dir(), used)
    }

    /// What capture keeps of each connection and direction, and what can be chosen.
    pub fn capture_limit(&self) -> capture_limit::CaptureLimitView {
        capture_limit::view(capture_limit::load(self.store.dir()))
    }

    pub(crate) fn save_capture_limit(&self, bytes: u64) -> Result<(), String> {
        capture_limit::save(self.store.dir(), bytes)
    }

    /// The folder of the imported plugin library.
    pub fn plugins_dir(&self) -> PathBuf {
        self.mitm_dir().join("plugins")
    }

    /// The HTTPS decryption root, generated on first use. The user trusts it by hand; the window never
    /// installs it in a trust store when decryption is turned on.
    pub fn ensure_mitm_root(&self) -> Result<Root, String> {
        Root::ensure(&self.mitm_dir())
    }

    /// The user's session, to ask without holding the backend: what it is asked may wait for the user.
    pub fn session(&self) -> Arc<dyn UserSession> {
        Arc::clone(&self.session)
    }

    /// Remembers that a user's own store trusts the root with this thumbprint, so that removing the client
    /// can take it out again (Windows: `anixops-net-service --purge`). One thumbprint per line.
    pub fn note_trusted_root(&self, thumbprint: &str) {
        let path = trusted_roots_path(self.store.dir());
        let known = std::fs::read_to_string(&path).unwrap_or_default();
        if known.lines().any(|line| line.trim() == thumbprint) {
            return;
        }
        if let Err(error) = std::fs::write(&path, format!("{known}{thumbprint}\n")) {
            self.log(
                LogLevel::Error,
                &format!("the trusted root could not be noted: {error}"),
            );
        }
    }

    /// The local port the mixed proxy listens on.
    pub fn listen_port(&self) -> u16 {
        self.state.listen_port
    }

    /// See [`Engine::probe_envelope`].
    pub fn probe_envelope(&self) -> Option<String> {
        self.engine.probe_envelope()
    }

    pub fn https_decryption(&self) -> bool {
        self.state.preferences.https_decryption
    }

    /// Replaces the generated root with the user's own CA and restarts a running engine that decrypts.
    pub fn import_mitm_root(
        &mut self,
        certificate_pem: &str,
        private_key_pem: &str,
    ) -> Result<OperationResult, String> {
        Root::import(&self.mitm_dir(), certificate_pem, private_key_pem)?;
        let restarted = self.state.preferences.https_decryption && self.restart_if_running()?;
        if restarted {
            done(
                "root.in_use",
                "Your root certificate is in use. Install it again on phones and other devices",
            )
        } else {
            done(
                "root.saved_next",
                "Your root certificate is saved; it is used the next time HTTPS decryption runs",
            )
        }
    }

    /// SHA-256 of the HTTPS decryption root, when there is one.
    pub fn mitm_root_fingerprint(&self) -> Option<String> {
        let root = self.mitm_root();
        if root.exists() {
            root.fingerprint().ok()
        } else {
            None
        }
    }

    /// Turns HTTPS decryption on or off and restarts a running engine with it.
    pub fn set_https_decryption(&mut self, enabled: bool) -> Result<OperationResult, String> {
        if enabled {
            self.ensure_mitm_root()?;
        }
        self.state.preferences.https_decryption = enabled;
        self.save()?;
        let restarted = self.restart_if_running()?;
        let (code, message) = match (enabled, restarted) {
            (true, true) => ("mitm.on", "HTTPS decryption is on"),
            (true, false) => (
                "mitm.on_next",
                "HTTPS decryption is on; it starts with the next connection",
            ),
            (false, _) => ("mitm.off", "HTTPS decryption is off"),
        };
        let note = self.take_capture_note();
        Ok(OperationResult::coded(code, message).noted(&note))
    }

    /// Restarts a running engine after the plugin library changed (plugins, mappings, the decryption list), when
    /// it decrypts. The pinned kernel cannot swap the decryption policy of a running engine, so it restarts;
    /// what capture holds is saved as a session first and capture carries on ([`Backend::restart_if_running`]).
    pub fn plugins_changed(&mut self, redirected: bool) -> Result<OperationResult, String> {
        if !self.state.preferences.https_decryption && !redirected {
            return done(
                "plugins.need_decryption",
                "turn on HTTPS decryption for it to take effect",
            );
        }
        let (code, message) = if self.restart_if_running()? {
            (
                "plugins.applied_running",
                "applied to the running connection",
            )
        } else {
            (
                "plugins.applied_next",
                "it applies with the next connection",
            )
        };
        let note = self.take_capture_note();
        Ok(OperationResult::coded(code, message).noted(&note))
    }

    /// What the last restart said about capture (in the window's language), which is then forgotten; empty when
    /// it said nothing.
    pub(super) fn take_capture_note(&mut self) -> String {
        self.capture_note.take().unwrap_or_default()
    }

    /// Keeps the capture session key for saving capture before the engine stops; the client hands it over when
    /// capture is turned on.
    pub fn remember_capture_key(&mut self, key: desktop_mitm::sessions::SessionKey) {
        self.capture_key = Some(key);
    }

    /// Saves what live capture holds before the engine stops (`desktop_mitm::sessions::preserve`), named in the
    /// window's language, and says what the next engine needs to carry on. Never fails: without the key (capture
    /// was turned on by an older window, or the key store refused it) capture still carries on, unsaved.
    pub(super) fn preserve_capture(
        &mut self,
        reason: desktop_mitm::sessions::AutoSave,
    ) -> desktop_mitm::sessions::CaptureCarry {
        self.capture_note = None;
        if !self.engine.is_running() {
            return desktop_mitm::sessions::CaptureCarry::default();
        }
        let dir = self.capture_dir().join("sessions");
        let key = self.capture_key.clone();
        let language = self.notifications.language.clone();
        let engine = &self.engine;
        let carry = desktop_mitm::sessions::preserve(
            // The backend's own requests (storage and key, capture status, save): past the window's list.
            |request: &Value| engine.request(request),
            &dir,
            || key.ok_or_else(|| "the capture session key is not available".to_string()),
            reason.name(&language),
        );
        if let Some(session) = carry.saved.as_deref() {
            self.log(
                LogLevel::Info,
                &format!("capture saved as session {session} before the engine stopped"),
            );
        }
        if let Some(error) = carry.save_error.as_deref() {
            self.log(
                LogLevel::Warn,
                &format!("capture could not be saved before the engine stopped: {error}"),
            );
        }
        self.capture_note = carry.note(reason, &language);
        carry
    }

    /// After a stop: the session [`Self::preserve_capture`] just saved opens in the kernel's capture viewer, so the
    /// request and connection lists keep showing what was captured, and it can be exported, while disconnected.
    pub(super) fn view_saved_capture(&self, carry: &desktop_mitm::sessions::CaptureCarry) {
        let (Some(session), Some(key)) = (carry.saved.as_deref(), self.capture_key.as_ref()) else {
            return;
        };
        let dir = self.capture_dir().join("sessions");
        if let Err(error) = desktop_mitm::sessions::open_in_viewer(&dir, key, session) {
            self.log(
                LogLevel::Warn,
                &format!("the capture saved at the stop could not be opened: {error}"),
            );
        }
    }

    /// Turns capture on again, with its budget, in the engine that started after a restart.
    pub(super) fn resume_capture(&self, carry: &desktop_mitm::sessions::CaptureCarry) {
        if let Some(request) = carry.resume_request() {
            if let Err(error) = self.engine.control(&request) {
                self.log(
                    LogLevel::Warn,
                    &format!("capture could not be turned on again after a restart: {error}"),
                );
            }
        }
    }
}
