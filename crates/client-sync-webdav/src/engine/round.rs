//! The local half of a round: compare, merge, apply, persist. The order of the saves is the design's: the replica
//! and clock first, the base last.

use std::collections::BTreeSet;

use client_sync::{
    diff, join, merge_and_diff, Base, Changes, Clock, DataKey, DiffOutcome, Document, LocalSet,
    Managed, Record,
};

use super::remote::Gathered;
use super::{Confirmation, Deletions, Engine, KindConfirmation, Outcome, Report, Warning};
use crate::{Error, HostError, SyncState};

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
    rejected: Vec<String>,
}

/// What a round has after the downloads.
pub(super) struct Round<'a> {
    pub(super) state: SyncState,
    pub(super) key: &'a DataKey,
    pub(super) gathered: Gathered,
    pub(super) answers: &'a Deletions,
    pub(super) now_ms: u64,
    pub(super) report: Report,
    /// The round of [`Engine::enable`]: sync is on already, so a failed upload is only a warning.
    pub(super) first: bool,
}

/// The configuration, frozen until this is dropped: also on an error or a panic.
struct Frozen<'e, 'a> {
    engine: &'e mut Engine<'a>,
}

impl<'e, 'a> Frozen<'e, 'a> {
    fn new(engine: &'e mut Engine<'a>) -> Result<Self, HostError> {
        engine.host.freeze()?;
        Ok(Frozen { engine })
    }
}

impl Drop for Frozen<'_, '_> {
    fn drop(&mut self) {
        self.engine.host.thaw();
    }
}

