//! The path latency section without GTK: what the core's `path_latency` answer is read into, and the words of
//! the section's rows.
//!
//! Which hops there are, what each one's delay and tone are, their total and the slowest one are decided by the
//! core. This module reads that answer ([`read`]) and words it ([`shown`]).

use client_strings::Language;
use serde_json::Value;

use crate::capture::stamp;

/// The core's command that probes the path. It takes no arguments and may take a second.
pub const COMMAND: &str = "path_latency";

/// How often the section asks while it is shown and connected, in seconds.
pub const PROBE_SECONDS: u32 = 5;

/// One probed address and its delay, or why it has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub address: String,
    pub ms: Option<u64>,
    pub error: Option<String>,
}

/// One station of the path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hop {
    /// `gateway`, `dns`, `node` or `target`.
    pub kind: String,
    /// `measured`, `pending` or `unavailable`.
    pub state: String,
    pub ms: Option<u64>,
    pub error: Option<String>,
    /// `fast`, `slow` or `failed`, as for a node's delay.
    pub tone: Option<String>,
    pub probes: Vec<Probe>,
}

/// The core's answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Latency {
    pub running: bool,
    pub measured_at_ms: Option<i64>,
    pub hops: Vec<Hop>,
    pub total_ms: Option<u64>,
    /// The kind of the slowest hop and its share of the total in percent.
    pub slowest: Option<(String, u64)>,
}

fn word(value: &Value, name: &str) -> Option<String> {
    value
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn items<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn read_probe(probe: &Value) -> Probe {
    Probe {
        address: word(probe, "address").unwrap_or_default(),
        ms: probe.get("ms").and_then(Value::as_u64),
        error: word(probe, "error"),
    }
}

fn read_hop(hop: &Value) -> Hop {
    Hop {
        kind: word(hop, "kind").unwrap_or_default(),
        state: word(hop, "state").unwrap_or_default(),
        ms: hop.get("ms").and_then(Value::as_u64),
        error: word(hop, "error"),
        tone: word(hop, "tone"),
        probes: items(hop, "probes").iter().map(read_probe).collect(),
    }
}

/// Reads the core's answer. What is missing reads as "not running, nothing measured".
pub fn read(answer: &Value) -> Latency {
    Latency {
        running: answer.get("running").and_then(Value::as_bool) == Some(true),
        measured_at_ms: answer.get("measuredAtMs").and_then(Value::as_i64),
        hops: items(answer, "hops").iter().map(read_hop).collect(),
        total_ms: answer.get("totalMs").and_then(Value::as_u64),
        slowest: answer.get("slowest").and_then(|slowest| {
            let share = slowest.get("share").and_then(Value::as_u64)?;
            Some((word(slowest, "kind")?, share))
        }),
    }
}

/// One hop as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The hop's kind, for the widget's name.
    pub kind: String,
    pub name: String,
    /// The delay, or why there is none, at the end of the row; empty for this device, which is not measured.
    pub value: String,
    /// The style class that colours the value.
    pub tone: Option<&'static str>,
    /// What stands under the name: each probed address with its result.
    pub lines: Vec<String>,
}

/// The section as it is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub rows: Vec<Row>,
    /// The total, the slowest hop and the time measured.
    pub summary: Option<String>,
    /// What stands in place of the rows while not connected.
    pub notice: Option<String>,
}

fn name(language: Language, kind: &str) -> Option<&'static str> {
    client_strings::find(language, &format!("path.hop.{kind}"))
}

/// The words for why a probe gave no delay.
fn reason(language: Language, error: &str) -> Option<&'static str> {
    client_strings::find(language, &format!("path.error.{error}"))
}

fn delay(ms: u64) -> String {
    format!("{ms} ms")
}

fn probe_line(language: Language, probe: &Probe) -> Option<String> {
    let result = match probe.ms {
        Some(ms) => delay(ms),
        None => reason(language, probe.error.as_deref()?)?.to_owned(),
    };
    Some(if probe.address.is_empty() {
        result
    } else {
        client_strings::format(language, "path.probe", &[&probe.address, &result])
    })
}

fn row(language: Language, hop: &Hop) -> Option<Row> {
    let text = |id: &str| client_strings::text(language, id);
    let value = match (hop.state.as_str(), hop.ms) {
        ("measured", Some(ms)) => delay(ms),
        ("pending", _) => text("path.pending").to_owned(),
        _ => text("path.unavailable").to_owned(),
    };
    let tone = match hop.tone.as_deref() {
        Some("fast") => Some("success"),
        Some("slow") => Some("warning"),
        Some("failed") => Some("error"),
        _ => None,
    };
    let mut lines: Vec<String> = hop
        .probes
        .iter()
        .filter_map(|probe| probe_line(language, probe))
        .collect();
    // Each probed address says its own reason; a hop with none says the hop's.
    if hop.probes.is_empty() && hop.state == "unavailable" {
        match hop.error.as_deref() {
            Some(error) => lines.extend(reason(language, error).map(str::to_owned)),
            None if hop.kind == "gateway" => lines.push(text("path.no_gateway").to_owned()),
            None => {}
        }
    }
    Some(Row {
        kind: hop.kind.clone(),
        name: name(language, &hop.kind)?.to_owned(),
        value,
        tone,
        lines,
    })
}

