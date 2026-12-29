//! The desktop key stores of the sync data key ([`SyncKeys`]). Windows seals it with Data Protection (DPAPI) in
//! the current user's scope, in a file of the sync folder. A Linux process of the user keeps it in the Secret
//! Service (GNOME Keyring, KWallet) through `secret-tool`; the Linux daemon, a root service with no session bus,
//! in a root-only file (`FileKeys`). Android's is the Keystore, asked for through the client's platform
//! (`client::PlatformKeys`).
//!
//! Unlike the capture session key ([`crate::backend::session_key`]), there is no falling back from one store to
//! another: the platform picks one, and when it cannot be used every call is an error.

#[cfg(any(windows, target_os = "linux"))]
use client_sync::DataKey;
#[cfg(any(windows, target_os = "linux"))]
use client_sync_webdav::HostError;

#[cfg(any(windows, target_os = "linux"))]
use super::SyncKeys;

#[cfg(windows)]
pub use dpapi::DpapiKeys;
#[cfg(target_os = "linux")]
pub use key_file::FileKeys;
#[cfg(target_os = "linux")]
pub use secret_service::SecretServiceKeys;

#[cfg(any(windows, target_os = "linux"))]
const BAD_VAULT: HostError = HostError("the sync vault identifier is not valid");

/// A key's file in the data folder. The identifier comes from the server, so it must not name a path.
#[cfg(any(windows, target_os = "linux"))]
fn key_file_name(vault_id: &str, extension: &str) -> Result<String, HostError> {
    let valid = !vault_id.is_empty()
        && vault_id.len() <= client_sync::MAX_IDENTIFIER
        && vault_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if !valid {
        return Err(BAD_VAULT);
    }
    Ok(format!("sync/key-{vault_id}.{extension}"))
}

#[cfg(target_os = "linux")]
mod key_file {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::path::PathBuf;

    use super::super::sync_folder;
    use super::*;
    use crate::backend::state::Store;

    const UNREADABLE: HostError = HostError("the sync key on this device cannot be read");
    const UNSAVED: HostError = HostError("the sync key on this device cannot be saved");
    const UNDELETED: HostError = HostError("the sync key on this device cannot be removed");

    /// The data keys of the Linux daemon, as they are, in files only its account (root) can open. Whoever can read
    /// one can also decrypt what is on the WebDAV server.
    pub struct FileKeys {
        store: Store,
    }

    impl FileKeys {
        /// `data_dir` is the daemon's data folder.
        pub fn new(data_dir: PathBuf) -> Self {
            FileKeys {
                store: Store::new(data_dir),
            }
        }

