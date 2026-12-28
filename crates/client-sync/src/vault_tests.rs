use std::collections::BTreeSet;

use serde_json::json;

use super::*;
use crate::choose::choose_with;
use crate::has_smaller_vault;

/// The cheapest derivation Argon2 allows, for tests only. The public functions always use [`POLICY`].
const CHEAP: Policy = Policy {
    floor: Cost {
        memory_kib: 8,
        iterations: 1,
        parallelism: 1,
    },
    ceiling: POLICY.ceiling,
};

fn vault() -> (Vault, DataKey) {
    Vault::create_with("correct horse", CHEAP).unwrap()
}

fn flip(text: &mut String) {
    let first = if text.starts_with('0') { "1" } else { "0" };
    text.replace_range(0..1, first);
}

#[test]
fn the_passphrase_opens_the_vault() {
    let (vault, key) = vault();
    let read = Vault::from_json(&vault.to_json().unwrap()).unwrap();
    assert_eq!(read, vault);
    assert_eq!(read.open_with("correct horse", CHEAP), Ok(key));
    assert_eq!(read.open_with("wrong", CHEAP), Err(Error::WrongPassphrase));
}

#[test]
fn new_passphrases_need_twelve_characters() {
    assert_eq!(
        Vault::create_with("", CHEAP).err(),
        Some(Error::EmptyPassphrase)
    );
    assert_eq!(
        Vault::create_with("elevenchars", CHEAP).err(),
        Some(Error::PassphraseTooShort)
    );
    assert!(Vault::create_with("twelve chars", CHEAP).is_ok());
    // Twelve code points that compose to eleven characters.
    assert_eq!(
        Vault::create_with("cafe\u{301} latte!", CHEAP).err(),
        Some(Error::PassphraseTooShort)
    );
    let (vault, key) = vault();
    assert_eq!(
        vault.change_with("correct horse", "short", &key, CHEAP),
        Err(Error::PassphraseTooShort)
    );
}

#[test]
fn the_same_passphrase_typed_differently_opens_the_vault() {
    let (vault, key) = Vault::create_with("caf\u{e9} au lait ok", CHEAP).unwrap();
    for typed in ["cafe\u{301} au lait ok", "caf\u{e9}\u{3000}au\u{a0}lait ok"] {
        assert_eq!(vault.open_with(typed, CHEAP), Ok(key.clone()));
    }
    // Case, outer spaces and compatibility forms stay significant.
    for typed in [
        "Caf\u{e9} au lait ok",
        " caf\u{e9} au lait ok",
        "caf\u{e9} au lait \u{ff4f}k",
    ] {
        assert_eq!(vault.open_with(typed, CHEAP), Err(Error::WrongPassphrase));
    }
}

/// Computed with another implementation (Python `cryptography` 50.0.1, `Argon2id`) from the normalized bytes.
#[test]
fn the_derivation_matches_a_known_answer() {
    let kdf = KdfParams {
        algorithm: ALGORITHM.to_string(),
        memory_kib: 64 * 1024,
        iterations: 3,
        parallelism: 1,
        salt: "000102030405060708090a0b0c0d0e0f".to_string(),
    };
    let salt = kdf.check(POLICY).unwrap();
    let passphrase = normalize("cafe\u{301}\u{3000}au lait \u{a0}ok");
    assert_eq!(passphrase.as_str(), "caf\u{e9} au lait  ok");
    let key = kdf.derive(&passphrase, &salt).unwrap();
    assert_eq!(
        hex(&key[..]),
        "2ada58a53786015f13b5229925e999a59281b08344987c12ff9ec9198c4b4a27"
    );
}

#[test]
fn changes_to_the_vault_are_detected() {
    let (vault, _) = vault();
    let edits: [fn(&mut Vault); 7] = [
        |v| v.generation += 1,
        |v| flip(&mut v.vault_id),
        |v| flip(&mut v.nonce),
        |v| flip(&mut v.wrapped_key),
        |v| flip(&mut v.kdf.salt),
        |v| v.kdf.memory_kib += 8,
        |v| v.kdf.iterations += 1,
    ];
    for edit in edits {
        let mut changed = vault.clone();
        edit(&mut changed);
        assert_eq!(
            changed.open_with("correct horse", CHEAP),
            Err(Error::WrongPassphrase)
        );
    }
}

#[test]
fn the_production_minimum_and_limits_hold() {
    assert_eq!(POLICY.floor.memory_kib, 64 * 1024);
    assert_eq!(POLICY.floor.iterations, 3);
    assert_eq!(POLICY.floor.parallelism, 1);
    let (cheap, _) = vault();
    assert_eq!(cheap.open("correct horse"), Err(Error::KdfParams));
    let edits: [fn(&mut KdfParams); 6] = [
        |k| k.memory_kib = u32::MAX,
        |k| k.memory_kib = 128 * 1024 + 1,
        |k| k.iterations = 7,
        |k| k.parallelism = 0,
        |k| k.parallelism = 5,
        |k| k.algorithm = "argon2i".to_string(),
    ];
    for edit in edits {
        let mut changed = cheap.clone();
        changed.kdf.memory_kib = 64 * 1024;
        changed.kdf.iterations = 3;
        edit(&mut changed.kdf);
        assert_eq!(changed.open("correct horse"), Err(Error::KdfParams));
    }
}

