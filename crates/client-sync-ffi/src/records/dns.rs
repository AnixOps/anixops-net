//! The app's structured DNS settings (`DnsSettings`) and the three texts of the `dns-custom` record. The texts
//! the app keeps are sent on as long as the structure says the same, so that comments and layout stay. Settings
//! the other clients cannot hold leave the `setting` kind unread; synced ones the app cannot hold are not taken.
//! Fake-IP is each device's own.

use std::collections::BTreeMap;

use client_sync::{kind, record_id, Record};
use client_sync_host::mapping::{DNS_CUSTOM, DNS_PRESET};
use desktop_dns::custom::{DnsSettings, DnsText};
use desktop_dns::DnsPreset;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppDns {
    /// None before the user chose: custom when anything is set.
    #[serde(default)]
    preset: Option<String>,
    settings: AppSettings,
    /// The texts the synced settings arrived as.
    #[serde(default)]
    texts: Option<AppTexts>,
}

#[derive(Default, Deserialize)]
struct AppTexts {
    servers: String,
    rules: String,
    hosts: String,
}

/// `DnsSettings` as Swift encodes it. A field this version does not know cannot be carried over.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AppSettings {
    servers: Vec<AppServer>,
    default: Names,
    fallback: Option<String>,
    hosts: BTreeMap<String, Vec<String>>,
    rules: Vec<AppRule>,
    fake_ip: Option<FakeIp>,
}

#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Names {
    #[default]
    None,
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppServer {
    name: String,
    url: String,
    #[serde(default)]
    server_name: Option<String>,
    via: String,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AppRule {
    domain: Option<Vec<String>>,
    domain_suffix: Option<Vec<String>>,
    domain_keyword: Option<Vec<String>>,
    rule_set: Option<String>,
    server: String,
}

#[derive(Deserialize)]
struct FakeIp {
    enabled: bool,
}

/// What the app holds, in the records' terms.
pub(super) struct Held {
    pub(super) preset: DnsPreset,
    pub(super) text: DnsText,
    /// Whether the app stores a preset; without one it follows from what is set.
    chosen: bool,
    fake_ip: bool,
}

#[derive(Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DnsChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    preset: Option<&'static str>,
    /// The servers, rules and hosts to store, Fake-IP staying as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    texts: Option<Value>,
    /// With the preset `encrypted`: what it stands for.
    #[serde(skip_serializing_if = "Option::is_none")]
    encrypted: Option<Value>,
}

/// What a synced `dns-custom` value comes to.
enum Custom {
    Same,
    /// The settings and texts to store.
    Take(Value, Value),
    /// This device cannot hold or check it.
    Refused,
}

/// The presets the app can hold.
fn preset_of(name: &str) -> Option<DnsPreset> {
    DnsPreset::parse(name).filter(|preset| {
        matches!(
            preset,
            DnsPreset::System | DnsPreset::Encrypted | DnsPreset::Custom
        ) && preset.as_str() == name
    })
}

/// A value that stays one field of a line.
fn plain(value: &str) -> Option<&str> {
    let breaks = |c: char| c.is_control() || c == ',';
    (!value.is_empty() && value.trim() == value && !value.contains(breaks)).then_some(value)
}

fn server_lines(settings: &AppSettings) -> Option<String> {
    let defaults: Vec<&String> = match &settings.default {
        Names::None => Vec::new(),
        Names::One(name) => vec![name],
        Names::Many(names) => names.iter().collect(),
    };
    let named = |name: &String| settings.servers.iter().any(|s| &s.name == name);
    if !defaults
        .iter()
        .copied()
        .chain(&settings.fallback)
        .all(named)
    {
        return None;
    }
    let mut text = String::new();
    for server in &settings.servers {
        // A name starting a comment would drop the line.
        let name = plain(&server.name).filter(|name| !name.starts_with(['#', ';', '/']))?;
        text.push_str(&format!("{name} = {}", plain(&server.url)?));
        if let Some(server_name) = &server.server_name {
            text.push_str(&format!(", server-name={}", plain(server_name)?));
        }
        match server.via.as_str() {
            "direct" => text.push_str(", direct"),
            "proxy" => {}
            _ => return None,
        }
        if defaults.contains(&&server.name) {
            text.push_str(", default");
        }
        if settings.fallback.as_ref() == Some(&server.name) {
            text.push_str(", fallback");
        }
        text.push('\n');
    }
    Some(text)
}