        /// The key folder, made owner-only also when another file of sync made it first.
        fn folder(&self) -> io::Result<()> {
            let folder = self.store.dir().join("sync");
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&folder)?;
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))
        }
    }

    const PASSWORD_FILE: &str = "sync/webdav-password.key";

    impl FileKeys {
        fn read(&self, file: &str) -> Result<Option<Vec<u8>>, HostError> {
            match fs::read(self.store.dir().join(file)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(_) => Err(UNREADABLE),
            }
        }

        fn write(&self, file: &str, bytes: &[u8]) -> Result<(), HostError> {
            self.folder()
                .and_then(|()| self.store.write_file(file, bytes))
                .and_then(|()| sync_folder(&self.store, file))
                .map_err(|_| UNSAVED)
        }

        fn remove(&self, file: &str) -> Result<(), HostError> {
            match fs::remove_file(self.store.dir().join(file)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(UNDELETED),
                _ => sync_folder(&self.store, file).map_err(|_| UNDELETED),
            }
        }
    }

    impl SyncKeys for FileKeys {
        fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
            let bytes = self.read(&key_file_name(vault_id, "key")?)?;
            bytes
                .map(|bytes| DataKey::from_bytes(&bytes).map_err(|_| UNREADABLE))
                .transpose()
        }

        fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
            self.write(&key_file_name(vault_id, "key")?, key.as_bytes())
        }

        fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
            self.remove(&key_file_name(vault_id, "key")?)
        }

        fn load_password(&mut self) -> Result<Option<String>, HostError> {
            let bytes = self.read(PASSWORD_FILE)?;
            bytes
                .map(|bytes| String::from_utf8(bytes).map_err(|_| UNREADABLE))
                .transpose()
        }

        fn store_password(&mut self, password: &str) -> Result<(), HostError> {
            self.write(PASSWORD_FILE, password.as_bytes())
        }

        fn delete_password(&mut self) -> Result<(), HostError> {
            self.remove(PASSWORD_FILE)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_key_is_kept_owner_only_and_removed() {
            let dir = std::env::temp_dir().join(format!("anixops-key-file-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("sync")).unwrap();
            let mut keys = FileKeys::new(dir.clone());
            let key = DataKey::from_bytes(&[7; 32]).unwrap();
            assert_eq!(keys.load("ab12"), Ok(None));
            keys.store("ab12", &key).unwrap();
            let mode = |path: &str| fs::metadata(dir.join(path)).unwrap().permissions().mode();
            assert_eq!(mode("sync") & 0o777, 0o700);
            assert_eq!(mode("sync/key-ab12.key") & 0o777, 0o600);
            assert_eq!(keys.load("ab12"), Ok(Some(key.clone())));
            fs::write(dir.join("sync/key-ab12.key"), b"damaged").unwrap();
            assert_eq!(keys.load("ab12"), Err(UNREADABLE));
            keys.delete("ab12").unwrap();
            keys.delete("ab12").unwrap();
            assert_eq!(keys.load("ab12"), Ok(None));
            assert_eq!(keys.store("../ab12", &key), Err(BAD_VAULT));
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(windows)]
mod dpapi {
    use std::fs;
    use std::io;
    use std::path::PathBuf;

    use super::*;
    use crate::backend::session_key::crypt;
    use crate::backend::state::Store;

    const WHAT: &str = "sync data key";
    const UNREADABLE: HostError = HostError("the sync key on this device cannot be opened");
    const UNSAVED: HostError = HostError("the sync key on this device cannot be saved");
    const UNDELETED: HostError = HostError("the sync key on this device cannot be removed");

    /// The data keys under the client's data folder, each sealed for this Windows account on this computer.
    pub struct DpapiKeys {
        store: Store,
    }

    impl DpapiKeys {
        /// `data_dir` is the client's data folder.
        pub fn new(data_dir: PathBuf) -> Self {
            DpapiKeys {
                store: Store::new(data_dir),
            }
        }
    }

    fn file(vault_id: &str) -> Result<String, HostError> {
        key_file_name(vault_id, "dpapi")
    }

    const PASSWORD_FILE: &str = "sync/webdav-password.dpapi";

    impl DpapiKeys {
        fn open(&self, file: &str) -> Result<Option<Vec<u8>>, HostError> {
            let sealed = match fs::read(self.store.dir().join(file)) {
                Ok(sealed) => sealed,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(_) => return Err(UNREADABLE),
            };
            crypt(&sealed, false, WHAT)
                .map(Some)
                .map_err(|_| UNREADABLE)
        }

        fn seal(&self, file: &str, bytes: &[u8]) -> Result<(), HostError> {
            let sealed = crypt(bytes, true, WHAT).map_err(|_| UNSAVED)?;
            self.store.write_file(file, &sealed).map_err(|_| UNSAVED)
        }

        fn remove(&self, file: &str) -> Result<(), HostError> {
            match fs::remove_file(self.store.dir().join(file)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(UNDELETED),
                _ => Ok(()),
            }
        }
    }

    impl SyncKeys for DpapiKeys {
        fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
            let bytes = self.open(&file(vault_id)?)?;
            bytes
                .map(|bytes| DataKey::from_bytes(&bytes).map_err(|_| UNREADABLE))
                .transpose()
        }

        fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
            self.seal(&file(vault_id)?, key.as_bytes())
        }

        fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
            self.remove(&file(vault_id)?)
        }

        fn load_password(&mut self) -> Result<Option<String>, HostError> {
            let bytes = self.open(PASSWORD_FILE)?;
            bytes
                .map(|bytes| String::from_utf8(bytes).map_err(|_| UNREADABLE))
                .transpose()
        }

        fn store_password(&mut self, password: &str) -> Result<(), HostError> {
            self.seal(PASSWORD_FILE, password.as_bytes())
        }

        fn delete_password(&mut self) -> Result<(), HostError> {
            self.remove(PASSWORD_FILE)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_key_is_sealed_read_back_and_removed() {
            let dir = std::env::temp_dir().join(format!(
                "anixops-sync-key-{}-{}",
                std::process::id(),
                desktop_mitm::sessions::now_ms()
            ));
            let mut keys = DpapiKeys::new(dir.clone());
            let key = DataKey::from_bytes(&[7; 32]).unwrap();
            assert_eq!(keys.load("ab12"), Ok(None));
            keys.store("ab12", &key).unwrap();
            let path = dir.join("sync/key-ab12.dpapi");
            let sealed = fs::read(&path).unwrap();
            assert!(!sealed.windows(32).any(|window| window == [7; 32]));
            assert_eq!(keys.load("ab12"), Ok(Some(key.clone())));
            fs::write(&path, b"damaged").unwrap();
            assert_eq!(keys.load("ab12"), Err(UNREADABLE));
            keys.delete("ab12").unwrap();
            keys.delete("ab12").unwrap();
            assert_eq!(keys.load("ab12"), Ok(None));
            assert_eq!(keys.store("../ab12", &key), Err(BAD_VAULT));
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(target_os = "linux")]
mod secret_service {
    use std::io::{self, Write};
    use std::process::{Command, Output, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use desktop_mitm::capture::{decode_base64, encode_base64};

    use super::*;

    const LABEL: &str = "--label=AnixOps Net sync";
    const UNAVAILABLE: HostError = HostError(
        "the system keyring cannot be used; it may be locked, not running, or secret-tool is not installed",
    );
    const DAMAGED: HostError = HostError("the sync key in the system keyring is damaged");
    const UNSAVED: HostError = HostError("the system keyring did not keep the sync key");
    const UNDELETED: HostError = HostError("the system keyring did not remove the sync key");

    /// How long the tool may take, an unlock prompt the user has to answer included.
    const TIMEOUT: Duration = Duration::from_secs(120);

    /// Runs `secret-tool` with these arguments and this input.
    type Tool = Box<dyn FnMut(&[&str], &[u8]) -> io::Result<Output> + Send>;

    /// The data keys in the Secret Service of the user this process runs as. A process without a session bus (a
    /// system service) has none, and every call fails.
    pub struct SecretServiceKeys {
        tool: Tool,
    }

    impl Default for SecretServiceKeys {
        fn default() -> Self {
            SecretServiceKeys {
                tool: Box::new(secret_tool),
            }
        }
    }

    fn secret_tool(args: &[&str], input: &[u8]) -> io::Result<Output> {
        let mut command = Command::new("secret-tool");
        command.args(args);
        bounded(command, input, TIMEOUT)
    }

    /// Runs `command` with `input`, or kills it after `timeout`. For a program that prints little: its output is
    /// read once it has ended.
    fn bounded(mut command: Command, input: &[u8], timeout: Duration) -> io::Result<Output> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Dropped after writing, which ends the input. A tool that did not take it all fails by its status.
        let written = child
            .stdin
            .take()
            .map_or(Ok(()), |mut stdin| stdin.write_all(input));
        let deadline = Instant::now() + timeout;
        while child.try_wait()?.is_none() {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(Duration::from_millis(25));
        }
        let output = child.wait_with_output()?;
        if output.status.success() {
            written?;
        }
        Ok(output)
    }

    const PASSWORD_ATTRIBUTES: [&str; 4] = [
        "application",
        "anixops-net",
        "purpose",
        "sync-webdav-password",
    ];

    fn attributes(vault_id: &str) -> [&str; 6] {
        [
            "application",
            "anixops-net",
            "purpose",
            "sync-data-key",
            "vault",
            vault_id,
        ]
    }

    impl SecretServiceKeys {
        /// What the tool printed, or `None` when there is no such item: `secret-tool` then exits with 1 and no
        /// message. Any other failure means the Secret Service cannot be used.
        fn run(
            &mut self,
            command: &[&str],
            attributes: &[&str],
            input: &[u8],
        ) -> Result<Option<Vec<u8>>, HostError> {
            let args = [command, attributes].concat();
            let output = (self.tool)(&args, input).map_err(|_| UNAVAILABLE)?;
            if output.status.success() {
                Ok(Some(output.stdout))
            } else if output.status.code() == Some(1) && output.stderr.is_empty() {
                Ok(None)
            } else {
                Err(UNAVAILABLE)
            }
        }
    }

    impl SecretServiceKeys {
        /// Looked up again after clearing: a locked item can be left behind without a message.
        fn clear(&mut self, attributes: &[&str]) -> Result<(), HostError> {
            self.run(&["clear"], attributes, b"")?;
            match self.run(&["lookup"], attributes, b"")? {
                None => Ok(()),
                Some(_) => Err(UNDELETED),
            }
        }
    }

    impl SyncKeys for SecretServiceKeys {
        fn load(&mut self, vault_id: &str) -> Result<Option<DataKey>, HostError> {
            let Some(text) = self.run(&["lookup"], &attributes(vault_id), b"")? else {
                return Ok(None);
            };
            let text = String::from_utf8(text).map_err(|_| DAMAGED)?;
            let bytes = decode_base64(text.trim()).map_err(|_| DAMAGED)?;
            DataKey::from_bytes(&bytes).map(Some).map_err(|_| DAMAGED)
        }

        fn store(&mut self, vault_id: &str, key: &DataKey) -> Result<(), HostError> {
            let secret = encode_base64(key.as_bytes());
            self.run(&["store", LABEL], &attributes(vault_id), secret.as_bytes())?
                .ok_or(UNSAVED)?;
            // Read back: the engine counts on a stored key being there.
            match self.load(vault_id)? {
                Some(kept) if kept == *key => Ok(()),
                _ => Err(UNSAVED),
            }
        }

        fn delete(&mut self, vault_id: &str) -> Result<(), HostError> {
            self.clear(&attributes(vault_id))
        }

        fn load_password(&mut self) -> Result<Option<String>, HostError> {
            let Some(text) = self.run(&["lookup"], &PASSWORD_ATTRIBUTES, b"")? else {
                return Ok(None);
            };
            let text = String::from_utf8(text).map_err(|_| DAMAGED)?;
            let bytes = decode_base64(text.trim()).map_err(|_| DAMAGED)?;
            String::from_utf8(bytes).map(Some).map_err(|_| DAMAGED)
        }

        fn store_password(&mut self, password: &str) -> Result<(), HostError> {
            let secret = encode_base64(password.as_bytes());
            self.run(&["store", LABEL], &PASSWORD_ATTRIBUTES, secret.as_bytes())?
                .ok_or(UNSAVED)?;
            match self.load_password()? {
                Some(kept) if kept == password => Ok(()),
                _ => Err(UNSAVED),
            }
        }

        fn delete_password(&mut self) -> Result<(), HostError> {
            self.clear(&PASSWORD_ATTRIBUTES)
        }
    }

    #[cfg(test)]
    mod tests {
        use std::collections::BTreeMap;
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;

        use super::*;

        fn output(code: i32, stdout: &[u8], stderr: &str) -> io::Result<Output> {
            Ok(Output {
                status: ExitStatus::from_raw(code << 8),
                stdout: stdout.to_vec(),
                stderr: stderr.as_bytes().to_vec(),
            })
        }

        /// A keyring that works, keyed by the vault (the last argument).
        fn working() -> SecretServiceKeys {
            let mut items = BTreeMap::<String, Vec<u8>>::new();
            SecretServiceKeys {
                tool: Box::new(move |args, input| {
                    let vault = args[args.len() - 1].to_string();
                    match args[0] {
                        "store" => {
                            items.insert(vault, input.to_vec());
                            output(0, b"", "")
                        }
                        "lookup" => match items.get(&vault) {
                            Some(secret) => output(0, secret, ""),
                            None => output(1, b"", ""),
                        },
                        _ => {
                            items.remove(&vault);
                            output(0, b"", "")
                        }
                    }
                }),
            }
        }

        fn key() -> DataKey {
            DataKey::from_bytes(&[7; 32]).unwrap()
        }

        #[test]
        fn a_key_is_kept_per_vault_and_removed() {
            let mut keys = working();
            assert_eq!(keys.load("a"), Ok(None));
            keys.store("a", &key()).unwrap();
            assert_eq!(keys.load("a"), Ok(Some(key())));
            assert_eq!(keys.load("b"), Ok(None));
            keys.delete("a").unwrap();
            keys.delete("a").unwrap();
            assert_eq!(keys.load("a"), Ok(None));
        }

        #[test]
        fn a_keyring_that_cannot_be_used_is_an_error() {
            let mut locked = SecretServiceKeys {
                tool: Box::new(|_, _| output(1, b"", "secret-tool: Cannot autolaunch D-Bus")),
            };
            let mut missing = SecretServiceKeys {
                tool: Box::new(|_, _| Err(io::ErrorKind::NotFound.into())),
            };
            for keys in [&mut locked, &mut missing] {
                assert_eq!(keys.load("a"), Err(UNAVAILABLE));
                assert_eq!(keys.store("a", &key()), Err(UNAVAILABLE));
                assert_eq!(keys.delete("a"), Err(UNAVAILABLE));
            }
        }

        #[test]
        fn only_a_silent_exit_with_1_means_no_item() {
            // Another exit code, and a tool a signal ended.
            for raw in [2 << 8, 9] {
                let mut keys = SecretServiceKeys {
                    tool: Box::new(move |_, _| {
                        Ok(Output {
                            status: ExitStatus::from_raw(raw),
                            stdout: Vec::new(),
                            stderr: Vec::new(),
                        })
                    }),
                };
                assert_eq!(keys.load("a"), Err(UNAVAILABLE));
            }
        }

        #[test]
        fn a_key_that_stays_after_clearing_is_an_error() {
            let mut keys = SecretServiceKeys {
                tool: Box::new(|_, _| output(0, b"c2VjcmV0", "")),
            };
            assert_eq!(keys.delete("a"), Err(UNDELETED));
        }

        #[test]
        fn a_tool_that_does_not_end_is_stopped() {
            let mut command = Command::new("sleep");
            command.arg("30");
            let error = bounded(command, b"", Duration::from_millis(100)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        }

        #[test]
        fn a_key_that_is_not_kept_or_damaged_is_an_error() {
            // Takes the key and has nothing afterwards.
            let mut forgetful = SecretServiceKeys {
                tool: Box::new(|args, _| output(i32::from(args[0] == "lookup"), b"", "")),
            };
            assert_eq!(forgetful.store("a", &key()), Err(UNSAVED));
            let mut damaged = SecretServiceKeys {
                tool: Box::new(|_, _| output(0, b"c2hvcnQ=", "")),
            };
            assert_eq!(damaged.load("a"), Err(DAMAGED));
        }
    }
}
