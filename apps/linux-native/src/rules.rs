//! The rules page without GTK: the user's own rules as a list of rows, the core's answers about hits, rule sets,
//! data lists, device names and DNS read into what the page shows, and the commands that change them.
//!
//! The core holds everything and decides what it accepts (`my_rules`, `save_my_rules`, `rule_hits`, `test_route`,
//! `rule_sets`, `data_sources`, `devices`, `set_dns_preset`, `custom_dns`). This module only names the commands,
//! reads the answers and words the page's sentences. The Windows window does the same
//! (`apps/windows-native/src/AnixOps.Net.Presentation/Rules.cs`).

use std::collections::BTreeMap;

use client_strings::Language;
use serde_json::{json, Value};

/// The rule types a line can use, as the core takes them (`desktop_dns::rules::KINDS`).
pub const KINDS: [&str; 23] = [
    "DOMAIN-SUFFIX",
    "DOMAIN",
    "DOMAIN-KEYWORD",
    "DOMAIN-WILDCARD",
    "IP-CIDR",
    "IP-CIDR6",
    "DST-PORT",
    "PROCESS-NAME",
    "SRC-IP",
    "SRC-IP-CIDR",
    "IN-PORT",
    "SRC-PORT",
    "HOSTNAME-TYPE",
    "SUBNET",
    "DEVICE-NAME",
    "CELLULAR-RADIO",
    "USER-AGENT",
    "URL-REGEX",
    "PROTOCOL",
    "RULE-SET",
    "GEOSITE",
    "GEOIP",
    "IP-ASN",
];

/// Where a line sends traffic (`desktop_dns::rules::POLICIES`).
pub const POLICIES: [&str; 6] = [
    "PROXY",
    "DIRECT",
    "REJECT",
    "REJECT-NO-DROP",
    "REJECT-DROP",
    "REJECT-TINYGIF",
];

/// The longest wait for the core's answer to a question about the page.
pub const ASK_SECONDS: u64 = 10;

/// One rule: `KIND,value,POLICY` with the option `no-resolve` after it for rules about addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub kind: String,
    pub value: String,
    pub policy: String,
    pub no_resolve: bool,
    /// `false` for a switched-off rule, which the text holds behind [`DISABLED_MARKER`].
    pub enabled: bool,
}

/// Starts a line holding a switched-off rule: a comment to the core and the engine.
pub const DISABLED_MARKER: &str = "#~";

impl Rule {
    /// A rule the user is adding: the type and policy of the first choices, and what was typed.
    pub fn new(kind: &str, value: &str, policy: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            value: value.trim().to_owned(),
            policy: policy.to_owned(),
            no_resolve: false,
            enabled: true,
        }
    }

    /// The switched-off rule of a marked line; `None` when what follows the marker is not a whole rule, which
    /// leaves the line a comment.
    fn parse_disabled(line: &str) -> Option<Self> {
        let rest = line.trim().strip_prefix(DISABLED_MARKER)?;
        let mut rule = Self::parse(rest)?;
        let kind = KINDS.contains(&rule.kind.as_str()) || rule.kind == "DEST-PORT";
        let policy = POLICIES.contains(&rule.policy.as_str()) || rule.policy == "REJECT-IMG";
        rule.enabled = false;
        (kind && policy && !rule.value.is_empty()).then_some(rule)
    }

    /// Reads one line; `None` for a blank line or a comment (`#`, `;`, `//`), as the core skips them.
    pub fn parse(line: &str) -> Option<Self> {
        let line = line.trim();
        if is_skipped(line) {
            return None;
        }
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let kind = parts[0].to_ascii_uppercase();
        if parts.len() < 3 {
            // Not a rule the core will take; shown as it is so that the user can see and mend it.
            return Some(Self {
                kind,
                value: parts[1..].join(","),
                policy: String::new(),
                no_resolve: false,
                enabled: true,
            });
        }
        let mut rest: Vec<&str> = parts[1..].to_vec();
        let mut no_resolve = false;
        while rest
            .last()
            .is_some_and(|part| part.eq_ignore_ascii_case("no-resolve"))
        {
            rest.pop();
            no_resolve = true;
        }
        let policy = rest.pop().map(str::to_ascii_uppercase).unwrap_or_default();
        Some(Self {
            kind,
            value: rest.join(","),
            policy,
            no_resolve,
            enabled: true,
        })
    }

    /// The line the rule is saved as.
    pub fn line(&self) -> String {
        let mut line = format!("{},{},{}", self.kind, self.value, self.policy);
        if !self.enabled {
            line.insert_str(0, &format!("{DISABLED_MARKER} "));
        }
        if self.no_resolve {
            line.push_str(",no-resolve");
        }
        line
    }

    /// The rule as the page shows it in a sentence (a confirmation names it).
    pub fn label(&self) -> String {
        format!("{} {}", self.kind, self.value)
    }
}

/// Whether the core skips the line: blank, or a comment.
fn is_skipped(line: &str) -> bool {
    line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with("//")
}

/// A line of the saved text: a rule, or what the core skips (kept as the user wrote it).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Kept(String),
    Rule { rule: Rule, raw: String },
}

/// The user's rule text as a list of lines. Editing one rule leaves every other line, comments included, as written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    lines: Vec<Line>,
}

impl Document {
    pub fn parse(text: &str) -> Self {
        let lines = text
            .lines()
            .map(
                |raw| match Rule::parse(raw).or_else(|| Rule::parse_disabled(raw)) {
                    Some(rule) => Line::Rule {
                        rule,
                        raw: raw.to_owned(),
                    },
                    None => Line::Kept(raw.to_owned()),
                },
            )
            .collect();
        Self { lines }
    }

