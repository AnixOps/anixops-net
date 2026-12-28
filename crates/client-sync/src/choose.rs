//! Which of the vaults in the storage a device syncs with. Two devices can create one at the same time; all of
//! them settle on the smallest vault identifier that the passphrase opens.
//!
//! "Reset sync" abandons a vault because its key or passphrase leaked. A device that leaves a vault that way
//! keeps its identifier for good and passes it as `abandoned`: it is never chosen or merged from again.

use std::collections::BTreeSet;

#[cfg(test)]
use crate::vault::Policy;
use crate::{DataKey, Error, Vault};

/// The vault to use, and the others the passphrase also opens.
#[derive(Debug)]
pub struct Chosen<'a> {
    /// The caller pins its identifier.
    pub vault: &'a Vault,
    pub key: DataKey,
    /// Their device files are merged into the replica; they are never deleted.
    pub merge_from: Vec<(&'a Vault, DataKey)>,
    /// The listed ones that did not open, and why.
    pub unopened: Vec<(&'a Vault, Error)>,
}

/// Chooses among the listed vaults. With a pinned identifier that vault must be listed, and only it or a smaller
/// one can be chosen. Abandoned vaults count as not listed. [`Error::NoVault`] is returned only when nothing is
/// pinned and no other vault is listed: the one case in which a new vault may be created.
pub fn choose_vault<'a>(
    vaults: &'a [Vault],
    passphrase: &str,
    pinned: Option<&str>,
    abandoned: &BTreeSet<String>,
) -> Result<Chosen<'a>, Error> {
    choose(vaults, pinned, abandoned, |vault| vault.open(passphrase))
}

/// Whether the listing holds a vault that should replace the pinned one: the caller then asks for the
/// passphrase and calls [`choose_vault`] again.
pub fn has_smaller_vault<'a>(
    listed: impl IntoIterator<Item = &'a str>,
    pinned: &str,
    abandoned: &BTreeSet<String>,
) -> bool {
    listed
        .into_iter()
        .any(|id| id < pinned && !abandoned.contains(id))
}

fn choose<'a>(
    vaults: &'a [Vault],
    pinned: Option<&str>,
    abandoned: &BTreeSet<String>,
    open: impl Fn(&Vault) -> Result<DataKey, Error>,
) -> Result<Chosen<'a>, Error> {
    let mut sorted: Vec<&Vault> = vaults
        .iter()
        .filter(|v| !abandoned.contains(v.vault_id()))
        .collect();
    match pinned {
        Some(id) if !sorted.iter().any(|v| v.vault_id() == id) => return Err(Error::VaultMissing),
        None if sorted.is_empty() => return Err(Error::NoVault),
        _ => {}
    }
    sorted.sort_by(|a, b| a.vault_id().cmp(b.vault_id()));
    let mut opened = Vec::new();
    let mut unopened = Vec::new();
    for vault in sorted {
        match open(vault) {
            Ok(key) => opened.push((vault, key)),
            Err(error) => unopened.push((vault, error)),
        }
    }
    let allowed = |vault: &Vault| pinned.is_none_or(|id| vault.vault_id() <= id);
    if !opened.first().is_some_and(|(vault, _)| allowed(vault)) {
        let failure = unopened.last().map(|(_, error)| *error);
        return Err(failure.unwrap_or(Error::WrongPassphrase));
    }
    let (vault, key) = opened.remove(0);
    Ok(Chosen {
        vault,
        key,
        merge_from: opened,
        unopened,
    })
}

/// For tests, with a cheap derivation.
#[cfg(test)]
pub(crate) fn choose_with<'a>(
    vaults: &'a [Vault],
    passphrase: &str,
    pinned: Option<&str>,
    abandoned: &BTreeSet<String>,
    policy: Policy,
) -> Result<Chosen<'a>, Error> {
    choose(vaults, pinned, abandoned, |vault| {
        vault.open_with(passphrase, policy)
    })
}
