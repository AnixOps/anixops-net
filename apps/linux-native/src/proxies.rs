//! The proxies page without GTK: what the core says, read into what the page shows.
//!
//! Which nodes a search leaves, how they are split by subscription and what each node's last delay test
//! said is decided by the core (its `proxies` command, which is `client-view`'s `view.proxies` over its own
//! state), the same answer every window gets. This module reads that answer ([`Proxies::read`]) and turns
//! it into the page's rows and sentences ([`shown`]).

use client_strings::Language;
use serde_json::{json, Value};

/// What a node's last delay test said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delay {
    /// Never tested while this core ran.
    Untested,
    /// The test got no answer.
    Failed,
    /// Milliseconds, and whether that is fast.
    Answered { ms: u64, fast: bool },
}

/// The core's command that answers with the runtime state, which says whether all traffic leaves directly.
pub const SNAPSHOT: &str = "runtime_snapshot";

/// Whether the runtime state says that all traffic leaves directly (debug mode's egress).
pub fn read_direct_egress(snapshot: &Value) -> bool {
    snapshot.get("directEgress").and_then(Value::as_bool) == Some(true)
}

/// One node of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub protocol: String,
    /// The node in use.
    pub selected: bool,
    pub delay: Delay,
}

/// The nodes of one subscription, or (`group` `None`) those that belong to none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub group: Option<String>,
    /// Share links pasted into the client: the heading is this window's wording, not `group`, which is
    /// the core's own name for them.
    pub pasted: bool,
    pub nodes: Vec<Node>,
}

/// The node list as the proxies page needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proxies {
    /// How many nodes there are.
    pub total: u64,
    /// How many of them the search leaves.
    pub shown: u64,
    pub sections: Vec<Section>,
}

impl Proxies {
    /// The core's command that answers with the node list.
    pub const COMMAND: &'static str = "proxies";

    /// The arguments of [`Proxies::COMMAND`] and of [`Action::Test`] for a search.
    pub fn args(query: &str) -> Value {
        json!({ "query": query })
    }