/// Where the path starts. The core's hops begin at the gateway.
fn device(language: Language) -> Row {
    Row {
        kind: "device".to_owned(),
        name: client_strings::text(language, "path.hop.device").to_owned(),
        value: String::new(),
        tone: None,
        lines: Vec::new(),
    }
}

fn summary(language: Language, latency: &Latency, offset: i64) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(total) = latency.total_ms {
        parts.push(client_strings::format(
            language,
            "path.total",
            &[&total.to_string()],
        ));
    }
    if let Some((kind, share)) = &latency.slowest {
        if let Some(name) = name(language, kind) {
            parts.push(client_strings::format(
                language,
                "path.slowest",
                &[name, &share.to_string()],
            ));
        }
    }
    if let Some(at) = latency.measured_at_ms {
        // The time of day on the local clock.
        let stamp = stamp(at, offset);
        parts.push(client_strings::format(
            language,
            "path.measured_at",
            &[stamp.get(11..16).unwrap_or_default()],
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The section for what is known now: whether the client is connected and the last answer, if one came.
/// `offset` is the local time zone's from UTC, in seconds.
pub fn shown(language: Language, connected: bool, latest: Option<&Latency>, offset: i64) -> Shown {
    let quiet = || Shown {
        notice: Some(client_strings::text(language, "path.not_connected").to_owned()),
        ..Shown::default()
    };
    if !connected {
        return quiet();
    }
    match latest {
        // The first answer is on its way.
        None => Shown::default(),
        Some(latency) if !latency.running => quiet(),
        Some(latency) => Shown {
            rows: std::iter::once(device(language))
                .chain(latency.hops.iter().filter_map(|hop| row(language, hop)))
                .collect(),
            summary: summary(language, latency, offset),
            notice: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases() -> Vec<Value> {
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../../crates/client-view/fixtures/cases.json"
        ))
        .unwrap();
        cases
            .into_iter()
            .filter(|case| case["command"] == "view.path_latency")
            .collect()
    }

    fn sample(index: usize) -> Shown {
        let latency = read(&cases()[index]["answer"]);
        shown(Language::English, true, Some(&latency), 0)
    }

    fn said(shown: &Shown) -> Vec<(&str, &str, Vec<&str>)> {
        shown
            .rows
            .iter()
            .map(|row| {
                let lines = row.lines.iter().map(String::as_str).collect();
                (row.name.as_str(), row.value.as_str(), lines)
            })
            .collect()
    }

    #[test]
    fn every_sample_answer_is_read() {
        let cases = cases();
        assert!(cases.len() >= 6, "the path latency samples are missing");
        for case in &cases {
            let answer = &case["answer"];
            let latency = read(answer);
            assert_eq!(latency.running, answer["running"].as_bool().unwrap());
            assert_eq!(latency.hops.len(), answer["hops"].as_array().unwrap().len());
            assert_eq!(latency.total_ms, answer["totalMs"].as_u64());
            assert_eq!(latency.slowest.is_some(), answer["slowest"].is_object());
        }
        assert_eq!(read(&Value::Null), Latency::default());
    }

    #[test]
    fn the_hops_say_their_delay_and_what_was_probed() {
        let shown = sample(0);
        assert_eq!(
            said(&shown),
            [
                ("This device", "", vec![]),
                ("Gateway", "2 ms", vec!["192.168.1.1: 2 ms"]),
                (
                    "DNS",
                    "14 ms",
                    vec![
                        "223.5.5.5: 14 ms",
                        "https://dns.example/dns-query: Timed out"
                    ]
                ),
                ("Current node", "83 ms", vec![]),
                ("Target", "Not measured", vec![]),
            ]
        );
        assert_eq!(shown.rows[0].kind, "device");
        assert_eq!(shown.rows[0].tone, None);
        assert_eq!(shown.rows[1].tone, Some("success"));
        assert_eq!(shown.rows[4].tone, None);
        assert_eq!(
            shown.summary.as_deref(),
            Some("Total 99 ms · Slowest: Current node, 84% · Measured at 01:33")
        );
    }

    #[test]
    fn a_hop_without_a_delay_says_why_when_that_is_known() {
        let shown = sample(1);
        assert_eq!(
            said(&shown)[1],
            (
                "Gateway",
                "Not measured",
                vec!["The network gave no gateway address"]
            )
        );
        assert_eq!(shown.rows[3].value, "Not measured yet");
        // One measured hop has a total and no share.
        assert_eq!(
            shown.summary.as_deref(),
            Some("Total 14 ms · Measured at 01:33")
        );
        let failed = sample(2);
        assert_eq!(failed.rows[2].value, "Not measured");
        assert_eq!(failed.rows[2].tone, Some("error"));
        assert_eq!(failed.rows[3].tone, Some("warning"));
    }

    #[test]
    fn not_connected_is_one_quiet_sentence() {
        let quiet = shown(Language::English, false, None, 0);
        assert_eq!(
            quiet.notice.as_deref(),
            Some("Path latency appears once connected.")
        );
        assert!(quiet.rows.is_empty() && quiet.summary.is_none());
        assert_eq!(sample(3), quiet);
        // Connected and not yet answered: nothing is said.
        assert_eq!(shown(Language::English, true, None, 0), Shown::default());
    }
}
