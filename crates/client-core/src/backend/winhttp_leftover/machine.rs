//! The machine's WinHTTP proxy, the old client's records and the processes, for [`look`] and [`apply`].

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use platform_windows::system_integration::{
    read_winhttp_proxy, restore_winhttp_proxy, WindowsWinHttpProxy,
};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::*;

/// The old client's record of the proxy it applied (the owner file, one per machine).
pub const OWNED_PROXY_FILE: &str = "owned-proxy.json";
/// The old client's state, which has a copy of the same.
pub const DESKTOP_STATE_FILE: &str = "desktop-state.json";

/// `STILL_ACTIVE`, what `GetExitCodeProcess` reports for a process that runs.
const STILL_ACTIVE: u32 = 259;

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Whether the old client's process still runs. A process that cannot be opened is gone (the service can open
/// any process), and one created at another time was only given the same id. Without the recorded creation
/// time a later process given the same id is taken for the owner, which leaves the proxy alone.
fn process_running(pid: u32, started: u64) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: OpenProcess takes plain values and returns null on failure.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let process = Handle(process);
    let mut code = 0_u32;
    // SAFETY: the handle is open with the right the call needs; `code` is valid for the write.
    if unsafe { GetExitCodeProcess(process.0, &mut code) } == 0 || code != STILL_ACTIVE {
        return false;
    }
    started == 0 || creation_time(&process) == started
}

fn creation_time(process: &Handle) -> u64 {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the handle is open; the four times are valid for the write.
    if unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) } == 0
    {
        return 0;
    }
    (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
}

fn read_records(dir: &Path) -> Vec<LegacyRecord> {
    let owned = fs::read(dir.join(OWNED_PROXY_FILE)).ok();
    let desktop = fs::read(dir.join(DESKTOP_STATE_FILE)).ok();
    parse_records(owned.as_deref(), desktop.as_deref())
}

fn write(value: &WinHttp) -> Result<(), String> {
    restore_winhttp_proxy(&WindowsWinHttpProxy {
        access_type: value.access_type,
        server: value.server.clone(),
        bypass: value.bypass.clone(),
    })
    .map_err(|error| format!("the WinHTTP proxy could not be put back: {}", error.message))
}

/// Set when the client shuts down, so that a look in progress does not go on to write.
static STOP: AtomicBool = AtomicBool::new(false);

/// Stops [`apply`] from writing; call when the client shuts down.
pub fn stop() {
    STOP.store(true, Ordering::Release);
}

fn read_current() -> Result<WinHttp, String> {
    let read = read_winhttp_proxy()
        .map_err(|error| format!("the WinHTTP proxy could not be read: {}", error.message))?;
    Ok(WinHttp {
        access_type: read.access_type,
        server: read.server,
        bypass: read.bypass,
    })
}

fn read_consumed(data_dir: &Path) -> Vec<String> {
    parse_consumed(fs::read(data_dir.join(CONSUMED_FILE)).ok().as_deref())
}

/// Keeps `consumed` in this client's data folder (a temporary file, then a rename).
fn write_consumed(data_dir: &Path, consumed: &[String]) -> Result<(), String> {
    let failed =
        |error: std::io::Error| format!("the used WinHTTP records could not be kept: {error}");
    fs::create_dir_all(data_dir).map_err(failed)?;
    let file = data_dir.join(CONSUMED_FILE);
    let temporary = data_dir.join(format!("{CONSUMED_FILE}.tmp"));
    fs::write(&temporary, consumed_bytes(consumed)).map_err(failed)?;
    fs::rename(&temporary, &file).map_err(failed)
}

/// One look, which writes nothing and holds no lock: the current value, the old client's records and what
/// [`decide`] says. The port is probed only when a record matches the value (the probe takes seconds), so call
/// it without a lock held. `None` while there is no record: a proxy nothing recorded is not touched.
pub fn look(
    legacy_dir: Option<&Path>,
    data_dir: Option<&Path>,
    engine_running: bool,
) -> Result<Option<Look>, String> {
    let current = read_current()?;
    let records = legacy_dir.map(read_records).unwrap_or_default();
    if records.is_empty() {
        return Ok(None);
    }
    let consumed = data_dir.map(read_consumed).unwrap_or_default();
    let mut action = decide(
        &current,
        &records,
        &consumed,
        process_running,
        false,
        engine_running,
    );
    if matches!(action, Action::Restore(_)) {
        let listener =
            loopback_endpoints(&current.server).is_some_and(|addresses| any_listener(&addresses));
        action = decide(
            &current,
            &records,
            &consumed,
            process_running,
            listener,
            engine_running,
        );
    }
    Ok(Some(Look {
        current,
        action,
        records,
        consumed,
    }))
}

/// Acts on `look`, quickly (no probe), so that it may run under the caller's lock: with the engine state asked
/// again (`engine_running`) and the value read again, a restore happens only when the value is still the one
/// that was looked at. The records that can never apply again (the value no longer matches them, or the one just
/// used) are kept in `data_dir` first; without a place to keep them nothing is put back. Does nothing once
/// [`stop`] was called.
pub fn apply(
    look: Look,
    engine_running: bool,
    data_dir: Option<&Path>,
) -> Result<Option<Outcome>, String> {
    if STOP.load(Ordering::Acquire) {
        return Ok(None);
    }
    let now = read_current()?;
    let previous = match &look.action {
        Action::Restore(previous) if now == look.current && !engine_running => Some(previous),
        _ => None,
    };
    let used = spent(&now, &look.records, previous.is_some());
    let mut consumed = data_dir
        .map(read_consumed)
        .unwrap_or_else(|| look.consumed.clone());
    let before = consumed.len();
    for key in used {
        if !consumed.contains(&key) {
            consumed.push(key);
        }
    }
    if consumed.len() > before {
        match data_dir {
            Some(dir) => {
                // A failure matters only when a value is about to be put back: it could then apply again.
                if let Err(error) = write_consumed(dir, &consumed) {
                    if previous.is_some() {
                        return Err(error);
                    }
                }
            }
            None if previous.is_some() => return Ok(None),
            None => {}
        }
    }
    match previous {
        Some(previous) => {
            write(previous)?;
            Ok(Some(Outcome::Restored { from: now.server }))
        }
        None => Ok(None),
    }
}

/// [`look`] and [`apply`] at once, for the removal, where no lock is held and the engine is not running.
pub fn check(
    legacy_dir: Option<&Path>,
    data_dir: Option<&Path>,
    engine_running: bool,
) -> Result<Option<Outcome>, String> {
    match look(legacy_dir, data_dir, engine_running)? {
        Some(look) => apply(look, engine_running, data_dir),
        None => Ok(None),
    }
}
