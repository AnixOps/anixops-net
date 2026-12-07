//! Gateway mode (网关模式) on Windows and Linux: other devices on the local network (a game console, a TV) set this
//! computer as their router and `198.18.0.2` as their DNS server, and their packets go through the TUN device into the
//! engine, so rules, capture and the connection list apply to them as to the computer's own traffic. As on macOS
//! (`GatewayMode.swift`): route only, no address translation (the engine's protocol stack builds the replies, which go
//! back to the device along the computer's own routes), IPv4 only, and only while connected in TUN mode.
//!
//! What this module owns is everything that is the same on both systems and must be right everywhere:
//!
//! - which interfaces and which private source ranges take part ([`is_private_ipv4`], [`PRIVATE_RANGES`]);
//! - the plan: per-interface forwarding settings and a source filter, as [`Want`]s the host (the system-specific side,
//!   [`Host`]) turns into writes and a rule set;
//! - the restore file (`gateway-restore.json` in the data folder): written before the first change, with what each
//!   setting was and what it was set to, removed after the last was put back. A setting that is not what we set it to
//!   any more (the user or another program changed it meanwhile) is left alone, so restoring never overrides someone
//!   else. After a crash or kill the next start restores from the file ([`Gateway::recover`]);
//! - the firewall detection that tells the user when the distribution's own firewall would drop the forwarded packets
//!   ([`detect_firewall`]): the user's firewall is never edited, a command to copy is shown instead.
//!
//! The gateway is never saved: it is off after every start, disconnect and TUN switch.

use std::fs;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::refusal;

/// What a device enters as its DNS server: the tunnel's, answered by the engine (`TunnelInterface::proxy`).
pub const DNS_SERVER: &str = "198.18.0.2";

/// The file in the data folder that says what the gateway changed.
pub const RESTORE_FILE: &str = "gateway-restore.json";

/// The source ranges a forwarded packet may come from (RFC 1918): not the tunnel's own 198.18/15, link-local, or shared
/// CGNAT space. A machine with a public address on another interface is never an open relay for the internet.
pub const PRIVATE_RANGES: [&str; 3] = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"];

/// 10/8, 172.16/12 and 192.168/16 (`LocalNetworkAddresses.isPrivateIPv4` on macOS).
pub fn is_private_ipv4(address: Ipv4Addr) -> bool {
    let octets = address.octets();
    octets[0] == 10
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 168)
}

/// An interface that faces the local network: its name (Linux) or alias (Windows) and its private IPv4 addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lan {
    pub name: String,
    pub addresses: Vec<Ipv4Addr>,
}

/// The private addresses of `lans` in the order the page shows them: each once, interfaces in the order given (the host
/// puts Ethernet and Wi-Fi first).
pub fn lan_addresses(lans: &[Lan]) -> Vec<String> {
    let mut seen: Vec<Ipv4Addr> = Vec::new();
    for address in lans.iter().flat_map(|lan| lan.addresses.iter()) {
        if is_private_ipv4(*address) && !seen.contains(address) {
            seen.push(*address);
        }
    }
    seen.iter().map(Ipv4Addr::to_string).collect()
}

/// One setting the gateway wants changed. `target` is the host's own name for it (a `/proc/sys` path, a Windows
/// interface alias); it is only ever compared and handed back to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub target: String,
    pub after: String,
    /// The setting is changed only when it is this now (loose reverse path filtering is set from strict, never from
    /// off): any other value is left as the user has it.
    pub only_from: Option<String>,
}

/// One setting that was changed, with what it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub target: String,
    pub before: String,
    pub after: String,
}

/// What the restore file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    pub version: u32,
    pub changes: Vec<Change>,
    /// The source filter was installed and is to be removed.
    pub filter: bool,
    /// The machine-wide forwarding setting when the gateway came on (Linux `conf/all/forwarding`). Writing that
    /// setting sets it on every interface, so when it differs at the end someone else (Docker) turned routing on
    /// meanwhile, and the per-interface forwarding is then left on as theirs.
    #[serde(default)]
    pub global_forwarding: Option<String>,
}

const RESTORE_VERSION: u32 = 1;

/// How the machine's own firewall treats the forwarded packets: `ok` or `may_block`, with a command to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firewall {
    pub blocks: bool,
    pub hint: Option<String>,
}

impl Firewall {
    pub fn ok() -> Self {
        Self {
            blocks: false,
            hint: None,
        }
    }
}

/// The system-specific side: what the machine has and how a setting is read and written. Every call is bounded by the
/// implementation (programs run with a timeout).
pub trait Host {
    /// The interfaces that face the local network, Ethernet and Wi-Fi first.
    fn lans(&self) -> Vec<Lan>;
    /// The TUN devices of the proxy's engine (`anxtun*`, the adapter `AnixOps Net`).
    fn tunnels(&self) -> Vec<String>;
    /// The settings the gateway wants for these interfaces.
    fn wants(&self, lans: &[String], tunnels: &[String]) -> Vec<Want>;
    fn read(&self, target: &str) -> Option<String>;
    fn write(&self, target: &str, value: &str) -> Result<(), String>;
    /// Installs the source filter where the system has one; answers whether there is something to remove again.
    fn install_filter(&self, lans: &[String], tunnels: &[String]) -> Result<bool, String>;
    fn remove_filter(&self) -> Result<(), String>;
    /// Removes a filter left behind with no restore file to say so (a persistent filter that outlived the file). Only
    /// called when no gateway is applied and no file is waiting; most systems have nothing to do.
    fn clear_stale_filter(&self) -> Result<(), String> {
        Ok(())
    }
    /// Whether the machine's own firewall may drop what is forwarded between `lans` and `tunnels`.
    fn firewall(&self, lans: &[String], tunnels: &[String]) -> Firewall;
    /// Whether this process may change the settings at all.
    fn privileged(&self) -> bool;
    /// The machine-wide forwarding setting, where the system has one that a program elsewhere may switch on for all
    /// interfaces at once.
    fn global_forwarding(&self) -> Option<String> {
        None
    }
    /// Whether `target` is an interface's forwarding switch (the kind the machine-wide setting also sets).
    fn is_interface_forwarding(&self, target: &str) -> bool {
        target.ends_with("/forwarding")
    }
}

