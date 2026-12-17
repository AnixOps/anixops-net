//! 编辑只替换表单中的字段。原配置及运行中的请求均不离开服务。
use super::*;
use client_view::{mesh_address, mesh_form};

pub(crate) const OWNER_CONFLICT: &str = "managed_owner_conflict";
const UNENCRYPTED: &str = "edit_unencrypted";
const WAYPOINT_STANDARD: &str = "edit_waypoint_standard";

fn unencrypted(entry: &SavedNetwork) -> bool {
    entry.config["network"]["cipher"] == "none"
}

fn managed(network: &Value) -> bool {
    network["deviceManaged"] == true || network["failure"]["code"] == OWNER_CONFLICT
}

/// Sets `canEdit`, `deviceManaged` and the refusal from the saved file; `savedHere` is set by the caller
/// (`view.mesh_mark_saved`).
pub(super) fn mark(network: &mut Value, saved: Option<&SavedNetwork>) {
    let managed = managed(network);
    let plain = saved.is_some_and(unencrypted);
    network["canEdit"] = json!(saved.is_some() && !managed && !plain);
    network["waypoint"] = super::bidirectional::summary(saved);
    if let Some(fields) = network.as_object_mut() {
        fields.remove("editRefusal");
    }
    if managed {
        network["deviceManaged"] = json!(true);
    } else if plain {
        network["security"] = json!("none");
        network["editRefusal"] = json!(UNENCRYPTED);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    pub network: String,
    #[serde(default, deserialize_with = "present")]
    peers: Option<String>,
    #[serde(default, deserialize_with = "present")]
    address: Option<String>,
    /// The network of an automatic address (`node.auto_network`); blank removes it.
    #[serde(default, deserialize_with = "present")]
    range: Option<String>,
    /// Whether the kernel takes a blank address, when a test says; else this build's answer ([`auto_address_accepted`]).
    #[serde(skip)]
    auto_address: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    standard: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    secret: Option<String>,
    #[serde(default, deserialize_with = "present")]
    listen: Option<String>,
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

fn standard(network: &Value) -> bool {
    !network["secure_mode"]
        .as_bool()
        .unwrap_or(network["kind"] != "legacy")
}

fn refused(code: &str) -> Value {
    json!({"ok": false, "error": {"code": code}})
}

// The outer option controls whether the field is shown. The inner option is the saved port.
fn listen_port(node: &Value) -> Option<Option<u16>> {
    if !LISTENS_BY_DEFAULT || node.get("role").is_some_and(|role| role != "full") {
        return None;
    }
    if !node.is_null() && !node.is_object() {
        return None;
    }
    let Some(listen) = node.get("listen") else {
        return Some(None);
    };
    let [first, second] = listen.as_array()?.as_slice() else {
        return None;
    };
    match (first["transport"].as_str()?, second["transport"].as_str()?) {
        ("tcp", "udp") | ("udp", "tcp") => (),
        _ => return None,
    }
    let port = listener_port(first)?;
    (port == listener_port(second)?).then_some(Some(port))
}

fn listener_port(listener: &Value) -> Option<u16> {
    let fields = listener.as_object()?;
    if fields.keys().any(|key| key != "transport" && key != "port") {
        return None;
    }
    match fields.get("port") {
        None | Some(Value::Null) => Some(mesh_only::DEFAULT_LISTEN_PORT),
        Some(port) => u16::try_from(port.as_u64()?).ok().filter(|port| *port != 0),
    }
}

fn update_listen(node: &mut Value, text: &str) -> Option<()> {
    let text = text.trim();
    if text.is_empty() {
        return Some(());
    }
    let port = mesh_form::port(text)?;
    match listen_port(node)? {
        Some(current) if current == port => (),
        Some(_) => {
            for listener in node["listen"].as_array_mut()? {
                listener["port"] = json!(port);
            }
        }
        None => {
            node["listen"] = json!([
                {"transport": "tcp", "port": port},
                {"transport": "udp", "port": port},
            ]);
        }
    }
    Some(())
}

fn target(status: &Value, name: &str, networks: &[SavedNetwork]) -> Result<usize, Value> {
    let shown = &status["network"];
    if shown["id"] != name {
        return Err(refused("not_found"));
    }
    if managed(shown) {
        return Err(refused(OWNER_CONFLICT));
    }
    if shown["savedHere"] != true {
        return Err(refused("not_allowed"));
    }
    let index = networks
        .iter()
        .position(|entry| entry.name == name && entry.config["network"]["name"] == name)
        .ok_or_else(|| refused("not_found"))?;
    if unencrypted(&networks[index]) {
        return Err(refused(UNENCRYPTED));
    }
    if shown["canEdit"] != true {
        return Err(refused("not_allowed"));
    }
    Ok(index)
}

pub(crate) fn form(dir: &Path, status: &Value, name: &str) -> Result<Value, String> {
    gate_for(ENABLED)?;
    let networks = load(dir)?;
    let index = match target(status, name, &networks) {
        Ok(index) => index,
        Err(answer) => return Ok(answer),
    };
    let config = &networks[index].config;
    let Some(peers) = mesh_form::peer_lines(&config["peers"]) else {
        return Ok(refused("config_rejected"));
    };
    let listen = listen_port(&config["node"])
        .map(|port| port.map(|port| port.to_string()).unwrap_or_default());
    Ok(json!({
        "name": name,
        "fieldEdits": true,
        "peers": peers,
        "address": config["node"]["address"].as_str().unwrap_or_default(),
        "range": config["node"]["auto_network"].as_str().unwrap_or_default(),
        // Whether a blank address is accepted (the form's `view.address_plan` takes it as `autoAddress`).
        "autoAddress": auto_address_accepted(),
        "standard": standard(&config["network"]),
        "listen": listen,
    }))
}

/// Whether the kernel can give this configuration an automatic address: the standard mode and none of the sections
/// its check refuses beside a blank address (an advertised subnet, the waypoint role, the external bridge, region
/// information and host groups). The kernel also takes `legacy` with `secure_mode`; this stays stricter.
fn auto_eligible(config: &Value) -> bool {
    let filled = |value: &Value| match value {
        Value::Null => false,
        Value::Array(list) => !list.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    };
    standard(&config["network"])
        && !filled(&config["subnets"]["advertise"])
        && config["node"]["waypoint_relay"] != true
        && !filled(&config["external_bridge"])
        && !filled(&config["region_info"])
        && !filled(&config["host_groups"])
}

/// Writes the address and range fields of an edit into `node`, as `mesh_address::plan` reads them. A blank address is
/// refused while the kernel does not take one (`address_missing`).
fn apply_plan(
    config: &mut Value,
    address: Option<String>,
    range: Option<String>,
    auto_address: bool,
) -> Option<()> {
    let node = &config["node"];
    let text = |value: Option<String>, key: &str| {
        value.unwrap_or_else(|| node[key].as_str().unwrap_or_default().to_owned())
    };
    // A fixed address replaces the saved range (the range only belongs to an automatic address); an edit that sends
    // both a fixed address and a range is still refused by the plan.
    let fixed = address
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    let range_given = range.is_some();
    let address = text(address, "address");
    let range = if fixed && !range_given {
        String::new()
    } else {
        text(range, "auto_network")
    };
    let plan = mesh_address::plan(
        &address,
        &range,
        Some(standard(&config["network"])),
        auto_address,
    )
    .ok()?;
    if !config["node"].is_object() {
        config["node"] = json!({});
    }
    let node = config["node"].as_object_mut()?;
    match plan.address {
        Some(address) => node.insert("address".into(), json!(address)),
        None => node.remove("address"),
    };
    match plan.range {
        Some(range) => node.insert("auto_network".into(), json!(range)),
        None => node.remove("auto_network"),
    };
    Some(())
}

impl Edit {
    fn merge(self, mut config: Value, auto_address: bool) -> Option<Value> {
        if !config["node"].is_object() && !config["node"].is_null() {
            return None;
        }
        if let Some(secret) = self.secret.filter(|secret| !secret.is_empty()) {
            config["network"]["secret"] = Value::String(secret);
        }
        if let Some(next) = self
            .standard
            .filter(|next| *next != standard(&config["network"]))
        {
            config["network"]["kind"] = json!(if next { "legacy" } else { "managed" });
            config["network"]["secure_mode"] = json!(!next);
        }
        let planned = self.address.is_some() || self.range.is_some();
        if planned {
            apply_plan(&mut config, self.address, self.range, auto_address)?;
        }
        // An automatic address needs the standard mode, no advertised subnet and no waypoint role: the kernel
        // refuses the whole configuration otherwise.
        let automatic = config["node"]["address"]
            .as_str()
            .is_none_or(|address| address.trim().is_empty());
        if automatic && (planned || self.standard.is_some()) && !auto_eligible(&config) {
            return None;
        }
        if let Some(listen) = self.listen {
            update_listen(&mut config["node"], &listen)?;
        }
        if let Some(peers) = self.peers {
            let peers = mesh_form::peers(&peers)?;
            // 预填会补全默认协议和端口，不应仅因这些默认值重写原记录。
            if mesh_form::peer_lines(&config["peers"]) != mesh_form::peer_lines(&peers) {
                config["peers"] = peers;
            }
        }
        // 校验合并后的完整配置，未经校验的配置不会写入磁盘。
        if validate(&config).ok()? != self.network {
            return None;
        }
        Some(config)
    }
}

pub(crate) fn save(
    dir: &Path,
    status: &Value,
    edit: Edit,
    mut request: impl FnMut(Value) -> Option<Value>,
) -> Result<Value, String> {
    gate_for(ENABLED)?;
    let mut networks = load(dir)?;
    let index = match target(status, &edit.network, &networks) {
        Ok(index) => index,
        Err(answer) => return Ok(answer),
    };
    let auto_address = edit.auto_address.unwrap_or_else(auto_address_accepted);
    let entry = &mut networks[index];
    // 途经点开启时网络必须留在安全模式；先关闭途经点才能切到旧模式。
    if edit.standard == Some(true)
        && !standard(&entry.config["network"])
        && super::bidirectional::waypoint_enabled(&entry.config)
    {
        return Ok(refused(WAYPOINT_STANDARD));
    }
    let keep_secret = edit.secret.as_deref().unwrap_or_default().is_empty();
    let Some(config) = edit.merge(entry.config.clone(), auto_address) else {
        return Ok(refused("invalid_argument"));
    };
    // 输入新密钥时不通过应答透露它是否与原值相同。
    if keep_secret && config == entry.config {
        return Ok(json!({"ok": true, "unchanged": true}));
    }
    let config = with_private_key(config, None)?;
    let config = with_instance_id(config, &instance_id(dir)?);
    let previous = std::mem::replace(&mut entry.config, config);
    // 旧版引擎不报告 engineRunning；只有确认引擎在运行时才由引擎自己核对，否则先在本地核对。
    if status["network"]["engineRunning"] != true {
        let mut candidate = entry.clone();
        candidate.joined = true;
        let Some(profile) = only_profile(&outbounds(&[candidate])) else {
            return Ok(refused("config_rejected"));
        };
        if check_envelope(&profile.to_string(), std::convert::identity).is_err() {
            return Ok(refused("config_rejected"));
        }
    }
    let save = |config: &Value| json!({"cmd": "mesh_save_network", "config": config});
    // 已存在的网络由引擎保留加入状态。没有运行实例时只更新本机记录。
    let applied = request(save(&entry.config));
    if let Some(answer) = applied.as_ref().filter(|answer| !took_effect(answer)) {
        let code = answer["error"]["code"]
            .as_str()
            .unwrap_or("config_rejected");
        return Ok(refused(code));
    }
    if store(dir, &networks).is_err() {
        if applied.is_some() && !request(save(&previous)).as_ref().is_some_and(took_effect) {
            return Ok(refused("edit_restore_failed"));
        }
        return Ok(refused("edit_not_saved"));
    }
    Ok(json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Edit {
        Edit {
            network: "orchard".into(),
            address: Some("192.0.2.6/24".into()),
            peers: Some("udp://[2001:db8::1]:443".into()),
            standard: Some(true),
            secret: None,
            listen: None,
            range: None,
            auto_address: None,
        }
    }

    fn setup(case: &str) -> (PathBuf, Value, Value) {
        let dir = std::env::temp_dir().join(format!("mesh-edit-{case}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let config = json!({
            "config_version": 1,
            "network": {"name": "orchard", "secret": instance_id(&dir).unwrap(),
                        "kind": "managed", "secure_mode": true},
            "node": {"address": "192.0.2.5/24", "listen": [], "relay": false},
            "peers": [{"server": "198.51.100.1"}],
            "routing": {"policy": "hops"},
        });
        save_network(&dir, config, |_| None).unwrap();
        let original = load(&dir).unwrap().remove(0).config;
        let mut status = json!({"network": {"id": "orchard", "kind": "managed"}});
        mark_saved(&dir, &mut status);
        (dir, status, original)
    }

    #[test]
    fn edit_sends_one_replacement_and_keeps_identity_and_other_settings() {
        let (dir, status, original) = setup("joined");
        let prefill = form(&dir, &status, "orchard").unwrap();
        assert_eq!(
            prefill,
            json!({"name": "orchard", "fieldEdits": true, "address": "192.0.2.5/24", "range": "",
                   "autoAddress": auto_address_accepted(), "peers": "tcp://198.51.100.1:11010", "standard": false, "listen": null})
        );
        let mut sent = Vec::new();
        let answer = save(&dir, &status, draft(), |request| {
            sent.push(request);
            Some(json!({"ok": true}))
        })
        .unwrap();
        assert_eq!(answer, json!({"ok": true}));
        let saved = load(&dir).unwrap();
        assert_eq!(saved.len(), 1);
        assert!(saved[0].joined);
        let config = &saved[0].config;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["cmd"], "mesh_save_network");
        assert!(sent[0]["config"] == *config);
        assert_eq!(config["peers"][0]["server"], "2001:db8::1");
        assert_eq!(config["node"]["address"], "192.0.2.6/24");
        assert_eq!(config["network"]["kind"], "legacy");
        for field in [
            "/network/secret",
            "/node/private_key",
            "/node/instance_id",
            "/node/listen",
            "/node/relay",
            "/routing",
        ] {
            assert!(config.pointer(field) == original.pointer(field));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_blank_address_makes_the_address_automatic_and_a_range_is_kept_with_it() {
        let (dir, mut status, _) = setup("auto");
        // A running engine checks the configuration itself; the kernel is taken to accept a blank address here.
        status["network"]["engineRunning"] = json!(true);
        // The forward-secrecy network of the fixture is refused an automatic address.
        let mut blank = draft();
        blank.standard = None;
        blank.address = Some("  ".into());
        blank.auto_address = Some(true);
        let refused = save(&dir, &status, blank, |_| panic!("unexpected request")).unwrap();
        assert_eq!(refused["error"]["code"], "invalid_argument");
        // The standard mode takes it: no `node.address`, the range beside it.
        let mut auto = draft();
        auto.address = Some(String::new());
        auto.range = Some(" 10.9.0.0/24 ".into());
        auto.auto_address = Some(true);
        let answer = save(&dir, &status, auto, |_| Some(json!({"ok": true}))).unwrap();
        assert_eq!(answer["ok"], true);
        let config = load(&dir).unwrap().remove(0).config;
        assert!(config["node"].get("address").is_none());
        assert_eq!(config["node"]["auto_network"], "10.9.0.0/24");
        let prefill = form(&dir, &status, "orchard").unwrap();
        assert_eq!(
            (prefill["address"].as_str(), prefill["range"].as_str()),
            (Some(""), Some("10.9.0.0/24"))
        );
        // A fixed address again drops the range.
        let fixed: Edit =
            serde_json::from_value(json!({"network": "orchard", "address": "192.0.2.9/24"}))
                .unwrap();
        assert_eq!(save(&dir, &status, fixed, |_| None).unwrap()["ok"], true);
        let config = load(&dir).unwrap().remove(0).config;
        assert_eq!(config["node"]["address"], "192.0.2.9/24");
        assert!(config["node"].get("auto_network").is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn automatic_address_negatives_leave_the_file_intact() {
        let (dir, status, original) = setup("auto-negative");
        let edit = |fields: Value| -> Edit {
            let mut fields = fields;
            fields["network"] = json!("orchard");
            fields["standard"] = json!(true);
            let mut edit: Edit = serde_json::from_value(fields).unwrap();
            // The kernel is taken to accept a blank address here: the reasons are the others.
            edit.auto_address = Some(true);
            edit
        };
        for fields in [
            json!({"address": "", "range": "192.0.2.1/24"}),
            json!({"address": "", "range": "198.51.100.0/24"}),
            json!({"address": "192.0.2.5/24", "range": "192.0.2.0/24"}),
            json!({"address": "192.0.2.5/31"}),
        ] {
            let result = save(&dir, &status, edit(fields), |_| {
                panic!("unexpected request")
            })
            .unwrap();
            assert_eq!(result["error"]["code"], "invalid_argument");
        }
        // Advertising a subnet or relaying for waypoints needs a fixed address.
        for field in ["subnets", "node"] {
            let mut networks = load(&dir).unwrap();
            networks[0].config["network"]["kind"] = json!("legacy");
            networks[0].config["network"]["secure_mode"] = json!(false);
            match field {
                "subnets" => networks[0].config["subnets"] = json!({"advertise": ["192.0.2.0/25"]}),
                _ => networks[0].config["node"]["waypoint_relay"] = json!(true),
            }
            store(&dir, &networks).unwrap();
            let blank = edit(json!({"address": ""}));
            let result = save(&dir, &status, blank, |_| panic!("unexpected request")).unwrap();
            assert_eq!(result["error"]["code"], "invalid_argument");
            store(
                &dir,
                &[SavedNetwork {
                    name: "orchard".into(),
                    joined: true,
                    config: original.clone(),
                }],
            )
            .unwrap();
        }
        assert!(load(&dir).unwrap()[0].config == original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_blank_address_is_refused_while_the_kernel_does_not_take_one() {
        let (dir, status, original) = setup("auto-off");
        let blank = |address: &str, range: Option<&str>| {
            let mut fields = json!({"network": "orchard", "standard": true, "address": address});
            if let Some(range) = range {
                fields["range"] = json!(range);
            }
            let mut edit = serde_json::from_value::<Edit>(fields).unwrap();
            edit.auto_address = Some(false);
            edit
        };
        for edit in [
            blank("", None),
            blank("  ", Some("10.9.0.0/24")),
            blank("", Some("")),
        ] {
            let result = save(&dir, &status, edit, |_| panic!("unexpected request")).unwrap();
            assert_eq!(result["error"]["code"], "invalid_argument");
        }
        assert!(load(&dir).unwrap()[0].config == original);
        // A fixed address is saved as before.
        let fixed = blank("192.0.2.9/24", None);
        assert_eq!(save(&dir, &status, fixed, |_| None).unwrap()["ok"], true);
        assert_eq!(
            load(&dir).unwrap()[0].config["node"]["address"],
            "192.0.2.9/24"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn with_nothing_said_a_blank_address_follows_the_engines_capability() {
        let (dir, mut status, _) = setup("auto-default");
        // A running engine checks the configuration itself, so only this client's own rule is under test.
        status["network"]["engineRunning"] = json!(true);
        let mut asked = draft();
        asked.address = Some(String::new());
        asked.auto_address = None;
        let result = save(&dir, &status, asked, |_| Some(json!({"ok": true}))).unwrap();
        assert_eq!(result["ok"] == json!(true), auto_address_accepted());
        if !auto_address_accepted() {
            assert_eq!(result["error"]["code"], "invalid_argument");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_automatic_address_is_refused_beside_the_sections_the_kernel_refuses() {
        let legacy = || json!({"network": {"kind": "legacy", "secure_mode": false}, "node": {}});
        assert!(auto_eligible(&legacy()));
        for (key, value) in [
            ("external_bridge", json!({"interface": "eth0"})),
            ("region_info", json!({"directory": []})),
            ("host_groups", json!([{"name": "g"}])),
            ("subnets", json!({"advertise": ["192.0.2.0/25"]})),
        ] {
            let mut config = legacy();
            config[key] = value;
            assert!(!auto_eligible(&config), "{key}");
        }
        // Empty sections and nulls do not count.
        let mut config = legacy();
        config["external_bridge"] = json!(null);
        config["host_groups"] = json!([]);
        config["region_info"] = json!({});
        assert!(auto_eligible(&config));
    }

    #[test]
    fn new_secret_replaces_only_the_shared_value_and_does_not_join() {
        let (dir, mut status, original) = setup("left");
        status["network"]["engineRunning"] = json!(false);
        set_joined(&dir, "orchard", false, |_| None).unwrap();
        let mut edit = draft();
        let replacement = format!("sample-{}", std::process::id());
        edit.secret = Some(replacement.clone());
        assert_eq!(save(&dir, &status, edit, |_| None).unwrap()["ok"], true);
        let saved = load(&dir).unwrap();
        assert!(!saved[0].joined);
        let config = &saved[0].config;
        assert!(config["network"]["secret"] == replacement);
        assert!(config["node"]["private_key"] == original["node"]["private_key"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn listener_field_prefills_and_updates_the_common_port() {
        let (dir, status, _) = setup("listen");
        let mut networks = load(&dir).unwrap();
        networks[0].config["node"]["listen"] = json!([
            {"transport": "udp"}, {"transport": "tcp", "port": 11010}
        ]);
        store(&dir, &networks).unwrap();

        assert_eq!(form(&dir, &status, "orchard").unwrap()["listen"], "11010");
        let mut edit = draft();
        edit.listen = Some("65535".into());
        let expected = json!([
            {"transport": "udp", "port": 65535}, {"transport": "tcp", "port": 65535}
        ]);
        let result = save(&dir, &status, edit, |request| {
            assert_eq!(request["config"]["node"]["listen"], expected);
            Some(json!({"ok": true}))
        });
        assert_eq!(result.unwrap()["ok"], true);
        assert_eq!(load(&dir).unwrap()[0].config["node"]["listen"], expected);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn listener_edit_validates_input_and_preserves_hidden_settings() {
        let mut node = json!({"relay": false});
        assert_eq!(listen_port(&node), Some(None));
        for invalid in ["0", "65536", "+1", "1 0"] {
            assert_eq!(update_listen(&mut node, invalid), None);
        }
        assert!(node.get("listen").is_none());
        assert_eq!(update_listen(&mut node, "1"), Some(()));
        assert_eq!(listen_port(&node), Some(Some(1)));
        assert_eq!(node["relay"], false);

        for mut node in [
            json!({"role": "access"}),
            json!({"listen": []}),
            json!({"listen": [{"transport": "tcp", "port": 443}]}),
            json!({"listen": [{"transport": "tcp", "port": 443}, {"transport": "udp", "port": 444}]}),
            json!({"listen": [{"transport": "tcp", "bind": "192.0.2.1"}, {"transport": "udp"}]}),
        ] {
            let original = node.clone();
            assert_eq!(listen_port(&node), None);
            assert_eq!(update_listen(&mut node, ""), Some(()));
            assert_eq!(update_listen(&mut node, "443"), None);
            assert_eq!(node, original);
        }
    }

    #[test]
    fn editing_an_address_preserves_another_clients_new_port() {
        let (dir, status, _) = setup("concurrent-port");
        let mut networks = load(&dir).unwrap();
        let node = &mut networks[0].config["node"];
        node["listen"] = json!([
            {"transport": "udp", "port": 11010}, {"transport": "tcp", "port": 11010}
        ]);
        store(&dir, &networks).unwrap();
        let initial = form(&dir, &status, "orchard").unwrap();
        let mut current = initial.clone();
        current["address"] = json!("192.0.2.6/24");
        let review = mesh_form::review(&json!({"initial":initial,"current":current}));
        assert!(review["listen"].is_null());
        assert_eq!(review["fields"], json!(["address"]));
        let edit: Edit = serde_json::from_value(json!({
            "network":"orchard","address":current["address"]
        }))
        .unwrap();
        for listener in networks[0].config["node"]["listen"].as_array_mut().unwrap() {
            listener["port"] = json!(11011);
        }
        store(&dir, &networks).unwrap();
        let expected = &networks[0].config["node"]["listen"];
        let result = save(&dir, &status, edit, |request| {
            assert_eq!(&request["config"]["node"]["listen"], expected);
            Some(json!({"ok": true}))
        });
        assert_eq!(result.unwrap()["ok"], true);
        let saved = load(&dir).unwrap();
        assert_eq!(&saved[0].config["node"]["listen"], expected);
        assert_eq!(saved[0].config["node"]["address"], current["address"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn editing_an_address_merges_with_another_clients_changes() {
        let (dir, status, _) = setup("concurrent-fields");
        let mut networks = load(&dir).unwrap();
        let edit = serde_json::from_value(json!({
            "network": "orchard", "address": "192.0.2.6/24"
        }))
        .unwrap();
        let peers_only = serde_json::from_value(json!({
            "network": "orchard", "peers": "udp://[2001:db8::2]:443"
        }))
        .unwrap();
        let latest = &mut networks[0].config;
        latest["node"]["address"] = json!("192.0.2.7/24");
        latest["node"]["listen"] = json!([
            {"transport": "udp", "port": 11011}, {"transport": "tcp", "port": 11011}
        ]);
        latest["peers"] = json!([{"server": "192.0.2.2"}]);
        latest["network"]["kind"] = json!("legacy");
        latest["network"]["secure_mode"] = json!(false);
        latest["network"]["secret"] = json!(format!("sample-{}", std::process::id()));
        store(&dir, &networks).unwrap();
        let mut expected = networks[0].config.clone();
        expected["node"]["address"] = json!("192.0.2.6/24");
        let result = save(&dir, &status, edit, |request| {
            assert!(request["config"] == expected);
            Some(json!({"ok": true}))
        });
        assert_eq!(result.unwrap()["ok"], true);
        assert!(load(&dir).unwrap()[0].config == expected);

        // 另一份提前打开的表单只改对端，不能撤回刚保存的地址。
        expected["peers"] = json!([{"transport":"udp","server":"2001:db8::2","port":443}]);
        let result = save(&dir, &status, peers_only, |request| {
            assert!(request["config"] == expected);
            Some(json!({"ok":true}))
        });
        assert_eq!(result.unwrap()["ok"], true);
        assert!(load(&dir).unwrap()[0].config == expected);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn merged_config_is_validated_before_anything_is_written_even_without_an_engine() {
        let (dir, status, original) = setup("unchecked");
        // 旧版引擎：状态没有 engineRunning，请求也没有应答。
        assert!(status["network"]["engineRunning"].is_null());
        let mut broken = original.clone();
        broken["network"]["secret"] = json!("");
        assert!(draft().merge(broken, false).is_none());
        let mut old = original.clone();
        old["config_version"] = json!(2);
        assert!(draft().merge(old, false).is_none());
        assert!(draft().merge(original.clone(), false).is_some());
        let mut networks = load(&dir).unwrap();
        networks[0].config["config_version"] = json!(2);
        store(&dir, &networks).unwrap();
        let stored = load(&dir).unwrap()[0].config.clone();
        let result = save(&dir, &status, draft(), |_| None).unwrap();
        assert_eq!(result, refused("invalid_argument"));
        assert!(load(&dir).unwrap()[0].config == stored);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn partial_edit_fields_require_their_declared_types() {
        for field in ["peers", "address", "standard", "listen", "secret"] {
            for invalid in [Value::Null, json!([])] {
                let mut input = json!({"network": "orchard"});
                input[field] = invalid;
                assert!(serde_json::from_value::<Edit>(input).is_err(), "{field}");
            }
        }
        for invalid in [
            json!({}),
            json!({"network": null}),
            json!({"network": "orchard", "extra": ""}),
        ] {
            assert!(serde_json::from_value::<Edit>(invalid).is_err());
        }
        assert!(serde_json::from_value::<Edit>(json!({"network": "orchard"})).is_ok());
    }

    #[test]
    fn clearing_the_port_alone_does_not_replace_or_reconnect() {
        let (dir, status, _) = setup("unchanged");
        let mut networks = load(&dir).unwrap();
        networks[0].config["node"]["listen"] = json!([
            {"transport": "udp", "port": 11011}, {"transport": "tcp", "port": 11011}
        ]);
        store(&dir, &networks).unwrap();
        for args in [
            json!({"network": "orchard", "listen": "", "secret": ""}),
            json!({"network":"orchard", "address":"192.0.2.5/24", "standard":false,
                   "peers":"tcp://198.51.100.1:11010", "secret":""}),
        ] {
            let edit = serde_json::from_value(args).unwrap();
            let answer = save(&dir, &status, edit, |_| panic!("unexpected replacement")).unwrap();
            assert_eq!(answer, json!({"ok": true, "unchanged": true}));
        }
        assert!(load(&dir).unwrap()[0].config == networks[0].config);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn managed_stale_invalid_and_refused_edits_leave_the_file_intact() {
        let (dir, status, original) = setup("refusal");
        let mut managed = status.clone();
        managed["network"]["deviceManaged"] = json!(true);
        mark_saved(&dir, &mut managed);
        assert_eq!(managed["network"]["canEdit"], false);
        assert_eq!(form(&dir, &managed, "orchard").unwrap()["ok"], false);
        let mut invalid = draft();
        invalid.peers = Some(String::new());
        let mut stale = draft();
        stale.network = "missing".into();
        for (shown, edit) in [(&managed, draft()), (&status, invalid), (&status, stale)] {
            let result = save(&dir, shown, edit, |_| panic!("unexpected request")).unwrap();
            assert_eq!(result["ok"], false);
        }
        let result = save(&dir, &status, draft(), |_| Some(refused("not_allowed"))).unwrap();
        assert_eq!(result, refused("not_allowed"));
        assert!(load(&dir).unwrap()[0].config == original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_write_restores_the_live_network_or_reports_a_failed_restore() {
        for restore in [true, false] {
            let (dir, status, original) = setup("rollback");
            let mut calls = 0;
            let result = save(&dir, &status, draft(), |request| {
                calls += 1;
                if calls == 1 {
                    fs::remove_file(path(&dir)).unwrap();
                    fs::create_dir(path(&dir)).unwrap();
                    return Some(json!({"ok": true}));
                }
                assert!(request["config"] == original);
                Some(json!({"ok": restore}))
            })
            .unwrap();
            assert_eq!(calls, 2);
            let code = if restore {
                "edit_not_saved"
            } else {
                "edit_restore_failed"
            };
            assert_eq!(result, refused(code));
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn switching_to_standard_mode_is_refused_while_the_waypoint_is_enabled() {
        let (dir, status, _) = setup("waypoint-standard");
        let mut networks = load(&dir).unwrap();
        networks[0].config["node"]["bidirectional_waypoint"] =
            json!({"enabled": true, "grants": []});
        store(&dir, &networks).unwrap();
        let before = load(&dir).unwrap().remove(0).config;
        let mut calls = 0;
        let answer = save(&dir, &status, draft(), |_| {
            calls += 1;
            Some(json!({"ok": true}))
        })
        .unwrap();
        assert_eq!(answer, refused("edit_waypoint_standard"));
        assert_eq!(calls, 0, "nothing is sent to the engine");
        let after = load(&dir).unwrap().remove(0).config;
        assert!(after == before, "nothing is saved");
        // With the waypoint off the same edit goes through.
        let mut networks = load(&dir).unwrap();
        networks[0].config["node"]["bidirectional_waypoint"] =
            json!({"enabled": false, "grants": []});
        store(&dir, &networks).unwrap();
        let answer = save(&dir, &status, draft(), |_| Some(json!({"ok": true}))).unwrap();
        assert_eq!(answer, json!({"ok": true}));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn managed_owner_refusal_blocks_edit_even_without_an_address() {
        let (dir, _, _) = setup("owner-conflict");
        let mut networks = load(&dir).unwrap();
        networks[0].config["node"]
            .as_object_mut()
            .unwrap()
            .remove("address");
        store(&dir, &networks).unwrap();

        let answer = refused("managed_owner_conflict");
        let code = refusal_code(&answer);
        assert_eq!(code.as_deref(), Some("managed_owner_conflict"));
        for mut status in [
            json!({}),
            json!({"network": {"id": "orchard", "state": "joining"}}),
        ] {
            mark_saved(&dir, &mut status);
            let mut refusals = Refused::new();
            refusals.insert("orchard".into(), code.clone().unwrap());
            with_refusals(&mut status, &networks, &mut refusals);
            assert_eq!(status["network"]["id"], "orchard");
            assert_eq!(status["network"]["state"], "failed");
            assert_eq!(
                status["network"]["failure"]["code"],
                "managed_owner_conflict"
            );
            assert_eq!(status["network"]["deviceManaged"], true);
            assert_eq!(status["network"]["canEdit"], false);
            assert_eq!(form(&dir, &status, "orchard").unwrap(), answer);
            assert_eq!(
                save(&dir, &status, draft(), |_| panic!("unexpected request")).unwrap(),
                answer
            );
        }
        assert!(load(&dir).unwrap()[0].config == networks[0].config);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn running_managed_namesake_does_not_clear_the_conflict() {
        let (dir, _, _) = setup("namesake");
        let networks = load(&dir).unwrap();
        let mut refused = Refused::from([("orchard".into(), OWNER_CONFLICT.into())]);
        for managed in [true, false] {
            let mut status = json!({"network": {
                "id": "orchard", "state": "joined", "deviceManaged": managed
            }});
            mark_saved(&dir, &mut status);
            with_refusals(&mut status, &networks, &mut refused);
            assert_eq!(status["network"]["canEdit"], !managed);
            assert_eq!(refused.contains_key("orchard"), managed);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unencrypted_profile_cannot_be_edited_in_either_mode() {
        let (dir, status, _) = setup("unencrypted");
        let mut networks = load(&dir).unwrap();
        networks[0].config["network"]["kind"] = json!("legacy");
        networks[0].config["network"]["secure_mode"] = json!(false);
        networks[0].config["network"]["cipher"] = json!("none");
        store(&dir, &networks).unwrap();

        let answer = refused("edit_unencrypted");
        assert_eq!(form(&dir, &status, "orchard").unwrap(), answer);
        let mut fresh = status.clone();
        mark_saved(&dir, &mut fresh);
        assert_eq!(fresh["network"]["canEdit"], false);
        assert_eq!(fresh["network"]["security"], "none");
        assert_eq!(fresh["network"]["editRefusal"], "edit_unencrypted");
        assert_eq!(form(&dir, &fresh, "orchard").unwrap(), answer);
        for standard in [true, false] {
            let mut edit = draft();
            edit.standard = Some(standard);
            assert_eq!(
                save(&dir, &status, edit, |_| panic!("unexpected request")).unwrap(),
                answer
            );
        }
        assert!(load(&dir).unwrap()[0].config == networks[0].config);
        fs::remove_dir_all(dir).unwrap();
    }
}