fn rule_lines(rules: &[AppRule]) -> Option<String> {
    let mut text = String::new();
    for rule in rules {
        let lists = [
            ("DOMAIN", &rule.domain),
            ("DOMAIN-SUFFIX", &rule.domain_suffix),
            ("DOMAIN-KEYWORD", &rule.domain_keyword),
        ];
        let domains = lists.iter().flat_map(|(kind, list)| {
            let list = list.iter().flatten();
            list.map(move |value| (*kind, value))
        });
        let domains: Vec<(&str, &String)> = domains.collect();
        // One line holds one condition, and lines of a rule set are never joined.
        match &rule.rule_set {
            Some(set) if domains.is_empty() => {
                let line = format!("RULE-SET,{},{}\n", plain(set)?, plain(&rule.server)?);
                text.push_str(&line);
            }
            None if !domains.is_empty() => {
                for (kind, value) in domains {
                    let line = format!("{kind},{},{}\n", plain(value)?, plain(&rule.server)?);
                    text.push_str(&line);
                }
            }
            _ => return None,
        }
    }
    Some(text)
}

fn host_lines(hosts: &BTreeMap<String, Vec<String>>) -> Option<String> {
    let mut text = String::new();
    for (name, addresses) in hosts {
        let name = plain(name).filter(|name| !name.contains('='))?;
        if name.starts_with(['#', ';', '/']) {
            return None;
        }
        let addresses: Option<Vec<&str>> = addresses.iter().map(|a| plain(a)).collect();
        text.push_str(&format!("{name} = {}\n", addresses?.join(", ")));
    }
    Some(text)
}

/// The meaning of a text, Fake-IP aside; `None` when it does not check out.
fn meaning(text: &DnsText) -> Option<DnsSettings> {
    let mut settings = DnsText {
        fake_ip: false,
        ..text.clone()
    }
    .parse()
    .ok()?;
    // The system's resolver is always direct, however it is written.
    for server in settings.servers.iter_mut().filter(|s| s.is_system()) {
        server.direct = true;
    }
    Some(settings)
}

/// `None` when the app's settings have no text that says the same.
pub(super) fn read(value: &Value) -> Option<Held> {
    let app = AppDns::deserialize(value).ok()?;
    let settings = &app.settings;
    let rendered = DnsText {
        servers: server_lines(settings)?,
        rules: rule_lines(&settings.rules)?,
        hosts: host_lines(&settings.hosts)?,
        fake_ip: false,
    };
    let structure = meaning(&rendered)?;
    // Two names differing only in case are one on the other clients.
    if structure.hosts.len() != settings.hosts.len() {
        return None;
    }
    let kept = app.texts.map(|texts| DnsText {
        servers: texts.servers,
        rules: texts.rules,
        hosts: texts.hosts,
        fake_ip: false,
    });
    let kept = kept.filter(|kept| meaning(kept).as_ref() == Some(&structure));
    let text = kept.unwrap_or(rendered);
    let preset = match &app.preset {
        Some(name) => preset_of(name)?,
        None if structure.servers.is_empty() && structure.hosts.is_empty() => DnsPreset::System,
        None => DnsPreset::Custom,
    };
    Some(Held {
        preset,
        text,
        chosen: app.preset.is_some(),
        fake_ip: settings.fake_ip.as_ref().is_some_and(|f| f.enabled),
    })
}

/// The parsed settings as Swift decodes them; `None` when it cannot hold them (it has one fallback server).
fn app_settings(settings: &DnsSettings) -> Option<Value> {
    let names = |pick: fn(&desktop_dns::custom::Server) -> bool| {
        let picked = settings.servers.iter().filter(|server| pick(server));
        let names = picked.map(|server| server.name.as_str());
        names.collect::<Vec<&str>>()
    };
    let servers: Vec<Value> = settings
        .servers
        .iter()
        .map(|server| {
            let via = if server.direct { "direct" } else { "proxy" };
            let mut value = json!({ "name": server.name, "url": server.url, "via": via });
            if let Some(name) = &server.server_name {
                value["server_name"] = json!(name);
            }
            value
        })
        .collect();
    let mut value = json!({ "servers": servers, "hosts": settings.hosts });
    let defaults = names(|server| server.default);
    if !defaults.is_empty() {
        value["default"] = json!(defaults);
    }
    match names(|server| server.fallback).as_slice() {
        [] => {}
        [one] => value["fallback"] = json!(one),
        _ => return None,
    }
    let rules: Vec<Value> = settings.rules.iter().map(app_rule).collect();
    value["rules"] = json!(rules);
    Some(value)
}

