//! The process dies at every save and the storage fails at every call of a round; a later run must finish the job.

use super::*;

/// Both devices have a pending change and a deletion. They got their items through sync, so deletions of them
/// apply without asking.
fn pending_changes() -> (MemoryStorage, Device, Device) {
    let storage = MemoryStorage::new();
    let mut seed = Device::with(&["a", "b", "c"]);
    done(seed.enable(&storage, PASS));
    let (mut a, mut b) = (Device::with(&[]), Device::with(&[]));
    done(a.enable(&storage, PASS));
    done(b.enable(&storage, PASS));
    b.local.remove("b");
    b.local.insert("new".into(), "new".into());
    b.sync(&storage);
    a.local.remove("c");
    a.local.insert("a".into(), "renamed".into());
    (storage, a, b)
}

fn check_converged(storage: &MemoryStorage, a: &mut Device, b: &mut Device, context: &str) {
    for _ in 0..2 {
        a.sync(storage);
        b.sync(storage);
    }
    assert_eq!(a.urls(), ["a", "new"], "{context}");
    assert_eq!(a.local, b.local, "{context}");
    assert_eq!(a.local["a"], "renamed", "{context}");
}

#[test]
fn a_round_killed_at_any_save_loses_nothing() {
    for saves in 0.. {
        let (storage, mut a, mut b) = pending_changes();
        a.saves_left = Some(saves);
        let finished = a.sync_with(&storage, &Deletions::default()).is_ok();
        a.saves_left = None;
        check_converged(&storage, &mut a, &mut b, &format!("after {saves} saves"));
        if finished {
            assert!(saves > 3, "the round saves in several steps");
            break;
        }
    }
}

#[test]
fn a_round_with_the_storage_failing_at_any_call_loses_nothing() {
    for calls in 0.. {
        let (storage, mut a, mut b) = pending_changes();
        storage.fail_after(Some(calls));
        let finished = a.sync_with(&storage, &Deletions::default()).is_ok();
        storage.fail_after(None);
        check_converged(&storage, &mut a, &mut b, &format!("after {calls} calls"));
        if finished {
            break;
        }
    }
}

#[test]
fn enabling_that_dies_or_fails_can_be_repeated() {
    for step in 0.. {
        let (storage, mut a, _) = pair(&["a"], &[]);
        let mut c = Device::with(&["c"]);
        c.saves_left = Some(step);
        let outcome = c.enable(&storage, PASS);
        let finished = complete(&outcome);
        c.saves_left = None;
        assert_eq!(
            outcome.is_ok(),
            c.state().is_enabled(),
            "after {step} saves"
        );
        if c.state().is_enabled() {
            c.sync(&storage);
        } else {
            done(c.enable(&storage, PASS));
        }
        a.sync(&storage);
        assert_eq!(a.urls(), ["a", "c"], "after {step} saves");
        assert_eq!(c.local, a.local, "after {step} saves");
        if finished {
            break;
        }
    }
    for calls in 0.. {
        let storage = MemoryStorage::new();
        let mut a = Device::with(&["a"]);
        storage.fail_after(Some(calls));
        let outcome = a.enable(&storage, PASS);
        let finished = complete(&outcome);
        storage.fail_after(None);
        assert_eq!(
            outcome.is_ok(),
            a.state().is_enabled(),
            "after {calls} calls"
        );
        if !a.state().is_enabled() {
            done(a.enable(&storage, PASS));
        }
        a.sync(&storage);
        let mut b = Device::with(&[]);
        done(b.enable(&storage, PASS));
        assert_eq!(b.urls(), ["a"], "after {calls} calls");
        if finished {
            break;
        }
    }
}
