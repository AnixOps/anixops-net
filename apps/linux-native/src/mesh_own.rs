//! What changes the mesh network, without GTK: the page of this device (identity, region, roles, advertised subnets,
//! how it runs), the network's settings, the form of 添加网络, the editing of custom paths, and the commands all of
//! these send.
//!
//! This mirrors `MeshOwn.cs`, `MeshControl.cs`, `MeshForms.cs` and `MeshPathEditing.cs` of the Windows window
//! (`AnixOps.Net.Presentation`), item by item. A field the status snapshot does not have is not inferred: the part of
//! the page that would show it is not drawn. Only the arguments of a command are made here; the page sends them (and
//! sends nothing in demo mode). The sentences are the catalogue's, by id.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

pub use client_view::mesh_form::{read_peer, Peer};
use serde_json::{json, Map, Value};

use crate::mesh::{
    self, int, list, member, region_line, region_name, text, texts, Status, SubnetRow, Tone, Words,
    ARROW,
};

#[cfg(test)]
mod tests;
mod waypoint;

pub use self::waypoint::{
    grants_visible, grants_with, new_grant, waypoint_setting, waypoint_shown, GrantShown,
    VerifiedMember, WaypointShown, GRANTS_FOLDED,
};

// ---------------------------------------------------------------------------------------------------------------
// What the core says.

/// A region change request as the shared layer reports it (`view.mesh_region`, `request`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionChange {
    /// The region asked for (a code).
    pub region: String,
    /// `pending` or `rejected`.
    pub state: String,
    /// What the administrator wrote when it was refused.
    pub reject_reason: Option<String>,
}

/// The move the core found worth asking for (`view.mesh_region`, `suggestion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionSuggestion {
    /// The region that is closer (a code).
    pub region: String,
}

/// A region a change can be asked for, with the median latency of the link to it where one was measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionTarget {
    pub code: String,
    pub latency_ms: Option<i64>,
}

/// The region of this device (`view.mesh_region`): the request that waits or was refused, the suggestion, the
/// targets, and whether a request can be made or withdrawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub code: Option<String>,
    pub request: Option<RegionChange>,
    pub suggestion: Option<RegionSuggestion>,
    pub targets: Vec<RegionTarget>,
    pub can_request: bool,
    pub can_withdraw: bool,
    /// The engine lists the commands behind these (`capabilities.mesh_commands`); without them the page shows
    /// the paths read-only and leaves out the relay, host mode and advertise controls.
    pub can_edit_paths: bool,
    pub can_set_policy: bool,
    pub can_set_relay: bool,
    pub can_set_host_mode: bool,
    pub can_advertise: bool,
}

impl Region {
    /// The shared question for a status and its live capability reply.
    pub const COMMAND: &'static str = "view.mesh_region";

    /// The question: the status, the engine's capability reply, and that this window is a desktop one, which is
    /// what decides whether the relay switch is offered (`mesh_relay` of the shared layer).
    pub fn args(status: &Value, capabilities: &Value) -> Value {
        json!({ "status": status, "capabilities": capabilities, "platform": "desktop" })
    }

    /// Reads the answer.
    pub fn read(answer: &Value) -> Self {
        let request = member(answer, "request")
            .filter(|found| found.is_object())
            .map(|found| RegionChange {
                region: text(found, "region").unwrap_or_default(),
                state: text(found, "state").unwrap_or_default(),
                reject_reason: text(found, "rejectReason"),
            });
        let suggestion = member(answer, "suggestion")
            .filter(|found| found.is_object())
            .map(|found| RegionSuggestion {
                region: text(found, "region").unwrap_or_default(),
            });
        let targets = list(answer, "targets")
            .iter()
            .map(|target| RegionTarget {
                code: text(target, "code").unwrap_or_default(),
                latency_ms: int(target, "latencyMs"),
            })
            .filter(|target| !target.code.is_empty())
            .collect();
        Self {
            code: text(answer, "code"),
            request,
            suggestion,
            targets,
            can_request: member(answer, "canRequest") == Some(&Value::Bool(true)),
            can_withdraw: member(answer, "canWithdraw") == Some(&Value::Bool(true)),
            can_edit_paths: member(answer, "canEditPaths") == Some(&Value::Bool(true)),
            can_set_policy: member(answer, "canSetPolicy") == Some(&Value::Bool(true)),
            can_set_relay: member(answer, "canSetRelay") == Some(&Value::Bool(true)),
            can_set_host_mode: member(answer, "canSetHostMode") == Some(&Value::Bool(true)),
            can_advertise: member(answer, "canAdvertise") == Some(&Value::Bool(true)),
        }
    }
}

/// A local network found on this device that could be advertised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuggestedSubnet {
    pub cidr: String,
    pub interface: Option<String>,
    pub public: bool,
}

/// A port this device listens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listen {
    pub transport: String,
    pub port: i64,
}

/// The links between the borders of the regions, for a device that is a border member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backbone {
    pub state: String,
    pub links_up: Option<i64>,
    pub links_total: Option<i64>,
}

