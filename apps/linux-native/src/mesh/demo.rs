use super::*;
use serde_json::Map;

const BASE: &str =
    include_str!("../../../windows-native/src/AnixOps.Net.Presentation/mesh-demo.json");

/// The variants `--mesh-variant` takes: `paths` adds cross-region links and custom paths; `paths-empty`
/// advertises custom paths without entries (the base snapshot omits the field); `bidirectional` has two bidirectional
/// paths (one in effect, one that fell back with 双向不可用) and the waypoint setting with two grants;
/// `bidirectional-empty` is the same with no grant (the empty list).
/// `monitors` adds one monitor instance (the group 「监测节点」, folded) and `monitors-open` the same with the group
/// unfolded.
pub const VARIANTS: [&str; 19] = [
    "pending",
    "rejected",
    "joining",
    "paths",
    "paths-empty",
    "bidirectional",
    "bidirectional-empty",
    "offline",
    "edit",
    "edit-hidden",
    "edit-error",
    "acquiring",
    "monitors",
    "monitors-open",
    "managed-join",
    "managed-off",
    "managed-pending",
    "managed-active",
    "managed-failed",
];

/// The shared samples of `view.mesh_managed`.
const MANAGED: &str = include_str!("../../../../crates/client-view/fixtures/mesh_managed.json");

/// What `view.mesh_managed` answers for a `managed-*` variant (`--mesh-dialog managed`): the first shared sample in
/// that state. The network is the plain one; only the dialog differs.
pub fn managed_answer(variant: &str) -> Option<Value> {
    let state = match variant {
        "managed-join" => None,
        "managed-off" => Some("mesh.native.state.not_joined"),
        "managed-pending" => Some("mesh.native.state.preparing"),
        "managed-active" => Some("mesh.native.state.active"),
        "managed-failed" => Some("mesh.native.state.failed"),
        _ => return None,
    };
    let cases: Vec<Value> = serde_json::from_str(MANAGED).ok()?;
    cases
        .into_iter()
        .map(|mut case| case["answer"].take())
        .find(|answer| match state {
            None => answer["phase"] == "idle",
            Some(state) => answer["networks"][0]["lines"]
                .as_array()
                .is_some_and(|lines| lines.iter().any(|line| line == state)),
        })
}

