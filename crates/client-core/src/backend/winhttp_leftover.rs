//! A machine-wide WinHTTP proxy left pointing at a local port that nothing listens on.
//!
//! WinHTTP is what Windows services, games and launchers read; a value left in it (`127.0.0.1:7890`) cuts all of
//! them off from the network, and the native client never writes it (`docs/architecture/desktop-native.md`). It
//! was left by an earlier client: the older desktop one, which set it through version 0.x and (as a leftover of such a
//! session) later, or a portable 0.3 beta that had no way back at all. That client puts its own settings back
//! itself, but not once the user has moved to this one, so the service does it (on start, on "restore network
//! settings" and at removal).
//!
//! What to do is decided by [`decide`], which touches nothing: the current value, what the old client recorded,
//! whether anything listens on the port and whether the engine of this client runs. The file reading, the port
//! probe and the writing are in [`machine`] (Windows).
//!
//! A proxy that is only a local address with nobody listening may be a program the user has not started yet (a
//! proxy tool that starts after the service at boot). So when the service starts, a reset without a record waits
//! for [`BOOT_GRACE`] since the machine started, looks again, waits [`RECHECK_AFTER`] and looks once more; only if
//! [`agree`] finds both looks the same does it reset. A record that matches is put back at once, and so is the
//! user's own "restore network settings" and the removal, where the client asks or is leaving.
//!
//! The old client's records are only ever read (`legacy_windows` promises the old folder is left as it was):
//! `owned-proxy.json` (since 1.0: the process that owns the proxy, what it applied, what to put back) and the
//! `proxy_snapshot` / `applied_proxy` copy in `desktop-state.json`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

/// `WINHTTP_ACCESS_TYPE_NO_PROXY` and `WINHTTP_ACCESS_TYPE_NAMED_PROXY` (winhttp.h).
pub const NO_PROXY: u32 = 1;
pub const NAMED_PROXY: u32 = 3;

/// How long after the machine started the service waits before it resets a local proxy that has no record: a
/// proxy tool the user starts at login has had time to listen by then. A service that starts later waits no more.
pub const BOOT_GRACE: Duration = Duration::from_secs(5 * 60);

/// How long after the first look the service looks again, so that a program that was only slow to start, or a
/// value the user is changing, is not mistaken for a leftover.
pub const RECHECK_AFTER: Duration = Duration::from_secs(60);

/// How long a connect to a local port may take before it is taken as "something is there". Windows answers a
/// connect to a closed local port only after it has retried the refused attempt (about two seconds), so the limit
/// is well above that: a shorter one reads an empty port as a listener.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the WinHTTP proxy says, in the shape of `WINHTTP_PROXY_INFO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinHttp {
    pub access_type: u32,
    pub server: String,
    pub bypass: String,
}

impl WinHttp {
    pub fn direct() -> Self {
        Self {
            access_type: NO_PROXY,
            server: String::new(),
            bypass: String::new(),
        }
    }

    fn named(&self) -> bool {
        self.access_type == NAMED_PROXY && !self.server.trim().is_empty()
    }
}

/// Who applied a recorded proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The old client's process (its id and creation time in `FILETIME` ticks; 0 when it was not read).
    Process { pid: u32, started: u64 },
    /// The record names no process (the copy in `desktop-state.json`): a listener on the applied port is the only
    /// sign that the old client may still run.
    Unknown,
}

/// A record that the old client applied a WinHTTP proxy, and what it was before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyRecord {
    pub owner: Owner,
    /// The WinHTTP server the old client wrote.
    pub applied_server: String,
    /// The WinHTTP proxy before it, as recorded (not yet [`sanitized`]).
    pub previous: WinHttp,
}

/// What to do about the current WinHTTP proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Leave,
    /// Put the value the old client recorded back.
    Restore(WinHttp),
    /// No proxy: it points at a dead local port and nothing recorded what was there.
    Reset,
}

/// What was done, for the log, the result and the notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Put back from the old client's record; `from` is the local address it pointed at.
    Restored { from: String },
    /// Set to direct because the local address `from` had no listener.
    Reset { from: String },
}

/// Where the check runs from: the old client's folder, whose records are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    pub legacy_dir: Option<PathBuf>,
}