/// What the status snapshot says of this device (`self`): the roles, the subnets it advertises and the ones it
/// could, and how it runs. A field the snapshot does not have is `None` and its part of the page is not drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub name: Option<String>,
    pub domain: Option<String>,
    pub address: Option<String>,
    pub region: Option<String>,
    pub region_state: Option<String>,
    pub region_border: Option<String>,
    pub relay: Option<bool>,
    pub host_mode: Option<bool>,
    pub advertised: Option<Vec<String>>,
    pub suggested: Option<Vec<SuggestedSubnet>>,
    pub listen: Vec<Listen>,
    pub ip_forwarding: Option<String>,
    pub backbone: Option<Backbone>,
    /// `self.nat.type` (kernel 0.5 and later): `open`, `cone`, `symmetric` or `unknown`.
    pub nat_type: Option<String>,
}

fn flag(value: &Value, name: &str) -> Option<bool> {
    member(value, name).and_then(Value::as_bool)
}

impl Own {
    /// Reads `self` of a snapshot, or `None` when it has none.
    pub fn read(status: &Value) -> Option<Self> {
        let own = member(status, "self").filter(|own| own.is_object())?;
        // The core may give an advertised entry as a string or as `{ cidr }`.
        let advertised = member(own, "advertised")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| match entry {
                        Value::String(cidr) => Some(cidr.clone()),
                        other => text(other, "cidr"),
                    })
                    .filter(|cidr| !cidr.is_empty())
                    .collect::<Vec<_>>()
            });
        let suggested = member(own, "suggestedSubnets")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        Some(SuggestedSubnet {
                            cidr: text(entry, "cidr")?,
                            interface: text(entry, "interface"),
                            public: flag(entry, "public") == Some(true),
                        })
                    })
                    .collect::<Vec<_>>()
            });
        let listen = list(own, "listen")
            .iter()
            .filter_map(|entry| {
                Some(Listen {
                    transport: text(entry, "transport")?,
                    port: int(entry, "port")?,
                })
            })
            .collect();
        let backbone = member(own, "backbone")
            .filter(|found| found.is_object())
            .map(|found| Backbone {
                state: text(found, "state").unwrap_or_default(),
                links_up: int(found, "linksUp"),
                links_total: int(found, "linksTotal"),
            });
        Some(Self {
            name: text(own, "name"),
            domain: text(own, "domain"),
            address: text(own, "address"),
            region: text(own, "region"),
            region_state: text(own, "regionState"),
            region_border: member(own, "regionBasis").and_then(|basis| text(basis, "border")),
            relay: flag(own, "relay"),
            host_mode: flag(own, "hostMode"),
            advertised,
            suggested,
            listen,
            ip_forwarding: text(own, "ipForwarding"),
            backbone,
            nat_type: member(own, "nat").and_then(|nat| text(nat, "type")),
        })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// What is drawn.

/// A line of a key and a value on the page of this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnLine {
    /// Names the line for the page (`name`, `domain`, `address`, `listen`, `nat`, `forwarding`, `backbone`).
    pub key: &'static str,
    pub label: String,
    pub value: String,
    /// The value is an address or a domain: the address font.
    pub mono: bool,
    /// The name of the button that copies the value, or `None` when the value is not copied.
    pub copy: Option<String>,
}

/// What stands under the region row: the pending request, the refused one, or the suggested move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionStatus {
    /// The dot in front: information while waiting, a warning when refused.
    pub tone: Tone,
    pub text: String,
    /// "Reason: …" on a line of its own, or `None`.
    pub reason: Option<String>,
}

/// The region part of the page of this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionShown {
    /// "Europe · Lowest latency to fra-border".
    pub current: String,
    /// The request or the suggestion, or `None`.
    pub status: Option<RegionStatus>,
    /// The button that asks for a change shows.
    pub can_request: bool,
    /// The button that withdraws the request shows.
    pub can_withdraw: bool,
    /// The region the request dialog opens on (the suggested one, else the one asked for before).
    pub preselected: Option<String>,
}

/// What the button of an advertised row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advertise {
    /// Advertise a suggested range.
    Start,
    /// Stop advertising a range that is advertised.
    Stop,
}

/// A subnet this device advertises, or one it could.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvertisedShown {
    pub cidr: String,
    /// "Suggested · en0", or the note that a public range cannot be advertised; `None` for one that is advertised.
    pub hint: Option<String>,
    /// `None` for a range that cannot be advertised.
    pub action: Option<Advertise>,
}

/// The roles part: a switch for each role the snapshot has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RolesShown {
    pub relay: Option<bool>,
    pub host_mode: Option<bool>,
}

/// The page of this device as it is drawn. A part the snapshot has no field for is `None` or empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnShown {
    /// Name, internal domain name and virtual address, in that order, each only when there is one.
    pub identity: Vec<OwnLine>,
    pub region: Option<RegionShown>,
    pub roles: Option<RolesShown>,
    /// The advertised ranges, then the suggestions; `None` when the snapshot has neither field.
    pub advertising: Option<Vec<AdvertisedShown>>,
    /// "No advertised subnets" while the list is empty.
    pub advertising_empty: Option<String>,
    /// The listening ports, the system's IP forwarding and the backbone.
    pub running: Vec<OwnLine>,
    /// The setting 「作为双向途经点」; `None` where it is not offered (the window adds it from the snapshot).
    pub waypoint: Option<WaypointShown>,
}

/// The system's IP forwarding in words, or `None` for a state that is not known.
pub fn ip_forwarding(words: &Words, state: Option<&str>) -> Option<String> {
    match state {
        Some(state @ ("on" | "off" | "not_needed")) => {
            Some(words.get(&format!("mesh.forwarding.{state}")))
        }
        _ => None,
    }
}

