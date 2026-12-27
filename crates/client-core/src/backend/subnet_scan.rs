//! The machines behind an advertised subnet (docs/mesh-ui.md, 子网内的设备): they run no client, so this device asks
//! them itself. A scan runs only when the user asks for it, on a thread of its own. What it finds is kept in one
//! file of this device; it goes to no other member and to no panel, and no name or address of it is logged.

mod packet;
mod probe;

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::mesh_dns::private_prefix;

/// The file under the client's data folder.
pub const FILE: &str = "subnet-devices.json";
/// The shortest prefix a scan takes: 1022 hosts.
pub const MIN_PREFIX: u8 = 22;
/// The addresses of the proxy's own tunnel interfaces (Linux and Android; Windows), from which packets into the mesh
/// leave when the proxy's engine carries it.
const TUNNEL_SOURCES: [Ipv4Addr; 2] = [Ipv4Addr::new(198, 18, 0, 1), Ipv4Addr::new(172, 19, 0, 1)];

/// An IPv4 range that may be scanned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    network: u32,
    prefix: u8,
}

impl Range {
    /// `text` in CIDR form, or why it is not scanned: `ipv6`, `too_large`, `not_private` or `not_advertised` (it is
    /// no range at all).
    pub fn parse(text: &str) -> Result<Range, &'static str> {
        if text.contains(':') {
            return Err("ipv6");
        }
        let (address, prefix) = text.trim().split_once('/').unwrap_or((text.trim(), "32"));
        let address: Ipv4Addr = address.parse().map_err(|_| "not_advertised")?;
        let prefix: u8 = prefix.parse().map_err(|_| "not_advertised")?;
        if prefix > 32 {
            return Err("not_advertised");
        }
        if prefix < MIN_PREFIX {
            return Err("too_large");
        }
        let network = u32::from(address) & (u32::MAX << (32 - u32::from(prefix)));
        if !private_prefix(IpAddr::V4(Ipv4Addr::from(network)), prefix) {
            return Err("not_private");
        }
        Ok(Range { network, prefix })
    }

    /// The host addresses, without the network and broadcast addresses where the range has them.
    pub fn hosts(&self) -> Vec<Ipv4Addr> {
        let size = 1u32 << (32 - u32::from(self.prefix));
        let edge = u32::from(size > 2);
        (edge..size - edge)
            .map(|offset| Ipv4Addr::from(self.network + offset))
            .collect()
    }

    pub fn text(&self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.network), self.prefix)
    }
}

/// A device a scan has seen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub address: Ipv4Addr,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether it answered the last scan of its range.
    pub online: bool,
    /// When it last answered, in seconds since 1970.
    pub last_seen: u64,
}

/// The last scan of one range.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scanned {
    scanned_at: u64,
    devices: Vec<Found>,
}

/// The file: network id, then range.
type Saved = BTreeMap<String, BTreeMap<String, Scanned>>;

