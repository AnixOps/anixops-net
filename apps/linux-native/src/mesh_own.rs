//! What changes the mesh network, without GTK: the page of this device (identity, region, roles, advertised subnets,
//! how it runs), the network's settings, the form of 添加网络, the editing of custom paths, and the commands all of
//! these send.
//!
//! This mirrors `MeshOwn.cs`, `MeshControl.cs`, `MeshForms.cs` and `MeshPathEditing.cs` of the Windows window
//! (`AnixOps.Net.Presentation`), item by item. A field the status snapshot does not have is not inferred: the part of
//! the page that would show it is not drawn. Only the arguments of a command are made here; the page sends them (and
//! sends nothing in demo mode). The sentences are the catalogue's, by id.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use serde_json::{json, Map, Value};

use crate::mesh::{
    self, int, list, member, region_line, region_name, text, texts, Status, SubnetRow, Tone, Words,
    ARROW,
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
    /// The virtual address is empty: the kernel gives none to a network the device joins on its own.
    AddressMissing,
    Address,
    /// No encryption mode is chosen.
    EncryptionMissing,
    /// The listening port is not a number from 1 to 65535.
    Port,
}

/// A peer line read: `[tcp://|udp://]host[:port]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub server: String,
    pub port: u16,
    pub transport: &'static str,
}

/// What the form of 添加网络 holds: name, secret, peers, virtual address and encryption. The region is assigned by
/// the network. The configuration it makes is the core's `config_version: 1` structure, with the secret, which is
/// what `save_mesh_network` takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkForm {
    pub name: String,
    pub secret: String,
    /// One peer per line.
    pub peers: String,
    /// The IPv4 virtual address with its prefix. Required: no network assigns one to a device that joins on its own.
    pub address: String,
    /// The listening port (TCP and UDP, the same number), or empty for the core's default.
    pub listen: String,
    /// The encryption mode: `Some(true)` runs the older mode without forward secrecy, `Some(false)` forward secrecy.
    /// `None` until the user chooses: nothing is preselected, detected or assumed, and the form is not valid without it.
    pub standard: Option<bool>,
}

impl NetworkForm {
    /// The default listening port of mesh members.
    pub const DEFAULT_PORT: u16 = 11010;
    /// The most characters a name has.
    pub const MAX_NAME: usize = 64;

    /// The name as it is saved: trimmed.
    pub fn trimmed_name(&self) -> &str {
        self.name.trim()
    }

    fn peer_lines(&self) -> Vec<&str> {
        self.peers
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect()
    }

    /// The first thing wrong with the form, or `None` when it can be saved.
    pub fn problem(&self) -> Option<FormProblem> {
        let name = self.trimmed_name();
        if name.is_empty()
            || name.chars().count() > Self::MAX_NAME
            || name.contains(['/', '\n', '\r'])
        {
            return Some(FormProblem::Name);
        }
        if self.secret.is_empty() {
            return Some(FormProblem::Secret);
        }
        let lines = self.peer_lines();
        if lines.is_empty() {
            return Some(FormProblem::Peers);
        }
        if let Some(line) = lines.iter().find(|line| read_peer(line).is_none()) {
            return Some(FormProblem::Peer((*line).to_owned()));
        }
        let address = self.address.trim();
        if address.is_empty() {
            return Some(FormProblem::AddressMissing);
        }
        if !valid_address(address) {
            return Some(FormProblem::Address);
        }
        if self.standard.is_none() {
            return Some(FormProblem::EncryptionMissing);
        }
        if self.listen_port().is_none() && !self.listen.trim().is_empty() {
            return Some(FormProblem::Port);
        }
        None
    }

    /// The listening port written, or `None` when it is empty or not a port.
    pub fn listen_port(&self) -> Option<u16> {
        read_port(self.listen.trim())
    }

    /// The sentence for a problem.
    pub fn problem_text(words: &Words, problem: &FormProblem) -> String {
        match problem {
            FormProblem::Name => words.get("mesh.add.problem_name"),
            FormProblem::Secret => words.get("mesh.add.problem_secret"),
            FormProblem::Peers => words.get("mesh.add.problem_peers"),
            FormProblem::Peer(line) => words.fmt("mesh.add.problem_peer", &[line]),
            FormProblem::AddressMissing => words.get("mesh.add.problem_address_missing"),
            FormProblem::Address => words.get("mesh.add.problem_address"),
            FormProblem::EncryptionMissing => words.get("mesh.add.problem_encryption_missing"),
            FormProblem::Port => words.get("mesh.add.problem_port"),
        }
    }

    /// The configuration `save_mesh_network` takes, with the secret; `None` while [`Self::problem`] is not `None`. A
    /// personal computer is a full node: the role is left out, so that the kernel's default for the platform applies
    /// (a full node; an access node is refused a listening port), and the core adds the default listening port when
    /// the network is saved. The address is always written, as the kernel assigns none to a network of one's own.
    pub fn config(&self) -> Option<Value> {
        if self.problem().is_some() {
            return None;
        }
        let standard = self.standard?;
        let mut node = Map::new();
        node.insert("address".into(), json!(self.address.trim()));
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
        let peers: Vec<Value> = self
            .peer_lines()
            .into_iter()
            .filter_map(read_peer)
            .map(|peer| {
                json!({"server": peer.server, "port": peer.port, "transport": peer.transport})
            })
            .collect();
        Some(json!({
            "config_version": 1,
            "network": {
                "name": self.trimmed_name(),
                "secret": self.secret,
                "kind": if standard { "legacy" } else { "managed" },
                "secure_mode": !standard,
            },
            "node": Value::Object(node),
            "peers": peers,
        }))
    }
}

