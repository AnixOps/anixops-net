//! The path from this device to where traffic goes, as the path latency page draws it: the gateway, DNS, the node
//! in use and the target, from the engine's `path_latency` answer (kernel `connection-details.md` §5) and the
//! last known delay of the node, which the engine does not probe here.

use serde_json::{json, Value};

use crate::nodes::delay_tone;

/// Why a probe gave no delay; an error this client does not know, or none at all, reads as `unreachable`.
fn error_name(probe: &Value) -> &'static str {
    match probe.get("error").and_then(Value::as_str) {
        Some("timeout") => "timeout",
        Some("not_permitted") => "not_permitted",
        Some("unsupported") => "unsupported",
        _ => "unreachable",
    }
}

/// One probed address and its delay or why it has none; the engine names the gateway's `address` and a DNS
/// server's `server`.
fn probe(entry: &Value) -> Value {
    let address = ["address", "server"]
        .iter()
        .find_map(|name| entry.get(name).and_then(Value::as_str))
        .unwrap_or_default();
    match entry.get("ms").and_then(Value::as_u64) {
        Some(ms) => json!({ "address": address, "ms": ms }),
        None => json!({ "address": address, "error": error_name(entry) }),
    }
}

/// One station of the path. `tone` is the node delay's: `fast` or `slow` when measured, `failed` for a probe
/// that gave none.
fn hop(
    kind: &str,
    state: &str,
    ms: Option<u64>,
    error: Option<&Value>,
    probes: Vec<Value>,
) -> Value {
    let mut hop = json!({ "kind": kind, "state": state, "probes": probes });
    if let Some(ms) = ms {
        hop["ms"] = json!(ms);
        hop["tone"] = json!(delay_tone(&json!({ "delayMs": ms })));
    }
    if let Some(error) = error {
        hop["error"] = error.clone();
        hop["tone"] = json!(delay_tone(&Value::Null));
    }
    hop
}

/// A hop from what was probed for it: the fastest that answered, else unavailable with the first one's reason.
fn probed_hop(kind: &str, probes: Vec<Value>) -> Value {
    let fastest = probes.iter().filter_map(|probe| probe["ms"].as_u64()).min();
    match fastest {
        Some(ms) => hop(kind, "measured", Some(ms), None, probes),
        None => {
            let error = probes.first().map(|probe| probe["error"].clone());
            hop(kind, "unavailable", None, error.as_ref(), probes)
        }
    }
}

/// The sum of the measured hops, and the slowest of them with its share of that sum in whole percent; the share
/// only when two or more are measured, as a single hop would always be the whole.
fn totals(hops: &[Value]) -> (Value, Value) {
    let measured: Vec<(&Value, u64)> = hops
        .iter()
        .filter_map(|hop| Some((&hop["kind"], hop["ms"].as_u64()?)))
        .collect();
    if measured.is_empty() {
        return (Value::Null, Value::Null);
    }
    let total = measured
        .iter()
        .fold(0u64, |sum, (_, ms)| sum.saturating_add(*ms));
    let slowest = measured
        .iter()
        .copied()
        .reduce(|top, next| if next.1 > top.1 { next } else { top })
        .filter(|_| measured.len() > 1 && total > 0)
        .map_or(Value::Null, |(kind, ms)| {
            let share = ms.saturating_mul(200).saturating_add(total) / total.saturating_mul(2);
            json!({ "kind": kind, "share": share })
        });
    (json!(total), slowest)
}

/// The gateway and DNS hops, which the engine probes; both unavailable when it refused to.
fn engine_hops(answer: &Value) -> Vec<Value> {
    if answer.get("error").is_some() {
        let error = json!(error_name(answer));
        return ["gateway", "dns"]
            .map(|kind| hop(kind, "unavailable", None, Some(&error), Vec::new()))
            .into();
    }
    let gateway: Vec<Value> = answer
        .get("gateway")
        .filter(|gateway| gateway.is_object())
        .map(probe)
        .into_iter()
        .collect();
    let dns: Vec<Value> = answer
        .get("dns")
        .and_then(Value::as_array)
        .map(|servers| servers.iter().map(probe).collect())
        .unwrap_or_default();
    vec![probed_hop("gateway", gateway), probed_hop("dns", dns)]
}