    /// The text to save: one line each, and a line break at the end when there is anything.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for line in &self.lines {
            match line {
                Line::Kept(raw) | Line::Rule { raw, .. } => text.push_str(raw),
            }
            text.push('\n');
        }
        text
    }

    /// The rules in the order of the text, switched-off ones included.
    pub fn rules(&self) -> Vec<&Rule> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                Line::Rule { rule, .. } => Some(rule),
                Line::Kept(_) => None,
            })
            .collect()
    }

    pub fn count(&self) -> usize {
        self.rules().len()
    }

    /// The rules the core matches, in its order.
    pub fn enabled_rules(&self) -> Vec<&Rule> {
        self.rules()
            .into_iter()
            .filter(|rule| rule.enabled)
            .collect()
    }

    /// The place in `rule_hits` of the rule number `index`; `None` for a switched-off one.
    pub fn hit_place(&self, index: usize) -> Option<usize> {
        let rules = self.rules();
        rules.get(index).filter(|rule| rule.enabled)?;
        Some(rules[..index].iter().filter(|rule| rule.enabled).count())
    }

    /// Switches the rule number `index` on or off. `false` when there is no such rule or it is so already.
    pub fn set_enabled(&mut self, index: usize, enabled: bool) -> bool {
        let Some(mut rule) = self.rules().get(index).map(|rule| (*rule).clone()) else {
            return false;
        };
        if rule.enabled == enabled {
            return false;
        }
        rule.enabled = enabled;
        self.replace(index, rule)
    }

    fn place(&self, index: usize) -> Option<usize> {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| matches!(line, Line::Rule { .. }))
            .nth(index)
            .map(|(place, _)| place)
    }

    /// Puts `rule` in the place of the rule number `index`. `false` when there is no such rule.
    pub fn replace(&mut self, index: usize, rule: Rule) -> bool {
        let Some(place) = self.place(index) else {
            return false;
        };
        self.lines[place] = Line::Rule {
            raw: rule.line(),
            rule,
        };
        true
    }

    /// Removes the rule number `index`.
    pub fn remove(&mut self, index: usize) -> bool {
        let Some(place) = self.place(index) else {
            return false;
        };
        self.lines.remove(place);
        true
    }

    /// Adds a rule after the rule number `after`, or at the end.
    pub fn insert(&mut self, after: Option<usize>, rule: Rule) {
        let line = Line::Rule {
            raw: rule.line(),
            rule,
        };
        match after.and_then(|index| self.place(index)) {
            Some(place) => self.lines.insert(place + 1, line),
            None => self.lines.push(line),
        }
    }
}

/// What a rule's row shows, with its hits when the core counts them for this very list of rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: String,
    pub value: String,
    pub policy: String,
    pub enabled: bool,
    pub hits: Option<u64>,
}

/// The rows of the table for the rules that match `filter` (case-insensitive, in any of the three columns), with
/// the number of each rule in the document. `hits` is the core's count for each rule, or `None` when it does not
/// count for this list.
pub fn rows(document: &Document, hits: Option<&Hits>, filter: &str) -> Vec<(usize, Row)> {
    let needle = filter.trim().to_lowercase();
    document
        .rules()
        .into_iter()
        .enumerate()
        .filter(|(_, rule)| {
            needle.is_empty()
                || [&rule.kind, &rule.value, &rule.policy]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&needle))
        })
        .map(|(index, rule)| {
            let count = hits
                .zip(document.hit_place(index))
                .and_then(|(hits, place)| hits.rules.get(place))
                .map(|hit| hit.hits);
            (
                index,
                Row {
                    kind: rule.kind.clone(),
                    value: rule.value.clone(),
                    policy: rule.policy.clone(),
                    enabled: rule.enabled,
                    hits: count,
                },
            )
        })
        .collect()
}

/// `my_rules`: the saved text.
pub fn read_text(answer: &Value) -> String {
    answer
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The core's command that sends the saved rule text.
pub const MY_RULES: &str = "my_rules";
/// The core's command that checks and saves the rule text: `{ "text": "…" }`.
pub const SAVE_MY_RULES: &str = "save_my_rules";
/// The core's command that answers with what importing the subscription in use skipped.
pub const ROUTING_WARNINGS: &str = "routing_warnings";

/// `version` is the one of the text the change was made on; the core refuses the save when the saved text has
/// another one by then.
pub fn save_args(text: &str, version: Option<&str>) -> Value {
    match version {
        Some(version) => json!({ "text": text, "version": version }),
        None => json!({ "text": text }),
    }
}

/// `my_rules`: the version of the saved text.
pub fn read_version(answer: &Value) -> Option<String> {
    let version = answer.get("version")?.as_str()?;
    Some(version.to_owned())
}

/// `save_my_rules`: the version of the text it saved.
pub fn read_saved_version(answer: &Value) -> Option<String> {
    read_version(answer.get("params")?)
}

/// The words for a refusal of saving the rules, as [`dns_failure_text`] words one of the DNS settings.
pub fn save_failure_text(language: Language, refusal: &str) -> String {
    let Some((code, rest)) = refusal.split_once(": ") else {
        return refusal.to_owned();
    };
    let values: Vec<&str> = rest.split('\u{1f}').collect();
    match (code, values.as_slice()) {
        ("error.rules_changed", _) => {
            client_strings::text(language, "rules.save.changed").to_owned()
        }
        ("error.rules_line_unread", [_, line]) => {
            client_strings::format(language, "rules.save.line_unread", &[*line])
        }
        _ => refusal.to_owned(),
    }
}

/// `routing_warnings`: sentences the core wrote, shown as they are.
pub fn read_warnings(answer: &Value) -> Vec<String> {
    answer
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A command for the engine, which the core forwards (`runtime_control`).
pub fn control(request: Value) -> (&'static str, Value) {
    ("runtime_control", json!({ "request": request }))
}

/// One rule's count of the connections it decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rule: String,
    pub target: String,
    pub hits: u64,
    pub last_ms: Option<u64>,
}

/// `rule_hits` and `clear_rule_hits`: every rule in order, then `FINAL`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hits {
    pub rules: Vec<Hit>,
    pub fin: Option<Hit>,
}

