use super::*;
use crate::Warning;

#[test]
fn devices_join_and_converge() {
    let (storage, mut a, mut b) = pair(&["a"], &["b"]);
    assert_eq!(a.urls(), ["a", "b"]);
    assert_eq!(b.urls(), ["a", "b"]);
    assert_eq!(a.state().vault_id(), b.state().vault_id());

    a.local.insert("c".into(), "c".into());
    a.local.insert("a".into(), "renamed".into());
    a.sync(&storage);
    b.sync(&storage);
    assert_eq!(b.local, a.local);

    b.local.remove("c");
    b.sync(&storage);
    a.sync(&storage);
    assert_eq!(a.urls(), ["a", "b"]);
    assert!(!a.sync(&storage).uploaded, "nothing left to write");
    assert!(!b.sync(&storage).uploaded);
}

#[test]
fn a_change_noted_offline_is_sent_later() {
    let (storage, mut a, mut b) = pair(&["a"], &[]);
    a.local.insert("c".into(), "c".into());
    let now = a.now;
    let pending = Engine::new(&storage, &mut a).note_local_change(&Deletions::default(), now);
    assert_eq!(pending, Ok(None));
    storage.fail_after(Some(0));
    assert!(a.sync_with(&storage, &Deletions::default()).is_err());
    storage.fail_after(None);
    a.sync(&storage);
    b.sync(&storage);
    assert_eq!(b.urls(), ["a", "c"]);
}

fn asked(outcome: Result<Outcome, Error>) -> crate::Confirmation {
    match outcome.unwrap() {
        Outcome::NeedsConfirmation(pending) => pending,
        Outcome::Done(report) => panic!("not asked: {report:?}"),
    }
}

#[test]
fn a_mass_deletion_waits_for_the_user() {
    let (storage, mut a, mut b) = pair(&["a", "b", "c", "d"], &[]);
    a.local.clear();
    let pending = asked(a.sync_with(&storage, &Deletions::default()));
    assert_eq!(pending.ids.len(), 4);
    b.sync(&storage);
    assert_eq!(b.urls(), ["a", "b", "c", "d"], "nothing was sent");

    let answers = Deletions {
        confirmed: pending.ids,
        ..Deletions::default()
    };
    done(a.sync_with(&storage, &answers));
    assert!(a.local.is_empty());
    b.sync(&storage);
    assert!(b.local.is_empty());
}

#[test]
fn a_declined_deletion_restores_the_items() {
    let (storage, mut a, mut b) = pair(&["a", "b", "c", "d"], &[]);
    a.local.clear();
    a.local.insert("new".into(), "new".into());
    let pending = asked(a.sync_with(&storage, &Deletions::default()));
    let answers = Deletions {
        declined: pending.ids,
        ..Deletions::default()
    };
    done(a.sync_with(&storage, &answers));
    assert_eq!(a.urls(), ["a", "b", "c", "d", "new"]);
    b.sync(&storage);
    assert_eq!(b.local, a.local);
}

#[test]
fn an_unreadable_file_is_skipped_and_the_own_one_rewritten() {
    let (storage, mut a, mut b) = pair(&["a"], &["b"]);
    let theirs = file_of(&b);
    storage.write(&theirs, b"garbage".to_vec());
    let report = a.sync(&storage);
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, Warning::UnreadableFile { .. })));
    // Its owner writes it again, with a later number.
    assert!(b.sync(&storage).uploaded);
    assert!(a.sync(&storage).warnings.is_empty());

    let mine = file_of(&a);
    storage.remove(&mine);
    assert!(a.sync(&storage).uploaded);
    assert!(storage.read(&mine).is_some());
}

#[test]
fn an_old_copy_of_a_file_is_reported_and_replaced_by_its_owner() {
    let (storage, mut a, mut b) = pair(&["a"], &[]);
    let file = file_of(&a);
    let old = storage.read(&file).unwrap();
    a.local.insert("c".into(), "c".into());
    a.sync(&storage);
    b.sync(&storage);
    storage.write(&file, old);
    let report = b.sync(&storage);
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, Warning::Rollback { .. })));
    assert_eq!(b.urls(), ["a", "c"]);
    assert!(a.sync(&storage).uploaded);
    assert!(b.sync(&storage).warnings.is_empty());
}

/// Why `unconfirmed` is not cleared when another device's file holds the same version live: that file may be
/// stale, with the deletion in a file that could not be read. The item this device had before it joined would
/// then be removed unasked.
#[test]
fn an_item_held_before_joining_is_asked_about_although_another_file_holds_it_live() {
    let (storage, mut a, mut b) = pair(&["x"], &[]);
    // `b` deletes x; `a`'s file still holds it.
    b.local.clear();
    let pending = asked(b.sync_with(&storage, &Deletions::default()));
    let answers = Deletions {
        confirmed: pending.ids,
        ..Deletions::default()
    };
    done(b.sync_with(&storage, &answers));
    let file = file_of(&b);
    let deletion = storage.read(&file).unwrap();
    storage.write(&file, b"not yet uploaded completely".to_vec());

    let mut c = Device::with(&["x"]);
    done(c.enable(&storage, PASS));
    storage.write(&file, deletion);
    let report = c.sync(&storage);
    assert_eq!(report.lost_to_deletion, [id("x")]);
    assert_eq!(c.urls(), ["x"]);

    let ids = report.lost_to_deletion;
    Engine::new(&storage, &mut c).keep_lost(&ids).unwrap();
    assert!(c.sync(&storage).lost_to_deletion.is_empty());
    a.sync(&storage);
    assert_eq!(a.urls(), ["x"]);
}
