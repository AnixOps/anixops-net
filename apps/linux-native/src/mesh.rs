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

use crate::mesh_own::{own_shown, Forms, Own, OwnShown};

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
    /// `false` when the snapshot is the core's placeholder for "no engine runs" (`engineRunning: false`): the saved
    /// network without members, not a live answer. Missing means running.
    pub engine_running: bool,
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
    /// Reads the status and capabilities together for the full mesh page.
    pub const WITH_CAPABILITIES_COMMAND: &'static str = "mesh_status_with_capabilities";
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
                    engine_running: found.get("engineRunning").and_then(Value::as_bool)
                        != Some(false),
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
    /// The list of subnets, or `None` when it was not asked for.
    pub subnets: Option<Subnets>,
    /// The paths, or `None` when they were not asked for.
    pub paths: Option<Paths>,
    /// The region of this device (`view.mesh_region`), or `None` when the core did not answer it.
    pub region: Option<crate::mesh_own::Region>,
    /// Which of the three the core did not answer (`None` above then, but asked for; the members are empty then).
    pub failed: Failed,
}

/// The questions of a round that came back with an error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Failed {
    pub members: bool,
    pub subnets: bool,
    pub paths: bool,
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
    /// The core did not answer: what is said instead of the table, with a way to ask again. Nothing of an older
    /// answer is kept.
    pub failure: Option<String>,
}

impl MembersShown {
    /// The view of a question that was not answered.
    pub fn failed(text: String) -> Self {
        Self {
            groups: Vec::new(),
            empty: None,
            loading: false,
            failure: Some(text),
        }
    }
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
    /// The subnets view, when the answers have it.
    pub subnets: Option<SubnetsShown>,
    /// The paths view, when the answers have it.
    pub paths: Option<PathsShown>,
    /// What the detail pane shows for each member and each subnet that can be chosen.
    pub details: Vec<DetailShown>,
    /// The page of this device, when the snapshot has the device.
    pub own: Option<OwnShown>,
    /// What the dialogs (network settings, a region request, a path, a new network) work from.
    pub forms: Option<Forms>,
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
    let offline = !network.engine_running;
    let mut notices: Vec<NoticeShown> = answers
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
    if offline {
        // No engine is behind this snapshot: say so, first, instead of letting "joining" and an empty list pass
        // for progress.
        notices.insert(
            0,
            NoticeShown {
                key: "mesh.offline".to_owned(),
                text: words.get("mesh.offline"),
                detail: None,
                action: None,
            },
        );
    }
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
        members: Some(if answers.failed.members {
            MembersShown::failed(words.get("mesh.error.members"))
        } else {
            joining_members(
                &words,
                network,
                members_shown(&words, &answers.members, query),
            )
        }),
        subnets: match (&answers.subnets, answers.failed.subnets) {
            (Some(subnets), _) => {
                let mut shown = subnets_shown(&words, subnets, query);
                if network.state == "joining" && !offline && shown.rows.is_empty() {
                    shown.loading = true;
                    shown.empty = None;
                }
                Some(shown)
            }
            (None, true) => Some(SubnetsShown::failed(words.get("mesh.error.subnets"))),
            (None, false) => None,
        },
        paths: match (&answers.paths, answers.failed.paths) {
            (Some(paths), _) => {
                let mut shown = paths_shown(&words, paths);
                shown.can_edit = answers
                    .region
                    .as_ref()
                    .is_some_and(|region| region.can_edit_paths);
                if network.state == "joining"
                    && !offline
                    && shown.links.is_empty()
                    && shown.custom.is_empty()
                {
                    shown.loading = true;
                }
                Some(shown)
            }
            (None, true) => Some(PathsShown::failed(words.get("mesh.error.paths"))),
            (None, false) => None,
        },
        details: details(&words, answers),
        own: own_shown(
            &words,
            Own::read(&status.raw).as_ref(),
            answers.region.as_ref(),
            answers.members.own_domain.as_deref(),
        ),
        forms: Forms::new(
            status,
            answers.region.as_ref(),
            answers
                .subnets
                .as_ref()
                .map(|subnets| subnets.rows.as_slice()),
        ),
    }
}

/// While the network is being joined and nothing is listed yet, the list is loading and not empty.
/// With no engine behind the snapshot nothing is loading: the list says that members wait for the engine.
fn joining_members(words: &Words, network: &Network, mut members: MembersShown) -> MembersShown {
    if !network.engine_running {
        if members.groups.is_empty() {
            members.empty = Some(words.get("mesh.members.offline"));
        }
    } else if network.state == "joining" && members.groups.is_empty() {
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
        subnets: None,
        paths: None,
        details: Vec::new(),
        own: None,
        forms: None,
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
    let line = if !network.engine_running {
        words.get("mesh.state.offline")
    } else if state == "joining"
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
        status_tone: if network.engine_running {
            state_tone(state)
        } else {
            Tone::Neutral
        },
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

/// The header while a press of the join switch is carried out: the switch shows the state asked for, and the line
/// says what is under way.
pub fn press_header(language: Language, header: &mut HeaderShown, wanted: bool) {
    let words = Words(language);
    header.status = words.get(if wanted {
        "mesh.state.joining"
    } else {
        "mesh.state.leaving"
    });
    header.status_tone = Tone::Info;
    header.joined = wanted;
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
        failure: None,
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
        latency_tone: latency_tone(summary.latency_ms, summary.state == "down"),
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
                latency_tone: latency_tone(range.latency_ms, range.state == "unreachable"),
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
    for mark in &row.marks {
        if let Some(text) = self::mark(words, mark) {
            tags.push(Tag {
                text,
                // The bridge is what the member is, not something wrong with it.
                tone: if mark == "external_bridge" {
                    Tone::Neutral
                } else {
                    Tone::Warning
                },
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
            latency(words, row.latency_ms, member_unreachable(row))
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
// The subnets (`view.mesh_subnets`), the paths (`view.mesh_paths`) and the detail pane.

/// An advertiser of a subnet: a member and whether the route goes through it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advertiser {
    pub name: String,
    pub in_use: bool,
}

/// A virtual machine of a host group's range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vm {
    pub name: String,
    pub address: Option<String>,
    pub domain: Option<String>,
}

/// One subnet of the shared layer's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubnetRow {
    /// The subnet as the core gives it.
    pub cidr: String,
    /// The subnet as it is listed (an external one-address network without its prefix).
    pub display: String,
    /// `lan`, `host_group`, `external` or `summary`.
    pub kind: String,
    /// The name the panel gave it.
    pub label: Option<String>,
    /// A host group's gateway in use.
    pub gateway: Option<String>,
    /// A host group has a backup gateway configured.
    pub has_backup: bool,
    /// The member an external network is imported through.
    pub bridge: Option<String>,
    pub vms: Vec<Vm>,
    /// The region's code.
    pub region: Option<String>,
    /// The advertiser in use.
    pub advertiser: Option<String>,
    pub advertisers: Vec<Advertiser>,
    /// The members the traffic goes through, by name.
    pub path: Vec<String>,
    pub latency_ms: Option<i64>,
    pub tone: Option<String>,
    /// `ok`, `unreachable` or `refused`.
    pub state: String,
    /// `mesh` or `local`.
    pub route: String,
    pub overlaps: Vec<String>,
    /// `multi_source`, `overlap`, `local_overlap`, `refused`.
    pub marks: Vec<String>,
}

/// The list of subnets (`view.mesh_subnets`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subnets {
    /// The subnets; refused ones last.
    pub rows: Vec<SubnetRow>,
    /// How many public ranges were refused.
    pub refused: i64,
}

impl Subnets {
    /// The shared question.
    pub const COMMAND: &'static str = "view.mesh_subnets";

    /// The arguments of [`Subnets::COMMAND`]: the snapshot and what was typed into the search box.
    pub fn args(status: &Value, query: &str) -> Value {
        json!({ "status": status, "query": query })
    }

    /// Reads the answer.
    pub fn read(answer: &Value) -> Self {
        Self {
            rows: list(answer, "rows").iter().map(read_subnet).collect(),
            refused: int(answer, "refused").unwrap_or(0),
        }
    }
}

fn read_subnet(row: &Value) -> SubnetRow {
    let group = member(row, "hostGroup").filter(|group| group.is_object());
    let cidr = text(row, "cidr").unwrap_or_default();
    SubnetRow {
        display: text(row, "display").unwrap_or_else(|| cidr.clone()),
        cidr,
        kind: text(row, "kind").unwrap_or_else(|| "lan".to_owned()),
        label: text(row, "label"),
        gateway: group
            .and_then(|group| member(group, "gateway"))
            .and_then(|gateway| text(gateway, "name")),
        has_backup: group.and_then(|group| member(group, "hasBackup")) == Some(&Value::Bool(true)),
        bridge: member(row, "bridge").and_then(|bridge| text(bridge, "name")),
        vms: list(row, "vms")
            .iter()
            .map(|vm| Vm {
                name: text(vm, "name").unwrap_or_default(),
                address: text(vm, "address"),
                domain: text(vm, "domain"),
            })
            .collect(),
        region: text(row, "region"),
        advertiser: text(row, "advertiser"),
        advertisers: list(row, "advertisers")
            .iter()
            .map(|advertiser| Advertiser {
                name: text(advertiser, "name").unwrap_or_default(),
                in_use: member(advertiser, "inUse") == Some(&Value::Bool(true)),
            })
            .collect(),
        path: texts(row, "path"),
        latency_ms: int(row, "latencyMs"),
        tone: text(row, "tone"),
        state: text(row, "state").unwrap_or_else(|| "ok".to_owned()),
        route: text(row, "route").unwrap_or_else(|| "mesh".to_owned()),
        overlaps: texts(row, "overlaps"),
        marks: texts(row, "marks"),
    }
}

/// One cross-region link (`view.mesh_paths`, `links`).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkRow {
    /// The region the link starts in (a code).
    pub from: String,
    /// The region it ends in (a code).
    pub to: String,
    /// The region a detour goes through (a code).
    pub via: Option<String>,
    /// The border members the link runs between, by name.
    pub borders: Vec<String>,
    pub latency_ms: Option<i64>,
    /// The link's loss as a ratio, only where the link reports it.
    pub loss: Option<f64>,
    /// `ok`, `detour` or `down`.
    pub state: String,
}

/// One custom path (`view.mesh_paths`, `custom`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomRow {
    pub id: String,
    /// `member` or `subnet`.
    pub target_kind: String,
    /// The member's name or the subnet.
    pub target_label: String,
    /// For a subnet: the member that advertises it.
    pub advertiser: Option<String>,
    /// The waypoints, by name.
    pub via: Vec<String>,
    /// `active` or `fallback`.
    pub state: String,
    /// The waypoint that cannot be reached.
    pub unreachable: Option<String>,
}

/// The path view (`view.mesh_paths`). `links` is `None` when the core reports none (a single region), `custom` is
/// `None` before custom paths exist: both are shown as an empty section.
#[derive(Clone, Debug, PartialEq)]
pub struct Paths {
    /// `latency` or `hops`.
    pub policy: String,
    pub links: Option<Vec<LinkRow>>,
    pub custom: Option<Vec<CustomRow>>,
    /// The network follows device configuration (`deviceManaged`; missing is `false`): the page lists the
    /// policy and the custom paths and changes none of them.
    pub device_managed: bool,
    /// The network runs from the user's own profile and is not saved here (`notSaved`): an edit would not last, so
    /// the page changes none of it either.
    pub not_saved: bool,
}

impl Paths {
    /// The shared question; the arguments are those of [`Entry::args`].
    pub const COMMAND: &'static str = "view.mesh_paths";

    /// Reads the answer.
    pub fn read(answer: &Value) -> Self {
        let links = member(answer, "links")
            .and_then(Value::as_array)
            .map(|links| {
                links
                    .iter()
                    .map(|link| LinkRow {
                        from: text(link, "from").unwrap_or_default(),
                        to: text(link, "to").unwrap_or_default(),
                        via: text(link, "via"),
                        borders: texts(link, "borders"),
                        latency_ms: int(link, "latencyMs"),
                        loss: member(link, "loss").and_then(Value::as_f64),
                        state: text(link, "state").unwrap_or_else(|| "ok".to_owned()),
                    })
                    .collect()
            });
        let custom = member(answer, "custom")
            .and_then(Value::as_array)
            .map(|paths| {
                paths
                    .iter()
                    .map(|path| CustomRow {
                        id: text(path, "id").unwrap_or_default(),
                        target_kind: text(path, "targetKind")
                            .unwrap_or_else(|| "subnet".to_owned()),
                        target_label: text(path, "targetLabel")
                            .or_else(|| text(path, "target"))
                            .unwrap_or_default(),
                        advertiser: text(path, "advertiser"),
                        via: texts(path, "via"),
                        state: text(path, "state").unwrap_or_else(|| "active".to_owned()),
                        unreachable: text(path, "unreachable"),
                    })
                    .collect()
            });
        Self {
            policy: text(answer, "policy").unwrap_or_else(|| "latency".to_owned()),
            links,
            custom,
            device_managed: member(answer, "deviceManaged").and_then(Value::as_bool) == Some(true),
            not_saved: member(answer, "notSaved").and_then(Value::as_bool) == Some(true),
        }
    }
}

/// How many children of a row show before "N more" (docs/mesh-ui.md, N30, N31).
pub const FOLDED_CHILDREN: usize = 5;

/// One subnet row of the compact table, every sentence ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubnetShown {
    /// The subnet as the core gives it: what the page remembers a row by.
    pub id: String,
    pub display: String,
    /// The name the panel gave it.
    pub label: Option<String>,
    /// "Host group · 2", "External network", "Summary"; `None` for a LAN subnet, which has none.
    pub kind: Option<String>,
    /// Multiple sources, overlap, overlaps this device's network, refused: said as text.
    pub marks: Vec<String>,
    /// The dot of the state.
    pub state: Tone,
    /// The advertiser in use, or the unknown mark.
    pub advertiser: String,
    /// The region's name, or the unknown mark.
    pub region: String,
    /// The number, the timeout word or the unknown mark: the unit is in the column header.
    pub latency: String,
    pub latency_tone: Tone,
    /// The latency to sort by.
    pub latency_ms: Option<i64>,
    pub refused: bool,
    /// What the row unfolds into: virtual machines, then other advertisers, then overlaps.
    pub children: Vec<ChildShown>,
    /// How many children show before "N more".
    pub visible: usize,
    /// "N more", or `None` when all show.
    pub remaining: Option<String>,
}

