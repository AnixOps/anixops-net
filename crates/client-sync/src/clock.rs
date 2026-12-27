//! Hybrid logical clock: wall time in milliseconds, a counter for events within one millisecond (or while the
//! wall clock is behind), and the device identifier to order equal readings.

use serde::{Deserialize, Deserializer, Serialize};

use crate::FUTURE_LIMIT_MS;

/// The largest time accepted when parsing: far beyond any real clock, and far enough below `u64::MAX` that a
/// clock can always advance past it.
pub const MAX_TIMESTAMP_MS: u64 = 1 << 53;

/// When a record was written. The field order gives the total order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Timestamp {
    #[serde(deserialize_with = "bounded_ms")]
    pub ms: u64,
    pub counter: u32,
    pub device: String,
}

fn bounded_ms<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let ms = u64::deserialize(deserializer)?;
    if ms > MAX_TIMESTAMP_MS {
        return Err(serde::de::Error::custom("timestamp out of range"));
    }
    Ok(ms)
}

/// One device's clock. The caller keeps it between runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clock {
    device: String,
    ms: u64,
    counter: u32,
}

impl Clock {
    pub fn new(device: impl Into<String>) -> Self {
        Clock {
            device: device.into(),
            ms: 0,
            counter: 0,
        }
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    /// A timestamp later than every one issued or observed so far.
    pub fn tick(&mut self, now_ms: u64) -> Timestamp {
        if now_ms > self.ms {
            self.ms = now_ms;
            self.counter = 0;
        } else if let Some(next) = self.counter.checked_add(1) {
            self.counter = next;
        } else {
            self.ms = self.ms.saturating_add(1);
            self.counter = 0;
        }
        Timestamp {
            ms: self.ms,
            counter: self.counter,
            device: self.device.clone(),
        }
    }

    /// A timestamp for a record that replaces one stamped `after`. When `after` is later than this clock (it
    /// came from a device whose time is far ahead), only this record follows it; the clock does not.
    pub(crate) fn tick_after(&mut self, now_ms: u64, after: Option<&Timestamp>) -> Timestamp {
        let mut next = self.tick(now_ms);
        if let Some(after) = after.filter(|after| next <= **after) {
            (next.ms, next.counter) = match after.counter.checked_add(1) {
                Some(counter) => (after.ms, counter),
                None => (after.ms.saturating_add(1), 0),
            };
        }
        next
    }

    /// Takes in another device's timestamp, so that later local ones are after it. A reading more than
    /// [`FUTURE_LIMIT_MS`] ahead of `now_ms` is not followed, so one wrong clock does not spread.
    pub fn observe(&mut self, remote: &Timestamp, now_ms: u64) {
        if remote.ms > now_ms.saturating_add(FUTURE_LIMIT_MS) {
            return;
        }
        if (remote.ms, remote.counter) > (self.ms, self.counter) {
            self.ms = remote.ms;
            self.counter = remote.counter;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, counter: u32, device: &str) -> Timestamp {
        Timestamp {
            ms,
            counter,
            device: device.to_string(),
        }
    }

    #[test]
    fn order_is_time_then_counter_then_device() {
        assert!(at(1, 9, "z") < at(2, 0, "a"));
        assert!(at(2, 0, "z") < at(2, 1, "a"));
        assert!(at(2, 1, "a") < at(2, 1, "b"));
    }

    #[test]
    fn ticks_advance_when_the_wall_clock_does_not() {
        let mut clock = Clock::new("a");
        let first = clock.tick(100);
        let second = clock.tick(100);
        let third = clock.tick(50);
        assert!(first < second && second < third);
        assert_eq!(clock.tick(200), at(200, 0, "a"));
    }

    #[test]
    fn observed_remote_time_is_overtaken() {
        let mut clock = Clock::new("a");
        let remote = at(1_000, 4, "b");
        clock.observe(&remote, 10);
        assert!(clock.tick(10) > remote);
    }

    #[test]
    fn a_far_future_reading_is_not_followed_but_can_be_replaced() {
        let mut clock = Clock::new("a");
        let remote = at(10 * FUTURE_LIMIT_MS, 4, "b");
        clock.observe(&remote, 10);
        assert_eq!(clock.tick(10), at(10, 0, "a"));
        assert_eq!(
            clock.tick_after(10, Some(&remote)),
            at(10 * FUTURE_LIMIT_MS, 5, "a")
        );
        assert_eq!(clock.tick(11), at(11, 0, "a"));
    }

    #[test]
    fn hostile_readings_neither_overflow_nor_stop_the_clock() {
        let mut clock = Clock::new("a");
        clock.observe(&at(5, u32::MAX, "b"), 5);
        assert_eq!(clock.tick(0), at(6, 0, "a"));
        let full = at(MAX_TIMESTAMP_MS, u32::MAX, "z");
        assert!(clock.tick_after(7, Some(&full)) > full);
        let absurd = r#"{"ms":18446744073709551615,"counter":0,"device":"b"}"#;
        assert!(serde_json::from_str::<Timestamp>(absurd).is_err());
    }
}
