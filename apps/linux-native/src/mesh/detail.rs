use super::*;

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
    pub(super) fn new(key: &'static str, label: impl Into<String>, value: Option<String>) -> Self {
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

    pub(super) fn copyable(mut self, copy: String) -> Self {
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
pub(super) fn details(words: &Words, answers: &Answers) -> Vec<DetailShown> {
    let mut found: Vec<DetailShown> = answers
        .members
        .groups
        .iter()
        .chain(answers.members.monitors.iter())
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
pub(super) fn hops(words: &Words, status: &Value, element: Option<&Value>) -> Vec<DetailFact> {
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
