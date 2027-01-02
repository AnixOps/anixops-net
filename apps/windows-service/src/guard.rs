//! What needs an administrator.
//!
//! The pipe is open to every user signed in at the machine (`client_ipc::transport`). Configuration sync (every
//! `sync_` command, its status included) is for the system and elevated administrators alone, as the Linux daemon
//! keeps it for root: it sends the configuration this service holds for every user to a server the caller names, and
//! applies what that server holds. Who calls is read from the token of the pipe's client.

use std::sync::Arc;

use client_ipc::transport::Stream;
use client_service::Commands;
use serde_json::Value;

const SYNC_NOT_ALLOWED: &str = "sync.not_authorized";

/// The commands of one connection, with what only an administrator may ask held back from everyone else.
pub struct Guarded {
    inner: Arc<dyn Commands>,
    /// Asked at each such command.
    administrator: Box<dyn Fn() -> bool + Send + Sync>,
}

impl Guarded {
    /// The commands of the connection on `caller`. A caller that cannot be judged is not an administrator.
    pub fn of_pipe(inner: Arc<dyn Commands>, caller: Stream) -> Self {
        Self {
            inner,
            administrator: Box::new(move || caller.client_is_administrator().unwrap_or(false)),
        }
    }
}

impl Commands for Guarded {
    fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        if command.starts_with("sync_") && !(self.administrator)() {
            return Err(SYNC_NOT_ALLOWED.to_string());
        }
        self.inner.invoke(command, args)
    }

    fn agent(&self, call: &str, args: Value) -> Result<Value, String> {
        self.inner.agent(call, args)
    }

    fn cli(&self, call: &str, args: Value) -> Result<Value, String> {
        self.inner.cli(call, args)
    }

    fn session_arrived(&self) {
        self.inner.session_arrived();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Inner(Mutex<Vec<String>>);

    impl Commands for Inner {
        fn invoke(&self, command: &str, _: Value) -> Result<Value, String> {
            self.0.lock().unwrap().push(command.to_string());
            Ok(Value::Null)
        }
    }

    const COMMANDS: [&str; 10] = [
        "sync_status",
        "sync_enable",
        "sync_now",
        "sync_answer_deletions",
        "sync_keep_lost",
        "sync_rechoose",
        "sync_change_passphrase",
        "sync_change_account",
        "sync_reset",
        "sync_disable",
    ];

    fn guarded(administrator: bool) -> (Guarded, Arc<Inner>) {
        let inner = Arc::new(Inner::default());
        let guard = Guarded {
            inner: inner.clone(),
            administrator: Box::new(move || administrator),
        };
        (guard, inner)
    }

    #[test]
    fn only_an_administrator_reaches_the_sync_commands() {
        let (guard, inner) = guarded(false);
        for command in COMMANDS {
            assert_eq!(
                guard.invoke(command, Value::Null),
                Err(SYNC_NOT_ALLOWED.to_string()),
                "{command}"
            );
        }
        assert!(inner.0.lock().unwrap().is_empty());
        // Everything else is as open as before.
        guard.invoke("runtime_snapshot", Value::Null).unwrap();
        assert_eq!(*inner.0.lock().unwrap(), ["runtime_snapshot"]);
        let (guard, inner) = guarded(true);
        for command in COMMANDS {
            guard.invoke(command, Value::Null).unwrap();
        }
        assert_eq!(*inner.0.lock().unwrap(), COMMANDS);
    }
}
