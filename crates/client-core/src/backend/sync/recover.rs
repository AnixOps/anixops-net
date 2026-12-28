//! What applying synced records does when the engine does not start with them: the settings go back, the engine is
//! started again, and the same versions are not tried again in every round.

#[cfg(test)]
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::time::{Duration, Instant};

use client_sync::{Base, Record, Timestamp};
use desktop_mitm::sessions::CaptureCarry;

use super::super::{Backend, DnsPreset, LogLevel};
use super::snapshot::{self, DNS_FILE};

/// How long a version that stopped the engine is left alone. The cause may have been something else (a busy port),
/// so it is tried again eventually.
const HOLD_BACK: Duration = Duration::from_secs(60 * 60);

/// Kept in memory only: a restart of the client tries everything once more.
#[derive(Default)]
pub(in crate::backend) struct ApplyMemory {
    /// What capture was doing when a restart of the engine failed.
    pub(in crate::backend) interrupted: Option<CaptureCarry>,
    held_back: HashMap<String, (Timestamp, Instant)>,
}

impl ApplyMemory {
    /// The records to try now.
    pub(super) fn not_held_back<'a>(&mut self, records: &[&'a Record]) -> Vec<&'a Record> {
        self.held_back
            .retain(|_, (_, since)| since.elapsed() < HOLD_BACK);
        let held = |record: &Record| {
            let version = self.held_back.get(&record.id);
            version.is_some_and(|(clock, _)| *clock == record.clock)
        };
        records.iter().copied().filter(|r| !held(r)).collect()
    }

    pub(super) fn hold_back(&mut self, records: &[&Record]) {
        let now = Instant::now();
        for record in records {
            self.held_back
                .insert(record.id.clone(), (record.clock.clone(), now));
        }
    }
}

/// The synced settings that shape the engine's configuration, as they were before a batch of records.
pub(super) struct EngineSettings {
    preset: DnsPreset,
    block_quic: bool,
    dns: io::Result<Vec<u8>>,
}

impl Backend {
    /// Applies the rule records. When the engine stopped over them, the earlier rules are put back and it is
    /// started again. False when the records are not applied.
    pub(super) fn apply_rules_keeping_engine(
        &mut self,
        records: &[&Record],
        base: Option<&Base>,
    ) -> bool {
        let was_running = self.engine.is_running();
        let earlier = snapshot::read_optional(&self.my_rules_path());
        let held = self.apply_rules(records, base);
        if !was_running || self.engine.is_running() {
            return held;
        }
        self.log(LogLevel::Error, "the synced rules could not be started");
        self.sync_apply.hold_back(records);
        let restored = match earlier {
            Ok(Some(text)) => desktop_dns::rules::save(&self.my_rules_path(), &text).is_ok(),
            Ok(None) => remove_if_there(fs::remove_file(self.my_rules_path())),
            // Unreadable then, so nothing was written over it.
            Err(_) => true,
        };
        if !restored {
            self.log(
                LogLevel::Error,
                "the earlier rules could not be saved again",
            );
        }
        self.relaunch();
        false
    }

    pub(super) fn engine_settings(&self) -> EngineSettings {
        EngineSettings {
            preset: self.state.dns_preset,
            block_quic: self.state.block_quic,
            dns: fs::read(self.store.dir().join(DNS_FILE)),
        }
    }

    /// Puts the settings back as they were and starts the engine with them again: the failed start stopped it.
    /// Their records then read as not applied.
    pub(super) fn restore_engine_settings(&mut self, earlier: EngineSettings) {
        self.state.dns_preset = earlier.preset;
        self.state.block_quic = earlier.block_quic;
        let dns = match earlier.dns {
            Ok(bytes) => self.store.write_file(DNS_FILE, &bytes).is_ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                remove_if_there(fs::remove_file(self.store.dir().join(DNS_FILE)))
            }
            // Unreadable then, so nothing was written over it.
            Err(_) => true,
        };
        if !dns || self.save().is_err() {
            self.log(
                LogLevel::Error,
                "the earlier settings could not be saved again",
            );
        }
        self.relaunch();
    }

    /// Starts the engine again after a start failed, and capture with it if it was on.
    fn relaunch(&mut self) {
        if self.launch().is_err() {
            self.log(LogLevel::Error, "the engine could not be started again");
        } else if let Some(capture) = self.sync_apply.interrupted.take() {
            self.resume_capture(&capture);
        }
    }

    /// The configuration as sync sees it, for telling whether it changed.
    pub(crate) fn sync_view(&self) -> snapshot::Snapshot {
        self.sync_snapshot(None)
    }
}

fn remove_if_there(removed: io::Result<()>) -> bool {
    !matches!(removed, Err(error) if error.kind() != io::ErrorKind::NotFound)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn ids(records: &[&Record]) -> BTreeSet<String> {
        records.iter().map(|record| record.id.clone()).collect()
    }

    fn record(id: &str, ms: u64) -> Record {
        let text = format!(
            r#"{{"id":"{id}","kind":"setting","clock":{{"ms":{ms},"counter":0,"device":"a"}}}}"#
        );
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn a_version_that_stopped_the_engine_waits_and_a_newer_one_does_not() {
        let mut memory = ApplyMemory::default();
        let (old, other) = (record("x", 1), record("y", 1));
        memory.hold_back(&[&old]);
        assert_eq!(
            ids(&memory.not_held_back(&[&old, &other])),
            BTreeSet::from(["y".to_string()])
        );
        let newer = record("x", 2);
        assert_eq!(memory.not_held_back(&[&newer]).len(), 1);
    }
}
