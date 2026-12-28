//! `vault.json`: the random data key, wrapped with a key derived from the sync passphrase.

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::passphrase::{check_new, normalize};
use crate::util::{check_identifier, hex, push_field, random, unhex};
use crate::Error;

const FORMAT: u32 = 1;
const ALGORITHM: &str = "argon2id";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const WRAPPED_LEN: usize = KEY_LEN + 16;
const SALT_LEN: usize = 16;
const MAX_SALT_LEN: usize = 64;
const MAX_VAULT_BYTES: usize = 64 * 1024;

/// The cost of one key derivation.
#[derive(Debug, Clone, Copy)]
struct Cost {
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
}

/// The costs accepted from a vault. New vaults use `floor`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Policy {
    floor: Cost,
    ceiling: Cost,
}

/// `vault.json` comes from the storage provider: the floor stops it from weakening the derivation of a new
/// passphrase wrap, the ceiling from exhausting the device's memory or time.
const POLICY: Policy = Policy {
    floor: Cost {
        memory_kib: 64 * 1024,
        iterations: 3,
        parallelism: 1,
    },
    ceiling: Cost {
        memory_kib: 128 * 1024,
        iterations: 6,
        parallelism: 4,
    },
};

/// The key that encrypts device files. Kept by the platform's key store, never in the synced data.
#[derive(Clone, PartialEq, Eq)]
pub struct DataKey(Zeroizing<[u8; KEY_LEN]>);

impl DataKey {
    /// A key read back from the key store.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != KEY_LEN {
            return Err(Error::BadDataKey);
        }
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        key.copy_from_slice(bytes);
        Ok(DataKey(key))
    }

    /// For the key store only.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0[..]
    }
}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataKey(..)")
    }
}

/// How the wrapping key is derived; written into the vault.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KdfParams {
    pub algorithm: String,
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
    /// Hex.
    pub salt: String,
}

impl KdfParams {
    /// The salt, after checking that the parameters are acceptable.
    fn check(&self, policy: Policy) -> Result<Vec<u8>, Error> {
        let Policy { floor, ceiling } = policy;
        let accepted = self.algorithm == ALGORITHM
            && (floor.memory_kib..=ceiling.memory_kib).contains(&self.memory_kib)
            && (floor.iterations..=ceiling.iterations).contains(&self.iterations)
            && (floor.parallelism..=ceiling.parallelism).contains(&self.parallelism);
        if !accepted {
            return Err(Error::KdfParams);
        }
        let salt = unhex(&self.salt).ok_or(Error::BadVault)?;
        if !(SALT_LEN..=MAX_SALT_LEN).contains(&salt.len()) {
            return Err(Error::BadVault);
        }
        Ok(salt)
    }

    fn derive(&self, passphrase: &str, salt: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, Error> {
        let params = Params::new(
            self.memory_kib,
            self.iterations,
            self.parallelism,
            Some(KEY_LEN),
        )
        .map_err(|_| Error::KdfParams)?;
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), salt, &mut key[..])
            .map_err(|_| Error::KdfParams)?;
        Ok(key)
    }
}

