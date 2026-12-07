//! Actions that need the administrator's say, asked of polkit.
//!
//! The socket is open to every user signed in at the machine (`access.rs`). Gateway mode makes this computer a router for
//! other devices, without a password for them, so turning it on is one of the few things that asks more: the polkit
//! action `io.anixops.net.gateway` (`packaging/io.anixops.net.gateway.policy`, `auth_admin_keep`: the administrator's
//! password, kept for a few minutes), as the TUN mode's action was. The daemon asks `pkcheck` about the process at the
//! other end of the connection, so the desktop's authentication agent shows the dialog in that user's session. Root needs
//! no question. Turning the gateway off is always allowed.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use client_service::Commands;
use serde_json::Value;

/// The polkit action of gateway mode.
pub const GATEWAY_ACTION: &str = "io.anixops.net.gateway";

/// How long the user has to answer the dialog.
const PATIENCE: Duration = Duration::from_secs(120);

const NOT_ALLOWED: &str =
    "error.gateway_not_authorized: gateway mode needs the administrator's permission, and it was not given";

/// Whoever decides whether `uid`, running process `pid`, may do `action`.
pub trait Authority: Send + Sync + 'static {
    /// `start` is the process's start time read when the connection was accepted (`None`: it could not be read, which
    /// is never allowed): reading it only now would name whatever process has this id by then.
    fn check(&self, action: &str, pid: u32, start: Option<u64>, uid: u32) -> Result<(), String>;
}

/// `pkcheck` of polkit.
pub struct Pkcheck;

/// The start time of a process (field 22 of `/proc/<pid>/stat`, in clock ticks since boot), which together with the id
/// names it for polkit even when ids are reused. The process name in the second field may hold spaces and
/// parentheses, so the fields are counted from its last `)`.
pub fn start_time(stat: &str) -> Option<u64> {
    let after = &stat[stat.rfind(')')? + 1..];
    // After the name: state is field 3, so the start time (field 22) is the 20th word here.
    after.split_whitespace().nth(19)?.parse().ok()
}

/// The start time of process `pid` now, read from `/proc`.
pub fn process_start_time(pid: u32) -> Option<u64> {
    start_time(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The arguments of `pkcheck` for this question.
pub fn pkcheck_args(action: &str, pid: u32, start: u64, uid: u32) -> Vec<String> {
    vec![
        "--action-id".into(),
        action.into(),
        "--process".into(),
        format!("{pid},{start},{uid}"),
        "--allow-user-interaction".into(),
    ]
}

fn program() -> Option<&'static str> {
    ["/usr/bin/pkcheck", "/bin/pkcheck", "/usr/sbin/pkcheck"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
}

impl Authority for Pkcheck {
    fn check(&self, action: &str, pid: u32, start: Option<u64>, uid: u32) -> Result<(), String> {
        let Some(program) = program() else {
            return Err(
                "error.gateway_not_authorized: polkit (pkcheck) is needed to turn gateway mode on without administrator rights"
                    .to_string(),
            );
        };
        let start = start.ok_or_else(|| NOT_ALLOWED.to_string())?;
        let mut child = Command::new(program)
            .args(pkcheck_args(action, pid, start, uid))
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("pkcheck could not start: {error}"))?;
        let deadline = Instant::now() + PATIENCE;
        loop {
            match child.try_wait() {
                // 0: authorized. 1 not authorized, 2 needs interaction, 3 dismissed.
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => return Err(NOT_ALLOWED.to_string()),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(NOT_ALLOWED.to_string());
                }
            }
        }
    }
}

/// The commands of one window's connection, with the actions that need an answer from polkit held back until it says yes.
pub struct Guarded {
    pub inner: Arc<dyn Commands>,
    pub authority: Arc<dyn Authority>,
    pub pid: u32,
    /// The process's start time, read as the connection was accepted (see [`Authority::check`]).
    pub start: Option<u64>,
    pub uid: u32,
}

/// Whether this is the request that turns the gateway on.
pub fn turns_gateway_on(command: &str, args: &Value) -> bool {
    command == "set_gateway" && args.get("enabled").and_then(Value::as_bool) == Some(true)
}

impl Guarded {
    /// Whether the core would turn the request down for a reason of its own (nothing connected, TUN mode off): that
    /// answer is given without asking the administrator for a permission that would change nothing.
    fn core_refuses_anyway(&self) -> bool {
        let status = self.inner.invoke("gateway_status", Value::Null).ok();
        matches!(
            status
                .as_ref()
                .and_then(|s| s.get("reason"))
                .and_then(Value::as_str),
            Some("not_connected" | "needs_tun")
        )
    }
}