/// `previous` as it may be put back: a proxy on a local address is what a crashed session leaves, never what a
/// user had chosen to go back to, so it becomes "no proxy".
pub fn sanitized(previous: &WinHttp) -> WinHttp {
    if previous.named() && loopback_endpoints(&previous.server).is_none() {
        previous.clone()
    } else {
        WinHttp::direct()
    }
}

/// The socket addresses of `server` (`host:port`, `scheme=host:port` entries separated by `;` or spaces, `[::1]:80`),
/// when every entry is on this machine (127.0.0.0/8, `::1`, `localhost`); `None` when any entry is somewhere else
/// or `server` names nothing. A missing port is 80, as WinHTTP reads it. `localhost` is both `127.0.0.1` and `::1`.
pub fn loopback_endpoints(server: &str) -> Option<Vec<SocketAddr>> {
    let mut found = Vec::new();
    for entry in server
        .split([';', ' ', '\t'])
        .filter(|entry| !entry.is_empty())
    {
        let entry = entry.rsplit_once('=').map_or(entry, |(_, address)| address);
        let entry = entry
            .split_once("://")
            .map_or(entry, |(_, address)| address);
        let entry = entry.split('/').next().unwrap_or_default();
        let (host, port) = match entry.strip_prefix('[') {
            Some(rest) => {
                let (host, tail) = rest.split_once(']')?;
                (host, tail.strip_prefix(':'))
            }
            None => match entry.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (entry, None),
            },
        };
        let port = match port {
            Some(port) => port.parse::<u16>().ok().filter(|port| *port != 0)?,
            None => 80,
        };
        if host.eq_ignore_ascii_case("localhost") {
            found.push(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port));
            found.push(SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port));
            continue;
        }
        match host.parse::<IpAddr>() {
            Ok(address) if address.is_loopback() => found.push(SocketAddr::new(address, port)),
            _ => return None,
        }
    }
    (!found.is_empty()).then_some(found)
}

/// Whether anything listens on one of `addresses`. A connect that fails for any reason but "refused" (a timeout,
/// a filter dropping it) does not show an empty port, and counts as a listener: the proxy is then left alone.
pub fn any_listener(addresses: &[SocketAddr]) -> bool {
    addresses.iter().any(|address| {
        match TcpStream::connect_timeout(address, PROBE_TIMEOUT) {
            Ok(_) => true,
            Err(error) => {
                // An address family this machine lacks (no IPv6 loopback) is no listener either.
                let unreachable = matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::AddrNotAvailable
                );
                !unreachable
            }
        }
    })
}

/// What to do about `current`.
///
/// 1. When the old client recorded that it applied a WinHTTP proxy: while `current` is still that value and the
///    process that owns the record does not run, the recorded previous value goes back (a local one as direct).
///    A changed value, or an owner that runs, is left alone. The copy in `desktop-state.json` names no owner,
///    so a listener on its port stands for one.
/// 2. Without such a record: a proxy on this machine that nothing listens on, while the engine of this client
///    does not run, is reset to direct. Anything else (a proxy elsewhere, a listener, a running engine) is left.
///
/// `process_running` says whether the old client's process `(pid, started)` still runs.
pub fn decide(
    current: &WinHttp,
    records: &[LegacyRecord],
    process_running: impl Fn(u32, u64) -> bool,
    listener: bool,
    engine_running: bool,
) -> Action {
    if !current.named() {
        return Action::Leave;
    }
    if !records.is_empty() {
        let matching: Vec<&LegacyRecord> = records
            .iter()
            .filter(|record| {
                record
                    .applied_server
                    .eq_ignore_ascii_case(current.server.trim())
            })
            .collect();
        if matching.is_empty() {
            // Changed since by the user or another program.
            return Action::Leave;
        }
        let owner_runs = matching.iter().any(|record| match record.owner {
            Owner::Process { pid, started } => process_running(pid, started),
            Owner::Unknown => listener,
        });
        if owner_runs {
            return Action::Leave;
        }
        return Action::Restore(sanitized(&matching[0].previous));
    }
    if loopback_endpoints(&current.server).is_none() || listener || engine_running {
        return Action::Leave;
    }
    Action::Reset
}