/// The subnets view as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubnetsShown {
    pub rows: Vec<SubnetShown>,
    /// Why there is nothing to list, or `None`.
    pub empty: Option<String>,
    /// "3 public ranges refused", or `None`.
    pub refused: Option<String>,
    /// The network is being joined and nothing is listed yet: skeleton rows, not "no subnets".
    pub loading: bool,
    /// The core did not answer: what is said instead of the table, with a way to ask again.
    pub failure: Option<String>,
}

/// What the table of subnets can be sorted by, in the order of its columns.
pub const SUBNET_SORTS: [&str; 5] = ["subnet", "type", "advertiser", "region", "latency"];

impl SubnetsShown {
    /// The view of a question that was not answered.
    pub fn failed(text: String) -> Self {
        Self {
            rows: Vec::new(),
            empty: None,
            refused: None,
            loading: false,
            failure: Some(text),
        }
    }

    /// The rows in the order the table is sorted by (`by` is one of [`SUBNET_SORTS`], `None` keeps the shared
    /// layer's order). A refused range stays last, and what is missing comes after what is there, in either
    /// direction.
    pub fn sorted(&self, by: Option<&str>, descending: bool) -> Vec<&SubnetShown> {
        let mut rows: Vec<&SubnetShown> = self.rows.iter().collect();
        let Some(by) = by else {
            return rows;
        };
        let missing = |text: &str| text == UNKNOWN;
        rows.sort_by(|a, b| {
            use std::cmp::Ordering;
            let ranked = a.refused.cmp(&b.refused);
            if ranked != Ordering::Equal {
                return ranked;
            }
            // `None` is what is missing: it is last whatever the direction.
            let order = |first: Option<Ordering>| match (first, descending) {
                (Some(order), true) => order.reverse(),
                (Some(order), false) => order,
                (None, _) => Ordering::Equal,
            };
            match by {
                "latency" => match (a.latency_ms, b.latency_ms) {
                    (Some(x), Some(y)) => order(Some(x.cmp(&y))),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                },
                "subnet" => order(Some(address_key(&a.display).cmp(&address_key(&b.display)))),
                other => {
                    let (x, y) = match other {
                        "type" => (
                            a.kind.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
                            b.kind.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
                        ),
                        "advertiser" => (a.advertiser.clone(), b.advertiser.clone()),
                        _ => (a.region.clone(), b.region.clone()),
                    };
                    match (missing(&x), missing(&y)) {
                        (false, false) => order(Some(x.to_lowercase().cmp(&y.to_lowercase()))),
                        (false, true) => Ordering::Less,
                        (true, false) => Ordering::Greater,
                        (true, true) => Ordering::Equal,
                    }
                }
            }
        });
        rows
    }
}

/// A subnet as something to sort by: the address, not the text ("10.9.0.0" after "10.10.0.0" as text is wrong).
fn address_key(display: &str) -> (Vec<u8>, u8) {
    let (address, prefix) = display.split_once('/').unwrap_or((display, ""));
    let octets = match address.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(address)) => address.octets().to_vec(),
        Ok(std::net::IpAddr::V6(address)) => address.octets().to_vec(),
        Err(_) => address.as_bytes().to_vec(),
    };
    (octets, prefix.parse().unwrap_or(0))
}

/// The type of a subnet in words: a host group says how many virtual machines it holds; a LAN subnet has none.
pub fn subnet_type(words: &Words, row: &SubnetRow) -> Option<String> {
    match row.kind.as_str() {
        "host_group" if !row.vms.is_empty() => {
            Some(words.fmt("mesh.kind.host_group_count", &[&row.vms.len().to_string()]))
        }
        other => kind(words, other),
    }
}

/// The marks of a subnet row in words; one this version does not know is left out.
pub fn subnet_marks(words: &Words, row: &SubnetRow) -> Vec<String> {
    row.marks
        .iter()
        .filter_map(|mark| match mark.as_str() {
            "multi_source" | "overlap" | "local_overlap" | "refused" => {
                Some(words.get(&format!("mesh.mark.{mark}")))
            }
            _ => None,
        })
        .collect()
}

/// The latency of a subnet: a refused range has none to measure.
fn subnet_latency(words: &Words, row: &SubnetRow) -> String {
    if row.state == "refused" {
        UNKNOWN.to_owned()
    } else {
        latency(words, row.latency_ms, row.state == "unreachable")
    }
}

/// The dot in front of a subnet: reachable, not reachable, or one that was refused and has no route at all.
fn subnet_tone(state: &str) -> Tone {
    match state {
        "ok" => Tone::Good,
        "unreachable" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

fn subnet_shown(words: &Words, row: &SubnetRow) -> SubnetShown {
    let mut children = Vec::new();
    for vm in &row.vms {
        children.push(ChildShown {
            kind: "vm".to_owned(),
            name: vm.name.clone(),
            detail: vm.domain.clone().or_else(|| vm.address.clone()),
            matched: false,
        });
    }
    if row.advertisers.len() > 1 {
        for advertiser in &row.advertisers {
            children.push(ChildShown {
                kind: "member".to_owned(),
                name: advertiser.name.clone(),
                detail: Some(words.get(if advertiser.in_use {
                    "mesh.advertiser.in_use"
                } else {
                    "mesh.advertiser.standby"
                })),
                matched: false,
            });
        }
    }
    for overlap in &row.overlaps {
        children.push(ChildShown {
            kind: "subnet".to_owned(),
            name: words.fmt("mesh.subnet.overlap", &[overlap]),
            detail: None,
            matched: false,
        });
    }
    let visible = children.len().min(FOLDED_CHILDREN);
    SubnetShown {
        id: row.cidr.clone(),
        display: row.display.clone(),
        label: row.label.clone(),
        kind: subnet_type(words, row),
        marks: subnet_marks(words, row),
        state: subnet_tone(&row.state),
        advertiser: row.advertiser.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
        region: row
            .region
            .as_deref()
            .map_or_else(|| UNKNOWN.to_owned(), |code| region_name(words, Some(code))),
        latency: subnet_latency(words, row),
        latency_tone: if row.state == "refused" {
            Tone::Neutral
        } else {
            tone_of(row.tone.as_deref())
        },
        latency_ms: if row.state == "refused" {
            None
        } else {
            row.latency_ms
        },
        refused: row.state == "refused",
        remaining: (visible < children.len())
            .then(|| words.fmt("mesh.more", &[&(children.len() - visible).to_string()])),
        visible,
        children,
    }
}

fn subnets_shown(words: &Words, subnets: &Subnets, query: &Query) -> SubnetsShown {
    SubnetsShown {
        rows: subnets
            .rows
            .iter()
            .map(|row| subnet_shown(words, row))
            .collect(),
        empty: subnets.rows.is_empty().then(|| {
            words.get(if query.search.trim().is_empty() {
                "mesh.subnets.empty"
            } else {
                "mesh.subnets.no_match"
            })
        }),
        refused: (subnets.refused > 0)
            .then(|| words.fmt("mesh.subnets.refused", &[&subnets.refused.to_string()])),
        loading: false,
        failure: None,
    }
}

/// One cross-region link as drawn: a line of the links table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkShown {
    /// "Europe to Mainland China".
    pub title: String,
    /// Reachable, detoured or down.
    pub state: String,
    /// The dot in front of the state.
    pub state_tone: Tone,
    /// "Via Asia Pacific" for a detour, else `None`.
    pub via: Option<String>,
    /// The border members, or the unknown mark.
    pub borders: String,
    /// The number or the unknown mark.
    pub latency: String,
    pub latency_tone: Tone,
    /// "1.2%" or the unknown mark.
    pub loss: String,
    /// The latency and the loss (in tenths of a percent) to sort by.
    pub latency_ms: Option<i64>,
    pub loss_tenths: Option<i64>,
    /// The link is down: it stays last when the table is sorted.
    pub down: bool,
}

/// One custom path as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomShown {
    pub id: String,
    /// The member or the subnet.
    pub target: String,
    /// The target is an address, drawn in the address font.
    pub mono: bool,
    /// "Advertised by ams-gw" for a subnet, else `None`.
    pub detail: Option<String>,
    /// The waypoints, joined by arrows, or the unknown mark.
    pub via: String,
    /// Active or fallen back.
    pub state: String,
    pub state_tone: Tone,
    /// "sha-host unreachable" while fallen back, else `None`.
    pub problem: Option<String>,
}

/// The paths view as it is drawn: three sections, read only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathsShown {
    /// The default routing in words.
    pub policy: String,
    pub links: Vec<LinkShown>,
    /// Why there are no links, or `None`.
    pub links_empty: Option<String>,
    /// An empty list still permits adding a path; an absent list does not.
    pub custom_supported: bool,
    pub custom: Vec<CustomShown>,
    /// Why there are no custom paths, or `None`.
    pub custom_empty: Option<String>,
    /// The network follows device configuration or is not saved here: no way to add, edit or remove a path, and
    /// the note below.
    pub read_only: bool,
    /// The one sentence that says why, on a read-only page.
    pub managed_note: Option<String>,
    /// The network is being joined and nothing is listed yet: skeleton rows.
    pub loading: bool,
    /// The core did not answer: what is said instead of the sections, with a way to ask again.
    pub failure: Option<String>,
    /// The engine runs `mesh_set_paths` (`capabilities.mesh_commands`): 添加自定义路径, 编辑 and 移除 are drawn. Without
    /// it the custom paths are listed read-only.
    pub can_edit: bool,
}

/// What the table of cross-region links can be sorted by, in the order of its columns.
pub const LINK_SORTS: [&str; 5] = ["link", "state", "border", "latency", "loss"];
/// What the table of custom paths can be sorted by.
pub const CUSTOM_SORTS: [&str; 3] = ["target", "via", "state"];