fn app_rule(rule: &desktop_dns::custom::Rule) -> Value {
    let mut value = Map::new();
    value.insert("server".to_string(), json!(rule.server));
    for (key, list) in [
        ("domain", &rule.domain),
        ("domain_suffix", &rule.domain_suffix),
        ("domain_keyword", &rule.domain_keyword),
    ] {
        if !list.is_empty() {
            value.insert(key.to_string(), json!(list));
        }
    }
    if let Some(set) = &rule.rule_set {
        value.insert("rule_set".to_string(), json!(set));
    }
    Value::Object(value)
}

/// What the preset `encrypted` stands for, as the desktop clients write it.
fn encrypted_settings() -> Option<Value> {
    let none = DnsSettings::default();
    let envelope = desktop_dns::apply_with("{}", DnsPreset::Encrypted, &none).ok()?;
    let mut envelope: Value = serde_json::from_str(&envelope).ok()?;
    let mut dns = envelope.get_mut("dns").map(Value::take)?;
    for server in dns.get_mut("servers")?.as_array_mut()? {
        server["via"] = json!("proxy");
    }
    Some(dns)
}

impl Held {
    pub(super) fn changes(&self, records: &[&Record]) -> Option<DnsChanges> {
        let mut changes = DnsChanges::default();
        let mut refused = false;
        for record in records.iter().filter(|record| !record.deleted) {
            let value = record.payload.get("value");
            if record.id == record_id(kind::SETTING, &[DNS_PRESET]) {
                let wanted = match value {
                    None => Some(DnsPreset::System),
                    Some(value) => value.as_str().and_then(preset_of),
                };
                let wanted = wanted.filter(|wanted| *wanted != self.preset);
                changes.preset = wanted.map(DnsPreset::as_str);
                if wanted == Some(DnsPreset::Encrypted) {
                    changes.encrypted = encrypted_settings();
                }
            } else if record.id == record_id(kind::SETTING, &[DNS_CUSTOM]) {
                match self.custom(value) {
                    Custom::Same => {}
                    Custom::Take(settings, texts) => {
                        changes.settings = Some(settings);
                        changes.texts = Some(texts);
                    }
                    Custom::Refused => refused = true,
                }
            }
        }
        // Choosing the custom servers without the ones synced with the choice would use this device's.
        if refused && changes.preset == Some(DnsPreset::Custom.as_str()) {
            changes.preset = None;
        }
        // Stored with the first synced servers, which would otherwise switch an unchosen preset to custom.
        if !self.chosen && changes.settings.is_some() && changes.preset.is_none() {
            changes.preset = Some(self.preset.as_str());
        }
        (changes != DnsChanges::default()).then_some(changes)
    }

    fn custom(&self, value: Option<&Value>) -> Custom {
        if value.is_some_and(|value| !value.is_object()) {
            return Custom::Refused;
        }
        // An absent field is empty; one of another type is not something to clear the setting for.
        let field = |name: &str| match value.and_then(|value| value.get(name)) {
            None => Some(String::new()),
            Some(text) => text.as_str().map(str::to_string),
        };
        let (Some(servers), Some(rules), Some(hosts)) =
            (field("servers"), field("rules"), field("hosts"))
        else {
            return Custom::Refused;
        };
        let next = DnsText {
            servers,
            rules,
            hosts,
            fake_ip: self.fake_ip,
        };
        let same = (&next.servers, &next.rules, &next.hosts)
            == (&self.text.servers, &self.text.rules, &self.text.hosts);
        if same {
            return Custom::Same;
        }
        // With this device's Fake-IP, as saving them by hand would check.
        let checked = next.parse().ok().and_then(|_| meaning(&next));
        let Some(settings) = checked.as_ref().and_then(app_settings) else {
            return Custom::Refused;
        };
        let texts = json!({ "servers": next.servers, "rules": next.rules, "hosts": next.hosts });
        Custom::Take(settings, texts)
    }
}