fn read_hit(value: &Value) -> Option<Hit> {
    Some(Hit {
        rule: value.get("rule")?.as_str()?.to_owned(),
        target: value
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        hits: value.get("hits").and_then(Value::as_u64).unwrap_or(0),
        last_ms: value.get("last_hit_at_ms").and_then(Value::as_u64),
    })
}

impl Hits {
    pub fn request() -> (&'static str, Value) {
        control(json!({ "cmd": "rule_hits" }))
    }

    pub fn clear_request() -> (&'static str, Value) {
        control(json!({ "cmd": "clear_rule_hits" }))
    }

    pub fn read(answer: &Value) -> Self {
        Self {
            rules: answer
                .get("rules")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(read_hit).collect())
                .unwrap_or_default(),
            fin: answer.get("final").and_then(read_hit),
        }
    }

    /// The rules that decided at least one connection, most first, at most `limit`, with their places.
    pub fn busiest(&self, limit: usize) -> Vec<(usize, &Hit)> {
        let mut found: Vec<(usize, &Hit)> = self
            .rules
            .iter()
            .enumerate()
            .filter(|(_, hit)| hit.hits > 0)
            .collect();
        found.sort_by(|a, b| b.1.hits.cmp(&a.1.hits).then(a.0.cmp(&b.0)));
        found.truncate(limit);
        found
    }

    /// How many rules decided nothing yet.
    pub fn unused(&self) -> usize {
        self.rules.iter().filter(|hit| hit.hits == 0).count()
    }

    /// Whether the core's list is the one the page shows: the same number of rules in the same order. A list of
    /// another length was made for other rules (the user saved since), and its counts do not belong to the rows.
    pub fn fits(&self, document: &Document) -> bool {
        let rules = document.enabled_rules();
        self.rules.len() == rules.len()
            && self.rules.iter().zip(rules).all(|(hit, rule)| {
                hit.rule
                    .to_lowercase()
                    .starts_with(&format!("{},{}", rule.kind, rule.value).to_lowercase())
            })
    }
}

/// How long ago `then_ms` was, in the window's words: seconds, minutes, hours or days.
pub fn ago(language: Language, now_ms: u64, then_ms: u64) -> String {
    let seconds = now_ms.saturating_sub(then_ms) / 1000;
    let (id, number) = if seconds < 60 {
        ("rules.ago.seconds", seconds)
    } else if seconds < 3600 {
        ("rules.ago.minutes", seconds / 60)
    } else if seconds < 86_400 {
        ("rules.ago.hours", seconds / 3600)
    } else {
        ("rules.ago.days", seconds / 86_400)
    };
    client_strings::format(language, id, &[&number.to_string()])
}

/// The count as the table writes it: grouped by thousands, or a dash while the core does not count.
pub fn count(hits: Option<u64>) -> String {
    let Some(hits) = hits else {
        return "\u{2014}".to_owned();
    };
    let digits = hits.to_string();
    let mut grouped = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// One rule set the engine holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSet {
    pub name: String,
    pub source: String,
    pub entries: u64,
    pub updated_ms: Option<u64>,
    pub last_error: Option<String>,
    /// The lines the engine left out, by rule type.
    pub skipped: BTreeMap<String, u64>,
}

/// `rule_sets`: the sets, and the data lists the running rules use that nobody provides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleSets {
    pub sets: Vec<RuleSet>,
    pub missing: Vec<String>,
}

impl RuleSets {
    pub fn request() -> (&'static str, Value) {
        control(json!({ "cmd": "rule_sets" }))
    }

    pub fn update_request() -> (&'static str, Value) {
        control(json!({ "cmd": "update_rule_sets" }))
    }

