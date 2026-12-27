use super::*;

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
pub(super) fn subnet_latency(words: &Words, row: &SubnetRow) -> String {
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
            ..ChildShown::default()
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
                ..ChildShown::default()
            });
        }
    }
    for overlap in &row.overlaps {
        children.push(ChildShown {
            kind: "subnet".to_owned(),
            name: words.fmt("mesh.subnet.overlap", &[overlap]),
            detail: None,
            matched: false,
            ..ChildShown::default()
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

pub(super) fn subnets_shown(words: &Words, subnets: &Subnets, query: &Query) -> SubnetsShown {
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