    /// Reads the core's answer. What is missing reads as "no nodes".
    pub fn read(answer: &Value) -> Self {
        let text = |value: &Value, name: &str| {
            value
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let number = |name: &str| answer.get(name).and_then(Value::as_u64).unwrap_or(0);
        let node = |node: &Value| Node {
            id: text(node, "id"),
            label: text(node, "label"),
            protocol: text(node, "protocol"),
            selected: node
                .get("selected")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            delay: match node.get("delay").filter(|delay| delay.is_object()) {
                None => Delay::Untested,
                Some(delay) => match delay.get("ms").and_then(Value::as_u64) {
                    None => Delay::Failed,
                    Some(ms) => Delay::Answered {
                        ms,
                        fast: delay.get("tone").and_then(Value::as_str) == Some("fast"),
                    },
                },
            },
        };
        let sections = answer
            .get("sections")
            .and_then(Value::as_array)
            .map(|sections| {
                sections
                    .iter()
                    .map(|section| Section {
                        group: section
                            .get("group")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        pasted: section.get("pasted").and_then(Value::as_bool) == Some(true),
                        nodes: section
                            .get("nodes")
                            .and_then(Value::as_array)
                            .map(|nodes| nodes.iter().map(node).collect())
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            total: number("total"),
            shown: number("shown"),
            sections,
        }
    }
}

/// What the user asked for on this page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Import the subscription or share links at this location.
    Import(String),
    /// Test the delay of the nodes this search leaves.
    Test(String),
    /// Use the node with this id.
    Switch(String),
    /// Test the delay of exactly the node with this id.
    TestOne(String),
    /// Test every node and use the fastest.
    Fastest,
    /// Check whether the engine can run the profile.
    Check,
    /// Send all traffic directly (`true`), or through the node again (`false`).
    DirectEgress(bool),
    /// Download the subscription in use again.
    UpdateCurrent,
}

impl Action {
    /// The core's command and its arguments.
    pub fn ask(&self) -> (&'static str, Value) {
        match self {
            Action::Import(location) => ("import_subscription", json!({ "location": location })),
            Action::Test(query) => ("test_proxies", Proxies::args(query)),
            Action::Switch(id) => ("switch_node", json!({ "nodeId": id })),
            Action::TestOne(id) => ("test_node_delay", json!({ "nodeId": id })),
            Action::Fastest => ("select_fastest_node", json!({})),
            Action::Check => ("check_profile_runtime", json!({})),
            Action::DirectEgress(on) => ("set_direct_egress", json!({ "enabled": on })),
            Action::UpdateCurrent => ("update_subscription", json!({})),
        }
    }

    /// What the core's answer to this action says, in the window's language; empty when there is nothing to say
    /// (the node list shows the rest).
    pub fn said(&self, language: Language, answer: &Value) -> String {
        let param = |name: &str| {
            answer
                .get("params")
                .and_then(|params| params.get(name))
                .and_then(|value| match value {
                    Value::String(text) => Some(text.clone()),
                    Value::Number(number) => Some(number.to_string()),
                    _ => None,
                })
        };
        let code = answer.get("code").and_then(Value::as_str);
        match (self, code) {
            (Action::Fastest, Some("fastest.selected_delay")) => {
                match (param("node"), param("delay")) {
                    (Some(node), Some(delay)) => client_strings::format(
                        language,
                        "proxies.fastest.result",
                        &[node.as_str(), delay.as_str()],
                    ),
                    _ => String::new(),
                }
            }
            (Action::Check, Some("validate.supported")) => {
                match (param("supported"), param("total")) {
                    (Some(supported), Some(total)) => client_strings::format(
                        language,
                        "settings.validate.result",
                        &[supported.as_str(), total.as_str()],
                    ),
                    _ => String::new(),
                }
            }
            (Action::Fastest | Action::Check, _) => answer
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        }
    }

    /// What to send for this action. A file path to import is read here, as the user, and its content sent
    /// (`import_subscription_text`): the daemon runs as root and opens no path a window names. Why the file
    /// could not be read is in `language`.
    pub fn request(&self, language: Language) -> Result<(&'static str, Value), String> {
        match self {
            Action::Import(location) if is_file_path(location) => {
                let (name, content) = read_subscription_file(location.trim(), language)?;
                Ok((
                    "import_subscription_text",
                    json!({ "name": name, "content": content }),
                ))
            }
            _ => Ok(self.ask()),
        }
    }
}

/// The largest subscription file the window reads, as the core allows.
pub const MAX_SUBSCRIPTION_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Whether an import location is a file path: neither a link nor share links, which all carry `://`.
pub fn is_file_path(location: &str) -> bool {
    let location = location.trim();
    !location.is_empty() && !location.contains("://")
}

/// The file's name and content: only a regular file, at most [`MAX_SUBSCRIPTION_FILE_BYTES`]. `~/` is this
/// user's home.
pub fn read_subscription_file(
    location: &str,
    language: Language,
) -> Result<(String, String), String> {
    use std::io::Read;

    let path = match location.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map_or_else(
            || std::path::PathBuf::from(location),
            |home| std::path::PathBuf::from(home).join(rest),
        ),
        None => std::path::PathBuf::from(location),
    };
    let shown = path.display().to_string();
    let unreadable = |error: std::io::Error| {
        client_strings::format(
            language,
            "proxies.import.unreadable",
            &[&shown, &error.to_string()],
        )
    };
    let not_a_file = || client_strings::format(language, "proxies.import.not_file", &[&shown]);
    // Checked before opening: opening a FIFO would wait for a writer.
    if !std::fs::metadata(&path).map_err(unreadable)?.is_file() {
        return Err(not_a_file());
    }
    let file = std::fs::File::open(&path).map_err(unreadable)?;
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(not_a_file());
    }
    let mut content = String::new();
    file.take(MAX_SUBSCRIPTION_FILE_BYTES + 1)
        .read_to_string(&mut content)
        .map_err(unreadable)?;
    if content.len() as u64 > MAX_SUBSCRIPTION_FILE_BYTES {
        return Err(client_strings::format(
            language,
            "proxies.import.too_large",
            &[&shown],
        ));
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| shown.clone());
    Ok((name, content))
}

/// What the core has not finished yet. The three do not wait for each other: a node can be chosen while a
/// long list is still being tested.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Busy {
    pub importing: bool,
    pub testing: bool,
    pub switching: bool,
    pub checking: bool,
    pub egress: bool,
    pub updating: bool,
}