    pub fn read(answer: &Value) -> Self {
        let sets = answer
            .get("rule_sets")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(RuleSet {
                            name: item.get("name")?.as_str()?.to_owned(),
                            source: item
                                .get("source")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            entries: item.get("entries").and_then(Value::as_u64).unwrap_or(0),
                            updated_ms: item.get("updated_at_ms").and_then(Value::as_u64),
                            last_error: item
                                .get("last_error")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            skipped: item
                                .get("skipped")
                                .and_then(Value::as_object)
                                .map(|map| {
                                    map.iter()
                                        .filter_map(|(kind, number)| {
                                            Some((kind.clone(), number.as_u64()?))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let missing = answer
            .get("missing")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Self { sets, missing }
    }
}

impl RuleSet {
    /// `IP-ASN ×12, SCRIPT ×1`, most first.
    pub fn skipped_summary(&self) -> String {
        let mut kinds: Vec<(&String, &u64)> = self.skipped.iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        kinds
            .iter()
            .map(|(kind, number)| format!("{kind} \u{d7}{number}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// What the status column says: the last error, how many lines were left out, or that all is well.
    pub fn status(&self, language: Language) -> String {
        if let Some(error) = &self.last_error {
            return error.clone();
        }
        let left_out: u64 = self.skipped.values().sum();
        if left_out > 0 {
            return client_strings::format(
                language,
                "rules.sets.skipped",
                &[&left_out.to_string(), &self.skipped_summary()],
            );
        }
        client_strings::text(language, "rules.sets.ok").to_owned()
    }

    /// The source as the page names it; a source the page has no word for is shown as the core wrote it.
    pub fn source_label(&self, language: Language) -> String {
        match self.source.as_str() {
            "remote" => client_strings::text(language, "rules.source.remote").to_owned(),
            "local" => client_strings::text(language, "rules.source.local").to_owned(),
            "builtin" => client_strings::text(language, "rules.source.builtin").to_owned(),
            other => other.to_owned(),
        }
    }

    pub fn updated_label(&self, language: Language, now_ms: u64) -> String {
        match self.updated_ms {
            Some(then) => ago(language, now_ms, then),
            None => client_strings::text(language, "rules.sets.never").to_owned(),
        }
    }
}

/// The question the rule tester asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestDraft {
    pub host: String,
    pub port: String,
    pub udp: bool,
    pub process: String,
}

impl TestDraft {
    /// The engine request, or the wording id of why the question cannot be asked. An empty port is 443.
    pub fn request(&self) -> Result<(&'static str, Value), &'static str> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err("rules.value.empty");
        }
        let port = match self.port.trim() {
            "" => 443,
            text => match text.parse::<u32>() {
                Ok(port) if (1..=65_535).contains(&port) => port,
                _ => return Err("rules.test.port_invalid"),
            },
        };
        let mut request = json!({
            "cmd": "test_route",
            "host": host,
            "port": port,
            "network": if self.udp { "udp" } else { "tcp" },
        });
        let process = self.process.trim();
        if !process.is_empty() {
            request["process"] = json!(process);
        }
        Ok(control(request))
    }
}

/// What `test_route` answered, in the page's sentences: one per line.
pub fn read_test(answer: &Value, language: Language) -> Vec<String> {
    let mut lines = Vec::new();
    let test = answer.get("test").unwrap_or(&Value::Null);
    let rule = test.get("rule").and_then(Value::as_str).unwrap_or("FINAL");
    lines.push(client_strings::format(
        language,
        "rules.test.matched",
        &[rule],
    ));
    let mut path: Vec<&str> = Vec::new();
    let chain = test
        .get("chain")
        .and_then(Value::as_array)
        .map(|steps| steps.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    for step in chain
        .into_iter()
        .chain(test.get("outbound").and_then(Value::as_str))
    {
        if !path.contains(&step) {
            path.push(step);
        }
    }
    lines.push(client_strings::format(
        language,
        "rules.test.route",
        &[&path.join(" \u{2192} ")],
    ));
    if test.get("needs_address").and_then(Value::as_bool) == Some(true) {
        lines.push(client_strings::text(language, "rules.test.needs_address").to_owned());
    }
    match answer.get("mode").and_then(Value::as_str) {
        Some("global") => {
            lines.push(client_strings::text(language, "rules.test.mode_global").to_owned());
        }
        Some("direct") => {
            lines.push(client_strings::text(language, "rules.test.mode_direct").to_owned());
        }
        _ => {}
    }
    lines
}

/// `data_sources`: the data lists the user added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataList {
    pub name: String,
    pub url: String,
}

pub const DATA_SOURCES: &str = "data_sources";
pub const SAVE_DATA_SOURCE: &str = "save_data_source";
pub const REMOVE_DATA_SOURCE: &str = "remove_data_source";

pub fn read_data_lists(answer: &Value) -> Vec<DataList> {
    answer
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(DataList {
                        name: item.get("name")?.as_str()?.to_owned(),
                        url: item.get("url")?.as_str()?.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `devices`: the names given to devices on the local network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub address: String,
    pub name: String,
}

pub const DEVICES: &str = "devices";
pub const SAVE_DEVICE: &str = "save_device";
pub const REMOVE_DEVICE: &str = "remove_device";

pub fn read_devices(answer: &Value) -> Vec<Device> {
    answer
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(Device {
                        address: item.get("address")?.as_str()?.to_owned(),
                        name: item.get("name")?.as_str()?.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The DNS choices in the order the page offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    System,
    Encrypted,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::System, Preset::Encrypted, Preset::Custom];

    /// The name the core uses.
    pub fn name(self) -> &'static str {
        match self {
            Preset::System => "system",
            Preset::Encrypted => "encrypted",
            Preset::Custom => "custom",
        }
    }

    pub fn wording(self) -> &'static str {
        match self {
            Preset::System => "rules.dns.system",
            Preset::Encrypted => "rules.dns.encrypted",
            Preset::Custom => "rules.dns.custom",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Preset::System => "rules.dns.system.note",
            Preset::Encrypted => "rules.dns.encrypted.note",
            Preset::Custom => "rules.dns.custom.note",
        }
    }

    /// The core's command that answers with its state (`dnsPreset`).
    pub const SNAPSHOT: &'static str = "runtime_snapshot";
    pub const SET: &'static str = "set_dns_preset";

    pub fn args(self) -> Value {
        json!({ "preset": self.name() })
    }

    /// Reads the core's snapshot; a choice it does not name is the system one, as it is for the core.
    pub fn read(snapshot: &Value) -> Self {
        match snapshot.get("dnsPreset").and_then(Value::as_str) {
            Some("encrypted") => Preset::Encrypted,
            Some("custom") => Preset::Custom,
            _ => Preset::System,
        }
    }
}

/// The custom DNS text and the Fake-IP switch as the core saved them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomDns {
    pub servers: String,
    pub rules: String,
    pub hosts: String,
    pub fake_ip: bool,
}

impl CustomDns {
    pub const READ: &'static str = "custom_dns";
    pub const SAVE: &'static str = "save_custom_dns";

    pub fn read(answer: &Value) -> Self {
        let text = |name: &str| {
            answer
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            servers: text("servers"),
            rules: text("rules"),
            hosts: text("hosts"),
            fake_ip: answer.get("fake_ip").and_then(Value::as_bool) == Some(true),
        }
    }

    pub fn args(&self) -> Value {
        json!({ "text": {
            "servers": self.servers,
            "rules": self.rules,
            "hosts": self.hosts,
            "fake_ip": self.fake_ip,
        } })
    }
}

/// The words for a refusal of saving the DNS settings. A coded refusal the window knows
/// (`error.dns_fake_ip_hostname: <English>` with the line and the server after the English, each behind U+001F) is
/// shown in the interface language with those values filled in; any other refusal is shown as the core wrote it.
pub fn dns_failure_text(language: Language, refusal: &str) -> String {
    let Some((code, rest)) = refusal.split_once(": ") else {
        return refusal.to_owned();
    };
    let values: Vec<&str> = rest.split('\u{1f}').collect();
    match (code, values.as_slice()) {
        ("error.dns_fake_ip_hostname", [_, line, server]) => client_strings::format(
            language,
            "dns.custom.error.fake_ip_hostname",
            &[*line, *server],
        ),
        _ => refusal.to_owned(),
    }
}

/// The page's tabs, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Mine,
    Sets,
    Data,
    Dns,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Mine, Tab::Sets, Tab::Data, Tab::Dns];

    pub fn id(self) -> &'static str {
        match self {
            Tab::Mine => "mine",
            Tab::Sets => "sets",
            Tab::Data => "data",
            Tab::Dns => "dns",
        }
    }

    pub fn wording(self) -> &'static str {
        match self {
            Tab::Mine => "rules.tab.mine",
            Tab::Sets => "rules.tab.sets",
            Tab::Data => "rules.tab.data",
            Tab::Dns => "rules.tab.dns",
        }
    }

    pub fn from_id(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|tab| tab.id() == id)
    }
}

/// The made-up answers of `--demo-rules`: the page as it looks with rules, hits and rule sets, without a core.
/// The commands that change something answer as if they had worked and keep nothing.
pub mod demo {
    use serde_json::{json, Value};

    /// The rule text of the demo.
    pub const TEXT: &str = "DOMAIN-SUFFIX,intranet.example.com,DIRECT\n\
        DOMAIN-KEYWORD,tracker,REJECT\n\
        IP-CIDR,203.0.113.0/24,PROXY,no-resolve\n\
        DOMAIN-SUFFIX,video.example.com,PROXY\n\
        DOMAIN-SUFFIX,files.example.com,PROXY\n\
        GEOIP,CN,DIRECT\n\
        DOMAIN,api.example.com,REJECT\n";

    /// The answer to a command, as a core with these rules would give it.
    pub fn answer(command: &str, args: &Value) -> Result<Value, String> {
        Ok(match command {
            "my_rules" => json!({ "text": TEXT, "count": 7 }),
            "routing_warnings" => json!(["SCRIPT \u{d7}1", "IP-ASN \u{d7}2"]),
            "runtime_snapshot" => json!({ "dnsPreset": "system", "routingMode": "rule" }),
            "data_sources" => json!([
                { "name": "geoip-cn", "url": "https://lists.example.com/geoip-cn.txt" },
                { "name": "asn-64500", "url": "https://lists.example.com/asn-64500.txt" },
            ]),
            "devices" => json!([
                { "address": "192.168.1.20", "name": "Printer" },
                { "address": "192.168.1.31", "name": "Television" },
            ]),
            "custom_dns" => json!({
                "servers": "local = 192.0.2.53\n",
                "rules": "DOMAIN-SUFFIX,example.com,local\n",
                "hosts": "",
                "fake_ip": false,
            }),
            "runtime_control" => {
                let cmd = args["request"]["cmd"].as_str().unwrap_or_default();
                match cmd {
                    "rule_hits" => json!({
                        "generation": 1,
                        "rules": [
                            { "rule": "DOMAIN-SUFFIX,intranet.example.com", "target": "DIRECT", "hits": 1204, "last_hit_at_ms": 1 },
                            { "rule": "DOMAIN-KEYWORD,tracker", "target": "REJECT", "hits": 318, "last_hit_at_ms": 1 },
                            { "rule": "IP-CIDR,203.0.113.0/24", "target": "PROXY", "hits": 96, "last_hit_at_ms": 1 },
                            { "rule": "DOMAIN-SUFFIX,video.example.com", "target": "PROXY", "hits": 742, "last_hit_at_ms": 1 },
                            { "rule": "DOMAIN-SUFFIX,files.example.com", "target": "PROXY", "hits": 2630, "last_hit_at_ms": 1 },
                            { "rule": "GEOIP,CN", "target": "DIRECT", "hits": 5402, "last_hit_at_ms": 1 },
                            { "rule": "DOMAIN,api.example.com", "target": "REJECT", "hits": 0 },
                        ],
                        "final": { "rule": "FINAL", "target": "PROXY", "hits": 87, "last_hit_at_ms": 1 },
                    }),
                    "rule_sets" | "update_rule_sets" => json!({
                        "rule_sets": [
                            { "name": "geoip-cn", "source": "remote", "entries": 8115, "updated_at_ms": 1 },
                            { "name": "lan-names", "source": "local", "entries": 12, "updated_at_ms": 1 },
                        ],
                        "missing": [],
                    }),
                    "test_route" => json!({
                        "mode": "rule",
                        "test": {
                            "rule_index": 4,
                            "rule": "DOMAIN-SUFFIX,files.example.com",
                            "chain": ["Proxy"],
                            "outbound": "Node 1",
                            "needs_address": false,
                        },
                    }),
                    _ => Value::Null,
                }
            }
            _ => Value::Null,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# my rules\nDOMAIN-SUFFIX,example.com,DIRECT\n\n; kept\nip-cidr,203.0.113.0/24,proxy,no-resolve\nURL-REGEX,^https://a.example/x,y,REJECT\n";

    #[test]
    fn a_line_is_read_into_its_parts() {
        let rule = Rule::parse("domain-suffix, example.com ,direct").unwrap();
        assert_eq!(rule, Rule::new("DOMAIN-SUFFIX", "example.com", "DIRECT"));
        let rule = Rule::parse("IP-CIDR,203.0.113.0/24,PROXY,no-resolve").unwrap();
        assert!(rule.no_resolve);
        assert_eq!(rule.policy, "PROXY");
        // A value may hold commas; the policy is the last part.
        let rule = Rule::parse("URL-REGEX,^https://a.example/x,y,REJECT").unwrap();
        assert_eq!(rule.value, "^https://a.example/x,y");
        assert_eq!(rule.policy, "REJECT");
        assert_eq!(rule.line(), "URL-REGEX,^https://a.example/x,y,REJECT");
    }

    #[test]
    fn blank_lines_and_comments_are_not_rules() {
        for line in ["", "   ", "# note", "; note", "// note"] {
            assert_eq!(Rule::parse(line), None, "{line:?}");
        }
        // A line the core would refuse is still shown, without a policy.
        let rule = Rule::parse("DOMAIN,example.com").unwrap();
        assert_eq!(rule.policy, "");
    }

    #[test]
    fn editing_one_rule_keeps_every_other_line_as_written() {
        let mut document = Document::parse(TEXT);
        assert_eq!(document.count(), 3);
        assert_eq!(document.text(), TEXT);
        assert!(document.replace(1, Rule::new("DOMAIN", "a.example.com", "REJECT")));
        assert_eq!(
            document.text(),
            "# my rules\nDOMAIN-SUFFIX,example.com,DIRECT\n\n; kept\nDOMAIN,a.example.com,REJECT\nURL-REGEX,^https://a.example/x,y,REJECT\n"
        );
        assert!(!document.replace(9, Rule::new("DOMAIN", "x", "DIRECT")));
    }

    #[test]
    fn rules_are_added_after_the_chosen_one_or_at_the_end_and_removed() {
        let mut document = Document::parse(TEXT);
        document.insert(Some(0), Rule::new("GEOIP", "CN", "DIRECT"));
        let kinds: Vec<_> = document
            .rules()
            .iter()
            .map(|rule| rule.kind.clone())
            .collect();
        assert_eq!(kinds, ["DOMAIN-SUFFIX", "GEOIP", "IP-CIDR", "URL-REGEX"]);
        document.insert(None, Rule::new("DOMAIN", "z.example.com", "PROXY"));
        assert_eq!(document.rules().last().unwrap().value, "z.example.com");
        assert!(document.remove(1));
        assert_eq!(document.count(), 4);
        assert!(!document.remove(8));
        // Comments stay.
        assert!(document.text().starts_with("# my rules\n"));
        // An empty document saves nothing.
        assert_eq!(Document::parse("").text(), "");
    }

    #[test]
    fn the_table_filters_in_any_column_and_keeps_the_places() {
        let document = Document::parse(TEXT);
        let all = rows(&document, None, "");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].1.hits, None);
        let found = rows(&document, None, " direct ");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0);
        let found = rows(&document, None, "203.0");
        assert_eq!(found[0].0, 1);
        assert!(rows(&document, None, "nothing like it").is_empty());
    }

    fn hits_answer() -> Value {
        json!({
            "generation": 3,
            "rules": [
                { "rule": "DOMAIN-SUFFIX,example.com", "target": "DIRECT", "hits": 4, "last_hit_at_ms": 10 },
                { "rule": "IP-CIDR,203.0.113.0/24", "target": "PROXY", "hits": 0 },
                { "rule": "URL-REGEX,^https://a.example/x,y", "target": "REJECT", "hits": 9, "last_hit_at_ms": 11 },
            ],
            "final": { "rule": "FINAL", "target": "DIRECT", "hits": 1, "last_hit_at_ms": 12 },
        })
    }

    #[test]
    fn hits_are_read_ranked_and_counted_for_the_rows() {
        let hits = Hits::read(&hits_answer());
        assert_eq!(hits.rules.len(), 3);
        assert_eq!(hits.fin.as_ref().unwrap().hits, 1);
        let busiest = hits.busiest(10);
        assert_eq!(
            busiest.iter().map(|(place, _)| *place).collect::<Vec<_>>(),
            [2, 0]
        );
        assert_eq!(hits.busiest(1).len(), 1);
        assert_eq!(hits.unused(), 1);
        let document = Document::parse(TEXT);
        assert!(hits.fits(&document));
        let table = rows(&document, Some(&hits), "");
        assert_eq!(table[2].1.hits, Some(9));
        // After the user saved another list the old counts do not belong to the rows.
        let mut changed = document.clone();
        changed.remove(0);
        assert!(!hits.fits(&changed));
        let mut renamed = document.clone();
        renamed.replace(0, Rule::new("DOMAIN", "x.example.com", "DIRECT"));
        assert!(!hits.fits(&renamed));
        assert_eq!(Hits::read(&json!(null)), Hits::default());
    }

    #[test]
    fn the_engine_commands_go_inside_runtime_control() {
        let (command, args) = Hits::request();
        assert_eq!(command, "runtime_control");
        assert_eq!(args, json!({ "request": { "cmd": "rule_hits" } }));
        assert_eq!(Hits::clear_request().1["request"]["cmd"], "clear_rule_hits");
        assert_eq!(RuleSets::request().1["request"]["cmd"], "rule_sets");
        assert_eq!(
            RuleSets::update_request().1["request"]["cmd"],
            "update_rule_sets"
        );
        assert_eq!(save_args("a", None), json!({ "text": "a" }));
        assert_eq!(
            save_args("a", Some("v1")),
            json!({ "text": "a", "version": "v1" })
        );
        let saved = json!({ "message": "", "params": { "version": "v2" } });
        assert_eq!(read_saved_version(&saved).as_deref(), Some("v2"));
        assert_eq!(read_text(&json!({ "text": "x", "count": 1 })), "x");
    }

    #[test]
    fn switched_off_rules_are_rows_without_hits() {
        let text = "#~ DOMAIN,off.test,REJECT\n#~ not a rule\nDOMAIN,on.test,DIRECT\n";
        let mut document = Document::parse(text);
        assert_eq!(document.count(), 2);
        assert_eq!(document.enabled_rules().len(), 1);
        assert_eq!(document.hit_place(0), None);
        assert_eq!(document.hit_place(1), Some(0));
        assert_eq!(document.text(), text);
        assert!(document.set_enabled(0, true));
        assert!(document.set_enabled(1, false));
        assert_eq!(
            document.text(),
            "DOMAIN,off.test,REJECT\n#~ not a rule\n#~ DOMAIN,on.test,DIRECT\n"
        );
    }

    #[test]
    fn refusals_of_saving_the_rules_are_worded() {
        let l = Language::English;
        assert_eq!(
            save_failure_text(l, "error.rules_line_unread: line 3 x\u{1f}3"),
            client_strings::format(l, "rules.save.line_unread", &["3"])
        );
        assert_eq!(
            save_failure_text(l, "error.rules_changed: x"),
            client_strings::text(l, "rules.save.changed")
        );
        assert_eq!(save_failure_text(l, "error.other: x"), "error.other: x");
    }

    #[test]
    fn counts_are_grouped_and_a_missing_count_is_a_dash() {
        assert_eq!(count(Some(0)), "0");
        assert_eq!(count(Some(999)), "999");
        assert_eq!(count(Some(1204)), "1,204");
        assert_eq!(count(Some(1_234_567)), "1,234,567");
        assert_eq!(count(None), "\u{2014}");
    }

    #[test]
    fn the_time_since_a_hit_is_worded_in_the_nearest_unit() {
        let l = Language::English;
        assert_eq!(ago(l, 5_000, 1_000), "4 s ago");
        assert_eq!(ago(l, 600_000, 0), "10 min ago");
        assert_eq!(ago(l, 7_200_000, 0), "2 h ago");
        assert_eq!(ago(l, 3 * 86_400_000, 0), "3 d ago");
        // A time in the future (clocks differ) is now.
        assert_eq!(ago(l, 0, 9_000), "0 s ago");
    }

    #[test]
    fn rule_sets_are_read_with_their_errors_and_skipped_lines() {
        let answer = json!({
            "rule_sets": [
                { "name": "a", "source": "remote", "entries": 10, "updated_at_ms": 5 },
                { "name": "b", "source": "local", "entries": 2, "last_error": "download failed" },
                { "name": "c", "source": "remote", "entries": 3, "skipped": { "IP-ASN": 12, "SCRIPT": 1 } },
                { "source": "remote" },
            ],
            "missing": ["geoip-us", { "url": "x" }],
        });
        let read = RuleSets::read(&answer);
        assert_eq!(read.sets.len(), 3);
        assert_eq!(read.missing, ["geoip-us"]);
        let l = Language::English;
        assert_eq!(read.sets[0].status(l), "OK");
        assert_eq!(read.sets[0].source_label(l), "Remote");
        assert_eq!(read.sets[0].updated_label(l, 6_000), "5 s ago");
        assert_eq!(read.sets[1].status(l), "download failed");
        assert_eq!(read.sets[1].updated_label(l, 6_000), "Not updated yet");
        assert_eq!(
            read.sets[2].skipped_summary(),
            "IP-ASN \u{d7}12, SCRIPT \u{d7}1"
        );
        assert_eq!(
            read.sets[2].status(l),
            "Skipped 13: IP-ASN \u{d7}12, SCRIPT \u{d7}1"
        );
        assert_eq!(RuleSets::read(&json!(null)), RuleSets::default());
    }

    #[test]
    fn the_test_asks_for_a_host_and_a_port_the_core_can_take() {
        let mut draft = TestDraft::default();
        assert_eq!(draft.request().unwrap_err(), "rules.value.empty");
        draft.host = " files.example.com ".to_owned();
        let (command, args) = draft.request().unwrap();
        assert_eq!(command, "runtime_control");
        assert_eq!(args["request"]["cmd"], "test_route");
        assert_eq!(args["request"]["host"], "files.example.com");
        assert_eq!(args["request"]["port"], 443);
        assert_eq!(args["request"]["network"], "tcp");
        assert!(args["request"].get("process").is_none());
        draft.port = "53".to_owned();
        draft.udp = true;
        draft.process = " dig ".to_owned();
        let args = draft.request().unwrap().1;
        assert_eq!(args["request"]["port"], 53);
        assert_eq!(args["request"]["network"], "udp");
        assert_eq!(args["request"]["process"], "dig");
        for bad in ["0", "70000", "http", "-1"] {
            draft.port = bad.to_owned();
            assert_eq!(
                draft.request().unwrap_err(),
                "rules.test.port_invalid",
                "{bad}"
            );
        }
    }

    #[test]
    fn the_answer_of_a_test_names_the_rule_the_route_and_what_it_leaves_out() {
        let answer = json!({
            "mode": "global",
            "test": {
                "rule_index": 0,
                "rule": "DOMAIN-SUFFIX,example.com",
                "chain": ["Proxy", "Node 1"],
                "outbound": "Node 1",
                "needs_address": true,
            },
        });
        let lines = read_test(&answer, Language::English);
        assert_eq!(lines[0], "Matched rule: DOMAIN-SUFFIX,example.com");
        assert_eq!(lines[1], "Route: Proxy \u{2192} Node 1");
        assert_eq!(lines.len(), 4);
        let plain = read_test(
            &json!({ "mode": "rule", "test": { "outbound": "DIRECT" } }),
            Language::English,
        );
        assert_eq!(plain, ["Matched rule: FINAL", "Route: DIRECT"]);
    }

    #[test]
    fn lists_of_data_and_devices_are_read_and_the_preset_follows_the_snapshot() {
        let lists = read_data_lists(
            &json!([{ "name": "geoip-cn", "url": "https://a.example/x" }, { "name": 1 }]),
        );
        assert_eq!(
            lists,
            [DataList {
                name: "geoip-cn".to_owned(),
                url: "https://a.example/x".to_owned()
            }]
        );
        let devices = read_devices(&json!([{ "address": "192.168.1.2", "name": "Printer" }]));
        assert_eq!(devices[0].name, "Printer");
        assert!(read_devices(&json!(null)).is_empty());
        assert_eq!(
            Preset::read(&json!({ "dnsPreset": "encrypted" })),
            Preset::Encrypted
        );
        assert_eq!(
            Preset::read(&json!({ "dnsPreset": "custom" })),
            Preset::Custom
        );
        assert_eq!(
            Preset::read(&json!({ "dnsPreset": "split" })),
            Preset::System
        );
        assert_eq!(Preset::read(&json!(null)), Preset::System);
        assert_eq!(Preset::Custom.args(), json!({ "preset": "custom" }));
    }

    #[test]
    fn the_custom_dns_text_goes_to_the_core_as_it_was_written() {
        let read = CustomDns::read(
            &json!({ "servers": "a = 192.0.2.1", "rules": "", "hosts": "h = 192.0.2.2", "fake_ip": true }),
        );
        assert!(read.fake_ip);
        assert_eq!(read.hosts, "h = 192.0.2.2");
        assert_eq!(
            read.args(),
            json!({ "text": { "servers": "a = 192.0.2.1", "rules": "", "hosts": "h = 192.0.2.2", "fake_ip": true } })
        );
        assert_eq!(CustomDns::read(&json!(null)), CustomDns::default());
    }

    #[test]
    fn every_sentence_of_the_page_has_wording_in_every_language() {
        let mut ids: Vec<&str> = vec![
            "rules.tabs",
            "rules.add",
            "rules.add.title",
            "rules.add.confirm",
            "rules.test",
            "rules.test.title",
            "rules.my_edit",
            "rules.my_edit.title",
            "rules.my_edit.note",
            "rules.my_edit.disabled",
            "rules.col.enabled",
            "rules.row.enable",
            "rules.save.changed",
            "rules.save.line_unread",
            "rules.my_rules",
            "rules.my_save",
            "rules.my_revert",
            "rules.inspector",
            "rules.search",
            "rules.list",
            "rules.count",
            "rules.count.filtered",
            "rules.empty.mine",
            "rules.empty.filter",
            "rules.col.kind",
            "rules.col.value",
            "rules.col.policy",
            "rules.col.hits",
            "rules.col.name",
            "rules.col.source",
            "rules.col.entries",
            "rules.col.updated",
            "rules.col.status",
            "rules.col.url",
            "rules.col.address",
            "rules.field.kind",
            "rules.field.value",
            "rules.field.policy",
            "rules.field.no_resolve",
            "rules.stat.hits",
            "rules.stat.last",
            "rules.remove",
            "rules.remove.confirm",
            "rules.inspector.none",
            "rules.value.empty",
            "rules.test_input",
            "rules.test.port",
            "rules.test.protocol",
            "rules.test.tcp",
            "rules.test.udp",
            "rules.test.process",
            "rules.test_run",
            "rules.test_result",
            "rules.test.note",
            "rules.test.matched",
            "rules.test.route",
            "rules.test.needs_address",
            "rules.test.mode_global",
            "rules.test.mode_direct",
            "rules.test.port_invalid",
            "rules.hits",
            "rules.hits_clear",
            "rules.hits.title",
            "rules.hits.empty",
            "rules.hits.offline",
            "rules.hits.unused",
            "rules.ago.seconds",
            "rules.ago.minutes",
            "rules.ago.hours",
            "rules.ago.days",
            "rules.import_warnings",
            "rules.rule_sets",
            "rules.rule_sets_update",
            "rules.sets.ok",
            "rules.sets.skipped",
            "rules.sets.missing",
            "rules.sets.never",
            "rules.empty.sets",
            "rules.source.remote",
            "rules.source.local",
            "rules.source.builtin",
            "rules.data_lists",
            "rules.data_lists.note",
            "rules.data_list_add",
            "rules.data_list_add.title",
            "rules.data.name",
            "rules.data.url",
            "rules.empty.data",
            "rules.device_names",
            "rules.device_names.note",
            "rules.device_add",
            "rules.device_add.title",
            "rules.device.address",
            "rules.device.name",
            "rules.empty.devices",
            "rules.row.remove",
            "rules.dns_preset",
            "rules.custom_dns",
            "rules.custom_dns.rules",
            "rules.custom_dns.hosts",
            "rules.custom_dns.note",
            "rules.custom_dns_save",
            "rules.fake_ip",
            "rules.fake_ip.note",
            "rules.saved",
            "rules.unavailable",
        ];
        ids.extend(Tab::ALL.map(Tab::wording));
        ids.extend(Preset::ALL.map(Preset::wording));
        ids.extend(Preset::ALL.map(Preset::note));
        for language in Language::ALL {
            for id in &ids {
                assert!(
                    client_strings::find(language, id).is_some_and(|text| !text.is_empty()),
                    "{id} in {}",
                    language.id()
                );
            }
        }
        assert_eq!(Tab::from_id("dns"), Some(Tab::Dns));
        assert_eq!(Tab::from_id("nowhere"), None);
    }

    #[test]
    fn the_demo_answers_what_the_page_asks() {
        let text = demo::answer("my_rules", &json!({})).unwrap();
        assert_eq!(Document::parse(&read_text(&text)).count(), 7);
        let hits = demo::answer(Hits::request().0, &Hits::request().1).unwrap();
        assert!(Hits::read(&hits).fits(&Document::parse(demo::TEXT)));
        let sets = demo::answer(RuleSets::request().0, &RuleSets::request().1).unwrap();
        assert_eq!(RuleSets::read(&sets).sets.len(), 2);
    }

    #[test]
    fn a_host_name_upstream_with_fake_ip_on_is_refused_in_the_interface_language() {
        let english = "servers line 2 (b) names its upstream by host name";
        let refusal = format!("error.dns_fake_ip_hostname: {english}\u{1f}2\u{1f}b");
        assert_eq!(
            dns_failure_text(Language::Chinese, &refusal),
            "第 2 行的服务器“b”使用了域名。开启 Fake-IP 后，请改写为 IP 地址，并用 server-name= 填写证书域名。"
        );
        assert_eq!(
            dns_failure_text(Language::TraditionalChinese, &refusal),
            "第 2 行的伺服器「b」使用了網域名稱。開啟 Fake-IP 後，請改寫為 IP 位址，並以 server-name= 填寫憑證網域名稱。"
        );
        assert_eq!(
            dns_failure_text(Language::English, &refusal),
            "Server \"b\" on line 2 uses a host name. With Fake-IP on, write it as an IP address and add server-name= for the certificate name."
        );
        // Any other refusal, an unknown code and a known one without its values stay as the core wrote them.
        assert_eq!(
            dns_failure_text(Language::Chinese, "hosts line 1 is wrong"),
            "hosts line 1 is wrong"
        );
        assert_eq!(
            dns_failure_text(Language::Chinese, "error.other: x"),
            "error.other: x"
        );
        let bare = format!("error.dns_fake_ip_hostname: {english}");
        assert_eq!(dns_failure_text(Language::Chinese, &bare), bare);
    }
}
