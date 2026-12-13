//! The banners of the mesh page (`docs/mesh-ui.md`, 提示): which notices stand, in which order, and the
//! ids, keys and values each carries. Split out of `mesh.rs`; the page's other answers stay there.

use serde_json::{json, Value};

use super::{
    all_members, has_unmanaged_address, host_group, latency, list, member_name, opt_text,
    region_name, region_summaries, subnet_kind, text,
};

/// The banners of the page, in the order of `mesh-ui.md` (提示): a join failure, fallen-back custom
/// paths, cross-region detours, unreachable members, then the region ones: a refused change request
/// (`mesh.notice.region_rejected`, the only one of them with `notify`), a suggested move
/// (`mesh.notice.region_suggestion`, action `request_region`, not while a request is pending), a region that
/// is down (`mesh.notice.link_down`) and an unreachable host group (`mesh.notice.host_group_unreachable`),
/// then one summary of the members whose address is unmanaged (`mesh.notice.address_unmanaged`, the count
/// as its value; it lights the entry's dot). Each: `{ id, key, values, action, notify }`.
/// `id` names the sentence; `values` fill it in order; `action` is the one button (`network_settings`,
/// `take_over`) or `null`; `notify` asks for one system notification, which a window sends once per `key`.
pub fn notices(status: &Value) -> Value {
    let members = all_members(status);
    let network = status.get("network").unwrap_or(&Value::Null);
    let device_managed = network.get("deviceManaged").and_then(Value::as_bool) == Some(true);
    let mut notices = Vec::new();
    let mut push =
        |id: &str, key: String, values: Vec<Value>, action: Option<&str>, notify: bool| {
            notices.push(json!({
                "id": id,
                "key": key,
                "values": values,
                "action": action,
                "notify": notify,
            }));
        };
    // `network.failure` stands on its own (mesh-status.md): a network that runs carries
    // `unreachable_peers` or `peer_not_native` with its state unchanged, a paused managed network `native_keys_pending`
    // while `not_joined`; the client's own `paused_local_proxy` (local proxy runs, no mesh). No code on `failed`: `other`.
    let failure = network
        .get("failure")
        .filter(|failure| !failure.is_null())
        .or_else(|| (text(network, "state") == "failed").then_some(&Value::Null));
    if let Some(failure) = failure {
        let code = opt_text(failure, "code").unwrap_or("other");
        let detail = failure.get("detail").cloned().unwrap_or(Value::Null);
        let (id, action) = match code {
            "unencrypted_refused" => ("mesh.notice.unencrypted_refused", None),
            "secret_mismatch" => ("mesh.notice.secret_mismatch", Some("network_settings")),
            // A network of the original, standard mode refuses a peer that opens a forward-secrecy
            // handshake (the default of the add form): the advice names the other mode. A network that
            // device configuration manages has no mode to choose.
            "handshake_refused"
                if text(network, "security") == "forward_secrecy" && !device_managed =>
            {
                (
                    "mesh.notice.handshake_refused_secrecy",
                    Some("network_settings"),
                )
            }
            "handshake_refused" => ("mesh.notice.handshake_refused", Some("network_settings")),
            // Not in the kernel's snapshot: the client puts these in while no engine answers. The saved
            // configuration has no `node.address` (`address_missing`), or the engine refused the
            // configuration at start (`config_rejected`).
            "address_missing" => ("mesh.notice.address_missing", Some("network_settings")),
            "config_rejected" => ("mesh.notice.config_rejected", Some("network_settings")),
            // The iOS and macOS tunnel extension left the network out: its keys could not be read.
            "credentials_unavailable" => (
                "mesh.notice.credentials_unavailable",
                Some("network_settings"),
            ),
            "security_mismatch" => ("mesh.notice.security_mismatch", Some("network_settings")),
            "port_in_use" => ("mesh.notice.port_in_use", None),
            "tun_in_use" => ("mesh.notice.tun_in_use", None),
            "route_overlap" => ("mesh.notice.route_overlap", None),
            "address_in_use" => ("mesh.notice.address_in_use", None),
            "permission_denied" => ("mesh.notice.permission_denied", None),
            "identity_online" => ("mesh.notice.identity_online", None),
            // Not in the kernel's snapshot: the desktop client or the installer finds the existing
            // program and puts this code in before asking.
            "existing_program" => ("mesh.notice.existing_program", Some("take_over")),
            "unreachable_peers" => ("mesh.notice.unreachable_peers", None),
            // A managed network accepts only its own nodes' static keys (`network.native_keys`).
            // `detail` is the refused peer's node ID.
            "peer_not_native" => ("mesh.notice.peer_not_native", None),
            // Paused until the panel lists this device's key; `detail` (`empty`, `self_missing`)
            // is for the log, not the page.
            "native_keys_pending" => ("mesh.notice.native_keys_pending", None),
            "paused_local_proxy" => ("mesh.notice.paused_local_proxy", None),
            _ => ("mesh.notice.join_failed", None),
        };
        // A refused peer is named by its node ID, with the member name where the snapshot lists that
        // ID (a refused peer may claim a member's ID, so the name alone would point at the member).
        // Each peer has a notice key of its own, so that one closed notice does not hide the next
        // peer's.
        // The variant of a failure has the code of its own sentence in the key.
        let code = if id == "mesh.notice.handshake_refused_secrecy" {
            "handshake_refused_secrecy"
        } else {
            code
        };
        let peer = (code == "peer_not_native")
            .then(|| detail.as_str())
            .flatten();
        let (key, values) = if let Some(peer) = peer {
            (
                format!("failure:{code}:{peer}"),
                vec![json!(match member_name(&members, peer) {
                    name if name == peer => peer.to_string(),
                    name => format!("{name} ({peer})"),
                })],
            )
        } else if detail.is_null() || code == "native_keys_pending" {
            (format!("failure:{code}"), vec![])
        } else {
            (format!("failure:{code}"), vec![detail])
        };
        push(id, key, values, action, false);
    }
    for path in list(status, "paths") {
        if text(path, "state") != "fallback" {
            continue;
        }
        let unreachable = text(path, "unreachable");
        let target = path.get("target").unwrap_or(&Value::Null);
        let target = opt_text(target, "subnet")
            .map(str::to_owned)
            .or_else(|| opt_text(target, "peer").map(|peer| member_name(&members, peer).to_owned()))
            .unwrap_or_default();
        // mesh-status.md `paths[].reason`: a node that does not forward on this path is not an
        // unreachable one; `unreachable` names it either way (for `unsupported`, maybe the target).
        let (id, values) = match text(path, "reason") {
            "unsupported" | "not_relay" => (
                "mesh.notice.path_unsupported",
                vec![json!(member_name(&members, unreachable)), json!(target)],
            ),
            "hop_limit" => ("mesh.notice.path_hop_limit", vec![json!(target)]),
            // Its forwarding was not confirmed within 60 s of `pending`.
            "pending_timeout" => (
                "mesh.notice.path_pending_timeout",
                vec![json!(member_name(&members, unreachable)), json!(target)],
            ),
            // Probes through it got no echo although the topology still reaches it.
            "no_echo" => (
                "mesh.notice.path_no_echo",
                vec![json!(member_name(&members, unreachable)), json!(target)],
            ),
            _ => (
                "mesh.notice.path_fallback",
                vec![json!(member_name(&members, unreachable)), json!(target)],
            ),
        };
        push(
            id,
            format!("fallback:{}:{unreachable}", text(path, "id")),
            values,
            None,
            true,
        );
    }
    for link in list(status, "links") {
        if text(link, "state") != "detour" {
            continue;
        }
        let reason = link.get("reason").unwrap_or(&Value::Null);
        let (id, why) = if let Some(loss) = reason.get("loss").and_then(Value::as_f64) {
            (
                "mesh.notice.detour_loss",
                json!((loss * 100.0).round() as u64),
            )
        } else {
            ("mesh.notice.detour_latency", json!(latency(reason)))
        };
        let (from, to, via) = (text(link, "from"), text(link, "to"), text(link, "via"));
        push(
            id,
            format!("detour:{from}:{to}:{via}"),
            vec![
                json!(region_name(status, from)),
                json!(region_name(status, to)),
                json!(region_name(status, via)),
                why,
            ],
            None,
            false,
        );
    }
    if text(network, "state") == "partial" {
        let names: Vec<Value> = members
            .iter()
            .filter(|member| text(member, "state") == "unreachable")
            .map(|member| json!(text(member, "name")))
            .collect();
        if !names.is_empty() {
            let count = names.len();
            push(
                "mesh.notice.partial",
                "partial".into(),
                vec![json!(count), Value::Array(names)],
                None,
                false,
            );
        }
    }
    // Region notices (`mesh-ui.md`, 提示): a refused change request, a suggested move, then another
    // region that cannot be reached.
    let own = status.get("self").unwrap_or(&Value::Null);
    let request = own
        .get("regionRequest")
        .filter(|request| request.is_object());
    if let Some(request) = request.filter(|request| text(request, "state") == "rejected") {
        let region = text(request, "region");
        let mut values = vec![json!(region_name(status, region))];
        if let Some(reason) = opt_text(request, "rejectReason") {
            values.push(json!(reason));
        }
        let which = opt_text(request, "id").unwrap_or(region);
        push(
            "mesh.notice.region_rejected",
            format!("region_rejected:{which}"),
            values,
            None,
            true,
        );
    }
    let pending = request.is_some_and(|request| text(request, "state") == "pending");
    if let Some(suggestion) = own
        .get("regionSuggestion")
        .filter(|suggestion| suggestion.is_object() && !pending)
    {
        let region = text(suggestion, "region");
        push(
            "mesh.notice.region_suggestion",
            format!("region_suggestion:{region}"),
            vec![json!(region_name(status, region))],
            Some("request_region"),
            false,
        );
    }
    for (code, summary) in region_summaries(status, &members) {
        if text(&summary, "state") == "down" {
            push(
                "mesh.notice.link_down",
                format!("link_down:{code}"),
                vec![json!(region_name(status, &code))],
                None,
                false,
            );
        }
    }
    for subnet in list(status, "subnets") {
        if subnet_kind(subnet) == "host_group" && text(subnet, "state") == "unreachable" {
            let group = host_group(&members, subnet);
            let cidr = text(subnet, "cidr");
            push(
                "mesh.notice.host_group_unreachable",
                format!("host_group:{cidr}"),
                vec![json!(cidr), group["gateway"]["name"].clone()],
                None,
                false,
            );
        }
    }
    let managed_network = text(network, "kind") == "managed";
    let unmanaged = members
        .iter()
        .filter(|member| has_unmanaged_address(member, managed_network))
        .count();
    if unmanaged > 0 {
        push(
            "mesh.notice.address_unmanaged",
            "address_unmanaged".into(),
            vec![json!(unmanaged)],
            None,
            false,
        );
    }
    Value::Array(notices)
}