/// The backbone of a border member: "1/2 links up · Partly down", the state alone when the core gives no counts.
pub fn backbone_text(words: &Words, backbone: &Backbone) -> String {
    let state = match backbone.state.as_str() {
        state @ ("ok" | "partial" | "down") => words.get(&format!("mesh.backbone.{state}")),
        _ => words.get("mesh.backbone.unavailable"),
    };
    match (backbone.links_up, backbone.links_total) {
        (Some(up), Some(total)) => format!(
            "{} · {state}",
            words.fmt(
                "mesh.backbone.links",
                &[&up.to_string(), &total.to_string()]
            )
        ),
        _ => state,
    }
}

/// Works out the page of this device; `None` while the snapshot has no `self`. `region` is the shared layer's
/// answer about the device's region (`None` when it was not asked); `own_domain` is the domain the member list
/// knows when the snapshot does not say it.
pub fn own_shown(
    words: &Words,
    own: Option<&Own>,
    region: Option<&Region>,
    own_domain: Option<&str>,
) -> Option<OwnShown> {
    let own = own?;
    let mut identity = Vec::new();
    if let Some(name) = &own.name {
        identity.push(OwnLine {
            key: "name",
            label: words.get("mesh.name"),
            value: name.clone(),
            mono: false,
            copy: None,
        });
    }
    if let Some(domain) = own.domain.as_deref().or(own_domain) {
        identity.push(OwnLine {
            key: "domain",
            label: words.get("mesh.domain"),
            value: domain.to_owned(),
            mono: true,
            copy: Some(words.get("mesh.domain.copy")),
        });
    }
    if let Some(address) = &own.address {
        identity.push(OwnLine {
            key: "address",
            label: words.get("mesh.address"),
            value: address.clone(),
            mono: true,
            copy: Some(words.get("mesh.address.copy")),
        });
    }

    let region_shown = own.region.as_deref().map(|code| {
        let request = region.and_then(|region| region.request.as_ref());
        let status = match request {
            Some(request) if request.state == "pending" => Some(RegionStatus {
                tone: Tone::Info,
                text: words.fmt(
                    "mesh.region.pending_request",
                    &[&region_name(words, Some(request.region.as_str()))],
                ),
                reason: None,
            }),
            Some(request) if request.state == "rejected" => Some(RegionStatus {
                tone: Tone::Warning,
                text: words.get("mesh.notice.region_rejected"),
                reason: request
                    .reject_reason
                    .as_deref()
                    .map(|reason| words.fmt("mesh.region.reason", &[reason])),
            }),
            _ => region
                .and_then(|region| region.suggestion.as_ref())
                .map(|suggestion| RegionStatus {
                    tone: Tone::Info,
                    text: words.fmt(
                        "mesh.notice.region_suggestion",
                        &[&region_name(words, Some(suggestion.region.as_str()))],
                    ),
                    reason: None,
                }),
        };
        RegionShown {
            current: region_line(
                words,
                code,
                own.region_state.as_deref(),
                own.region_border.as_deref(),
            ),
            status,
            can_request: region.is_some_and(|region| region.can_request)
                && !request.is_some_and(|request| request.state == "pending"),
            // Only a request that waits is withdrawn; a refused one is answered with a new request.
            can_withdraw: region.is_some_and(|region| region.can_withdraw)
                && request.is_some_and(|request| request.state == "pending"),
            preselected: region
                .and_then(|region| region.suggestion.as_ref())
                .map(|suggestion| suggestion.region.clone())
                .or_else(|| request.map(|request| request.region.clone())),
        }
    });

    // A switch is drawn only when the engine lists its command; without the list (kernel 0.4) there is none.
    let relay = own
        .relay
        .filter(|_| region.is_some_and(|region| region.can_set_relay));
    let host_mode = own
        .host_mode
        .filter(|_| region.is_some_and(|region| region.can_set_host_mode));
    let roles = (relay.is_some() || host_mode.is_some()).then_some(RolesShown { relay, host_mode });
    let can_advertise = region.is_some_and(|region| region.can_advertise);

    let (advertising, advertising_empty) = if own.advertised.is_some() || own.suggested.is_some() {
        let advertised: &[String] = own.advertised.as_deref().unwrap_or(&[]);
        let mut rows: Vec<AdvertisedShown> = advertised
            .iter()
            .map(|cidr| AdvertisedShown {
                cidr: cidr.clone(),
                hint: None,
                action: can_advertise.then_some(Advertise::Stop),
            })
            .collect();
        // Suggestions are there to be advertised: without the command they are left out.
        for found in own
            .suggested
            .iter()
            .flatten()
            .filter(|item| can_advertise && !advertised.contains(&item.cidr))
        {
            let hint = if found.public {
                words.get("mesh.advertise.public")
            } else if let Some(interface) = &found.interface {
                words.fmt("mesh.advertise.suggested", &[interface])
            } else {
                words.get("mesh.advertise.suggested_plain")
            };
            // A public range cannot be advertised: it has a note and no button.
            rows.push(AdvertisedShown {
                cidr: found.cidr.clone(),
                hint: Some(hint),
                action: (!found.public).then_some(Advertise::Start),
            });
        }
        let empty = rows.is_empty().then(|| words.get("mesh.advertise.none"));
        (Some(rows), empty)
    } else {
        (None, None)
    };

    let mut running = Vec::new();
    if !own.listen.is_empty() {
        let ports = own
            .listen
            .iter()
            .map(|listen| format!("{} {}", listen.transport.to_uppercase(), listen.port))
            .collect::<Vec<_>>()
            .join(" · ");
        running.push(OwnLine {
            key: "listen",
            label: words.get("mesh.running.listen"),
            value: ports,
            mono: true,
            copy: None,
        });
    }
    if let Some(nat) = mesh::nat_text(words, own.nat_type.as_deref()) {
        running.push(OwnLine {
            key: "nat",
            label: words.get("mesh.nat"),
            value: nat,
            mono: false,
            copy: None,
        });
    }
    if let Some(forwarding) = ip_forwarding(words, own.ip_forwarding.as_deref()) {
        running.push(OwnLine {
            key: "forwarding",
            label: words.get("mesh.running.forwarding"),
            value: forwarding,
            mono: false,
            copy: None,
        });
    }
    if let Some(backbone) = &own.backbone {
        running.push(OwnLine {
            key: "backbone",
            label: words.get("mesh.running.backbone"),
            value: backbone_text(words, backbone),
            mono: false,
            copy: None,
        });
    }
    Some(OwnShown {
        identity,
        region: region_shown,
        roles,
        advertising,
        advertising_empty,
        running,
        waypoint: None,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// The network's settings.

/// The settings of the network the snapshot names: whether internal domain names resolve, their suffix and the
/// default routing. What the snapshot does not say is `None` and is not drawn as a choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub dns_enabled: Option<bool>,
    /// The suffix (`mesh.internal` by default).
    pub suffix: Option<String>,
    /// `latency` or `hops`.
    pub policy: Option<String>,
    /// The network follows device configuration (`deviceManaged`; missing is `false`): the routing is shown, not
    /// chosen.
    pub device_managed: bool,
    /// The network runs from the user's own profile and is not saved here (`savedHere` is `false`): the routing is
    /// shown, not chosen, as for a device-managed one.
    pub not_saved: bool,
    /// `false` for the core's placeholder snapshot (`engineRunning: false`): no engine runs, so nothing can be
    /// changed yet. Missing means running.
    pub engine_running: bool,
}

impl Settings {
    /// The suffix a network has when it says none.
    pub const DEFAULT_SUFFIX: &'static str = "mesh.internal";
    /// The most bytes a suffix has.
    pub const MAX_SUFFIX_BYTES: usize = 172;

    /// Reads the network of a snapshot, or `None` when it has none.
    pub fn read(status: &Value) -> Option<Self> {
        let network = member(status, "network").filter(|network| network.is_object())?;
        // With no engine behind the snapshot nothing can be changed, whatever values it carries.
        let engine_running = flag(network, "engineRunning") != Some(false);
        Some(Self {
            dns_enabled: flag(network, "dnsEnabled").filter(|_| engine_running),
            suffix: text(network, "dnsSuffix"),
            policy: text(network, "routingPolicy").filter(|_| engine_running),
            device_managed: flag(network, "deviceManaged") == Some(true),
            not_saved: flag(network, "savedHere") == Some(false),
            engine_running,
        })
    }

    /// Whether a suffix is one the core takes: at least two labels, the last of them `internal`, at most 172 bytes.
    pub fn valid_suffix(suffix: &str) -> bool {
        let labels: Vec<&str> = suffix.split('.').collect();
        labels.len() >= 2
            && labels.iter().all(|label| {
                !label.is_empty()
                    && label
                        .chars()
                        .all(|character| character.is_ascii_alphanumeric() || character == '-')
            })
            && labels
                .last()
                .is_some_and(|last| last.eq_ignore_ascii_case("internal"))
            && suffix.len() <= Self::MAX_SUFFIX_BYTES
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The form of 添加网络.

/// What is wrong with the form of 添加网络.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormProblem {
    Name,
    Secret,
    Peers,
    /// A line that is not a peer.
    Peer(String),
    /// The virtual address is not an IPv4 address with a prefix of /8 to /30.
    Address,
    /// The range of an automatic address is not a canonical private IPv4 range of /8 to /30.
    Range,
    /// Both a fixed address and a range are written: the range belongs to the automatic address.
    RangeWithAddress,
    /// The address is blank (automatic) but forward secrecy is chosen: only the standard mode is given one.
    AutoNeedsStandard,
    /// The address is blank but the kernel of this build does not take a blank one yet: it is required.
    AddressMissing,
    /// No encryption mode is chosen.
    EncryptionMissing,
    /// The listening port is not a number from 1 to 65535.
    Port,
}

/// What the form of 添加网络 and of 编辑网络 holds: name, secret, peers, virtual address, listening port and
/// encryption. The region is assigned by the network. The configuration it makes is the core's `config_version: 1`
/// structure, with the secret, which is what `save_mesh_network` takes. The secret of an edit starts empty: an empty
/// secret keeps the saved one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkForm {
    pub name: String,
    pub secret: String,
    /// One peer per line.
    pub peers: String,
    /// The IPv4 virtual address with its prefix. Blank means the kernel assigns one (1.4.0, `view.address_plan`).
    pub address: String,
    /// The range of an automatic address (`node.auto_network`); only with a blank address.
    pub range: String,
    /// Whether the kernel takes a blank virtual address (`autoAddress` of `view.address_plan` and of the edit form). The
    /// service says it; nothing is assumed, so a form that was not told takes no blank address.
    pub auto_address: bool,
    /// Whether the network resolves internal domain names (`dns.enabled`). Only the add form has the switch; it starts
    /// on (1.4.0).
    pub dns: bool,
    /// The listening port (TCP and UDP, the same number), or empty for the core's default.
    pub listen: String,
    /// The encryption mode: `Some(true)` runs the older mode without forward secrecy, `Some(false)` forward secrecy.
    /// `None` until the user chooses: nothing is preselected, detected or assumed, and the form is not valid without it.
    pub standard: Option<bool>,
}

impl NetworkForm {
    /// The default listening port of mesh members.
    pub const DEFAULT_PORT: u16 = client_view::mesh_form::DEFAULT_PORT;
    /// The most characters a name has.
    pub const MAX_NAME: usize = 64;

    /// The name as it is saved: trimmed.
    pub fn trimmed_name(&self) -> &str {
        self.name.trim()
    }

    /// The first thing wrong with the form, or `None` when it can be saved.
    pub fn problem(&self) -> Option<FormProblem> {
        self.problem_for(false)
    }

    pub fn problem_for(&self, editing: bool) -> Option<FormProblem> {
        self.problem_with_review(editing, &self.review(None))
    }

    pub(crate) fn problem_with_review(&self, editing: bool, review: &Value) -> Option<FormProblem> {
        let name = self.trimmed_name();
        if name.is_empty()
            || name.chars().count() > Self::MAX_NAME
            || name.contains(['/', '\n', '\r'])
        {
            return Some(FormProblem::Name);
        }
        if !editing && self.secret.is_empty() {
            return Some(FormProblem::Secret);
        }
        if let Some(line) = review["invalidPeer"].as_str() {
            return Some(FormProblem::Peer(line.to_owned()));
        }
        if review["peers"].as_array().is_none_or(Vec::is_empty) {
            return Some(FormProblem::Peers);
        }
        if let Err(problem) = self.plan() {
            return Some(problem);
        }
        if self.standard.is_none() {
            return Some(FormProblem::EncryptionMissing);
        }
        if self.listen_port().is_none() && !self.listen.trim().is_empty() {
            return Some(FormProblem::Port);
        }
        None
    }

    /// What the address and range fields say, judged by the shared layer: a blank address is the automatic one.
    pub(crate) fn plan(&self) -> Result<client_view::mesh_address::Plan, FormProblem> {
        use client_view::mesh_address;
        let plan = mesh_address::plan(&self.address, &self.range, self.standard, self.auto_address);
        plan.map_err(|code| match code {
            "address_missing" => FormProblem::AddressMissing,
            "range" => FormProblem::Range,
            "range_with_address" => FormProblem::RangeWithAddress,
            "auto_needs_standard" => FormProblem::AutoNeedsStandard,
            _ => FormProblem::Address,
        })
    }

    /// The listening port written, or `None` when it is empty or not a port.
    pub fn listen_port(&self) -> Option<u16> {
        client_view::mesh_form::port(self.listen.trim())
    }

    /// The sentence for a problem.
    pub fn problem_text(words: &Words, problem: &FormProblem) -> String {
        match problem {
            FormProblem::Name => words.get("mesh.add.problem_name"),
            FormProblem::Secret => words.get("mesh.add.problem_secret"),
            FormProblem::Peers => words.get("mesh.add.problem_peers"),
            FormProblem::Peer(line) => words.fmt("mesh.add.problem_peer", &[line]),
            FormProblem::Address => words.get("mesh.add.problem_address"),
            FormProblem::AddressMissing => words.get("mesh.add.problem_address_missing"),
            FormProblem::Range => words.get("mesh.add.problem_range"),
            FormProblem::RangeWithAddress => words.get("mesh.add.problem_range_with_address"),
            FormProblem::AutoNeedsStandard => words.get("mesh.add.problem_auto_needs_standard"),
            FormProblem::EncryptionMissing => words.get("mesh.add.problem_encryption_missing"),
            FormProblem::Port => words.get("mesh.add.problem_port"),
        }
    }

    /// The configuration `save_mesh_network` takes, with the secret; `None` while [`Self::problem`] is not `None`. A
    /// personal computer is a full node: the role is left out, so that the kernel's default for the platform applies
    /// (a full node; an access node is refused a listening port), and the core adds the default listening port when
    /// the network is saved. A fixed address is written as `node.address`; a blank one writes none (the kernel assigns
    /// it), with the range, when there is one, as `node.auto_network`. `dns.enabled` follows the switch.
    pub fn config(&self) -> Option<Value> {
        let review = self.review(None);
        if self.problem_with_review(false, &review).is_some() {
            return None;
        }
        let standard = self.standard?;
        let plan = self.plan().ok()?;
        let mut node = Map::new();
        if let Some(address) = &plan.address {
            node.insert("address".into(), json!(address));
        }
        if let Some(range) = &plan.range {
            node.insert("auto_network".into(), json!(range));
        }
        // Empty keeps the core's default (it picks the port when it saves): nothing is sent.
        if let Some(port) = self.listen_port() {
            node.insert(
                "listen".into(),
                json!([
                    {"transport": "tcp", "port": port},
                    {"transport": "udp", "port": port},
                ]),
            );
        }
        Some(json!({
            "config_version": 1,
            "network": {
                "name": self.trimmed_name(),
                "secret": self.secret,
                "kind": if standard { "legacy" } else { "managed" },
                "secure_mode": !standard,
            },
            "node": Value::Object(node),
            "dns": {"enabled": self.dns},
            "peers": review["peers"],
        }))
    }
}

/// An IPv4 address with a prefix of /8 to /30 (`node.address`).
pub fn valid_address(text: &str) -> bool {
    client_view::mesh_form::address(text).is_some()
}

// ---------------------------------------------------------------------------------------------------------------
// Custom paths.

/// A custom path as the editor holds it: a member (by id) or a subnet, and the waypoints, by member id, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathDraft {
    /// The target is a member, else a subnet.
    pub is_member: bool,
    /// The member's id or the subnet.
    pub target: String,
    pub via: Vec<String>,
    /// The path is bidirectional (`paths[].bidirectional`, kernel 0.6): the last waypoint translates the source address.
    pub bidirectional: bool,
}

/// A custom path of the snapshot: its id and its draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathSlot {
    pub id: String,
    pub draft: PathDraft,
}