/// The LAN interfaces and the TUN devices whose forwarding the firewall check asks about.
pub type FirewallQuestion = (Vec<String>, Vec<String>);

/// What the page needs to know about the gateway, as `gateway_status` answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub on: bool,
    /// `None` when the switch may be used, else why not: `not_connected`, `needs_tun`, `no_privilege`.
    pub reason: Option<&'static str>,
    pub lan_addresses: Vec<String>,
    pub forwarding: &'static str,
    pub firewall: Firewall,
    /// Why the gateway was turned off by itself since it was last on: `settings_changed` (a forwarding setting of a local
    /// interface was changed by something else; the gateway is not applied again against it).
    pub ended: Option<&'static str>,
}

impl Status {
    pub fn to_json(&self) -> Value {
        json!({
            "on": self.on,
            "available": self.reason.is_none(),
            "reason": self.reason,
            "lanAddresses": self.lan_addresses,
            "dns": DNS_SERVER,
            "forwarding": self.forwarding,
            "firewall": if self.firewall.blocks { "may_block" } else { "ok" },
            "firewallHint": self.firewall.hint,
            "ended": self.ended,
        })
    }
}

/// What the gateway needs of the connection: a connected engine, in TUN mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conditions {
    pub connected: bool,
    pub tun: bool,
}

impl Conditions {
    /// Why the gateway cannot be on, `None` when it can.
    pub fn reason(self, privileged: bool) -> Option<&'static str> {
        if !self.connected {
            Some("not_connected")
        } else if !self.tun {
            Some("needs_tun")
        } else if !privileged {
            Some("no_privilege")
        } else {
            None
        }
    }
}

/// What is applied now.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Applied {
    restore: Restore,
    lans: Vec<String>,
    tunnels: Vec<String>,
}

/// The gateway of one core: in memory only, with the restore file beside the data.
pub struct Gateway {
    dir: PathBuf,
    applied: Option<Applied>,
    /// Why it went off by itself the last time ([`Status::ended`]); cleared when it is turned on or off by the user.
    ended: Option<&'static str>,
}