#[test]
fn a_new_vault_uses_the_production_cost() {
    let (vault, key) = Vault::create("correct horse").unwrap();
    assert_eq!(vault.kdf().memory_kib, 64 * 1024);
    assert_eq!(vault.kdf().iterations, 3);
    assert_eq!(vault.kdf().parallelism, 1);
    assert_eq!(vault.open("correct horse"), Ok(key));
}

#[test]
fn changing_the_passphrase_keeps_the_data_key_and_raises_the_generation() {
    let (vault, key) = vault();
    let changed = vault
        .change_with("correct horse", "battery staple", &key, CHEAP)
        .unwrap();
    assert_eq!(changed.vault_id(), vault.vault_id());
    assert_eq!((vault.generation(), changed.generation()), (1, 2));
    assert!(vault.is_rollback(2) && !changed.is_rollback(2));
    assert_ne!(changed.kdf.salt, vault.kdf.salt);
    assert_eq!(changed.open_with("battery staple", CHEAP), Ok(key.clone()));
    assert_eq!(
        changed.open_with("correct horse", CHEAP),
        Err(Error::WrongPassphrase)
    );
    assert_eq!(
        vault.change_with("wrong", "battery staple", &key, CHEAP),
        Err(Error::WrongPassphrase)
    );
    let other = DataKey::from_bytes(&[9; 32]).unwrap();
    assert_eq!(
        vault.change_with("correct horse", "battery staple", &other, CHEAP),
        Err(Error::KeyMismatch)
    );
}

#[test]
fn other_formats_and_garbage_are_refused() {
    let newer = json!({ "format": 2, "somethingElse": true }).to_string();
    assert_eq!(
        Vault::from_json(newer.as_bytes()),
        Err(Error::UnsupportedVersion)
    );
    assert_eq!(Vault::from_json(b"not json"), Err(Error::BadVault));
    assert_eq!(
        Vault::from_json(&vec![b' '; MAX_VAULT_BYTES + 1]),
        Err(Error::TooLarge)
    );
}

#[test]
fn keys_are_not_printed() {
    let (vault, key) = vault();
    assert_eq!(format!("{key:?}"), "DataKey(..)");
    assert!(!format!("{vault:?}").contains(&vault.wrapped_key));
    assert_eq!(DataKey::from_bytes(&[0; 31]), Err(Error::BadDataKey));
    assert_eq!(DataKey::from_bytes(key.as_bytes()), Ok(key));
}

#[test]
fn devices_settle_on_the_smallest_vault_the_passphrase_opens() {
    let mut vaults: Vec<Vault> = (0..3).map(|_| vault().0).collect();
    vaults.sort_by(|a, b| a.vault_id.cmp(&b.vault_id));
    vaults[0] = Vault {
        vault_id: vaults[0].vault_id.clone(),
        ..Vault::create_with("another passphrase", CHEAP).unwrap().0
    };
    let ids: Vec<&str> = vaults.iter().map(Vault::vault_id).collect();
    let none = BTreeSet::new();
    let choose = |pinned| choose_with(&vaults, "correct horse", pinned, &none, CHEAP);

    let chosen = choose(None).unwrap();
    assert_eq!(chosen.vault.vault_id(), ids[1]);
    assert_eq!(chosen.merge_from.len(), 1);
    assert_eq!(chosen.merge_from[0].0.vault_id(), ids[2]);
    assert_eq!(choose(Some(ids[2])).unwrap().vault.vault_id(), ids[1]);
    assert_eq!(choose(Some(ids[0])).err(), Some(Error::WrongPassphrase));
    assert_eq!(choose(Some("gone")).err(), Some(Error::VaultMissing));
    assert_eq!(
        choose_with(&[], "correct horse", None, &none, CHEAP).err(),
        Some(Error::NoVault)
    );
    assert_eq!(
        choose_with(&[], "correct horse", Some("pinned"), &none, CHEAP).err(),
        Some(Error::VaultMissing)
    );
    assert!(has_smaller_vault(ids.iter().copied(), ids[1], &none));
    assert!(!has_smaller_vault(ids.iter().copied(), ids[0], &none));
}

#[test]
fn an_abandoned_vault_is_never_chosen_again() {
    let mut vaults: Vec<Vault> = (0..2).map(|_| vault().0).collect();
    vaults.sort_by(|a, b| a.vault_id.cmp(&b.vault_id));
    let (old, new) = (vaults[0].vault_id(), vaults[1].vault_id());
    let abandoned = BTreeSet::from([old.to_string()]);
    let choose = |listed, pinned| choose_with(listed, "correct horse", pinned, &abandoned, CHEAP);

    for pinned in [None, Some(new)] {
        let chosen = choose(&vaults[..], pinned).unwrap();
        assert_eq!(chosen.vault.vault_id(), new);
        assert!(chosen.merge_from.is_empty());
    }
    assert!(!has_smaller_vault([old, new], new, &abandoned));
    assert_eq!(choose(&vaults[..1], None).err(), Some(Error::NoVault));
    assert_eq!(
        choose(&vaults[..], Some(old)).err(),
        Some(Error::VaultMissing)
    );
}
