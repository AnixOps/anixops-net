//! The machines behind an advertised subnet (docs/mesh-ui.md, 子网内的设备): which subnets can be scanned, how each
//! scan stands, and the named and found devices, which the member list takes as they are.

use std::collections::BTreeMap;

use super::*;

/// How the last scan of one subnet stands (`subnet_devices`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct SubnetScan {
    /// `scanning`, `done` or `failed`.
    state: String,
    done: i64,
    total: i64,
    found: i64,
    error: Option<String>,
}

/// The answer of [`Scan::COMMAND`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    scannable: Vec<String>,
    scans: BTreeMap<String, SubnetScan>,
    devices: Vec<Value>,
    scanned: Vec<Value>,
}

/// What a subnet's line says about scanning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanShown {
    /// 扫描子网 is offered.
    pub offered: bool,
    /// A scan is running: another one would be refused.
    pub busy: bool,
    /// The progress, what was found or why it failed; `None` before any scan.
    pub note: Option<String>,
}

impl Scan {
    pub const COMMAND: &'static str = "subnet_devices";
    pub const SCAN_COMMAND: &'static str = "scan_subnet";
    pub const NAME_COMMAND: &'static str = "name_subnet_device";

    pub fn read(answer: &Value) -> Self {
        let scans = member(answer, "scans")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(subnet, scan)| {
                let scan = SubnetScan {
                    state: text(scan, "state").unwrap_or_default(),
                    done: int(scan, "done").unwrap_or(0),
                    total: int(scan, "total").unwrap_or(0),
                    found: int(scan, "found").unwrap_or(0),
                    error: text(scan, "error"),
                };
                (subnet.clone(), scan)
            })
            .collect();
        Self {
            scannable: list(answer, "scannable")
                .iter()
                .filter_map(|subnet| subnet.as_str().map(str::to_owned))
                .collect(),
            scans,
            devices: list(answer, "devices").to_vec(),
            scanned: list(answer, "scanned").to_vec(),
        }
    }

    /// Puts the named and the found devices into the arguments of the member list.
    pub fn add_to(&self, args: &mut Value) {
        args["devices"] = Value::Array(self.devices.clone());
        args["scanned"] = Value::Array(self.scanned.clone());
    }

    fn shown(&self, words: &Words, subnet: &str) -> ScanShown {
        ScanShown {
            offered: self.scannable.iter().any(|known| known == subnet),
            busy: self.scans.values().any(|scan| scan.state == "scanning"),
            note: self.scans.get(subnet).map(|scan| note(words, scan)),
        }
    }

    /// Tells the subnets of these rows how they stand.
    pub(super) fn apply(&self, words: &Words, rows: &mut [RowShown]) {
        for child in rows.iter_mut().flat_map(|row| &mut row.children) {
            if child.kind == "subnet" {
                child.scan = Some(self.shown(words, &child.name));
            }
        }
    }
}

fn note(words: &Words, scan: &SubnetScan) -> String {
    match scan.state.as_str() {
        "scanning" => words.fmt(
            "mesh.scan.progress",
            &[&scan.done.to_string(), &scan.total.to_string()],
        ),
        "done" if scan.found == 0 => words.get("mesh.scan.empty"),
        "done" => words.fmt("mesh.scan.found", &[&scan.found.to_string()]),
        _ => {
            let id = format!("mesh.scan.error.{}", scan.error.as_deref().unwrap_or(""));
            if words.has(&id) {
                words.get(&id)
            } else {
                words.get("mesh.scan.error.failed")
            }
        }
    }
}

/// What stands beside a child's name: its domain or address, and for a scanned device whether it answered. A
/// device without a name is called by its address, which is not said twice.
pub(super) fn child_detail(words: &Words, child: &Child) -> Option<String> {
    let place = (!child.unnamed)
        .then(|| child.domain.clone().or_else(|| child.address.clone()))
        .flatten();
    let state = child.online.map(|online| {
        words.get(if online {
            "mesh.device.online"
        } else {
            "mesh.device.offline"
        })
    });
    match (place, state) {
        (Some(place), Some(state)) => Some(format!("{place} · {state}")),
        (place, state) => place.or(state),
    }
}