impl Busy {
    /// Notes that `action` was sent (`true`) or answered (`false`).
    pub fn set(&mut self, action: &Action, busy: bool) {
        match action {
            Action::Import(_) => self.importing = busy,
            Action::Test(_) | Action::TestOne(_) => self.testing = busy,
            Action::Switch(_) | Action::Fastest => self.switching = busy,
            Action::Check => self.checking = busy,
            Action::DirectEgress(_) => self.egress = busy,
            Action::UpdateCurrent => self.updating = busy,
        }
    }
}

/// How a delay is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Nothing to colour.
    Plain,
    Fast,
    Slow,
    Failed,
}

/// One node of the list as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Which run of nodes the row belongs to, counted from 0, and the heading over that run: the
    /// subscription's name.
    pub section: u32,
    pub heading: String,
    pub id: String,
    pub label: String,
    pub protocol: String,
    /// The delay for people; empty for a node that was never tested.
    pub delay: String,
    pub tone: Tone,
    /// The node in use.
    pub selected: bool,
    /// What the last delay test answered, in milliseconds; `None` for a node never tested or that did not answer.
    pub ms: Option<u64>,
}

impl Row {
    /// The row said in one breath, for a screen reader: the protocol, the delay, and whether it is in use.
    pub fn description(&self, language: Language) -> String {
        let mut parts = Vec::new();
        if !self.protocol.is_empty() {
            parts.push(self.protocol.as_str());
        }
        if !self.delay.is_empty() {
            parts.push(self.delay.as_str());
        }
        if self.selected {
            parts.push(client_strings::text(language, "proxies.selected"));
        }
        parts.join(", ")
    }
}

/// The page as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub rows: Vec<Row>,
    /// How many nodes there are, or how many of them the search leaves.
    pub count: String,
    /// What stands in place of the list when it has no rows.
    pub notice: Option<String>,
    /// Why the last thing the user asked for did not work, in the core's words.
    pub error: Option<String>,
    pub import: String,
    pub can_import: bool,
    pub test: String,
    pub can_test: bool,
    /// Whether a node can be chosen now.
    pub can_switch: bool,
    /// Whether the fastest node can be looked for and used now, and whether the profile can be checked.
    pub can_fastest: bool,
    pub can_check: bool,
    /// Whether all traffic can be sent directly, or through the node again, now.
    pub can_egress: bool,
    /// Whether the subscription in use can be downloaded again now (set by the window, which knows the subscriptions).
    pub can_update: bool,
    /// What the check of the profile or the choice of the fastest node said, in the window's language.
    pub result: Option<String>,
    /// The protocols the nodes have, each once, in the order they first appear (before the filter narrows them).
    pub protocols: Vec<String>,
}

impl Shown {
    /// The place of the node in use among the rows.
    pub fn selected(&self) -> Option<usize> {
        self.rows.iter().position(|row| row.selected)
    }
}