/// A member a path can go to or through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathMember {
    pub id: String,
    pub name: String,
}

/// A subnet a path can go to, and who advertises it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathSubnet {
    pub cidr: String,
    pub display: String,
    pub advertiser: Option<String>,
}

/// The most waypoints a path may name.
pub const MAX_WAYPOINTS: usize = 6;

/// The paths of the snapshot.
pub fn current_paths(status: &Value) -> Vec<PathSlot> {
    list(status, "paths")
        .iter()
        .map(|path| {
            let target = member(path, "target");
            let via = texts(path, "via");
            let id = text(path, "id").unwrap_or_default();
            let bidirectional = member(path, "bidirectional") == Some(&Value::Bool(true));
            let draft = match target.and_then(|target| text(target, "peer")) {
                Some(peer) => PathDraft {
                    is_member: true,
                    target: peer,
                    via,
                    bidirectional,
                },
                None => PathDraft {
                    is_member: false,
                    target: target
                        .and_then(|target| text(target, "subnet"))
                        .unwrap_or_default(),
                    via,
                    bidirectional,
                },
            };
            PathSlot { id, draft }
        })
        .collect()
}

/// The members of the snapshot, by id and name.
pub fn path_members(status: &Value) -> Vec<PathMember> {
    list(status, "members")
        .iter()
        .filter_map(|row| {
            let id = text(row, "id")?;
            Some(PathMember {
                name: text(row, "name").unwrap_or_else(|| id.clone()),
                id,
            })
        })
        .collect()
}

