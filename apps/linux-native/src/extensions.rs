//! The extensions page without GTK: how the core's answers are read, the arguments of its commands, the steps
//! still to do before HTTPS requests show up, and the sentences of the page. The Windows window does the same
//! (`apps/windows-native/src/AnixOps.Net.Presentation/Extensions.cs`); the plugins, the decryption list, the
//! mappings, the redirects and the phone capture's credentials are all the core's (`client-core`), this only
//! reads what it says.

use serde_json::{json, Map, Value};

pub const SNAPSHOT: &str = "runtime_snapshot";
pub const ROOT_STATUS: &str = "mitm_root_status";
pub const ROOT_TRUST: &str = "open_mitm_root";
pub const ROOT_REMOVE: &str = "remove_mitm_root_trust";
pub const ROOT_FINGERPRINT: &str = "mitm_root_fingerprint";
pub const ROOT_IMPORT: &str = "import_mitm_root";
pub const ENABLE: &str = "enable_https_mitm";
pub const DISABLE: &str = "disable_https_mitm";
pub const DOMAINS: &str = "list_decrypt_domains";
pub const ADD_DOMAIN: &str = "add_decrypt_host";
pub const EDIT_DOMAIN: &str = "edit_decrypt_host";
pub const DOMAIN_ENABLED: &str = "set_decrypt_host_enabled";
pub const REMOVE_DOMAIN: &str = "remove_decrypt_host";
pub const RESULTS: &str = "mitm_hosts";
pub const CLEAR_RESULTS: &str = "clear_mitm_hosts";
pub const PLUGINS: &str = "list_mitm_plugins";
pub const PLUGIN_DETAILS: &str = "mitm_plugin_details";
pub const IMPORT_URL: &str = "import_mitm_plugin";
pub const IMPORT_TEXT: &str = "import_mitm_plugin_text";
pub const PLUGIN_ENABLED: &str = "set_mitm_plugin_enabled";
pub const REMOVE_PLUGIN: &str = "remove_mitm_plugin";
pub const MAPPINGS: &str = "list_debug_mappings";
pub const SAVE_MAPPING: &str = "save_debug_mapping";
pub const REMOVE_MAPPING: &str = "remove_debug_mapping";
pub const REDIRECTS: &str = "traffic_redirects";
pub const ADD_REDIRECT: &str = "add_traffic_redirect";
pub const SAVE_REDIRECTS: &str = "save_traffic_redirects";
pub const PLUGIN_REDIRECTS: &str = "plugin_redirects";
pub const AUTH: &str = "lan_share_auth";
pub const REGENERATE_AUTH: &str = "regenerate_lan_share_auth";
pub const AUTH_REQUIRED: &str = "set_lan_share_auth_required";
pub const SHARE: &str = "lan_share";
pub const START_SHARE: &str = "start_lan_share";
pub const STOP_SHARE: &str = "stop_lan_share";
pub const QR: &str = "phone_qr_code";
pub const CONTROL: &str = "runtime_control";

/// A list shows this many rows before the rest is folded away.
pub const LIST_LIMIT: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub level: String,
    pub hostnames: Vec<String>,
    pub redirect_count: u64,
    pub redirects_approved: bool,
}

/// One redirect a plugin asks for; `rule` is given back to approve it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedirectLine {
    pub rule: String,
    pub matching: String,
    pub to: String,
}

