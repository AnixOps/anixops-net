use super::*;

impl Client {
    /// Generates the root on first use and restarts a running engine with decryption on. The root is not
    /// trusted here: the user does that with `open_mitm_root` (TERMS.md section 4).
    #[cfg(not(target_os = "android"))]
    pub(super) fn enable_https_mitm(&self) -> Result<OperationResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let trusted = self.root_trusted(&root);
        let result = self.backend().set_https_decryption(true)?;
        if trusted {
            return Ok(result);
        }
        // The window words what turning it on did (now, or with the next connection), then what is still to do.
        Ok(result.followed_by(
            "mitm.root_untrusted",
            "The root certificate is not trusted yet: choose Trust root certificate under Extensions",
        ))
    }

    /// Android has no trust store an app may change: the root is saved to Downloads, the user installs it in
    /// the system settings, and only apps that trust user certificates (most browsers) accept it.
    ///
    /// The file is named after the root's fingerprint, so a new root (after the app's data was cleared) never
    /// takes the name of an old one left in Downloads, and saving the same root again replaces its file. The
    /// answer carries where it went (`location`), the fingerprint the user can compare in the system's list of
    /// certificates, and why it was not saved (`saveError`), for the app to say in its own language.
    #[cfg(target_os = "android")]
    pub(super) fn enable_https_mitm(&self) -> Result<SavedFileResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let fingerprint = root.fingerprint().ok();
        let saved = fs::read_to_string(&root.certificate_path)
            .map_err(|error| format!("the root certificate could not be read: {error}"))
            .and_then(|pem| {
                let name = root_download_name(fingerprint.as_deref().unwrap_or_default());
                self.platform.replace_in_downloads(&name, &pem)
            });
        let result = self.backend().set_https_decryption(true)?;
        let install = match &saved {
            Ok(location) => format!(
                "The root certificate is saved as {location}; install it under Settings > Security > \
                 Encryption & credentials > Install a certificate > CA certificate"
            ),
            Err(error) => {
                format!("The root certificate could not be saved to Downloads: {error}")
            }
        };
        let (location, save_error) = match saved {
            Ok(location) => (Some(location), None),
            Err(error) => (None, Some(error)),
        };
        Ok(SavedFileResult {
            message: format!(
                "{}. {install}. Apps that ignore user certificates are not decrypted",
                result.message
            ),
            location,
            fingerprint,
            save_error,
            ..SavedFileResult::default()
        })
    }

    /// Whether the root exists and a browser database or the system store holds it. Read only.
    #[cfg(not(target_os = "android"))]
    pub(super) fn mitm_root_status(&self) -> Result<MitmRootStatus, String> {
        let root = self.backend().mitm_root();
        let generated = root.exists();
        let trusted = generated && self.root_trusted(&root);
        let thumbprint = fs::read_to_string(&root.certificate_path)
            .ok()
            .and_then(|pem| desktop_mitm::thumbprint(&pem).ok());
        Ok(MitmRootStatus {
            generated,
            trusted,
            thumbprint,
        })
    }

    /// Android: the user installs the root in the system settings; there is nothing to read or open here.
    #[cfg(target_os = "android")]
    pub(super) fn mitm_root_status(&self) -> Result<MitmRootStatus, String> {
        Err(UNAVAILABLE.to_string())
    }

    /// Whether the root is trusted: in the user's own store where the session keeps one (the core runs in
    /// a service and the window answers), otherwise in a browser database or the system store.
    #[cfg(not(target_os = "android"))]
    fn root_trusted(&self, root: &desktop_mitm::Root) -> bool {
        // The session is asked without the backend held: its window may be busy with the user.
        let session = self.backend().session();
        let Ok(pem) = fs::read_to_string(&root.certificate_path) else {
            return false;
        };
        session
            .trusts_root(&pem)
            .unwrap_or_else(|| trust::is_trusted(&pem))
    }

    /// The user's own request to trust the root. Where the session keeps the user's store, the window adds
    /// it there and the system asks the user to confirm; otherwise the browsers' databases and, after
    /// polkit asks, the system store.
    #[cfg(not(target_os = "android"))]
    pub(super) fn open_mitm_root(&self) -> Result<OperationResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let session = self.backend().session();
        let pem = fs::read_to_string(&root.certificate_path)
            .map_err(|error| format!("the root certificate could not be read: {error}"))?;
        if session.trusts_root(&pem).is_none() {
            let trusted = trust::install(&root.certificate_path);
            return Ok(trust_result(&trusted, false));
        }
        let thumbprint = desktop_mitm::thumbprint(&pem)?;
        // Noted before the user answers: a root that was noted and then refused costs nothing, one that
        // was trusted and not noted would stay behind when the client is removed.
        self.backend().note_trusted_root(&thumbprint);
        session.trust_root(&pem)?;
        Ok(OperationResult::coded(
            "root.trusted_user",
            "Root certificate trusted for this user",
        ))
    }

    /// Windows certificate window, install: puts the app's HTTPS decryption root into the current user's Root
    /// store, never the machine's. The user's window does it and the system asks the user to confirm, so this
    /// takes as long as the user does. Refused where the session keeps no store of the user's own.
    #[cfg(all(any(windows, test), not(target_os = "android")))]
    pub(super) fn install_certificate(&self) -> Result<OperationResult, String> {
        let root = self.backend().ensure_mitm_root()?;
        let session = self.backend().session();
        let pem = fs::read_to_string(&root.certificate_path)
            .map_err(|error| format!("the root certificate could not be read: {error}"))?;
        match session.trusts_root(&pem) {
            None => return Err(NO_USER_STORE.to_string()),
            Some(true) => {
                return Ok(OperationResult::coded(
                    "root.trusted_user",
                    "Root certificate trusted for this user",
                ))
            }
            Some(false) => {}
        }
        let thumbprint = desktop_mitm::thumbprint(&pem)?;
        // Noted before the user answers, as `open_mitm_root` does, so a trusted root is never left behind.
        self.backend().note_trusted_root(&thumbprint);
        session.trust_root(&pem)?;
        Ok(OperationResult::coded(
            "root.trusted_user",
            "Root certificate trusted for this user",
        ))
    }

    /// Windows certificate window, remove: takes a certificate out of the current user's Root store by its
    /// thumbprint. Only the root this app installed can be named; any other thumbprint is refused, so the
    /// command cannot be used to delete the user's other certificates.
    #[cfg(all(any(windows, test), not(target_os = "android")))]
    pub(super) fn remove_certificate(&self, thumbprint: &str) -> Result<OperationResult, String> {
        let root = self.backend().mitm_root();
        let pem = fs::read_to_string(&root.certificate_path)
            .map_err(|_| "this app has no certificate to remove".to_string())?;
        let ours = desktop_mitm::thumbprint(&pem)?;
        let wanted: String = thumbprint
            .chars()
            .filter(char::is_ascii_hexdigit)
            .collect::<String>()
            .to_ascii_uppercase();
        if wanted != ours {
            return Err("only the certificate this app installed can be removed".to_string());
        }
        let session = self.backend().session();
        if session.trusts_root(&pem).is_none() {
            return Err(NO_USER_STORE.to_string());
        }
        session.untrust_root(&pem)?;
        Ok(OperationResult::coded(
            "root.removed_user",
            "Root certificate removed for this user",
        ))
    }

    /// Replaces the root with the user's own CA. Stores that trusted the earlier root do not trust this one:
    /// where nothing here trusts it yet the answer says to trust it again.
    pub(super) fn import_mitm_root(
        &self,
        certificate_pem: &str,
        private_key_pem: &str,
    ) -> Result<OperationResult, String> {
        let result = self
            .backend()
            .import_mitm_root(certificate_pem, private_key_pem)?;
        // The window words what was saved, then what is still to do (`mitm.root_untrusted`).
        Ok(match self.imported_root_note() {
            Some(note) => result.followed_by("mitm.root_untrusted", note),
            None => result,
        })
    }

    #[cfg(not(target_os = "android"))]
    fn imported_root_note(&self) -> Option<&'static str> {
        let root = self.backend().mitm_root();
        if self.root_trusted(&root) {
            None
        } else {
            Some("This computer does not trust it yet: choose Trust root certificate under Extensions")
        }
    }

    /// Android: the user installs the root in the system settings, as the answer already says.
    #[cfg(target_os = "android")]
    fn imported_root_note(&self) -> Option<&'static str> {
        None
    }

    /// The user's own request to stop trusting the root: the user's own store where the session keeps
    /// one, otherwise the browsers' databases and, after polkit asks, the system store.
    #[cfg(not(target_os = "android"))]
    pub(super) fn remove_mitm_root_trust(&self) -> Result<OperationResult, String> {
        let root = self.backend().mitm_root();
        let session = self.backend().session();
        let pem = fs::read_to_string(&root.certificate_path).ok();
        match pem.filter(|pem| session.trusts_root(pem).is_some()) {
            Some(pem) => {
                session.untrust_root(&pem)?;
                Ok(OperationResult::coded(
                    "root.removed_user",
                    "Root certificate removed for this user",
                ))
            }
            None => Ok(trust_result(&trust::remove(), true)),
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn remove_mitm_root_trust(&self) -> Result<OperationResult, String> {
        Err(UNAVAILABLE.to_string())
    }

    #[cfg(target_os = "android")]
    pub(super) fn open_mitm_root(&self) -> Result<OperationResult, String> {
        Err(UNAVAILABLE.to_string())
    }
}
