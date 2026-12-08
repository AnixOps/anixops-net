//! What the overview page shows besides the state and the counters, without GTK: the speed chart and its peak,
//! the subscription in use, the delay of fixed sites, the exit address, and the lists made from the open
//! connections (top hosts, top apps, the split by exit, the newest connections).
//!
//! The core answers the questions (`subscriptions`, `test_node_delays`, `network_probe`, `connections`); this
//! reads the answers and words them, the same way the Windows window does
//! (apps/windows-native/src/AnixOps.Net.Presentation/OverviewPanels.cs).

use std::collections::{BTreeMap, VecDeque};

use client_strings::Language;
use serde_json::{json, Value};

use crate::connections::{Connection, List};
use crate::overview::{rate, size, UNKNOWN};
use crate::subscriptions::{self, Subscription};

/// How many seconds the chart holds.
pub const CAPACITY: usize = 120;

/// How many lines a list holds.
pub const LIST_LENGTH: usize = 5;

/// The core's command that updates the subscription in use. It takes no arguments.
pub const UPDATE: &str = "update_subscription";

/// The core's command that measures nodes' delay to a url.
pub const DELAY: &str = "test_node_delays";

/// The core's command that finds the exit address and the direct delay.
pub const PROBE: &str = "network_probe";

/// A site whose delay through the node in use is shown.
pub struct Site {
    pub name: &'static str,
    pub url: &'static str,
}

/// The sites whose delay through the node in use is shown, in this order: the ones of the 1.0.4 delay panel.
pub const SITES: [Site; 4] = [
    Site {
        name: "gstatic",
        url: "https://www.gstatic.com/generate_204",
    },
    Site {
        name: "Google",
        url: "https://www.google.com/generate_204",
    },
    Site {
        name: "YouTube",
        url: "https://www.youtube.com/generate_204",
    },
    Site {
        name: "Cloudflare",
        url: "https://cp.cloudflare.com/generate_204",
    },
];

/// The arguments of [`DELAY`]: the node, and the address to time.
pub fn delay_args(node_id: &str, url: &str) -> Value {
    json!({ "nodeIds": [node_id], "url": url })
}

/// The arguments of [`PROBE`].
pub fn probe_args(connected: bool) -> Value {
    json!({ "connected": connected })
}

/// The delay in milliseconds the core measured for the one node asked about; `None` when it got no answer.
pub fn read_delay(answer: &Value) -> Option<u64> {
    answer
        .as_array()?
        .first()?
        .get("delayMs")
        .and_then(Value::as_u64)
}

/// What `network_probe` found: the address the sites see, and the delay of a site reached around the proxy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub exit_ip: Option<String>,
    pub exit_location: Option<String>,
    pub direct_ms: Option<u64>,
}

