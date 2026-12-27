//! Randomized runs of several devices that edit, join late, sync, fail to apply and get killed between any two
//! persists. The seeds are fixed, so a failure repeats.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::{
    diff, join, kind, record_id, Base, Changes, Clock, DiffOutcome, Document, LocalRecord,
    LocalSet, Managed, FUTURE_LIMIT_MS,
};

const DEVICES: usize = 3;
const ITEMS: usize = 5;
const STEPS: usize = 300;
const SEEDS: u64 = 200;

/// xorshift64*.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % bound
    }

    fn one_in(&mut self, bound: usize) -> bool {
        self.below(bound) == 0
    }
}

fn managed() -> Managed {
    Managed::new().kind(kind::SOURCE, &["url", "name", "interval"])
}

fn id(item: usize) -> String {
    record_id(kind::SOURCE, &[&item.to_string()])
}

struct Device {
    /// The local configuration: identifier to payload.
    local: BTreeMap<String, Value>,
    replica: Document,
    /// `None` until joined.
    base: Option<Base>,
    clock: Clock,
    /// How far ahead its wall clock is.
    skew: u64,
    /// Items ever listed as lost: comparing them may write without a new action of the user's.
    asked: BTreeSet<String>,
}

impl Device {
    fn new(number: usize, random: &mut Random) -> Self {
        let local = (0..ITEMS)
            .filter(|_| random.one_in(3))
            .map(|item| (id(item), payload(item, &format!("d{number}"), 0)))
            .collect();
        Device {
            local,
            replica: Document::new(),
            base: None,
            clock: Clock::new(format!("d{number}")),
            skew: [0, 0, 5_000, 3 * FUTURE_LIMIT_MS][random.below(4)],
            asked: BTreeSet::new(),
        }
    }

    fn local_set(&self) -> LocalSet {
        let records = self.local.values().map(|payload| {
            let url = payload["url"].as_str().unwrap();
            LocalRecord::new(kind::SOURCE, &[url], payload.clone())
        });
        LocalSet::new(records.collect())
    }

    /// Compares and persists, the replica first; `killed` drops the base. The first time it joins.
    fn compare(&mut self, remote: &[Document], now: u64, killed: bool) -> Changes {
        let (local, managed, now) = (self.local_set(), managed(), now + self.skew);
        let found = match &self.base {
            None => join(
                &local,
                &mut self.replica,
                remote,
                &managed,
                &mut self.clock,
                now,
            ),
            Some(base) => match diff(&local, base, &self.replica, &managed, &mut self.clock, now) {
                DiffOutcome::Changes(changes) => changes,
                DiffOutcome::NeedsConfirmation(pending) => pending.confirm(),
            },
        };
        found.apply_to(&mut self.replica);
        self.asked.extend(found.lost_to_deletion.iter().cloned());
        if !killed {
            let mut base = self.base.take().unwrap_or_default();
            base.record_local(&found, &managed);
            self.base = Some(base);
        }
        found
    }

    /// A comparison without a new action of the user's: it writes nothing.
    fn quiet_compare(&mut self, now: u64, context: &str) -> Changes {
        let joined = self.base.is_some();
        let found = self.compare(&[], now, false);
        let written = found.upserts.iter().chain(&found.tombstones);
        for record in written.filter(|_| joined) {
            assert!(
                self.asked.contains(&record.id),
                "{context}: wrote {record:?} with no change by the user"
            );
        }
        found
    }

    /// Applies the replica, failing for some records; `killed` drops the base.
    fn apply(&mut self, lost: &[String], random: &mut Random, failures: usize, killed: bool) {
        let mut applied = BTreeSet::new();
        for record in self.replica.records() {
            let failed = failures > 0 && random.one_in(failures);
            if failed || record.deleted && lost.contains(&record.id) {
                continue;
            }
            if record.deleted {
                self.local.remove(&record.id);
            } else {
                self.local.insert(record.id.clone(), record.payload.clone());
            }
            applied.insert(record.id.clone());
        }
        if !killed {
            let base = self.base.take().unwrap_or_default();
            self.base = Some(base.next(&self.replica, &applied, &managed()));
        }
    }

    fn restart(&mut self) {
        let replica = serde_json::to_vec(&self.replica).unwrap();
        self.replica = serde_json::from_slice(&replica).unwrap();
        if let Some(base) = &self.base {
            let bytes = serde_json::to_vec(base).unwrap();
            self.base = Some(serde_json::from_slice(&bytes).unwrap());
        }
    }