/// Orders by what is there: what is missing comes after it in either direction. `None` is missing.
fn by_value<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (Some(x), Some(y)) => {
            let order = x.cmp(&y);
            if descending {
                order.reverse()
            } else {
                order
            }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// A text for sorting: `None` for the unknown mark.
fn text_key(text: &str) -> Option<String> {
    (text != UNKNOWN).then(|| text.to_lowercase())
}

impl PathsShown {
    /// The links in the order the table is sorted by (`by` is one of [`LINK_SORTS`]; `None` keeps the core's
    /// order). A link that is down stays last and what is missing comes after what is there, in either direction.
    pub fn sorted_links(&self, by: Option<&str>, descending: bool) -> Vec<&LinkShown> {
        let mut rows: Vec<&LinkShown> = self.links.iter().collect();
        let Some(by) = by else {
            return rows;
        };
        rows.sort_by(|a, b| {
            a.down.cmp(&b.down).then_with(|| match by {
                "state" => by_value(text_key(&a.state), text_key(&b.state), descending),
                "border" => by_value(text_key(&a.borders), text_key(&b.borders), descending),
                "latency" => by_value(a.latency_ms, b.latency_ms, descending),
                "loss" => by_value(a.loss_tenths, b.loss_tenths, descending),
                _ => by_value(text_key(&a.title), text_key(&b.title), descending),
            })
        });
        rows
    }

    /// The custom paths in the order the table is sorted by (`by` is one of [`CUSTOM_SORTS`]).
    pub fn sorted_custom(&self, by: Option<&str>, descending: bool) -> Vec<&CustomShown> {
        let mut rows: Vec<&CustomShown> = self.custom.iter().collect();
        let Some(by) = by else {
            return rows;
        };
        rows.sort_by(|a, b| match by {
            "via" => by_value(text_key(&a.via), text_key(&b.via), descending),
            "state" => by_value(text_key(&a.state), text_key(&b.state), descending),
            _ => by_value(text_key(&a.target), text_key(&b.target), descending),
        });
        rows
    }

    /// The view of a question that was not answered.
    pub fn failed(text: String) -> Self {
        Self {
            policy: String::new(),
            links: Vec::new(),
            links_empty: None,
            custom_supported: false,
            custom: Vec::new(),
            custom_empty: None,
            read_only: false,
            managed_note: None,
            loading: false,
            failure: Some(text),
            can_edit: false,
        }
    }
}

/// The arrow between waypoints.
pub const ARROW: &str = " → ";

/// The routing policy in words: lowest latency (the default) or fewest hops.
pub fn policy_text(words: &Words, policy: &str) -> String {
    words.get(if policy == "hops" {
        "mesh.policy.hops"
    } else {
        "mesh.policy.latency"
    })
}

/// The catalogue key of the sentence a read-only paths page or settings dialog shows: device configuration first,
/// else a network that is not saved here; `None` when the network can be changed.
pub fn read_only_note(device_managed: bool, not_saved: bool) -> Option<&'static str> {
    if device_managed {
        Some("mesh.paths.managed")
    } else if not_saved {
        Some("mesh.paths.not_saved")
    } else {
        None
    }
}

fn paths_shown(words: &Words, paths: &Paths) -> PathsShown {
    let separator = if words.0 == Language::English {
        ", "
    } else {
        "、"
    };
    let links: Vec<LinkShown> = paths
        .links
        .iter()
        .flatten()
        .map(|link| LinkShown {
            title: words.fmt(
                "mesh.paths.pair",
                &[
                    &region_name(words, Some(link.from.as_str())),
                    &region_name(words, Some(link.to.as_str())),
                ],
            ),
            state: link_state(words, &link.state),
            state_tone: link_tone(&link.state),
            via: if link.state == "detour" {
                link.via
                    .as_deref()
                    .map(|via| words.fmt("mesh.link.via", &[&region_name(words, Some(via))]))
            } else {
                None
            },
            borders: if link.borders.is_empty() {
                UNKNOWN.to_owned()
            } else {
                link.borders.join(separator)
            },
            latency: link
                .latency_ms
                .map_or_else(|| UNKNOWN.to_owned(), |ms| ms.to_string()),
            latency_tone: latency_tone(link.latency_ms, link.state == "down"),
            loss: link.loss.map_or_else(|| UNKNOWN.to_owned(), loss_text),
            latency_ms: link.latency_ms,
            loss_tenths: link.loss.map(|ratio| (ratio * 1000.0).round() as i64),
            down: link.state == "down",
        })
        .collect();
    let custom: Vec<CustomShown> = paths
        .custom
        .iter()
        .flatten()
        .map(|path| {
            let fallen = path.state == "fallback";
            CustomShown {
                id: path.id.clone(),
                target: path.target_label.clone(),
                mono: path.target_kind == "subnet",
                detail: path
                    .advertiser
                    .as_deref()
                    .map(|advertiser| words.fmt("mesh.path.advertiser", &[advertiser])),
                // The whole way, from this device to the target: the same path the other platforms show.
                via: std::iter::once(words.get("mesh.self"))
                    .chain(path.via.iter().cloned())
                    .chain(std::iter::once(path.target_label.clone()))
                    .collect::<Vec<_>>()
                    .join(ARROW),
                state: words.get(if fallen {
                    "mesh.mark.fallback"
                } else {
                    "mesh.path.active"
                }),
                state_tone: if fallen { Tone::Warning } else { Tone::Good },
                problem: if fallen {
                    path.unreachable
                        .as_deref()
                        .map(|member| words.fmt("mesh.path.unreachable", &[member]))
                } else {
                    None
                },
            }
        })
        .collect();
    PathsShown {
        policy: policy_text(words, &paths.policy),
        links_empty: links.is_empty().then(|| words.get("mesh.paths.links_none")),
        links,
        custom_supported: paths.custom.is_some(),
        custom_empty: custom
            .is_empty()
            .then(|| words.get("mesh.paths.custom_none")),
        custom,
        read_only: paths.device_managed || paths.not_saved,
        managed_note: read_only_note(paths.device_managed, paths.not_saved)
            .map(|note| words.get(note)),
        loading: false,
        failure: None,
        can_edit: false,
    }
}

/// One line of the detail pane: a label and its value, or a single text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailFact {
    /// Names the line (`domain`, `address`, …): what the page builds its widget name from.
    pub key: &'static str,
    /// The label, or the single text when `value` is `None`.
    pub label: String,
    pub value: Option<String>,
    /// The name of the button that copies the value, or `None` when it cannot be copied.
    pub copy: Option<String>,
    /// The dot in front of the value.
    pub dot: Option<Tone>,
    /// The value (the label of a line without one) is an address or a domain and is drawn in the address font.
    pub mono: bool,
    /// The line is a mark: warning-coloured text.
    pub mark: bool,
}

impl DetailFact {
    fn new(key: &'static str, label: impl Into<String>, value: Option<String>) -> Self {
        Self {
            key,
            label: label.into(),
            value,
            copy: None,
            dot: None,
            mono: false,
            mark: false,
        }
    }

    fn copyable(mut self, copy: String) -> Self {
        self.copy = Some(copy);
        self
    }

    fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    fn dotted(mut self, tone: Tone) -> Self {
        self.dot = Some(tone);
        self
    }

    /// The value goes under its label, not beside it: it is an identifier to copy, or it is a sentence that
    /// does not fit beside a label in a narrow pane.
    pub fn stacked(&self) -> bool {
        self.value
            .as_ref()
            .is_some_and(|value| self.copy.is_some() || value.chars().count() > STACKED_FROM)
    }
}

/// A value longer than this many characters goes under its label.
const STACKED_FROM: usize = 22;

/// A group of lines of the detail pane, under a heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailSection {
    pub key: &'static str,
    pub title: Option<String>,
    pub facts: Vec<DetailFact>,
}

/// The detail pane of a member or a subnet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailShown {
    /// What the pane shows: `member:<id>` or `subnet:<cidr>`.
    pub key: String,
    /// "Member details".
    pub heading: String,
    /// The member's name or the subnet.
    pub title: String,
    pub sections: Vec<DetailSection>,
}

/// The key of a member's detail.
pub fn member_key(id: &str) -> String {
    format!("member:{id}")
}

/// The key of a subnet's detail.
pub fn subnet_key(cidr: &str) -> String {
    format!("subnet:{cidr}")
}

/// The detail of every member the list shows and every subnet the view lists.
fn details(words: &Words, answers: &Answers) -> Vec<DetailShown> {
    let mut found: Vec<DetailShown> = answers
        .members
        .groups
        .iter()
        .flat_map(|group| group.rows.iter())
        .map(|row| detail_for_member(words, row, &answers.status))
        .collect();
    if let Some(subnets) = &answers.subnets {
        found.extend(subnets.rows.iter().map(|row| detail_for_subnet(words, row)));
    }
    found
}

/// The pane of a member. The row gives what the list shows; the snapshot gives the region, the hops and the
/// state of the path, which the list does not carry.
pub fn detail_for_member(words: &Words, row: &MemberRow, status: &Status) -> DetailShown {
    let element: Option<&Value> = if row.own {
        member(&status.raw, "self")
    } else {
        list_ref(&status.raw, "members")
            .iter()
            .find(|candidate| text(candidate, "id").as_deref() == Some(row.id.as_str()))
    };
    let mut identity = Vec::new();
    let tone = if row.own {
        Tone::Good
    } else {
        state_tone(&row.state)
    };
    identity.push(
        DetailFact::new(
            "state",
            words.get("mesh.detail.state"),
            Some(words.get(if tone == Tone::Danger {
                "mesh.member.offline"
            } else {
                "mesh.member.online"
            })),
        )
        .dotted(tone),
    );
    if let Some(domain) = &row.domain {
        identity.push(
            DetailFact::new("domain", words.get("mesh.domain"), Some(domain.clone()))
                .mono()
                .copyable(words.get("mesh.domain.copy")),
        );
    }
    if let Some(address) = &row.address {
        identity.push(
            DetailFact::new("address", words.get("mesh.address"), Some(address.clone()))
                .mono()
                .copyable(words.get("mesh.address.copy")),
        );
    }
    if let Some(role) = role(words, row.role.as_deref()) {
        identity.push(DetailFact::new(
            "role",
            words.get("mesh.detail.role"),
            Some(role),
        ));
    }
    if let Some(code) = element.and_then(|found| text(found, "region")) {
        // Only this device knows why it is in its region.
        let line = match (&status.own, row.own) {
            (Some(own), true) if own.region.is_some() => region_line(
                words,
                own.region.as_deref().unwrap_or_default(),
                own.region_state.as_deref(),
                own.region_border.as_deref(),
            ),
            _ => region_name(words, Some(code.as_str())),
        };
        identity.push(DetailFact::new(
            "region",
            words.get("mesh.region"),
            Some(line),
        ));
    }
    for mark_id in &row.marks {
        if let Some(sentence) = mark(words, mark_id) {
            let mut fact = DetailFact::new("mark", sentence, None);
            fact.mark = mark_id != "external_bridge";
            identity.push(fact);
        }
    }
    let mut sections = vec![DetailSection {
        key: "identity",
        title: None,
        facts: identity,
    }];

    if !row.own {
        let mut path = vec![DetailFact::new(
            "connection",
            words.get("mesh.column.connection"),
            Some(connection(words, &row.connection, row.hops)),
        )];
        if let Some(found) = element {
            path.push(DetailFact::new(
                "path_state",
                words.get("mesh.detail.path_state"),
                Some(path_state(words, text(found, "pathState").as_deref())),
            ));
            // Why the traffic goes direct or through a relay: nothing is added for a kernel that does not say.
            path.extend(direct_facts(words, found));
        }
        let mut delay = DetailFact::new(
            "latency",
            words.get("mesh.column.latency"),
            Some(latency(words, row.latency_ms, member_unreachable(row))),
        );
        if row.latency_ms.is_some() {
            delay = delay.dotted(tone_of(row.tone.as_deref()));
        }
        path.push(delay);
        sections.push(DetailSection {
            key: "path",
            title: Some(words.get("mesh.detail.path")),
            facts: path,
        });
        let hops = hops(words, &status.raw, element);
        if !hops.is_empty() {
            sections.push(DetailSection {
                key: "hops",
                title: Some(words.get("mesh.detail.hops")),
                facts: hops,
            });
        }
    }

    let by_kind = |wanted: &str, key: &'static str| -> Vec<DetailFact> {
        row.children
            .iter()
            .filter(|child| child.kind == wanted)
            .map(|child| {
                if wanted == "subnet" {
                    DetailFact::new(key, child.name.clone(), None).mono()
                } else {
                    DetailFact::new(
                        key,
                        child.name.clone(),
                        child.domain.clone().or_else(|| child.address.clone()),
                    )
                    .mono()
                }
            })
            .collect()
    };
    for (wanted, key, title) in [
        ("subnet", "subnets", "mesh.detail.subnets"),
        ("vm", "vms", "mesh.detail.vms"),
        ("device", "devices", "mesh.detail.devices"),
    ] {
        let facts = by_kind(wanted, key);
        if !facts.is_empty() {
            sections.push(DetailSection {
                key,
                title: Some(words.get(title)),
                facts,
            });
        }
    }
    DetailShown {
        key: member_key(&row.id),
        heading: words.get("mesh.detail.member"),
        title: row.name.clone(),
        sections,
    }
}

