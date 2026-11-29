//! The mesh page without GTK: what the core says, read into what the page shows.
//!
//! This mirrors `apps/windows-native/src/AnixOps.Net.Presentation/Mesh.cs` item by item. The core's answer to
//! `mesh_status` is kept whole ([`Status::raw`]) because the shared `view.mesh_*` questions take it as their
//! argument; what the members, notices and entry mean is decided by the shared layer (`client-view`), and
//! nothing is worked out here that it already works out. A field that is missing is not inferred: the element
//! that would show it is not shown. The shared layer gives ids (a notice's id, a mark's id, a latency's tone)
//! and the sentences are the catalogue's, by id.

use client_strings::Language;
use serde_json::{json, Map, Value};

/// What stands where a number is not known.
pub const UNKNOWN: &str = crate::overview::UNKNOWN;

/// How the page can reach the core service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Still looking for the service.
    Connecting,
    /// The service does not answer.
    Unavailable,
    /// The service answers.
    Connected,
}

/// The colour family of a dot or a line of text. Colour is only for status: roles and kinds are not coloured
/// ([`Tone::Accent`] is drawn without a colour class); the window maps the others to the system's status colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Nothing to say: off, unknown, timed out.
    Neutral,
    /// Roles, kinds: a label, not a status.
    Accent,
    /// Joined, online, fast.
    Good,
    /// Under way.
    Info,
    /// Needs a look: partly unreachable, slow, no forward secrecy.
    Warning,
    /// Failed, unreachable, unencrypted.
    Danger,
}

/// One short label with its tone: a role, a mark, a kind of subnet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub tone: Tone,
}

// ---------------------------------------------------------------------------------------------------------------
// What the core says.

/// The network the status snapshot names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub id: String,
    /// What it is called; the id when the snapshot gives no name.
    pub name: String,
    /// `joined`, `joining`, `partial`, `not_joined` or `failed`.
    pub state: String,
    /// `forward_secrecy`, `standard` or `none`; `None` when not said.
    pub security: Option<String>,
    /// While joining: `connecting`, `assigning_address` or `measuring_regions`.
    pub joining_stage: Option<String>,
    /// While joining: the peers connected so far.
    pub peers_connected: Option<i64>,
}

/// This device in the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelfInfo {
    pub name: Option<String>,
    pub domain: Option<String>,
    pub address: Option<String>,
    pub region: Option<String>,
    pub region_state: Option<String>,
    pub region_border: Option<String>,
}

/// The core's answer to `mesh_status`: whether the core has a mesh at all, the network and this device.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// The core has a mesh. This decides whether the sidebar shows the entry.
    pub available: bool,
    pub network: Option<Network>,
    pub own: Option<SelfInfo>,
    /// The snapshot as the core gave it.
    pub raw: Value,
}

impl Status {
    /// The core's command that forwards a request to the mesh engine.
    pub const COMMAND: &'static str = "runtime_control";
    /// The core's command that joins or leaves a saved network.
    pub const JOIN_COMMAND: &'static str = "set_mesh_joined";

    /// The arguments of [`Status::COMMAND`] for the status snapshot.
    pub fn args() -> Value {
        json!({ "request": { "cmd": "mesh_status" } })
    }

    /// The arguments of [`Status::JOIN_COMMAND`].
    pub fn join_args(network: &str, joined: bool) -> Value {
        json!({ "network": network, "joined": joined })
    }

    /// Reads the answer. A core without a mesh refuses the command, or answers `{"ok": false}` or
    /// `"available": false`: all of these read as "not available". A snapshot without the field is available.
    pub fn read(answer: &Value) -> Self {
        let refused = !answer.is_object()
            || member(answer, "ok") == Some(&Value::Bool(false))
            || member(answer, "available") == Some(&Value::Bool(false));
        if refused {
            return Self {
                available: false,
                network: None,
                own: None,
                raw: if answer.is_object() {
                    answer.clone()
                } else {
                    Value::Null
                },
            };
        }
        let network = member(answer, "network")
            .filter(|found| found.is_object())
            .map(|found| {
                let id = text(found, "id").unwrap_or_default();
                let joining = member(found, "joining");
                Network {
                    name: text(found, "name").unwrap_or_else(|| id.clone()),
                    id,
                    state: text(found, "state").unwrap_or_else(|| "not_joined".to_owned()),
                    security: text(found, "security"),
                    joining_stage: joining.and_then(|stage| text(stage, "stage")),
                    peers_connected: joining.and_then(|peers| int(peers, "peersConnected")),
                }
            });
        let own = member(answer, "self")
            .filter(|own| own.is_object())
            .map(|own| SelfInfo {
                name: text(own, "name"),
                domain: text(own, "domain"),
                address: text(own, "address"),
                region: text(own, "region"),
                region_state: text(own, "regionState"),
                region_border: member(own, "regionBasis").and_then(|basis| text(basis, "border")),
            });
        Self {
            available: true,
            network,
            own,
            raw: answer.clone(),
        }
    }

    /// The error code of a refused command (`{"ok": false, "error": {"code": …}}`), or `None` when it was taken.
    pub fn refusal_code(answer: &Value) -> Option<String> {
        if member(answer, "ok") != Some(&Value::Bool(false)) {
            return None;
        }
        Some(
            member(answer, "error")
                .and_then(|error| text(error, "code"))
                .unwrap_or_else(|| "other".to_owned()),
        )
    }
}

/// What the list of members is asked to show: grouping, filter, order and search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// `region`, `role` or `none`.
    pub group_by: &'static str,
    /// `all`, `online`, `unreachable`, `gateway`, `host`, `border` or `custom_path`.
    pub filter: &'static str,
    /// `name`, `latency` or `address`.
    pub sort: &'static str,
    /// What was typed into the search box.
    pub search: String,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            group_by: "region",
            filter: "all",
            sort: "name",
            search: String::new(),
        }
    }
}

impl Query {
    /// The groupings, in the order of their menu.
    pub const GROUP_BYS: [&'static str; 3] = ["region", "role", "none"];
    /// The filters, in the order of their menu.
    pub const FILTERS: [&'static str; 7] = [
        "all",
        "online",
        "unreachable",
        "gateway",
        "host",
        "border",
        "custom_path",
    ];
    /// The orders, in the order of their menu.
    pub const SORTS: [&'static str; 3] = ["name", "latency", "address"];

    /// Whether anything narrows the list down.
    pub fn narrowed(&self) -> bool {
        !self.search.trim().is_empty() || self.filter != "all"
    }

    /// The arguments of [`Members::COMMAND`] for this status.
    pub fn args(&self, status: &Value) -> Value {
        json!({
            "status": status,
            "groupBy": self.group_by,
            "filter": self.filter,
            "sort": self.sort,
            "query": self.search,
            "devices": [],
        })
    }
}

/// The entry (`view.mesh_entry`): what the sidebar and the page header count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub available: bool,
    pub network: Option<String>,
    pub state: String,
    pub security: Option<String>,
    /// Other members online.
    pub online: i64,
    /// Other members.
    pub total: i64,
    /// A notice stands.
    pub attention: bool,
}

impl Entry {
    /// The shared question.
    pub const COMMAND: &'static str = "view.mesh_entry";

    /// The arguments of [`Entry::COMMAND`] and of [`Notice::COMMAND`].
    pub fn args(status: &Value) -> Value {
        json!({ "status": status })
    }

    /// Reads the answer.
    pub fn read(answer: &Value) -> Self {
        Self {
            available: member(answer, "available") == Some(&Value::Bool(true)),
            network: text(answer, "network"),
            state: text(answer, "state").unwrap_or_else(|| "not_joined".to_owned()),
            security: text(answer, "security"),
            online: int(answer, "online").unwrap_or(0),
            total: int(answer, "total").unwrap_or(0),
            attention: member(answer, "attention") == Some(&Value::Bool(true)),
        }
    }
}

/// One banner of the page (`view.mesh_notices`): an id and the values that fill its sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Names the sentence (`mesh.notice.…`); the catalogue has an entry of the same id.
    pub id: String,
    /// Identifies the notice across answers.
    pub key: String,
    /// What fills the sentence, in order.
    pub values: Vec<Value>,
    /// The one button it offers, or `None`.
    pub action: Option<String>,
    /// Whether it asks for one system notification.
    pub notify: bool,
}