fn load(dir: &Path) -> Saved {
    fs::read(dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn store(dir: &Path, saved: &Saved) -> Option<()> {
    let bytes = serde_json::to_vec(saved).ok()?;
    fs::create_dir_all(dir).ok()?;
    let temporary = dir.join(".subnet-devices.tmp");
    fs::write(&temporary, bytes).ok()?;
    fs::rename(&temporary, dir.join(FILE)).ok()
}

/// `previous` after a scan in which `answers` were heard: the others stay, offline.
fn merge(previous: &[Found], answers: &probe::Answers, now: u64) -> Vec<Found> {
    let mut devices: BTreeMap<Ipv4Addr, Found> = previous
        .iter()
        .map(|found| {
            let found = Found {
                online: false,
                ..found.clone()
            };
            (found.address, found)
        })
        .collect();
    for (address, name) in answers {
        let name = name
            .clone()
            .or_else(|| devices.get(address).and_then(|found| found.name.clone()));
        devices.insert(
            *address,
            Found {
                address: *address,
                name,
                online: true,
                last_seen: now,
            },
        );
    }
    devices.into_values().collect()
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn connected(status: &Value) -> bool {
    let network = &status["network"];
    matches!(text(network, "state"), "joined" | "partial")
        && network["engineRunning"].as_bool() != Some(false)
}

/// Every subnet some member of the status advertises, as written there.
fn advertised(status: &Value) -> Vec<&str> {
    let own = list(&status["self"], "subnets").iter();
    let members = list(status, "members")
        .iter()
        .flat_map(|member| list(member, "subnets"));
    let rows = list(status, "subnets")
        .iter()
        .filter(|row| text(row, "state") != "refused" && !list(row, "advertisers").is_empty())
        .filter_map(|row| row.get("cidr"));
    let mut advertised: Vec<&str> = own
        .chain(members)
        .chain(rows)
        .filter_map(Value::as_str)
        .collect();
    advertised.sort_unstable();
    advertised.dedup();
    advertised
}

/// What a scan of one range needs to know of the status.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    range: Range,
    /// This device advertises the range: it is on the local network, not across the mesh.
    own: bool,
    /// This device's virtual address.
    address: Option<Ipv4Addr>,
}

/// Whether `subnet` may be scanned now, or why not.
fn plan(status: &Value, subnet: &str) -> Result<Plan, &'static str> {
    if !connected(status) {
        return Err("not_connected");
    }
    let range = Range::parse(subnet)?;
    let same = |cidr: &str| Range::parse(cidr) == Ok(range);
    if !advertised(status).iter().any(|cidr| same(cidr)) {
        return Err("not_advertised");
    }
    let me = text(&status["self"], "id");
    let rows: Vec<&Value> = list(status, "subnets")
        .iter()
        .filter(|row| same(text(row, "cidr")))
        .collect();
    let own = list(&status["self"], "subnets")
        .iter()
        .filter_map(Value::as_str)
        .any(same)
        || !me.is_empty()
            && rows
                .iter()
                .flat_map(|row| list(row, "advertisers"))
                .any(|advertiser| text(advertiser, "member") == me);
    // A range the engine keeps local would be scanned on this device's own network and shown as the member's.
    if !own
        && rows
            .iter()
            .any(|row| text(row, "route") == "local" || row["localOverlap"].as_bool() == Some(true))
    {
        return Err("local_overlap");
    }
    let address = text(&status["self"], "address");
    Ok(Plan {
        range,
        own,
        address: address.split('/').next().unwrap_or_default().parse().ok(),
    })
}

/// How the scan of one range stands.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Scanning { done: usize, total: usize },
    Done { found: usize },
    Failed(&'static str),
}

/// Network id and range.
type Key = (String, String);

#[derive(Default)]
struct Jobs {
    running: Option<Key>,
    states: BTreeMap<Key, State>,
}

/// The scans of this run of the core; one at a time.
#[derive(Default)]
pub struct Scanner {
    jobs: Arc<Mutex<Jobs>>,
}

fn lock(jobs: &Mutex<Jobs>) -> MutexGuard<'_, Jobs> {
    jobs.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frees the scanner when the scan's thread ends, however it ends.
struct Running {
    jobs: Arc<Mutex<Jobs>>,
    key: Key,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut jobs = lock(&self.jobs);
        jobs.running = None;
        if matches!(jobs.states.get(&self.key), Some(State::Scanning { .. })) {
            jobs.states
                .insert(self.key.clone(), State::Failed("failed"));
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn key(status: &Value, subnet: &str) -> Key {
    let range = Range::parse(subnet).map_or_else(|_| subnet.to_string(), |range| range.text());
    (text(&status["network"], "id").to_string(), range)
}

fn scan(plan: &Plan, progress: impl FnMut(usize)) -> Result<probe::Answers, &'static str> {
    let hosts = plan.range.hosts();
    let resolver = *hosts.first().ok_or("failed")?;
    if !plan.own {
        let source = probe::source_for(resolver);
        let through_mesh = matches!(source, Some(IpAddr::V4(source))
            if Some(source) == plan.address || TUNNEL_SOURCES.contains(&source));
        if !through_mesh {
            return Err("not_routed");
        }
    }
    probe::run(&hosts, resolver, progress)
}

impl Scanner {
    /// Starts a scan of `subnet` as `status` (a `mesh_status` answer) has it and returns at once. A refusal is
    /// kept as the range's state, where the page reads it.
    pub fn start(&self, dir: &Path, status: &Value, subnet: &str) {
        let key = key(status, subnet);
        let planned = plan(status, subnet);
        let mut jobs = lock(&self.jobs);
        if jobs.running.as_ref() == Some(&key) {
            return;
        }
        let planned = match planned {
            Ok(_) if jobs.running.is_some() => Err("busy"),
            other => other,
        };
        let planned = match planned {
            Ok(planned) => planned,
            Err(code) => {
                jobs.states.insert(key, State::Failed(code));
                return;
            }
        };
        jobs.running = Some(key.clone());
        let total = planned.range.hosts().len();
        jobs.states
            .insert(key.clone(), State::Scanning { done: 0, total });
        drop(jobs);
        let running = Running {
            jobs: Arc::clone(&self.jobs),
            key,
        };
        let dir: PathBuf = dir.to_path_buf();
        // A thread that cannot start drops `running`, which records the failure.
        let _ = thread::Builder::new()
            .name("subnet-scan".to_string())
            .spawn(move || {
                // Moved whole: it frees the scanner when it is dropped.
                let running = running;
                let answers = scan(&planned, |done| {
                    lock(&running.jobs)
                        .states
                        .insert(running.key.clone(), State::Scanning { done, total });
                });
                let state = match answers {
                    Ok(answers) => {
                        let mut saved = load(&dir);
                        let (network, range) = running.key.clone();
                        let entry = saved.entry(network).or_default().entry(range).or_default();
                        entry.scanned_at = now();
                        entry.devices = merge(&entry.devices, &answers, entry.scanned_at);
                        match store(&dir, &saved) {
                            Some(()) => State::Done {
                                found: answers.len(),
                            },
                            None => State::Failed("failed"),
                        }
                    }
                    Err(code) => State::Failed(code),
                };
                lock(&running.jobs)
                    .states
                    .insert(running.key.clone(), state);
            });
    }

    /// What the mesh page shows: `{ scannable, scans, devices, scanned }`. `scannable` are the advertised IPv4
    /// subnets while the network is connected, `scans` how each one's last scan stands (keyed as advertised),
    /// `devices` the named devices and `scanned` what the scans of the advertised subnets found.
    pub fn answer(&self, dir: &Path, status: &Value, named: &Value) -> Value {
        let network = text(&status["network"], "id");
        let saved = load(dir);
        let jobs = lock(&self.jobs);
        let mut scannable = Vec::new();
        let mut scans = Map::new();
        let mut scanned: BTreeMap<Ipv4Addr, Found> = BTreeMap::new();
        for subnet in advertised(status) {
            if subnet.contains(':') {
                continue;
            }
            if connected(status) {
                scannable.push(subnet);
            }
            let key = key(status, subnet);
            let kept = saved.get(network).and_then(|ranges| ranges.get(&key.1));
            let state = jobs.states.get(&key).cloned().or_else(|| {
                kept.map(|kept| State::Done {
                    found: kept.devices.iter().filter(|found| found.online).count(),
                })
            });
            if let Some(state) = state {
                let state = match state {
                    State::Scanning { done, total } => {
                        json!({ "state": "scanning", "done": done, "total": total })
                    }
                    State::Done { found } => json!({ "state": "done", "found": found }),
                    State::Failed(code) => json!({ "state": "failed", "error": code }),
                };
                scans.insert(subnet.to_string(), state);
            }
            for found in kept.map(|kept| kept.devices.as_slice()).unwrap_or_default() {
                // Two ranges may overlap: the later answer is the one that counts.
                if scanned
                    .get(&found.address)
                    .is_none_or(|known| known.last_seen <= found.last_seen)
                {
                    scanned.insert(found.address, found.clone());
                }
            }
        }
        json!({
            "scannable": scannable,
            "scans": scans,
            "devices": named,
            "scanned": scanned.into_values().collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Value {
        json!({
            "network": { "id": "office", "state": "joined" },
            "self": { "id": "me", "address": "10.144.0.2/24" },
            "members": [{ "id": "gw", "subnets": ["192.168.1.0/24", "10.0.0.0/16", "fd00::/64"] }],
            "subnets": [
                { "cidr": "172.16.4.0/22", "advertisers": [{ "member": "gw" }], "route": "local" },
                { "cidr": "192.168.9.0/24", "advertisers": [{ "member": "me" }], "route": "local" },
                { "cidr": "192.168.7.0/24", "advertisers": [{ "member": "gw" }], "state": "refused" },
                { "cidr": "203.0.113.0/24", "advertisers": [{ "member": "gw" }] },
            ],
        })
    }

    #[test]
    fn only_small_private_ipv4_ranges_are_taken() {
        assert_eq!(
            Range::parse("192.168.1.7/24").unwrap().text(),
            "192.168.1.0/24"
        );
        assert_eq!(Range::parse("192.168.1.0/24").unwrap().hosts().len(), 254);
        assert_eq!(Range::parse("172.16.4.0/22").unwrap().hosts().len(), 1022);
        assert_eq!(Range::parse("10.0.0.4/31").unwrap().hosts().len(), 2);
        assert_eq!(Range::parse("10.0.0.4").unwrap().hosts().len(), 1);
        assert_eq!(Range::parse("100.64.0.0/24").map(|_| ()), Ok(()));
        assert_eq!(Range::parse("10.0.0.0/21"), Err("too_large"));
        assert_eq!(Range::parse("0.0.0.0/0"), Err("too_large"));
        assert_eq!(Range::parse("203.0.113.0/24"), Err("not_private"));
        assert_eq!(Range::parse("fd00::/64"), Err("ipv6"));
        assert_eq!(Range::parse("10.0.0.0/33"), Err("not_advertised"));
    }

    #[test]
    fn only_an_advertised_range_of_a_connected_network_is_scanned() {
        let status = status();
        let planned = plan(&status, "192.168.1.0/24").unwrap();
        assert!(!planned.own);
        assert_eq!(planned.address, Some(Ipv4Addr::new(10, 144, 0, 2)));
        assert_eq!(plan(&status, "192.168.2.0/24"), Err("not_advertised"));
        assert_eq!(plan(&status, "192.168.7.0/24"), Err("not_advertised"));
        assert_eq!(plan(&status, "10.0.0.0/16"), Err("too_large"));
        assert_eq!(plan(&status, "203.0.113.0/24"), Err("not_private"));
        assert_eq!(plan(&status, "172.16.4.0/22"), Err("local_overlap"));
        assert!(plan(&status, "192.168.9.0/24").unwrap().own);
        for state in ["joining", "not_joined", "failed"] {
            let mut off = status.clone();
            off["network"]["state"] = json!(state);
            assert_eq!(plan(&off, "192.168.1.0/24"), Err("not_connected"));
        }
        let mut stopped = status;
        stopped["network"]["engineRunning"] = json!(false);
        assert_eq!(plan(&stopped, "192.168.1.0/24"), Err("not_connected"));
    }

    #[test]
    fn what_a_scan_misses_stays_offline() {
        let address = |last| Ipv4Addr::new(192, 168, 1, last);
        let first =
            probe::Answers::from([(address(2), Some("nas".to_string())), (address(3), None)]);
        let devices = merge(&[], &first, 10);
        let second = probe::Answers::from([(address(3), None), (address(4), None)]);
        let devices = merge(&devices, &second, 20);
        assert_eq!(
            devices
                .iter()
                .map(|found| (found.address, found.online, found.last_seen))
                .collect::<Vec<_>>(),
            [
                (address(2), false, 10),
                (address(3), true, 20),
                (address(4), true, 20)
            ]
        );
        assert_eq!(devices[0].name.as_deref(), Some("nas"));
        // A name is kept when the next scan learns none.
        let third = probe::Answers::from([(address(2), None)]);
        assert_eq!(merge(&devices, &third, 30)[0].name.as_deref(), Some("nas"));
    }

    #[test]
    fn the_answer_keeps_each_network_to_itself_and_reports_refusals() {
        let dir = std::env::temp_dir().join(format!("subnet-scan-{}", std::process::id()));
        let found = Found {
            address: Ipv4Addr::new(192, 168, 1, 5),
            name: Some("tv".into()),
            online: true,
            last_seen: 7,
        };
        let entry = Scanned {
            scanned_at: 7,
            devices: vec![found],
        };
        let saved = Saved::from([(
            "office".to_string(),
            BTreeMap::from([("192.168.1.0/24".to_string(), entry)]),
        )]);
        store(&dir, &saved).unwrap();
        let scanner = Scanner::default();
        let status = status();
        scanner.start(&dir, &status, "10.0.0.0/16");
        let answer = scanner.answer(&dir, &status, &json!([]));
        assert_eq!(answer["scanned"][0]["name"], "tv");
        assert_eq!(answer["scanned"][0]["lastSeen"], 7);
        assert_eq!(answer["scans"]["192.168.1.0/24"]["found"], 1);
        assert_eq!(answer["scans"]["10.0.0.0/16"]["error"], "too_large");
        assert!(answer["scannable"]
            .as_array()
            .unwrap()
            .contains(&json!("192.168.1.0/24")));
        let mut home = status.clone();
        home["network"]["id"] = json!("home");
        assert_eq!(
            scanner.answer(&dir, &home, &json!([]))["scanned"],
            json!([])
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