/// The pane of a subnet.
pub fn detail_for_subnet(words: &Words, row: &SubnetRow) -> DetailShown {
    let mut identity = vec![DetailFact::new(
        "subnet",
        words.get("mesh.column.subnet"),
        Some(row.display.clone()),
    )
    .mono()
    .copyable(words.get("mesh.detail.copy_subnet"))];
    if let Some(label) = &row.label {
        identity.push(DetailFact::new(
            "label",
            words.get("mesh.sort.name"),
            Some(label.clone()),
        ));
    }
    if let Some(kind) = subnet_type(words, row) {
        identity.push(DetailFact::new(
            "type",
            words.get("mesh.column.type"),
            Some(kind),
        ));
    }
    identity.push(DetailFact::new(
        "advertiser",
        words.get("mesh.column.advertiser"),
        Some(row.advertiser.clone().unwrap_or_else(|| UNKNOWN.to_owned())),
    ));
    if let Some(code) = &row.region {
        identity.push(DetailFact::new(
            "region",
            words.get("mesh.region"),
            Some(region_name(words, Some(code.as_str()))),
        ));
    }
    if let Some(gateway) = &row.gateway {
        identity.push(DetailFact::new(
            "gateway",
            words.get("mesh.role.gateway"),
            Some(gateway.clone()),
        ));
        if row.has_backup {
            identity.push(DetailFact::new(
                "backup",
                words.get("mesh.host_group.backup"),
                None,
            ));
        }
    }
    if let Some(bridge) = &row.bridge {
        identity.push(DetailFact::new(
            "bridge",
            words.get("mesh.mark.external_bridge"),
            Some(bridge.clone()),
        ));
    }
    let mut delay = DetailFact::new(
        "latency",
        words.get("mesh.column.latency"),
        Some(subnet_latency(words, row)),
    );
    if row.state != "refused" && row.latency_ms.is_some() {
        delay = delay.dotted(tone_of(row.tone.as_deref()));
    }
    identity.push(delay);
    for sentence in subnet_marks(words, row) {
        let mut fact = DetailFact::new("mark", sentence, None);
        fact.mark = true;
        identity.push(fact);
    }
    let mut sections = vec![DetailSection {
        key: "identity",
        title: None,
        facts: identity,
    }];
    if !row.path.is_empty() {
        sections.push(DetailSection {
            key: "hops",
            title: Some(words.get("mesh.detail.hops")),
            facts: row
                .path
                .iter()
                .map(|name| DetailFact::new("hop", name.clone(), None))
                .collect(),
        });
    }
    if row.advertisers.len() > 1 {
        sections.push(DetailSection {
            key: "advertisers",
            title: Some(words.get("mesh.column.advertiser")),
            facts: row
                .advertisers
                .iter()
                .map(|advertiser| {
                    DetailFact::new(
                        "advertiser",
                        advertiser.name.clone(),
                        Some(words.get(if advertiser.in_use {
                            "mesh.advertiser.in_use"
                        } else {
                            "mesh.advertiser.standby"
                        })),
                    )
                })
                .collect(),
        });
    }
    if !row.vms.is_empty() {
        sections.push(DetailSection {
            key: "vms",
            title: Some(words.get("mesh.detail.vms")),
            facts: row
                .vms
                .iter()
                .map(|vm| {
                    DetailFact::new(
                        "vm",
                        vm.name.clone(),
                        vm.domain.clone().or_else(|| vm.address.clone()),
                    )
                    .mono()
                })
                .collect(),
        });
    }
    if !row.overlaps.is_empty() {
        sections.push(DetailSection {
            key: "overlaps",
            title: Some(words.get("mesh.detail.overlaps")),
            facts: row
                .overlaps
                .iter()
                .map(|overlap| DetailFact::new("overlap", overlap.clone(), None).mono())
                .collect(),
        });
    }
    DetailShown {
        key: subnet_key(&row.cidr),
        heading: words.get("mesh.detail.subnet"),
        title: row.display.clone(),
        sections,
    }
}

/// How the path to a member was chosen: automatically, by a custom path, or fallen back to the default.
pub fn path_state(words: &Words, state: Option<&str>) -> String {
    match state {
        Some("custom" | "active") => words.get("mesh.path_state.custom"),
        Some("fallback") => words.get("mesh.mark.fallback"),
        Some("first_hop_only") => words.get("mesh.mark.first_hop_only"),
        _ => words.get("mesh.path_state.auto"),
    }
}

/// What the snapshot says of this device's attempt to reach a member directly (`members[].direct`, kernel 0.5 and
/// later): the state, why it stands there, the failures in a row and how a direct link was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direct {
    /// `connected`, `trying`, `backoff`, `disabled` or `not_attempted`.
    pub state: String,
    pub reason: Option<String>,
    /// The failures in a row; 0 when the snapshot gives none.
    pub failures: i64,
    /// `listener` or `punch` once connected.
    pub method: Option<String>,
}

/// The reasons that have a sentence. Any other one (`all_candidates_failed`, `rpc_failed`, `connection_ended`) says
/// nothing a person can act on, so the line is left out.
const DIRECT_REASONS: [&str; 6] = [
    "peer_disable_p2p",
    "symmetric_nat",
    "punch_failed",
    "no_candidates",
    "nat_unknown",
    "on_demand_idle",
];

impl Direct {
    /// Reads the `direct` object of a member; `None` when the member has none (an older kernel, or a member not
    /// recorded yet) or it has no state.
    pub fn read(member_value: &Value) -> Option<Self> {
        let direct = member(member_value, "direct").filter(|direct| direct.is_object())?;
        Some(Self {
            state: text(direct, "state")?,
            reason: text(direct, "reason"),
            failures: int(direct, "failures").unwrap_or(0).max(0),
            method: text(direct, "method"),
        })
    }

    /// The state in words, or `None` for a state this version does not know.
    pub fn state_text(&self, words: &Words) -> Option<String> {
        Some(match self.state.as_str() {
            "connected" => match self.method.as_deref() {
                Some("listener") => words.get("mesh.direct.connected_listener"),
                Some("punch") => words.get("mesh.direct.connected_punch"),
                _ => words.get("mesh.direct.connected"),
            },
            "trying" => words.get("mesh.direct.trying"),
            "backoff" if self.failures > 0 => {
                words.fmt("mesh.direct.backoff", &[&self.failures.to_string()])
            }
            "backoff" => words.get("mesh.direct.backoff_wait"),
            "disabled" => words.get("mesh.direct.disabled"),
            "not_attempted" => words.get("mesh.direct.not_attempted"),
            _ => return None,
        })
    }

    /// The reason in words, or `None` when there is none to show: a state that is not waiting or refused, or a
    /// reason without a sentence.
    pub fn reason_text(&self, words: &Words) -> Option<String> {
        let reason = self.reason.as_deref()?;
        (matches!(
            self.state.as_str(),
            "backoff" | "disabled" | "not_attempted"
        ) && DIRECT_REASONS.contains(&reason))
        .then(|| words.get(&format!("mesh.direct.reason.{reason}")))
    }
}

/// The lines of a member's pane for `members[].direct`: the state, then the reason when there is one. Empty when
/// the member has no `direct`, so that an older kernel shows nothing.
pub fn direct_facts(words: &Words, member_value: &Value) -> Vec<DetailFact> {
    let Some(direct) = Direct::read(member_value) else {
        return Vec::new();
    };
    let Some(state) = direct.state_text(words) else {
        return Vec::new();
    };
    let mut facts = vec![DetailFact::new(
        "direct",
        words.get("mesh.direct"),
        Some(state),
    )];
    if let Some(reason) = direct.reason_text(words) {
        facts.push(DetailFact::new(
            "direct_reason",
            words.get("mesh.direct.reason"),
            Some(reason),
        ));
    }
    facts
}

/// This device's NAT type in words (`self.nat.type`), or `None` for none or an unknown one.
pub fn nat_text(words: &Words, kind: Option<&str>) -> Option<String> {
    match kind {
        Some(kind @ ("open" | "cone" | "symmetric" | "unknown")) => {
            Some(words.get(&format!("mesh.nat.{kind}")))
        }
        _ => None,
    }
}

/// The members the traffic goes through, in order, each with its region; a hop into another region is the
/// cross-region link.
fn hops(words: &Words, status: &Value, element: Option<&Value>) -> Vec<DetailFact> {
    let Some(element) = element else {
        return Vec::new();
    };
    let known = list_ref(status, "members");
    let mut before: Option<String> = None;
    let mut found = Vec::new();
    for id in texts(element, "path") {
        let hop = known
            .iter()
            .find(|candidate| text(candidate, "id").as_deref() == Some(id.as_str()));
        let name = hop
            .and_then(|hop| text(hop, "name"))
            .unwrap_or_else(|| id.clone());
        let mut note = None;
        if let Some(code) = hop.and_then(|hop| text(hop, "region")) {
            let region = region_name(words, Some(code.as_str()));
            note = Some(match &before {
                Some(earlier) if *earlier != code => {
                    words.fmt("mesh.detail.cross_region", &[&region])
                }
                _ => region,
            });
            before = Some(code);
        }
        // The hop is what the path goes through: the line's name is 经过, and the value the member with its region.
        let value = match note {
            Some(note) => format!("{name} · {note}"),
            None => name,
        };
        found.push(DetailFact::new(
            "hop",
            words.get("mesh.detail.via"),
            Some(value),
        ));
    }
    found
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

/// Whether a member cannot be reached: its state or its connection says so. A relayed member is reachable; the
/// kernel just does not measure its latency.
fn member_unreachable(row: &MemberRow) -> bool {
    row.state == "unreachable" || row.connection == "unreachable"
}

/// The latency in milliseconds without its unit (the column header has it). Without a value: the word for no
/// answer when the member, route or link is unreachable, otherwise 「—」 (not measured, as for a relayed member, N13).
pub fn latency(words: &Words, milliseconds: Option<i64>, unreachable: bool) -> String {
    milliseconds.map_or_else(
        || {
            if unreachable {
                words.get("mesh.latency.timeout")
            } else {
                UNKNOWN.to_owned()
            }
        },
        |ms| ms.to_string(),
    )
}

/// The tone of a latency: fast under 120 ms, medium under 250 ms, slow from there. Without a value it is
/// `timeout` when unreachable and `none` when not measured. The thresholds are the node list's and the shared
/// layer's (`view.mesh_latency_tone`).
pub fn tone_name(milliseconds: Option<i64>, unreachable: bool) -> &'static str {
    match milliseconds {
        None if unreachable => "timeout",
        None => "none",
        Some(ms) if ms < 120 => "fast",
        Some(ms) if ms < 250 => "medium",
        Some(_) => "slow",
    }
}