/// The snapshot, or for a variant the one whose region change request is pending or was refused with the
/// administrator's reason (the same changes as the Apple clients and the Windows window make), or the one of
/// a network that is still being joined and has no members yet (the page's loading state).
pub fn status(language: Language, variant: Option<&str>) -> Value {
    let mut root: Value = serde_json::from_str(BASE).unwrap_or(Value::Null);
    // The two cross-region links every platform's demo shows: eu to ap reachable, eu to cn down. The shared
    // file lists none, as the Windows window injects them too; a network still being joined has none.
    if !matches!(variant, Some("joining" | "offline" | "acquiring")) {
        if let Some(root) = root.as_object_mut() {
            root.insert(
                "links".into(),
                json!([
                    {"from": "eu", "to": "ap", "borders": ["m-1"], "latencyMs": 231, "loss": 0.012, "state": "ok"},
                    {"from": "eu", "to": "cn", "borders": ["m-1"], "latencyMs": null, "state": "down"}
                ]),
            );
        }
    }
    let Some(variant) = variant.filter(|variant| VARIANTS.contains(variant)) else {
        return root;
    };
    if managed_answer(variant).is_some() {
        return root;
    }
    if matches!(variant, "monitors" | "monitors-open") {
        // No virtual address and reachable only through a relay: what the shared layer takes for a monitor instance.
        // The shared demo file has none, so that the Apple clients' pictures stay as they are.
        if let Some(members) = root.get_mut("members").and_then(Value::as_array_mut) {
            members.push(json!({
                "id": "m-9", "name": "HealthCheckNode", "hostname": "HealthCheckNode", "role": "member",
                "region": "eu", "state": "online", "connection": "relay", "hops": 1, "transport": "udp",
                "latencyMs": 58, "path": ["m-1", "m-9"], "pathState": "auto", "subnets": [], "vms": [],
                "duplicateOf": []
            }));
        }
        return root;
    }
    if matches!(variant, "edit" | "edit-hidden" | "edit-error") {
        root["network"]["canEdit"] = json!(true);
        if variant == "edit-hidden" {
            root["network"]["security"] = json!("standard");
        }
        root["self"]["address"] = json!("192.0.2.5/24");
        return root;
    }
    if matches!(variant, "joining" | "offline" | "acquiring") {
        if let Some(network) = root.get_mut("network").and_then(Value::as_object_mut) {
            network.insert("state".into(), json!("joining"));
            network.insert("joining".into(), json!({ "stage": "assigning_address" }));
            if variant == "offline" {
                // The core's placeholder while no engine runs: the bare network, marked as having no engine.
                network.remove("joining");
                network.insert("engineRunning".into(), json!(false));
            }
        }
        // Before the first member list the device has no address, no region and no members yet: the snapshot has
        // none of them, so that the page shows the dash and the skeleton rows (docs/mesh-ui.md, F5).
        let own = root["self"].clone();
        let regions = root["regions"].clone();
        if let Some(root) = root.as_object_mut() {
            for key in ["self", "members", "regions", "subnets", "links"] {
                root.remove(key);
            }
        }
        // A network of one's own with a blank address and no member to read the range from: the banner says why and
        // offers 「网络设置」 (`mesh-acquiring-*`). The device knows its own name and region, so its row sits under
        // the region's header like every other row of the table; only the address is missing.
        if variant == "acquiring" {
            root["network"]["canEdit"] = json!(true);
            let mut own = own;
            if let Some(own) = own.as_object_mut() {
                for key in ["address", "domain", "regionBasis", "regionSuggestion"] {
                    own.remove(key);
                }
                own.insert(
                    "addressAcquisition".into(),
                    json!({"state": "acquiring", "reason": "need_range"}),
                );
            }
            root["self"] = own;
            root["regions"] = json!([regions[0].clone()]);
        }
        return root;
    }
    if variant == "paths-empty" {
        root["paths"] = json!([]);
        return root;
    }
    if variant == "paths" {
        // Show all four path states and both problem lines in the screenshots.
        let paths = json!([
            {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "state": "pending"},
            {"id": "p-2", "target": {"peer": "m-3"}, "via": ["m-1"], "state": "first_hop_only", "reason": "unsupported", "unreachable": "m-1"},
            {"id": "p-3", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-1", "m-3"], "state": "fallback", "reason": "hop_limit"},
            {"id": "p-4", "target": {"subnet": "203.0.113.0/24"}, "via": ["m-3"], "state": "active"}
        ]);
        add_paths(&mut root, paths);
        return root;
    }
    if matches!(variant, "bidirectional" | "bidirectional-empty") {
        let paths = json!([
            {"id": "p-1", "target": {"subnet": "192.0.2.0/24"}, "via": ["m-1"], "state": "active", "bidirectional": true},
            {"id": "p-2", "target": {"subnet": "198.51.100.0/24"}, "via": ["m-1"], "state": "fallback", "bidirectional": true,
             "reason": "bidirectional_unavailable", "unreachable": "m-1"}
        ]);
        add_paths(&mut root, paths);
        add_waypoint(&mut root, variant == "bidirectional");
        return root;
    }
    if let Some(own) = root.get_mut("self").and_then(Value::as_object_mut) {
        own.remove("regionSuggestion");
        let mut request = Map::new();
        request.insert("id".into(), json!("req-1"));
        request.insert("region".into(), json!("ap"));
        request.insert("state".into(), json!(variant));
        if variant == "pending" {
            own.insert("regionState".into(), json!("pending"));
        } else {
            request.insert(
                "rejectReason".into(),
                json!(client_strings::text(language, "mesh.demo.reject_reason")),
            );
        }
        own.insert("regionRequest".into(), Value::Object(request));
    }
    root
}

/// 演示模式只返回虚构的表单或空的已保存网络列表。
pub fn answer(command: &str) -> Value {
    match command {
        "mesh_network_form" => json!({
            "name": "office", "fieldEdits": true, "peers": "udp://192.0.2.10:11010",
            "address": "192.0.2.5/24", "listen": "11010", "standard": false, "autoAddress": true
        }),
        // The demo answers as the engine does: it lists `mesh_auto_address`, so a blank address is the automatic one and
        // the range field is shown, as the Windows tests find with the real service.
        "view.address_plan" => json!({"autoAddress": true}),
        _ => json!([]),
    }
}

/// 截图沿用编辑表单的预填和校验路径。
pub fn form_answer(command: &str, variant: Option<&str>) -> Value {
    if command == "view.mesh_managed" {
        if let Some(shown) = variant.and_then(managed_answer) {
            return shown;
        }
    }
    let mut result = answer(command);
    if command == "mesh_network_form" {
        match variant {
            Some("edit-hidden") => {
                result["listen"] = Value::Null;
                result["standard"] = json!(true);
            }
            Some("edit-error") => result["listen"] = json!("65536"),
            _ => {}
        }
    }
    result
}

/// Sets the custom paths and keeps their sample subnets selectable in the path editor.
fn add_paths(root: &mut Value, paths: Value) {
    for path in paths.as_array().into_iter().flatten() {
        if let Some(cidr) = path["target"]["subnet"].as_str() {
            let mut subnet = root["subnets"][0].clone();
            subnet["cidr"] = json!(cidr);
            root["subnets"].as_array_mut().unwrap().push(subnet);
            root["members"][1]["subnets"]
                .as_array_mut()
                .unwrap()
                .push(json!(cidr));
        }
    }
    root["paths"] = paths;
}

/// The setting 「作为双向途经点」 turned on with two grants (or none): the two members whose handshake verified a key (the keys
/// are made-up bytes).
fn add_waypoint(root: &mut Value, grants: bool) {
    const KEY_1: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    const KEY_2: &str = "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=";
    root["members"][0]["authenticatedStaticKey"] = json!(KEY_1);
    root["members"][1]["authenticatedStaticKey"] = json!(KEY_2);
    root["network"]["waypoint"] = json!({
        "enabled": true,
        "secure": true,
        "fullNode": true,
        "relay": true,
        "waypointRelay": true,
        "grants": if grants {
            json!([
                {"memberKey": KEY_1, "kind": "subnet", "target": "192.0.2.0/24"},
                {"memberKey": KEY_2, "kind": "peer", "target": "10.144.144.12"}
            ])
        } else {
            json!([])
        }
    });
}
