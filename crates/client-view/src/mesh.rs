//! The mesh page (组网): what its entry, member list, subnet list, path view and notices make of the
//! kernel's status snapshot.
//!
//! The snapshot's fields are described in `docs/architecture/mesh-client.md`; the page itself in
//! `docs/mesh-ui.md`. Fields a kernel version does not give yet are simply absent, and every function
//! here degrades with them: without `regions` the member list is not grouped by region, without `links`
//! the path view has no cross-region section, without `paths` no custom paths.
//!
//! Nothing here is wording. Answers carry ids (`state`, `connection`, `marks`, notice ids) and values,
//! and each window turns them into its own sentences.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::net::IpAddr;

use serde_json::{json, Map, Value};

use crate::capture::compare_text;

pub mod bidirectional;
pub mod managed;
pub mod monitor;
pub mod native;
mod notice_list;
#[cfg(test)]
mod tests;

pub use self::notice_list::notices;

/// Children a parent row shows before "show all" (N31).
pub const FOLDED_CHILDREN: usize = 5;

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn opt_text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn latency(value: &Value) -> Option<u64> {
    value.get("latencyMs").and_then(Value::as_u64)
}

/// `fast` under 120 ms, `medium` under 250 ms, `slow` from there. Without a value the tone is `timeout` only
/// when the member, route or link is actually unreachable; otherwise it is `none` (not measured, as for a
/// relayed member, which the kernel does not probe: written 「—」, no colour). The thresholds are the node
/// list's (`mesh-ui.md`, 成员).
pub fn latency_tone(latency_ms: Option<u64>, unreachable: bool) -> &'static str {
    match latency_ms {
        None if unreachable => "timeout",
        None => "none",
        Some(ms) if ms < 120 => "fast",
        Some(ms) if ms < 250 => "medium",
        Some(_) => "slow",
    }
}

/// A member that cannot be reached: its state or its connection says so. A relayed member is reachable; the
/// kernel just does not measure its latency.
fn member_unreachable(member: &Value) -> bool {
    text(member, "state") == "unreachable"
        || opt_text(member, "connection").unwrap_or("unreachable") == "unreachable"
}

/// A network in CIDR form, or a bare address as a one-address network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr {
    address: IpAddr,
    prefix: u8,
}

impl Cidr {
    pub fn parse(text: &str) -> Option<Cidr> {
        let text = text.trim();
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address: IpAddr = address.parse().ok()?;
        let width = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(prefix) => prefix
                .parse::<u8>()
                .ok()
                .filter(|prefix| *prefix <= width)?,
            None => width,
        };
        Some(Cidr { address, prefix })
    }

    /// Whether `address` lies inside this network.
    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.address, address) {
            (IpAddr::V4(net), IpAddr::V4(other)) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix))
                    .unwrap_or(0);
                u32::from(net) & mask == u32::from(other) & mask
            }
            (IpAddr::V6(net), IpAddr::V6(other)) => {
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix))
                    .unwrap_or(0);
                u128::from(net) & mask == u128::from(other) & mask
            }
            _ => false,
        }
    }
}

/// The address a query names, when it is one.
fn query_address(query: &str) -> Option<IpAddr> {
    query.trim().parse().ok()
}

/// The address part of `10.144.144.5/24`.
fn bare_address(address: &str) -> &str {
    address.split('/').next().unwrap_or_default()
}

/// What follows the host name in an internal domain name: `eu.mesh.internal` of
/// `par-host.eu.mesh.internal`. The phone row's second line starts with it.
fn region_domain(domain: &str) -> Option<&str> {
    domain
        .split_once('.')
        .map(|(_, rest)| rest)
        .filter(|rest| !rest.is_empty())
}

/// The order roles are listed in when the list is grouped by role.
const ROLES: [&str; 5] = ["border", "gateway", "host", "server", "client"];

fn role_rank(role: &str) -> usize {
    ROLES
        .iter()
        .position(|known| *known == role)
        .unwrap_or(ROLES.len())
}

/// The snapshot's members with this device first, marked `self`.
fn all_members(status: &Value) -> Vec<Value> {
    let mut members = Vec::new();
    if let Some(own) = status.get("self").filter(|own| own.is_object()) {
        let mut own = own.clone();
        if let Some(object) = own.as_object_mut() {
            object.insert("self".into(), json!(true));
            object.insert("state".into(), json!("online"));
            object.insert("connection".into(), json!("self"));
        }
        members.push(own);
    }
    // Monitor instances are listed apart (`monitor::group`) and counted nowhere.
    members.extend(
        list(status, "members")
            .iter()
            .filter(|member| !monitor::is_monitor(member))
            .cloned(),
    );
    for member in &mut members {
        project_member_name(status, member);
    }
    members
}