/// Reads the core's answer to [`PROBE`].
pub fn read_probe(answer: &Value) -> Probe {
    let text = |name: &str| {
        answer
            .get(name)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    Probe {
        exit_ip: text("exitIp"),
        exit_location: text("exitLocation"),
        direct_ms: answer.get("directMs").and_then(Value::as_u64),
    }
}

/// The exit address with its country, or the unknown mark.
pub fn exit_ip(probe: Option<&Probe>) -> String {
    match probe {
        Some(Probe {
            exit_ip: Some(address),
            exit_location: Some(place),
            ..
        }) => format!("{address} · {place}"),
        Some(Probe {
            exit_ip: Some(address),
            ..
        }) => address.clone(),
        _ => UNKNOWN.to_owned(),
    }
}

fn milliseconds(language: Language, delay: Option<u64>) -> String {
    match delay {
        Some(ms) => {
            client_strings::format(language, "proxies.delay.ms", &[ms.to_string().as_str()])
        }
        None => client_strings::text(language, "proxies.delay.failed").to_owned(),
    }
}

/// The delay of the site reached around the proxy; the unknown mark before the probe ran, "no answer" when it got none.
pub fn direct_delay(language: Language, probe: Option<&Probe>) -> String {
    match probe {
        None => UNKNOWN.to_owned(),
        Some(probe) => milliseconds(language, probe.direct_ms),
    }
}

/// The delay list: one line per site with its delay, "no answer" for a test that got none, and the unknown mark
/// for a site not tested yet. `results` maps a site's name to what was measured.
pub fn delay_rows(
    language: Language,
    results: &BTreeMap<String, Option<u64>>,
) -> Vec<(String, String)> {
    SITES
        .iter()
        .map(|site| {
            (
                site.name.to_owned(),
                match results.get(site.name) {
                    None => UNKNOWN.to_owned(),
                    Some(delay) => milliseconds(language, *delay),
                },
            )
        })
        .collect()
}

/// The speed the page has seen, one sample a second while connected: for the chart and the peak.
#[derive(Clone, Debug, Default)]
pub struct History {
    samples: VecDeque<(u64, u64)>,
    peak_upload: u64,
    peak_download: u64,
}

impl History {
    /// Adds one sample: upload and download in bytes per second.
    pub fn add(&mut self, upload: u64, download: u64) {
        self.samples.push_back((upload, download));
        while self.samples.len() > CAPACITY {
            self.samples.pop_front();
        }
        self.peak_upload = self.peak_upload.max(upload);
        self.peak_download = self.peak_download.max(download);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The highest speeds seen: upload, download.
    pub fn peaks(&self) -> (u64, u64) {
        (self.peak_upload, self.peak_download)
    }
}

/// The peak speeds, or the unknown mark before there is a sample.
pub fn peak(language: Language, history: &History) -> String {
    if history.is_empty() {
        return UNKNOWN.to_owned();
    }
    let (upload, download) = history.peaks();
    client_strings::format(
        language,
        "connections.traffic",
        &[rate(upload).as_str(), rate(download).as_str()],
    )
}

/// The chart's two lines as heights between 0 and 1, oldest first, both on the scale of the highest speed in the
/// history: download, upload.
pub fn chart(history: &History) -> (Vec<f64>, Vec<f64>) {
    let top = history
        .samples
        .iter()
        .map(|(upload, download)| (*upload).max(*download))
        .max()
        .unwrap_or(0);
    let scale = |value: u64| {
        if top == 0 {
            0.0
        } else {
            value as f64 / top as f64
        }
    };
    (
        history
            .samples
            .iter()
            .map(|(_, down)| scale(*down))
            .collect(),
        history.samples.iter().map(|(up, _)| scale(*up)).collect(),
    )
}

/// The subscription in use out of the core's answer: the selected one, else the first.
pub fn read_subscription(answer: &Value) -> Option<Subscription> {
    let rows = answer.get("subscriptions")?.as_array()?;
    let chosen = rows
        .iter()
        .find(|row| row.get("selected").and_then(Value::as_bool) == Some(true))
        .or_else(|| rows.first())?;
    subscriptions::read(&json!({ "subscriptions": [chosen] }))
        .into_iter()
        .next()
}

/// The subscription card as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubscriptionShown {
    /// The subscription's name, or the sentence that says there is none.
    pub title: String,
    /// Use, expiry and the last update in one line; empty when there is none.
    pub details: String,
    /// Why the last update did not work.
    pub error: Option<String>,
    /// What the update button says.
    pub update_label: String,
    /// Whether the button can be pressed now.
    pub can_update: bool,
}

/// The card for what is known now; `updating` while an update is out.
pub fn show_subscription(
    language: Language,
    subscription: Option<&Subscription>,
    updating: bool,
) -> SubscriptionShown {
    let text = |id: &str| client_strings::text(language, id).to_owned();
    let format = |id: &str, values: &[&str]| client_strings::format(language, id, values);
    let label = text(if updating {
        "subscriptions.updating"
    } else {
        "overview.subscription_update"
    });
    let Some(subscription) = subscription else {
        return SubscriptionShown {
            title: text("overview.subscription.none"),
            details: String::new(),
            error: None,
            update_label: label,
            can_update: false,
        };
    };
    let mut details = Vec::new();
    match (subscription.used, subscription.total) {
        (Some(used), Some(total)) => details.push(format(
            "subscriptions.usage",
            &[size(used).as_str(), size(total).as_str()],
        )),
        (Some(used), None) => {
            details.push(format("subscriptions.usage.used", &[size(used).as_str()]))
        }
        _ => {}
    }
    if subscription.expired {
        details.push(text("subscriptions.expired"));
    } else if let Some(day) = &subscription.expire_date {
        details.push(format("subscriptions.expire", &[day.as_str()]));
    }
    if let Some(updated) = &subscription.updated {
        details.push(format("subscriptions.updated", &[updated.as_str()]));
    }
    SubscriptionShown {
        title: if subscription.pasted {
            text("proxies.group.pasted")
        } else {
            subscription.name.clone()
        },
        details: details.join(" · "),
        error: subscription
            .error
            .as_ref()
            .map(|error| format("subscriptions.error", &[error.as_str()])),
        update_label: label,
        can_update: subscription.refreshable && !updating,
    }
}

/// The host of a target (`host:443`, `[::1]:53`): the target without its port.
pub fn host_of(target: &str) -> String {
    let Some((head, port)) = target.rsplit_once(':') else {
        return target.to_owned();
    };
    if head.is_empty() || port.parse::<u16>().is_err() {
        return target.to_owned();
    }
    // A bare IPv6 address has colons of its own: only a bracketed one carries a port.
    if head.contains(':') && !head.ends_with(']') {
        return target.to_owned();
    }
    head.trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned()
}

/// The four lists that come from the open connections: a name and what stands against it, per line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub top_traffic: Vec<(String, String)>,
    pub top_apps: Vec<(String, String)>,
    pub egress_split: Vec<(String, String)>,
    pub recent: Vec<(String, String)>,
}