/// The colour of a latency.
pub fn latency_tone(milliseconds: Option<i64>, unreachable: bool) -> Tone {
    tone_of(Some(tone_name(milliseconds, unreachable)))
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

    /// The variants `--mesh-variant` takes: `paths` adds cross-region links and custom paths; `paths-empty`
    /// advertises custom paths without entries (the base snapshot omits the field).
    pub const VARIANTS: [&str; 6] = [
        "pending",
        "rejected",
        "joining",
        "paths",
        "paths-empty",
        "offline",
    ];

    /// The snapshot, or for a variant the one whose region change request is pending or was refused with the
    /// administrator's reason (the same changes as the Apple clients and the Windows window make), or the one of
    /// a network that is still being joined and has no members yet (the page's loading state).
    pub fn status(language: Language, variant: Option<&str>) -> Value {
        let mut root: Value = serde_json::from_str(BASE).unwrap_or(Value::Null);
        // The two cross-region links every platform's demo shows: eu to ap reachable, eu to cn down. The shared
        // file lists none, as the Windows window injects them too; a network still being joined has none.
        if !matches!(variant, Some("joining" | "offline")) {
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
        if variant == "joining" || variant == "offline" {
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
            if let Some(root) = root.as_object_mut() {
                for key in ["self", "members", "regions", "subnets", "links"] {
                    root.remove(key);
                }
            }
            return root;
        }
        if variant == "paths-empty" {
            root["paths"] = json!([]);
            return root;
        }
        if variant == "paths" {
            // Two custom paths on top of the links: the paths view has something to show in every section.
            if let Some(root) = root.as_object_mut() {
                root.insert(
                    "paths".into(),
                    json!([
                        {"id": "p-1", "target": {"subnet": "192.168.20.0/24"}, "via": ["m-1"], "state": "active"},
                        {"id": "p-2", "target": {"peer": "m-3"}, "via": ["m-1"], "state": "active"}
                    ]),
                );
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

pub(crate) fn member<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|found| !found.is_null())
}

/// A string member; an empty one reads as absent.
pub(crate) fn text(value: &Value, name: &str) -> Option<String> {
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

/// The strings of a list member; anything else in it is left out.
pub(crate) fn texts(value: &Value, name: &str) -> Vec<String> {
    list_ref(value, name)
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// A list member as it is, without copying it; absent reads as empty.
pub(crate) fn list_ref<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    member(value, name)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

pub(crate) fn int(value: &Value, name: &str) -> Option<i64> {
    member(value, name).and_then(Value::as_i64)
}

pub(crate) fn list(value: &Value, name: &str) -> Vec<Value> {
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
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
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
            let unreachable = case["args"]["unreachable"].as_bool().unwrap_or(false);
            assert_eq!(
                case["answer"].as_str(),
                Some(tone_name(ms, unreachable)),
                "{case}"
            );
        }
        assert_eq!(latency_tone(Some(119), false), Tone::Good);
        assert_eq!(latency_tone(Some(120), false), Tone::Warning);
        assert_eq!(latency_tone(Some(250), false), Tone::Danger);
        assert_eq!(latency_tone(None, false), Tone::Neutral);
        assert_eq!(latency_tone(None, true), Tone::Neutral);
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

        // This device: the role only (the connection column says it is this device); no latency, no colour.
        let own = &group.rows[0];
        assert_eq!(own.name, "par-laptop");
        assert_eq!(
            own.tags,
            vec![Tag {
                text: "Endpoint".into(),
                tone: Tone::Accent
            }]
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
        assert_eq!(gateway.connection, "Relayed (hops: 1)");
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
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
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
            Some("Join failed: the network name or network secret differs from the peer's.")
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
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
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
        assert_eq!(page.demo.as_deref(), Some("Demo data, not a real network."));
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
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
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
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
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
    fn the_placeholder_with_no_engine_is_not_loading_and_says_so() {
        let offline = demo::status(Language::English, Some("offline"));
        let status = Status::read(&offline);
        assert!(!status.network.as_ref().unwrap().engine_running);
        let answers = Answers {
            status,
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
        };
        for language in [Language::English, Language::Chinese] {
            let words = Words(language);
            let page = shown(
                language,
                Link::Connected,
                false,
                Some(&answers),
                false,
                &Query::default(),
                None,
            );
            let members = page.members.unwrap();
            assert!(!members.loading);
            assert_eq!(members.empty, Some(words.get("mesh.members.offline")));
            let header = page.header.unwrap();
            assert_eq!(header.status, words.get("mesh.state.offline"));
            assert_eq!(header.status_tone, Tone::Neutral);
            assert_eq!(page.notices.len(), 1);
            assert_eq!(page.notices[0].text, words.get("mesh.offline"));
        }
        // A live answer that is still joining keeps the skeleton and has no such notice.
        let mut live = demo::status(Language::English, Some("joining"));
        assert!(live["network"].get("engineRunning").is_none());
        live["network"]["state"] = json!("joining");
        let answers = Answers {
            status: Status::read(&live),
            ..answers
        };
        let page = shown(
            Language::English,
            Link::Connected,
            false,
            Some(&answers),
            false,
            &Query::default(),
            None,
        );
        assert!(page.members.unwrap().loading);
        assert!(page.notices.is_empty());
    }

    #[test]
    fn every_id_the_page_uses_has_wording_in_every_language() {
        let mut ids: Vec<String> = [
            "nav.mesh",
            "page.mesh.summary",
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
            "mesh.members.offline",
            "mesh.offline",
            "mesh.settings.offline",
            "mesh.state.offline",
            "mesh.more",
            "mesh.count",
            "mesh.count.subnets",
            "mesh.error.members",
            "mesh.error.subnets",
            "mesh.error.paths",
            "mesh.own.identity",
            "mesh.own.roles",
            "mesh.own.advertised",
            "mesh.own.running",
            "mesh.own.none",
            "mesh.region.request",
            "mesh.region.withdraw",
            "mesh.region.submit",
            "mesh.role.relay",
            "mesh.role.host_mode",
            "mesh.network.add",
            "mesh.network.remove",
            "mesh.network.removed",
            "mesh.path.add",
            "mesh.path.edit",
            "mesh.path.remove",
            "mesh.settings.dns_enabled",
            "mesh.settings.suffix",
            "mesh.settings.suffix_invalid",
            "form.discard_title",
            "form.discard_body",
            "action.discard",
            "action.keep_editing",
            "mesh.retry",
            "mesh.self",
            "mesh.detail",
            "proxies.delay.ms",
            "mesh.failure.unsupported",
            "mesh.failure.managed_owner_conflict",
            "mesh.paths.managed",
            "mesh.paths.not_saved",
            "mesh.failure.other",
            "mesh.view.members",
            "mesh.view.subnets",
            "mesh.view.paths",
            "mesh.view.own",
            "mesh.advertiser.in_use",
            "mesh.advertiser.standby",
            "mesh.column.advertiser",
            "mesh.column.border",
            "mesh.column.link",
            "mesh.column.loss",
            "mesh.column.state",
            "mesh.column.subnet",
            "mesh.column.target",
            "mesh.column.type",
            "column.path",
            "mesh.detail.close",
            "mesh.detail.copy_subnet",
            "mesh.detail.cross_region",
            "mesh.detail.devices",
            "mesh.detail.hops",
            "mesh.detail.member",
            "mesh.detail.overlaps",
            "mesh.detail.path",
            "mesh.detail.path_state",
            "mesh.detail.role",
            "mesh.detail.state",
            "mesh.detail.via",
            "mesh.detail.subnet",
            "mesh.detail.subnets",
            "mesh.detail.vms",
            "mesh.direct",
            "mesh.direct.reason",
            "mesh.host_group.backup",
            "mesh.nat",
            "mesh.kind.host_group_count",
            "mesh.mark.local_overlap",
            "mesh.mark.multi_source",
            "mesh.mark.overlap",
            "mesh.mark.refused",
            "mesh.member.offline",
            "mesh.member.online",
            "mesh.path.active",
            "mesh.path.advertiser",
            "mesh.path.unreachable",
            "mesh.path_state.auto",
            "mesh.path_state.custom",
            "mesh.paths.custom",
            "mesh.paths.custom_none",
            "mesh.paths.default",
            "mesh.paths.links",
            "mesh.paths.links_none",
            "mesh.paths.pair",
            "mesh.paths.policy",
            "mesh.policy.hops",
            "mesh.policy.latency",
            "mesh.subnet.overlap",
            "mesh.subnets.empty",
            "mesh.subnets.no_match",
            "mesh.subnets.refused",
            "node.copied",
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

    // -----------------------------------------------------------------------------------------------------------
    // Subnets, paths and the detail pane.

    /// The sample answers of one shared question, in the order of the fixtures.
    fn answers_of(command: &str) -> Vec<Value> {
        cases(command)
            .into_iter()
            .map(|case| case["answer"].clone())
            .collect()
    }

    fn subnet_page(language: Language, answer: &Value, search: &str) -> SubnetsShown {
        subnets_shown(
            &Words(language),
            &Subnets::read(answer),
            &Query {
                search: search.to_owned(),
                ..Query::default()
            },
        )
    }

    /// The sample list of subnets that has a host group in it.
    fn host_group_sample() -> Value {
        answers_of(Subnets::COMMAND)
            .into_iter()
            .find(|answer| answer.to_string().contains("host_group"))
            .expect("a sample with a host group")
    }

    #[test]
    fn the_subnets_are_read_and_said_in_every_language() {
        let samples = answers_of(Subnets::COMMAND);
        assert!(samples.len() >= 3);
        for language in Language::ALL {
            for answer in &samples {
                let read = Subnets::read(answer);
                let page = subnet_page(language, answer, "x");
                assert_eq!(page.rows.len(), read.rows.len());
                for (row, shown) in read.rows.iter().zip(&page.rows) {
                    assert_eq!(shown.id, row.cidr);
                    assert_eq!(shown.display, row.display);
                    // Every sentence is ready: no placeholder is left, and nothing is empty.
                    for text in [&shown.advertiser, &shown.region, &shown.latency] {
                        assert!(!text.is_empty() && !text.contains('{'), "{text}");
                    }
                    for text in shown.kind.iter().chain(&shown.marks) {
                        assert!(!text.is_empty() && !text.contains('{'), "{text}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_host_group_says_how_many_machines_and_unfolds_into_them() {
        let answer = host_group_sample();
        let page = subnet_page(Language::English, &answer, "");
        let group = page
            .rows
            .iter()
            .find(|row| row.id == "10.127.3.0/24")
            .expect("the host group");
        assert_eq!(group.kind.as_deref(), Some("Host group · 2"));
        assert_eq!(group.children.len(), 2);
        assert!(group.children.iter().all(|child| child.kind == "vm"));
        assert_eq!(group.children[0].name, "build-1");
        assert_eq!(
            group.children[0].detail.as_deref(),
            Some("build-1.eu.mesh.internal")
        );
        // Two machines are under the fold of five.
        assert_eq!(group.visible, 2);
        assert!(group.remaining.is_none());
        let chinese = subnet_page(Language::Chinese, &answer, "");
        let group = chinese
            .rows
            .iter()
            .find(|row| row.id == "10.127.3.0/24")
            .unwrap();
        assert_eq!(group.kind.as_deref(), Some("宿主组 · 2"));
        // Its range cannot be reached now: the dot says so, and the latency is the timeout word.
        assert_eq!(group.state, Tone::Danger);
        assert_eq!(group.latency, "超时");
    }

    #[test]
    fn external_and_summary_ranges_are_tagged_and_a_lan_range_is_not() {
        let answer = host_group_sample();
        let page = subnet_page(Language::English, &answer, "");
        let by = |id: &str| page.rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(
            by("100.101.2.3/32").kind.as_deref(),
            Some("External network")
        );
        // An external one-address network is listed without its prefix, under the name the panel gave it.
        assert_eq!(by("100.101.2.3/32").display, "100.101.2.3");
        assert_eq!(by("100.101.2.3/32").label.as_deref(), Some("nas"));
        assert_eq!(by("10.151.0.0/16").kind.as_deref(), Some("Summary"));
        assert_eq!(by("192.168.50.0/24").kind, None);
        assert_eq!(by("192.168.50.0/24").latency, "30");
        assert_eq!(by("192.168.50.0/24").latency_tone, Tone::Good);
        assert_eq!(by("192.168.50.0/24").region, "Europe");
    }

    #[test]
    fn a_refused_range_has_no_latency_and_comes_last() {
        let answer = answers_of(Subnets::COMMAND)
            .into_iter()
            .find(|answer| answer.to_string().contains("refused"))
            .unwrap();
        let page = subnet_page(Language::English, &answer, "");
        let refused = page.rows.last().unwrap();
        assert!(refused.refused);
        assert_eq!(refused.latency, UNKNOWN);
        assert_eq!(refused.latency_tone, Tone::Neutral);
        assert_eq!(refused.marks, vec!["Refused".to_owned()]);
        assert_eq!(
            page.refused.as_deref(),
            Some("Public ranges refused: 1. No routes installed.")
        );
        let chinese = subnet_page(Language::Chinese, &answer, "");
        assert_eq!(
            chinese.refused.as_deref(),
            Some("已拒绝公网网段 1 个，未安装路由。")
        );
        // A range advertised by two members unfolds into both, the one in use first as the core lists them.
        let first = &page.rows[0];
        assert_eq!(first.marks, vec!["Multiple sources".to_owned()]);
        assert_eq!(first.children.len(), 2);
        assert_eq!(first.children[0].detail.as_deref(), Some("In use"));
        assert_eq!(first.children[1].detail.as_deref(), Some("Standby"));
        // One that overlaps says with what.
        let second = &page.rows[1];
        assert_eq!(
            second.marks,
            vec![
                "Overlap".to_owned(),
                "Overlaps this device's network".to_owned()
            ]
        );
        assert_eq!(
            second.children.last().map(|child| child.name.as_str()),
            Some("Overlaps 192.168.0.0/16")
        );
    }

    #[test]
    fn an_empty_list_of_subnets_says_why() {
        let none = json!({ "rows": [], "refused": 0 });
        assert_eq!(
            subnet_page(Language::English, &none, "").empty.as_deref(),
            Some("No subnets")
        );
        assert_eq!(
            subnet_page(Language::English, &none, "zzz")
                .empty
                .as_deref(),
            Some("No matching subnets")
        );
        assert_eq!(
            subnet_page(Language::Chinese, &none, "zzz")
                .empty
                .as_deref(),
            Some("无匹配的子网")
        );
        assert!(subnet_page(Language::English, &none, "").refused.is_none());
    }

    #[test]
    fn the_subnets_sort_by_a_column_and_keep_what_is_missing_last() {
        let page = subnet_page(Language::English, &host_group_sample(), "");
        let ids = |rows: Vec<&SubnetShown>| -> Vec<String> {
            rows.into_iter().map(|row| row.id.clone()).collect()
        };
        // No sort: the shared layer's order.
        assert_eq!(
            ids(page.sorted(None, false)),
            page.rows
                .iter()
                .map(|row| row.id.clone())
                .collect::<Vec<_>>()
        );
        // By address, as numbers: 10.127 comes before 10.151 and before 100.101.
        let by_subnet = ids(page.sorted(Some("subnet"), false));
        let at = |id: &str| by_subnet.iter().position(|found| found == id).unwrap();
        assert!(at("10.127.3.0/24") < at("10.151.0.0/16"));
        assert!(at("10.151.0.0/16") < at("100.101.2.3/32"));
        assert!(at("100.101.2.3/32") < at("192.168.50.0/24"));
        let reversed = ids(page.sorted(Some("subnet"), true));
        assert_eq!(
            reversed.first().map(String::as_str),
            Some("192.168.50.0/24")
        );
        // By latency: a range without one (timed out) is last in either direction.
        for descending in [false, true] {
            let rows = page.sorted(Some("latency"), descending);
            let last = rows.last().unwrap();
            assert_eq!(last.latency_ms, None, "descending {descending}");
        }
        let fastest = page.sorted(Some("latency"), false);
        assert_eq!(fastest[0].latency_ms, Some(30));
        // By type: a LAN range has none, so it is after the typed ones.
        let by_type = page.sorted(Some("type"), false);
        assert_eq!(by_type.last().unwrap().kind, None);
    }

    #[test]
    fn a_refused_range_stays_last_whatever_the_sort() {
        let answer = answers_of(Subnets::COMMAND)
            .into_iter()
            .find(|answer| answer.to_string().contains("refused"))
            .unwrap();
        let page = subnet_page(Language::English, &answer, "");
        for by in SUBNET_SORTS {
            for descending in [false, true] {
                let rows = page.sorted(Some(by), descending);
                assert!(rows.last().unwrap().refused, "{by} {descending}");
            }
        }
    }

    fn paths_page(language: Language, answer: &Value) -> PathsShown {
        paths_shown(&Words(language), &Paths::read(answer))
    }

    #[test]
    fn a_detoured_link_and_a_fallen_back_path_are_said_in_every_language() {
        let answer = answers_of(Paths::COMMAND)
            .into_iter()
            .find(|answer| answer["links"].is_array() && answer["custom"].is_array())
            .expect("a sample with links and custom paths");
        let page = paths_page(Language::English, &answer);
        assert_eq!(page.policy, "Lowest latency");
        let link = &page.links[0];
        assert_eq!(link.title, "Europe to Mainland China");
        assert_eq!(link.state, "Detoured");
        assert_eq!(link.state_tone, Tone::Warning);
        assert_eq!(link.via.as_deref(), Some("Via Asia Pacific"));
        assert_eq!(link.borders, "fra-border");
        assert_eq!(link.latency, "210");
        assert_eq!(link.latency_tone, Tone::Warning);
        assert_eq!(link.loss, "12%");
        assert!(page.links_empty.is_none());
        let path = &page.custom[0];
        assert_eq!(path.target, "192.168.20.0/24");
        assert!(path.mono);
        assert_eq!(path.detail.as_deref(), Some("Advertised by ams-gw"));
        assert_eq!(path.via, "This device → sha-host → 192.168.20.0/24");
        assert_eq!(path.state, "Fallen back");
        assert_eq!(path.state_tone, Tone::Warning);
        assert_eq!(path.problem.as_deref(), Some("sha-host unreachable"));

        let chinese = paths_page(Language::Chinese, &answer);
        assert_eq!(chinese.policy, "延迟最低");
        assert_eq!(chinese.links[0].title, "欧洲至中国大陆");
        assert_eq!(chinese.links[0].state, "已绕行");
        assert_eq!(chinese.links[0].via.as_deref(), Some("经亚太"));
        assert_eq!(
            chinese.custom[0].problem.as_deref(),
            Some("sha-host 不可达")
        );
        let traditional = paths_page(Language::TraditionalChinese, &answer);
        assert_eq!(traditional.policy, "延遲最低");
        assert_eq!(traditional.links[0].title, "歐洲至中國大陸");
    }

    #[test]
    fn a_link_that_is_missing_is_a_dash_and_a_path_through_nobody_too() {
        let answer = json!({
            "policy": "hops",
            "links": [{ "from": "eu", "to": "ap", "borders": [], "latencyMs": null, "state": "down" }],
            "custom": [{ "id": "p", "targetKind": "member", "targetLabel": "ams-gw", "via": [], "state": "active" }],
        });
        let page = paths_page(Language::English, &answer);
        assert_eq!(page.policy, "Fewest hops");
        let link = &page.links[0];
        assert_eq!(link.state, "Down");
        assert_eq!(link.state_tone, Tone::Danger);
        assert_eq!(link.via, None);
        assert_eq!(link.borders, UNKNOWN);
        assert_eq!(link.latency, UNKNOWN);
        assert_eq!(link.loss, UNKNOWN);
        let path = &page.custom[0];
        assert!(!path.mono);
        assert_eq!(path.via, "This device → ams-gw");
        assert_eq!(path.state, "Active");
        assert_eq!(path.state_tone, Tone::Good);
        assert_eq!(path.problem, None);
    }

    #[test]
    fn a_device_managed_network_lists_its_paths_without_a_way_to_change_them() {
        let managed = |flag: Option<bool>| {
            let mut answer = json!({
                "policy": "hops",
                "links": null,
                "custom": [{ "id": "p-1", "targetKind": "subnet", "target": "10.8.0.0/24", "via": [] }],
            });
            if let Some(flag) = flag {
                answer["deviceManaged"] = json!(flag);
            }
            paths_page(Language::Chinese, &answer)
        };
        let page = managed(Some(true));
        assert!(page.read_only);
        assert_eq!(
            page.managed_note.as_deref(),
            Some("此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。")
        );
        assert_eq!(page.custom.len(), 1);
        // Missing (an older engine) and `false` offer the actions.
        for page in [managed(Some(false)), managed(None)] {
            assert!(!page.read_only);
            assert_eq!(page.managed_note, None);
        }
        let answer = json!({ "policy": "latency", "deviceManaged": true });
        assert!(Paths::read(&answer).device_managed);
        // The refused change reads as the same sentence.
        assert_eq!(
            failure(&Words(Language::English), Some("managed_owner_conflict")),
            "This network is managed by device configuration. Routing policy and custom paths can be changed only in the management console."
        );
    }

    #[test]
    fn a_network_that_is_not_saved_lists_its_paths_read_only_with_its_own_note() {
        let page = |extra: Value| {
            let mut answer = json!({
                "policy": "hops",
                "links": null,
                "custom": [{ "id": "p-1", "targetKind": "subnet", "target": "10.8.0.0/24", "via": [] }],
            });
            for (name, value) in extra.as_object().unwrap() {
                answer[name] = value.clone();
            }
            paths_page(Language::Chinese, &answer)
        };
        let page_not_saved = page(json!({ "notSaved": true }));
        assert!(page_not_saved.read_only);
        assert_eq!(
            page_not_saved.managed_note.as_deref(),
            Some("此网络来自配置文件，选路策略与自定义路径需在配置文件中修改。")
        );
        // Device configuration wins when both hold; neither is editable.
        let both = page(json!({ "deviceManaged": true, "notSaved": true }));
        assert!(both.read_only);
        assert_eq!(
            both.managed_note.as_deref(),
            Some("此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。")
        );
        let editable = page(json!({ "notSaved": false }));
        assert!(!editable.read_only);
        assert_eq!(editable.managed_note, None);
        assert_eq!(read_only_note(false, false), None);
    }

    #[test]
    fn no_links_and_no_custom_paths_are_empty_sections_with_a_reason() {
        let answer = answers_of(Paths::COMMAND)
            .into_iter()
            .find(|answer| answer["links"].is_null())
            .expect("a sample without links");
        let page = paths_page(Language::English, &answer);
        assert_eq!(page.policy, "Fewest hops");
        assert!(page.links.is_empty() && page.custom.is_empty());
        assert_eq!(page.links_empty.as_deref(), Some("No cross-region links"));
        assert_eq!(page.custom_empty.as_deref(), Some("No custom paths"));
        assert_eq!(
            paths_page(Language::Chinese, &answer)
                .links_empty
                .as_deref(),
            Some("暂无跨区链路")
        );
    }

    #[test]
    fn custom_path_support_is_distinct_from_an_empty_table() {
        for answer in [json!({}), json!({"custom": null}), json!({"custom": 1})] {
            let shown = paths_page(Language::English, &answer);
            assert!(shown.custom.is_empty());
            assert!(!shown.custom_supported);
        }
        let empty = paths_page(Language::English, &json!({"custom": []}));
        assert!(empty.custom.is_empty());
        assert!(empty.custom_supported);
    }

    #[test]
    fn the_tables_of_paths_sort_with_what_is_down_or_missing_last() {
        let base = demo::status(Language::English, Some("paths"));
        let page = paths_page(
            Language::English,
            &json!({ "policy": "latency", "links": base["links"], "custom": null }),
        );
        let titles =
            |rows: Vec<&LinkShown>| rows.iter().map(|row| row.title.clone()).collect::<Vec<_>>();
        // The link that is down is last whichever way the latency goes.
        let up = titles(page.sorted_links(Some("latency"), false));
        let down = titles(page.sorted_links(Some("latency"), true));
        assert_eq!(up.len(), 2);
        assert_eq!(up, down);
        assert!(page.sorted_links(Some("loss"), false)[1].down);
        assert_eq!(page.sorted_links(None, false)[0].title, page.links[0].title);

        let custom = |via: &str, target: &str| CustomShown {
            id: target.to_owned(),
            target: target.to_owned(),
            mono: false,
            detail: None,
            via: via.to_owned(),
            state: "Active".to_owned(),
            state_tone: Tone::Good,
            problem: None,
        };
        let mut page = page;
        page.custom = vec![custom(UNKNOWN, "b"), custom("m-3", "c"), custom("m-1", "a")];
        let ids =
            |rows: Vec<&CustomShown>| rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(page.sorted_custom(Some("via"), false)), ["a", "c", "b"]);
        assert_eq!(ids(page.sorted_custom(Some("via"), true)), ["c", "a", "b"]);
        assert_eq!(
            ids(page.sorted_custom(Some("target"), true)),
            ["c", "b", "a"]
        );
    }

    #[test]
    fn a_question_that_failed_or_a_network_still_joining_is_said_not_left_blank() {
        let words = en();
        let failed = SubnetsShown::failed(words.get("mesh.error.subnets"));
        assert_eq!(
            failed.failure.as_deref(),
            Some("The subnets could not be read.")
        );
        assert!(failed.rows.is_empty() && failed.empty.is_none());
        let failed = PathsShown::failed(words.get("mesh.error.paths"));
        assert_eq!(
            failed.failure.as_deref(),
            Some("The paths could not be read.")
        );
        assert_eq!(Words(Language::Chinese).get("mesh.retry"), "重试");
    }

    #[test]
    fn the_paths_variant_of_the_demo_has_the_links_and_paths_the_view_needs() {
        let base = demo::status(Language::English, None);
        // Every demo has the two links; the variant adds the custom paths.
        assert_eq!(base["links"].as_array().map(Vec::len), Some(2));
        assert_eq!(base["paths"], Value::Null);
        let paths = demo::status(Language::English, Some("paths"));
        assert_eq!(paths["links"].as_array().map(Vec::len), Some(2));
        assert_eq!(paths["paths"].as_array().map(Vec::len), Some(2));
        // The same snapshot otherwise: the members are there.
        assert_eq!(paths["members"], base["members"]);
        assert!(demo::VARIANTS.contains(&"paths"));
    }

    fn fact<'a>(detail: &'a DetailShown, key: &str) -> &'a DetailFact {
        detail
            .sections
            .iter()
            .flat_map(|section| section.facts.iter())
            .find(|fact| fact.key == key)
            .unwrap_or_else(|| panic!("a {key} line"))
    }

    fn direct_of(object: Value) -> Direct {
        Direct::read(&json!({ "id": "m-1", "direct": object })).expect("a direct object")
    }

    #[test]
    fn a_direct_object_is_read_with_its_state_reason_failures_and_method() {
        assert_eq!(
            direct_of(
                json!({"state": "backoff", "reason": "punch_failed", "failures": 3, "method": null})
            ),
            Direct {
                state: "backoff".into(),
                reason: Some("punch_failed".into()),
                failures: 3,
                method: None,
            }
        );
        assert_eq!(
            direct_of(
                json!({"state": "connected", "reason": null, "failures": 0, "method": "punch"})
            )
            .method,
            Some("punch".into())
        );
        // A failure count that is missing or below zero reads as none.
        assert_eq!(direct_of(json!({"state": "trying"})).failures, 0);
        assert_eq!(
            direct_of(json!({"state": "backoff", "failures": -4})).failures,
            0
        );
    }

    #[test]
    fn nothing_is_shown_when_the_kernel_does_not_say_or_says_something_unknown() {
        let words = Words(Language::English);
        // An older kernel: no `direct` at all.
        let older = json!({"id": "m-1", "name": "a", "connection": "relay"});
        assert_eq!(Direct::read(&older), None);
        assert!(direct_facts(&words, &older).is_empty());
        // Not an object, no state, or a state of a later version: no line, and no error.
        for direct in [
            json!(null),
            json!(3),
            json!("x"),
            json!({}),
            json!({"state": ""}),
            json!({"state": "paused"}),
        ] {
            assert!(
                direct_facts(&words, &json!({"id": "m-1", "direct": direct})).is_empty(),
                "{direct}"
            );
        }
    }

    #[test]
    fn every_state_has_a_sentence_in_every_language() {
        let direct = |state: &str, method: Option<&str>, failures: i64| Direct {
            state: state.into(),
            reason: None,
            failures,
            method: method.map(str::to_owned),
        };
        for language in Language::ALL {
            let words = Words(language);
            let said = |direct: &Direct, id: &str| {
                assert_eq!(direct.state_text(&words), Some(words.get(id)), "{id}");
            };
            said(&direct("connected", None, 0), "mesh.direct.connected");
            said(
                &direct("connected", Some("other"), 0),
                "mesh.direct.connected",
            );
            said(
                &direct("connected", Some("listener"), 0),
                "mesh.direct.connected_listener",
            );
            said(
                &direct("connected", Some("punch"), 0),
                "mesh.direct.connected_punch",
            );
            said(&direct("trying", None, 0), "mesh.direct.trying");
            said(&direct("disabled", None, 0), "mesh.direct.disabled");
            said(
                &direct("not_attempted", None, 0),
                "mesh.direct.not_attempted",
            );
            said(&direct("backoff", None, 0), "mesh.direct.backoff_wait");
            assert_eq!(
                direct("backoff", None, 3).state_text(&words),
                Some(words.fmt("mesh.direct.backoff", &["3"]))
            );
        }
        let english = Words(Language::English);
        assert_eq!(
            direct("backoff", None, 3).state_text(&english).as_deref(),
            Some("Waiting to retry (failure 3)")
        );
        assert_eq!(
            direct("backoff", None, 3)
                .state_text(&Words(Language::Chinese))
                .as_deref(),
            Some("等待重试（第 3 次失败）")
        );
        assert_eq!(
            direct("backoff", None, 3)
                .state_text(&Words(Language::TraditionalChinese))
                .as_deref(),
            Some("等待重試（第 3 次失敗）")
        );
        assert_eq!(direct("paused", None, 0).state_text(&english), None);
    }

    #[test]
    fn the_reasons_are_said_only_where_they_explain_why_there_is_no_direct_link() {
        let english = Words(Language::English);
        let with = |state: &str, reason: &str| Direct {
            state: state.into(),
            reason: Some(reason.into()),
            failures: 1,
            method: None,
        };
        for language in Language::ALL {
            let words = Words(language);
            for (state, reason) in [
                ("disabled", "peer_disable_p2p"),
                ("disabled", "symmetric_nat"),
                ("backoff", "punch_failed"),
                ("backoff", "no_candidates"),
                ("backoff", "nat_unknown"),
                ("not_attempted", "on_demand_idle"),
            ] {
                assert_eq!(
                    with(state, reason).reason_text(&words),
                    Some(words.get(&format!("mesh.direct.reason.{reason}")))
                );
            }
        }
        assert_eq!(
            with("disabled", "peer_disable_p2p")
                .reason_text(&english)
                .as_deref(),
            Some("The member does not accept direct connections")
        );
        assert_eq!(
            with("disabled", "symmetric_nat")
                .reason_text(&Words(Language::Chinese))
                .as_deref(),
            Some("双方都在对称 NAT 后")
        );
        // A reason without a sentence, and a reason on a state that has nothing to explain, are left out.
        assert_eq!(
            with("backoff", "all_candidates_failed").reason_text(&english),
            None
        );
        assert_eq!(
            with("connected", "punch_failed").reason_text(&english),
            None
        );
        assert_eq!(with("trying", "no_candidates").reason_text(&english), None);
    }

    #[test]
    fn the_pane_of_a_member_gets_the_direct_line_and_its_reason() {
        let words = Words(Language::English);
        let waiting = direct_facts(
            &words,
            &json!({"direct": {"state": "backoff", "reason": "punch_failed", "failures": 2, "method": null}}),
        );
        let keys: Vec<&str> = waiting.iter().map(|fact| fact.key).collect();
        assert_eq!(keys, ["direct", "direct_reason"]);
        assert_eq!(waiting[0].label, "Direct connection");
        assert_eq!(
            waiting[0].value.as_deref(),
            Some("Waiting to retry (failure 2)")
        );
        assert_eq!(waiting[1].label, "Reason");
        assert_eq!(waiting[1].value.as_deref(), Some("Hole punching failed"));
        let connected = direct_facts(
            &words,
            &json!({"direct": {"state": "connected", "method": "listener"}}),
        );
        assert_eq!(connected.len(), 1);
        assert_eq!(
            connected[0].value.as_deref(),
            Some("Connected directly (listening port)")
        );
    }

    #[test]
    fn the_demo_pane_of_a_relayed_member_says_why_it_is_not_direct() {
        let snapshot = demo::status(Language::English, None);
        let status = Status::read(&snapshot);
        let members = Members::read(&json!({
            "groupBy": "none",
            "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
                "id": "m-2", "name": "ams-gw", "role": "gateway", "state": "online",
                "connection": "relay", "hops": 1, "transport": "udp", "latencyMs": 24, "tone": "fast",
            }] }],
        }));
        let row = members.groups[0].rows[0].clone();
        let detail = detail_for_member(&Words(Language::English), &row, &status);
        let path = detail
            .sections
            .iter()
            .find(|section| section.key == "path")
            .expect("the path section");
        let keys: Vec<&str> = path.facts.iter().map(|fact| fact.key).collect();
        assert_eq!(
            keys,
            [
                "connection",
                "path_state",
                "direct",
                "direct_reason",
                "latency"
            ]
        );
        assert_eq!(
            fact(&detail, "direct").value.as_deref(),
            Some("Waiting to retry (failure 2)")
        );
    }

    #[test]
    fn the_nat_type_is_named_and_an_unknown_one_is_left_out() {
        for language in Language::ALL {
            let words = Words(language);
            for kind in ["open", "cone", "symmetric", "unknown"] {
                assert_eq!(
                    nat_text(&words, Some(kind)),
                    Some(words.get(&format!("mesh.nat.{kind}")))
                );
            }
        }
        assert_eq!(
            nat_text(&Words(Language::English), Some("open")).as_deref(),
            Some("Public")
        );
        assert_eq!(
            nat_text(&Words(Language::Chinese), Some("cone")).as_deref(),
            Some("锥形")
        );
        assert_eq!(nat_text(&Words(Language::English), Some("double")), None);
        assert_eq!(nat_text(&Words(Language::English), None), None);
    }

    #[test]
    fn a_members_detail_has_state_domain_address_role_region_and_path() {
        let snapshot = demo::status(Language::English, None);
        let status = Status::read(&snapshot);
        let members = Members::read(&json!({
            "groupBy": "none",
            "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
                "id": "m-2", "name": "ams-gw", "role": "gateway", "state": "online",
                "address": "10.144.144.2/24", "domain": "ams-gw.eu.mesh.internal",
                "connection": "relay", "hops": 1, "transport": "udp", "latencyMs": 24, "tone": "fast",
                "children": [{ "kind": "subnet", "name": "192.168.20.0/24" }],
                "marks": ["unmanaged"],
            }] }],
        }));
        let row = members.groups[0].rows[0].clone();
        let detail = detail_for_member(&Words(Language::English), &row, &status);
        assert_eq!(detail.key, "member:m-2");
        assert_eq!(detail.heading, "Member details");
        assert_eq!(detail.title, "ams-gw");
        let state = fact(&detail, "state");
        assert_eq!(state.value.as_deref(), Some("Online"));
        assert_eq!(state.dot, Some(Tone::Good));
        // The domain and the address are what the page copies, in the address font.
        let domain = fact(&detail, "domain");
        assert_eq!(domain.value.as_deref(), Some("ams-gw.eu.mesh.internal"));
        assert!(domain.mono && domain.stacked());
        assert_eq!(domain.copy.as_deref(), Some("Copy internal domain name"));
        let address = fact(&detail, "address");
        assert_eq!(address.value.as_deref(), Some("10.144.144.2/24"));
        assert_eq!(address.copy.as_deref(), Some("Copy virtual address"));
        assert_eq!(fact(&detail, "role").value.as_deref(), Some("Gateway"));
        // The region is the snapshot's, and another member's has no reason, only the name.
        assert_eq!(fact(&detail, "region").value.as_deref(), Some("Europe"));
        assert_eq!(fact(&detail, "mark").label, "Address unmanaged");
        assert!(fact(&detail, "mark").mark);
        // The current path: the connection, how it was chosen, the latency with its dot.
        assert_eq!(
            fact(&detail, "connection").value.as_deref(),
            Some("Relayed (hops: 1)")
        );
        assert_eq!(
            fact(&detail, "path_state").value.as_deref(),
            Some("Automatic")
        );
        let latency = fact(&detail, "latency");
        assert_eq!(latency.value.as_deref(), Some("24"));
        assert_eq!(latency.dot, Some(Tone::Good));
        // The hops, each with its region, and what the gateway advertises.
        let listed: Vec<(&str, Option<&str>)> = detail
            .sections
            .iter()
            .filter(|section| section.key == "hops")
            .flat_map(|section| section.facts.iter())
            .map(|fact| (fact.label.as_str(), fact.value.as_deref()))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("Via", Some("fra-border · Europe")),
                ("Via", Some("ams-gw · Europe"))
            ]
        );
        let subnets = detail
            .sections
            .iter()
            .find(|section| section.key == "subnets")
            .expect("the advertised subnets");
        assert_eq!(subnets.title.as_deref(), Some("Advertised subnets"));
        assert_eq!(subnets.facts[0].label, "192.168.20.0/24");
        assert!(subnets.facts[0].mono);
    }

    #[test]
    fn this_devices_detail_says_why_it_is_in_its_region_and_has_no_path() {
        let status = Status::read(&demo::status(Language::English, None));
        let members = Members::read(&json!({
            "groupBy": "none",
            "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
                "id": "m-self", "name": "par-pc", "self": true, "role": "server", "state": "online",
                "address": "10.144.144.5/24", "domain": "par-pc.eu.mesh.internal",
                "connection": "self", "hops": 0,
            }] }],
        }));
        let row = members.groups[0].rows[0].clone();
        let detail = detail_for_member(&Words(Language::English), &row, &status);
        assert_eq!(
            fact(&detail, "region").value.as_deref(),
            Some("Europe · Lowest latency to fra-border")
        );
        assert!(fact(&detail, "region").stacked());
        assert!(detail
            .sections
            .iter()
            .all(|section| section.key == "identity"));
        let chinese = detail_for_member(&Words(Language::Chinese), &row, &status);
        assert_eq!(fact(&chinese, "state").value.as_deref(), Some("在线"));
        assert_eq!(
            fact(&chinese, "region").value.as_deref(),
            Some("欧洲 · 到 fra-border 延迟最低")
        );
        assert_eq!(chinese.heading, "成员详情");
    }

    #[test]
    fn a_host_s_detail_lists_its_virtual_machines_and_an_unreachable_member_is_offline() {
        let status = Status::read(&demo::status(Language::English, None));
        let members = Members::read(&json!({
            "groupBy": "none",
            "groups": [{ "key": null, "count": 1, "open": true, "rows": [{
                "id": "m-3", "name": "lon-host", "role": "host", "state": "unreachable",
                "address": "10.144.144.3/24", "connection": "unreachable", "hops": 0,
                "children": [
                    { "kind": "vm", "name": "build-1", "domain": "build-1.eu.mesh.internal", "address": "10.127.3.2" },
                    { "kind": "vm", "name": "db-1", "address": "10.127.3.3" },
                ],
            }] }],
        }));
        let row = members.groups[0].rows[0].clone();
        let detail = detail_for_member(&Words(Language::English), &row, &status);
        assert_eq!(fact(&detail, "state").value.as_deref(), Some("Unreachable"));
        assert_eq!(fact(&detail, "state").dot, Some(Tone::Danger));
        // A member without a domain has no such line, rather than a made-up one.
        assert!(detail
            .sections
            .iter()
            .flat_map(|section| section.facts.iter())
            .all(|fact| fact.key != "domain"));
        let vms = detail
            .sections
            .iter()
            .find(|section| section.key == "vms")
            .expect("the virtual machines");
        assert_eq!(vms.title.as_deref(), Some("Virtual machines"));
        assert_eq!(
            vms.facts[0].value.as_deref(),
            Some("build-1.eu.mesh.internal")
        );
        // Without a domain the address stands in.
        assert_eq!(vms.facts[1].value.as_deref(), Some("10.127.3.3"));
        assert_eq!(fact(&detail, "latency").value.as_deref(), Some("Timed out"));
        assert_eq!(fact(&detail, "latency").dot, None);
    }

    #[test]
    fn a_hop_into_another_region_is_the_cross_region_link() {
        let mut snapshot = demo::status(Language::English, None);
        // The snapshot's second member is ams-gw; its path now goes on to lon-host, which is in another region.
        snapshot["members"][2]["region"] = json!("ap");
        snapshot["members"][1]["path"] = json!(["m-1", "m-3"]);
        let element = snapshot["members"][1].clone();
        let found = hops(&Words(Language::English), &snapshot, Some(&element));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].label, "Via");
        assert_eq!(found[0].value.as_deref(), Some("fra-border · Europe"));
        assert_eq!(found[1].label, "Via");
        assert_eq!(
            found[1].value.as_deref(),
            Some("lon-host · Asia Pacific · Cross-region link")
        );
        let chinese = hops(&Words(Language::Chinese), &snapshot, Some(&element));
        assert_eq!(chinese[1].label, "经过");
        assert_eq!(
            chinese[1].value.as_deref(),
            Some("lon-host · 亚太 · 跨区链路")
        );
        // What the snapshot does not know is not made up: a member it has no record of is shown by its id.
        let unknown = json!({ "path": ["m-404"] });
        let lone = hops(&Words(Language::English), &snapshot, Some(&unknown));
        assert_eq!(lone[0].value.as_deref(), Some("m-404"));
    }

    #[test]
    fn how_a_path_was_chosen_is_a_word() {
        let words = en();
        assert_eq!(path_state(&words, None), "Automatic");
        assert_eq!(path_state(&words, Some("auto")), "Automatic");
        assert_eq!(path_state(&words, Some("custom")), "Custom");
        assert_eq!(path_state(&words, Some("active")), "Custom");
        assert_eq!(path_state(&words, Some("fallback")), "Fallen back");
        assert_eq!(path_state(&words, Some("first_hop_only")), "First hop only");
        assert_eq!(path_state(&zh(), Some("custom")), "自定义");
    }

    #[test]
    fn a_subnet_s_detail_has_its_type_advertisers_and_machines() {
        let answer = host_group_sample();
        let read = Subnets::read(&answer);
        let row = read
            .rows
            .iter()
            .find(|row| row.cidr == "10.127.3.0/24")
            .unwrap();
        let detail = detail_for_subnet(&Words(Language::English), row);
        assert_eq!(detail.key, "subnet:10.127.3.0/24");
        assert_eq!(detail.heading, "Subnet details");
        assert_eq!(detail.title, "10.127.3.0/24");
        let subnet = fact(&detail, "subnet");
        assert!(subnet.mono);
        assert_eq!(subnet.copy.as_deref(), Some("Copy subnet"));
        assert_eq!(
            fact(&detail, "type").value.as_deref(),
            Some("Host group · 2")
        );
        assert_eq!(fact(&detail, "gateway").value.as_deref(), Some("lon-host"));
        assert_eq!(fact(&detail, "backup").label, "Backup gateway configured");
        assert_eq!(fact(&detail, "latency").value.as_deref(), Some("Timed out"));
        let vms = detail
            .sections
            .iter()
            .find(|section| section.key == "vms")
            .unwrap();
        assert_eq!(vms.facts.len(), 2);

        let external = read
            .rows
            .iter()
            .find(|row| row.cidr == "100.101.2.3/32")
            .unwrap();
        let detail = detail_for_subnet(&Words(Language::Chinese), external);
        assert_eq!(detail.title, "100.101.2.3");
        assert_eq!(fact(&detail, "label").value.as_deref(), Some("nas"));
        assert_eq!(fact(&detail, "bridge").value.as_deref(), Some("pve-home"));
        assert_eq!(fact(&detail, "type").value.as_deref(), Some("外部网络"));
        assert_eq!(detail.heading, "子网详情");
    }

    #[test]
    fn every_member_and_subnet_of_the_answers_has_a_detail() {
        let sample = members_sample("par-laptop");
        let mut with = answers(&sample, 2, 3);
        with.subnets = Some(Subnets::read(&host_group_sample()));
        let page = network(Language::English, &with, &Query::default());
        let members: usize = with
            .members
            .groups
            .iter()
            .map(|group| group.rows.len())
            .sum();
        let subnets = with
            .subnets
            .as_ref()
            .map_or(0, |subnets| subnets.rows.len());
        assert!(members > 0 && subnets > 0);
        assert_eq!(page.details.len(), members + subnets);
        for group in &with.members.groups {
            for row in &group.rows {
                assert!(
                    page.details
                        .iter()
                        .any(|detail| detail.key == member_key(&row.id)),
                    "{}",
                    row.id
                );
            }
        }
        assert!(page
            .details
            .iter()
            .any(|detail| detail.key == subnet_key("10.127.3.0/24")));
        // A page that was not given the subnets or the paths has none of those views.
        assert!(page.subnets.is_some() && page.paths.is_none());
        let bare = network(
            Language::English,
            &answers(&sample, 2, 3),
            &Query::default(),
        );
        assert!(bare.subnets.is_none() && bare.paths.is_none());
    }

    #[test]
    fn a_detail_value_that_is_long_goes_under_its_label() {
        let short = DetailFact::new("role", "Role", Some("Gateway".to_owned()));
        assert!(!short.stacked());
        let long = DetailFact::new(
            "region",
            "Region",
            Some("Europe · Lowest latency to fra-border".to_owned()),
        );
        assert!(long.stacked());
        let copyable =
            DetailFact::new("domain", "Domain", Some("a.b".to_owned())).copyable("Copy".to_owned());
        assert!(copyable.stacked());
        let none = DetailFact::new("mark", "Address unmanaged", None);
        assert!(!none.stacked());
    }

    /// A round of answers for the demo network, with what the test needs changed.
    fn demo_answers(variant: Option<&str>, region: Option<crate::mesh_own::Region>) -> Answers {
        Answers {
            status: Status::read(&demo::status(Language::English, variant)),
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
            subnets: None,
            paths: None,
            region,
            failed: Failed::default(),
        }
    }

    fn demo_page(language: Language, answers: &Answers) -> Shown {
        shown(
            language,
            Link::Connected,
            true,
            Some(answers),
            false,
            &Query::default(),
            None,
        )
    }

    #[test]
    fn members_the_core_did_not_answer_are_an_error_not_old_data() {
        for language in Language::ALL {
            let mut answers = demo_answers(None, None);
            answers.failed.members = true;
            let members = demo_page(language, &answers).members.unwrap();
            let text = members.failure.expect("an error");
            assert_eq!(text, Words(language).get("mesh.error.members"));
            assert!(!text.is_empty() && !text.contains('{'));
            // Neither rows nor the sentence of an empty list stand beside it, and it is not the loading state.
            assert!(members.groups.is_empty() && members.empty.is_none() && !members.loading);
        }
        // An answered question has no error.
        let answers = demo_answers(None, None);
        assert_eq!(
            demo_page(Language::English, &answers)
                .members
                .unwrap()
                .failure,
            None
        );
        // The error does not hide the rest of the page.
        let mut failed = demo_answers(None, None);
        failed.failed.members = true;
        let page = demo_page(Language::English, &failed);
        assert!(page.header.is_some() && page.own.is_some());
    }

    #[test]
    fn the_paths_are_editable_only_when_the_engine_runs_the_command() {
        let can_edit = |region: Option<crate::mesh_own::Region>| {
            let mut answers = demo_answers(Some("paths"), region);
            answers.paths = Some(Paths::read(
                &json!({"policy": "latency", "links": [], "custom": []}),
            ));
            demo_page(Language::English, &answers)
                .paths
                .expect("the paths")
                .can_edit
        };
        // No answer about the region, or one without the flag (kernel 0.4): read-only.
        assert!(!can_edit(None));
        assert!(!can_edit(Some(crate::mesh_own::Region::read(
            &json!({"code": "eu"})
        ))));
        assert!(!can_edit(Some(crate::mesh_own::Region::read(
            &json!({"canEditPaths": false})
        ))));
        assert!(can_edit(Some(crate::mesh_own::Region::read(
            &json!({"canEditPaths": true})
        ))));
    }

    #[test]
    fn the_page_of_this_device_is_built_from_the_snapshot_and_the_region() {
        let region = crate::mesh_own::Region::read(&json!({
            "code": "eu",
            "request": {"region": "ap", "state": "pending"},
            "targets": [{"code": "ap", "latencyMs": 80}],
            "canRequest": true,
            "canWithdraw": true,
            "canSetRelay": true,
            "canSetHostMode": true,
            "canAdvertise": true,
        }));
        let answers = demo_answers(Some("pending"), Some(region));
        let page = demo_page(Language::English, &answers);
        let own = page.own.expect("the device");
        assert_eq!(own.identity.len(), 3);
        let region = own.region.expect("the region");
        assert!(region.status.is_some() && region.can_withdraw && !region.can_request);
        assert!(own.roles.is_some() && own.advertising.is_some() && !own.running.is_empty());
        // The dialogs have the network, the targets and the settings.
        let forms = page.forms.expect("the forms");
        assert_eq!(forms.network_id, "office");
        assert_eq!(forms.targets.len(), 1);
        assert_eq!(
            forms.settings.and_then(|settings| settings.dns_enabled),
            Some(true)
        );
        // The notices of the region belong to the device's page, not to the banners.
        assert!(page
            .notices
            .iter()
            .all(|notice| !notice.text.contains("Awaiting")));
    }

    #[test]
    fn a_page_without_a_network_or_a_device_has_no_page_of_this_device() {
        let none = Answers {
            status: Status::read(&json!({"available": true})),
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
        };
        let page = demo_page(Language::English, &none);
        assert!(page.own.is_none() && page.forms.is_none());
        // A network the snapshot gives no device for: the dialogs work, the page of the device is not drawn.
        let mut status = demo::status(Language::English, None);
        status.as_object_mut().unwrap().remove("self");
        let mut answers = demo_answers(None, None);
        answers.status = Status::read(&status);
        let page = demo_page(Language::English, &answers);
        assert!(page.own.is_none() && page.forms.is_some());
    }

    #[test]
    fn a_region_the_core_did_not_answer_leaves_the_region_without_actions() {
        let answers = demo_answers(None, None);
        let own = demo_page(Language::English, &answers).own.unwrap();
        let region = own.region.unwrap();
        assert!(!region.can_request && !region.can_withdraw && region.status.is_none());
        assert!(demo_page(Language::English, &answers)
            .forms
            .unwrap()
            .targets
            .is_empty());
    }
}