impl Commands for Guarded {
    fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        if self.uid != 0 && turns_gateway_on(command, &args) && !self.core_refuses_anyway() {
            self.authority
                .check(GATEWAY_ACTION, self.pid, self.start, self.uid)?;
        }
        self.inner.invoke(command, args)
    }

    fn agent(&self, call: &str, args: Value) -> Result<Value, String> {
        self.inner.agent(call, args)
    }

    fn session_arrived(&self) {
        self.inner.session_arrived();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Inner(Mutex<Vec<String>>);

    impl Commands for Inner {
        fn invoke(&self, command: &str, _: Value) -> Result<Value, String> {
            self.0.lock().unwrap().push(command.to_string());
            Ok(Value::Null)
        }
    }

    /// Every question the authority was asked: action, pid, process start time, uid.
    type Asked = Vec<(String, u32, Option<u64>, u32)>;

    struct Says(bool, Mutex<Asked>);

    impl Authority for Says {
        fn check(
            &self,
            action: &str,
            pid: u32,
            start: Option<u64>,
            uid: u32,
        ) -> Result<(), String> {
            self.1
                .lock()
                .unwrap()
                .push((action.to_string(), pid, start, uid));
            if self.0 {
                Ok(())
            } else {
                Err(NOT_ALLOWED.to_string())
            }
        }
    }

    fn guarded(allow: bool, uid: u32) -> (Guarded, Arc<Inner>, Arc<Says>) {
        let inner = Arc::new(Inner(Mutex::new(Vec::new())));
        let authority = Arc::new(Says(allow, Mutex::new(Vec::new())));
        let guard = Guarded {
            inner: inner.clone(),
            authority: authority.clone(),
            pid: 4242,
            start: Some(987654),
            uid,
        };
        (guard, inner, authority)
    }

    #[test]
    fn turning_the_gateway_on_asks_polkit_about_the_caller() {
        let (guard, inner, authority) = guarded(true, 1000);
        guard
            .invoke("set_gateway", serde_json::json!({ "enabled": true }))
            .unwrap();
        assert_eq!(
            *authority.1.lock().unwrap(),
            vec![(
                "io.anixops.net.gateway".to_string(),
                4242,
                Some(987654),
                1000
            )]
        );
        // The daemon first asks the core whether it would refuse anyway, then forwards the request.
        assert_eq!(
            *inner.0.lock().unwrap(),
            vec!["gateway_status", "set_gateway"]
        );
    }

    #[test]
    fn a_request_the_core_refuses_for_its_own_reason_is_not_asked_about() {
        struct Disconnected;
        impl Commands for Disconnected {
            fn invoke(&self, command: &str, _: Value) -> Result<Value, String> {
                match command {
                    "gateway_status" => Ok(serde_json::json!({ "reason": "not_connected" })),
                    _ => Err("error.gateway_not_connected: connect first".to_string()),
                }
            }
        }
        let authority = Arc::new(Says(false, Mutex::new(Vec::new())));
        let guard = Guarded {
            inner: Arc::new(Disconnected),
            authority: authority.clone(),
            pid: 4242,
            start: Some(987654),
            uid: 1000,
        };
        let refused = guard
            .invoke("set_gateway", serde_json::json!({ "enabled": true }))
            .unwrap_err();
        assert!(refused.starts_with("error.gateway_not_connected: "));
        assert!(authority.1.lock().unwrap().is_empty());
    }

    #[test]
    fn without_the_administrators_yes_nothing_reaches_the_core() {
        let (guard, inner, _) = guarded(false, 1000);
        let refused = guard
            .invoke("set_gateway", serde_json::json!({ "enabled": true }))
            .unwrap_err();
        assert!(refused.starts_with("error.gateway_not_authorized: "));
        // Only the status question reached the core; the request itself did not.
        assert_eq!(*inner.0.lock().unwrap(), vec!["gateway_status"]);
    }

    #[test]
    fn off_status_other_commands_and_root_are_not_asked() {
        let (guard, inner, authority) = guarded(false, 1000);
        guard
            .invoke("set_gateway", serde_json::json!({ "enabled": false }))
            .unwrap();
        guard.invoke("gateway_status", Value::Null).unwrap();
        guard
            .invoke("set_tun_mode", serde_json::json!({ "enabled": true }))
            .unwrap();
        assert!(authority.1.lock().unwrap().is_empty());
        assert_eq!(inner.0.lock().unwrap().len(), 3);
        let (root, inner, authority) = guarded(false, 0);
        root.invoke("set_gateway", serde_json::json!({ "enabled": true }))
            .unwrap();
        assert!(authority.1.lock().unwrap().is_empty());
        assert_eq!(inner.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_start_time_is_read_past_a_name_with_spaces_and_parentheses() {
        let stat = "4242 (my (odd) app) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 100 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
        assert_eq!(start_time(stat), Some(987654));
        assert_eq!(start_time("garbage"), None);
    }

    #[test]
    fn pkcheck_is_asked_for_the_process_by_id_start_and_user() {
        assert_eq!(
            pkcheck_args("io.anixops.net.gateway", 7, 99, 1000),
            [
                "--action-id",
                "io.anixops.net.gateway",
                "--process",
                "7,99,1000",
                "--allow-user-interaction"
            ]
        );
    }
}
