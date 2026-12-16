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
//! Only a value the old client is known to have written is ever changed. That takes a record in the old client's
//! own files (which also shows it was installed here), a current value that matches what the record says it wrote
//! (server and bypass list, both exactly), no process of the old client running and nothing listening on the
//! port. A local proxy without such a record may be the user's or an administrator's own: it is left alone.
//! A record is used once: after it was acted on, or once the value no longer matches it, [`LegacyRecord::key`]
//! is kept in `consumed` and the record never applies again, so a value the user sets later is never taken for
//! the old client's.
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
    /// The bypass list the old client wrote with it.
    pub applied_bypass: String,
    /// The WinHTTP proxy before it, as recorded (not yet [`sanitized`]).
    pub previous: WinHttp,
}

impl LegacyRecord {
    /// A text that names this record (owner, what it wrote, what it recorded as before), to keep it as used.
    pub fn key(&self) -> String {
        let owner = match self.owner {
            Owner::Process { pid, started } => format!("p{pid}.{started}"),
            Owner::Unknown => "u".to_string(),
        };
        format!(
            "{owner}|{}|{}|{}|{}|{}",
            self.applied_server,
            self.applied_bypass,
            self.previous.access_type,
            self.previous.server,
            self.previous.bypass
        )
    }

    /// Whether `current` is exactly what the old client wrote: the same server and the same bypass list.
    fn matches(&self, current: &WinHttp) -> bool {
        current.named()
            && self
                .applied_server
                .eq_ignore_ascii_case(current.server.trim())
            && self
                .applied_bypass
                .trim()
                .eq_ignore_ascii_case(current.bypass.trim())
    }
}

/// What to do about the current WinHTTP proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Leave,
    /// Put the value the old client recorded back.
    Restore(WinHttp),
}

/// What was done, for the log, the result and the notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Put back from the old client's record; `from` is the local address it pointed at.
    Restored { from: String },
}

/// Where the check runs from: the old client's folder, whose records are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    pub legacy_dir: Option<PathBuf>,
    /// This client's own data folder, where the records already used are kept ([`CONSUMED_FILE`]). Without it
    /// nothing is ever put back: a record that cannot be marked as used could apply again later.
    pub data_dir: Option<PathBuf>,
}

/// The file in this client's data folder that keeps [`LegacyRecord::key`] of the records that were used.
pub const CONSUMED_FILE: &str = "winhttp-consumed.json";

/// What one look found, before anything is written: the value read, what [`decide`] says about it, and the records
/// and used keys it was decided from. [`machine::apply`] acts on it after checking the value is still the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub current: WinHttp,
    pub action: Action,
    pub records: Vec<LegacyRecord>,
    pub consumed: Vec<String>,
}

/// The used records' keys from the bytes of [`CONSUMED_FILE`]; a file that cannot be read says none.
pub fn parse_consumed(bytes: Option<&[u8]>) -> Vec<String> {
    bytes
        .and_then(|bytes| serde_json::from_slice(bytes).ok())
        .unwrap_or_default()
}

