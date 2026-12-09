use super::*;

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
pub(super) fn member_unreachable(row: &MemberRow) -> bool {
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