impl Gateway {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            applied: None,
            ended: None,
        }
    }

    pub fn is_on(&self) -> bool {
        self.applied.is_some()
    }

    fn restore_path(&self) -> PathBuf {
        self.dir.join(RESTORE_FILE)
    }

    /// Turns the gateway on: the source filter first, so that nothing is forwarded unfiltered, then the forwarding
    /// settings. Whatever fails goes back before the refusal is returned.
    pub fn enable(&mut self, host: &dyn Host) -> Result<(), String> {
        if self.applied.is_some() {
            return Ok(());
        }
        self.ended = None;
        // A file left by a crash is put back first, so that "what it was" is never what an earlier run set.
        self.recover(host)?;
        let lans = host.lans();
        let tunnels = host.tunnels();
        let lan_names: Vec<String> = lans.iter().map(|lan| lan.name.clone()).collect();
        if lan_names.is_empty() {
            return Err(refusal::coded(
                "error.gateway_no_lan",
                "no network interface with a private IPv4 address was found",
            ));
        }
        if tunnels.is_empty() {
            return Err(refusal::coded(
                "error.gateway_no_tunnel",
                "the TUN device is not up",
            ));
        }
        let changes = plan_changes(host, &lan_names, &tunnels)?;
        let mut restore = Restore {
            version: RESTORE_VERSION,
            changes,
            filter: true,
            global_forwarding: host.global_forwarding(),
        };
        // Written before the first change: a crash from here on is recoverable.
        write_restore(&self.restore_path(), &restore)?;
        let started = host
            .install_filter(&lan_names, &tunnels)
            .map(|installed| {
                restore.filter = installed;
            })
            .and_then(|()| {
                for change in &restore.changes {
                    host.write(&change.target, &change.after)?;
                }
                Ok(())
            });
        if let Err(error) = started {
            // The file still says the filter may be there: it is removed as the file's own undo does.
            let _ = undo(host, &restore);
            let _ = fs::remove_file(self.restore_path());
            return Err(refusal::coded(
                "error.gateway_failed",
                format!("gateway mode could not be turned on: {error}"),
            ));
        }
        // The file now matches what was really installed (the filter may not exist on this system).
        write_restore(&self.restore_path(), &restore)?;
        self.applied = Some(Applied {
            restore,
            lans: lan_names,
            tunnels,
        });
        Ok(())
    }

    /// Puts everything back. Nothing to undo is not an error. A step that fails leaves the restore file, which the
    /// next [`Gateway::recover`] takes up again.
    pub fn disable(&mut self, host: &dyn Host) -> Result<(), String> {
        self.ended = None;
        self.disable_inner(host)
    }

    fn disable_inner(&mut self, host: &dyn Host) -> Result<(), String> {
        let Some(applied) = self.applied.take() else {
            return self.recover(host);
        };
        match undo(host, &applied.restore) {
            Ok(()) => {
                let _ = fs::remove_file(self.restore_path());
                Ok(())
            }
            Err(error) => Err(refusal::coded(
                "error.gateway_failed",
                format!("gateway mode could not be fully turned off: {error}"),
            )),
        }
    }

    /// Puts back what a run that did not end cleanly left: the file's settings and the filter. A missing file is
    /// nothing to do; an unreadable one is removed (it could be restored by nothing).
    pub fn recover(&mut self, host: &dyn Host) -> Result<(), String> {
        if self.applied.is_some() {
            return Ok(());
        }
        let path = self.restore_path();
        let Ok(text) = fs::read_to_string(&path) else {
            // No file: whatever persistent filter is still there belongs to no gateway.
            let _ = host.clear_stale_filter();
            return Ok(());
        };
        let Ok(restore) = serde_json::from_str::<Restore>(&text) else {
            let _ = fs::remove_file(&path);
            let _ = host.clear_stale_filter();
            return Ok(());
        };
        undo(host, &restore)?;
        let _ = fs::remove_file(&path);
        Ok(())
    }

    /// Whether a restore file is waiting to be taken up.
    pub fn leftovers(&self) -> bool {
        self.restore_path().exists()
    }

    /// While on: whether the interfaces and settings are still what was applied. A different set of local interfaces
    /// (the user changed network) or a TUN device made again (its settings are back at the defaults) applies the
    /// gateway anew; the TUN device gone ends it. A forwarding setting of a local interface that something else
    /// changed ends it too, with the reason in [`Status::ended`]: applying it again every few seconds would fight
    /// that program. Answers whether it is still on.
    pub fn keep(&mut self, host: &dyn Host) -> Result<bool, String> {
        let Some(applied) = self.applied.clone() else {
            return Ok(false);
        };
        let lans: Vec<String> = host.lans().into_iter().map(|lan| lan.name).collect();
        let tunnels = host.tunnels();
        let same_devices = lans == applied.lans && tunnels == applied.tunnels;
        let tunnel_targets: Vec<String> = host
            .wants(&[], &applied.tunnels)
            .into_iter()
            .map(|want| want.target)
            .collect();
        let drifted = |own_tunnel: bool| {
            applied.restore.changes.iter().any(|change| {
                tunnel_targets.contains(&change.target) == own_tunnel
                    && host.read(&change.target).as_deref() != Some(change.after.as_str())
            })
        };
        if same_devices && drifted(false) {
            self.disable_inner(host)?;
            self.ended = Some("settings_changed");
            return Ok(false);
        }
        if same_devices && !drifted(true) {
            return Ok(true);
        }
        self.disable_inner(host)?;
        if lans.is_empty() || tunnels.is_empty() {
            return Ok(false);
        }
        self.enable(host)?;
        Ok(true)
    }

    /// The page's view.
    pub fn status(&self, host: &dyn Host, conditions: Conditions) -> Status {
        let (mut status, ask) = self.status_without_firewall(host, conditions);
        if let Some((lans, tunnels)) = ask {
            status.firewall = host.firewall(&lans, &tunnels);
        }
        status
    }

    /// The page's view without the firewall check, which runs the machine's firewall tools and can take seconds: the
    /// caller that holds the gateway's lock lets go of it and then asks `host.firewall` with the interfaces returned
    /// (`None` when there is nothing to ask).
    pub fn status_without_firewall(
        &self,
        host: &dyn Host,
        conditions: Conditions,
    ) -> (Status, Option<FirewallQuestion>) {
        let privileged = host.privileged();
        let reason = conditions.reason(privileged);
        let lans = host.lans();
        let tunnels = host.tunnels();
        let lan_names: Vec<String> = lans.iter().map(|lan| lan.name.clone()).collect();
        let forwarding = match &self.applied {
            Some(applied) => {
                let all_on = applied
                    .restore
                    .changes
                    .iter()
                    .filter(|change| change.after == "1" || change.after == "Enabled")
                    .all(|change| {
                        host.read(&change.target).as_deref() == Some(change.after.as_str())
                    });
                if all_on {
                    "on"
                } else {
                    "off"
                }
            }
            None => "off",
        };
        let ask = (self.applied.is_some() && !lan_names.is_empty() && !tunnels.is_empty())
            .then_some((lan_names, tunnels));
        let status = Status {
            on: self.applied.is_some(),
            reason,
            lan_addresses: lan_addresses(&lans),
            forwarding,
            firewall: Firewall::ok(),
            ended: if self.applied.is_some() {
                None
            } else {
                self.ended
            },
        };
        (status, ask)
    }
}

/// What each wanted setting is now, and the changes that are really needed (a setting that is already what is wanted,
/// or that `only_from` keeps out, is not recorded and so never restored).
pub fn plan_changes(
    host: &dyn Host,
    lans: &[String],
    tunnels: &[String],
) -> Result<Vec<Change>, String> {
    let mut changes: Vec<Change> = Vec::new();
    for want in host.wants(lans, tunnels) {
        if changes.iter().any(|change| change.target == want.target) {
            continue;
        }
        let Some(before) = host.read(&want.target) else {
            return Err(refusal::coded(
                "error.gateway_failed",
                format!("the setting {} cannot be read", want.target),
            ));
        };
        if before == want.after {
            continue;
        }
        if want.only_from.as_ref().is_some_and(|only| *only != before) {
            continue;
        }
        changes.push(Change {
            target: want.target,
            before,
            after: want.after,
        });
    }
    Ok(changes)
}

