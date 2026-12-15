//! Monitor instances in the member list (`docs/mesh-ui.md`, 监测节点).
//!
//! The online monitoring service joins a network with short-lived instances.
//! They are not devices of the user, so the member list gathers them in one collapsed group and every
//! count (member count, online count, connection statistics) leaves them out.
//!
//! A member is a monitor instance only when all three hold: its host name is exactly `HealthCheckNode`,
//! it has no virtual address (no TUN device), and it is reachable only through a relay (`connection` is
//! `relay`, not `direct`). The host name alone never decides.

use serde_json::{json, Value};

use super::{compare_members, list, opt_text, passes, project_member_name};

/// The host name the monitoring service's instances carry. Compared exactly, case included.
pub const HOSTNAME: &str = "HealthCheckNode";

/// Whether `member` is a monitor instance: the host name (`hostname`, else `name`) is exactly
/// [`HOSTNAME`], there is no virtual address, and `connection` is `relay`. This device never is one.
pub fn is_monitor(member: &Value) -> bool {
    let hostname = opt_text(member, "hostname").or_else(|| opt_text(member, "name"));
    hostname == Some(HOSTNAME)
        && opt_text(member, "address").is_none()
        && opt_text(member, "connection") == Some("relay")
        && member.get("self").and_then(Value::as_bool) != Some(true)
}

/// The monitor instances of the snapshot, in snapshot order, with names projected like other members.
fn collect(status: &Value) -> Vec<Value> {
    let mut found: Vec<Value> = list(status, "members")
        .iter()
        .filter(|member| is_monitor(member))
        .cloned()
        .collect();
    for member in &mut found {
        project_member_name(status, member);
    }
    found
}

/// The group descriptor `monitors` of the member list: `{ count, matched, open, rows }`, or `null` when
/// the snapshot has no monitor instance (the key is then left out of the answer). `count` is every
/// instance, `matched` those that pass the filter and query; `open` is always `false` unless a filter or
/// query is in force, in which case a group without a match is left out. Rows are as other member rows.
/// None of them is counted in `total` or `matched` of the list.
pub(super) fn group(
    status: &Value,
    filter: &str,
    sort: &str,
    narrowed: bool,
    row: impl Fn(&Value) -> Option<Value>,
) -> Value {
    let mut found = collect(status);
    if found.is_empty() {
        return Value::Null;
    }
    found.sort_by(|a, b| compare_members(a, b, sort));
    let rows: Vec<Value> = found
        .iter()
        .filter(|member| passes(member, filter))
        .filter_map(row)
        .collect();
    if narrowed && rows.is_empty() {
        return Value::Null;
    }
    json!({
        "count": found.len(),
        "matched": rows.len(),
        "open": narrowed,
        "rows": rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, address: Option<&str>, connection: &str) -> Value {
        let mut member = json!({
            "id": name,
            "name": name,
            "state": "online",
            "connection": connection,
        });
        if let Some(address) = address {
            member["address"] = json!(address);
        }
        member
    }

    #[test]
    fn all_three_conditions_make_a_monitor() {
        assert!(is_monitor(&member("HealthCheckNode", None, "relay")));
        assert!(is_monitor(&member("HealthCheckNode", Some(""), "relay")));
    }

    #[test]
    fn any_missing_condition_keeps_the_member_in_the_list() {
        assert!(!is_monitor(&member(
            "HealthCheckNode",
            Some("10.144.144.9/24"),
            "relay"
        )));
        assert!(!is_monitor(&member("HealthCheckNode", None, "direct")));
        assert!(!is_monitor(&member("HealthCheckNode", None, "unreachable")));
        assert!(!is_monitor(&member(
            "HealthCheckNode",
            None,
            "cross_region"
        )));
        assert!(!is_monitor(&member("healthchecknode", None, "relay")));
        assert!(!is_monitor(&member("HealthCheckNode-2", None, "relay")));
        assert!(!is_monitor(&member("nas", None, "relay")));
    }

    #[test]
    fn this_device_is_never_a_monitor() {
        let mut own = member("HealthCheckNode", None, "relay");
        own["self"] = json!(true);
        assert!(!is_monitor(&own));
    }

    #[test]
    fn hostname_field_wins_over_the_display_name() {
        let mut renamed = member("probe", None, "relay");
        renamed["hostname"] = json!("HealthCheckNode");
        assert!(is_monitor(&renamed));
        let mut other = member("HealthCheckNode", None, "relay");
        other["hostname"] = json!("laptop");
        assert!(!is_monitor(&other));
    }
}