/// Core's `names[]` belongs to the selected `network`; `networks[]` only labels other network IDs.
/// A fallback identity needs an answerable member-source record with the same host label and virtual
/// address. Panel aliases, address matches alone, and multiple possible keys cannot supply a domain.
fn project_member_name(status: &Value, member: &mut Value) {
    let names = list(status, "names");
    let network = &status["network"];
    let suffix = text(network, "dnsSuffix");
    let suffix = suffix.strip_suffix('.').unwrap_or(suffix);
    let explicit = opt_text(member, "domain");
    let mut domain = None;
    let mut key = explicit.and_then(|domain| name_key(domain, suffix));
    if explicit.is_none()
        && opt_text(network, "id").is_some()
        && network["dnsEnabled"].as_bool() != Some(false)
        && suffix.len() <= 172
        && suffix.to_ascii_lowercase().ends_with(".internal")
        && suffix.split('.').all(dns_label)
        && dns_label(text(member, "name"))
    {
        let host = text(member, "name");
        let address = bare_address(text(member, "address")).parse::<IpAddr>().ok();
        let mut keys = names.iter().filter_map(|entry| {
            let name = text(entry, "name");
            (text(entry, "source") == "member"
                && entry["answerable"].as_bool() == Some(true)
                && name.len() + 1 + suffix.len() <= 253
                && name.split('.').all(dns_label)
                && name.split('.').count() <= 2
                && host.eq_ignore_ascii_case(name.split('.').next().unwrap_or_default())
                && address.is_some_and(|address| name_addresses(entry).any(|ip| ip == address)))
            .then_some(name)
        });
        if let Some(first) = keys
            .next()
            .filter(|first| keys.all(|key| key.eq_ignore_ascii_case(first)))
        {
            domain = Some(format!("{first}.{suffix}"));
            key = Some(first.to_ascii_lowercase());
        }
    }
    let Some(key) = key else { return };
    let entries = names
        .iter()
        .filter(|entry| text(entry, "name").eq_ignore_ascii_case(&key));
    let mut in_network = false;
    let mut shown: Vec<String> = Vec::new();
    for entry in entries.clone() {
        let networks = list(entry, "duplicateNetworks");
        in_network |= networks.is_empty() && entry["duplicate"].as_bool() == Some(true);
        for id in networks.iter().filter_map(Value::as_str) {
            let label = list(status, "networks")
                .iter()
                .find(|network| text(network, "id") == id)
                .and_then(|network| opt_text(network, "name"))
                .unwrap_or(id);
            if !shown.iter().any(|known| known == label) {
                shown.push(label.to_owned());
            }
        }
    }
    // This describes the records, not how a short query resolves. RC.1 does not expose the effective
    // local DNS region, so the client cannot tell whether a local answer takes precedence.
    let across_regions = key.split_once('.').is_some_and(|(host, _)| {
        entries
            .filter(|entry| entry["answerable"].as_bool() == Some(true))
            .any(|entry| {
                names.iter().any(|other| {
                    let other_key = text(other, "name");
                    !other_key.eq_ignore_ascii_case(&key)
                        && other_key.split_once('.').is_some_and(|(label, region)| {
                            label.eq_ignore_ascii_case(host) && dns_label(region)
                        })
                        && other["answerable"].as_bool() == Some(true)
                        && name_addresses(entry)
                            .any(|ip| name_addresses(other).any(|other_ip| ip != other_ip))
                })
            })
    });
    if let Some(object) = member.as_object_mut() {
        if let Some(domain) = domain {
            object.insert("domain".into(), json!(domain));
        }
        if in_network {
            object.insert("duplicateInNetwork".into(), json!(true));
        }
        if across_regions {
            object.insert("duplicateAcrossRegions".into(), json!(true));
        }
        if !shown.is_empty() {
            object.insert("duplicateNetworks".into(), json!(shown));
        }
    }
}

fn dns_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn name_addresses(entry: &Value) -> impl Iterator<Item = IpAddr> + '_ {
    list(entry, "addresses")
        .iter()
        .filter_map(|ip| ip.as_str()?.parse().ok())
}

/// Where an older snapshot provides an explicit domain, retain its first two labels when the suffix is absent.
fn name_key(domain: &str, suffix: &str) -> Option<String> {
    let domain = domain
        .strip_suffix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase();
    if !suffix.is_empty() {
        if let Some(key) = domain.strip_suffix(&format!(".{}", suffix.to_ascii_lowercase())) {
            return Some(key.to_owned());
        }
        return None;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    (labels.len() >= 2).then(|| labels[..2].join("."))
}

fn member_name<'a>(members: &'a [Value], id: &'a str) -> &'a str {
    members
        .iter()
        .find(|member| text(member, "id") == id)
        .map_or(id, |member| {
            opt_text(member, "name").unwrap_or_else(|| text(member, "id"))
        })
}

fn region_name<'a>(status: &'a Value, code: &'a str) -> &'a str {
    list(status, "regions")
        .iter()
        .find(|region| text(region, "code") == code)
        .and_then(|region| opt_text(region, "name"))
        .unwrap_or(code)
}

fn local_region(status: &Value) -> Option<&str> {
    list(status, "regions")
        .iter()
        .find(|region| region.get("local").and_then(Value::as_bool) == Some(true))
        .map(|region| text(region, "code"))
        .or_else(|| status.get("self").and_then(|own| opt_text(own, "region")))
}

/// The named devices and what subnet scans found, as one list by address: `[{ name, address, online?,
/// lastSeen?, named? }]`. A name the user gave wins over a discovered one and is marked `named`; a device only a
/// scan knows may have none. Without scan results the named devices keep their order.
pub fn merged_devices(named: &[Value], scanned: &[Value]) -> Vec<Value> {
    if scanned.is_empty() {
        let mut named = named.to_vec();
        for device in named.iter_mut().filter(|device| device.is_object()) {
            device["named"] = json!(true);
        }
        return named;
    }
    let address = |device: &Value| bare_address(text(device, "address")).parse::<IpAddr>().ok();
    let mut devices: BTreeMap<IpAddr, Value> = scanned
        .iter()
        .filter_map(|device| Some((address(device)?, device.clone())))
        .collect();
    for device in named {
        let Some(address) = address(device) else {
            continue;
        };
        let merged = devices
            .entry(address)
            .or_insert_with(|| json!({ "address": text(device, "address") }));
        merged["name"] = json!(text(device, "name"));
        merged["named"] = json!(true);
    }
    devices.into_values().collect()
}

/// What a member row unfolds into: a host's virtual machines first, then a gateway's or host's subnets and
/// the devices inside them (`mesh-ui.md`, 宿主组 and 子网内的设备). `devices` are [`merged_devices`]:
/// `[{ "name", "address", "online"?, "named"? }]`. A device without a name is listed by its address and marked
/// `unnamed`; `named` marks a name the user gave, and `online` is there only for one a scan has seen.
fn children(member: &Value, devices: &[Value]) -> Vec<Value> {
    let mut children = Vec::new();
    for vm in list(member, "vms") {
        children.push(json!({
            "kind": "vm",
            "name": text(vm, "name"),
            "address": vm.get("address").cloned().unwrap_or(Value::Null),
            "domain": vm.get("domain").cloned().unwrap_or(Value::Null),
        }));
    }
    let subnets: Vec<&str> = list(member, "subnets")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for subnet in &subnets {
        children.push(json!({ "kind": "subnet", "name": subnet }));
    }
    if !subnets.is_empty() {
        let networks: Vec<Cidr> = subnets
            .iter()
            .filter_map(|subnet| Cidr::parse(subnet))
            .collect();
        for device in devices {
            let inside = bare_address(text(device, "address"))
                .parse::<IpAddr>()
                .is_ok_and(|address| networks.iter().any(|network| network.contains(address)));
            if inside {
                let mut child = json!({
                    "kind": "device",
                    "name": opt_text(device, "name").unwrap_or_else(|| text(device, "address")),
                    "address": text(device, "address"),
                });
                if opt_text(device, "name").is_none() {
                    child["unnamed"] = json!(true);
                }
                if device.get("named") == Some(&Value::Bool(true)) {
                    child["named"] = json!(true);
                }
                if let Some(online) = device.get("online").and_then(Value::as_bool) {
                    child["online"] = json!(online);
                }
                children.push(child);
            }
        }
    }
    children
}

fn child_matches(child: &Value, query: &str, address: Option<IpAddr>) -> bool {
    let inside = match (address, text(child, "kind")) {
        (Some(address), "subnet") => {
            Cidr::parse(text(child, "name")).is_some_and(|network| network.contains(address))
        }
        _ => false,
    };
    if inside {
        return true;
    }
    ["name", "address", "domain"]
        .iter()
        .any(|field| text(child, field).to_lowercase().contains(query))
}

fn member_matches(member: &Value, query: &str) -> bool {
    ["name", "domain", "address", "addressV6"]
        .iter()
        .any(|field| text(member, field).to_lowercase().contains(query))
}

/// Whether a member passes the list's filter.
fn passes(member: &Value, filter: &str) -> bool {
    match filter {
        "online" => text(member, "state") == "online",
        "unreachable" => text(member, "state") == "unreachable",
        "gateway" | "host" | "border" => text(member, "role") == filter,
        "custom_path" => matches!(
            text(member, "pathState"),
            "custom" | "fallback" | "first_hop_only"
        ),
        _ => true,
    }
}

/// The pills a row carries besides its role: `duplicate` (N34 rows sharing a host name in one region, or
/// duplicate DNS records in one network, or a name another network answers too: `duplicateNetworks`),
/// `unmanaged` (the snapshot explicitly marks the address unmanaged), `external_bridge` (it imports
/// addresses of an external network), `fallback` (its custom path fell back), `first_hop_only`.
fn has_unmanaged_address(member: &Value, managed_network: bool) -> bool {
    member.get("addressManaged").and_then(Value::as_bool) == Some(false)
        && (managed_network
            || matches!(
                text(member, "role"),
                "border" | "gateway" | "host" | "server"
            ))
}

fn marks(member: &Value, managed_network: bool) -> Vec<&'static str> {
    let mut marks = Vec::new();
    if !list(member, "duplicateOf").is_empty()
        || !list(member, "duplicateNetworks").is_empty()
        || member["duplicateInNetwork"].as_bool() == Some(true)
        || member["duplicateAcrossRegions"].as_bool() == Some(true)
    {
        marks.push("duplicate");
    }
    if has_unmanaged_address(member, managed_network) {
        marks.push("unmanaged");
    }
    if member.get("bridgesExternal").and_then(Value::as_bool) == Some(true) {
        marks.push("external_bridge");
    }
    match text(member, "pathState") {
        "fallback" => marks.push("fallback"),
        "first_hop_only" => marks.push("first_hop_only"),
        _ => {}
    }
    marks
}