fn read_port(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>()
        .ok()
        .filter(|port| (1..=65535).contains(port))
        .map(|port| port as u16)
}

/// A peer line: `[tcp://|udp://]host[:port]`, with IPv6 hosts in brackets.
pub fn read_peer(line: &str) -> Option<Peer> {
    let mut rest = line.trim();
    let mut transport = "tcp";
    for scheme in ["tcp", "udp"] {
        let prefix = format!("{scheme}://");
        if rest
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
        {
            transport = scheme;
            rest = &rest[prefix.len()..];
            break;
        }
    }
    let host;
    let mut port = NetworkForm::DEFAULT_PORT;
    if let Some(inside) = rest.strip_prefix('[') {
        let close = inside.find(']')?;
        host = &inside[..close];
        let after = &inside[close + 1..];
        if !after.is_empty() {
            port = read_port(after.strip_prefix(':')?)?;
        }
        Ipv6Addr::from_str(host).ok()?;
    } else {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() > 2 || parts[0].is_empty() {
            return None;
        }
        host = parts[0];
        if parts.len() == 2 {
            port = read_port(parts[1])?;
        }
        if !host.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '.' || character == '-'
        }) {
            return None;
        }
    }
    Some(Peer {
        server: host.to_owned(),
        port,
        transport,
    })
}