/// Puts the settings back, in the reverse order, each only if it is still what the gateway set; then removes the
/// filter. Every step is tried; the first error is returned.
pub fn undo(host: &dyn Host, restore: &Restore) -> Result<(), String> {
    let mut first: Option<String> = None;
    // The machine-wide setting was switched on by someone else meanwhile (it sets every interface): the interfaces'
    // forwarding is theirs now and stays.
    let global_changed = restore
        .global_forwarding
        .as_ref()
        .is_some_and(|before| host.global_forwarding().is_some_and(|now| now != *before));
    // Whether every forwarding setting is confirmed back to what it was: only then is the filter let go. A write that
    // failed, or a setting left on because the machine-wide switch is someone else's now, keeps the filter in place
    // (fail closed: forwarding that is still on stays limited to the LAN and the tunnel).
    let mut settled = true;
    for change in restore.changes.iter().rev() {
        if global_changed && host.is_interface_forwarding(&change.target) {
            settled = false;
            continue;
        }
        if host.read(&change.target).as_deref() == Some(change.after.as_str()) {
            match host.write(&change.target, &change.before) {
                Ok(()) => {
                    if host.read(&change.target).as_deref() != Some(change.before.as_str()) {
                        settled = false;
                    }
                }
                Err(error) => {
                    settled = false;
                    first.get_or_insert(error);
                }
            }
        }
    }
    if restore.filter {
        if settled {
            if let Err(error) = host.remove_filter() {
                first.get_or_insert(error);
            }
        } else {
            first.get_or_insert_with(|| {
                "forwarding could not be put back everywhere, so the filter stays".to_string()
            });
        }
    }
    first.map_or(Ok(()), Err)
}

/// Writes the restore file through a temporary one, so that a crash never leaves half of it. Private to the owner.
fn write_restore(path: &Path, restore: &Restore) -> Result<(), String> {
    let text = serde_json::to_string_pretty(restore).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temporary).map_err(|error| {
        refusal::coded(
            "error.gateway_failed",
            format!("the restore file could not be written: {error}"),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    }
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| {
            refusal::coded(
                "error.gateway_failed",
                format!("the restore file could not be written: {error}"),
            )
        })?;
    drop(file);
    fs::rename(&temporary, path).map_err(|error| {
        refusal::coded(
            "error.gateway_failed",
            format!("the restore file could not be written: {error}"),
        )
    })
}

/// Whether the text of `nft list ruleset` has a forward chain of another table (not `own_table`) that drops what is
/// forwarded: a policy of drop, or a policy of accept whose last rule is an unconditional drop or reject (how
/// firewalld's nftables backend ends `filter_FORWARD`). iptables-nft and ufw show up this way too.
pub fn nft_forward_drops(ruleset: &str, own_table: &str) -> bool {
    let mut table = String::new();
    let mut in_forward = false;
    let mut last_rule = "";
    for line in ruleset.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("table ") {
            table = trimmed.trim_end_matches('{').trim().to_string();
            in_forward = false;
        } else if trimmed.starts_with("chain ") {
            in_forward = false;
        } else if trimmed.starts_with("type filter hook forward") {
            in_forward = true;
            last_rule = "";
            if !table.ends_with(own_table) && trimmed.contains("policy drop") {
                return true;
            }
        } else if in_forward && trimmed == "}" {
            in_forward = false;
            if !table.ends_with(own_table) && ends_the_chain(last_rule) {
                return true;
            }
        } else if in_forward && !trimmed.is_empty() {
            last_rule = trimmed;
        }
    }
    false
}

/// Whether a rule matches nothing and then drops or rejects (`drop`, `counter packets 3 bytes 8 drop`, `reject with
/// icmpx admin-prohibited`).
fn ends_the_chain(rule: &str) -> bool {
    let mut words = rule.split_whitespace().peekable();
    if words.peek() == Some(&"counter") {
        words.next();
        if words.peek() == Some(&"packets") {
            // `packets N bytes M`
            words.nth(3);
        }
    }
    matches!(words.next(), Some("drop" | "reject"))
}

/// Whether the text of `iptables -S FORWARD` says the policy is DROP (legacy iptables, and Docker's).
pub fn iptables_forward_drops(listing: &str) -> bool {
    listing
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("-P FORWARD DROP"))
}

/// Which tool manages the machine's firewall, for the wording of the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirewallTool {
    Ufw,
    Firewalld,
    Other,
}

/// The command that lets the forwarded packets through between every local-network interface the gateway serves
/// (`lans`: the ones it enabled forwarding on, not only the default-route one) and `tunnel`, for the user to run: never
/// run by the program. One pair of rules per interface, so a host with several network cards names each of them.
pub fn firewall_hint(tool: FirewallTool, lans: &[String], tunnel: &str) -> String {
    let commands: Vec<String> = lans
        .iter()
        .flat_map(|lan| match tool {
            FirewallTool::Ufw => [
                format!("sudo ufw route allow in on {lan} out on {tunnel}"),
                format!("sudo ufw route allow in on {tunnel} out on {lan}"),
            ],
            FirewallTool::Firewalld => [
                format!("sudo firewall-cmd --direct --add-rule ipv4 filter FORWARD 0 -i {lan} -o {tunnel} -j ACCEPT"),
                format!("sudo firewall-cmd --direct --add-rule ipv4 filter FORWARD 0 -i {tunnel} -o {lan} -j ACCEPT"),
            ],
            FirewallTool::Other => [
                format!("sudo iptables -I FORWARD -i {lan} -o {tunnel} -j ACCEPT"),
                format!("sudo iptables -I FORWARD -i {tunnel} -o {lan} -j ACCEPT"),
            ],
        })
        .collect();
    commands.join(" && ")
}

