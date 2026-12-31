//! The background rounds: soon after the configuration changed, periodically otherwise, and ever more rarely while
//! they fail. While sync is off the thread waits and does nothing.

use std::sync::{PoisonError, Weak};
use std::time::{Duration, Instant};

use super::{Host, SyncService};

/// How often the worker looks at the configuration while sync is on.
const POLL: Duration = Duration::from_secs(5);
/// A round follows this long after the last change seen.
const QUIET: Duration = Duration::from_secs(10);
/// And at the latest this long after the first one, when changes keep coming.
const LATEST: Duration = Duration::from_secs(60);
const PERIOD: Duration = Duration::from_secs(15 * 60);
const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(60 * 60);

/// When the next round runs.
#[derive(Debug, Default)]
pub(super) struct Schedule {
    next: Option<Instant>,
    /// The first change the next round is waiting to gather.
    changed: Option<Instant>,
    failures: u32,
}

impl Schedule {
    /// While rounds fail, changes do not bring the next one forward.
    pub(super) fn changed(&mut self, now: Instant) {
        if self.failures == 0 {
            let first = *self.changed.get_or_insert(now);
            self.next = Some((now + QUIET).min(first + LATEST));
        }
    }

    pub(super) fn succeeded(&mut self, now: Instant) {
        *self = Schedule {
            next: Some(now + PERIOD),
            ..Schedule::default()
        };
    }

    pub(super) fn failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        self.changed = None;
        let doubled = 1u32 << (self.failures - 1).min(16);
        self.next = Some(now + (FIRST_RETRY * doubled).min(LAST_RETRY));
    }

    pub(super) fn due(&self, now: Instant) -> bool {
        self.next.is_some_and(|next| now >= next)
    }
}

impl SyncService {
    /// Waits for the next look; false once the service is stopped.
    fn wait(&self) -> bool {
        let shared = self
            .wake
            .wait_while(self.shared(), |shared| {
                !shared.stop && !shared.status.enabled
            })
            .unwrap_or_else(PoisonError::into_inner);
        if shared.stop {
            return false;
        }
        let (shared, _) = self
            .wake
            .wait_timeout(shared, POLL)
            .unwrap_or_else(PoisonError::into_inner);
        !shared.stop
    }

    /// Looks at `host` and runs the due rounds until the service is stopped or the host is gone. Blocks.
    pub fn run(&self, host: &Weak<dyn Host>) {
        while self.wait() {
            let Some(host) = host.upgrade() else {
                return;
            };
            self.tick(&*host, Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_gathered_but_not_for_ever() {
        let start = Instant::now();
        let mut schedule = Schedule::default();
        assert!(!schedule.due(start + PERIOD));
        schedule.changed(start);
        assert!(!schedule.due(start));
        assert!(schedule.due(start + QUIET));
        for step in 1..12 {
            schedule.changed(start + QUIET / 2 * step);
        }
        assert!(schedule.due(start + LATEST));
        schedule.succeeded(start);
        assert!(!schedule.due(start + PERIOD / 2));
        assert!(schedule.due(start + PERIOD));
    }

    #[test]
    fn failures_wait_longer_each_time_and_changes_do_not_shorten_it() {
        let start = Instant::now();
        let mut schedule = Schedule::default();
        for wait in [1, 2, 4, 8, 16, 32, 60, 60] {
            schedule.failed(start);
            schedule.changed(start);
            let wait = FIRST_RETRY * wait;
            assert!(!schedule.due(start + wait - Duration::from_secs(1)));
            assert!(schedule.due(start + wait));
        }
        schedule.succeeded(start);
        schedule.changed(start);
        assert!(schedule.due(start + QUIET));
    }
}
