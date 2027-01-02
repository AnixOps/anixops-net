//! The mesh page without GTK: what the core says, read into what the page shows.
//!
//! This mirrors `apps/windows-native/src/AnixOps.Net.Presentation/Mesh.cs` item by item. The core's answer to
//! `mesh_status` is kept whole ([`Status::raw`]) because the shared `view.mesh_*` questions take it as their
//! argument; what the members, notices and entry mean is decided by the shared layer (`client-view`), and
//! nothing is worked out here that it already works out. A field that is missing is not inferred: the element
//! that would show it is not shown. The shared layer gives ids (a notice's id, a mark's id, a latency's tone)
//! and the sentences are the catalogue's, by id.

use client_strings::Language;
use serde_json::{json, Value};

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
    /// Whether a scanned device answered; `None` for anything that was not scanned.
    pub online: Option<bool>,
    /// A device without a name: `name` is its address.
    pub unnamed: bool,
    /// `name` is one the user gave this device, not one a scan found.
    pub named: bool,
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
    /// The monitor instances (监测节点): a group of their own that no count includes; `None` when there are none.
    pub monitors: Option<Group>,
    /// The scans of the advertised subnets, when the core answered them.
    pub scan: Option<Scan>,
}

/// What the page remembers the monitor group folded or unfolded by (no region code or role has this form).
pub const MONITORS_KEY: &str = "~monitors";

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
            monitors: member(answer, "monitors")
                .filter(|monitors| monitors.is_object())
                .map(|monitors| Group {
                    key: Some(MONITORS_KEY.to_owned()),
                    count: int(monitors, "count").unwrap_or(0),
                    open: member(monitors, "open") == Some(&Value::Bool(true)),
                    worst: None,
                    link: None,
                    summary: None,
                    rows: list(monitors, "rows").iter().map(read_row).collect(),
                }),
            scan: None,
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
                online: member(child, "online").and_then(Value::as_bool),
                unnamed: member(child, "unnamed") == Some(&Value::Bool(true)),
                named: member(child, "named") == Some(&Value::Bool(true)),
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildShown {
    /// `vm`, `subnet` or `device`: picks the picture.
    pub kind: String,
    pub name: String,
    pub detail: Option<String>,
    pub matched: bool,
    /// The address of a device: what 命名 names.
    pub address: Option<String>,
    pub unnamed: bool,
    /// The name is the user's: what 命名 starts from.
    pub named: bool,
    /// 扫描子网 on a member's subnet.
    pub scan: Option<ScanShown>,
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
    /// The group 「监测节点」, drawn after the others and counted nowhere; `None` when there is none.
    pub monitors: Option<GroupShown>,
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
            monitors: None,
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
    /// 「网络设置」 of a device that waits for the range of its automatic address: the editor of the network, where
    /// the range is written (`view.address_acquiring`).
    Range,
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
            Self::NetworkSettings | Self::Range => "mesh.action.network_settings",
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
    // A device with no virtual address yet says why, and where the range is set when that is what is missing.
    if !offline {
        notices.extend(acquiring::notice(&words, &status.raw));
    }
    if let Some(code) = status.raw["network"]["editRefusal"].as_str() {
        notices.push(NoticeShown {
            key: "mesh.editRefusal".to_owned(),
            text: failure(&words, Some(code)),
            detail: None,
            action: None,
        });
    }
    // A paused local proxy run has its own notice; the generic offline one would repeat it.
    let paused = answers
        .notices
        .iter()
        .any(|notice| notice.id == "mesh.notice.paused_local_proxy");
    if offline && !paused {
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
                bidirectional::apply(&words, &mut shown, &status.raw);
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
        )
        .map(|mut own| {
            own.waypoint = crate::mesh_own::waypoint_shown(&words, &status.raw);
            own
        }),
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
    let mut groups: Vec<GroupShown> = members
        .groups
        .iter()
        .map(|group| group_shown(words, &members.group_by, group))
        .collect();
    // The monitor instances stand in a group of their own after the others, folded unless a search or filter found one.
    let mut monitors = members.monitors.as_ref().map(|group| GroupShown {
        key: MONITORS_KEY.to_owned(),
        title: Some(words.get("mesh.monitors")),
        count: Some(words.fmt("mesh.count", &[&group.count.to_string()])),
        detail: None,
        open: group.open,
        summary: None,
        rows: group.rows.iter().map(|row| row_shown(words, row)).collect(),
    });
    if let Some(scan) = &members.scan {
        for group in groups.iter_mut().chain(monitors.iter_mut()) {
            scan.apply(words, &mut group.rows);
        }
    }
    let empty = (groups.is_empty() && monitors.is_none()).then(|| {
        words.get(if query.narrowed() {
            "mesh.members.no_match"
        } else {
            "mesh.members.empty"
        })
    });
    MembersShown {
        groups,
        monitors,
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
            detail: scan::child_detail(words, child),
            matched: child.matched,
            address: child.address.clone().filter(|_| child.kind == "device"),
            unnamed: child.unnamed,
            named: child.named,
            scan: None,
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

mod acquiring;
pub mod bidirectional;
mod detail;
pub mod managed;
mod paths;
mod scan;
mod subnets;
mod words;

pub use self::detail::*;
pub use self::paths::*;
pub use self::scan::{Scan, ScanShown};
pub use self::subnets::*;
pub use self::words::*;

// ---------------------------------------------------------------------------------------------------------------
// The demo network.

/// The made-up network of the demo mode (`--demo-mesh`): the snapshot of the Apple clients' demo, which is the
/// same file the Windows window builds in (`mesh-demo.json`), and the variants in which the region change request is
/// waiting or was refused. It replaces the core's answer to `mesh_status` only; the shared `view.mesh_*` questions
/// are still answered by the service.
pub mod demo;
mod edit;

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
mod path_state_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod paused_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_paused_local_proxy_shows_its_own_notice_and_not_the_offline_one() {
        let answers = Answers {
            status: Status::read(&demo::status(Language::English, Some("offline"))),
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: vec![Notice {
                id: "mesh.notice.paused_local_proxy".into(),
                key: "failure:paused_local_proxy".into(),
                values: Vec::new(),
                action: None,
                notify: false,
            }],
            subnets: None,
            paths: None,
            region: None,
            failed: Failed::default(),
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
        assert_eq!(page.notices.len(), 1);
        assert_eq!(page.notices[0].key, "failure:paused_local_proxy");
        assert!(!page.members.unwrap().loading);
    }
}