/// The page for what is known now. `proxies` is `None` while the core does not answer.
pub fn shown(
    language: Language,
    core_answers: bool,
    proxies: Option<&Proxies>,
    busy: Busy,
    failure: Option<&str>,
) -> Shown {
    let text = |id: &str| client_strings::text(language, id).to_owned();
    let mut rows = Vec::new();
    let sections = proxies
        .map(|proxies| proxies.sections.as_slice())
        .unwrap_or_default();
    // A subscription without nodes has no heading either.
    for (number, section) in sections
        .iter()
        .filter(|section| !section.nodes.is_empty())
        .enumerate()
    {
        let heading = if section.pasted {
            text("proxies.group.pasted")
        } else {
            section
                .group
                .clone()
                .unwrap_or_else(|| text("proxies.group.none"))
        };
        for node in &section.nodes {
            let (delay, tone) = match node.delay {
                Delay::Untested => (String::new(), Tone::Plain),
                Delay::Failed => (text("proxies.delay.failed"), Tone::Failed),
                Delay::Answered { ms, fast } => (
                    client_strings::format(
                        language,
                        "proxies.delay.ms",
                        &[ms.to_string().as_str()],
                    ),
                    if fast { Tone::Fast } else { Tone::Slow },
                ),
            };
            rows.push(Row {
                section: u32::try_from(number).unwrap_or(u32::MAX),
                heading: heading.clone(),
                id: node.id.clone(),
                label: node.label.clone(),
                protocol: node.protocol.clone(),
                delay,
                tone,
                selected: node.selected,
                ms: match node.delay {
                    Delay::Answered { ms, .. } => Some(ms),
                    _ => None,
                },
            });
        }
    }
    let count = match proxies {
        None => String::new(),
        Some(proxies) if proxies.shown == proxies.total => node_count(language, proxies.total),
        Some(proxies) => client_strings::format(
            language,
            "proxies.count.shown",
            &[
                proxies.shown.to_string().as_str(),
                proxies.total.to_string().as_str(),
            ],
        ),
    };
    let notice = match proxies {
        _ if !core_answers => Some(text("overview.no_core")),
        Some(proxies) if proxies.total == 0 => Some(text("proxies.empty")),
        Some(_) if rows.is_empty() => Some(text("proxies.no_match")),
        _ => None,
    };
    Shown {
        can_test: core_answers && !busy.testing && !rows.is_empty(),
        can_switch: core_answers && !busy.switching,
        can_fastest: core_answers && !busy.switching && !busy.testing && !rows.is_empty(),
        can_check: core_answers
            && !busy.checking
            && proxies.is_some_and(|proxies| proxies.total > 0),
        can_egress: core_answers && !busy.egress,
        can_update: false,
        result: None,
        protocols: protocols(&rows),
        rows,
        count,
        notice,
        error: failure.map(str::to_owned),
        import: text(if busy.importing {
            "proxies.importing"
        } else {
            "proxies.import"
        }),
        can_import: core_answers && !busy.importing,
        test: text(if busy.testing {
            "proxies.testing"
        } else {
            "proxies.test"
        }),
    }
}

/// The protocols the rows have, each once, in the order they first appear.
pub fn protocols(rows: &[Row]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for row in rows {
        if !row.protocol.is_empty() && !found.contains(&row.protocol) {
            found.push(row.protocol.clone());
        }
    }
    found
}

/// How the nodes are ordered within their subscription.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// As the core lists them.
    #[default]
    Default,
    /// By name.
    Name,
    /// By the last delay test, the fastest first; the nodes that were not tested or did not answer last.
    Delay,
}

impl Sort {
    /// The choices the page offers, in order, and the wording of each.
    pub const ALL: [(Sort, &'static str); 3] = [
        (Sort::Default, "proxies.sort.default"),
        (Sort::Name, "proxies.sort.name"),
        (Sort::Delay, "proxies.sort.delay"),
    ];
}

/// What narrows and orders the rows the core lists: the protocol the user chose (`None`: every protocol) and
/// the order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub protocol: Option<String>,
    pub sort: Sort,
}