/// The firewall verdict from what the machine's tools said. `nft`, `iptables`: the texts of `nft list ruleset` and
/// `iptables -S FORWARD`; `ufw`: `ufw status` says active; `firewalld`: `firewall-cmd --state` says running.
pub fn detect_firewall(
    nft: Option<&str>,
    iptables: Option<&str>,
    ufw_active: bool,
    firewalld_running: bool,
    own_table: &str,
    lans: &[String],
    tunnel: &str,
) -> Firewall {
    // firewalld forwards only what its policies allow (a final reject in `filter_FORWARD` of its table, or in the
    // iptables backend); a machine where it runs is reported as possibly blocking whatever the rules look like.
    let drops = firewalld_running
        || nft.is_some_and(|text| nft_forward_drops(text, own_table))
        || iptables.is_some_and(iptables_forward_drops);
    if !drops {
        return Firewall::ok();
    }
    let tool = if ufw_active {
        FirewallTool::Ufw
    } else if firewalld_running {
        FirewallTool::Firewalld
    } else {
        FirewallTool::Other
    };
    Firewall {
        blocks: true,
        hint: Some(firewall_hint(tool, lans, tunnel)),
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A host for tests: settings in memory, every write recorded.
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    pub struct Fake {
        pub settings: RefCell<BTreeMap<String, String>>,
        pub writes: RefCell<Vec<(String, String)>>,
        pub filter: RefCell<bool>,
        pub fail_write: RefCell<Option<String>>,
        pub lans: RefCell<Vec<Lan>>,
        pub tunnels: RefCell<Vec<String>>,
        pub global: RefCell<Option<String>>,
        /// Writes of the value "0" (putting forwarding back) fail.
        pub fail_restore: RefCell<bool>,
    }

    impl Fake {
        pub fn new() -> Self {
            let settings = [
                ("eth0:forwarding", "0"),
                ("eth0:rp_filter", "1"),
                ("tun0:forwarding", "0"),
                ("tun0:rp_filter", "0"),
            ]
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
            Self {
                settings: RefCell::new(settings),
                writes: RefCell::new(Vec::new()),
                filter: RefCell::new(false),
                fail_write: RefCell::new(None),
                lans: RefCell::new(vec![Lan {
                    name: "eth0".into(),
                    addresses: vec!["192.168.1.10".parse().unwrap()],
                }]),
                tunnels: RefCell::new(vec!["tun0".into()]),
                global: RefCell::new(Some("0".into())),
                fail_restore: RefCell::new(false),
            }
        }

        pub fn get(&self, target: &str) -> String {
            self.settings.borrow()[target].clone()
        }
    }

    impl Host for Fake {
        fn lans(&self) -> Vec<Lan> {
            self.lans.borrow().clone()
        }
        fn tunnels(&self) -> Vec<String> {
            self.tunnels.borrow().clone()
        }
        fn wants(&self, lans: &[String], tunnels: &[String]) -> Vec<Want> {
            lans.iter()
                .chain(tunnels.iter())
                .flat_map(|name| {
                    [
                        Want {
                            target: format!("{name}:forwarding"),
                            after: "1".into(),
                            only_from: None,
                        },
                        Want {
                            target: format!("{name}:rp_filter"),
                            after: "2".into(),
                            only_from: Some("1".into()),
                        },
                    ]
                })
                .collect()
        }
        fn read(&self, target: &str) -> Option<String> {
            self.settings.borrow().get(target).cloned()
        }
        fn write(&self, target: &str, value: &str) -> Result<(), String> {
            if let Some(error) = self.fail_write.borrow().clone() {
                if value == "1" && target.starts_with("tun0") {
                    return Err(error);
                }
            }
            if *self.fail_restore.borrow() && value == "0" {
                return Err("restore refused".into());
            }
            self.writes
                .borrow_mut()
                .push((target.to_string(), value.to_string()));
            self.settings
                .borrow_mut()
                .insert(target.to_string(), value.to_string());
            Ok(())
        }
        fn install_filter(&self, _: &[String], _: &[String]) -> Result<bool, String> {
            *self.filter.borrow_mut() = true;
            Ok(true)
        }
        fn remove_filter(&self) -> Result<(), String> {
            *self.filter.borrow_mut() = false;
            Ok(())
        }
        fn firewall(&self, _: &[String], _: &[String]) -> Firewall {
            Firewall::ok()
        }
        fn privileged(&self) -> bool {
            true
        }
        fn global_forwarding(&self) -> Option<String> {
            self.global.borrow().clone()
        }
        fn is_interface_forwarding(&self, target: &str) -> bool {
            target.ends_with(":forwarding")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("anixops-gateway-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_rfc1918_is_private() {
        for yes in ["10.0.0.1", "172.16.0.1", "172.31.255.254", "192.168.1.1"] {
            assert!(is_private_ipv4(yes.parse().unwrap()), "{yes}");
        }
        // The tunnel's 198.18/15, shared CGNAT space, link-local, loopback and public addresses are not.
        for no in [
            "198.18.0.1",
            "198.19.1.1",
            "100.64.0.1",
            "169.254.1.1",
            "127.0.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "8.8.8.8",
            "192.169.0.1",
        ] {
            assert!(!is_private_ipv4(no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn the_addresses_shown_are_private_and_listed_once() {
        let lans = vec![
            Lan {
                name: "enp3s0".into(),
                addresses: vec!["192.168.1.10".parse().unwrap(), "8.8.8.8".parse().unwrap()],
            },
            Lan {
                name: "wlan0".into(),
                addresses: vec!["192.168.1.10".parse().unwrap(), "10.0.0.5".parse().unwrap()],
            },
        ];
        assert_eq!(lan_addresses(&lans), ["192.168.1.10", "10.0.0.5"]);
    }

    #[test]
    fn on_sets_per_interface_forwarding_and_off_puts_everything_back() {
        let dir = folder("roundtrip");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        assert!(gateway.is_on());
        assert!(*host.filter.borrow(), "the source filter comes first");
        assert_eq!(host.get("eth0:forwarding"), "1");
        assert_eq!(host.get("tun0:forwarding"), "1");
        // Strict reverse path filtering becomes loose; one that was off is left off.
        assert_eq!(host.get("eth0:rp_filter"), "2");
        assert_eq!(host.get("tun0:rp_filter"), "0");
        // The restore file names what it changed, with what it was.
        let file: Restore =
            serde_json::from_str(&fs::read_to_string(dir.join(RESTORE_FILE)).unwrap()).unwrap();
        assert!(file.filter);
        assert_eq!(
            file.changes,
            vec![
                Change {
                    target: "eth0:forwarding".into(),
                    before: "0".into(),
                    after: "1".into()
                },
                Change {
                    target: "eth0:rp_filter".into(),
                    before: "1".into(),
                    after: "2".into()
                },
                Change {
                    target: "tun0:forwarding".into(),
                    before: "0".into(),
                    after: "1".into()
                },
            ]
        );
        gateway.disable(&host).unwrap();
        assert!(!gateway.is_on());
        assert_eq!(host.get("eth0:forwarding"), "0");
        assert_eq!(host.get("eth0:rp_filter"), "1");
        assert_eq!(host.get("tun0:forwarding"), "0");
        assert!(!*host.filter.borrow());
        assert!(!dir.join(RESTORE_FILE).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_forwarding_setting_that_was_on_already_is_not_touched() {
        let dir = folder("already");
        let host = Fake::new();
        host.settings
            .borrow_mut()
            .insert("eth0:forwarding".into(), "1".into());
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        assert!(host
            .writes
            .borrow()
            .iter()
            .all(|(target, _)| target != "eth0:forwarding"));
        gateway.disable(&host).unwrap();
        assert_eq!(host.get("eth0:forwarding"), "1", "left as the user had it");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_setting_someone_else_changed_meanwhile_is_not_restored_over_them() {
        let dir = folder("others");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        host.settings
            .borrow_mut()
            .insert("eth0:rp_filter".into(), "0".into());
        gateway.disable(&host).unwrap();
        assert_eq!(host.get("eth0:rp_filter"), "0");
        assert_eq!(host.get("eth0:forwarding"), "0");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failure_while_turning_on_goes_back_and_says_so_coded() {
        let dir = folder("failure");
        let host = Fake::new();
        *host.fail_write.borrow_mut() = Some("permission denied".into());
        let mut gateway = Gateway::new(dir.clone());
        let error = gateway.enable(&host).unwrap_err();
        assert!(error.starts_with("error.gateway_failed: "), "{error}");
        assert!(!gateway.is_on());
        assert_eq!(host.get("eth0:forwarding"), "0");
        assert_eq!(host.get("eth0:rp_filter"), "1");
        assert!(!*host.filter.borrow());
        assert!(!dir.join(RESTORE_FILE).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_crash_is_recovered_from_the_file_and_recovering_twice_is_harmless() {
        let dir = folder("crash");
        let host = Fake::new();
        let mut first = Gateway::new(dir.clone());
        first.enable(&host).unwrap();
        // The process dies: a new one starts with the settings as they were left.
        drop(first);
        assert_eq!(host.get("eth0:forwarding"), "1");
        let mut second = Gateway::new(dir.clone());
        assert!(second.leftovers());
        second.recover(&host).unwrap();
        assert_eq!(host.get("eth0:forwarding"), "0");
        assert_eq!(host.get("eth0:rp_filter"), "1");
        assert!(!*host.filter.borrow());
        assert!(!second.leftovers());
        let writes = host.writes.borrow().len();
        second.recover(&host).unwrap();
        assert_eq!(
            host.writes.borrow().len(),
            writes,
            "nothing more is written"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unreadable_restore_file_is_dropped() {
        let dir = folder("garbage");
        fs::write(dir.join(RESTORE_FILE), "not json").unwrap();
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.recover(&host).unwrap();
        assert!(!gateway.leftovers());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn turning_on_needs_a_lan_and_a_tunnel() {
        let dir = folder("needs");
        let host = Fake::new();
        host.lans.borrow_mut().clear();
        let mut gateway = Gateway::new(dir.clone());
        let error = gateway.enable(&host).unwrap_err();
        assert!(error.starts_with("error.gateway_no_lan: "), "{error}");
        host.lans.borrow_mut().push(Lan {
            name: "eth0".into(),
            addresses: vec!["10.0.0.2".parse().unwrap()],
        });
        host.tunnels.borrow_mut().clear();
        let error = gateway.enable(&host).unwrap_err();
        assert!(error.starts_with("error.gateway_no_tunnel: "), "{error}");
        assert!(host.writes.borrow().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_tunnel_made_again_is_set_up_again_and_a_vanished_one_ends_the_gateway() {
        let dir = folder("keep");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        assert!(gateway.keep(&host).unwrap());
        // The device is made again and starts with its defaults.
        host.settings
            .borrow_mut()
            .insert("tun0:forwarding".into(), "0".into());
        assert!(gateway.keep(&host).unwrap());
        assert_eq!(host.get("tun0:forwarding"), "1");
        // The device is gone.
        host.tunnels.borrow_mut().clear();
        assert!(!gateway.keep(&host).unwrap());
        assert!(!gateway.is_on());
        assert_eq!(host.get("eth0:forwarding"), "0");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_setting_of_a_local_interface_changed_by_others_ends_the_gateway_with_a_reason() {
        let dir = folder("outside");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        let conditions = Conditions {
            connected: true,
            tun: true,
        };
        assert_eq!(gateway.status(&host, conditions).ended, None);
        // Something else (NetworkManager, the user) switches forwarding off on the local interface.
        host.settings
            .borrow_mut()
            .insert("eth0:forwarding".into(), "0".into());
        let writes = host.writes.borrow().len();
        assert!(!gateway.keep(&host).unwrap());
        assert!(!gateway.is_on());
        assert!(!*host.filter.borrow(), "the filter went with it");
        assert_eq!(
            gateway.status(&host, conditions).ended,
            Some("settings_changed")
        );
        assert_eq!(
            gateway.status(&host, conditions).to_json()["ended"],
            "settings_changed"
        );
        // It is not applied again behind the other program's back: later checks write nothing.
        let after = host.writes.borrow().len();
        assert!(after > writes);
        assert!(!gateway.keep(&host).unwrap());
        assert_eq!(host.writes.borrow().len(), after);
        // Turning it on again clears the reason.
        gateway.enable(&host).unwrap();
        assert_eq!(gateway.status(&host, conditions).ended, None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn forwarding_someone_else_turned_on_for_the_whole_machine_is_not_switched_back() {
        let dir = folder("docker");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        let file: Restore =
            serde_json::from_str(&fs::read_to_string(dir.join(RESTORE_FILE)).unwrap()).unwrap();
        assert_eq!(file.global_forwarding.as_deref(), Some("0"));
        // Docker switches the machine-wide setting on, which sets every interface.
        *host.global.borrow_mut() = Some("1".into());
        // The forwarding stays on (it is theirs now), so the filter stays too and the turn-off says so.
        assert!(gateway.disable(&host).is_err());
        assert_eq!(
            host.get("eth0:forwarding"),
            "1",
            "left on: it is theirs now"
        );
        assert_eq!(host.get("tun0:forwarding"), "1");
        // The reverse path filter has nothing to do with it and goes back.
        assert_eq!(host.get("eth0:rp_filter"), "1");
        assert!(*host.filter.borrow(), "forwarding is still on: fail closed");
        // Once the machine-wide switch is off again the next attempt puts everything back, the filter last.
        *host.global.borrow_mut() = Some("0".into());
        gateway.disable(&host).unwrap();
        assert_eq!(host.get("eth0:forwarding"), "0");
        assert!(!*host.filter.borrow());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_filter_stays_while_a_forwarding_setting_could_not_be_put_back() {
        let dir = folder("failed-restore");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        gateway.enable(&host).unwrap();
        *host.fail_restore.borrow_mut() = true;
        let error = gateway.disable(&host).unwrap_err();
        assert!(error.starts_with("error.gateway_failed: "), "{error}");
        assert!(*host.filter.borrow(), "forwarding is still on: fail closed");
        assert!(
            dir.join(RESTORE_FILE).exists(),
            "the file keeps the filter's undo"
        );
        // The next start takes the file up again and, with the writes working, ends with the filter gone.
        *host.fail_restore.borrow_mut() = false;
        let mut next = Gateway::new(dir.clone());
        next.recover(&host).unwrap();
        assert_eq!(host.get("eth0:forwarding"), "0");
        assert!(!*host.filter.borrow());
        assert!(!dir.join(RESTORE_FILE).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_switch_is_available_only_connected_in_tun_mode_with_the_right_to_change_settings() {
        let can = |connected, tun, privileged| Conditions { connected, tun }.reason(privileged);
        assert_eq!(can(false, true, true), Some("not_connected"));
        assert_eq!(can(false, false, true), Some("not_connected"));
        assert_eq!(can(true, false, true), Some("needs_tun"));
        assert_eq!(can(true, true, false), Some("no_privilege"));
        assert_eq!(can(true, true, true), None);
    }

    #[test]
    fn the_status_is_shaped_for_the_pages() {
        let dir = folder("status");
        let host = Fake::new();
        let mut gateway = Gateway::new(dir.clone());
        let off = gateway
            .status(
                &host,
                Conditions {
                    connected: true,
                    tun: true,
                },
            )
            .to_json();
        assert_eq!(off["on"], false);
        assert_eq!(off["available"], true);
        assert_eq!(off["reason"], Value::Null);
        assert_eq!(off["dns"], "198.18.0.2");
        assert_eq!(off["lanAddresses"], json!(["192.168.1.10"]));
        assert_eq!(off["forwarding"], "off");
        gateway.enable(&host).unwrap();
        let on = gateway
            .status(
                &host,
                Conditions {
                    connected: true,
                    tun: true,
                },
            )
            .to_json();
        assert_eq!(on["on"], true);
        assert_eq!(on["forwarding"], "on");
        assert_eq!(on["firewall"], "ok");
        let blocked = gateway
            .status(
                &host,
                Conditions {
                    connected: true,
                    tun: false,
                },
            )
            .to_json();
        assert_eq!(blocked["available"], false);
        assert_eq!(blocked["reason"], "needs_tun");
        fs::remove_dir_all(dir).unwrap();
    }

    const NFT_DROP: &str = "table ip filter {\n\tchain FORWARD {\n\t\ttype filter hook forward priority filter; policy drop;\n\t}\n}\n";
    const NFT_ACCEPT: &str = "table inet other {\n\tchain forward {\n\t\ttype filter hook forward priority filter; policy accept;\n\t}\n}\n";
    const NFT_OWN_ONLY: &str = "table ip anixops_net_gateway {\n\tchain forward {\n\t\ttype filter hook forward priority -10; policy drop;\n\t}\n}\n";

    #[test]
    fn a_dropping_forward_policy_of_another_table_is_found_and_ours_is_not() {
        assert!(nft_forward_drops(NFT_DROP, "anixops_net_gateway"));
        assert!(!nft_forward_drops(NFT_ACCEPT, "anixops_net_gateway"));
        assert!(!nft_forward_drops(NFT_OWN_ONLY, "anixops_net_gateway"));
        assert!(nft_forward_drops(
            &format!("{NFT_OWN_ONLY}{NFT_DROP}"),
            "anixops_net_gateway"
        ));
        assert!(iptables_forward_drops("-P INPUT ACCEPT\n-P FORWARD DROP\n"));
        assert!(!iptables_forward_drops("-P FORWARD ACCEPT\n"));
    }

    /// firewalld's nftables backend: the base chain accepts by policy and ends in a reject.
    const NFT_FIREWALLD: &str = "table inet firewalld {\n\tchain filter_FORWARD {\n\t\ttype filter hook forward priority filter + 10; policy accept;\n\t\tct state { established, related } accept\n\t\tct status dnat accept\n\t\tiifname \"lo\" accept\n\t\tjump filter_FORWARD_POLICIES_pre\n\t\treject with icmpx admin-prohibited\n\t}\n}\n";
    const NFT_OWN_REJECT: &str = "table ip anixops_net_gateway {\n\tchain forward {\n\t\ttype filter hook forward priority -10; policy accept;\n\t\tiifname \"eth0\" oifname \"anxtun0\" counter packets 3 bytes 180 drop\n\t}\n}\n";

    #[test]
    fn a_forward_chain_that_ends_in_a_reject_or_drop_blocks_even_with_an_accept_policy() {
        // firewalld (nftables backend): policy accept, final reject.
        assert!(nft_forward_drops(NFT_FIREWALLD, "anixops_net_gateway"));
        // A closing counted drop is the same; a drop that matches something first is not terminal.
        let counted = NFT_FIREWALLD.replace(
            "reject with icmpx admin-prohibited",
            "counter packets 4 bytes 336 drop",
        );
        assert!(nft_forward_drops(&counted, "anixops_net_gateway"));
        let matched = NFT_FIREWALLD.replace(
            "reject with icmpx admin-prohibited",
            "iifname \"docker0\" drop",
        );
        assert!(!nft_forward_drops(&matched, "anixops_net_gateway"));
        // The program's own table never counts, however it ends.
        assert!(!nft_forward_drops(NFT_OWN_REJECT, "anixops_net_gateway"));
        let own_final = NFT_OWN_REJECT.replace("iifname \"eth0\" oifname \"anxtun0\" ", "");
        assert!(!nft_forward_drops(&own_final, "anixops_net_gateway"));
    }

    #[test]
    fn a_running_firewalld_is_reported_whatever_its_rules_look_like() {
        let lans = vec!["eth0".to_string()];
        let from_rules = detect_firewall(
            Some(NFT_FIREWALLD),
            None,
            false,
            true,
            "anixops_net_gateway",
            &lans,
            "anxtun0",
        );
        assert!(from_rules.blocks);
        assert!(from_rules
            .hint
            .as_deref()
            .unwrap()
            .starts_with("sudo firewall-cmd --direct"));
        // Its rules could not be listed (iptables backend, no nft): still reported.
        let unlisted = detect_firewall(None, None, false, true, "t", &lans, "anxtun0");
        assert!(unlisted.blocks);
        assert!(unlisted.hint.unwrap().contains("-i eth0 -o anxtun0"));
    }

    #[test]
    fn the_hint_names_every_lan_interface_the_gateway_serves() {
        let lans = vec!["enp3s0".to_string(), "wlan0".to_string()];
        let hint = firewall_hint(FirewallTool::Other, &lans, "anxtun0");
        for lan in ["enp3s0", "wlan0"] {
            assert!(hint.contains(&format!("-i {lan} -o anxtun0")));
            assert!(hint.contains(&format!("-i anxtun0 -o {lan}")));
        }
        assert_eq!(hint.matches("sudo iptables").count(), 4);
    }

    #[test]
    fn the_hint_names_the_tool_the_machine_uses_and_is_never_run() {
        let lans = vec!["eth0".to_string()];
        let ufw = detect_firewall(Some(NFT_DROP), None, true, false, "t", &lans, "anxtun0");
        assert!(ufw.blocks);
        assert_eq!(
            ufw.hint.as_deref(),
            Some("sudo ufw route allow in on eth0 out on anxtun0 && sudo ufw route allow in on anxtun0 out on eth0")
        );
        let firewalld = detect_firewall(Some(NFT_DROP), None, false, true, "t", &lans, "anxtun0");
        assert!(firewalld
            .hint
            .unwrap()
            .starts_with("sudo firewall-cmd --direct"));
        let docker = detect_firewall(
            None,
            Some("-P FORWARD DROP"),
            false,
            false,
            "t",
            &lans,
            "anxtun0",
        );
        assert!(docker
            .hint
            .unwrap()
            .starts_with("sudo iptables -I FORWARD -i eth0 -o anxtun0"));
        assert_eq!(
            detect_firewall(
                Some(NFT_ACCEPT),
                Some("-P FORWARD ACCEPT"),
                true,
                false,
                "t",
                &lans,
                "anxtun0"
            ),
            Firewall::ok()
        );
    }
}
