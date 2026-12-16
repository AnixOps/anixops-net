//! The machine's WinHTTP proxy, the old client's records and the processes, for [`check`].

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use platform_windows::system_integration::{
    read_winhttp_proxy, restore_winhttp_proxy, WindowsWinHttpProxy,
};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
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
    if unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) }
        == 0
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

/// Set when the client shuts down, so that the waits of [`check_at_start`] end.
static STOP: AtomicBool = AtomicBool::new(false);

/// Ends the waits of [`check_at_start`]; call when the client shuts down.
pub fn stop() {
    STOP.store(true, Ordering::Release);
}

/// How long the machine has been up.
fn uptime() -> Duration {
    // SAFETY: takes nothing and returns the tick count.
    Duration::from_millis(unsafe { GetTickCount64() })
}

/// Waits for `time` in short steps; `false` when the client shut down meanwhile.
fn wait(time: Duration) -> bool {
    let end = Instant::now() + time;
    while Instant::now() < end {
        if STOP.load(Ordering::Acquire) {
            return false;
        }
        thread::sleep(Duration::from_millis(500).min(end - Instant::now()));
    }
    !STOP.load(Ordering::Acquire)
}

/// One look: the current value and what [`decide`] says about it; `None` while WinHTTP names no proxy.
fn look(
    legacy_dir: Option<&Path>,
    engine_running: bool,
) -> Result<Option<(WinHttp, Action)>, String> {
    let read = read_winhttp_proxy()
        .map_err(|error| format!("the WinHTTP proxy could not be read: {}", error.message))?;
    let current = WinHttp {
        access_type: read.access_type,
        server: read.server,
        bypass: read.bypass,
    };
    if !current.named() {
        return Ok(None);
    }
    let records = legacy_dir.map(read_records).unwrap_or_default();
    let listener =
        loopback_endpoints(&current.server).is_some_and(|addresses| any_listener(&addresses));
    let action = decide(
        &current,
        &records,
        process_running,
        listener,
        engine_running,
    );
    Ok(Some((current, action)))
}

fn apply(current: &WinHttp, action: Action) -> Result<Option<Outcome>, String> {
    let from = current.server.clone();
    match action {
        Action::Leave => Ok(None),
        Action::Restore(previous) => {
            write(&previous)?;
            Ok(Some(Outcome::Restored { from }))
        }
        Action::Reset => {
            write(&WinHttp::direct())?;
            Ok(Some(Outcome::Reset { from }))
        }
    }
}

/// Looks at the machine's WinHTTP proxy and, when [`decide`] says so, puts the old client's recorded value
/// back or resets it to direct, at once: for the user's "restore network settings" and the removal.
/// `legacy_dir` is the old client's data folder, whose files are only read. `None`: nothing to do. Can take a
/// few seconds (the port probe); call it without a lock held where it matters.
pub fn check(
    legacy_dir: Option<&Path>,
    engine_running: bool,
) -> Result<Option<Outcome>, String> {
    match look(legacy_dir, engine_running)? {
        Some((current, action)) => apply(&current, action),
        None => Ok(None),
    }
}

/// The look when the service starts. A record that matches is put back at once. A reset without a record waits
/// until the machine has been up [`BOOT_GRACE`], looks again, waits [`RECHECK_AFTER`] and looks once more, and
/// resets only if [`agree`] says so (`engine_running` is asked afresh each time). Ends without doing anything
/// when [`stop`] is called during a wait.
pub fn check_at_start(
    legacy_dir: Option<&Path>,
    engine_running: &dyn Fn() -> bool,
) -> Result<Option<Outcome>, String> {
    let Some((first, action)) = look(legacy_dir, engine_running())? else {
        return Ok(None);
    };
    if action != Action::Reset {
        return apply(&first, action);
    }
    if !wait(BOOT_GRACE.saturating_sub(uptime())) {
        return Ok(None);
    }
    let Some((first, action)) = look(legacy_dir, engine_running())? else {
        return Ok(None);
    };
    if action != Action::Reset {
        // A record or a listener appeared: the same rules as at once.
        return apply(&first, action);
    }
    if !wait(RECHECK_AFTER) {
        return Ok(None);
    }
    let Some((second, again)) = look(legacy_dir, engine_running())? else {
        return Ok(None);
    };
    let action = agree((&first, &action), (&second, &again));
    apply(&second, action)
}