/// What two looks at the same proxy, [`RECHECK_AFTER`] apart, decide: a reset only when the value is the same
/// both times and both say reset (nothing began to listen, the engine did not start, no record appeared);
/// anything else is left alone. Only a reset needs this; a restore from a record is acted on at once.
pub fn agree(first: (&WinHttp, &Action), second: (&WinHttp, &Action)) -> Action {
    if first.0 == second.0 && *first.1 == Action::Reset && *second.1 == Action::Reset {
        Action::Reset
    } else {
        Action::Leave
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawApplied {
    enabled: bool,
    server: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawSnapshot {
    winhttp_access_type: u32,
    winhttp_server: String,
    winhttp_bypass: String,
    /// Snapshots since 1.0: connecting left WinHTTP alone, so a local WinHTTP proxy is not the old client's.
    winhttp_untouched: bool,
    applied: Option<RawApplied>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawOwner {
    pid: u32,
    started: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawRecord {
    owner: RawOwner,
    applied: RawApplied,
    snapshot: RawSnapshot,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawOwned {
    records: Vec<RawRecord>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawDesktop {
    proxy_snapshot: Option<RawSnapshot>,
    applied_proxy: Option<RawApplied>,
}

/// The record a snapshot and the proxy applied with it make, when they say a WinHTTP proxy was applied.
fn record_of(owner: Owner, applied: &RawApplied, snapshot: &RawSnapshot) -> Option<LegacyRecord> {
    if !applied.enabled || applied.server.trim().is_empty() || snapshot.winhttp_untouched {
        return None;
    }
    Some(LegacyRecord {
        owner,
        applied_server: applied.server.trim().to_string(),
        previous: WinHttp {
            access_type: snapshot.winhttp_access_type,
            server: snapshot.winhttp_server.clone(),
            bypass: snapshot.winhttp_bypass.clone(),
        },
    })
}

/// The records of the old client's `owned-proxy.json` and `desktop-state.json` (the bytes of either, when the
/// file exists) that say it applied a WinHTTP proxy. A file that cannot be read as such says nothing.
pub fn parse_records(owned: Option<&[u8]>, desktop: Option<&[u8]>) -> Vec<LegacyRecord> {
    let mut records = Vec::new();
    if let Some(owned) = owned.and_then(|bytes| serde_json::from_slice::<RawOwned>(bytes).ok()) {
        for record in &owned.records {
            let owner = Owner::Process {
                pid: record.owner.pid,
                started: record.owner.started,
            };
            records.extend(record_of(owner, &record.applied, &record.snapshot));
        }
    }
    if let Some(desktop) =
        desktop.and_then(|bytes| serde_json::from_slice::<RawDesktop>(bytes).ok())
    {
        if let Some(snapshot) = &desktop.proxy_snapshot {
            let applied = desktop.applied_proxy.as_ref().or(snapshot.applied.as_ref());
            records
                .extend(applied.and_then(|applied| record_of(Owner::Unknown, applied, snapshot)));
        }
    }
    records
}

#[cfg(windows)]
pub mod machine {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn proxy(server: &str) -> WinHttp {
        WinHttp {
            access_type: NAMED_PROXY,
            server: server.to_string(),
            bypass: "<local>".to_string(),
        }
    }

    fn record(owner: Owner, applied: &str, previous: WinHttp) -> LegacyRecord {
        LegacyRecord {
            owner,
            applied_server: applied.to_string(),
            previous,
        }
    }

    const GONE: Owner = Owner::Process {
        pid: 4242,
        started: 7,
    };

    fn nobody(_: u32, _: u64) -> bool {
        false
    }

    #[test]
    fn a_recorded_value_that_is_still_in_place_is_put_back() {
        let before = proxy("proxy.corp.example:8080");
        let records = [record(GONE, "127.0.0.1:7890", before.clone())];
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &records, nobody, false, false),
            Action::Restore(before)
        );
        // A listener on the port does not hold the record back when its owner is gone: it is not the old client's.
        let direct = WinHttp::direct();
        let records = [record(GONE, "127.0.0.1:7890", direct.clone())];
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &records, nobody, true, false),
            Action::Restore(direct)
        );
    }

    #[test]
    fn a_value_changed_since_is_left_alone() {
        let records = [record(GONE, "127.0.0.1:7890", WinHttp::direct())];
        // Neither another local port nor a proxy elsewhere is the old client's, whatever listens.
        for other in ["127.0.0.1:8080", "proxy.corp.example:8080"] {
            assert_eq!(
                decide(&proxy(other), &records, nobody, false, false),
                Action::Leave
            );
        }
    }

    #[test]
    fn a_record_whose_process_runs_is_left_alone() {
        let records = [record(GONE, "127.0.0.1:7890", WinHttp::direct())];
        let running = |pid: u32, started: u64| (pid, started) == (4242, 7);
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &records, running, false, false),
            Action::Leave
        );
        // A record without a process: the old client may run when something listens on its port.
        let records = [record(Owner::Unknown, "127.0.0.1:7890", WinHttp::direct())];
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &records, nobody, true, false),
            Action::Leave
        );
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &records, nobody, false, false),
            Action::Restore(WinHttp::direct())
        );
    }

    #[test]
    fn a_previous_value_on_this_machine_goes_back_as_direct() {
        for before in [
            proxy("127.0.0.1:7890"),
            proxy("http=127.0.0.1:1080;https=localhost:1080"),
            proxy("[::1]:7890"),
        ] {
            let records = [record(GONE, "127.0.0.1:7890", before)];
            assert_eq!(
                decide(&proxy("127.0.0.1:7890"), &records, nobody, false, false),
                Action::Restore(WinHttp::direct())
            );
        }
        // One that was never a proxy stays what it was recorded as: direct.
        assert_eq!(sanitized(&WinHttp::direct()), WinHttp::direct());
        assert_eq!(
            sanitized(&WinHttp {
                access_type: 0,
                ..proxy("")
            }),
            WinHttp::direct()
        );
    }

    #[test]
    fn a_dead_local_proxy_without_a_record_is_reset() {
        for server in [
            "127.0.0.1:7890",
            "127.9.9.9:7890",
            "localhost:7890",
            "[::1]:7890",
            "http=127.0.0.1:7890;https=127.0.0.1:7890",
        ] {
            assert_eq!(
                decide(&proxy(server), &[], nobody, false, false),
                Action::Reset,
                "{server}"
            );
        }
    }

    #[test]
    fn a_local_proxy_with_a_listener_or_a_running_engine_is_left_alone() {
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &[], nobody, true, false),
            Action::Leave
        );
        assert_eq!(
            decide(&proxy("127.0.0.1:7890"), &[], nobody, false, true),
            Action::Leave
        );
    }

    #[test]
    fn a_proxy_elsewhere_or_none_is_left_alone() {
        for server in [
            "10.0.0.2:7890",
            "proxy.corp.example:8080",
            "127.0.0.1:7890;10.0.0.2:8080",
            "128.0.0.1:7890",
            "127.0.0.1.example.com:7890",
        ] {
            assert_eq!(
                decide(&proxy(server), &[], nobody, false, false),
                Action::Leave,
                "{server}"
            );
        }
        assert_eq!(
            decide(&WinHttp::direct(), &[], nobody, false, false),
            Action::Leave
        );
        let off = WinHttp {
            access_type: NO_PROXY,
            ..proxy("127.0.0.1:7890")
        };
        assert_eq!(decide(&off, &[], nobody, false, false), Action::Leave);
    }

    #[test]
    fn servers_are_read_as_winhttp_reads_them() {
        let one = |text: &str| loopback_endpoints(text).unwrap();
        assert_eq!(
            one("127.0.0.1:7890"),
            vec!["127.0.0.1:7890".parse().unwrap()]
        );
        assert_eq!(one("127.0.0.1"), vec!["127.0.0.1:80".parse().unwrap()]);
        assert_eq!(
            one("http://127.0.0.1:7890/"),
            vec!["127.0.0.1:7890".parse().unwrap()]
        );
        assert_eq!(one("[::1]:7890"), vec!["[::1]:7890".parse().unwrap()]);
        assert_eq!(one("LocalHost:1080").len(), 2);
        assert_eq!(one("socks=127.0.0.1:1080 http=127.0.0.1:8080").len(), 2);
        assert_eq!(loopback_endpoints(""), None);
        assert_eq!(loopback_endpoints("127.0.0.1:99999"), None);
        assert_eq!(loopback_endpoints("127.0.0.1:0"), None);
    }

    #[test]
    fn a_reset_needs_two_looks_that_agree() {
        let value = proxy("127.0.0.1:7890");
        let reset = Action::Reset;
        assert_eq!(agree((&value, &reset), (&value, &reset)), Action::Reset);
        // The value changed between the looks.
        let other = proxy("127.0.0.1:7891");
        assert_eq!(agree((&value, &reset), (&other, &reset)), Action::Leave);
        let mut bypass = value.clone();
        bypass.bypass = "x".to_string();
        assert_eq!(agree((&value, &reset), (&bypass, &reset)), Action::Leave);
        // A listener (or the engine, or a record) showed up: the second look says leave, or restore.
        for later in [Action::Leave, Action::Restore(WinHttp::direct())] {
            assert_eq!(agree((&value, &reset), (&value, &later)), Action::Leave);
            assert_eq!(agree((&value, &later), (&value, &reset)), Action::Leave);
        }
    }

    #[test]
    fn the_waits_are_five_minutes_and_one() {
        assert_eq!(BOOT_GRACE, Duration::from_secs(300));
        assert_eq!(RECHECK_AFTER, Duration::from_secs(60));
    }

    #[test]
    fn a_listening_port_is_found_and_a_closed_one_is_not() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        assert!(any_listener(&[address]));
        drop(listener);
        assert!(!any_listener(&[address]));
    }

    const OWNED: &str = r#"{"records":[
        {"user":"S-1-5-21-1-2-3-1001","owner":{"pid":4242,"started":7},
         "applied":{"enabled":true,"server":"127.0.0.1:7890","bypass":"<local>"},
         "snapshot":{"enabled":false,"server":"","bypass":"",
            "winhttp_access_type":3,"winhttp_server":"proxy.corp.example:8080","winhttp_bypass":"",
            "winhttp_untouched":false}},
        {"owner":{"pid":9,"started":1},
         "applied":{"enabled":true,"server":"127.0.0.1:7891","bypass":"<local>"},
         "snapshot":{"enabled":false,"server":"","bypass":"","winhttp_access_type":1,
            "winhttp_server":"","winhttp_bypass":"","winhttp_untouched":true}}
    ]}"#;

    const DESKTOP: &str = r#"{"routing_mode":"rule",
        "proxy_snapshot":{"enabled":false,"server":"","bypass":"",
            "winhttp_access_type":3,"winhttp_server":"10.1.1.1:3128","winhttp_bypass":""},
        "applied_proxy":{"enabled":true,"server":"127.0.0.1:7890","bypass":"<local>"}}"#;

    #[test]
    fn the_old_clients_records_are_read() {
        let records = parse_records(Some(OWNED.as_bytes()), Some(DESKTOP.as_bytes()));
        // The owner record that left WinHTTP alone (`winhttp_untouched`) says nothing about it.
        assert_eq!(records.len(), 2);
        assert_eq!(
            records[0],
            record(
                Owner::Process {
                    pid: 4242,
                    started: 7
                },
                "127.0.0.1:7890",
                proxy("proxy.corp.example:8080").with_bypass("")
            )
        );
        assert_eq!(records[1].owner, Owner::Unknown);
        assert_eq!(records[1].previous.server, "10.1.1.1:3128");
    }

    #[test]
    fn records_that_say_nothing_are_not_records() {
        assert!(parse_records(None, None).is_empty());
        assert!(parse_records(Some(b"{ not json"), Some(b"[]")).is_empty());
        // The user's case: a desktop state with an empty snapshot and nothing applied.
        let empty = br#"{"proxy_snapshot":{"enabled":false,"server":"","bypass":"",
            "winhttp_access_type":0,"winhttp_server":"","winhttp_bypass":""},"applied_proxy":null}"#;
        assert!(parse_records(None, Some(empty)).is_empty());
        let nothing = br#"{"proxy_snapshot":null,"applied_proxy":null}"#;
        assert!(parse_records(None, Some(nothing)).is_empty());
    }

    impl WinHttp {
        fn with_bypass(mut self, bypass: &str) -> Self {
            self.bypass = bypass.to_string();
            self
        }
    }
}