/// What the path latency page shows, from the engine's answer to `{"cmd":"path_latency"}` (`null` while it is not
/// running), the last known delay of the node in use, and whether traffic leaves directly (then there is no node):
///
/// `{ "running", "measuredAtMs", "hops": [hop, …], "totalMs", "slowest": { "kind", "share" } | null }`, a hop being
/// `{ "kind": "gateway"|"dns"|"node"|"target", "state": "measured"|"pending"|"unavailable", "ms"?, "error"?,
/// "tone"?, "probes": [{ "address", "ms"?, "error"? }] }`. Nothing can measure the target.
///
/// An answer `{ "error" }` is that of a running engine that refuses the command: its gateway and DNS hops are
/// unavailable with that reason.
pub fn path_latency(answer: &Value, node_delay: Option<u64>, direct: bool) -> Value {
    if !answer.is_object() {
        return json!({
            "running": false,
            "measuredAtMs": null,
            "hops": [],
            "totalMs": null,
            "slowest": null,
        });
    }
    let mut hops = engine_hops(answer);
    if !direct {
        let state = if node_delay.is_some() {
            "measured"
        } else {
            "pending"
        };
        hops.push(hop("node", state, node_delay, None, Vec::new()));
    }
    hops.push(hop("target", "unavailable", None, None, Vec::new()));
    let (total, slowest) = totals(&hops);
    json!({
        "running": true,
        "measuredAtMs": answer.get("measured_at_ms").and_then(Value::as_u64),
        "hops": hops,
        "totalMs": total,
        "slowest": slowest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({
            "measured_at_ms": 1_764_380_000_000_u64,
            "gateway": { "address": "192.168.1.1", "ms": 2 },
            "dns": [
                { "server": "https://dns.example/dns-query", "error": "timeout" },
                { "server": "223.5.5.5", "ms": 14 },
                { "server": "1.1.1.1", "ms": 9 },
            ],
        })
    }

    fn kinds(view: &Value) -> Vec<&str> {
        view["hops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hop| hop["kind"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn the_hops_are_in_order_with_the_fastest_server_and_the_slowest_hop() {
        let view = path_latency(&answer(), Some(61), false);
        assert_eq!(kinds(&view), ["gateway", "dns", "node", "target"]);
        assert_eq!(view["hops"][1]["ms"], 9);
        assert_eq!(view["totalMs"], 72);
        assert_eq!(view["slowest"], json!({ "kind": "node", "share": 85 }));
    }

    #[test]
    fn a_running_engine_that_refuses_is_running_with_nothing_probed() {
        let view = path_latency(&json!({ "error": "unsupported" }), Some(61), false);
        assert_eq!(view["running"], true);
        assert_eq!(kinds(&view), ["gateway", "dns", "node", "target"]);
        for hop in [&view["hops"][0], &view["hops"][1]] {
            assert_eq!(hop["state"], "unavailable");
            assert_eq!(hop["error"], "unsupported");
            assert_eq!(hop["probes"], json!([]));
        }
        assert_eq!(view["hops"][2]["ms"], 61);
        assert_eq!(view["hops"][3]["state"], "unavailable");
        assert_eq!(view["totalMs"], 61);
        assert_eq!(view["measuredAtMs"], Value::Null);
        let direct = path_latency(&json!({ "error": "unsupported" }), None, true);
        assert_eq!(kinds(&direct), ["gateway", "dns", "target"]);
    }

    #[test]
    fn direct_traffic_has_no_node_hop_and_one_measured_hop_has_no_share() {
        let view = path_latency(
            &json!({ "gateway": { "ms": 3 }, "dns": [] }),
            Some(61),
            true,
        );
        assert_eq!(kinds(&view), ["gateway", "dns", "target"]);
        assert_eq!(view["totalMs"], 3);
        assert_eq!(view["slowest"], Value::Null);
        assert_eq!(view["hops"][1]["state"], "unavailable");
        assert_eq!(view["hops"][1].get("error"), None);
    }

    #[test]
    fn a_probe_without_a_delay_says_why_and_a_strange_reason_reads_as_unreachable() {
        let view = path_latency(
            &json!({
                "gateway": null,
                "dns": [{ "server": "a", "error": "lost" }, { "server": "b", "error": "timeout" }],
            }),
            None,
            false,
        );
        assert_eq!(view["hops"][0]["state"], "unavailable");
        assert_eq!(view["hops"][0].get("error"), None);
        assert_eq!(view["hops"][1]["error"], "unreachable");
        assert_eq!(view["hops"][2]["state"], "pending");
        assert_eq!(view["totalMs"], Value::Null);
    }
}