/// The first thing wrong with a draft, as a wording id (`mesh.path.problem_waypoints` is filled with the most
/// waypoints), or `None`.
pub fn path_problem(draft: &PathDraft) -> Option<&'static str> {
    if draft.target.trim().is_empty() {
        return Some("mesh.path.problem_target");
    }
    if !draft.is_member && !is_subnet(&draft.target) {
        return Some("mesh.path.problem_subnet");
    }
    if draft.via.is_empty() || draft.via.len() > MAX_WAYPOINTS {
        return Some("mesh.path.problem_waypoints");
    }
    None
}

/// The sentence for a problem of [`path_problem`].
pub fn path_problem_text(words: &Words, id: &str) -> String {
    if id == "mesh.path.problem_waypoints" {
        words.fmt(id, &[&MAX_WAYPOINTS.to_string()])
    } else {
        words.get(id)
    }
}

/// Whether the text is an address with a prefix: `192.168.20.0/24`, `fd00::/8`.
pub fn is_subnet(text: &str) -> bool {
    let parts: Vec<&str> = text.trim().split('/').collect();
    if parts.len() != 2
        || parts[1].is_empty()
        || !parts[1].bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    let Ok(prefix) = parts[1].parse::<u32>() else {
        return false;
    };
    if Ipv4Addr::from_str(parts[0]).is_ok() {
        prefix <= 32
    } else {
        Ipv6Addr::from_str(parts[0]).is_ok() && prefix <= 128
    }
}

