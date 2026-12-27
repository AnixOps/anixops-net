//! What a connection's row says beyond the list, once the engine has `set_connection_details` on: how the decision
//! was made (`trace`) and where the connection comes from and goes (`detail`). Kernel `connection-details.md` §3, §4.

use serde_json::{json, Map, Value};

use super::text;

/// Why a policy group picked its member; a reason this client does not know is left out.
const REASONS: [&str; 6] = [
    "selected",
    "fastest",
    "first_healthy",
    "balanced",
    "subnet",
    "unavailable",
];

fn items<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// A rule's place in the list as people count it, from the engine's index from 0.
fn position(rule: &Value) -> Option<u64> {
    rule.get("index")
        .and_then(Value::as_u64)
        .map(|index| index.saturating_add(1))
}

/// The set a `RULE-SET,<name>` rule names.
fn rule_set(rule: &str) -> Option<&str> {
    rule.strip_prefix("RULE-SET,")?
        .split(',')
        .next()
        .filter(|name| !name.is_empty())
}

/// The policy groups down to the exit, each with the member it picked, by name.
fn groups(trace: &Value, name: &dyn Fn(&str) -> String) -> Vec<Value> {
    items(trace, "groups")
        .iter()
        .filter_map(|step| {
            let mut shown = json!({
                "group": name(text(step, "group")?),
                "picked": name(text(step, "picked")?),
            });
            if let Some(reason) = text(step, "reason").filter(|reason| REASONS.contains(reason)) {
                shown["reason"] = json!(reason);
            }
            Some(shown)
        })
        .collect()
}

/// The decision behind a connection, from its `route_trace`; `None` for one opened while the engine kept none.
pub(super) fn trace(connection: &Value, name: &dyn Fn(&str) -> String) -> Option<Value> {
    let trace = connection
        .get("route_trace")
        .filter(|trace| trace.is_object())?;
    let checked: Vec<Value> = items(trace, "checked")
        .iter()
        .filter_map(|rule| {
            Some(json!({
                "position": position(rule)?,
                "rule": text(rule, "rule")?,
                "skipped": text(rule, "result") == Some("skipped_no_address"),
            }))
        })
        .collect();
    let total = trace
        .get("checked_total")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let matched = trace.get("matched").unwrap_or(&Value::Null);
    let rule = text(matched, "rule");
    let mut shown = json!({
        "mode": text(trace, "mode").unwrap_or("rule"),
        "final": rule == Some("FINAL"),
        "omitted": total.saturating_sub(checked.len() as u64),
        "skippedByIndex": trace.get("skipped_by_index").and_then(Value::as_u64).unwrap_or(0),
        "checked": checked,
        "groups": groups(trace, name),
    });
    if let Some(rule) = rule {
        shown["rule"] = json!(rule);
        if let Some(set) = rule_set(rule) {
            shown["ruleSet"] = json!(set);
        }
    }
    if let Some(position) = position(matched) {
        shown["position"] = json!(position);
    }
    let last = items(trace, "groups")
        .last()
        .and_then(|step| text(step, "picked"));
    if let Some(outbound) = text(trace, "outbound").filter(|outbound| Some(*outbound) != last) {
        shown["outbound"] = json!(name(outbound));
    }
    Some(shown)
}

/// `CN · AS13335`, with whichever part is known.
fn geo(connection: &Value) -> Option<String> {
    let geo = connection.get("remote_geo")?;
    let country = text(geo, "country").map(str::to_uppercase);
    let asn = geo
        .get("asn")
        .and_then(Value::as_u64)
        .map(|asn| format!("AS{asn}"));
    let parts: Vec<String> = country.into_iter().chain(asn).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Where a connection comes from and goes, `None` when the engine says nothing of either: the program's path and
/// process id, the other device on the local network (its name, else its address), and the remote address with the
/// region and network it lies in.
pub(super) fn detail(connection: &Value) -> Option<Value> {
    let mut detail = Map::new();
    let mut put = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            detail.insert(name.to_string(), value);
        }
    };
    put(
        "processPath",
        text(connection, "process_path").map(Value::from),
    );
    put(
        "pid",
        connection
            .get("pid")
            .and_then(Value::as_u64)
            .map(Value::from),
    );
    let source = connection
        .get("source")
        .filter(|source| text(source, "kind") == Some("lan"));
    put(
        "device",
        source
            .and_then(|source| text(source, "device").or_else(|| text(source, "address")))
            .map(Value::from),
    );
    put("remoteIp", text(connection, "remote_ip").map(Value::from));
    put("remoteGeo", geo(connection).map(Value::from));
    (!detail.is_empty()).then_some(Value::Object(detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(id: &str) -> String {
        if id == "n1" { "Tokyo" } else { id }.to_string()
    }

    #[test]
    fn a_trace_counts_rules_from_one_and_names_nodes() {
        let connection = json!({ "route_trace": {
            "mode": "rule",
            "checked": [
                { "index": 2, "rule": "GEOIP,CN", "result": "no_match" },
                { "index": 6, "rule": "IP-CIDR,10.0.0.0/8,no-resolve", "result": "skipped_no_address" },
            ],
            "checked_total": 12,
            "skipped_by_index": 3480,
            "matched": { "index": 3490, "rule": "RULE-SET,media,no-resolve" },
            "groups": [
                { "group": "Proxy", "kind": "select", "picked": "Auto", "reason": "selected" },
                { "group": "Auto", "kind": "url-test", "picked": "n1", "reason": "newest" },
            ],
            "outbound": "n1",
        } });
        assert_eq!(
            trace(&connection, &name),
            Some(json!({
                "mode": "rule",
                "rule": "RULE-SET,media,no-resolve",
                "ruleSet": "media",
                "position": 3491,
                "final": false,
                "checked": [
                    { "position": 3, "rule": "GEOIP,CN", "skipped": false },
                    { "position": 7, "rule": "IP-CIDR,10.0.0.0/8,no-resolve", "skipped": true },
                ],
                "omitted": 10,
                "skippedByIndex": 3480,
                "groups": [
                    { "group": "Proxy", "picked": "Auto", "reason": "selected" },
                    { "group": "Auto", "picked": "Tokyo" },
                ],
            }))
        );
    }

    #[test]
    fn the_final_rule_has_no_place_and_an_exit_of_its_own_is_said() {
        let connection = json!({ "route_trace": {
            "mode": "global",
            "matched": { "index": null, "rule": "FINAL" },
            "outbound": "n1",
        } });
        let shown = trace(&connection, &name).unwrap();
        assert_eq!(shown["final"], true);
        assert_eq!(shown.get("position"), None);
        assert_eq!(shown["outbound"], "Tokyo");
        assert_eq!(shown["omitted"], 0);
        assert_eq!(trace(&json!({}), &name), None);
    }

    #[test]
    fn details_name_a_lan_device_and_leave_out_what_is_absent() {
        let connection = json!({
            "pid": 42,
            "source": { "kind": "lan", "address": "192.168.1.23" },
            "remote_geo": { "asn": 13335 },
        });
        assert_eq!(
            detail(&connection),
            Some(json!({ "pid": 42, "device": "192.168.1.23", "remoteGeo": "AS13335" }))
        );
        assert_eq!(detail(&json!({ "source": { "kind": "local" } })), None);
    }
}