    /// One change by the user, compared at once; checks that the replica holds it.
    fn edit(&mut self, random: &mut Random, step: usize, now: u64, context: &str) {
        let item = random.below(ITEMS);
        let key = id(item);
        let was_there = self.local.contains_key(&key);
        let known_gone = self
            .base
            .as_ref()
            .and_then(|b| b.get(&key))
            .is_some_and(|r| r.deleted);
        let new_to_all = self.replica.get(&key).is_none();
        // A lost item that came back and was not applied yet has no base entry: the replica wins.
        let tracked = self.base.as_ref().is_some_and(|b| b.get(&key).is_some());
        let name = format!("s{step}");
        if was_there && random.one_in(3) {
            self.local.remove(&key);
        } else {
            self.local
                .insert(key.clone(), payload(item, &name, random.below(3)));
        }
        if self.base.is_none() {
            return;
        }
        let killed = random.one_in(8);
        self.compare(&[], now, killed);
        let held = self.replica.get(&key);
        if !self.local.contains_key(&key) {
            let gone = held.is_none_or(|r| r.deleted);
            assert!(gone || !tracked, "{context}: deletion lost");
        } else if was_there && !self.asked.contains(&key) || known_gone || new_to_all {
            let held = held.filter(|r| !r.deleted);
            let held = held.map(|r| r.payload["name"].clone());
            assert_eq!(held, Some(json!(name)), "{context}: change lost");
        }
        if killed {
            self.restart();
            self.quiet_compare(now, context);
        }
    }
}

/// Defaults are left out.
fn payload(item: usize, name: &str, interval: usize) -> Value {
    let mut payload = json!({ "url": item.to_string(), "name": name });
    if interval > 0 {
        payload["interval"] = json!(interval);
    }
    payload
}

/// One round: compare, read some devices' files, apply; answers what is asked, sometimes.
fn sync(
    devices: &mut [Device],
    at: usize,
    random: &mut Random,
    now: u64,
    failures: usize,
    context: &str,
) {
    let remote: Vec<Document> = devices
        .iter()
        .enumerate()
        .filter(|(n, _)| *n != at && (failures == 0 || random.one_in(2)))
        .map(|(_, d)| d.replica.clone())
        .collect();
    let device = &mut devices[at];
    let lost = if device.base.is_none() {
        device.compare(&remote, now, false).lost_to_deletion
    } else {
        device.quiet_compare(now, context).lost_to_deletion
    };
    for document in &remote {
        device.replica.merge(document);
    }
    let killed = failures > 0 && random.one_in(8);
    device.apply(&lost, random, failures, killed);
    if killed {
        device.restart();
        device.quiet_compare(now, context);
    } else if failures == 0 {
        let after = device.quiet_compare(now, context);
        assert!(
            after.upserts.is_empty() && after.tombstones.is_empty(),
            "{context}: an apply echoed back"
        );
    }
    if !lost.is_empty() && (failures == 0 || random.one_in(2)) {
        if random.one_in(2) {
            let base = device.base.as_mut().unwrap();
            base.keep_lost(&device.replica, &lost, &managed());
        } else {
            for key in &lost {
                device.local.remove(key);
            }
        }
        device.compare(&[], now, false);
    }
}

#[test]
fn devices_converge_through_failures_and_restarts() {
    for seed in 1..=SEEDS {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut devices: Vec<Device> = (0..DEVICES).map(|n| Device::new(n, &mut random)).collect();
        let mut now = 1_000_000;
        for step in 0..STEPS {
            now += random.below(1_000) as u64;
            let at = random.below(DEVICES);
            let context = format!("seed {seed} step {step} device {at}");
            match random.below(5) {
                0 | 1 => devices[at].edit(&mut random, step, now, &context),
                2 | 3 => sync(&mut devices, at, &mut random, now, 4, &context),
                _ => devices[at].restart(),
            }
        }
        for round in 0..4 {
            for at in 0..DEVICES {
                now += 1_000;
                let context = format!("seed {seed} final round {round} device {at}");
                sync(&mut devices, at, &mut random, now, 0, &context);
            }
        }
        for device in &devices {
            assert_eq!(device.replica, devices[0].replica, "seed {seed}");
            assert_eq!(device.local, devices[0].local, "seed {seed}");
        }
    }
}