/// Member id to virtual address without its prefix, this device included.
fn addresses(status: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<&Value> = Vec::new();
    if let Some(own) = member(status, "self") {
        rows.push(own);
    }
    rows.extend(list_ref(status, "members"));
    rows.into_iter()
        .filter_map(|row| {
            let id = text(row, "id")?;
            let address = text(row, "address")?;
            let bare = address.split('/').next().unwrap_or_default().to_owned();
            (!bare.is_empty()).then_some((id, bare))
        })
        .collect()
}

fn list_ref<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    mesh::list_ref(value, name)
}

/// The list for `mesh_set_paths` after removing the path `remove` (an id) and adding `add`, which replaces a path
/// to the same target. `None` when a member has no virtual address in the snapshot, or `add` names no waypoint or
/// too many. The core takes members by virtual address, and the whole list every time.
pub fn routing(
    status: &Value,
    remove: Option<&str>,
    add: Option<&PathDraft>,
) -> Option<Vec<Value>> {
    let known = addresses(status);
    let address_of = |id: &str| {
        known
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, address)| address.clone())
            // The snapshot names a node that is not a member now by its virtual address itself.
            .or_else(|| IpAddr::from_str(id).ok().map(|_| id.to_owned()))
    };
    let mut drafts: Vec<PathDraft> = current_paths(status)
        .into_iter()
        .filter(|slot| Some(slot.id.as_str()) != remove)
        .map(|slot| slot.draft)
        .collect();
    if let Some(add) = add {
        if add.target.is_empty() || add.via.is_empty() || add.via.len() > MAX_WAYPOINTS {
            return None;
        }
        drafts.retain(|draft| !(draft.is_member == add.is_member && draft.target == add.target));
        drafts.push(add.clone());
    }
    let before = current_paths(status);
    let mut result = Vec::new();
    for draft in &drafts {
        let via: Option<Vec<String>> = draft.via.iter().map(|id| address_of(id.as_str())).collect();
        let via = via?;
        let mut entry = if draft.is_member {
            json!({"to_peer": address_of(&draft.target)?, "via": via})
        } else {
            json!({"to_subnet": draft.target, "via": via})
        };
        // The flag is written when it is on, and when it is turned off for a path that had it, so that the core never
        // reads a silent entry as 「keep what is saved」 for a path the user made one-way.
        let was = before.iter().any(|slot| {
            slot.draft.bidirectional
                && slot.draft.is_member == draft.is_member
                && slot.draft.target == draft.target
        });
        if draft.bidirectional || was {
            entry["bidirectional"] = json!(draft.bidirectional);
        }
        result.push(entry);
    }
    Some(result)
}