fn bytes(connection: &Connection) -> u64 {
    connection.upload + connection.download
}

/// The names by bytes, largest first, ties by name, the first [`LIST_LENGTH`].
fn ranked(pairs: impl Iterator<Item = (String, u64)>) -> Vec<(String, String)> {
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    for (name, bytes) in pairs {
        *sums.entry(name).or_default() += bytes;
    }
    let mut rows: Vec<(String, u64)> = sums.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.into_iter()
        .take(LIST_LENGTH)
        .map(|(name, bytes)| (name, size(bytes)))
        .collect()
}

/// The lists for the open connections, newest first as the core lists them.
pub fn usage(language: Language, list: &List) -> Usage {
    let exit = |connection: &Connection| -> String {
        match connection.route.last() {
            None => String::new(),
            Some(last) if last.eq_ignore_ascii_case("direct") => {
                client_strings::text(language, "overview.exit.direct").to_owned()
            }
            Some(last) => last.clone(),
        }
    };
    let top_traffic = ranked(
        list.connections
            .iter()
            .map(|connection| (host_of(&connection.target), bytes(connection))),
    );
    let top_apps = ranked(list.connections.iter().filter_map(|connection| {
        connection
            .process
            .clone()
            .map(|process| (process, bytes(connection)))
    }));

    let mut exits: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for connection in &list.connections {
        let name = exit(connection);
        if name.is_empty() {
            continue;
        }
        let entry = exits.entry(name).or_default();
        entry.0 += 1;
        entry.1 += bytes(connection);
    }
    let counted: u64 = exits.values().map(|(count, _)| count).sum();
    let mut exits: Vec<(String, (u64, u64))> = exits.into_iter().collect();
    exits.sort_by(|a, b| (b.1).0.cmp(&(a.1).0).then_with(|| a.0.cmp(&b.0)));
    let egress_split = exits
        .into_iter()
        .take(LIST_LENGTH)
        .map(|(name, (count, moved))| {
            (
                name,
                format!(
                    "{}% · {}",
                    (count * 100 + counted / 2) / counted,
                    size(moved)
                ),
            )
        })
        .collect();

    let recent = list
        .connections
        .iter()
        .take(LIST_LENGTH)
        .map(|connection| (connection.target.clone(), exit(connection)))
        .collect();
    Usage {
        top_traffic,
        top_apps,
        egress_split,
        recent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(
        id: u64,
        target: &str,
        route: &[&str],
        up: u64,
        down: u64,
        process: Option<&str>,
    ) -> Connection {
        Connection {
            id,
            target: target.to_owned(),
            route: route.iter().map(|name| (*name).to_owned()).collect(),
            upload: up,
            download: down,
            process: process.map(str::to_owned),
            ..Connection::default()
        }
    }

    #[test]
    fn the_peak_is_the_highest_speed_seen_and_the_chart_is_scaled_to_it() {
        let mut history = History::default();
        assert_eq!(peak(Language::English, &history), UNKNOWN);
        assert!(chart(&history).0.is_empty());
        history.add(100, 1024);
        history.add(2048, 512);
        history.add(0, 0);
        assert_eq!(peak(Language::English, &history), "↑ 2.0 KB/s ↓ 1.0 KB/s");
        let (download, upload) = chart(&history);
        assert_eq!(download, vec![0.5, 0.25, 0.0]);
        assert_eq!(upload, vec![100.0 / 2048.0, 1.0, 0.0]);
        history.clear();
        assert_eq!(peak(Language::English, &history), UNKNOWN);
    }

    #[test]
    fn the_history_holds_two_minutes_but_keeps_the_peak() {
        let mut history = History::default();
        history.add(0, 5000);
        for _ in 0..CAPACITY + 10 {
            history.add(1, 1);
        }
        assert_eq!(history.len(), CAPACITY);
        assert_eq!(history.peaks(), (1, 5000));
    }

    #[test]
    fn the_subscription_in_use_is_the_selected_one() {
        let answer = json!({ "subscriptions": [
            { "id": "a", "name": "First", "selected": false },
            { "id": "b", "name": "Second", "selected": true, "refreshable": true,
              "updated": "2026-11-15 12:00", "used": 1000, "total": 5000,
              "expireDate": "2033-05-18", "expired": false },
        ] });
        let subscription = read_subscription(&answer);
        let card = show_subscription(Language::English, subscription.as_ref(), false);
        assert_eq!(card.title, "Second");
        assert_eq!(
            card.details,
            "1000 B of 4.9 KB used · Expires 2033-05-18 · Updated 2026-11-15 12:00"
        );
        assert!(card.can_update);
        assert_eq!(card.update_label, "Update subscription");
        let busy = show_subscription(Language::English, subscription.as_ref(), true);
        assert!(!busy.can_update);
        assert_eq!(busy.update_label, "Updating");

        let none = show_subscription(
            Language::English,
            read_subscription(&json!({ "subscriptions": [] })).as_ref(),
            false,
        );
        assert_eq!(none.title, "No subscription is in use.");
        assert!(!none.can_update);
        assert!(read_subscription(&Value::Null).is_none());
    }

    #[test]
    fn delays_are_shown_per_site_with_their_outcome() {
        assert_eq!(
            read_delay(&json!([{ "nodeId": "n", "delayMs": 38 }])),
            Some(38)
        );
        assert_eq!(
            read_delay(&json!([{ "nodeId": "n", "error": "timeout" }])),
            None
        );
        assert_eq!(read_delay(&json!([])), None);
        let mut results = BTreeMap::new();
        results.insert("gstatic".to_owned(), Some(38));
        results.insert("Google".to_owned(), None);
        let rows = delay_rows(Language::English, &results);
        assert_eq!(rows.len(), SITES.len());
        assert_eq!(rows[0], ("gstatic".to_owned(), "38 ms".to_owned()));
        assert_eq!(rows[1], ("Google".to_owned(), "No answer".to_owned()));
        assert_eq!(rows[2], ("YouTube".to_owned(), UNKNOWN.to_owned()));
    }

    #[test]
    fn the_probe_gives_the_exit_address_and_the_direct_delay() {
        let probe =
            read_probe(&json!({ "exitIp": "203.0.113.10", "exitLocation": "JP", "directMs": 31 }));
        assert_eq!(exit_ip(Some(&probe)), "203.0.113.10 · JP");
        assert_eq!(direct_delay(Language::English, Some(&probe)), "31 ms");
        let none = read_probe(&json!({}));
        assert_eq!(exit_ip(Some(&none)), UNKNOWN);
        assert_eq!(direct_delay(Language::English, Some(&none)), "No answer");
        assert_eq!(exit_ip(None), UNKNOWN);
        assert_eq!(direct_delay(Language::English, None), UNKNOWN);
    }

    #[test]
    fn a_host_is_a_target_without_its_port() {
        for (target, host) in [
            ("www.google.com:443", "www.google.com"),
            ("[2001:db8::1]:53", "2001:db8::1"),
            ("2001:db8::1", "2001:db8::1"),
            ("example.org", "example.org"),
        ] {
            assert_eq!(host_of(target), host, "{target}");
        }
    }

    #[test]
    fn the_lists_are_made_from_the_open_connections() {
        let list = List {
            running: true,
            total: 4,
            connections: vec![
                connection(
                    4,
                    "a.example:443",
                    &["Proxy", "Tokyo"],
                    100,
                    900,
                    Some("browser.exe"),
                ),
                connection(3, "b.example:443", &["DIRECT"], 10, 20, Some("player.exe")),
                connection(
                    2,
                    "a.example:80",
                    &["Proxy", "Tokyo"],
                    1000,
                    0,
                    Some("browser.exe"),
                ),
                connection(1, "c.example:53", &[], 0, 0, None),
            ],
        };
        let usage = usage(Language::English, &list);
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        assert_eq!(
            usage.top_traffic,
            vec![
                pair("a.example", "2.0 KB"),
                pair("b.example", "30 B"),
                pair("c.example", "0 B")
            ]
        );
        assert_eq!(
            usage.top_apps,
            vec![pair("browser.exe", "2.0 KB"), pair("player.exe", "30 B")]
        );
        assert_eq!(
            usage.egress_split,
            vec![pair("Tokyo", "67% · 2.0 KB"), pair("Direct", "33% · 30 B")]
        );
        assert_eq!(
            usage.recent,
            vec![
                pair("a.example:443", "Tokyo"),
                pair("b.example:443", "Direct"),
                pair("a.example:80", "Tokyo"),
                pair("c.example:53", ""),
            ]
        );
    }

    #[test]
    fn lists_hold_five_lines_at_most() {
        let connections = (1..=9)
            .map(|index| {
                connection(
                    index,
                    &format!("h{index}.example:443"),
                    &["Tokyo"],
                    index,
                    0,
                    None,
                )
            })
            .collect();
        let usage = usage(
            Language::English,
            &List {
                running: true,
                total: 9,
                connections,
            },
        );
        assert_eq!(usage.top_traffic.len(), LIST_LENGTH);
        assert_eq!(usage.top_traffic[0].0, "h9.example");
        assert_eq!(usage.recent.len(), LIST_LENGTH);
        assert!(usage.top_apps.is_empty());
    }
}