impl Notice {
    /// The shared question; the arguments are those of [`Entry::args`].
    pub const COMMAND: &'static str = "view.mesh_notices";

    /// Reads the answer, a list.
    pub fn read(answer: &Value) -> Vec<Notice> {
        answer
            .as_array()
            .map(|notices| {
                notices
                    .iter()
                    .map(|notice| Notice {
                        id: text(notice, "id").unwrap_or_default(),
                        key: text(notice, "key").unwrap_or_default(),
                        values: list(notice, "values"),
                        action: text(notice, "action"),
                        notify: member(notice, "notify") == Some(&Value::Bool(true)),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Something a row unfolds into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// `vm`, `subnet` or `device`.
    pub kind: String,
    pub name: String,
    pub address: Option<String>,
    pub domain: Option<String>,
    /// The search found it here.
    pub matched: bool,
}

/// One member of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub id: String,
    pub name: String,
    pub own: bool,
    pub role: Option<String>,
    pub state: String,
    pub address: Option<String>,
    pub domain: Option<String>,
    pub connection: String,
    pub hops: i64,
    pub transport: Option<String>,
    pub latency_ms: Option<i64>,
    pub tone: Option<String>,
    pub contains_noun: Option<String>,
    pub contains_count: i64,
    pub children: Vec<Child>,
    pub visible_children: i64,
    pub open: bool,
    pub marks: Vec<String>,
}

/// A summary range of another region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub display: String,
    pub kind: String,
    pub state: String,
    pub latency_ms: Option<i64>,
}

/// Another region as one line (`groups[].summary`).
#[derive(Clone, Debug, PartialEq)]
pub struct RegionSummary {
    /// `ok`, `detour` or `down`.
    pub state: String,
    /// The border member traffic leaves through.
    pub exit_border: Option<String>,
    /// The region a detour goes through (a code).
    pub via: Option<String>,
    pub latency_ms: Option<i64>,
    /// The link's loss as a ratio, only where the link reports it.
    pub loss: Option<f64>,
    pub ranges: Vec<Range>,
}

/// The worst thing in a group: `unreachable` members or `fallback` paths, and how many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worst {
    pub state: String,
    pub count: i64,
}

/// The cross-region link to a group's region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupLink {
    pub latency_ms: Option<i64>,
    pub via: Option<String>,
}

/// One group of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// A region code or a role; `None` for the single group of "no grouping".
    pub key: Option<String>,
    pub count: i64,
    /// Whether it opens unfolded.
    pub open: bool,
    pub worst: Option<Worst>,
    pub link: Option<GroupLink>,
    pub summary: Option<RegionSummary>,
    pub rows: Vec<MemberRow>,
}

/// The list of members (`view.mesh_members`).
#[derive(Clone, Debug, PartialEq)]
pub struct Members {
    /// What the answer grouped by.
    pub group_by: String,
    pub groups: Vec<Group>,
    /// This device's domain, when only the list knows it.
    pub own_domain: Option<String>,
}

impl Members {
    /// The shared question; the arguments are those of [`Query::args`].
    pub const COMMAND: &'static str = "view.mesh_members";

    /// Reads the answer.
    pub fn read(answer: &Value) -> Self {
        let groups = list(answer, "groups")
            .iter()
            .map(|group| {
                let worst = member(group, "worst")
                    .filter(|worst| worst.is_object())
                    .map(|worst| Worst {
                        state: text(worst, "state").unwrap_or_default(),
                        count: int(worst, "count").unwrap_or(0),
                    });
                let link = member(group, "link")
                    .filter(|link| link.is_object())
                    .map(|link| GroupLink {
                        latency_ms: int(link, "latencyMs"),
                        via: text(link, "via"),
                    });
                let summary = member(group, "summary")
                    .filter(|summary| summary.is_object())
                    .map(|summary| RegionSummary {
                        state: text(summary, "state").unwrap_or_else(|| "ok".to_owned()),
                        exit_border: member(summary, "exitBorder").and_then(border_name),
                        via: text(summary, "via"),
                        latency_ms: int(summary, "latencyMs"),
                        loss: member(summary, "loss").and_then(Value::as_f64),
                        ranges: list(summary, "subnets")
                            .iter()
                            .map(|range| Range {
                                display: text(range, "display")
                                    .or_else(|| text(range, "cidr"))
                                    .unwrap_or_default(),
                                kind: text(range, "kind").unwrap_or_else(|| "summary".to_owned()),
                                state: text(range, "state").unwrap_or_else(|| "ok".to_owned()),
                                latency_ms: int(range, "latencyMs"),
                            })
                            .collect(),
                    });
                Group {
                    key: text(group, "key"),
                    count: int(group, "count").unwrap_or(0),
                    open: member(group, "open") == Some(&Value::Bool(true)),
                    worst,
                    link,
                    summary,
                    rows: list(group, "rows").iter().map(read_row).collect(),
                }
            })
            .collect();
        Self {
            group_by: text(answer, "groupBy").unwrap_or_else(|| "none".to_owned()),
            groups,
            own_domain: text(answer, "ownDomain"),
        }
    }
}

fn read_row(row: &Value) -> MemberRow {
    let contains = member(row, "contains");
    MemberRow {
        id: text(row, "id").unwrap_or_default(),
        name: text(row, "name").unwrap_or_default(),
        own: member(row, "self") == Some(&Value::Bool(true)),
        role: text(row, "role"),
        state: text(row, "state").unwrap_or_default(),
        address: text(row, "address"),
        domain: text(row, "domain"),
        connection: text(row, "connection").unwrap_or_else(|| "unreachable".to_owned()),
        hops: int(row, "hops").unwrap_or(0),
        transport: text(row, "transport"),
        latency_ms: int(row, "latencyMs"),
        tone: text(row, "tone"),
        contains_noun: contains.and_then(|contains| text(contains, "noun")),
        contains_count: contains
            .and_then(|contains| int(contains, "count"))
            .unwrap_or(0),
        children: list(row, "children")
            .iter()
            .map(|child| Child {
                kind: text(child, "kind").unwrap_or_else(|| "subnet".to_owned()),
                name: text(child, "name").unwrap_or_default(),
                address: text(child, "address"),
                domain: text(child, "domain"),
                matched: member(child, "match") == Some(&Value::Bool(true)),
            })
            .collect(),
        visible_children: int(row, "visibleChildren").unwrap_or(0),
        open: member(row, "open") == Some(&Value::Bool(true)),
        marks: list(row, "marks")
            .iter()
            .filter_map(|mark| mark.as_str().map(str::to_owned))
            .collect(),
    }
}

/// Everything the page asked the core for in one round.
#[derive(Clone, Debug, PartialEq)]
pub struct Answers {
    pub status: Status,
    pub entry: Entry,
    pub members: Members,
    pub notices: Vec<Notice>,
}

// ---------------------------------------------------------------------------------------------------------------
// What is drawn, every sentence ready.

/// A child of an expanded row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildShown {
    /// `vm`, `subnet` or `device`: picks the picture.
    pub kind: String,
    pub name: String,
    pub detail: Option<String>,
    pub matched: bool,
}

/// One member row of the compact table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowShown {
    /// The member's id: what the page remembers an unfolded row by.
    pub id: String,
    pub name: String,
    /// The full text of the name cell: name and internal domain name.
    pub tooltip: String,
    /// The status dot.
    pub state: Tone,
    /// The role, then the marks.
    pub tags: Vec<Tag>,
    /// "2 subnets", "3 VMs", or `None`.
    pub contains: Option<String>,
    /// The virtual address, or the unknown mark.
    pub address: String,
    pub connection: String,
    /// TCP or UDP, or the unknown mark.
    pub transport: String,
    /// The number, the timeout word or the unknown mark: the unit is in the column header.
    pub latency: String,
    pub latency_tone: Tone,
    /// Whether it unfolds by itself (the search found something inside).
    pub open: bool,
    pub children: Vec<ChildShown>,
    /// How many children show before "N more".
    pub visible: usize,
    /// "N more", or `None` when all show.
    pub remaining: Option<String>,
}

/// A summary range under another region's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeShown {
    pub text: String,
    pub kind: Option<Tag>,
    pub state: Tone,
    pub latency: String,
    pub latency_tone: Tone,
}