/// The path as one line: this device, the waypoints and the target, joined by arrows.
pub fn path_preview(words: &Words, draft: &PathDraft, members: &[PathMember]) -> String {
    let name = |id: &str| {
        members
            .iter()
            .find(|member| member.id == id)
            .map_or_else(|| id.to_owned(), |member| member.name.clone())
    };
    let end = if draft.is_member {
        if draft.target.is_empty() {
            String::new()
        } else {
            name(&draft.target)
        }
    } else {
        draft.target.clone()
    };
    let mut steps = vec![words.get("mesh.connection.self")];
    steps.extend(draft.via.iter().map(|id| name(id.as_str())));
    if !end.is_empty() {
        steps.push(end);
    }
    steps.join(ARROW)
}

// ---------------------------------------------------------------------------------------------------------------
// What the forms and dialogs need, and what they send.

/// What the dialogs of the page work from: the network, its settings and the lists the path editor chooses from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forms {
    pub network_id: String,
    pub network_name: String,
    /// The status snapshot as the core gave it: the custom paths are sent as a whole, by virtual address.
    pub raw: Value,
    pub settings: Option<Settings>,
    /// The regions a change can be asked for.
    pub targets: Vec<RegionTarget>,
    pub path_members: Vec<PathMember>,
    /// The subnets that can be a target (the ones that are not refused).
    pub path_subnets: Vec<PathSubnet>,
    pub paths: Vec<PathSlot>,
}

impl Forms {
    /// The editor offers 「双向」: the engine takes it (`mesh_path_bidirectional` and `mesh_set_paths`).
    pub fn can_bidirectional(&self) -> bool {
        crate::mesh::bidirectional::can_edit(&self.raw)
    }

    /// The raw snapshot must supply the editable whole list, even when that list is empty.
    pub fn custom_paths_supported(&self) -> bool {
        self.raw.get("paths").is_some_and(Value::is_array)
    }

    /// What the dialogs need of this round of answers; `None` without a network.
    pub fn new(
        status: &Status,
        region: Option<&Region>,
        subnets: Option<&[SubnetRow]>,
    ) -> Option<Self> {
        let network = status.network.as_ref()?;
        // The default routing is offered only while the engine runs mesh_set_policy (capabilities.mesh_commands).
        let mut settings = Settings::read(&status.raw);
        if !region.is_some_and(|region| region.can_set_policy) {
            if let Some(settings) = settings.as_mut() {
                settings.policy = None;
            }
        }
        Some(Self {
            network_id: network.id.clone(),
            network_name: network.name.clone(),
            raw: status.raw.clone(),
            settings,
            targets: region
                .map(|region| region.targets.clone())
                .unwrap_or_default(),
            path_members: path_members(&status.raw),
            path_subnets: subnets
                .unwrap_or(&[])
                .iter()
                .filter(|row| row.state != "refused")
                .map(|row| PathSubnet {
                    cidr: row.cidr.clone(),
                    display: row.display.clone(),
                    advertiser: row.advertiser.clone(),
                })
                .collect(),
            paths: current_paths(&status.raw),
        })
    }
}

/// The core's command that saves a network with its secret and joins it.
pub const SAVE_COMMAND: &str = "save_mesh_network";
/// The core's command that removes a saved network and its secret.
pub const REMOVE_COMMAND: &str = "remove_mesh_network";
/// The core's command that lists the saved networks (without secrets).
pub const NETWORKS_COMMAND: &str = "mesh_networks";

/// The most characters the reason of a region change request has.
pub const MAX_REASON: usize = 500;

/// The reason typed with a request: trimmed, at most [`MAX_REASON`] characters, none when empty.
pub fn reason(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_REASON).collect())
}

/// A command and its arguments, ready to send.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub command: &'static str,
    pub args: Value,
    /// The command changes the network: nothing is sent in demo mode.
    pub changes: bool,
}