/// One approved redirect of an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRedirect {
    pub plugin: String,
    pub matching: String,
    pub to: String,
    pub over_limit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PluginDetails {
    pub redirects: Vec<RedirectLine>,
    pub redirects_approved: bool,
    pub supported: u64,
    pub partial: u64,
    pub unsupported: u64,
    pub deferred: u64,
    pub scripts: Vec<String>,
    pub report: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Domain {
    pub pattern: String,
    pub exclude: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostResult {
    pub host: String,
    pub decrypted: u64,
    pub failed: u64,
    pub last_failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// `local` or `remote`.
    pub kind: String,
    /// `url`, `prefix` or `regex`.
    pub matching: String,
    pub pattern: String,
    pub status: u16,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Mapping {
    /// An entry for the editor of a new mapping of this kind.
    pub fn new(kind: &str) -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            kind: kind.to_owned(),
            matching: "url".to_owned(),
            pattern: "https://".to_owned(),
            status: 200,
            target: if kind == "remote" {
                "https://".to_owned()
            } else {
                String::new()
            },
            headers: Vec::new(),
            body: String::new(),
        }
    }

    /// What the list calls it: the name, or the address when it has none.
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            &self.pattern
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redirect {
    pub id: String,
    pub matching: String,
    pub target: String,
    pub enabled: bool,
    /// The editor's fields, when the editor made the entry.
    pub draft: Option<RedirectDraft>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedirectDraft {
    pub source: String,
    pub ports: String,
    /// `any`, `tcp` or `udp`.
    pub network: String,
}

impl Redirect {
    pub fn title(&self) -> String {
        match &self.draft {
            Some(draft) => format!("{} → {}", draft.source, self.target),
            None => format!("{} → {}", self.matching, self.target),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Root {
    pub generated: bool,
    pub trusted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanAuth {
    pub required: bool,
    pub username: String,
    pub password: String,
}

// ---- reading

fn text(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn flag(value: &Value, name: &str, fallback: bool) -> bool {
    value.get(name).and_then(Value::as_bool).unwrap_or(fallback)
}

fn number(value: &Value, name: &str) -> u64 {
    value.get(name).and_then(Value::as_u64).unwrap_or_default()
}

fn strings(value: &Value, name: &str) -> Vec<String> {
    value
        .get(name)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn items<'a>(answer: &'a Value, name: Option<&str>) -> &'a [Value] {
    let list = match name {
        Some(name) => answer.get(name).unwrap_or(answer),
        None => answer,
    };
    list.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Whether the core says HTTPS decryption is on.
pub fn decrypting(snapshot: &Value) -> bool {
    flag(snapshot, "httpsDecryptionEnabled", false)
}

/// Whether the core says the client is connected.
pub fn connected(snapshot: &Value) -> bool {
    snapshot.get("connection").and_then(Value::as_str) == Some("Connected")
}

pub fn read_root(answer: &Value) -> Root {
    Root {
        generated: flag(answer, "generated", false),
        trusted: flag(answer, "trusted", false),
    }
}

pub fn read_fingerprint(answer: &Value) -> Option<String> {
    answer
        .as_str()
        .filter(|print| !print.trim().is_empty())
        .map(str::to_owned)
}

pub fn read_plugins(answer: &Value) -> Vec<Plugin> {
    items(answer, None)
        .iter()
        .map(|item| Plugin {
            id: text(item, "id"),
            name: text(item, "name"),
            enabled: flag(item, "enabled", false),
            level: text(item, "level"),
            hostnames: strings(item, "hostnames"),
            redirect_count: number(item, "redirectCount"),
            redirects_approved: flag(item, "redirectsApproved", false),
        })
        .collect()
}

pub fn read_plugin_redirects(answer: &Value) -> Vec<PluginRedirect> {
    items(answer, None)
        .iter()
        .map(|item| PluginRedirect {
            plugin: text(item, "plugin"),
            matching: text(item, "match"),
            to: text(item, "to"),
            over_limit: flag(item, "overLimit", false),
        })
        .collect()
}

pub fn read_plugin_details(answer: &Value) -> PluginDetails {
    PluginDetails {
        redirects: items(answer, Some("redirects"))
            .iter()
            .map(|item| RedirectLine {
                rule: text(item, "rule"),
                matching: text(item, "match"),
                to: text(item, "to"),
            })
            .collect(),
        redirects_approved: flag(answer, "redirectsApproved", false),
        supported: number(answer, "supportedLines"),
        partial: number(answer, "partialLines"),
        unsupported: number(answer, "unsupportedLines"),
        deferred: number(answer, "deferredLines"),
        scripts: strings(answer, "scripts"),
        report: text(answer, "report"),
    }
}

pub fn read_domains(answer: &Value) -> Vec<Domain> {
    items(answer, None)
        .iter()
        .map(|item| Domain {
            pattern: text(item, "pattern"),
            exclude: flag(item, "exclude", false),
            enabled: flag(item, "enabled", true),
        })
        .collect()
}

pub fn read_results(answer: &Value) -> Vec<HostResult> {
    items(answer, Some("hosts"))
        .iter()
        .map(|item| HostResult {
            host: text(item, "host"),
            decrypted: number(item, "decrypted"),
            failed: number(item, "failed"),
            last_failure: item
                .get("lastFailure")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
        .collect()
}

pub fn read_mappings(answer: &Value) -> Vec<Mapping> {
    items(answer, Some("entries"))
        .iter()
        .map(|item| Mapping {
            id: text(item, "id"),
            name: text(item, "name"),
            enabled: flag(item, "enabled", true),
            kind: text(item, "kind"),
            matching: text(item, "match"),
            pattern: text(item, "pattern"),
            status: match number(item, "status") {
                0 => 200,
                status => u16::try_from(status).unwrap_or(200),
            },
            target: text(item, "target"),
            headers: items(item, Some("headers"))
                .iter()
                .map(|header| (text(header, "name"), text(header, "value")))
                .collect(),
            body: decode_base64(&text(item, "body")).unwrap_or_default(),
        })
        .collect()
}

pub fn read_redirects(answer: &Value) -> Vec<Redirect> {
    items(answer, None)
        .iter()
        .map(|item| Redirect {
            id: text(item, "id"),
            matching: text(item, "match"),
            target: text(item, "target"),
            enabled: flag(item, "enabled", true),
            draft: item
                .get("draft")
                .filter(|draft| draft.is_object())
                .map(|draft| RedirectDraft {
                    source: text(draft, "source"),
                    ports: text(draft, "ports"),
                    network: match text(draft, "network").as_str() {
                        "tcp" => "tcp".to_owned(),
                        "udp" => "udp".to_owned(),
                        _ => "any".to_owned(),
                    },
                }),
        })
        .collect()
}

pub fn read_auth(answer: &Value) -> LanAuth {
    LanAuth {
        required: flag(answer, "required", true),
        username: text(answer, "username"),
        password: text(answer, "password"),
    }
}

/// Whether capture is on (the engine's `capture` answer).
pub fn capture_on(answer: &Value) -> bool {
    flag(answer, "enabled", false)
}

/// The phone capture share (`lan_share`): the person's switch (kept by the core), whether the engine really runs it,
/// its port and the addresses to point a phone at.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LanShare {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub addresses: Vec<String>,
}

pub fn read_share(answer: &Value) -> LanShare {
    LanShare {
        enabled: flag(answer, "enabled", false),
        running: flag(answer, "running", false),
        port: u16::try_from(number(answer, "port")).unwrap_or_default(),
        addresses: strings(answer, "addresses"),
    }
}

/// The port the field holds, or `None` when it is not one the core accepts (1024 to 65535; 0 asks for a free one).
/// The core checks it again: this only keeps the page from sending what it will refuse.
pub fn parse_port(text: &str) -> Option<u16> {
    let port: u16 = text.trim().parse().ok()?;
    (port == 0 || port >= 1024).then_some(port)
}

/// The address a phone is pointed at: the first one the share answered, with its port.
pub fn share_address(share: &LanShare) -> Option<String> {
    let address = share.addresses.first().filter(|_| share.running)?;
    Some(format!("{address}:{}", share.port))
}

pub fn share_port(port: u16) -> Value {
    json!({ "port": port })
}

/// The setup page of a running share: its first address and port, or `None` while nothing is shared.
pub fn share_url(answer: &Value) -> Option<String> {
    if !flag(answer, "running", false) {
        return None;
    }
    let port = answer.get("port").and_then(Value::as_u64)?;
    let address = answer
        .get("addresses")
        .and_then(Value::as_array)?
        .iter()
        .find_map(Value::as_str)?;
    Some(format!("http://{address}:{port}/"))
}

// ---- arguments

pub fn id(id: &str) -> Value {
    json!({ "id": id })
}

pub fn plugin_enabled(id: &str, enabled: bool) -> Value {
    json!({ "id": id, "enabled": enabled })
}

/// [`plugin_enabled`] with the redirect lines the person approved; none takes the approval back.
pub fn plugin_approved(id: &str, enabled: bool, rules: &[String]) -> Value {
    json!({ "id": id, "enabled": enabled, "approvedRedirects": rules })
}

pub fn plugin_text(text: &str, source: &str) -> Value {
    json!({ "text": text, "source": source })
}

pub fn add_domain(host: &str, exclude: bool) -> Value {
    json!({ "host": host, "exclude": exclude })
}

pub fn edit_domain(pattern: &str, host: &str, exclude: bool) -> Value {
    json!({ "pattern": pattern, "host": host, "exclude": exclude })
}

pub fn domain_enabled(pattern: &str, enabled: bool) -> Value {
    json!({ "pattern": pattern, "enabled": enabled })
}

pub fn remove_domain(host: &str) -> Value {
    json!({ "host": host })
}

pub fn root_import(certificate: &str, key: &str) -> Value {
    json!({ "certificatePem": certificate, "privateKeyPem": key })
}

/// An engine command inside `runtime_control`.
pub fn control(command: &str) -> Value {
    json!({ "request": { "cmd": command } })
}

/// The arguments of `save_debug_mapping`: the entry as the editor made it.
pub fn save_mapping(mapping: &Mapping) -> Value {
    let headers: Vec<Value> = mapping
        .headers
        .iter()
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    let mut entry = Map::new();
    entry.insert("id".into(), json!(mapping.id));
    entry.insert("name".into(), json!(mapping.name));
    entry.insert("enabled".into(), json!(mapping.enabled));
    entry.insert("kind".into(), json!(mapping.kind));
    entry.insert("match".into(), json!(mapping.matching));
    entry.insert("pattern".into(), json!(mapping.pattern));
    entry.insert("status".into(), json!(mapping.status));
    entry.insert("target".into(), json!(mapping.target));
    entry.insert("body".into(), json!(encode_base64(mapping.body.as_bytes())));
    entry.insert("headers".into(), Value::Array(headers));
    json!({ "entry": Value::Object(entry) })
}

/// The arguments of `add_traffic_redirect`; `replacing` is the id of the entry being changed.
pub fn add_redirect(
    source: &str,
    ports: &str,
    network: &str,
    target: &str,
    replacing: Option<&str>,
) -> Value {
    let mut args = json!({
        "draft": { "source": source, "ports": ports, "network": network, "target": target }
    });
    if let Some(replacing) = replacing {
        args["replacing"] = json!(replacing);
    }
    args
}

/// The arguments of `save_traffic_redirects`: the whole list as the page holds it.
pub fn save_redirects(entries: &[Redirect]) -> Value {
    let list: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!({
                "id": entry.id,
                "match": entry.matching,
                "target": entry.target,
                "enabled": entry.enabled,
            })
        })
        .collect();
    json!({ "entries": list })
}

/// The headers as the form writes them: one `Name: value` per line.
pub fn headers_text(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The headers of the form's text; a line without a colon is not a header.
pub fn parse_headers(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            let name = name.trim();
            (!name.is_empty()).then(|| (name.to_owned(), value.trim().to_owned()))
        })
        .collect()
}

// ---- derived

/// The domains the core decrypts: enabled lines that are not exclusions.
pub fn decrypted_domains(domains: &[Domain]) -> usize {
    domains
        .iter()
        .filter(|domain| domain.enabled && !domain.exclude)
        .count()
}

pub const SETUP: &str = "decrypt_setup";

/// What the core's `decrypt_setup` view is asked about: the state the page knows. The decision of which steps
/// are still to do is the core's (`crates/client-view/src/decrypt.rs`), not the page's.
pub fn setup_args(
    connected: bool,
    trusted: Option<bool>,
    decrypting: bool,
    domains: usize,
    capturing: bool,
) -> Value {
    json!({
        "connected": connected,
        "trusted": trusted,
        "decrypting": decrypting,
        "domains": domains,
        "capturing": capturing,
    })
}

/// The steps the core says are still to do, in order.
pub fn read_steps(answer: &Value) -> Vec<String> {
    answer
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The wording id of the sentence for a setup step.
pub fn step_wording(step: &str) -> String {
    format!("extensions.setup.{step}")
}

/// The wording id of a plugin's support level.
pub fn level_wording(level: &str) -> &'static str {
    match level {
        "full" | "complete" => "extensions.level.full",
        "partial" => "extensions.level.partial",
        "none" | "unsupported" => "extensions.level.none",
        _ => "extensions.level.unknown",
    }
}

/// What the domains column says of a plugin: the first name and how many more.
pub fn domains_text(language: client_strings::Language, hostnames: &[String]) -> String {
    match hostnames {
        [] => "—".to_owned(),
        [only] => only.clone(),
        [first, rest @ ..] => client_strings::format(
            language,
            "extensions.plugin.domains_more",
            &[first.as_str(), &rest.len().to_string()],
        ),
    }
}

/// The credentials as one line for the clipboard.
pub fn auth_line(auth: &LanAuth) -> String {
    format!("{}:{}", auth.username, auth.password)
}

// ---- base64, for the body of a Map Local entry (the core keeps it as Swift's `Data` encodes it)

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(char::from(
                    ALPHABET[((triple >> (18 - 6 * index)) & 63) as usize],
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The text of a base64 body; `None` when it is not base64 or not text.
pub fn decode_base64(text: &str) -> Option<String> {
    let mut bits: u32 = 0;
    let mut count = 0;
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        if byte == b'=' {
            break;
        }
        let value = ALPHABET.iter().position(|letter| *letter == byte)? as u32;
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(((bits >> count) & 0xff) as u8);
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_redirects_are_read_and_approved_as_shown() {
        let details = read_plugin_details(&json!({
            "redirects": [{ "rule": "DST-PORT,1,:2", "match": "DST-PORT,1", "to": ":2" }],
            "redirectsApproved": false,
        }));
        assert_eq!(details.redirects[0].rule, "DST-PORT,1,:2");
        assert_eq!(
            plugin_approved("a", true, &["DST-PORT,1,:2".to_owned()]),
            json!({ "id": "a", "enabled": true, "approvedRedirects": ["DST-PORT,1,:2"] })
        );
        let listed = read_plugin_redirects(&json!([
            { "plugin": "Mapping", "match": "DST-PORT,1", "to": ":2", "overLimit": true }
        ]));
        assert!(listed[0].over_limit && listed[0].plugin == "Mapping");
    }

    #[test]
    fn base64_round_trips_text() {
        for sample in ["", "a", "ab", "abc", "abcd", "你好，世界"] {
            let encoded = encode_base64(sample.as_bytes());
            assert_eq!(decode_base64(&encoded).as_deref(), Some(sample), "{sample}");
        }
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(encode_base64(b"Ma"), "TWE=");
    }

    #[test]
    fn the_share_is_read_and_the_port_is_checked_before_it_is_sent() {
        let share = read_share(&json!({
            "enabled": true, "running": true, "port": 8899, "addresses": ["192.168.1.5", "10.0.0.2"],
        }));
        assert_eq!(share_address(&share).as_deref(), Some("192.168.1.5:8899"));
        let waiting = read_share(
            &json!({ "enabled": true, "running": false, "port": 8899, "addresses": [] }),
        );
        assert!(waiting.enabled && !waiting.running);
        assert_eq!(share_address(&waiting), None);
        assert_eq!(read_share(&json!({})), LanShare::default());
        assert_eq!(parse_port(" 8899 "), Some(8899));
        assert_eq!(parse_port("0"), Some(0));
        assert_eq!(parse_port("1024"), Some(1024));
        for bad in ["80", "1023", "65536", "", "abc", "-1", "88 99"] {
            assert_eq!(parse_port(bad), None, "{bad}");
        }
        assert_eq!(share_port(9000), json!({ "port": 9000 }));
    }

    #[test]
    fn the_snapshot_says_whether_decryption_is_on() {
        assert!(decrypting(&json!({ "httpsDecryptionEnabled": true })));
        assert!(!decrypting(&json!({})));
        assert!(connected(&json!({ "connection": "Connected" })));
        assert!(!connected(&json!({ "connection": "Connection failed" })));
    }

    #[test]
    fn the_steps_are_read_from_the_core_view() {
        assert_eq!(
            read_steps(&json!({ "steps": ["connect", "capture"] })),
            ["connect", "capture"]
        );
        assert!(read_steps(&json!({})).is_empty());
        assert_eq!(
            setup_args(true, None, true, 2, false)["trusted"],
            Value::Null
        );
    }

    #[test]
    fn domains_are_read_with_their_defaults() {
        let read = read_domains(&json!([
            { "pattern": "*.example.com" },
            { "pattern": "pay.example.net", "exclude": true, "enabled": false }
        ]));
        assert!(read[0].enabled && !read[0].exclude);
        assert!(!read[1].enabled && read[1].exclude);
        assert_eq!(decrypted_domains(&read), 1);
    }

    #[test]
    fn a_mapping_is_sent_back_the_way_it_was_read() {
        let read = read_mappings(&json!({ "entries": [{
            "id": "m1", "name": "", "enabled": true, "kind": "local", "match": "prefix",
            "pattern": "https://a.example/", "status": 404,
            "headers": [{ "name": "X-A", "value": "1" }], "body": "aGk=", "target": ""
        }] }));
        assert_eq!(read[0].body, "hi");
        assert_eq!(read[0].title(), "https://a.example/");
        let sent = save_mapping(&read[0]);
        assert_eq!(sent["entry"]["body"], "aGk=");
        assert_eq!(sent["entry"]["match"], "prefix");
        assert_eq!(sent["entry"]["status"], 404);
        assert_eq!(
            parse_headers(&headers_text(&read[0].headers)),
            read[0].headers
        );
    }

    #[test]
    fn a_redirect_without_fields_cannot_be_edited_but_can_be_saved() {
        let read = read_redirects(&json!([
            { "id": "1", "match": "IP-CIDR,203.0.113.10/32", "target": "127.0.0.1:8080", "enabled": true,
              "draft": { "source": "203.0.113.10", "ports": "", "network": "any", "target": "127.0.0.1:8080" } },
            { "id": "2", "match": "AND,((A),(B))", "target": ":1", "enabled": false, "draft": null }
        ]));
        assert!(read[0].draft.is_some() && read[1].draft.is_none());
        assert_eq!(read[0].title(), "203.0.113.10 → 127.0.0.1:8080");
        let sent = save_redirects(&read);
        assert_eq!(sent["entries"][1]["enabled"], false);
        assert_eq!(sent["entries"][1]["match"], "AND,((A),(B))");
    }

    #[test]
    fn the_share_url_needs_a_running_share_and_an_address() {
        assert_eq!(
            share_url(&json!({ "running": true, "port": 8899, "addresses": ["192.168.1.5"] })),
            Some("http://192.168.1.5:8899/".to_owned())
        );
        assert_eq!(share_url(&json!({ "running": false, "port": 8899 })), None);
        assert_eq!(
            share_url(&json!({ "running": true, "port": 8899, "addresses": [] })),
            None
        );
    }

    #[test]
    fn credentials_are_required_unless_the_core_says_otherwise() {
        let auth = read_auth(&json!({ "username": "anx-abc", "password": "pw" }));
        assert!(auth.required);
        assert_eq!(auth_line(&auth), "anx-abc:pw");
        assert!(!read_auth(&json!({ "required": false })).required);
    }
}