/// Another region as one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryShown {
    /// The word: reachable, detoured, down.
    pub state: String,
    pub state_tone: Tone,
    /// "Via Asia Pacific" while detoured, else `None`.
    pub via: Option<String>,
    /// The number or the unknown mark.
    pub latency: String,
    pub latency_tone: Tone,
    /// "Exit border x · Loss 1.2%", or `None`.
    pub detail: Option<String>,
    pub ranges: Vec<RangeShown>,
}

/// One group of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupShown {
    /// What the page remembers it unfolded or folded by.
    pub key: String,
    /// The region or role; `None` when the list is not grouped.
    pub title: Option<String>,
    /// "4 members".
    pub count: Option<String>,
    /// Cross-region link, latency and the worst thing in it, or `None`.
    pub detail: Option<String>,
    /// Unfolded by default.
    pub open: bool,
    /// Present for another region: its one line replaces the header.
    pub summary: Option<SummaryShown>,
    pub rows: Vec<RowShown>,
}

/// The list of members as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MembersShown {
    pub groups: Vec<GroupShown>,
    /// Why there is nothing to list, or `None`.
    pub empty: Option<String>,
    /// The network is still being joined and has no members to list yet: the page draws skeleton rows in their
    /// place (docs/mesh-ui.md, "Status"), and no sentence for an empty list.
    pub loading: bool,
}

/// A banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeShown {
    /// Identifies it across rounds.
    pub key: String,
    pub text: String,
    /// The raw detail of a failure (a port, a network), or `None`.
    pub detail: Option<String>,
    /// The button the notice offers, for the notices docs/mesh-ui.md gives an action to.
    pub action: Option<NoticeAction>,
}

/// What a banner's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    /// 「网络设置」: the network's settings.
    NetworkSettings,
}

impl NoticeAction {
    /// The action the shared layer names, if the docs give it a button here. `take_over` and `request_region`
    /// belong to a confirmation page and to the region row, which are not banners.
    pub fn read(action: Option<&str>) -> Option<Self> {
        match action {
            Some("network_settings") => Some(Self::NetworkSettings),
            _ => None,
        }
    }

    /// The id of the button's label in the catalogue.
    pub fn label_id(self) -> &'static str {
        match self {
            Self::NetworkSettings => "mesh.action.network_settings",
        }
    }
}

/// The header block of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderShown {
    pub name: String,
    /// "Joined · 3/4 online".
    pub status: String,
    /// The dot in front of it.
    pub status_tone: Tone,
    /// The encryption mode's word, or `None` when the snapshot does not say.
    pub security: Option<String>,
    /// Danger for unencrypted, warning for no forward secrecy.
    pub security_tone: Tone,
    pub domain: Option<String>,
    pub address: Option<String>,
    /// "Europe · Lowest latency to fra-border", or `None`.
    pub region: Option<String>,
    /// Whether the join switch is on.
    pub joined: bool,
}

/// What stands in place of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    /// Waiting for the service or for its first answer.
    Waiting,
    /// The service does not answer, or the core has no mesh.
    Message,
    /// The core has a mesh and no network is saved.
    NoNetwork,
    /// A network: header, notices and members.
    Network,
}

/// The page as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub kind: PageKind,
    /// The sentence for [`PageKind::Message`] and [`PageKind::NoNetwork`].
    pub message: String,
    /// The line that says the data is made up, or `None`.
    pub demo: Option<String>,
    pub header: Option<HeaderShown>,
    /// The banners, in order.
    pub notices: Vec<NoticeShown>,
    /// Why the last press of the join switch did not work, or `None`.
    pub refusal: Option<String>,
    pub members: Option<MembersShown>,
}

/// The notices that belong to the region row of the own-device segment (a later step), not to the banners.
const REGION_NOTICES: [&str; 2] = [
    "mesh.notice.region_rejected",
    "mesh.notice.region_suggestion",
];

/// Works out what the page draws.
///
/// `unavailable` is set when the core said it has no mesh; `refusal` is the error code of the last refused press.
pub fn shown(
    language: Language,
    link: Link,
    demo: bool,
    answers: Option<&Answers>,
    unavailable: bool,
    query: &Query,
    refusal: Option<&str>,
) -> Shown {
    let words = Words(language);
    let note = demo.then(|| words.get("mesh.demo"));
    if link != Link::Connected {
        let id = if link == Link::Unavailable {
            "core.unavailable"
        } else {
            "core.connecting"
        };
        return plain(PageKind::Message, words.get(id), note);
    }
    let Some(answers) = answers else {
        return if unavailable {
            plain(
                PageKind::Message,
                words.get("mesh.failure.unsupported"),
                note,
            )
        } else {
            plain(PageKind::Waiting, String::new(), note)
        };
    };
    let status = &answers.status;
    if !status.available {
        return plain(
            PageKind::Message,
            words.get("mesh.failure.unsupported"),
            note,
        );
    }
    let Some(network) = &status.network else {
        return plain(PageKind::NoNetwork, words.get("mesh.empty"), note);
    };
    let notices = answers
        .notices
        .iter()
        .filter(|notice| !REGION_NOTICES.contains(&notice.id.as_str()))
        .map(|notice| NoticeShown {
            key: notice.key.clone(),
            text: notice_text(&words, notice),
            detail: notice_detail(notice),
            action: NoticeAction::read(notice.action.as_deref()),
        })
        .collect();
    Shown {
        kind: PageKind::Network,
        message: String::new(),
        demo: note,
        header: Some(header(
            &words,
            network,
            status.own.as_ref(),
            &answers.entry,
            answers.members.own_domain.as_deref(),
        )),
        notices,
        refusal: refusal.map(|code| failure(&words, Some(code))),
        members: Some(joining_members(
            network,
            members_shown(&words, &answers.members, query),
        )),
    }
}

/// While the network is being joined and nothing is listed yet, the list is loading and not empty.
fn joining_members(network: &Network, mut members: MembersShown) -> MembersShown {
    if network.state == "joining" && members.groups.is_empty() {
        members.loading = true;
        members.empty = None;
    }
    members
}

fn plain(kind: PageKind, message: String, demo: Option<String>) -> Shown {
    Shown {
        kind,
        message,
        demo,
        header: None,
        notices: Vec::new(),
        refusal: None,
        members: None,
    }
}

fn header(
    words: &Words,
    network: &Network,
    own: Option<&SelfInfo>,
    entry: &Entry,
    own_domain: Option<&str>,
) -> HeaderShown {
    let state = network.state.as_str();
    let joining = state == "joining";
    let word = state_word(words, state);
    let line = if state == "joining"
        && network.joining_stage.as_deref() == Some("connecting")
        && network.peers_connected.is_some()
    {
        words.fmt(
            "mesh.joining.peers",
            &[&network.peers_connected.unwrap_or(0).to_string()],
        )
    } else if let Some(stage) = (state == "joining")
        .then(|| joining_stage(words, network.joining_stage.as_deref()))
        .flatten()
    {
        stage
    } else if matches!(state, "joined" | "partial") {
        words.fmt(
            "mesh.status.online",
            &[&word, &entry.online.to_string(), &entry.total.to_string()],
        )
    } else {
        word
    };
    let region = own.and_then(|own| {
        own.region.as_deref().map(|code| {
            region_line(
                words,
                code,
                own.region_state.as_deref(),
                own.region_border.as_deref(),
            )
        })
    });
    HeaderShown {
        name: network.name.clone(),
        status: line,
        status_tone: state_tone(state),
        security: security(words, network.security.as_deref()),
        security_tone: security_tone(network.security.as_deref()),
        // While the device is still joining it has neither: the dash of what is missing, not an old or a guessed value.
        domain: own
            .and_then(|own| own.domain.clone())
            .or_else(|| own_domain.map(str::to_owned))
            .or_else(|| joining.then(|| UNKNOWN.to_owned())),
        address: own
            .and_then(|own| own.address.clone())
            .or_else(|| joining.then(|| UNKNOWN.to_owned())),
        region,
        joined: matches!(state, "joined" | "joining" | "partial"),
    }
}

fn members_shown(words: &Words, members: &Members, query: &Query) -> MembersShown {
    let groups: Vec<GroupShown> = members
        .groups
        .iter()
        .map(|group| group_shown(words, &members.group_by, group))
        .collect();
    let empty = groups.is_empty().then(|| {
        words.get(if query.narrowed() {
            "mesh.members.no_match"
        } else {
            "mesh.members.empty"
        })
    });
    MembersShown {
        groups,
        empty,
        loading: false,
    }
}

