use super::*;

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
    /// `pending`, `active`, `first_hop_only` or `fallback`.
    pub state: String,
    /// The waypoint involved.
    pub unreachable: Option<String>,
    /// Why the path is not fully in effect (`unreachable`, `unsupported`, `not_relay`, `hop_limit`, `no_echo`,
    /// `pending_timeout`).
    pub reason: Option<String>,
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
                        reason: text(path, "reason"),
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
    /// Pending, active, first hop only or fallen back.
    pub state: String,
    pub state_tone: Tone,
    /// Why it is not fully in effect ("sha-host unreachable"), else `None`.
    pub problem: Option<String>,
    /// The explanations of a bidirectional path (source, bridge, reply, MTU), one per line, shown in the row's tooltip.
    pub note: Option<String>,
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

/// The catalogue key of a custom path's state word.
fn custom_state_key(state: &str) -> &'static str {
    match state {
        "fallback" => "mesh.mark.fallback",
        "first_hop_only" => "mesh.mark.first_hop_only",
        "pending" => "mesh.path.pending",
        _ => "mesh.path.active",
    }
}

/// Why a fallen-back or first-hop-only path is not fully in effect, or `None`.
fn custom_problem(words: &Words, path: &CustomRow) -> Option<String> {
    if !matches!(path.state.as_str(), "fallback" | "first_hop_only") {
        return None;
    }
    let member = |key: &str| {
        path.unreachable
            .as_deref()
            .map(|member| words.fmt(key, &[member]))
    };
    match path.reason.as_deref() {
        None if path.state == "fallback" => member("mesh.path.unreachable"),
        None => None,
        Some("unsupported" | "not_relay") => member("mesh.path.no_forward"),
        Some("hop_limit") => Some(words.get("mesh.path.hop_limit")),
        Some("no_echo") => member("mesh.path.no_echo"),
        Some("pending_timeout") => member("mesh.path.pending_timeout"),
        Some(_) => member("mesh.path.unreachable"),
    }
}

pub(super) fn paths_shown(words: &Words, paths: &Paths) -> PathsShown {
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
                state: words.get(custom_state_key(&path.state)),
                state_tone: match path.state.as_str() {
                    "fallback" | "first_hop_only" => Tone::Warning,
                    "pending" => Tone::Neutral,
                    _ => Tone::Good,
                },
                problem: custom_problem(words, path),
                note: None,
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
