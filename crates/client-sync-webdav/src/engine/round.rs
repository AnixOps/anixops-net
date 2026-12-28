//! The local half of a round: compare, merge, apply, persist. The order of the saves is the design's: the replica
//! and clock first, the base last.

use std::collections::BTreeSet;

use client_sync::{
    diff, join, merge_and_diff, Base, Changes, Clock, DataKey, DiffOutcome, Document, LocalSet,
    Managed, Record,
};

use super::remote::Gathered;
use super::{Confirmation, Deletions, Engine, Outcome, Report, Warning};
use crate::{Error, SyncState};

/// The persisted sync data. A base is only used with a replica: alone it would be ahead of it.
struct Held {
    replica: Document,
    clock: Clock,
    base: Option<Base>,
}

/// What the local half produced.
struct Merged {
    replica: Document,
    changes: Changes,
    applied: usize,
}

/// The changes to record, given the user's answers. A declined item is never written as deleted, also when the
/// merge has since brought the deletions below what needs asking.
fn resolve(outcome: DiffOutcome, answers: &Deletions) -> Result<Changes, Confirmation> {
    let mut changes = match outcome {
        DiffOutcome::Changes(changes) => changes,
        DiffOutcome::NeedsConfirmation(pending) => {
            let ids: BTreeSet<String> = pending.deleted_ids().map(str::to_string).collect();
            if ids.is_subset(&answers.confirmed) {
                pending.confirm()
            } else if ids.is_subset(&answers.declined) {
                pending.decline()
            } else {
                let kinds = pending.kinds().to_vec();
                return Err(Confirmation { kinds, ids });
            }
        }
    };
    changes
        .tombstones
        .retain(|record| !answers.declined.contains(&record.id));
    Ok(changes)
}

impl Engine<'_> {
    fn held(&mut self, device: &str) -> Result<Held, Error> {
        let Some((replica, clock)) = self.host.load_replica()? else {
            return Ok(Held {
                replica: Document::new(),
                clock: Clock::new(device),
                base: None,
            });
        };
        let clock = if clock.device() == device {
            clock
        } else {
            Clock::new(device)
        };
        let base = self.host.load_base()?;
        Ok(Held {
            replica,
            clock,
            base,
        })
    }

    /// Applies the changes to the replica and the base and saves both.
    fn persist(
        &mut self,
        held: &mut Held,
        changes: &Changes,
        managed: &Managed,
    ) -> Result<(), Error> {
        changes.apply_to(&mut held.replica);
        let base = held.base.get_or_insert_with(Base::new);
        base.record_local(changes, managed);
        self.host.save_replica(&held.replica, &held.clock)?;
        Ok(self.host.save_base(base)?)
    }

    /// Compares the configuration with the base and saves what the user changed. Without a base there is
    /// nothing to compare with yet.
    fn compare_local(
        &mut self,
        local: &LocalSet,
        held: &mut Held,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Option<Confirmation>, Error> {
        let Some(base) = &held.base else {
            return Ok(None);
        };
        let managed = self.host.managed();
        let outcome = diff(
            local,
            base,
            &held.replica,
            &managed,
            &mut held.clock,
            now_ms,
        );
        match resolve(outcome, answers) {
            Ok(changes) => {
                self.persist(held, &changes, &managed)?;
                Ok(None)
            }
            Err(pending) => Ok(Some(pending)),
        }
    }

    pub(super) fn record_local(
        &mut self,
        state: &SyncState,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Option<Confirmation>, Error> {
        self.host.freeze();
        let result = self.held(&state.device_id).and_then(|mut held| {
            let local = self.host.read_local()?;
            self.compare_local(&local, &mut held, answers, now_ms)
        });
        self.host.thaw();
        result
    }

    /// Compares again, merges what was downloaded and applies the result.
    fn merge_and_apply(
        &mut self,
        device: &str,
        remote: Document,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Result<Merged, Confirmation>, Error> {
        let mut held = self.held(device)?;
        let local = self.host.read_local()?;
        // What the user changed while the files were downloaded.
        if let Some(pending) = self.compare_local(&local, &mut held, answers, now_ms)? {
            return Ok(Err(pending));
        }
        let managed = self.host.managed();
        let remote = [remote];
        let changes = match &held.base {
            None => join(
                &local,
                &mut held.replica,
                &remote,
                &managed,
                &mut held.clock,
                now_ms,
            ),
            Some(base) => {
                let outcome = merge_and_diff(
                    &local,
                    base,
                    &mut held.replica,
                    &remote,
                    &managed,
                    &mut held.clock,
                    now_ms,
                );
                match resolve(outcome, answers) {
                    Ok(changes) => changes,
                    Err(pending) => return Ok(Err(pending)),
                }
            }
        };
        self.persist(&mut held, &changes, &managed)?;
        let records: Vec<&Record> = changes.to_apply(&held.replica).collect();
        let applied = self.host.apply(&records);
        if let Some(base) = &held.base {
            let next = base.next(&held.replica, &applied, &managed);
            self.host.save_base(&next)?;
        }
        Ok(Ok(Merged {
            applied: applied.len(),
            replica: held.replica,
            changes,
        }))
    }

    /// Everything after the downloads: the local half, then this device's file.
    pub(super) fn finish(
        &mut self,
        mut state: SyncState,
        key: &DataKey,
        gathered: Gathered,
        answers: &Deletions,
        now_ms: u64,
        mut report: Report,
    ) -> Result<Outcome, Error> {
        self.host.freeze();
        let merged = self.merge_and_apply(&state.device_id, gathered.document, answers, now_ms);
        self.host.thaw();
        let merged = match merged? {
            Ok(merged) => merged,
            Err(pending) => return Ok(Outcome::NeedsConfirmation(pending)),
        };
        // The sequence numbers seen, now that what they brought is saved.
        self.host.save_state(&state)?;
        let clocks = merged.replica.clock_warnings(now_ms);
        report
            .warnings
            .extend(clocks.into_iter().map(Warning::Clock));
        report.lost_to_deletion = merged.changes.lost_to_deletion;
        report.applied = merged.applied;
        report.uploaded = self.upload(&mut state, key, &merged.replica, gathered.own.as_ref())?;
        Ok(Outcome::Done(report))
    }
}