fn compare_members(a: &Value, b: &Value, sort: &str) -> Ordering {
    let own = |member: &Value| member.get("self").and_then(Value::as_bool) != Some(true);
    own(a).cmp(&own(b)).then_with(|| match sort {
        "latency" => {
            let key = |member: &Value| latency(member).unwrap_or(u64::MAX);
            key(a).cmp(&key(b))
        }
        "address" => {
            let key = |member: &Value| bare_address(text(member, "address")).parse::<IpAddr>().ok();
            match (key(a), key(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        _ => compare_text(text(a, "name"), text(b, "name")),
    })
}

/// One member row (N30, N31, N34).
fn member_row(
    member: &Value,
    devices: &[Value],
    query: &str,
    address: Option<IpAddr>,
    managed_network: bool,
) -> Option<Value> {
    let kids = children(member, devices);
    let own_match = query.is_empty() || member_matches(member, query);
    let matched: Vec<bool> = kids
        .iter()
        .map(|child| !query.is_empty() && child_matches(child, query, address))
        .collect();
    let child_match = matched.iter().any(|matched| *matched);
    if !own_match && !child_match {
        return None;
    }
    // A match in a child opens the row with the match visible (N32).
    let visible = match matched.iter().rposition(|matched| *matched) {
        Some(last) if last >= FOLDED_CHILDREN => kids.len(),
        _ => kids.len().min(FOLDED_CHILDREN),
    };
    let contains = match (text(member, "role"), kids.is_empty()) {
        (_, true) => Value::Null,
        ("host", false) => json!({ "noun": "vms", "count": list(member, "vms").len() }),
        _ => json!({ "noun": "subnets", "count": list(member, "subnets").len() }),
    };
    let children: Vec<Value> = kids
        .into_iter()
        .zip(&matched)
        .map(|(mut child, matched)| {
            if let Some(object) = child.as_object_mut() {
                object.insert("match".into(), json!(matched));
            }
            child
        })
        .collect();
    let domain = text(member, "domain");
    let tone = if text(member, "connection") == "self" {
        Value::Null
    } else {
        json!(latency_tone(latency(member), member_unreachable(member)))
    };
    let mut row = json!({
        "id": text(member, "id"),
        "name": text(member, "name"),
        "self": member.get("self").and_then(Value::as_bool).unwrap_or(false),
        "role": opt_text(member, "role"),
        "region": opt_text(member, "region"),
        "state": text(member, "state"),
        "address": opt_text(member, "address"),
        "domain": opt_text(member, "domain"),
        "regionDomain": region_domain(domain),
        "connection": opt_text(member, "connection").unwrap_or("unreachable"),
        "hops": member.get("hops").and_then(Value::as_u64).unwrap_or(0),
        "transport": opt_text(member, "transport"),
        "latencyMs": latency(member),
        "tone": tone,
        "contains": contains,
        "children": children,
        "visibleChildren": visible,
        "open": child_match,
        "marks": marks(member, managed_network),
    });
    // Only given when set, so rows without a duplicate keep their shape: `duplicateInRegion` for a member
    // sharing its name in this network's region, `duplicateNetworks` when another network answers the name.
    let networks = list(member, "duplicateNetworks");
    let in_region = !list(member, "duplicateOf").is_empty();
    if let Some(object) = row.as_object_mut() {
        if in_region {
            object.insert("duplicateInRegion".into(), json!(true));
        }
        if !networks.is_empty() {
            object.insert("duplicateNetworks".into(), json!(networks));
        }
        for flag in ["duplicateInNetwork", "duplicateAcrossRegions"] {
            if member[flag].as_bool() == Some(true) {
                object.insert(flag.into(), json!(true));
            }
        }
    }
    Some(row)
}

/// The worst status among rows (N33): unreachable members first, then fallen-back paths.
fn worst(rows: &[&Value]) -> Value {
    let unreachable = rows
        .iter()
        .filter(|member| text(member, "state") == "unreachable")
        .count();
    if unreachable > 0 {
        return json!({ "state": "unreachable", "count": unreachable });
    }
    let fallback = rows
        .iter()
        .filter(|member| text(member, "pathState") == "fallback")
        .count();
    if fallback > 0 {
        return json!({ "state": "fallback", "count": fallback });
    }
    Value::Null
}

/// The kind of a subnet: `lan` (the default, and what an unknown kind is read as), `host_group`,
/// `external` or `summary`.
fn subnet_kind(subnet: &Value) -> &'static str {
    match text(subnet, "kind") {
        "host_group" => "host_group",
        "external" => "external",
        "summary" => "summary",
        _ => "lan",
    }
}

/// `{ id, name }` of a member, or `null` for an empty id.
fn named(members: &[Value], id: &str) -> Value {
    if id.is_empty() {
        Value::Null
    } else {
        json!({ "id": id, "name": member_name(members, id) })
    }
}

/// The member a subnet is in use through: its `inUse` advertiser.
fn in_use_member(subnet: &Value) -> Option<&str> {
    list(subnet, "advertisers")
        .iter()
        .find(|advertiser| advertiser.get("inUse").and_then(Value::as_bool) == Some(true))
        .and_then(|advertiser| opt_text(advertiser, "member"))
}

/// A host group's gateway, `null` for other kinds: `{ gateway, hasBackup }`. The gateway shown is the member
/// that advertises the range now (the backup gateway advertises only while the main one is offline); the
/// configured `hostGroup.gateway` and `backupGateway` are device instance ids, not member ids, so they are
/// never looked up among the members (they only tell whether a backup is configured).
fn host_group(members: &[Value], subnet: &Value) -> Value {
    if subnet_kind(subnet) != "host_group" {
        return Value::Null;
    }
    let config = subnet.get("hostGroup").unwrap_or(&Value::Null);
    json!({
        "gateway": in_use_member(subnet).map_or(Value::Null, |id| named(members, id)),
        "hasBackup": opt_text(config, "backupGateway").is_some(),
    })
}

/// The subnet as it is listed: an external one-address network without its prefix, others as given.
fn subnet_display(subnet: &Value) -> String {
    let cidr = text(subnet, "cidr");
    let single = Cidr::parse(cidr).is_some_and(|network| {
        let width = if network.address.is_ipv4() { 32 } else { 128 };
        network.prefix == width
    });
    if subnet_kind(subnet) == "external" && single && cidr.contains('/') {
        bare_address(cidr).to_owned()
    } else {
        cidr.to_owned()
    }
}

/// One subnet row; see `subnets`.
fn subnet_row(status: &Value, members: &[Value], subnet: &Value) -> Value {
    let cidr = text(subnet, "cidr");
    let kind = subnet_kind(subnet);
    let advertisers: Vec<Value> = list(subnet, "advertisers")
        .iter()
        .map(|advertiser| {
            let id = text(advertiser, "member");
            json!({
                "id": id,
                "name": member_name(members, id),
                "inUse": advertiser.get("inUse").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    let in_use = advertisers
        .iter()
        .find(|advertiser| advertiser["inUse"] == json!(true))
        .or_else(|| advertisers.first())
        .map(|advertiser| advertiser["name"].clone())
        .unwrap_or(Value::Null);
    let state = opt_text(subnet, "state").unwrap_or("ok");
    let route = opt_text(subnet, "route").unwrap_or("mesh");
    let overlaps = list(subnet, "overlaps").to_vec();
    let mut marks = Vec::new();
    if advertisers.len() > 1 {
        marks.push("multi_source");
    }
    if !overlaps.is_empty() {
        marks.push("overlap");
    }
    if subnet.get("localOverlap").and_then(Value::as_bool) == Some(true) {
        marks.push("local_overlap");
    }
    // Kept local because another program's route (Tailscale and the like) covers it: not this device's own
    // network, so it has a mark of its own. Only a subnet that is not routed into the mesh.
    let source = overlap_source(subnet);
    if route == "local"
        && source
            .as_ref()
            .is_some_and(|source| source["kind"] == json!("route"))
    {
        marks.push("foreign_overlap");
    }
    if state == "refused" {
        marks.push("refused");
    }
    let path: Vec<&str> = list(subnet, "path")
        .iter()
        .filter_map(Value::as_str)
        .map(|id| member_name(members, id))
        .collect();
    let region = opt_text(subnet, "region");
    let tone = if state == "refused" {
        Value::Null
    } else {
        json!(latency_tone(latency(subnet), state == "unreachable"))
    };
    let bridge = if kind == "external" {
        // `bridge` is a device instance id, not a member id: the bridge shown is the advertiser in use.
        in_use_member(subnet).map_or(Value::Null, |id| named(members, id))
    } else {
        Value::Null
    };
    // The virtual machines of a host group's range, from the members that list them.
    let vms: Vec<Value> = if kind == "host_group" {
        members
            .iter()
            .flat_map(|member| list(member, "vms"))
            .filter(|vm| text(vm, "cidr") == cidr)
            .map(|vm| {
                json!({
                    "name": text(vm, "name"),
                    "domain": vm.get("domain").cloned().unwrap_or(Value::Null),
                    "address": vm.get("address").cloned().unwrap_or(Value::Null),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut row = json!({
        "cidr": cidr,
        "display": subnet_display(subnet),
        "kind": kind,
        "label": opt_text(subnet, "name"),
        "hostGroup": host_group(members, subnet),
        "bridge": bridge,
        "vms": vms,
        "region": region,
        "regionName": region.map(|code| region_name(status, code)),
        "advertiser": in_use,
        "advertisers": advertisers,
        "path": path,
        "latencyMs": latency(subnet),
        "tone": tone,
        "state": state,
        "route": route,
        "overlaps": overlaps,
        "marks": marks,
    });
    // Only when the kernel names a source (`subnets[].overlapSource`, kernel 0.5 on Windows): the other
    // platforms' rows stay as they were.
    if let Some(source) = source {
        row["overlapSource"] = source;
    }
    row
}

/// Where a subnet kept local overlaps something of this device: `{ kind, interface, prefix }`, `kind` being
/// `interface_address` (a network of another interface's address) or `route` (a route another interface
/// carries, another mesh program's). `None` without a source, or without a name for the interface or the
/// network (the sentence needs both).
fn overlap_source(subnet: &Value) -> Option<Value> {
    let source = subnet
        .get("overlapSource")
        .filter(|source| source.is_object())?;
    let interface = opt_text(source, "interface")?;
    let prefix = opt_text(source, "prefix")?;
    let kind = match opt_text(source, "kind") {
        Some("route") => "route",
        // An unknown kind is told as a network of the interface: the words stay true.
        _ => "interface_address",
    };
    Some(json!({ "kind": kind, "interface": interface, "prefix": prefix }))
}

/// Whether a subnet row matches a lower-cased query: the subnet, its panel name, an advertiser's name,
/// or an address inside it.
fn subnet_matches(row: &Value, query: &str, address: Option<IpAddr>) -> bool {
    let cidr = text(row, "cidr");
    query.is_empty()
        || cidr.to_lowercase().contains(query)
        || text(row, "label").to_lowercase().contains(query)
        || address.is_some_and(|address| {
            Cidr::parse(cidr).is_some_and(|network| network.contains(address))
        })
        || list(row, "advertisers")
            .iter()
            .any(|advertiser| text(advertiser, "name").to_lowercase().contains(query))
}

/// The cross-region link between the local region and `code`, in either direction.
fn link_between<'a>(status: &'a Value, local: &str, code: &str) -> Option<&'a Value> {
    list(status, "links").iter().find(|link| {
        (text(link, "from") == local && text(link, "to") == code)
            || (text(link, "from") == code && text(link, "to") == local)
    })
}

/// What the member list and the notices know of another region (`mesh-ui.md`, 其他地区): `{ state,
/// exitBorder, via, viaName, latencyMs, loss, subnets }`, or `null` when the snapshot has no link to it,
/// no verdict on its reachability and no summary range of it.
///
/// With a link (only border nodes get them) the link gives the state (`ok`, `detour`, `down`), the exit
/// border (`localBorder`, else the first of `borders` in the local region, else the member a summary range
/// is in use through), the detour and the loss. Without one: `regions[].reachable` decides `ok` or `down`,
/// else the summary ranges do (`down` when all are unreachable); latency is the lowest of theirs.
fn region_summary(status: &Value, members: &[Value], local: &str, code: &str) -> Value {
    let link = link_between(status, local, code);
    let reachable = list(status, "regions")
        .iter()
        .find(|region| text(region, "code") == code)
        .and_then(|region| region.get("reachable").and_then(Value::as_bool));
    let ranges: Vec<&Value> = list(status, "subnets")
        .iter()
        .filter(|subnet| subnet_kind(subnet) == "summary" && text(subnet, "region") == code)
        .collect();
    if link.is_none() && reachable.is_none() && ranges.is_empty() {
        return Value::Null;
    }
    let state = match (link, reachable) {
        (Some(link), _) => json!(opt_text(link, "state").unwrap_or("ok")),
        (None, Some(true)) => json!("ok"),
        (None, Some(false)) => json!("down"),
        (None, None) => {
            if ranges
                .iter()
                .all(|range| text(range, "state") == "unreachable")
            {
                json!("down")
            } else {
                json!("ok")
            }
        }
    };
    let in_local_region = |id: &str| {
        members
            .iter()
            .any(|member| text(member, "id") == id && text(member, "region") == local)
    };
    let exit = link
        .and_then(|link| opt_text(link, "localBorder"))
        .or_else(|| {
            link.and_then(|link| {
                list(link, "borders")
                    .iter()
                    .filter_map(Value::as_str)
                    .find(|id| in_local_region(id))
            })
        })
        .or_else(|| ranges.iter().find_map(|range| in_use_member(range)));
    let via = link.and_then(|link| opt_text(link, "via"));
    let latency_ms = match link {
        Some(link) => latency(link),
        None => ranges.iter().filter_map(|range| latency(range)).min(),
    };
    json!({
        "state": state,
        "exitBorder": exit.map_or(Value::Null, |id| named(members, id)),
        "via": via,
        "viaName": via.map(|code| region_name(status, code)),
        "latencyMs": latency_ms,
        "loss": link.and_then(|link| link.get("loss").and_then(Value::as_f64)),
        "subnets": ranges
            .iter()
            .map(|range| subnet_row(status, members, range))
            .collect::<Vec<_>>(),
    })
}

/// The summaries of every region but the local one that has one, in the order of `regions`.
fn region_summaries(status: &Value, members: &[Value]) -> Vec<(String, Value)> {
    let Some(local) = local_region(status) else {
        return Vec::new();
    };
    list(status, "regions")
        .iter()
        .map(|region| text(region, "code"))
        .filter(|code| !code.is_empty() && *code != local)
        .map(|code| {
            (
                code.to_owned(),
                region_summary(status, members, local, code),
            )
        })
        .filter(|(_, summary)| !summary.is_null())
        .collect()
}

/// The member list, grouped (N28, N29):
///
/// - `groupBy`: `region` (the default; `none` when the snapshot has no regions), `role` or `none`.
/// - `filter`: `all`, `online`, `unreachable`, `gateway`, `host`, `border`, `custom_path`.
/// - `sort`: `name`, `latency` or `address`; this device stays first.
/// - `query`: name, internal domain name, virtual address, subnet, device or virtual machine name. An
///   address inside an advertised subnet finds its gateway.
/// - `devices`: the subnet devices, named or found by a scan ([`merged_devices`]).
///
/// Answer: `{ groupBy, groups: [{ key, count, matched, open, worst, link, summary, rows }], total,
/// matched, monitors? }`, with optional `ownDomain` when the own record supplies a domain missing from the snapshot's `self`.
/// `key` is a region code, a role, or `null` for the single group of `none`. `link` is the
/// cross-region link from the local region, for the folded summary. `summary` (region groups of other
/// regions only, else `null`) is `region_summary`: other regions are listed from their link and summary
/// ranges even when the snapshot names no member in them, and their rows are only the members the
/// snapshot does list. A group opens unfolded when it is the local one, when it needs attention (an
/// unreachable member, a region that is `down`), or when a query or filter is in force.
pub fn members(
    status: &Value,
    group_by: &str,
    filter: &str,
    sort: &str,
    query: &str,
    devices: &[Value],
) -> Value {
    let query = query.trim().to_lowercase();
    let address = query_address(&query);
    let narrowed = !query.is_empty() || !matches!(filter, "" | "all");
    let regions = list(status, "regions");
    let group_by = match group_by {
        "role" => "role",
        "region" | "" if !regions.is_empty() => "region",
        _ => "none",
    };
    let local = local_region(status);
    let managed_network = text(&status["network"], "kind") == "managed";

    let mut everyone = all_members(status);
    everyone.sort_by(|a, b| compare_members(a, b, sort));
    let summaries = if group_by == "region" {
        region_summaries(status, &everyone)
    } else {
        Vec::new()
    };

    let key_of = |member: &Value| -> Option<String> {
        match group_by {
            "region" => Some(text(member, "region").to_owned()),
            "role" => Some(text(member, "role").to_owned()),
            _ => None,
        }
    };
    let mut keys: Vec<Option<String>> = Vec::new();
    for member in &everyone {
        let key = key_of(member);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for (code, _) in &summaries {
        let key = Some(code.clone());
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    match group_by {
        "region" => {
            let rank = |key: &Option<String>| {
                let code = key.as_deref().unwrap_or_default();
                let local_first = Some(code) != local;
                let at = regions
                    .iter()
                    .position(|region| text(region, "code") == code)
                    .unwrap_or(regions.len());
                (local_first, at)
            };
            keys.sort_by_key(rank);
        }
        "role" => keys.sort_by_key(|key| role_rank(key.as_deref().unwrap_or_default())),
        _ => {}
    }

    let mut matched_total = 0;
    let groups: Vec<Value> = keys
        .into_iter()
        .filter_map(|key| {
            let in_group: Vec<&Value> = everyone
                .iter()
                .filter(|member| key_of(member) == key)
                .collect();
            let rows: Vec<Value> = in_group
                .iter()
                .filter(|member| passes(member, filter))
                .filter_map(|member| member_row(member, devices, &query, address, managed_network))
                .collect();
            let summary = summaries
                .iter()
                .find(|(code, _)| Some(code.as_str()) == key.as_deref())
                .map_or(Value::Null, |(_, summary)| summary.clone());
            // A region without listed members stays under a query that finds one of its ranges.
            let range_found = !query.is_empty()
                && matches!(filter, "" | "all")
                && list(&summary, "subnets")
                    .iter()
                    .any(|row| subnet_matches(row, &query, address));
            if narrowed && rows.is_empty() && !range_found {
                return None;
            }
            matched_total += rows.len();
            let attention = worst(&in_group);
            let is_local = group_by == "region" && key.as_deref() == local;
            let link = match (group_by, key.as_deref(), local) {
                ("region", Some(code), Some(local)) if code != local => {
                    link_between(status, local, code)
                        .map(|link| {
                            json!({
                                "latencyMs": latency(link),
                                "via": link.get("via").cloned().unwrap_or(Value::Null),
                                "state": text(link, "state"),
                            })
                        })
                        .unwrap_or(Value::Null)
                }
                _ => Value::Null,
            };
            let down = text(&summary, "state") == "down";
            let open = group_by == "none" || is_local || !attention.is_null() || down || narrowed;
            Some(json!({
                "key": key,
                "count": in_group.len(),
                "matched": rows.len(),
                "open": open,
                "worst": attention,
                "link": link,
                "summary": summary,
                "rows": rows,
            }))
        })
        .collect();
    let mut answer = json!({
        "groupBy": group_by,
        "groups": groups,
        "total": everyone.len(),
        "matched": matched_total,
    });
    let monitors = monitor::group(status, filter, sort, narrowed, |member| {
        member_row(member, devices, &query, address, managed_network)
    });
    if !monitors.is_null() {
        answer["monitors"] = monitors;
    }
    if opt_text(&status["self"], "domain").is_none() {
        if let Some(domain) = everyone
            .first()
            .filter(|member| member["self"].as_bool() == Some(true))
            .and_then(|member| opt_text(member, "domain"))
        {
            answer["ownDomain"] = json!(domain);
        }
    }
    answer
}

/// The subnet list. Each row: `{ cidr, display, kind, label, hostGroup, bridge, vms, region, regionName,
/// advertiser, advertisers: [{ id, name, inUse }], path: [names], latencyMs, tone, state, route,
/// overlaps, marks }`, and `overlapSource` where the kernel names one.
///
/// - `kind` is `lan`, `host_group`, `external` or `summary` (`mesh-ui.md`, 子网类型); `display` is the
///   address alone for an external one-address network, else `cidr`; `label` is the panel's name for it.
/// - `hostGroup` is `{ gateway, hasBackup }` for a host group (`gateway` is `{ id, name }` of the advertiser
///   in use, or `null`), whose `vms` list its virtual machines; `bridge` is the `{ id, name }` of the
///   advertiser in use an external network is imported through.
/// - `marks` are `multi_source`, `overlap`, `local_overlap`, `foreign_overlap` and `refused`; refused subnets come
///   last. `foreign_overlap`: kept local because a route of another program's interface (Tailscale and the like)
///   covers it; `overlapSource` is `{ kind, interface, prefix }` of that route, or of the interface address
///   network (`kind` `interface_address`) behind `local_overlap`, so that a window can name the adapter.
///
/// `query` matches the subnet, its name, an advertiser's name, or an address inside the subnet.
pub fn subnets(status: &Value, query: &str) -> Value {
    let query = query.trim().to_lowercase();
    let address = query_address(&query);
    let members = all_members(status);
    let mut rows: Vec<Value> = list(status, "subnets")
        .iter()
        .map(|subnet| subnet_row(status, &members, subnet))
        .filter(|row| subnet_matches(row, &query, address))
        .collect();
    rows.sort_by_key(|row| row["state"] == json!("refused"));
    json!({ "rows": rows, "refused": status.get("refusedAdvertisements").and_then(Value::as_u64).unwrap_or(0) })
}

/// The region panel (`mesh-ui.md`, 地区): `{ code, name, basis, state, request, suggestion, targets,
/// canRequest, canWithdraw, backbone }`.
///
/// - `basis` is `{ border, latencyMs, kind }` (what the region was assigned by) or `null`; `state` is
///   `auto`, `pinned`, `pending` or `other` (any other kernel value; `auto` when absent).
/// - `request` is `{ id, region, regionName, state, reason, rejectReason }` (`state` `pending` or
///   `rejected`) or `null`. `suggestion` is `{ region, regionName, currentMedianMs, suggestedMedianMs }`,
///   `null` while a request is pending.
/// - `targets` lists the other regions with the median latency of the link to them, when there is one.
/// - `canRequest` and `canWithdraw` require the live engine's corresponding capabilities.
/// - `canEditPaths`, `canSetPolicy`, `canSetRelay`, `canSetHostMode` and `canAdvertise` are true only when the
///   engine's `capabilities.mesh_commands` lists the commands behind them (`mesh_set_paths`, `mesh_set_policy`,
///   `mesh_set_relay`, `mesh_set_host_mode`, `mesh_advertise` with `mesh_withdraw`). Without the field (kernel
///   0.4) or without a capability reply they are all false: the page shows paths and policy read-only and
///   hides the relay, host mode and advertise controls.
/// - `backbone` is the kernel's `{ state, linksUp, linksTotal, failure }` of a border node, else `null`.
pub fn region(status: &Value) -> Value {
    region_with_capabilities(status, None)
}

/// Projects the region panel with the capability reply from the same running engine, when available.
pub fn region_with_capabilities(status: &Value, capability_reply: Option<&Value>) -> Value {
    let own = status.get("self").unwrap_or(&Value::Null);
    let network = status.get("network").unwrap_or(&Value::Null);
    let local = local_region(status);
    let basis = own
        .get("regionBasis")
        .filter(|basis| basis.is_object())
        .map(|basis| {
            json!({
                "border": basis.get("border").cloned().unwrap_or(Value::Null),
                "latencyMs": latency(basis),
                "kind": basis.get("kind").cloned().unwrap_or(Value::Null),
            })
        });
    let state = match opt_text(own, "regionState") {
        None | Some("auto") => "auto",
        Some("pinned") => "pinned",
        Some("pending") => "pending",
        Some(_) => "other",
    };
    let request = own
        .get("regionRequest")
        .filter(|request| request.is_object())
        .map(|request| {
            json!({
                "id": request.get("id").cloned().unwrap_or(Value::Null),
                "region": text(request, "region"),
                "regionName": region_name(status, text(request, "region")),
                "state": text(request, "state"),
                "reason": opt_text(request, "reason"),
                "rejectReason": opt_text(request, "rejectReason"),
            })
        });
    let pending = request
        .as_ref()
        .is_some_and(|request| request["state"] == json!("pending"));
    let suggestion = own
        .get("regionSuggestion")
        .filter(|suggestion| suggestion.is_object() && !pending)
        .map(|suggestion| {
            let code = text(suggestion, "region");
            json!({
                "region": code,
                "regionName": region_name(status, code),
                "currentMedianMs": suggestion.get("currentMedianMs").and_then(Value::as_u64),
                "suggestedMedianMs": suggestion.get("suggestedMedianMs").and_then(Value::as_u64),
            })
        });
    let targets: Vec<Value> = list(status, "regions")
        .iter()
        .map(|region| text(region, "code"))
        .filter(|code| !code.is_empty() && Some(*code) != local)
        .map(|code| {
            let toward = local.and_then(|local| {
                list(status, "links")
                    .iter()
                    .find(|link| text(link, "from") == local && text(link, "to") == code)
            });
            json!({
                "code": code,
                "name": region_name(status, code),
                "latencyMs": toward.and_then(latency),
            })
        })
        .collect();
    let capabilities = capability_reply
        .filter(|reply| {
            matches!(
                reply.get("ok"),
                None | Some(Value::Null | Value::Bool(true))
            )
        })
        .and_then(|reply| reply.get("capabilities"))
        .filter(|caps| caps.get("mesh").and_then(Value::as_bool) == Some(true));
    let features = capabilities
        .and_then(|caps| caps.get("mesh_features"))
        .and_then(Value::as_array)
        .filter(|features| features.iter().all(Value::is_string));
    let has_feature = |feature: &str| {
        features
            .is_some_and(|features| features.iter().any(|value| value.as_str() == Some(feature)))
    };
    // Runtime-edit commands: available only when the engine lists them in `mesh_commands`. An engine without
    // the field (kernel 0.4) runs none of them.
    let commands = capabilities
        .and_then(|caps| caps.get("mesh_commands"))
        .and_then(Value::as_array)
        .filter(|commands| commands.iter().all(Value::is_string));
    let has_command = |command: &str| {
        commands
            .is_some_and(|commands| commands.iter().any(|value| value.as_str() == Some(command)))
    };
    let requests_supported = has_feature("mesh_region_requests");
    let active_region =
        matches!(text(network, "state"), "joined" | "partial") && opt_text(own, "region").is_some();
    let can_request = active_region && requests_supported && !pending && !targets.is_empty();
    json!({
        "code": local,
        "name": local.map(|code| region_name(status, code)),
        "basis": basis,
        "state": state,
        "canWithdraw": active_region && requests_supported && pending && has_feature("mesh_region_request_state"),
        "request": request,
        "suggestion": suggestion,
        "targets": targets,
        "canRequest": can_request,
        "canEditPaths": has_command("mesh_set_paths"),
        "canSetPolicy": has_command("mesh_set_policy"),
        "canSetRelay": has_command("mesh_set_relay"),
        "canSetHostMode": has_command("mesh_set_host_mode"),
        "canAdvertise": has_command("mesh_advertise") && has_command("mesh_withdraw"),
        "backbone": own.get("backbone").filter(|backbone| backbone.is_object()),
    })
}

/// The path view (`mesh-ui.md`, 路径): `{ policy, links, custom, deviceManaged, notSaved, note }`. `links` is `null` when
/// the kernel reports none (a single region), `custom` is `null` before custom paths exist.
/// `deviceManaged` is `network.deviceManaged` (missing is `false`, as on kernels before it existed): the
/// network follows device configuration, so the page shows the policy and the custom paths read-only
/// and offers no way to change them (the kernel refuses with `managed_owner_conflict`). It is not
/// `network.kind == "managed"`, which is forward secrecy.
/// `notSaved` is `network.savedHere == false`, which the client adds to the snapshot: the network runs from the
/// user's own profile and is not one of the saved networks, so an edit has nowhere to be kept across a restart.
/// Missing is `false` (saved). `note` is `managed` or `not_saved` when the page is read-only for that reason
/// (`deviceManaged` first), else `null`: the page shows the policy and the custom paths without a way to change
/// them, with the sentence `mesh.paths.<note>`.
pub fn paths(status: &Value) -> Value {
    let members = all_members(status);
    let names = |ids: &[Value]| -> Vec<String> {
        ids.iter()
            .filter_map(Value::as_str)
            .map(|id| member_name(&members, id).to_owned())
            .collect()
    };
    let links = status.get("links").and_then(Value::as_array).map(|links| {
        links
            .iter()
            .map(|link| {
                let via = opt_text(link, "via");
                json!({
                    "from": text(link, "from"),
                    "fromName": region_name(status, text(link, "from")),
                    "to": text(link, "to"),
                    "toName": region_name(status, text(link, "to")),
                    "via": via,
                    "viaName": via.map(|code| region_name(status, code)),
                    "borders": names(list(link, "borders")),
                    "latencyMs": latency(link),
                    "tone": json!(latency_tone(
                        latency(link),
                        opt_text(link, "state") == Some("down")
                    )),
                    "loss": link.get("loss").and_then(Value::as_f64),
                    "state": opt_text(link, "state").unwrap_or("ok"),
                })
            })
            .collect::<Vec<_>>()
    });
    let custom = status.get("paths").and_then(Value::as_array).map(|paths| {
        paths
            .iter()
            .map(|path| {
                let target = path.get("target").unwrap_or(&Value::Null);
                let (kind, value, label, advertiser) = if let Some(peer) = opt_text(target, "peer")
                {
                    (
                        "member",
                        peer,
                        member_name(&members, peer).to_owned(),
                        Value::Null,
                    )
                } else {
                    let subnet = text(target, "subnet");
                    let advertiser = list(status, "subnets")
                        .iter()
                        .find(|known| text(known, "cidr") == subnet)
                        .and_then(|known| {
                            list(known, "advertisers")
                                .iter()
                                .find(|advertiser| {
                                    advertiser.get("inUse").and_then(Value::as_bool) == Some(true)
                                })
                                .or_else(|| list(known, "advertisers").first())
                        })
                        .map(|advertiser| json!(member_name(&members, text(advertiser, "member"))))
                        .unwrap_or(Value::Null);
                    ("subnet", subnet, subnet.to_owned(), advertiser)
                };
                let unreachable = opt_text(path, "unreachable");
                json!({
                    "id": text(path, "id"),
                    "targetKind": kind,
                    "target": value,
                    "targetLabel": label,
                    "advertiser": advertiser,
                    "via": names(list(path, "via")),
                    "state": opt_text(path, "state").unwrap_or("active"),
                    "reason": opt_text(path, "reason"),
                    "unreachable": unreachable.map(|id| member_name(&members, id)),
                })
            })
            .collect::<Vec<_>>()
    });
    let network = status.get("network").unwrap_or(&Value::Null);
    let device_managed = network.get("deviceManaged").and_then(Value::as_bool) == Some(true);
    let not_saved = network.get("savedHere").and_then(Value::as_bool) == Some(false);
    json!({
        "policy": opt_text(network, "routingPolicy").unwrap_or("latency"),
        "links": links,
        "custom": custom,
        "deviceManaged": device_managed,
        "notSaved": not_saved,
        "note": if device_managed { json!("managed") } else if not_saved { json!("not_saved") } else { Value::Null },
    })
}

/// The entry on the overview (phones) and in the sidebar, menu bar and tray (desktops): `{ available,
/// network, state, security, online, total, attention }`. `available` is `false` when the kernel has no
/// mesh; the entry is then not shown. `security` is `forward_secrecy`, `standard` (labelled
/// 「未启用前向保密」) or `none`. `online` and `total` count the other members. `attention` is whether a
/// notice stands, for the entry's status dot.
pub fn entry(status: &Value) -> Value {
    if status.is_null() || status.get("available").and_then(Value::as_bool) == Some(false) {
        return json!({ "available": false });
    }
    let network = status.get("network").unwrap_or(&Value::Null);
    if !network.is_object() {
        return json!({ "available": true, "network": null, "state": "not_joined" });
    }
    let others: Vec<&Value> = list(status, "members")
        .iter()
        .filter(|member| !monitor::is_monitor(member))
        .collect();
    let online = others
        .iter()
        .filter(|member| text(member, "state") == "online")
        .count();
    let mut answer = Map::new();
    answer.insert("available".into(), json!(true));
    answer.insert(
        "network".into(),
        json!(opt_text(network, "name").or_else(|| opt_text(network, "id"))),
    );
    answer.insert(
        "state".into(),
        json!(opt_text(network, "state").unwrap_or("not_joined")),
    );
    answer.insert("security".into(), json!(opt_text(network, "security")));
    answer.insert("online".into(), json!(online));
    answer.insert("total".into(), json!(others.len()));
    // The suggestion, a refused request and an unreachable host group show where they belong, not on
    // the entry's dot.
    let attention = notices(status).as_array().is_some_and(|notices| {
        notices.iter().any(|notice| {
            !matches!(
                text(notice, "id"),
                "mesh.notice.region_rejected"
                    | "mesh.notice.region_suggestion"
                    | "mesh.notice.host_group_unreachable"
            )
        })
    });
    answer.insert("attention".into(), json!(attention));
    Value::Object(answer)
}