/// The engine's commands go inside `runtime_control` (`{ "request": { "cmd": … } }`, the way `mesh_status` goes).
fn engine(command: &str, arguments: Vec<(&str, Value)>) -> Request {
    let mut request = Map::new();
    request.insert("cmd".into(), json!(command));
    for (name, value) in arguments {
        if !value.is_null() {
            request.insert(name.into(), value);
        }
    }
    Request {
        command: mesh::Status::COMMAND,
        args: json!({ "request": Value::Object(request) }),
        changes: true,
    }
}

/// What the user asked to change.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Ask for a move to another region; the administrator decides.
    RequestRegion {
        region: String,
        reason: Option<String>,
    },
    /// Withdraw a pending or refused request.
    WithdrawRegion,
    /// Relaying for other members on or off.
    Relay(bool),
    /// Host mode on or off.
    HostMode(bool),
    /// Advertise a local range.
    Advertise(String),
    /// Stop advertising a range.
    Withdraw(String),
    /// Internal domain names: whether they resolve, and the suffix.
    Dns { enabled: bool, suffix: String },
    /// The default routing: `latency` or `hops`.
    Policy(String),
    /// The custom paths, after taking one out and putting one in.
    Paths {
        remove: Option<String>,
        add: Option<PathDraft>,
    },
    /// Save a network (the configuration, with its secret) and join it.
    Save(Value),
    Edit {
        current: NetworkForm,
        initial: Box<NetworkForm>,
    },
    /// Remove a saved network, by name.
    Remove(String),
    /// The setting 「作为双向途经点」, whole: `{ enabled, grants }`.
    Waypoint(Value),
}

impl Change {
    /// The command that makes the change, or the code of why it cannot be made (`path_address`: a member of a
    /// path has no virtual address).
    pub fn request(&self, forms: &Forms) -> Result<Request, &'static str> {
        let network = || json!(forms.network_id);
        Ok(match self {
            Change::RequestRegion { region, reason } => engine(
                "mesh_request_region",
                vec![
                    ("network", network()),
                    ("region", json!(region)),
                    ("reason", json!(reason)),
                ],
            ),
            Change::WithdrawRegion => {
                engine("mesh_withdraw_region_request", vec![("network", network())])
            }
            Change::Relay(enabled) => engine(
                "mesh_set_relay",
                vec![("network", network()), ("enabled", json!(enabled))],
            ),
            Change::HostMode(enabled) => engine(
                "mesh_set_host_mode",
                vec![("network", network()), ("enabled", json!(enabled))],
            ),
            Change::Advertise(cidr) => engine(
                "mesh_advertise",
                vec![("network", network()), ("cidr", json!(cidr))],
            ),
            Change::Withdraw(cidr) => engine(
                "mesh_withdraw",
                vec![("network", network()), ("cidr", json!(cidr))],
            ),
            // Naming the network makes the core keep the choice in that network's saved configuration.
            Change::Dns { enabled, suffix } => engine(
                "mesh_set_dns",
                vec![
                    ("network", network()),
                    ("enabled", json!(enabled)),
                    ("suffix", json!(suffix)),
                ],
            ),
            Change::Policy(policy) => engine(
                "mesh_set_policy",
                vec![("network", network()), ("policy", json!(policy))],
            ),
            Change::Paths { remove, add } => {
                // The snapshot may have changed while the editor or undo banner was open.
                if !forms.custom_paths_supported() {
                    return Err("unsupported");
                }
                let paths =
                    routing(&forms.raw, remove.as_deref(), add.as_ref()).ok_or("path_address")?;
                engine(
                    "mesh_set_paths",
                    vec![("network", network()), ("paths", json!(paths))],
                )
            }
            Change::Edit { current, initial } => return current.edit_request(forms, initial),
            Change::Save(config) => Request {
                command: SAVE_COMMAND,
                args: json!({ "config": config }),
                changes: true,
            },
            Change::Waypoint(setting) => engine(
                "mesh_set_bidirectional_waypoint",
                vec![
                    ("network", network()),
                    ("bidirectional_waypoint", setting.clone()),
                ],
            ),
            Change::Remove(name) => Request {
                command: REMOVE_COMMAND,
                args: json!({ "network": name }),
                changes: true,
            },
        })
    }
}

/// The question that lists the saved networks: it changes nothing.
pub fn networks_request() -> Request {
    Request {
        command: NETWORKS_COMMAND,
        args: json!({}),
        changes: false,
    }
}

/// The question whether the kernel takes a blank virtual address: `view.address_plan` with no fields, which the service
/// answers with its own `autoAddress` (see [`auto_address_of`]).
pub fn auto_address_request() -> Request {
    Request {
        command: "view.address_plan",
        args: json!({"address": "", "range": ""}),
        changes: false,
    }
}

/// The `autoAddress` of an answer of [`auto_address_request`]; `false` when it is not there.
pub fn auto_address_of(answer: &Value) -> bool {
    answer["autoAddress"].as_bool().unwrap_or(false)
}

/// The names of the saved networks in the answer of [`NETWORKS_COMMAND`].
pub fn saved_names(answer: &Value) -> Vec<String> {
    answer
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| text(entry, "name"))
                .collect()
        })
        .unwrap_or_default()
}

/// What came of a request: why the core refused it (`None` when it was taken) and its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub code: Option<String>,
    pub answer: Value,
}