/// An IPv4 address with a prefix of /8 to /30 (`node.address`).
pub fn valid_address(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    if parts.len() != 2 || Ipv4Addr::from_str(parts[0]).is_err() {
        return false;
    }
    let prefix = parts[1];
    !prefix.is_empty()
        && prefix.bytes().all(|byte| byte.is_ascii_digit())
        && prefix
            .parse::<u32>()
            .is_ok_and(|prefix| (8..=30).contains(&prefix))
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
            let draft = match target.and_then(|target| text(target, "peer")) {
                Some(peer) => PathDraft {
                    is_member: true,
                    target: peer,
                    via,
                },
                None => PathDraft {
                    is_member: false,
                    target: target
                        .and_then(|target| text(target, "subnet"))
                        .unwrap_or_default(),
                    via,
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
    let mut result = Vec::new();
    for draft in &drafts {
        let via: Option<Vec<String>> = draft.via.iter().map(|id| address_of(id.as_str())).collect();
        let via = via?;
        if draft.is_member {
            result.push(json!({"to_peer": address_of(&draft.target)?, "via": via}));
        } else {
            result.push(json!({"to_subnet": draft.target, "via": via}));
        }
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
    /// Remove a saved network, by name.
    Remove(String),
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
            // The command names no network.
            Change::Dns { enabled, suffix } => engine(
                "mesh_set_dns",
                vec![("enabled", json!(enabled)), ("suffix", json!(suffix))],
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
            Change::Save(config) => Request {
                command: SAVE_COMMAND,
                args: json!({ "config": config }),
                changes: true,
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use client_strings::Language;

    fn words(language: Language) -> Words {
        Words(language)
    }

    fn demo(variant: Option<&str>) -> Value {
        mesh::demo::status(Language::English, variant)
    }

    fn region(request: Option<RegionChange>, suggestion: Option<&str>) -> Region {
        Region {
            code: Some("eu".into()),
            request,
            suggestion: suggestion.map(|region| RegionSuggestion {
                region: region.into(),
            }),
            targets: vec![
                RegionTarget {
                    code: "ap".into(),
                    latency_ms: Some(80),
                },
                RegionTarget {
                    code: "na".into(),
                    latency_ms: None,
                },
            ],
            can_request: true,
            can_withdraw: false,
            can_edit_paths: true,
            can_set_policy: true,
            can_set_relay: true,
            can_set_host_mode: true,
            can_advertise: true,
        }
    }

    fn shown_for(language: Language, region: Option<&Region>) -> OwnShown {
        let status = demo(None);
        own_shown(&words(language), Own::read(&status).as_ref(), region, None).unwrap()
    }

    fn form(name: &str, secret: &str, peers: &str, address: &str, standard: bool) -> NetworkForm {
        NetworkForm {
            name: name.into(),
            secret: secret.into(),
            peers: peers.into(),
            address: address.into(),
            listen: String::new(),
            standard: Some(standard),
        }
    }

    #[test]
    fn the_listening_port_is_optional_and_checked() {
        let mut one = form("office", "s3cret", "hub.example.com", "10.0.0.5/24", false);
        assert_eq!(one.problem(), None);
        assert!(one.config().unwrap()["node"].get("listen").is_none());
        one.listen = " 12000 ".into();
        assert_eq!(one.problem(), None);
        assert_eq!(
            one.config().unwrap()["node"]["listen"],
            json!([
                {"transport": "tcp", "port": 12000},
                {"transport": "udp", "port": 12000},
            ])
        );
        for bad in ["0", "65536", "-1", "abc", "1.5", "１１"] {
            one.listen = bad.into();
            assert_eq!(one.problem(), Some(FormProblem::Port), "{bad}");
            assert_eq!(one.config(), None);
        }
        one.listen = "65535".into();
        assert_eq!(one.problem(), None);
    }

    #[test]
    fn there_is_no_page_without_the_device() {
        assert_eq!(Own::read(&json!({"network": {"id": "x"}})), None);
        assert_eq!(own_shown(&words(Language::English), None, None, None), None);
    }

    #[test]
    fn the_identity_is_name_domain_and_address_in_that_order() {
        for language in Language::ALL {
            let own = shown_for(language, None);
            let keys: Vec<&str> = own.identity.iter().map(|line| line.key).collect();
            assert_eq!(keys, ["name", "domain", "address"]);
            assert_eq!(own.identity[0].value, "par-pc");
            assert!(!own.identity[0].mono);
            assert_eq!(own.identity[0].copy, None);
            assert!(own.identity[1].mono && own.identity[2].mono);
            assert_eq!(own.identity[1].value, "par-pc.eu.mesh.internal");
            assert_eq!(own.identity[2].value, "10.144.144.5/24");
            assert_eq!(
                own.identity[1].copy.as_deref(),
                Some(words(language).get("mesh.domain.copy").as_str())
            );
            assert_eq!(
                own.identity[2].copy.as_deref(),
                Some(words(language).get("mesh.address.copy").as_str())
            );
        }
    }

    #[test]
    fn the_domain_the_list_knows_stands_in_when_the_snapshot_has_none() {
        let mut status = demo(None);
        status["self"].as_object_mut().unwrap().remove("domain");
        let own = Own::read(&status);
        let shown = own_shown(
            &words(Language::English),
            own.as_ref(),
            None,
            Some("x.mesh.internal"),
        )
        .unwrap();
        assert_eq!(shown.identity[1].value, "x.mesh.internal");
        let bare = own_shown(&words(Language::English), own.as_ref(), None, None).unwrap();
        assert_eq!(bare.identity.len(), 2);
    }

    #[test]
    fn the_region_says_where_and_why() {
        let own = shown_for(Language::English, None);
        let region = own.region.unwrap();
        assert_eq!(region.current, "Europe · Lowest latency to fra-border");
        assert_eq!(region.status, None);
        // Without the shared layer's answer nothing can be asked.
        assert!(!region.can_request && !region.can_withdraw);
    }

    #[test]
    fn a_waiting_request_blocks_another_and_names_the_region() {
        let waiting = region(
            Some(RegionChange {
                region: "ap".into(),
                state: "pending".into(),
                reject_reason: None,
            }),
            None,
        );
        let mut waiting = waiting;
        waiting.can_withdraw = true;
        let shown = shown_for(Language::English, Some(&waiting)).region.unwrap();
        let status = shown.status.unwrap();
        assert_eq!(status.tone, Tone::Info);
        assert_eq!(
            status.text,
            words(Language::English).fmt("mesh.region.pending_request", &["Asia Pacific"])
        );
        assert_eq!(status.reason, None);
        assert!(!shown.can_request);
        assert!(shown.can_withdraw);
        assert_eq!(shown.preselected.as_deref(), Some("ap"));
    }

    #[test]
    fn a_refused_request_is_a_warning_with_its_reason() {
        let refused = region(
            Some(RegionChange {
                region: "ap".into(),
                state: "rejected".into(),
                reject_reason: Some("Not now".into()),
            }),
            Some("na"),
        );
        for language in Language::ALL {
            let shown = shown_for(language, Some(&refused)).region.unwrap();
            let status = shown.status.unwrap();
            assert_eq!(status.tone, Tone::Warning);
            assert_eq!(
                status.text,
                words(language).get("mesh.notice.region_rejected")
            );
            assert_eq!(
                status.reason,
                Some(words(language).fmt("mesh.region.reason", &["Not now"]))
            );
            assert!(shown.can_request && !shown.can_withdraw);
            // The suggestion wins over the region asked for before.
            assert_eq!(shown.preselected.as_deref(), Some("na"));
        }
    }

    #[test]
    fn a_suggestion_is_an_information_line() {
        let suggested = region(None, Some("ap"));
        let shown = shown_for(Language::English, Some(&suggested))
            .region
            .unwrap();
        let status = shown.status.unwrap();
        assert_eq!(status.tone, Tone::Info);
        assert_eq!(
            status.text,
            words(Language::English).fmt("mesh.notice.region_suggestion", &["Asia Pacific"])
        );
        assert_eq!(shown.preselected.as_deref(), Some("ap"));
    }

    #[test]
    fn the_roles_are_the_switches_the_snapshot_has() {
        let own = shown_for(Language::English, Some(&region(None, None)));
        assert_eq!(
            own.roles,
            Some(RolesShown {
                relay: Some(true),
                host_mode: Some(false)
            })
        );
        let mut status = demo(None);
        let own = status["self"].as_object_mut().unwrap();
        own.remove("relay");
        own.remove("hostMode");
        let shown = own_shown(
            &words(Language::English),
            Own::read(&status).as_ref(),
            Some(&region(None, None)),
            None,
        )
        .unwrap();
        assert_eq!(shown.roles, None);
    }

    #[test]
    fn what_is_advertised_comes_first_then_what_could_be() {
        let own = shown_for(Language::English, Some(&region(None, None)));
        let rows = own.advertising.unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].cidr, "192.168.50.0/24");
        assert_eq!(rows[0].action, Some(Advertise::Stop));
        assert_eq!(rows[0].hint, None);
        assert_eq!(rows[1].cidr, "10.8.0.0/24");
        assert_eq!(rows[1].action, Some(Advertise::Start));
        assert_eq!(
            rows[1].hint.as_deref(),
            Some(
                words(Language::English)
                    .fmt("mesh.advertise.suggested", &["en0"])
                    .as_str()
            )
        );
        // A public range has a note and no button.
        assert_eq!(rows[2].cidr, "203.0.113.0/24");
        assert_eq!(rows[2].action, None);
        assert_eq!(
            rows[2].hint.as_deref(),
            Some(
                words(Language::English)
                    .get("mesh.advertise.public")
                    .as_str()
            )
        );
        assert_eq!(own.advertising_empty, None);
    }

    #[test]
    fn an_advertised_range_is_not_suggested_twice() {
        let mut status = demo(None);
        status["self"]["advertised"] = json!([{"cidr": "10.8.0.0/24"}, "192.168.50.0/24"]);
        let shown = own_shown(
            &words(Language::English),
            Own::read(&status).as_ref(),
            Some(&region(None, None)),
            None,
        )
        .unwrap();
        let rows = shown.advertising.unwrap();
        let cidrs: Vec<&str> = rows.iter().map(|row| row.cidr.as_str()).collect();
        assert_eq!(cidrs, ["10.8.0.0/24", "192.168.50.0/24", "203.0.113.0/24"]);
    }

    #[test]
    fn the_controls_the_engine_does_not_run_are_left_out() {
        // No reply, or a reply of kernel 0.4 (no `mesh_commands`): every flag is false.
        let mut closed = region(None, None);
        closed.can_edit_paths = false;
        closed.can_set_policy = false;
        closed.can_set_relay = false;
        closed.can_set_host_mode = false;
        closed.can_advertise = false;
        for region in [None, Some(&closed)] {
            let own = shown_for(Language::English, region);
            assert_eq!(own.roles, None);
            // The advertised range is listed without 停止通告; the suggestions are not shown.
            let rows = own.advertising.unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].cidr, "192.168.50.0/24");
            assert_eq!(rows[0].action, None);
        }
        // One command listed: only its switch.
        let mut relay = closed.clone();
        relay.can_set_relay = true;
        assert_eq!(
            shown_for(Language::English, Some(&relay)).roles,
            Some(RolesShown {
                relay: Some(true),
                host_mode: None
            })
        );
        // The shared answer maps the flags one to one; absent flags are false.
        let read = Region::read(&json!({"canEditPaths": true, "canSetRelay": true}));
        assert!(read.can_edit_paths && read.can_set_relay);
        assert!(!read.can_set_policy && !read.can_set_host_mode && !read.can_advertise);
        let none = Region::read(&json!({}));
        assert!(
            !none.can_edit_paths
                && !none.can_set_policy
                && !none.can_set_relay
                && !none.can_set_host_mode
                && !none.can_advertise
        );
    }

    #[test]
    fn nothing_to_advertise_says_so() {
        let mut status = demo(None);
        status["self"]["advertised"] = json!([]);
        status["self"]["suggestedSubnets"] = json!([]);
        let shown = own_shown(
            &words(Language::English),
            Own::read(&status).as_ref(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(shown.advertising, Some(Vec::new()));
        assert_eq!(
            shown.advertising_empty,
            Some(words(Language::English).get("mesh.advertise.none"))
        );
        status["self"].as_object_mut().unwrap().remove("advertised");
        status["self"]
            .as_object_mut()
            .unwrap()
            .remove("suggestedSubnets");
        let bare = own_shown(
            &words(Language::English),
            Own::read(&status).as_ref(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(bare.advertising, None);
        assert_eq!(bare.advertising_empty, None);
    }

    #[test]
    fn the_nat_type_is_a_line_of_how_it_runs_only_when_the_kernel_gives_it() {
        let mut status = demo(None);
        let shown = |status: &Value| {
            own_shown(
                &words(Language::English),
                Own::read(status).as_ref(),
                None,
                None,
            )
            .unwrap()
        };
        assert!(shown(&status).running.iter().any(|line| line.key == "nat"));
        // An older kernel gives no `nat`, and a type of a later version is not shown: no line either way.
        status["self"].as_object_mut().unwrap().remove("nat");
        assert!(!shown(&status).running.iter().any(|line| line.key == "nat"));
        status["self"]["nat"] = json!({"type": "double"});
        assert!(!shown(&status).running.iter().any(|line| line.key == "nat"));
        status["self"]["nat"] = json!({"type": "symmetric"});
        let own = shown(&status);
        let line = own.running.iter().find(|line| line.key == "nat").unwrap();
        assert_eq!(line.label, "NAT type");
        assert_eq!(line.value, "Symmetric");
    }

    #[test]
    fn how_it_runs_is_the_ports_the_nat_the_forwarding_and_the_backbone() {
        let own = shown_for(Language::English, None);
        let keys: Vec<&str> = own.running.iter().map(|line| line.key).collect();
        assert_eq!(keys, ["listen", "nat", "forwarding"]);
        assert_eq!(own.running[0].value, "TCP 11010 · UDP 11010");
        assert!(own.running[0].mono);
        assert_eq!(own.running[1].value, "Cone");
        assert!(!own.running[1].mono);
        assert_eq!(
            own.running[2].value,
            words(Language::English).get("mesh.forwarding.on")
        );
        let mut status = demo(None);
        status["self"]["backbone"] = json!({"state": "partial", "linksUp": 1, "linksTotal": 2});
        let shown = own_shown(
            &words(Language::English),
            Own::read(&status).as_ref(),
            None,
            None,
        )
        .unwrap();
        let backbone = shown.running.last().unwrap();
        assert_eq!(backbone.key, "backbone");
        assert_eq!(
            backbone.value,
            format!(
                "{} · {}",
                words(Language::English).fmt("mesh.backbone.links", &["1", "2"]),
                words(Language::English).get("mesh.backbone.partial")
            )
        );
        // Without counts the state stands alone; an unknown state is "unavailable".
        assert_eq!(
            backbone_text(
                &words(Language::English),
                &Backbone {
                    state: "sideways".into(),
                    links_up: None,
                    links_total: None
                }
            ),
            words(Language::English).get("mesh.backbone.unavailable")
        );
        assert_eq!(
            ip_forwarding(&words(Language::English), Some("whatever")),
            None
        );
    }

    #[test]
    fn the_reason_is_trimmed_and_cut() {
        assert_eq!(reason("   "), None);
        assert_eq!(
            reason("  closer to the office "),
            Some("closer to the office".into())
        );
        let long = "字".repeat(MAX_REASON + 20);
        assert_eq!(reason(&long).unwrap().chars().count(), MAX_REASON);
    }

    fn forms() -> Forms {
        let status = Status::read(&demo(Some("paths")));
        Forms::new(&status, None, None).unwrap()
    }

    #[test]
    fn the_commands_go_inside_runtime_control() {
        let forms = forms();
        let relay = Change::Relay(false).request(&forms).unwrap();
        assert_eq!(relay.command, "runtime_control");
        assert!(relay.changes);
        assert_eq!(
            relay.args,
            json!({"request": {"cmd": "mesh_set_relay", "network": "office", "enabled": false}})
        );
        let region = Change::RequestRegion {
            region: "ap".into(),
            reason: None,
        }
        .request(&forms)
        .unwrap();
        // No reason, no field.
        assert_eq!(
            region.args,
            json!({"request": {"cmd": "mesh_request_region", "network": "office", "region": "ap"}})
        );
        let with = Change::RequestRegion {
            region: "ap".into(),
            reason: Some("closer".into()),
        }
        .request(&forms)
        .unwrap();
        assert_eq!(with.args["request"]["reason"], "closer");
        assert_eq!(
            Change::WithdrawRegion.request(&forms).unwrap().args["request"]["cmd"],
            "mesh_withdraw_region_request"
        );
        assert_eq!(
            Change::HostMode(true).request(&forms).unwrap().args["request"]["cmd"],
            "mesh_set_host_mode"
        );
        let advertise = Change::Advertise("10.8.0.0/24".into())
            .request(&forms)
            .unwrap();
        assert_eq!(advertise.args["request"]["cmd"], "mesh_advertise");
        assert_eq!(advertise.args["request"]["cidr"], "10.8.0.0/24");
        assert_eq!(
            Change::Withdraw("10.8.0.0/24".into())
                .request(&forms)
                .unwrap()
                .args["request"]["cmd"],
            "mesh_withdraw"
        );
        // The domain names command names no network.
        let dns = Change::Dns {
            enabled: true,
            suffix: "mesh.internal".into(),
        }
        .request(&forms)
        .unwrap();
        assert_eq!(
            dns.args,
            json!({"request": {"cmd": "mesh_set_dns", "enabled": true, "suffix": "mesh.internal"}})
        );
        let policy = Change::Policy("hops".into()).request(&forms).unwrap();
        assert_eq!(policy.args["request"]["policy"], "hops");
        assert_eq!(policy.args["request"]["network"], "office");
    }

    #[test]
    fn saving_and_removing_are_the_cores_own_commands() {
        let forms = forms();
        let saved = Change::Save(json!({"config_version": 1}))
            .request(&forms)
            .unwrap();
        assert_eq!(saved.command, "save_mesh_network");
        assert_eq!(saved.args, json!({"config": {"config_version": 1}}));
        let removed = Change::Remove("office".into()).request(&forms).unwrap();
        assert_eq!(removed.command, "remove_mesh_network");
        assert_eq!(removed.args, json!({"network": "office"}));
        assert!(removed.changes);
        let names = networks_request();
        assert_eq!(names.command, "mesh_networks");
        assert!(!names.changes);
        assert_eq!(
            saved_names(&json!([{"name": "a"}, {"id": "x"}, {"name": "b"}])),
            ["a", "b"]
        );
        assert!(saved_names(&json!({"a": 1})).is_empty());
    }

    #[test]
    fn the_settings_are_read_from_the_network() {
        let settings = Settings::read(&demo(None)).unwrap();
        assert_eq!(settings.dns_enabled, Some(true));
        assert_eq!(settings.suffix.as_deref(), Some("mesh.internal"));
        assert_eq!(settings.policy.as_deref(), Some("latency"));
        let bare = Settings::read(&json!({"network": {"id": "x"}})).unwrap();
        assert_eq!(
            bare,
            Settings {
                dns_enabled: None,
                suffix: None,
                policy: None,
                device_managed: false,
                not_saved: false,
                engine_running: true
            }
        );
        let offline = Settings::read(&json!({"network": {"id": "x", "engineRunning": false}}));
        assert!(!offline.unwrap().engine_running);
        // Values left in a placeholder are not offered as settings while no engine runs.
        let stale = Settings::read(&json!({"network": {
            "id": "x", "dnsEnabled": true, "routingPolicy": "hops", "engineRunning": false
        }}))
        .unwrap();
        assert_eq!((stale.dns_enabled, stale.policy), (None, None));
        let managed =
            Settings::read(&json!({"network": {"routingPolicy": "hops", "deviceManaged": true}}));
        assert!(managed.unwrap().device_managed);
        let foreign =
            Settings::read(&json!({"network": {"routingPolicy": "hops", "savedHere": false}}))
                .unwrap();
        assert!(foreign.not_saved && !foreign.device_managed);
        assert_eq!(Settings::read(&json!({})), None);
    }

    #[test]
    fn a_suffix_has_two_labels_and_ends_in_internal() {
        for good in ["mesh.internal", "office.mesh.INTERNAL", "a-b.c1.internal"] {
            assert!(Settings::valid_suffix(good), "{good}");
        }
        for bad in [
            "internal",
            "mesh.local",
            "mesh..internal",
            ".internal",
            "mesh internal",
            "mésh.internal",
            "",
        ] {
            assert!(!Settings::valid_suffix(bad), "{bad}");
        }
        let long = format!("{}.internal", "a".repeat(200));
        assert!(!Settings::valid_suffix(&long));
    }

    #[test]
    fn the_form_wants_a_name_a_secret_and_a_peer() {
        let good = form(
            "office",
            "s3cret",
            "203.0.113.10:11010",
            "10.0.0.5/24",
            false,
        );
        assert_eq!(good.problem(), None);
        assert_eq!(
            form("  ", "s", "a.example", "", false).problem(),
            Some(FormProblem::Name)
        );
        assert_eq!(
            form("a/b", "s", "a.example", "", false).problem(),
            Some(FormProblem::Name)
        );
        assert_eq!(
            form(&"n".repeat(65), "s", "a.example", "", false).problem(),
            Some(FormProblem::Name)
        );
        assert_eq!(
            form(&"名".repeat(64), "s", "a.example", "10.0.0.5/24", false).problem(),
            None
        );
        assert_eq!(
            form("office", "", "a.example", "", false).problem(),
            Some(FormProblem::Secret)
        );
        assert_eq!(
            form("office", "s", " \n\r\n ", "", false).problem(),
            Some(FormProblem::Peers)
        );
        assert_eq!(
            form("office", "s", "a.example\nnot a peer\n", "", false).problem(),
            Some(FormProblem::Peer("not a peer".into()))
        );
        assert_eq!(
            form("office", "s", "a.example", "10.0.0.5", false).problem(),
            Some(FormProblem::Address)
        );
        assert_eq!(
            form("office", "s", "a.example", " 10.0.0.5/24 ", false).problem(),
            None
        );
    }

    #[test]
    fn the_virtual_address_is_required_and_must_be_an_ipv4_address_with_a_prefix() {
        // The kernel gives no address to a network the device joins on its own: an empty one never starts.
        for empty in ["", "   "] {
            let form = form("office", "s", "a.example", empty, false);
            assert_eq!(form.problem(), Some(FormProblem::AddressMissing));
            assert_eq!(form.config(), None);
        }
        for bad in [
            "10.0.0.5",
            "10.0.0.5/31",
            "10.0.0.300/24",
            "fd00::1/64",
            "auto",
        ] {
            assert_eq!(
                form("office", "s", "a.example", bad, false).problem(),
                Some(FormProblem::Address),
                "{bad}"
            );
        }
        assert_eq!(
            form("office", "s", "a.example", "10.144.144.5/24", false).problem(),
            None
        );
    }

    #[test]
    fn the_encryption_mode_is_chosen_by_the_user() {
        // The form starts without a mode and never picks one.
        let mut none = form("office", "s", "a.example", "10.0.0.5/24", false);
        none.standard = None;
        assert_eq!(none.problem(), Some(FormProblem::EncryptionMissing));
        assert_eq!(none.config(), None);
        for mode in [false, true] {
            none.standard = Some(mode);
            assert_eq!(none.problem(), None);
            assert!(none.config().is_some());
        }
        // Every earlier problem is still said first.
        let mut early = form("office", "s", "a.example", "", false);
        early.standard = None;
        assert_eq!(early.problem(), Some(FormProblem::AddressMissing));
    }

    #[test]
    fn every_problem_has_a_sentence_in_every_language() {
        for language in Language::ALL {
            let words = words(language);
            for problem in [
                FormProblem::Name,
                FormProblem::Secret,
                FormProblem::Peers,
                FormProblem::Peer("x y".into()),
                FormProblem::AddressMissing,
                FormProblem::Address,
                FormProblem::EncryptionMissing,
            ] {
                let sentence = NetworkForm::problem_text(&words, &problem);
                assert!(!sentence.is_empty());
            }
            assert!(
                NetworkForm::problem_text(&words, &FormProblem::Peer("x y".into())).contains("x y")
            );
        }
    }

    #[test]
    fn a_peer_is_a_host_with_a_scheme_and_a_port_that_may_be_left_out() {
        let peer =
            |line: &str| read_peer(line).map(|peer| (peer.server, peer.port, peer.transport));
        assert_eq!(peer("a.example"), Some(("a.example".into(), 11010, "tcp")));
        assert_eq!(
            peer("udp://a.example:9"),
            Some(("a.example".into(), 9, "udp"))
        );
        assert_eq!(
            peer("TCP://203.0.113.10:65535"),
            Some(("203.0.113.10".into(), 65535, "tcp"))
        );
        assert_eq!(peer("[fd00::1]"), Some(("fd00::1".into(), 11010, "tcp")));
        assert_eq!(peer("[fd00::1]:7"), Some(("fd00::1".into(), 7, "tcp")));
        for bad in [
            "",
            "tcp://",
            ":11010",
            "a.example:0",
            "a.example:65536",
            "a.example:+80",
            "a.example:80:90",
            "fd00::1",
            "[fd00::1",
            "[fd00::1]x",
            "[fd00::1]:",
            "[not-an-address]",
            "a_b.example",
            "ä.example",
        ] {
            assert_eq!(peer(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_virtual_address_has_a_prefix_of_8_to_30() {
        for good in ["10.0.0.5/24", "192.168.1.1/8", "10.1.2.3/30"] {
            assert!(valid_address(good), "{good}");
        }
        for bad in [
            "10.0.0.5",
            "10.0.0.5/7",
            "10.0.0.5/31",
            "10.0.0/24",
            "1/24",
            "fd00::1/64",
            "10.0.0.5/+24",
            "10.0.0.5/",
        ] {
            assert!(!valid_address(bad), "{bad}");
        }
    }

    #[test]
    fn the_configuration_is_the_cores_with_the_secret() {
        let config = form(
            " office ",
            "s3cret",
            "203.0.113.10\nudp://b.example:9",
            "10.0.0.5/24",
            false,
        )
        .config()
        .unwrap();
        assert_eq!(config["config_version"], 1);
        assert_eq!(config["network"]["name"], "office");
        assert_eq!(config["network"]["secret"], "s3cret");
        assert_eq!(config["network"]["kind"], "managed");
        assert_eq!(config["network"]["secure_mode"], true);
        assert_eq!(config["node"], json!({"address": "10.0.0.5/24"}));
        assert_eq!(
            config["peers"],
            json!([
                {"server": "203.0.113.10", "port": 11010, "transport": "tcp"},
                {"server": "b.example", "port": 9, "transport": "udp"}
            ])
        );
        let standard = form("office", "s", "a.example", "10.0.0.5/24", true)
            .config()
            .unwrap();
        assert_eq!(standard["network"]["kind"], "legacy");
        assert_eq!(standard["network"]["secure_mode"], false);
        assert_eq!(standard["node"]["address"], "10.0.0.5/24");
        assert_eq!(form("", "s", "a.example", "", false).config(), None);
    }

    #[test]
    fn the_paths_of_the_snapshot_are_drafts_by_member_id() {
        let status = demo(Some("paths"));
        let slots = current_paths(&status);
        assert_eq!(slots.len(), 4);
        assert_eq!(slots[0].id, "p-1");
        assert_eq!(
            slots[0].draft,
            PathDraft {
                is_member: false,
                target: "192.0.2.0/24".into(),
                via: vec!["m-1".into()]
            }
        );
        assert_eq!(
            slots[1].draft,
            PathDraft {
                is_member: true,
                target: "m-3".into(),
                via: vec!["m-1".into()]
            }
        );
        // Several waypoints keep their order.
        let mut several = status.clone();
        several["paths"][1] = json!({
            "id": "p-2", "target": {"peer": "m-5"}, "via": ["m-1", "m-3"], "state": "active"
        });
        assert_eq!(
            current_paths(&several)[1].draft,
            PathDraft {
                is_member: true,
                target: "m-5".into(),
                via: vec!["m-1".into(), "m-3".into()]
            }
        );
        assert_eq!(
            routing(&several, None, None).unwrap()[1],
            json!({"to_peer": "10.144.144.6", "via": ["10.144.144.1", "10.144.144.3"]})
        );
        assert!(current_paths(&demo(None)).is_empty());
        let members = path_members(&status);
        assert_eq!(members.len(), 4);
        assert_eq!(members[0].name, "fra-border");
    }

    #[test]
    fn a_draft_needs_a_target_and_one_to_six_waypoints() {
        let draft = |is_member: bool, target: &str, via: &[&str]| PathDraft {
            is_member,
            target: target.into(),
            via: via.iter().map(|id| (*id).to_owned()).collect(),
        };
        assert_eq!(path_problem(&draft(true, "m-5", &["m-1"])), None);
        assert_eq!(
            path_problem(&draft(false, "192.168.20.0/24", &["m-1"])),
            None
        );
        assert_eq!(
            path_problem(&draft(true, " ", &["m-1"])),
            Some("mesh.path.problem_target")
        );
        assert_eq!(
            path_problem(&draft(false, "192.168.20.0", &["m-1"])),
            Some("mesh.path.problem_subnet")
        );
        assert_eq!(
            path_problem(&draft(true, "m-5", &[])),
            Some("mesh.path.problem_waypoints")
        );
        assert_eq!(
            path_problem(&draft(true, "m-5", &["a", "b", "c", "d", "e", "f", "g"])),
            Some("mesh.path.problem_waypoints")
        );
        assert!(
            path_problem_text(&words(Language::English), "mesh.path.problem_waypoints")
                .contains('6')
        );
    }

    #[test]
    fn a_subnet_is_an_address_with_a_prefix() {
        for good in ["192.168.20.0/24", "fd00::/8", "10.0.0.0/0", "::1/128"] {
            assert!(is_subnet(good), "{good}");
        }
        for bad in [
            "1/8",
            "192.168.20.0",
            "192.168.20.0/33",
            "fd00::/129",
            "fd00::/",
            "x/8",
            "10.0.0.0/-1",
        ] {
            assert!(!is_subnet(bad), "{bad}");
        }
    }

    #[test]
    fn a_path_write_requires_a_supported_snapshot_but_not_existing_rows() {
        let mut status = demo(Some("paths"));
        let change = Change::Paths {
            remove: None,
            add: Some(PathDraft {
                is_member: true,
                target: "m-3".into(),
                via: vec!["m-1".into()],
            }),
        };
        status.as_object_mut().unwrap().remove("paths");
        let make_forms = |raw: &Value| Forms::new(&Status::read(raw), None, None).unwrap();
        assert_eq!(change.request(&make_forms(&status)), Err("unsupported"));
        status["paths"] = json!([]);
        let request = change.request(&make_forms(&status)).unwrap();
        assert_eq!(request.command, "runtime_control");
        assert_eq!(request.args["request"]["cmd"], "mesh_set_paths");
        assert_eq!(request.args["request"]["network"], "office");
        assert_eq!(
            request.args["request"]["paths"],
            json!([{"to_peer": "10.144.144.3", "via": ["10.144.144.1"]}])
        );
    }

    #[test]
    fn the_whole_list_of_paths_goes_by_virtual_address() {
        let mut status = demo(Some("paths"));
        let [a, b, c] = ["192.0.2.1", "192.0.2.2", "192.0.2.3"];
        for (index, ip) in [a, b, c].iter().enumerate() {
            status["members"][index]["address"] = json!(format!("{ip}/24"));
        }
        let kept = routing(&status, None, None).unwrap();
        assert_eq!(kept.len(), 4);
        assert_eq!(kept[0], json!({"to_subnet": "192.0.2.0/24", "via": [a]}));
        assert_eq!(kept[1], json!({"to_peer": c, "via": [a]}));
        assert_eq!(
            kept[2],
            json!({"to_subnet": "198.51.100.0/24", "via": [a, c]})
        );
        assert_eq!(kept[3], json!({"to_subnet": "203.0.113.0/24", "via": [c]}));
        let rest = routing(&status, Some("p-1"), None).unwrap();
        assert_eq!(rest, kept[1..]);
        // A path to the same target is replaced, not repeated.
        let draft = PathDraft {
            is_member: true,
            target: "m-3".into(),
            via: vec!["m-2".into()],
        };
        let replaced = routing(&status, None, Some(&draft)).unwrap();
        assert_eq!(replaced.len(), 4);
        assert_eq!(replaced[3], json!({"to_peer": c, "via": [b]}));
        // The last one removed leaves an empty list, which the core takes.
        status["paths"].as_array_mut().unwrap().truncate(1);
        assert_eq!(routing(&status, Some("p-1"), None), Some(Vec::new()));
    }

    #[test]
    fn a_member_without_an_address_stops_the_list() {
        let mut status = demo(Some("paths"));
        status["members"][2]
            .as_object_mut()
            .unwrap()
            .remove("address");
        assert_eq!(routing(&status, None, None), None);
        // Taking the path that names it out is fine.
        let without = routing(&status, Some("p-1"), None);
        assert_eq!(without.map(|rows| rows.len()), None);
        let forms = Forms::new(&Status::read(&status), None, None).unwrap();
        assert_eq!(
            Change::Paths {
                remove: None,
                add: None
            }
            .request(&forms),
            Err("path_address")
        );
        // A draft with no waypoint is not sent.
        assert_eq!(
            routing(
                &demo(Some("paths")),
                None,
                Some(&PathDraft {
                    is_member: true,
                    target: "m-2".into(),
                    via: Vec::new()
                })
            ),
            None
        );
    }

    #[test]
    fn the_preview_runs_from_this_device_to_the_target() {
        let status = demo(Some("paths"));
        let members = path_members(&status);
        let preview = path_preview(
            &words(Language::English),
            &PathDraft {
                is_member: true,
                target: "m-5".into(),
                via: vec!["m-1".into(), "m-3".into()],
            },
            &members,
        );
        assert_eq!(preview, "This device → fra-border → lon-host → pve-home");
        let subnet = path_preview(
            &words(Language::English),
            &PathDraft {
                is_member: false,
                target: "192.168.20.0/24".into(),
                via: vec!["m-3".into()],
            },
            &members,
        );
        assert_eq!(subnet, "This device → lon-host → 192.168.20.0/24");
        let open = path_preview(
            &words(Language::English),
            &PathDraft {
                is_member: true,
                target: String::new(),
                via: Vec::new(),
            },
            &members,
        );
        assert_eq!(open, "This device");
    }

    #[test]
    fn the_region_answer_is_read_as_the_shared_layer_gives_it() {
        let region = Region::read(&json!({
            "code": "eu",
            "request": {"region": "ap", "state": "rejected", "rejectReason": "No"},
            "suggestion": {"region": "na"},
            "targets": [{"code": "ap", "latencyMs": 80}, {"latencyMs": 3}, {"code": "na"}],
            "canRequest": true,
        }));
        assert_eq!(region.code.as_deref(), Some("eu"));
        assert_eq!(region.request.unwrap().reject_reason.as_deref(), Some("No"));
        assert_eq!(region.suggestion.unwrap().region, "na");
        assert_eq!(region.targets.len(), 2);
        assert_eq!(region.targets[0].latency_ms, Some(80));
        assert_eq!(region.targets[1].latency_ms, None);
        assert!(region.can_request && !region.can_withdraw);
        let empty = Region::read(&json!({}));
        assert!(empty.request.is_none() && empty.targets.is_empty() && !empty.can_request);
    }

    #[test]
    fn the_forms_hold_what_the_dialogs_choose_from() {
        let mut subnets = Vec::new();
        for (cidr, state) in [("192.168.20.0/24", "ok"), ("8.8.8.0/24", "refused")] {
            subnets.push(SubnetRow {
                cidr: cidr.into(),
                display: cidr.into(),
                kind: "lan".into(),
                label: None,
                gateway: None,
                has_backup: false,
                bridge: None,
                vms: Vec::new(),
                region: None,
                advertiser: Some("ams-gw".into()),
                advertisers: Vec::new(),
                path: Vec::new(),
                latency_ms: None,
                tone: None,
                state: state.into(),
                route: "mesh".into(),
                overlaps: Vec::new(),
                marks: Vec::new(),
            });
        }
        let status = Status::read(&demo(Some("paths")));
        let region = region(None, None);
        let forms = Forms::new(&status, Some(&region), Some(&subnets)).unwrap();
        assert_eq!(forms.network_id, "office");
        assert_eq!(forms.targets.len(), 2);
        assert_eq!(forms.path_subnets.len(), 1);
        assert_eq!(forms.path_subnets[0].advertiser.as_deref(), Some("ams-gw"));
        assert_eq!(forms.paths.len(), 4);
        assert_eq!(
            forms.settings.as_ref().unwrap().policy.as_deref(),
            Some("latency")
        );
        // Without mesh_set_policy (no reply, or kernel 0.4) the default routing is not offered; the rest stays.
        let mut closed = region.clone();
        closed.can_set_policy = false;
        for region in [None, Some(&closed)] {
            let forms = Forms::new(&status, region, Some(&subnets)).unwrap();
            let settings = forms.settings.unwrap();
            assert_eq!(settings.policy, None);
            assert!(settings.dns_enabled.is_some());
        }
        assert_eq!(
            Forms::new(&Status::read(&json!({"available": true})), None, None),
            None
        );
    }
}