/// `consumed` as the bytes of [`CONSUMED_FILE`], without repeats.
pub fn consumed_bytes(consumed: &[String]) -> Vec<u8> {
    let mut keys: Vec<&String> = Vec::new();
    for key in consumed {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    serde_json::to_vec(&keys).unwrap_or_default()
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
/// Only when the old client recorded that it applied a WinHTTP proxy (and the record is not in `consumed`): while
/// `current` is still exactly that value (server and bypass), the process that owns the record does not run and
/// nothing listens on its port, the recorded previous value goes back (a local one as direct). A changed value,
/// a running owner or a listener is left alone; the copy in `desktop-state.json` names no owner, so the listener
/// check alone stands for it. Without such a record nothing is done, however dead the local proxy looks: it may
/// be the user's own.
///
/// `process_running` says whether the old client's process `(pid, started)` still runs.
pub fn decide(
    current: &WinHttp,
    records: &[LegacyRecord],
    consumed: &[String],
    process_running: impl Fn(u32, u64) -> bool,
    listener: bool,
    engine_running: bool,
) -> Action {
    // The old client only ever wrote a local address; anything else is not its value.
    if !current.named()
        || listener
        || engine_running
        || loopback_endpoints(&current.server).is_none()
    {
        return Action::Leave;
    }
    let matching = records
        .iter()
        .filter(|record| !consumed.contains(&record.key()))
        .find(|record| record.matches(current));
    match matching {
        Some(record) => match record.owner {
            Owner::Process { pid, started } if process_running(pid, started) => Action::Leave,
            _ => Action::Restore(sanitized(&record.previous)),
        },
        None => Action::Leave,
    }
}

/// The records that can never apply any more, to be kept in `consumed`: those the value `current` does not match
/// (the user or another program changed it, or it was put right) and, when `acted` (the value was just put back),
/// the ones it matched. A record that matches and was not acted on stays, so that a look that only found a
/// listener may be repeated.
pub fn spent(current: &WinHttp, records: &[LegacyRecord], acted: bool) -> Vec<String> {
    records
        .iter()
        .filter(|record| acted || !record.matches(current))
        .map(LegacyRecord::key)
        .collect()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawApplied {
    enabled: bool,
    server: String,
    bypass: String,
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
        applied_bypass: applied.bypass.trim().to_string(),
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
pub mod machine;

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
            applied_bypass: "<local>".to_string(),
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

    const GONE_LOCAL: &str = "127.0.0.1:7890";

    fn recorded(owner: Owner, previous: WinHttp) -> LegacyRecord {
        record(owner, GONE_LOCAL, previous)
    }

    fn decide_with(
        current: &WinHttp,
        records: &[LegacyRecord],
        running: impl Fn(u32, u64) -> bool,
        listener: bool,
    ) -> Action {
        decide(current, records, &[], running, listener, false)
    }

    #[test]
    fn a_recorded_value_that_is_still_in_place_is_put_back() {
        let before = proxy("proxy.corp.example:8080");
        let records = [recorded(GONE, before.clone())];
        assert_eq!(
            decide_with(&proxy(GONE_LOCAL), &records, nobody, false),
            Action::Restore(before)
        );
    }

    #[test]
    fn a_listener_on_the_port_holds_a_record_back_even_without_its_process() {
        // A record whose process is gone: something on the port is another program's, and the value is left.
        // (This replaces a test that put the record back over a listener; that overwrote a user's own proxy.)
        for owner in [GONE, Owner::Unknown] {
            let records = [recorded(owner, WinHttp::direct())];
            assert_eq!(
                decide_with(&proxy(GONE_LOCAL), &records, nobody, true),
                Action::Leave
            );
        }
        let records = [recorded(GONE, WinHttp::direct())];
        assert_eq!(
            decide(&proxy(GONE_LOCAL), &records, &[], nobody, false, true),
            Action::Leave
        );
    }

    #[test]
    fn a_value_changed_since_is_left_alone() {
        let records = [recorded(GONE, WinHttp::direct())];
        // Neither another local port nor a proxy elsewhere is the old client's, whatever listens.
        for other in ["127.0.0.1:8080", "proxy.corp.example:8080"] {
            assert_eq!(
                decide_with(&proxy(other), &records, nobody, false),
                Action::Leave
            );
        }
    }

    #[test]
    fn the_bypass_list_must_be_the_one_the_old_client_wrote() {
        let records = [recorded(GONE, WinHttp::direct())];
        for bypass in ["", "*.corp.example", "<local>;10.*"] {
            let mut current = proxy(GONE_LOCAL);
            current.bypass = bypass.to_string();
            assert_eq!(
                decide_with(&current, &records, nobody, false),
                Action::Leave,
                "{bypass:?}"
            );
        }
        let mut current = proxy(GONE_LOCAL);
        current.bypass = " <LOCAL> ".to_string();
        assert_eq!(
            decide_with(&current, &records, nobody, false),
            Action::Restore(WinHttp::direct())
        );
    }

    #[test]
    fn a_dead_local_proxy_without_a_record_is_never_touched() {
        for server in [
            "127.0.0.1:7890",
            "127.9.9.9:7890",
            "localhost:7890",
            "[::1]:7890",
            "http=127.0.0.1:7890;https=127.0.0.1:7890",
        ] {
            assert_eq!(
                decide_with(&proxy(server), &[], nobody, false),
                Action::Leave,
                "{server}"
            );
        }
        // A record for another value is no record for this one.
        let records = [record(GONE, "127.0.0.1:7891", WinHttp::direct())];
        assert_eq!(
            decide_with(&proxy(GONE_LOCAL), &records, nobody, false),
            Action::Leave
        );
    }

    #[test]
    fn a_record_that_was_used_never_applies_again() {
        let records = [recorded(GONE, WinHttp::direct())];
        let current = proxy(GONE_LOCAL);
        // Not acted on and still matching: kept.
        assert!(spent(&current, &records, false).is_empty());
        // Acted on: consumed, so the same value set by the user later is left alone.
        let used = spent(&current, &records, true);
        assert_eq!(used, vec![records[0].key()]);
        assert_eq!(
            decide(&current, &records, &used, nobody, false, false),
            Action::Leave
        );
        // The value no longer matches (the user changed it): consumed too, even when the same value comes back.
        let used = spent(&proxy("127.0.0.1:8080"), &records, false);
        assert_eq!(used, vec![records[0].key()]);
        assert_eq!(
            decide(&current, &records, &used, nobody, false, false),
            Action::Leave
        );
        // Records differ by key, so a second record is not consumed with the first.
        let other = record(GONE, GONE_LOCAL, proxy("proxy.corp.example:8080"));
        assert_ne!(other.key(), records[0].key());
    }

    #[test]
    fn a_record_whose_process_runs_is_left_alone() {
        let records = [recorded(GONE, WinHttp::direct())];
        let running = |pid: u32, started: u64| (pid, started) == (4242, 7);
        assert_eq!(
            decide_with(&proxy(GONE_LOCAL), &records, running, false),
            Action::Leave
        );
        // A record without a process: the old client may run when something listens on its port.
        let records = [recorded(Owner::Unknown, WinHttp::direct())];
        assert_eq!(
            decide_with(&proxy(GONE_LOCAL), &records, nobody, true),
            Action::Leave
        );
        assert_eq!(
            decide_with(&proxy(GONE_LOCAL), &records, nobody, false),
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
            let records = [recorded(GONE, before)];
            assert_eq!(
                decide_with(&proxy(GONE_LOCAL), &records, nobody, false),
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
    fn a_recorded_value_that_is_not_local_is_left_alone() {
        let records = [record(GONE, "proxy.corp.example:8080", WinHttp::direct())];
        assert_eq!(
            decide_with(&proxy("proxy.corp.example:8080"), &records, nobody, false),
            Action::Leave
        );
    }

    #[test]
    fn the_used_records_are_kept_without_repeats_and_read_back() {
        let keys = vec!["a".to_string(), "b".to_string(), "a".to_string()];
        let bytes = consumed_bytes(&keys);
        assert_eq!(
            parse_consumed(Some(&bytes)),
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(parse_consumed(None).is_empty());
        assert!(parse_consumed(Some(b"{ not json")).is_empty());
    }

    #[test]
    fn no_proxy_is_left_alone() {
        let records = [recorded(GONE, WinHttp::direct())];
        assert_eq!(
            decide_with(&WinHttp::direct(), &records, nobody, false),
            Action::Leave
        );
        let off = WinHttp {
            access_type: NO_PROXY,
            ..proxy(GONE_LOCAL)
        };
        assert_eq!(decide_with(&off, &records, nobody, false), Action::Leave);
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
        assert_eq!(records[0].applied_bypass, "<local>");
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