/// The changes to record given the user's answers, and the deletions that were declined. A declined item is
/// never written as deleted, also when the merge has since brought the deletions below what needs asking.
fn resolve(
    outcome: DiffOutcome,
    answers: &Deletions,
) -> Result<(Changes, Vec<String>), Confirmation> {
    let mut changes = match outcome {
        DiffOutcome::Changes(changes) => changes,
        DiffOutcome::NeedsConfirmation(pending) => {
            let kinds: Vec<KindConfirmation> = pending
                .kinds()
                .iter()
                .map(|deletion| KindConfirmation {
                    deletion: deletion.clone(),
                    ids: pending
                        .deleted_ids_of(&deletion.kind)
                        .map(str::to_string)
                        .collect(),
                })
                .collect();
            let ids: BTreeSet<String> = kinds.iter().flat_map(|k| k.ids.iter().cloned()).collect();
            let answered =
                |id: &String| answers.confirmed.contains(id) || answers.declined.contains(id);
            if !ids.iter().all(answered) {
                return Err(Confirmation { kinds, ids });
            }
            pending.confirm()
        }
    };
    let declined = |record: &Record| answers.declined.contains(&record.id);
    let kept = changes.tombstones.iter().filter(|r| declined(r));
    let kept: Vec<String> = kept.map(|r| r.id.clone()).collect();
    changes.tombstones.retain(|record| !declined(record));
    Ok((changes, kept))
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

    /// Saves what was downloaded into the replica, before the vault it came from is pinned or the one before
    /// it is left: nothing that fails afterwards can drop it.
    pub(super) fn keep(&mut self, device: &str, remote: &Document) -> Result<(), Error> {
        let mut held = self.held(device)?;
        // A base without its replica would be ahead of the one saved now.
        if held.base.is_none() {
            self.host.delete_base()?;
        }
        held.replica.merge(remote);
        Ok(self.host.save_replica(&held.replica, &held.clock)?)
    }

    /// Applies the changes to the replica and the base and saves both. The base forgets the declined items, so
    /// that they are not taken for deleted until they are back.
    fn persist(
        &mut self,
        held: &mut Held,
        changes: &Changes,
        declined: &[String],
        managed: &Managed,
    ) -> Result<(), Error> {
        changes.apply_to(&mut held.replica);
        let base = held.base.get_or_insert_with(Base::new);
        base.record_local(changes, managed);
        base.forget(declined);
        self.host.save_replica(&held.replica, &held.clock)?;
        Ok(self.host.save_base(base)?)
    }

    /// Compares the configuration with the base and saves what the user changed, returning the declined
    /// deletions. Without a base there is nothing to compare with yet.
    fn compare_local(
        &mut self,
        local: &LocalSet,
        held: &mut Held,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Result<Vec<String>, Confirmation>, Error> {
        let Some(base) = &held.base else {
            return Ok(Ok(Vec::new()));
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
            Ok((changes, declined)) => {
                self.persist(held, &changes, &declined, &managed)?;
                Ok(Ok(declined))
            }
            Err(pending) => Ok(Err(pending)),
        }
    }

    /// Puts declined deletions back from the replica.
    fn restore(&mut self, held: &Held, declined: &[String]) -> Result<(), Error> {
        let Some(base) = held.base.as_ref().filter(|_| !declined.is_empty()) else {
            return Ok(());
        };
        let records: Vec<&Record> = declined
            .iter()
            .filter_map(|id| held.replica.get(id))
            .collect();
        let applied = self.host.apply(&records);
        let next = base.next(&held.replica, &applied, &self.host.managed());
        Ok(self.host.save_base(&next)?)
    }

    pub(super) fn record_local(
        &mut self,
        state: &SyncState,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Option<Confirmation>, Error> {
        let frozen = Frozen::new(self)?;
        frozen
            .engine
            .record_frozen(&state.device_id, answers, now_ms)
    }

    fn record_frozen(
        &mut self,
        device: &str,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Option<Confirmation>, Error> {
        let mut held = self.held(device)?;
        let local = self.host.read_local()?;
        match self.compare_local(&local, &mut held, answers, now_ms)? {
            Ok(declined) => {
                self.restore(&held, &declined)?;
                Ok(None)
            }
            Err(pending) => Ok(Some(pending)),
        }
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
        if let Err(pending) = self.compare_local(&local, &mut held, answers, now_ms)? {
            return Ok(Err(pending));
        }
        let managed = self.host.managed();
        let remote = [remote];
        let (changes, declined) = match &held.base {
            None => {
                let changes = join(
                    &local,
                    &mut held.replica,
                    &remote,
                    &managed,
                    &mut held.clock,
                    now_ms,
                );
                (changes, Vec::new())
            }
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
                    Ok(resolved) => resolved,
                    Err(pending) => return Ok(Err(pending)),
                }
            }
        };
        self.persist(&mut held, &changes, &declined, &managed)?;
        let records: Vec<&Record> = changes.to_apply(&held.replica).collect();
        let applied = self.host.apply(&records);
        let rejected = self.host.rejected();
        if let Some(base) = &held.base {
            let next = base.next(&held.replica, &applied, &managed);
            self.host.save_base(&next)?;
        }
        Ok(Ok(Merged {
            applied: applied.len(),
            rejected,
            replica: held.replica,
            changes,
        }))
    }

    fn merge_frozen(
        &mut self,
        device: &str,
        remote: Document,
        answers: &Deletions,
        now_ms: u64,
    ) -> Result<Result<Merged, Confirmation>, Error> {
        let frozen = Frozen::new(self)?;
        frozen
            .engine
            .merge_and_apply(device, remote, answers, now_ms)
    }

    /// Everything after the downloads: the local half, then this device's file.
    pub(super) fn finish(&mut self, round: Round<'_>) -> Result<Outcome, Error> {
        let Round {
            mut state,
            key,
            gathered,
            answers,
            now_ms,
            mut report,
            first,
        } = round;
        let merged = self.merge_frozen(&state.device_id, gathered.document, answers, now_ms)?;
        let merged = match merged {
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
        if !merged.rejected.is_empty() {
            let ids = merged.rejected;
            report.warnings.push(Warning::RejectedRules { ids });
        }
        // A file the server would not give is not written over: it may hold what is nowhere else.
        match gathered.own_refused {
            Some(error) => report.warnings.push(Warning::OwnFileRefused(error)),
            None => match self.upload(&mut state, key, &merged.replica, gathered.own.as_ref()) {
                Ok(uploaded) => report.uploaded = uploaded,
                Err(error) if first => report.warnings.push(Warning::UploadFailed(error)),
                Err(error) => return Err(error),
            },
        }
        Ok(Outcome::Done(report))
    }
}
