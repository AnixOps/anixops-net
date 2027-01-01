use super::*;

impl Client {
    /// Saved capture sessions: list, save what capture holds, load one for viewing, delete. The engine is told
    /// where sessions go and the key before every action, since it forgets both when it restarts.
    pub(super) fn capture_session(
        &self,
        action: desktop_mitm::sessions::SessionAction,
    ) -> Result<Value, String> {
        let request = action.request()?;
        let capture_dir = self.backend().capture_dir();
        let key = self.session_key(&capture_dir)?;
        let storage = desktop_mitm::sessions::storage_request(&capture_dir.join("sessions"), &key);
        let protection = key.protection;
        // Not `runtime_control`: these are not window commands, and its list refuses them.
        let answer = {
            let backend = self.backend();
            // Both are the backend's own requests: the window's command list leaves them out on purpose.
            backend.engine_request(&storage)?;
            backend.engine_request(&request)?
        };
        Ok(desktop_mitm::sessions::with_protection(answer, protection))
    }

    /// The capture session key, read from the platform's key store once per run. Never called with the backend
    /// locked: the key store can be slow or ask the user.
    fn session_key(
        &self,
        capture_dir: &Path,
    ) -> Result<desktop_mitm::sessions::SessionKey, String> {
        if let Some(key) = lock(&self.session_key).clone() {
            return Ok(key);
        }
        let key = self.load_session_key(capture_dir)?;
        *lock(&self.session_key) = Some(key.clone());
        Ok(key)
    }

    /// A window command for the engine. Turning capture on first hands the backend the session key, read here
    /// outside the backend's lock, so a restart or a disconnect can save what capture holds as a session.
    pub(super) fn runtime_control(&self, request: &Value) -> Result<Value, String> {
        let turns_capture_on = request.get("cmd").and_then(Value::as_str) == Some("set_capture")
            && request.get("enabled").and_then(Value::as_bool) == Some(true);
        if turns_capture_on {
            let capture_dir = self.backend().capture_dir();
            match self.session_key(&capture_dir) {
                Ok(key) => self.backend().remember_capture_key(key),
                // Capture still turns on; it is only not saved when the engine stops.
                Err(error) => self.backend().log(
                    app_log::Level::Warn,
                    &format!("the capture session key could not be read: {error}"),
                ),
            }
        }
        // The share starts with the kept credentials, never with what the window put in (`desktop_mitm::phone`).
        if desktop_mitm::phone::is_start(request) {
            let auth = self.lan_share_auth()?;
            let request = desktop_mitm::phone::authorized_start(request, &auth)?;
            return self.backend().runtime_control(&request);
        }
        if turns_capture_on {
            // The user's choice of what to keep of each connection goes with every switch-on.
            let mut request = request.clone();
            request["max_connection_bytes"] = self.backend().capture_limit().bytes.into();
            return self.backend().runtime_control(&request);
        }
        self.backend().runtime_control(request)
    }

    /// Saves what capture keeps of each connection. A running engine that captures takes it at once.
    pub(super) fn set_capture_limit(
        &self,
        bytes: u64,
    ) -> Result<crate::backend::capture_limit::CaptureLimitView, String> {
        self.backend().save_capture_limit(bytes)?;
        if self.backend().engine_running() {
            let on = self
                .runtime_control(&serde_json::json!({ "cmd": "capture" }))?
                .get("enabled")
                .and_then(Value::as_bool)
                == Some(true);
            if on {
                self.runtime_control(
                    &serde_json::json!({ "cmd": "set_capture", "enabled": true }),
                )?;
            }
        }
        Ok(self.backend().capture_limit())
    }

    /// The phone capture share as the page shows it: the engine's answer (whether it runs, the port, the addresses to
    /// point a phone at) with the user's own setting (`enabled`) next to it. With no engine, the setting alone.
    #[cfg(not(target_os = "android"))]
    pub(super) fn lan_share(&self) -> Result<Value, String> {
        let setting = crate::backend::lan_share::load(&self.backend().lan_share_dir());
        let mut answer = if self.backend().engine_running() {
            self.runtime_control(&serde_json::json!({ "cmd": "lan_share" }))
                .ok()
        } else {
            None
        }
        .filter(Value::is_object)
        .unwrap_or_else(|| {
            serde_json::json!({
                "running": false,
                "port": setting.port,
                "addresses": [],
            })
        });
        answer["enabled"] = Value::Bool(setting.enabled);
        Ok(answer)
    }

    /// Switches the share on, on `port` (`0`: a free one). The setting is kept, so a window started again and the
    /// engine that starts next read it. A running engine opens the share at once, always with the kept credentials
    /// (`runtime_control`), and a share it does not open puts the setting back to off and says why: the page never
    /// shows a share that does not run. Bound to the LAN only here, and refused when the credentials the share
    /// requires cannot be used.
    #[cfg(not(target_os = "android"))]
    pub(super) fn start_lan_share(&self, port: u64) -> Result<Value, String> {
        let request = desktop_mitm::phone::start_request(port)?;
        let dir = self.backend().lan_share_dir();
        // Refused before anything is kept or bound when the pair the share requires is unusable.
        desktop_mitm::phone::authorized_start(&request, &self.lan_share_auth()?)?;
        let port =
            u16::try_from(port).map_err(|_| "the LAN share port is too large".to_string())?;
        let on = crate::backend::lan_share::LanShareSetting {
            enabled: true,
            port,
        };
        crate::backend::lan_share::save(&dir, on)?;
        if self.backend().engine_running() {
            let started = self
                .runtime_control(&request)
                .and_then(desktop_mitm::phone::started);
            if let Err(error) = started {
                crate::backend::lan_share::save(
                    &dir,
                    crate::backend::lan_share::LanShareSetting {
                        enabled: false,
                        ..on
                    },
                )?;
                return Err(error);
            }
        }
        self.lan_share()
    }

