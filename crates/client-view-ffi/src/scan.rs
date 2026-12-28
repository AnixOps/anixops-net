//! `scan.*`: 扫描子网 for the Apple apps (docs/mesh-ui.md, 子网内的设备). The scan and its safety rules are
//! `subnet-scan`, the same code as on Windows and Linux; the probes leave from the app's own process, into the
//! tunnel of its network extension.
//!
//! Unlike `view.*`, these keep state: the running scan, and the latest `mesh_status` the app has sent. A running
//! scan asks for the status again; the engine is in the extension, so the app sends it (`scan.status`) while the
//! scan runs. A status that is not renewed counts as none, which ends the scan.
//!
//! - `scan.start` `{ dir, subnet, status }` starts a scan and returns at once.
//! - `scan.status` `{ status }` renews the status; `null` when there is none.
//! - `scan.answer` `{ dir, status, named }` answers `{ scannable, scans, devices, scanned }`.

use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use subnet_scan::Scanner;

/// How long a status stands. The app sends one every two seconds while a scan runs.
const STALE: Duration = Duration::from_secs(10);

static LATEST: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

fn scanner() -> &'static Scanner {
    static SCANNER: OnceLock<Scanner> = OnceLock::new();
    SCANNER.get_or_init(Scanner::default)
}

fn keep(status: &Value) {
    *LATEST.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), status.clone()));
}

/// The latest status, or `null` when the app has stopped sending it.
fn latest() -> Value {
    match &*LATEST.lock().unwrap_or_else(PoisonError::into_inner) {
        Some((at, status)) if at.elapsed() < STALE => status.clone(),
        _ => Value::Null,
    }
}

fn text<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{name} is missing"))
}

/// Answers a `scan.*` command; `None` for any other.
pub(crate) fn invoke(command: &str, args: &Value) -> Option<Result<Value, String>> {
    let status = args.get("status").unwrap_or(&Value::Null);
    match command {
        "scan.start" => Some(start(args, status)),
        "scan.status" => {
            keep(status);
            Some(Ok(json!({ "ok": true })))
        }
        "scan.answer" => Some(text(args, "dir").map(|dir| {
            let named = args.get("named").cloned().unwrap_or_else(|| json!([]));
            scanner().answer(Path::new(dir), status, &named)
        })),
        _ => None,
    }
}

fn start(args: &Value, status: &Value) -> Result<Value, String> {
    let (dir, subnet) = (text(args, "dir")?, text(args, "subnet")?);
    keep(status);
    scanner().start(Path::new(dir), latest, subnet);
    Ok(json!({ "ok": true }))
}