/// The content of `vault.json`. Every field is authenticated by the wrap; fields this version does not know are
/// ignored, so a newer version that needs one raises `format`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vault {
    format: u32,
    vault_id: String,
    /// Goes up with every new wrap of the key, and is authenticated by it.
    generation: u64,
    kdf: KdfParams,
    nonce: String,
    wrapped_key: String,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault")
            .field("format", &self.format)
            .field("vault_id", &self.vault_id)
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// A new vault with a new data key. The caller writes it only when [`crate::choose_vault`] found none.
    /// The passphrase needs [`crate::MIN_PASSPHRASE_CHARS`] characters.
    pub fn create(passphrase: &str) -> Result<(Vault, DataKey), Error> {
        Self::create_with(passphrase, POLICY)
    }

    /// The data key, given the sync passphrase. Needs the derivation's memory (64 MiB or more).
    pub fn open(&self, passphrase: &str) -> Result<DataKey, Error> {
        self.open_with(passphrase, POLICY)
    }

    /// The same vault and data key under a new passphrase and the next generation, to replace `vault.json`.
    /// `held` is the key this device uses: a vault that wraps another one is refused. Whoever has the data key
    /// keeps it; revoking access takes a new vault.
    pub fn change_passphrase(&self, old: &str, new: &str, held: &DataKey) -> Result<Vault, Error> {
        self.change_with(old, new, held, POLICY)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether this is an older wrap than one already seen: the storage returned an old `vault.json`.
    pub fn is_rollback(&self, highest_seen: u64) -> bool {
        self.generation < highest_seen
    }

    pub fn vault_id(&self) -> &str {
        &self.vault_id
    }

    pub fn kdf(&self) -> &KdfParams {
        &self.kdf
    }

    pub fn from_json(bytes: &[u8]) -> Result<Vault, Error> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        if bytes.len() > MAX_VAULT_BYTES {
            return Err(Error::TooLarge);
        }
        // The format is read alone first: a newer format may have other fields.
        let header: Header = serde_json::from_slice(bytes).map_err(|_| Error::BadVault)?;
        if header.format != FORMAT {
            return Err(Error::UnsupportedVersion);
        }
        serde_json::from_slice(bytes).map_err(|_| Error::BadVault)
    }

    pub fn to_json(&self) -> Result<Vec<u8>, Error> {
        serde_json::to_vec_pretty(self).map_err(|_| Error::BadVault)
    }

    fn create_with(passphrase: &str, policy: Policy) -> Result<(Vault, DataKey), Error> {
        let key = DataKey(Zeroizing::new(random::<KEY_LEN>()?));
        let vault_id = hex(&random::<16>()?);
        let passphrase = normalize(passphrase);
        check_new(&passphrase)?;
        let vault = Self::wrap(vault_id, 1, &key, &passphrase, policy.floor)?;
        Ok((vault, key))
    }

    pub(crate) fn open_with(&self, passphrase: &str, policy: Policy) -> Result<DataKey, Error> {
        if self.format != FORMAT {
            return Err(Error::UnsupportedVersion);
        }
        check_identifier(&self.vault_id)?;
        let salt = self.kdf.check(policy)?;
        let nonce: [u8; NONCE_LEN] = unhex(&self.nonce)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(Error::BadVault)?;
        let wrapped = unhex(&self.wrapped_key)
            .filter(|bytes| bytes.len() == WRAPPED_LEN)
            .ok_or(Error::BadVault)?;
        let wrapping = self.kdf.derive(&normalize(passphrase), &salt)?;
        let aad = wrap_aad(&self.vault_id, self.generation, &self.kdf, &salt);
        let cipher =
            XChaCha20Poly1305::new_from_slice(&wrapping[..]).map_err(|_| Error::BadVault)?;
        let plain = cipher
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &wrapped,
                    aad: &aad,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Error::WrongPassphrase)?;
        DataKey::from_bytes(&plain)
    }

    fn change_with(
        &self,
        old: &str,
        new: &str,
        held: &DataKey,
        policy: Policy,
    ) -> Result<Vault, Error> {
        let new = normalize(new);
        check_new(&new)?;
        let key = self.open_with(old, policy)?;
        if key != *held {
            return Err(Error::KeyMismatch);
        }
        let generation = self.generation.checked_add(1).ok_or(Error::BadVault)?;
        // The cost stays: it was accepted, and a newer version may have raised it.
        let cost = Cost {
            memory_kib: self.kdf.memory_kib,
            iterations: self.kdf.iterations,
            parallelism: self.kdf.parallelism,
        };
        Self::wrap(self.vault_id.clone(), generation, &key, &new, cost)
    }

    /// `passphrase` is already normalized.
    fn wrap(
        vault_id: String,
        generation: u64,
        key: &DataKey,
        passphrase: &str,
        cost: Cost,
    ) -> Result<Vault, Error> {
        let salt = random::<SALT_LEN>()?;
        let nonce = random::<NONCE_LEN>()?;
        let kdf = KdfParams {
            algorithm: ALGORITHM.to_string(),
            memory_kib: cost.memory_kib,
            iterations: cost.iterations,
            parallelism: cost.parallelism,
            salt: hex(&salt),
        };
        let wrapping = kdf.derive(passphrase, &salt)?;
        let aad = wrap_aad(&vault_id, generation, &kdf, &salt);
        let cipher =
            XChaCha20Poly1305::new_from_slice(&wrapping[..]).map_err(|_| Error::BadVault)?;
        let wrapped = cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: key.as_bytes(),
                    aad: &aad,
                },
            )
            .map_err(|_| Error::BadVault)?;
        Ok(Vault {
            format: FORMAT,
            vault_id,
            generation,
            kdf,
            nonce: hex(&nonce),
            wrapped_key: hex(&wrapped),
        })
    }
}

fn wrap_aad(vault_id: &str, generation: u64, kdf: &KdfParams, salt: &[u8]) -> Vec<u8> {
    let mut aad = b"anixops-sync-vault".to_vec();
    aad.extend_from_slice(&FORMAT.to_be_bytes());
    push_field(&mut aad, vault_id.as_bytes());
    aad.extend_from_slice(&generation.to_be_bytes());
    push_field(&mut aad, kdf.algorithm.as_bytes());
    for number in [kdf.memory_kib, kdf.iterations, kdf.parallelism] {
        aad.extend_from_slice(&number.to_be_bytes());
    }
    push_field(&mut aad, salt);
    aad
}

#[cfg(test)]
#[path = "vault_tests.rs"]
mod tests;
