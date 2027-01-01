//! The host requests as a queue: a thread of this library puts a request in and waits, the app takes it out
//! ([`Exchange::next`]) and replies ([`Exchange::reply`]). No call is ever made into the app, and no request times
//! out: one the app does not answer waits until [`Exchange::stop`].

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use client_sync_webdav::HostError;
use serde_json::Value;

const NO_REQUEST: &str = "the request is unknown or finished";
pub(crate) const STOPPED: &str = "sync is stopped";

const NOT_ANSWERED: HostError = HostError("the app did not carry out the request");

enum Slot {
    /// Not yet given to the app.
    Queued(Value),
    /// Given to the app, waiting for its reply.
    Taken,
    /// `Err` when the app could not do it; its wording is not kept.
    Answered(Result<Value, ()>),
}

#[derive(Default)]
struct State {
    stopped: bool,
    last_id: u64,
    queue: VecDeque<u64>,
    slots: HashMap<u64, Slot>,
}

#[derive(Default)]
pub(crate) struct Exchange {
    state: Mutex<State>,
    changed: Condvar,
}

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Exchange {
    /// Asks the app and waits for its reply. `request` is an object with its `type`; the `id` is added when the
    /// app takes it. Must not be called on the thread that takes requests.
    pub(crate) fn ask(&self, request: Value) -> Result<Value, HostError> {
        let mut state = lock(&self.state);
        if state.stopped {
            return Err(NOT_ANSWERED);
        }
        state.last_id += 1;
        let id = state.last_id;
        state.slots.insert(id, Slot::Queued(request));
        state.queue.push_back(id);
        self.changed.notify_all();
        let mut state = self
            .changed
            .wait_while(state, |state| {
                !state.stopped && !matches!(state.slots.get(&id), Some(Slot::Answered(_)))
            })
            .unwrap_or_else(PoisonError::into_inner);
        state.queue.retain(|queued| *queued != id);
        match state.slots.remove(&id) {
            Some(Slot::Answered(Ok(value))) => Ok(value),
            _ => Err(NOT_ANSWERED),
        }
    }

    /// The oldest request the app has not been given, waiting at most `patience`; `None` when none came.
    pub(crate) fn next(&self, patience: Duration) -> Result<Option<Value>, &'static str> {
        let until = Instant::now() + patience;
        let mut state = lock(&self.state);
        loop {
            if state.stopped {
                return Err(STOPPED);
            }
            if let Some(request) = take(&mut state) {
                return Ok(Some(request));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// The app's reply to request `id`, which it must have taken and not yet answered.
    pub(crate) fn reply(&self, id: u64, reply: Result<Value, ()>) -> Result<(), &'static str> {
        let mut state = lock(&self.state);
        if state.stopped {
            return Err(STOPPED);
        }
        let taken = state.slots.get_mut(&id);
        let slot = taken.filter(|slot| matches!(slot, Slot::Taken));
        *slot.ok_or(NO_REQUEST)? = Slot::Answered(reply);
        self.changed.notify_all();
        Ok(())
    }

    /// Ends every waiting request as a failure of the app, and every later one.
    pub(crate) fn stop(&self) {
        lock(&self.state).stopped = true;
        self.changed.notify_all();
    }
}

fn take(state: &mut State) -> Option<Value> {
    while let Some(id) = state.queue.pop_front() {
        let Some(slot) = state.slots.get_mut(&id) else {
            continue;
        };
        match std::mem::replace(slot, Slot::Taken) {
            Slot::Queued(mut request) => {
                if let Some(object) = request.as_object_mut() {
                    object.insert("id".to_string(), Value::from(id));
                }
                return Some(request);
            }
            other => *slot = other,
        }
    }
    None
}