fn group_shown(words: &Words, group_by: &str, group: &Group) -> GroupShown {
    let key = group.key.clone().unwrap_or_default();
    let rows: Vec<RowShown> = group.rows.iter().map(|row| row_shown(words, row)).collect();
    if group_by == "none" {
        return GroupShown {
            key,
            title: None,
            count: None,
            detail: None,
            open: true,
            summary: None,
            rows,
        };
    }
    let title = if group_by == "role" {
        role(words, Some(key.as_str())).unwrap_or_else(|| key.clone())
    } else {
        region_name(words, Some(key.as_str()))
    };
    if let Some(summary) = &group.summary {
        return GroupShown {
            key,
            title: Some(title),
            count: None,
            detail: None,
            open: group.open,
            summary: Some(summary_shown(words, summary)),
            rows,
        };
    }
    let mut detail = Vec::new();
    if let Some(link) = &group.link {
        if let Some(via) = &link.via {
            detail.push(words.fmt("mesh.link.via", &[&region_name(words, Some(via.as_str()))]));
        }
        if let Some(ms) = link.latency_ms {
            detail.push(words.fmt("proxies.delay.ms", &[&ms.to_string()]));
        }
    }
    if let Some(worst) = &group.worst {
        let id = if worst.state == "unreachable" {
            "mesh.worst.unreachable"
        } else {
            "mesh.worst.fallback"
        };
        detail.push(words.fmt(id, &[&worst.count.to_string()]));
    }
    GroupShown {
        key,
        title: Some(title),
        count: Some(words.fmt("mesh.count", &[&group.count.to_string()])),
        detail: (!detail.is_empty()).then(|| detail.join(" · ")),
        open: group.open,
        summary: None,
        rows,
    }
}

/// Another region's line: its name's state, the way out, the latency and, where the link reports it, the loss.
pub fn summary_shown(words: &Words, summary: &RegionSummary) -> SummaryShown {
    let mut detail = Vec::new();
    if let Some(border) = &summary.exit_border {
        detail.push(words.fmt("mesh.link.exit", &[border]));
    }
    if let Some(loss) = summary.loss {
        detail.push(words.fmt("mesh.link.loss", &[&loss_text(loss)]));
    }
    SummaryShown {
        state: link_state(words, &summary.state),
        state_tone: link_tone(&summary.state),
        via: if summary.state == "detour" {
            summary
                .via
                .as_deref()
                .map(|via| words.fmt("mesh.link.via", &[&region_name(words, Some(via))]))
        } else {
            None
        },
        latency: summary
            .latency_ms
            .map_or_else(|| UNKNOWN.to_owned(), |ms| ms.to_string()),
        latency_tone: latency_tone(summary.latency_ms),
        detail: (!detail.is_empty()).then(|| detail.join(" · ")),
        ranges: summary
            .ranges
            .iter()
            .map(|range| RangeShown {
                text: range.display.clone(),
                kind: kind(words, &range.kind).map(|text| Tag {
                    text,
                    tone: Tone::Accent,
                }),
                state: if range.state == "ok" {
                    Tone::Good
                } else {
                    Tone::Danger
                },
                latency: range
                    .latency_ms
                    .map_or_else(|| UNKNOWN.to_owned(), |ms| ms.to_string()),
                latency_tone: latency_tone(range.latency_ms),
            })
            .collect(),
    }
}