    /// Switches the share off, and closes it in a running engine.
    #[cfg(not(target_os = "android"))]
    pub(super) fn stop_lan_share(&self) -> Result<Value, String> {
        let dir = self.backend().lan_share_dir();
        let setting = crate::backend::lan_share::load(&dir);
        crate::backend::lan_share::save(
            &dir,
            crate::backend::lan_share::LanShareSetting {
                enabled: false,
                ..setting
            },
        )?;
        if self.backend().engine_running() {
            self.runtime_control(&serde_json::json!({ "cmd": "stop_lan_share" }))?;
        }
        self.lan_share()
    }

    #[cfg(target_os = "android")]
    pub(super) fn lan_share(&self) -> Result<Value, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    #[cfg(target_os = "android")]
    pub(super) fn start_lan_share(&self, _port: u64) -> Result<Value, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    #[cfg(target_os = "android")]
    pub(super) fn stop_lan_share(&self) -> Result<Value, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    /// The LAN share's proxy credentials, made and kept on first use. Read outside the backend's lock: the
    /// key store can be slow or ask the user.
    #[cfg(not(target_os = "android"))]
    pub(super) fn lan_share_auth(&self) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        let dir = self.backend().lan_share_dir();
        crate::backend::lan_share_auth::load(&dir)
    }

    /// Android offers no LAN share, so it keeps no credentials and starts none.
    #[cfg(target_os = "android")]
    pub(super) fn lan_share_auth(&self) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    /// New LAN share credentials, or the switch that requires them changed.
    #[cfg(not(target_os = "android"))]
    pub(super) fn change_lan_share_auth(
        &self,
        required: Option<bool>,
    ) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        let dir = self.backend().lan_share_dir();
        match required {
            Some(required) => crate::backend::lan_share_auth::set_required(&dir, required),
            None => crate::backend::lan_share_auth::regenerate(&dir),
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn change_lan_share_auth(
        &self,
        _required: Option<bool>,
    ) -> Result<desktop_mitm::phone::LanShareAuth, String> {
        Err(LAN_SHARE_UNAVAILABLE.to_string())
    }

    /// Android: the Keystore keeps the key, through the platform.
    #[cfg(target_os = "android")]
    fn load_session_key(&self, _dir: &Path) -> Result<desktop_mitm::sessions::SessionKey, String> {
        let key = desktop_mitm::capture::decode_base64(&self.platform.capture_session_key()?)?;
        desktop_mitm::sessions::SessionKey::new(&key, desktop_mitm::sessions::Protection::Keystore)
    }

    /// Linux: the Secret Service, or a file only this user can read.
    #[cfg(not(target_os = "android"))]
    fn load_session_key(&self, dir: &Path) -> Result<desktop_mitm::sessions::SessionKey, String> {
        crate::backend::session_key::load(dir)
    }

    /// Exports the packet capture (`format` zip, pcapng or har; one connection with `id`, else all) to Downloads
    /// without replacing an older file, and answers where it went.
    pub(super) fn export_capture(
        &self,
        format: &str,
        id: Option<u64>,
        options: desktop_mitm::capture::ExportOptions,
    ) -> Result<SavedFile, String> {
        let request = desktop_mitm::capture::export_request(format, id, options);
        let answer = self.backend().runtime_control(&request)?;
        let export = desktop_mitm::capture::Export::from_answer(&answer)?;
        let location = self.save_export(&export)?;
        Ok(SavedFile { location })
    }

    /// Android keeps files the user opens elsewhere in the shared Downloads folder, which only the platform can
    /// write.
    #[cfg(target_os = "android")]
    fn save_export(&self, export: &desktop_mitm::capture::Export) -> Result<String, String> {
        self.platform.save_base64_to_downloads(
            &export.file_name,
            &export.content_type,
            &export.data_base64,
        )
    }

    /// Saves a body as the inspector shows it (decoded) where exports go, and answers where it went.
    pub(super) fn save_body(
        &self,
        file: &desktop_mitm::capture::BodyFile,
    ) -> Result<SavedFile, String> {
        let name = desktop_mitm::capture::body_file_name(&file.name, &file.content_type);
        let export = desktop_mitm::capture::Export {
            file_name: name,
            content_type: file.content_type.clone(),
            data_base64: file.data_base64.clone(),
        };
        let location = self.save_export(&export)?;
        Ok(SavedFile { location })
    }

    #[cfg(not(target_os = "android"))]
    fn save_export(&self, export: &desktop_mitm::capture::Export) -> Result<String, String> {
        let dir = desktop_mitm::capture::downloads_dir()
            .ok_or("the Downloads folder could not be found")?;
        let path = desktop_mitm::capture::save_new_file(&dir, &export.file_name, &export.bytes()?)?;
        Ok(path.display().to_string())
    }
}