/// `shown` narrowed to one protocol and ordered as the user chose. The subscriptions keep their order; only the
/// nodes within one are moved. The count follows the rows that are left.
pub fn arrange(language: Language, mut shown: Shown, view: &View) -> Shown {
    // A protocol no node has any more is not a filter.
    let protocol = view
        .protocol
        .as_ref()
        .filter(|protocol| shown.protocols.contains(protocol));
    let had_rows = !shown.rows.is_empty();
    if let Some(protocol) = protocol {
        shown.rows.retain(|row| &row.protocol == protocol);
        shown.count = node_count(
            language,
            u64::try_from(shown.rows.len()).unwrap_or(u64::MAX),
        );
        if had_rows && shown.rows.is_empty() {
            shown.notice = Some(client_strings::text(language, "proxies.no_match").to_owned());
        }
    }
    match view.sort {
        Sort::Default => {}
        Sort::Name => shown
            .rows
            .sort_by_cached_key(|row| (row.section, row.label.to_lowercase())),
        Sort::Delay => shown
            .rows
            .sort_by_key(|row| (row.section, row.ms.is_none(), row.ms)),
    }
    shown
}

/// "12 nodes", and "1 node" where the language tells one from many.
pub fn node_count(language: Language, nodes: u64) -> String {
    if nodes == 1 {
        client_strings::text(language, "proxies.count.one").to_owned()
    } else {
        client_strings::format(language, "proxies.count", &[nodes.to_string().as_str()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: Busy = Busy {
        importing: false,
        testing: false,
        switching: false,
        checking: false,
        egress: false,
        updating: false,
    };

    fn cases() -> Vec<Value> {
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../../crates/client-view/fixtures/cases.json"
        ))
        .unwrap();
        cases
            .into_iter()
            .filter(|case| case["command"] == "view.proxies")
            .collect()
    }

    #[test]
    fn one_node_is_not_many() {
        assert_eq!(node_count(Language::English, 1), "1 node");
        assert_eq!(node_count(Language::English, 0), "0 nodes");
        assert_eq!(node_count(Language::English, 12), "12 nodes");
        assert_eq!(node_count(Language::Chinese, 1), "1 个节点");
    }

    #[test]
    fn every_sample_answer_is_read() {
        let cases = cases();
        assert!(cases.len() >= 6, "the proxies samples are missing");
        for case in &cases {
            let answer = &case["answer"];
            let read = Proxies::read(answer);
            assert_eq!(Some(read.total), answer["total"].as_u64(), "{case}");
            assert_eq!(Some(read.shown), answer["shown"].as_u64(), "{case}");
            let sections = answer["sections"].as_array().unwrap();
            assert_eq!(read.sections.len(), sections.len(), "{case}");
            for (read, section) in read.sections.iter().zip(sections) {
                assert_eq!(read.group.as_deref(), section["group"].as_str(), "{case}");
                assert_eq!(Some(read.pasted), section["pasted"].as_bool(), "{case}");
                let nodes = section["nodes"].as_array().unwrap();
                assert_eq!(read.nodes.len(), nodes.len(), "{case}");
                for (read, node) in read.nodes.iter().zip(nodes) {
                    assert_eq!(Some(read.id.as_str()), node["id"].as_str(), "{case}");
                    assert_eq!(Some(read.label.as_str()), node["label"].as_str(), "{case}");
                    assert_eq!(Some(read.selected), node["selected"].as_bool(), "{case}");
                    let expected = match (&node["delay"], node["delay"]["ms"].as_u64()) {
                        (Value::Null, _) => Delay::Untested,
                        (_, None) => Delay::Failed,
                        (delay, Some(ms)) => Delay::Answered {
                            ms,
                            fast: delay["tone"] == "fast",
                        },
                    };
                    assert_eq!(read.delay, expected, "{case}");
                }
            }
        }
        // The first sample: two subscriptions and a node outside them, tested fast, slow and without answer.
        let all = Proxies::read(&cases[0]["answer"]);
        assert_eq!((all.total, all.shown), (4, 4));
        assert_eq!(
            all.sections
                .iter()
                .map(|section| (section.group.as_deref(), section.nodes.len()))
                .collect::<Vec<_>>(),
            [(Some("One"), 2), (Some("Two"), 1), (None, 1)]
        );
        assert_eq!(
            all.sections[0].nodes[0],
            Node {
                id: "a".to_owned(),
                label: "Tokyo".to_owned(),
                protocol: "trojan".to_owned(),
                selected: true,
                delay: Delay::Answered {
                    ms: 120,
                    fast: true
                },
            }
        );
        assert_eq!(
            all.sections[0].nodes[1].delay,
            Delay::Answered {
                ms: 800,
                fast: false
            }
        );
        assert_eq!(all.sections[1].nodes[0].delay, Delay::Failed);
        assert_eq!(all.sections[2].nodes[0].delay, Delay::Untested);
        assert_eq!(Proxies::read(&Value::Null), Proxies::default());
    }

    #[test]
    fn the_list_is_drawn_as_nodes_under_their_subscriptions() {
        let all = Proxies::read(&cases()[0]["answer"]);
        let page = shown(Language::English, true, Some(&all), IDLE, None);
        assert_eq!(page.count, "4 nodes");
        assert_eq!(page.notice, None);
        assert_eq!(
            page.rows[0],
            Row {
                section: 0,
                heading: "One".to_owned(),
                id: "a".to_owned(),
                label: "Tokyo".to_owned(),
                protocol: "trojan".to_owned(),
                delay: "120 ms".to_owned(),
                tone: Tone::Fast,
                selected: true,
                ms: Some(120),
            }
        );
        let drawn: Vec<(u32, &str, &str, Tone)> = page
            .rows
            .iter()
            .map(|row| {
                (
                    row.section,
                    row.heading.as_str(),
                    row.delay.as_str(),
                    row.tone,
                )
            })
            .collect();
        assert_eq!(
            drawn,
            [
                (0, "One", "120 ms", Tone::Fast),
                (0, "One", "800 ms", Tone::Slow),
                (1, "Two", "No answer", Tone::Failed),
                (2, "Nodes outside subscriptions", "", Tone::Plain),
            ]
        );
        assert_eq!(page.selected(), Some(0));
        assert!(page.can_import && page.can_test && page.can_switch);
        assert_eq!(
            (page.import.as_str(), page.test.as_str()),
            ("Import", "Test latency")
        );
        assert_eq!(
            page.rows[0].description(Language::English),
            "trojan, 120 ms, In use"
        );
        assert_eq!(page.rows[3].description(Language::English), "vless");

        let page = shown(Language::Chinese, true, Some(&all), IDLE, None);
        assert_eq!(page.count, "4 个节点");
        assert_eq!(page.rows[3].heading, "未归入订阅的节点");
        assert_eq!(
            page.rows[2].description(Language::Chinese),
            "shadowsocks, 超时"
        );
    }

    #[test]
    fn subscriptions_of_one_name_stay_apart_and_pasted_links_are_named_in_the_windows_language() {
        // Two subscriptions called "One", then links pasted into the client.
        let all = Proxies::read(&cases()[6]["answer"]);
        let headings = |language| -> Vec<(u32, String)> {
            shown(language, true, Some(&all), IDLE, None)
                .rows
                .iter()
                .map(|row| (row.section, row.heading.clone()))
                .collect()
        };
        assert_eq!(
            headings(Language::English),
            [
                (0, "One".to_owned()),
                (1, "One".to_owned()),
                (2, "Pasted links".to_owned()),
                (2, "Pasted links".to_owned()),
            ]
        );
        assert_eq!(headings(Language::Chinese)[3], (2, "粘贴的链接".to_owned()));
        assert_eq!(
            headings(Language::TraditionalChinese)[3],
            (2, "貼上的連結".to_owned())
        );
    }

    #[test]
    fn a_search_says_how_many_it_leaves_and_when_it_leaves_none() {
        let cases = cases();
        let some = Proxies::read(&cases[1]["answer"]);
        let page = shown(Language::English, true, Some(&some), IDLE, None);
        assert_eq!(page.count, "2 of 4 nodes");
        assert_eq!(page.notice, None);
        // The node in use is not among the ones the search leaves.
        assert_eq!(page.selected(), None);
        assert_eq!(
            page.rows.iter().map(|row| row.section).collect::<Vec<_>>(),
            [0, 1]
        );

        let none = Proxies::read(&cases[3]["answer"]);
        let page = shown(Language::English, true, Some(&none), IDLE, None);
        assert_eq!(page.count, "0 of 4 nodes");
        assert_eq!(page.notice.as_deref(), Some("No node matches the search."));
        assert!(page.rows.is_empty());
        assert!(!page.can_test);
        assert!(page.can_import);
    }

    #[test]
    fn without_nodes_or_without_the_core_the_page_says_so() {
        let empty = Proxies::default();
        let page = shown(Language::English, true, Some(&empty), IDLE, None);
        assert_eq!(page.count, "0 nodes");
        assert_eq!(
            page.notice.as_deref(),
            Some("No nodes. Nodes appear after a subscription is imported.")
        );
        assert!(page.can_import);
        assert!(!page.can_test);

        let page = shown(Language::English, false, None, IDLE, None);
        assert_eq!(page.count, "");
        assert_eq!(
            page.notice.as_deref(),
            Some("The core service is not running, so there is nothing to connect.")
        );
        assert!(!page.can_import && !page.can_test && !page.can_switch);

        // Answering, but the first answer has not come yet: nothing to say, nothing to test.
        let page = shown(Language::English, true, None, IDLE, None);
        assert_eq!(page.notice, None);
        assert!(page.can_import);
        assert!(!page.can_test);
    }

    #[test]
    fn what_the_core_is_busy_with_cannot_be_asked_again_and_the_rest_can() {
        let all = Proxies::read(&cases()[0]["answer"]);
        let mut busy = IDLE;
        busy.set(&Action::Import(String::new()), true);
        let page = shown(Language::English, true, Some(&all), busy, None);
        assert_eq!(
            (page.can_import, page.can_test, page.can_switch),
            (false, true, true)
        );
        assert_eq!(page.import, "Importing");

        busy.set(&Action::Test(String::new()), true);
        busy.set(&Action::Import(String::new()), false);
        let page = shown(Language::English, true, Some(&all), busy, None);
        assert_eq!(
            (page.can_import, page.can_test, page.can_switch),
            (true, false, true)
        );
        assert_eq!(
            (page.import.as_str(), page.test.as_str()),
            ("Import", "Testing")
        );

        busy.set(&Action::Switch(String::new()), true);
        let page = shown(Language::English, true, Some(&all), busy, None);
        assert_eq!(
            (page.can_import, page.can_test, page.can_switch),
            (true, false, false)
        );
        busy.set(&Action::Test(String::new()), false);
        busy.set(&Action::Switch(String::new()), false);
        assert_eq!(busy, IDLE);

        let page = shown(
            Language::English,
            true,
            Some(&all),
            IDLE,
            Some("the link gave no nodes"),
        );
        assert_eq!(page.error.as_deref(), Some("the link gave no nodes"));
    }

    #[test]
    fn actions_name_the_cores_commands() {
        assert_eq!(
            Action::Import("ss://x".to_owned()).ask(),
            ("import_subscription", json!({ "location": "ss://x" }))
        );
        assert_eq!(
            Action::Test("tokyo".to_owned()).ask(),
            ("test_proxies", json!({ "query": "tokyo" }))
        );
        assert_eq!(
            Action::Switch("a".to_owned()).ask(),
            ("switch_node", json!({ "nodeId": "a" }))
        );
    }

    /// The daemon opens no path a window names: the window reads the file as the user and sends what is in it.
    #[test]
    fn a_file_is_read_here_and_its_content_sent() {
        let dir =
            std::env::temp_dir().join(format!("anixops-net-preview-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nodes.txt");
        std::fs::write(&file, "ss://x").unwrap();
        let location = file.display().to_string();
        assert_eq!(
            Action::Import(format!("  {location} ")).request(Language::English),
            Ok((
                "import_subscription_text",
                json!({ "name": "nodes.txt", "content": "ss://x" })
            ))
        );
        // Links and share links still go as they are.
        assert_eq!(
            Action::Import("https://panel.test/s".to_owned()).request(Language::English),
            Ok((
                "import_subscription",
                json!({ "location": "https://panel.test/s" })
            ))
        );
        // A folder, a missing file and one past the limit say why, in the window's language.
        let folder = dir.display().to_string();
        assert_eq!(
            Action::Import(folder.clone()).request(Language::English),
            Err(format!("{folder} is not a file."))
        );
        assert!(Action::Import(dir.join("missing").display().to_string())
            .request(Language::English)
            .unwrap_err()
            .contains("could not be read"));
        let big = dir.join("big.txt");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(MAX_SUBSCRIPTION_FILE_BYTES + 1)
            .unwrap();
        assert!(Action::Import(big.display().to_string())
            .request(Language::English)
            .unwrap_err()
            .contains("larger than 16 MiB"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn row(section: u32, label: &str, protocol: &str, ms: Option<u64>) -> Row {
        Row {
            section,
            heading: String::new(),
            id: label.to_owned(),
            label: label.to_owned(),
            protocol: protocol.to_owned(),
            delay: String::new(),
            tone: Tone::Plain,
            selected: false,
            ms,
        }
    }

    fn page(rows: Vec<Row>) -> Shown {
        let all = Proxies::read(&cases()[0]["answer"]);
        let mut page = shown(Language::English, true, Some(&all), IDLE, None);
        page.protocols = protocols(&rows);
        page.rows = rows;
        page
    }

    #[test]
    fn rows_are_narrowed_to_one_protocol() {
        let rows = vec![
            row(0, "One", "ss", None),
            row(0, "Two", "trojan", None),
            row(1, "Three", "ss", None),
        ];
        let view = View {
            protocol: Some("ss".to_owned()),
            sort: Sort::Default,
        };
        let narrowed = arrange(Language::English, page(rows.clone()), &view);
        assert_eq!(narrowed.count, "2 nodes");
        assert_eq!(
            narrowed
                .rows
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            ["One", "Three"]
        );
        assert_eq!(narrowed.protocols, ["ss", "trojan"]);
        // A protocol that no node has any more narrows nothing.
        let gone = View {
            protocol: Some("vmess".to_owned()),
            sort: Sort::Default,
        };
        assert_eq!(arrange(Language::English, page(rows), &gone).rows.len(), 3);
    }

    #[test]
    fn rows_are_ordered_within_their_subscription() {
        let rows = vec![
            row(0, "b", "ss", Some(90)),
            row(0, "a", "ss", None),
            row(0, "c", "ss", Some(20)),
            row(1, "z", "ss", Some(5)),
        ];
        let labels = |sort| {
            arrange(
                Language::English,
                page(rows.clone()),
                &View {
                    protocol: None,
                    sort,
                },
            )
            .rows
            .iter()
            .map(|row| row.label.clone())
            .collect::<Vec<_>>()
        };
        assert_eq!(labels(Sort::Default), ["b", "a", "c", "z"]);
        assert_eq!(labels(Sort::Name), ["a", "b", "c", "z"]);
        assert_eq!(labels(Sort::Delay), ["c", "b", "a", "z"]);
    }

    #[test]
    fn node_actions_name_the_cores_commands() {
        assert_eq!(
            Action::TestOne("n1".to_owned()).ask(),
            ("test_node_delay", json!({ "nodeId": "n1" }))
        );
        assert_eq!(Action::Fastest.ask().0, "select_fastest_node");
        assert_eq!(Action::Check.ask().0, "check_profile_runtime");
        assert_eq!(
            Action::DirectEgress(true).ask(),
            ("set_direct_egress", json!({ "enabled": true }))
        );
        assert_eq!(Action::UpdateCurrent.ask().0, "update_subscription");
        let fastest = json!({
            "code": "fastest.selected_delay",
            "params": { "node": "Tokyo", "delay": "45 ms" },
        });
        assert_eq!(
            Action::Fastest.said(Language::English, &fastest),
            "Switched to the fastest node, Tokyo (45 ms)."
        );
        assert_eq!(
            Action::Test(String::new()).said(Language::English, &fastest),
            ""
        );
    }
}