/// One member row.
pub fn row_shown(words: &Words, row: &MemberRow) -> RowShown {
    let mut tags = Vec::new();
    if let Some(text) = role(words, row.role.as_deref()) {
        tags.push(Tag {
            text,
            tone: Tone::Accent,
        });
    }
    if row.own {
        tags.push(Tag {
            text: words.get("mesh.self"),
            tone: Tone::Neutral,
        });
    }
    for mark in &row.marks {
        if let Some(text) = self::mark(words, mark) {
            tags.push(Tag {
                text,
                tone: Tone::Warning,
            });
        }
    }
    let children: Vec<ChildShown> = row
        .children
        .iter()
        .map(|child| ChildShown {
            kind: child.kind.clone(),
            name: child.name.clone(),
            detail: child.domain.clone().or_else(|| child.address.clone()),
            matched: child.matched,
        })
        .collect();
    let visible = usize::try_from(row.visible_children.max(0))
        .unwrap_or(0)
        .min(children.len());
    let contains = row.contains_noun.as_deref().map(|noun| {
        words.fmt(
            if noun == "vms" {
                "mesh.contains.vms"
            } else {
                "mesh.contains.subnets"
            },
            &[&row.contains_count.to_string()],
        )
    });
    RowShown {
        id: row.id.clone(),
        name: row.name.clone(),
        tooltip: match &row.domain {
            Some(domain) => format!("{}\n{domain}", row.name),
            None => row.name.clone(),
        },
        state: state_tone(&row.state),
        tags,
        contains,
        address: row.address.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
        connection: connection(words, &row.connection, row.hops),
        transport: row
            .transport
            .as_deref()
            .map_or_else(|| UNKNOWN.to_owned(), str::to_uppercase),
        latency: if row.own {
            UNKNOWN.to_owned()
        } else {
            latency(words, row.latency_ms)
        },
        latency_tone: if row.own {
            Tone::Neutral
        } else {
            tone_of(row.tone.as_deref())
        },
        open: row.open,
        remaining: (visible < children.len())
            .then(|| words.fmt("mesh.more", &[&(children.len() - visible).to_string()])),
        visible,
        children,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The words for the mesh's ids and values.

/// The catalogue's wording in one language.
#[derive(Clone, Copy, Debug)]
pub struct Words(pub Language);

impl Words {
    /// The sentence for an id.
    pub fn get(&self, id: &str) -> String {
        client_strings::text(self.0, id).to_owned()
    }

    /// The sentence for an id with its placeholders filled.
    pub fn fmt(&self, id: &str, values: &[&str]) -> String {
        client_strings::format(self.0, id, values)
    }

    /// Whether the catalogue has an id.
    pub fn has(&self, id: &str) -> bool {
        client_strings::find(self.0, id).is_some()
    }
}

/// The label of a filter in the menu: the shared wording for the four general ones, the role's name for the rest.
pub fn filter_label(words: &Words, filter: &str) -> String {
    match filter {
        "gateway" | "host" | "border" => words.get(&format!("mesh.role.{filter}")),
        other => words.get(&format!("mesh.filter.{other}")),
    }
}

/// The name of a region as shown: the core sends the code, and the four default regions are named in the
/// language of the window. Another code is shown as it is.
pub fn region_name(words: &Words, code: Option<&str>) -> String {
    match code {
        Some(code @ ("cn" | "ap" | "eu" | "na")) => words.get(&format!("mesh.region.{code}")),
        Some(code) => code.to_owned(),
        None => String::new(),
    }
}

/// The network's state in words.
pub fn state_word(words: &Words, state: &str) -> String {
    let state = if matches!(state, "joined" | "joining" | "partial" | "failed") {
        state
    } else {
        "not_joined"
    };
    words.get(&format!("mesh.state.{state}"))
}

/// The colour of the dot in front of a state (a network's or a member's).
pub fn state_tone(state: &str) -> Tone {
    match state {
        "joined" | "online" => Tone::Good,
        "joining" => Tone::Info,
        "partial" => Tone::Warning,
        "failed" | "unreachable" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

/// The encryption mode in words, or `None` when the snapshot does not say.
pub fn security(words: &Words, security: Option<&str>) -> Option<String> {
    match security {
        Some(mode @ ("forward_secrecy" | "standard" | "none")) => {
            Some(words.get(&format!("mesh.security.{mode}")))
        }
        _ => None,
    }
}

/// Unencrypted is marked dangerous, no forward secrecy a warning.
pub fn security_tone(security: Option<&str>) -> Tone {
    match security {
        Some("none") => Tone::Danger,
        Some("standard") => Tone::Warning,
        _ => Tone::Accent,
    }
}

/// A role in words, or `None` for none or an unknown one.
pub fn role(words: &Words, role: Option<&str>) -> Option<String> {
    match role {
        Some(role @ ("border" | "gateway" | "host" | "server" | "client")) => {
            Some(words.get(&format!("mesh.role.{role}")))
        }
        _ => None,
    }
}

/// How a member is reached.
pub fn connection(words: &Words, connection: &str, hops: i64) -> String {
    match connection {
        "self" => words.get("mesh.connection.self"),
        "direct" => words.get("mesh.connection.direct"),
        "relay" => words.fmt("mesh.connection.relay", &[&hops.to_string()]),
        "cross_region" => words.fmt("mesh.connection.cross_region", &[&hops.to_string()]),
        "via_host" => words.get("mesh.connection.via_host"),
        "via_gateway" => words.get("mesh.connection.via_gateway"),
        _ => words.get("mesh.connection.unreachable"),
    }
}

/// The latency in milliseconds without its unit (the column header has it), or the word for no answer.
pub fn latency(words: &Words, milliseconds: Option<i64>) -> String {
    milliseconds.map_or_else(|| words.get("mesh.latency.timeout"), |ms| ms.to_string())
}

/// The tone of a latency: fast under 120 ms, medium under 250 ms, slow from there, timeout without one. The
/// thresholds are the node list's and the shared layer's (`view.mesh_latency_tone`).
pub fn tone_name(milliseconds: Option<i64>) -> &'static str {
    match milliseconds {
        None => "timeout",
        Some(ms) if ms < 120 => "fast",
        Some(ms) if ms < 250 => "medium",
        Some(_) => "slow",
    }
}

/// The colour of a latency.
pub fn latency_tone(milliseconds: Option<i64>) -> Tone {
    tone_of(Some(tone_name(milliseconds)))
}

/// The colour of a tone the shared layer named.
pub fn tone_of(tone: Option<&str>) -> Tone {
    match tone {
        Some("fast") => Tone::Good,
        Some("medium") => Tone::Warning,
        Some("slow") => Tone::Danger,
        _ => Tone::Neutral,
    }
}

/// A mark on a member row (R29 「地址未受管」 is `unmanaged`), or `None` for one this version does not know.
pub fn mark(words: &Words, mark: &str) -> Option<String> {
    match mark {
        "duplicate" | "unmanaged" | "fallback" | "first_hop_only" | "external_bridge" => {
            Some(words.get(&format!("mesh.mark.{mark}")))
        }
        _ => None,
    }
}

/// The tag of a subnet kind; a LAN subnet has none.
pub fn kind(words: &Words, kind: &str) -> Option<String> {
    match kind {
        "host_group" | "external" | "summary" => Some(words.get(&format!("mesh.kind.{kind}"))),
        _ => None,
    }
}

/// Whether another region can be reached: reachable, detoured, down.
pub fn link_state(words: &Words, state: &str) -> String {
    let state = if matches!(state, "detour" | "down") {
        state
    } else {
        "ok"
    };
    words.get(&format!("mesh.link.{state}"))
}

/// The colour of another region's state.
pub fn link_tone(state: &str) -> Tone {
    match state {
        "down" => Tone::Danger,
        "detour" => Tone::Warning,
        _ => Tone::Good,
    }
}

/// A loss ratio (0.012) as a percentage with at most one decimal: 1.2%.
pub fn loss_text(ratio: f64) -> String {
    let tenths = (ratio * 1000.0).round();
    let percent = tenths / 10.0;
    if tenths % 10.0 == 0.0 {
        format!("{percent:.0}%")
    } else {
        format!("{percent:.1}%")
    }
}

/// What a join stage says, or `None` for an unknown one.
pub fn joining_stage(words: &Words, stage: Option<&str>) -> Option<String> {
    match stage {
        Some(stage @ ("connecting" | "assigning_address" | "measuring_regions")) => {
            Some(words.get(&format!("mesh.joining.{stage}")))
        }
        _ => None,
    }
}

/// The region of this device with why it is there: "Europe · Lowest latency to fra-border".
pub fn region_line(words: &Words, code: &str, state: Option<&str>, border: Option<&str>) -> String {
    let name = region_name(words, Some(code));
    match state {
        Some("pending") => words.fmt("mesh.region.pending", &[&name]),
        Some("pinned") => words.fmt("mesh.region.pinned", &[&name]),
        _ => match border {
            Some(border) => words.fmt("mesh.region.basis", &[&name, border]),
            None => name,
        },
    }
}

/// A failure reason (a network's failure code, or the code of a refused command) in one sentence.
pub fn failure(words: &Words, code: Option<&str>) -> String {
    match code {
        Some(code) if words.has(&format!("mesh.failure.{code}")) => {
            words.get(&format!("mesh.failure.{code}"))
        }
        _ => words.get("mesh.failure.other"),
    }
}

/// The text of a notice (`view.mesh_notices`).
pub fn notice_text(words: &Words, notice: &Notice) -> String {
    let at = |index: usize| -> String {
        match notice.values.get(index) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        }
    };
    let region_at = |index: usize| region_name(words, Some(at(index).as_str()));
    let id = notice.id.as_str();
    match id {
        "mesh.notice.path_fallback"
        | "mesh.notice.path_unsupported"
        | "mesh.notice.path_pending_timeout"
        | "mesh.notice.path_no_echo" => words.fmt(id, &[&at(0), &at(1)]),
        "mesh.notice.path_hop_limit" => words.fmt(id, &[&at(0)]),
        "mesh.notice.detour_loss" => {
            words.fmt(id, &[&region_at(0), &region_at(1), &region_at(2), &at(3)])
        }
        "mesh.notice.detour_latency" => {
            if matches!(notice.values.get(3), Some(Value::Number(_))) {
                words.fmt(id, &[&region_at(0), &region_at(1), &region_at(2), &at(3)])
            } else {
                words.fmt(
                    "mesh.notice.detour_latency_high",
                    &[&region_at(0), &region_at(1), &region_at(2)],
                )
            }
        }
        "mesh.notice.partial" => {
            let names: Vec<String> = match notice.values.get(1) {
                Some(Value::Array(names)) => names
                    .iter()
                    .map(|name| match name {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let separator = if words.0 == Language::English {
                ", "
            } else {
                "、"
            };
            words.fmt(id, &[&names.len().to_string(), &names.join(separator)])
        }
        "mesh.notice.region_rejected" => {
            if notice.values.len() > 1 {
                words.fmt("mesh.notice.region_rejected_reason", &[&at(1)])
            } else {
                words.get("mesh.notice.region_rejected")
            }
        }
        "mesh.notice.region_suggestion" | "mesh.notice.link_down" => {
            words.fmt(id, &[&region_at(0)])
        }
        "mesh.notice.host_group_unreachable" => {
            if matches!(notice.values.get(1), Some(Value::String(_))) {
                words.fmt(id, &[&at(0), &at(1)])
            } else {
                words.fmt("mesh.notice.host_group_unreachable_plain", &[&at(0)])
            }
        }
        // `failure:<code>`, or `failure:<code>:<peer>` for a refused peer.
        _ => failure(words, failure_code(&notice.key)),
    }
}

/// The raw detail of a failure notice (the port, the overlapping network), for people who need to copy it.
pub fn notice_detail(notice: &Notice) -> Option<String> {
    if !notice.key.starts_with("failure:") {
        return None;
    }
    match notice.values.first()? {
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn failure_code(key: &str) -> Option<&str> {
    key.strip_prefix("failure:")
        .map(|rest| rest.split(':').next().unwrap_or_default())
}

// ---------------------------------------------------------------------------------------------------------------
// The demo network.

/// The made-up network of the demo mode (`--demo-mesh`): the snapshot of the Apple clients' demo, which is the
/// same file the Windows window builds in (`mesh-demo.json`), and the variants in which the region change request is
/// waiting or was refused. It replaces the core's answer to `mesh_status` only; the shared `view.mesh_*` questions
/// are still answered by the service.
pub mod demo {
    use super::*;

    const BASE: &str =
        include_str!("../../windows-native/src/AnixOps.Net.Presentation/mesh-demo.json");

    /// The variants `--mesh-variant` takes.
    pub const VARIANTS: [&str; 3] = ["pending", "rejected", "joining"];

    /// The snapshot, or for a variant the one whose region change request is pending or was refused with the
    /// administrator's reason (the same changes as the Apple clients and the Windows window make), or the one of
    /// a network that is still being joined and has no members yet (the page's loading state).
    pub fn status(language: Language, variant: Option<&str>) -> Value {
        let mut root: Value = serde_json::from_str(BASE).unwrap_or(Value::Null);
        let Some(variant) = variant.filter(|variant| VARIANTS.contains(variant)) else {
            return root;
        };
        if variant == "joining" {
            if let Some(network) = root.get_mut("network").and_then(Value::as_object_mut) {
                network.insert("state".into(), json!("joining"));
                network.insert("joining".into(), json!({ "stage": "assigning_address" }));
            }
            // Before the first member list the device has no address, no region and no members yet: the snapshot has
            // none of them, so that the page shows the dash and the skeleton rows (docs/mesh-ui.md, F5).
            if let Some(root) = root.as_object_mut() {
                for key in ["self", "members", "regions", "subnets", "links"] {
                    root.remove(key);
                }
            }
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
}

// ---------------------------------------------------------------------------------------------------------------
// Reading JSON by hand: a missing or null member reads as absent.

fn member<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|found| !found.is_null())
}

/// A string member; an empty one reads as absent.
fn text(value: &Value, name: &str) -> Option<String> {
    member(value, name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The name of a member the shared layer sends as `{ id, name }`. Where it knows no name it sends the id in its
/// place; an id is not something to show, so that reads as absent.
fn border_name(border: &Value) -> Option<String> {
    let name = text(border, "name")?;
    (text(border, "id").as_deref() != Some(name.as_str())).then_some(name)
}

fn int(value: &Value, name: &str) -> Option<i64> {
    member(value, name).and_then(Value::as_i64)
}

fn list(value: &Value, name: &str) -> Vec<Value> {
    member(value, name)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(command: &str) -> Vec<Value> {
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../../crates/client-view/fixtures/cases.json"
        ))
        .unwrap();
        cases
            .into_iter()
            .filter(|case| case["command"] == command)
            .collect()
    }

    fn en() -> Words {
        Words(Language::English)
    }

    fn zh() -> Words {
        Words(Language::Chinese)
    }

    /// The first sample list of members whose status snapshot has this text in it.
    fn members_sample(marker: &str) -> Value {
        cases(Members::COMMAND)
            .into_iter()
            .find(|case| {
                case["args"].get("status").is_some()
                    && case["args"]["status"].to_string().contains(marker)
            })
            .expect("a member sample")
    }

    fn answers(sample: &Value, online: i64, total: i64) -> Answers {
        Answers {
            status: Status::read(&sample["args"]["status"]),
            entry: Entry {
                available: true,
                network: None,
                state: "joined".into(),
                security: None,
                online,
                total,
                attention: false,
            },
            members: Members::read(&sample["answer"]),
            notices: Vec::new(),
        }
    }

    fn network(language: Language, answers: &Answers, query: &Query) -> Shown {
        shown(
            language,
            Link::Connected,
            false,
            Some(answers),
            false,
            query,
            None,
        )
    }

    #[test]
    fn a_core_without_a_mesh_is_not_available() {
        assert!(!Status::read(&json!({"ok": false, "error": {"code": "unsupported"}})).available);
        assert!(!Status::read(&json!({"available": false})).available);
        assert!(!Status::read(&json!([])).available);
        assert!(Status::read(&json!({"available": true})).available);
        assert_eq!(
            Status::refusal_code(&json!({"ok": false, "error": {"code": "unsupported"}}))
                .as_deref(),
            Some("unsupported")
        );
        assert_eq!(Status::refusal_code(&json!({"ok": true})), None);
        assert_eq!(
            Status::refusal_code(&json!({"ok": false})).as_deref(),
            Some("other")
        );
    }

    #[test]
    fn the_requests_are_the_plans() {
        assert_eq!(Status::args()["request"]["cmd"], "mesh_status");
        assert_eq!(
            Status::join_args("office", true),
            json!({"network": "office", "joined": true})
        );
        let args = Query::default().args(&json!({"a": 1}));
        assert_eq!(args["groupBy"], "region");
        assert_eq!(args["filter"], "all");
        assert_eq!(args["sort"], "name");
        assert_eq!(args["query"], "");
        assert_eq!(args["devices"], json!([]));
        assert_eq!(args["status"], json!({"a": 1}));
        assert!(!Query::default().narrowed());
        let narrowed = Query {
            search: " x ".into(),
            ..Query::default()
        };
        assert!(narrowed.narrowed());
        let filtered = Query {
            filter: "online",
            ..Query::default()
        };
        assert!(filtered.narrowed());
    }

    #[test]
    fn every_sample_entry_is_read() {
        let cases = cases(Entry::COMMAND);
        assert!(cases.len() >= 3, "the entry samples are missing");
        for case in &cases {
            let answer = &case["answer"];
            let read = Entry::read(answer);
            assert_eq!(
                Some(read.available),
                answer["available"].as_bool(),
                "{case}"
            );
            if let Some(online) = answer["online"].as_i64() {
                assert_eq!(read.online, online, "{case}");
                assert_eq!(Some(read.total), answer["total"].as_i64(), "{case}");
                assert_eq!(
                    Some(read.attention),
                    answer["attention"].as_bool(),
                    "{case}"
                );
            }
        }
    }

    #[test]
    fn the_latency_tones_are_the_shared_layers() {
        let cases = cases("view.mesh_latency_tone");
        assert!(cases.len() >= 3, "the tone samples are missing");
        for case in &cases {
            let ms = case["args"]["latencyMs"].as_i64();
            assert_eq!(case["answer"].as_str(), Some(tone_name(ms)), "{case}");
        }
        assert_eq!(latency_tone(Some(119)), Tone::Good);
        assert_eq!(latency_tone(Some(120)), Tone::Warning);
        assert_eq!(latency_tone(Some(250)), Tone::Danger);
        assert_eq!(latency_tone(None), Tone::Neutral);
    }

    #[test]
    fn every_sample_list_of_members_is_read_and_shown_in_every_language() {
        let cases = cases(Members::COMMAND);
        assert!(cases.len() >= 7, "the member samples are missing");
        for case in &cases {
            let answer = &case["answer"];
            let read = Members::read(answer);
            assert_eq!(
                read.groups.len(),
                answer["groups"].as_array().unwrap().len(),
                "{case}"
            );
            for language in Language::ALL {
                let members = members_shown(&Words(language), &read, &Query::default());
                assert_eq!(members.groups.len(), read.groups.len());
                assert_eq!(members.empty.is_some(), read.groups.is_empty());
                for group in &members.groups {
                    for row in &group.rows {
                        assert!(!row.address.is_empty() && !row.connection.is_empty());
                        assert!(row.visible <= row.children.len());
                        assert_eq!(row.remaining.is_some(), row.visible < row.children.len());
                    }
                }
            }
        }
    }

    #[test]
    fn a_region_group_and_its_rows_are_shown() {
        let sample = members_sample("par-laptop");
        let answers = answers(&sample, 2, 3);
        let page = network(Language::English, &answers, &Query::default());
        assert_eq!(page.kind, PageKind::Network);
        let members = page.members.unwrap();
        let group = &members.groups[0];
        assert_eq!(group.key, "eu");
        assert_eq!(group.title.as_deref(), Some("Europe"));
        assert_eq!(group.count.as_deref(), Some("3 members"));
        assert!(group.open);
        assert!(group.summary.is_none());
        assert_eq!(group.detail.as_deref(), Some("1 paths fallen back"));

        // This device: the role, then its own mark; no latency, no colour.
        let own = &group.rows[0];
        assert_eq!(own.name, "par-laptop");
        assert_eq!(
            own.tags,
            vec![
                Tag {
                    text: "Endpoint".into(),
                    tone: Tone::Accent
                },
                Tag {
                    text: "This device".into(),
                    tone: Tone::Neutral
                },
            ]
        );
        assert_eq!(own.latency, UNKNOWN);
        assert_eq!(own.latency_tone, Tone::Neutral);
        assert_eq!(own.connection, "This device");
        assert_eq!(own.transport, UNKNOWN);
        assert_eq!(own.tooltip, "par-laptop\npar-laptop.eu.mesh.internal");

        // The gateway: R29, the address is not managed, comes from the shared layer's mark id.
        let gateway = &group.rows[1];
        assert_eq!(gateway.name, "ams-gw");
        let marks: Vec<&str> = gateway.tags.iter().map(|tag| tag.text.as_str()).collect();
        assert_eq!(marks, vec!["Gateway", "Address unmanaged", "Fallen back"]);
        assert_eq!(gateway.tags[1].tone, Tone::Warning);
        assert_eq!(gateway.contains.as_deref(), Some("1 subnets"));
        assert_eq!(gateway.latency, "130");
        assert_eq!(gateway.latency_tone, Tone::Warning);
        assert_eq!(gateway.connection, "Relayed, 1 hops");
        assert_eq!(gateway.transport, "TCP");
        assert_eq!(gateway.children.len(), 2);
        assert_eq!(gateway.visible, 2);
        assert_eq!(gateway.remaining, None);
        assert_eq!(gateway.children[1].kind, "device");
        assert_eq!(gateway.children[1].detail.as_deref(), Some("192.168.20.9"));
    }

    #[test]
    fn the_unmanaged_mark_reads_in_chinese() {
        assert_eq!(mark(&zh(), "unmanaged").as_deref(), Some("地址未受管"));
        assert_eq!(mark(&zh(), "something_new"), None);
    }

    #[test]
    fn the_header_says_what_the_snapshot_says() {
        let sample = members_sample("par-laptop");
        let answers = answers(&sample, 2, 3);
        let page = network(Language::English, &answers, &Query::default());
        let header = page.header.unwrap();
        assert_eq!(header.name, "office");
        // The snapshot's state is `partial`: the entry's counts fill the sentence.
        assert_eq!(header.status, "Partly unreachable · 2/3 online");
        assert_eq!(header.status_tone, Tone::Warning);
        assert_eq!(header.security.as_deref(), Some("No forward secrecy"));
        assert_eq!(header.security_tone, Tone::Warning);
        assert_eq!(
            header.domain.as_deref(),
            Some("par-laptop.eu.mesh.internal")
        );
        assert_eq!(header.address.as_deref(), Some("10.144.144.5/24"));
        assert_eq!(header.region.as_deref(), Some("Europe"));
        assert!(header.joined);
    }

    #[test]
    fn nothing_that_is_missing_is_made_up() {
        let status = Status::read(&json!({"network": {"id": "x", "state": "not_joined"}}));
        let entry = Entry::read(&json!({"available": true}));
        let answers = Answers {
            status,
            entry,
            members: Members::read(&json!({})),
            notices: Vec::new(),
        };
        let page = network(Language::English, &answers, &Query::default());
        let header = page.header.unwrap();
        assert_eq!(header.name, "x");
        assert_eq!(header.status, "Not joined");
        assert_eq!(header.security, None);
        assert_eq!(header.domain, None);
        assert_eq!(header.address, None);
        assert_eq!(header.region, None);
        assert!(!header.joined);
        assert_eq!(page.members.unwrap().empty.as_deref(), Some("No members"));
        let narrowed = Query {
            search: "zzz".into(),
            ..Query::default()
        };
        let page = network(Language::English, &answers, &narrowed);
        assert_eq!(
            page.members.unwrap().empty.as_deref(),
            Some("No matching members")
        );
    }

    #[test]
    fn a_search_that_opens_a_row_and_marks_its_children() {
        let sample = cases(Members::COMMAND)
            .into_iter()
            .find(|case| case["answer"]["matched"] == 1 && case["answer"]["groupBy"] == "region")
            .expect("the search sample");
        let read = Members::read(&sample["answer"]);
        let members = members_shown(&en(), &read, &Query::default());
        let row = &members.groups[0].rows[0];
        assert!(row.open);
        assert!(row.children.iter().all(|child| child.matched));
    }

    #[test]
    fn grouped_by_role_the_title_is_the_role() {
        let sample = cases(Members::COMMAND)
            .into_iter()
            .find(|case| {
                case["answer"]["groupBy"] == "role" && case["answer"]["groups"][0]["key"] == "host"
            })
            .expect("the role sample");
        let read = Members::read(&sample["answer"]);
        let members = members_shown(&zh(), &read, &Query::default());
        let group = &members.groups[0];
        assert_eq!(group.title.as_deref(), Some("宿主"));
        assert_eq!(group.detail.as_deref(), Some("1 台不可达"));
        let row = &group.rows[0];
        assert_eq!(row.state, Tone::Danger);
        assert_eq!(row.connection, "不可达");
        assert_eq!(row.latency, "超时");
        assert_eq!(row.latency_tone, Tone::Neutral);
        assert_eq!(row.contains.as_deref(), Some("1 台虚拟机"));
    }

    #[test]
    fn no_grouping_has_one_group_without_a_title() {
        let sample = cases(Members::COMMAND)
            .into_iter()
            .find(|case| case["answer"]["groupBy"] == "none")
            .expect("the ungrouped sample");
        let read = Members::read(&sample["answer"]);
        let members = members_shown(&en(), &read, &Query::default());
        assert_eq!(members.groups.len(), 1);
        let group = &members.groups[0];
        assert_eq!(group.key, "");
        assert_eq!(group.title, None);
        assert_eq!(group.count, None);
        assert!(group.open);
        assert_eq!(group.rows.len(), 3);
        // Without a latency: the word for no answer, and no colour.
        assert_eq!(group.rows[2].latency, "Timed out");
        assert_eq!(group.rows[2].address, UNKNOWN);
        assert_eq!(group.rows[2].transport, UNKNOWN);
    }

    #[test]
    fn another_region_is_one_summary_line() {
        let sample = cases(Members::COMMAND)
            .into_iter()
            .find(|case| case["answer"]["groups"][0]["summary"].is_object())
            .expect("the summary sample");
        let read = Members::read(&sample["answer"]);
        let members = members_shown(&en(), &read, &Query::default());
        let group = &members.groups[0];
        assert_eq!(group.key, "ap");
        assert_eq!(group.title.as_deref(), Some("Asia Pacific"));
        assert_eq!(group.count, None);
        let summary = group.summary.as_ref().unwrap();
        assert_eq!(summary.state, "Reachable");
        assert_eq!(summary.state_tone, Tone::Good);
        assert_eq!(summary.via, None);
        assert_eq!(summary.latency, "190");
        assert_eq!(summary.latency_tone, Tone::Warning);
        assert_eq!(
            summary.detail.as_deref(),
            Some("Exit border fra-border · Loss 1%")
        );
        assert_eq!(summary.ranges.len(), 1);
        assert_eq!(summary.ranges[0].text, "10.151.0.0/16");
        assert_eq!(
            summary.ranges[0]
                .kind
                .as_ref()
                .map(|kind| kind.text.as_str()),
            Some("Summary")
        );
        assert_eq!(summary.ranges[0].state, Tone::Good);
    }

    #[test]
    fn a_loss_has_at_most_one_decimal() {
        assert_eq!(loss_text(0.012), "1.2%");
        assert_eq!(loss_text(0.01), "1%");
        assert_eq!(loss_text(0.0), "0%");
        assert_eq!(loss_text(0.125), "12.5%");
    }

    #[test]
    fn the_regions_are_named_in_the_window_s_language() {
        assert_eq!(region_name(&zh(), Some("eu")), "欧洲");
        assert_eq!(region_name(&en(), Some("cn")), "Mainland China");
        assert_eq!(region_name(&en(), Some("oc")), "oc");
        assert_eq!(region_name(&en(), None), "");
        assert_eq!(
            region_line(&en(), "eu", Some("auto"), Some("fra-border")),
            "Europe · Lowest latency to fra-border"
        );
        assert_eq!(
            region_line(&en(), "ap", Some("pending"), None),
            "Asia Pacific · Pending approval"
        );
        assert_eq!(
            region_line(&en(), "ap", Some("pinned"), None),
            "Asia Pacific · Pinned"
        );
    }

    #[test]
    fn the_notices_are_the_catalogues_sentences() {
        let cases = cases(Notice::COMMAND);
        assert!(cases.len() >= 5, "the notice samples are missing");
        for case in &cases {
            for language in Language::ALL {
                for notice in Notice::read(&case["answer"]) {
                    let sentence = notice_text(&Words(language), &notice);
                    assert!(!sentence.is_empty(), "{case}");
                    assert!(!sentence.contains('{'), "{case}: {sentence}");
                }
            }
        }
        let port = Notice {
            id: "mesh.notice.port_in_use".into(),
            key: "failure:port_in_use".into(),
            values: vec![json!("11010")],
            action: None,
            notify: false,
        };
        assert_eq!(
            notice_text(&en(), &port),
            "Mesh cannot start: the listening port is in use."
        );
        assert_eq!(notice_detail(&port).as_deref(), Some("11010"));
        let hop = Notice {
            id: "mesh.notice.path_hop_limit".into(),
            key: "fallback:subnet:x".into(),
            values: vec![json!("192.168.30.0/24")],
            action: None,
            notify: true,
        };
        assert_eq!(notice_detail(&hop), None);
        assert!(notice_text(&en(), &hop).contains("192.168.30.0/24"));
        let partial = Notice {
            id: "mesh.notice.partial".into(),
            key: "partial".into(),
            values: vec![json!(2), json!(["a", "b"])],
            action: None,
            notify: false,
        };
        assert_eq!(notice_text(&en(), &partial), "2 members unreachable: a, b.");
        assert_eq!(notice_text(&zh(), &partial), "2 台成员不可达：a、b。");
    }

    #[test]
    fn the_region_notices_are_not_banners() {
        let sample = members_sample("par-laptop");
        let mut answers = answers(&sample, 2, 3);
        answers.notices = vec![
            Notice {
                id: "mesh.notice.region_suggestion".into(),
                key: "region_suggestion".into(),
                values: vec![json!("ap")],
                action: Some("request_region".into()),
                notify: false,
            },
            Notice {
                id: "mesh.notice.link_down".into(),
                key: "link_down:cn".into(),
                values: vec![json!("cn")],
                action: None,
                notify: false,
            },
        ];
        let page = network(Language::English, &answers, &Query::default());
        assert_eq!(page.notices.len(), 1);
        assert_eq!(page.notices[0].key, "link_down:cn");
    }

    #[test]
    fn a_refused_press_is_a_sentence() {
        let sample = members_sample("par-laptop");
        let answers = answers(&sample, 2, 3);
        let page = shown(
            Language::English,
            Link::Connected,
            false,
            Some(&answers),
            false,
            &Query::default(),
            Some("secret_mismatch"),
        );
        assert_eq!(
            page.refusal.as_deref(),
            Some("Join failed: the secret does not match. Check the network name and secret.")
        );
        assert_eq!(failure(&en(), Some("nonsense")), "Operation not completed.");
        assert_eq!(failure(&en(), None), "Operation not completed.");
    }

    #[test]
    fn what_stands_in_place_of_the_page() {
        let query = Query::default();
        let page = shown(
            Language::English,
            Link::Connecting,
            false,
            None,
            false,
            &query,
            None,
        );
        assert_eq!(
            (page.kind, page.message.as_str()),
            (PageKind::Message, "Connecting to the core service")
        );
        let page = shown(
            Language::English,
            Link::Unavailable,
            false,
            None,
            false,
            &query,
            None,
        );
        assert_eq!(page.message, "The core service is not running");
        let page = shown(
            Language::English,
            Link::Connected,
            false,
            None,
            false,
            &query,
            None,
        );
        assert_eq!(page.kind, PageKind::Waiting);
        let page = shown(
            Language::English,
            Link::Connected,
            false,
            None,
            true,
            &query,
            None,
        );
        assert_eq!(
            page.message,
            "The current engine does not support this operation."
        );
        let none = Answers {
            status: Status::read(&json!({"available": true})),
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
        };
        let page = shown(
            Language::English,
            Link::Connected,
            true,
            Some(&none),
            false,
            &query,
            None,
        );
        assert_eq!(page.kind, PageKind::NoNetwork);
        assert_eq!(page.message, "No networks");
        assert_eq!(
            page.demo.as_deref(),
            Some("Demo data: these members are not a real network.")
        );
    }

    #[test]
    fn the_demo_snapshot_is_the_windows_one() {
        let base = demo::status(Language::English, None);
        let status = Status::read(&base);
        assert!(status.available);
        assert_eq!(
            status.network.as_ref().map(|network| network.name.as_str()),
            Some("office")
        );
        assert_eq!(
            status.own.as_ref().and_then(|own| own.region.as_deref()),
            Some("eu")
        );
        assert!(base["self"].get("regionSuggestion").is_some());

        let pending = demo::status(Language::English, Some("pending"));
        assert_eq!(pending["self"]["regionState"], "pending");
        assert_eq!(pending["self"]["regionRequest"]["state"], "pending");
        assert!(pending["self"].get("regionSuggestion").is_none());

        let rejected = demo::status(Language::English, Some("rejected"));
        assert_eq!(
            rejected["self"]["regionRequest"]["rejectReason"],
            "Asia Pacific is not accepting new members."
        );
        // A variant that is not known is the base snapshot.
        assert_eq!(demo::status(Language::English, Some("sideways")), base);
    }

    #[test]
    fn a_border_without_a_name_is_not_shown_by_its_id() {
        assert_eq!(
            border_name(&json!({ "id": "m-1", "name": "fra-border" })),
            Some("fra-border".to_owned())
        );
        assert_eq!(border_name(&json!({ "id": "m-1", "name": "m-1" })), None);
        assert_eq!(border_name(&json!({ "id": "m-1" })), None);
    }

    #[test]
    fn a_network_that_is_still_joining_is_loading_not_empty() {
        let joining = demo::status(Language::English, Some("joining"));
        let status = Status::read(&joining);
        let network = status.network.as_ref().unwrap();
        assert_eq!(network.state, "joining");
        assert_eq!(network.joining_stage.as_deref(), Some("assigning_address"));
        // Nothing of this device or of the other members is known yet.
        for key in ["self", "members", "regions", "subnets", "links"] {
            assert!(joining.get(key).is_none(), "{key}");
        }

        let answers = Answers {
            status,
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
        };
        let page = shown(
            Language::English,
            Link::Connected,
            true,
            Some(&answers),
            false,
            &Query::default(),
            None,
        );
        // The address is still being acquired: the dash, not a value.
        let header = page.header.as_ref().unwrap();
        assert_eq!(header.address.as_deref(), Some(UNKNOWN));
        assert_eq!(header.domain.as_deref(), Some(UNKNOWN));
        let members = page.members.unwrap();
        assert!(members.loading);
        assert!(members.empty.is_none());
        assert!(members.groups.is_empty());

        // Joined and still without members: the list is empty, not loading.
        let mut joined = demo::status(Language::English, Some("joining"));
        joined["network"]["state"] = json!("joined");
        let answers = Answers {
            status: Status::read(&joined),
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
        };
        let page = shown(
            Language::English,
            Link::Connected,
            true,
            Some(&answers),
            false,
            &Query::default(),
            None,
        );
        let members = page.members.unwrap();
        assert!(!members.loading);
        assert_eq!(members.empty.as_deref(), Some("No members"));
    }

    #[test]
    fn every_id_the_page_uses_has_wording_in_every_language() {
        let mut ids: Vec<String> = [
            "nav.mesh",
            "page.mesh.summary",
            "page.unfinished",
            "core.connecting",
            "core.unavailable",
            "mesh.demo",
            "mesh.empty",
            "mesh.empty.detail",
            "mesh.entry.attention",
            "mesh.action.network_settings",
            "mesh.search",
            "mesh.group",
            "mesh.filter",
            "mesh.sort",
            "mesh.view",
            "mesh.join",
            "mesh.security",
            "mesh.domain",
            "mesh.address",
            "mesh.region",
            "mesh.expanded",
            "mesh.collapsed",
            "mesh.column.member",
            "mesh.column.connection",
            "mesh.column.transport",
            "mesh.column.latency",
            "mesh.members.empty",
            "mesh.members.no_match",
            "mesh.more",
            "mesh.count",
            "mesh.self",
            "mesh.detail",
            "proxies.delay.ms",
            "mesh.failure.unsupported",
            "mesh.failure.other",
            "mesh.view.members",
            "mesh.view.subnets",
            "mesh.view.paths",
            "mesh.view.own",
        ]
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
        ids.extend(Query::GROUP_BYS.iter().map(|id| format!("mesh.group.{id}")));
        ids.extend(Query::FILTERS.iter().map(|id| match *id {
            "gateway" | "host" | "border" => format!("mesh.role.{id}"),
            other => format!("mesh.filter.{other}"),
        }));
        ids.extend(Query::SORTS.iter().map(|id| format!("mesh.sort.{id}")));
        for language in Language::ALL {
            for id in &ids {
                assert!(
                    client_strings::find(language, id).is_some_and(|sentence| !sentence.is_empty()),
                    "{id} in {}",
                    language.id()
                );
            }
        }
    }
}
