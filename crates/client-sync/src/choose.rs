//! Which of the vaults in the storage a device syncs with. Two devices can create one at the same time; all of
//! them settle on the smallest vault identifier that the passphrase opens.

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
}

/// Chooses among the listed vaults. With a pinned identifier that vault must be listed, and only it or a smaller
/// one can be chosen. [`Error::NoVault`] is returned only when nothing is pinned and nothing is listed: the one
/// case in which a new vault may be created.
pub fn choose_vault<'a>(
    vaults: &'a [Vault],
    passphrase: &str,
    pinned: Option<&str>,
) -> Result<Chosen<'a>, Error> {
    choose(vaults, pinned, |vault| vault.open(passphrase))
}

/// Whether the listing holds a vault that should replace the pinned one: the caller then asks for the
/// passphrase and calls [`choose_vault`] again.
pub fn has_smaller_vault<'a>(listed: impl IntoIterator<Item = &'a str>, pinned: &str) -> bool {
    listed.into_iter().any(|id| id < pinned)
}

fn choose<'a>(
    vaults: &'a [Vault],
    pinned: Option<&str>,
    open: impl Fn(&Vault) -> Result<DataKey, Error>,
) -> Result<Chosen<'a>, Error> {
    match pinned {
        Some(id) if !vaults.iter().any(|v| v.vault_id() == id) => return Err(Error::VaultMissing),
        None if vaults.is_empty() => return Err(Error::NoVault),
        _ => {}
    }
    let mut sorted: Vec<&Vault> = vaults.iter().collect();
    sorted.sort_by(|a, b| a.vault_id().cmp(b.vault_id()));
    let mut opened = Vec::new();
    let mut failure = Error::WrongPassphrase;
    for vault in sorted {
        match open(vault) {
            Ok(key) => opened.push((vault, key)),
            Err(error) => failure = error,
        }
    }
    let allowed = |vault: &Vault| pinned.is_none_or(|id| vault.vault_id() <= id);
    if !opened.first().is_some_and(|(vault, _)| allowed(vault)) {
        return Err(failure);
    }
    let (vault, key) = opened.remove(0);
    Ok(Chosen {
        vault,
        key,
        merge_from: opened,
    })
}

/// For tests, with a cheap derivation.
#[cfg(test)]
pub(crate) fn choose_with<'a>(
    vaults: &'a [Vault],
    passphrase: &str,
    pinned: Option<&str>,
    policy: Policy,
) -> Result<Chosen<'a>, Error> {
    choose(vaults, pinned, |vault| vault.open_with(passphrase, policy))
}
