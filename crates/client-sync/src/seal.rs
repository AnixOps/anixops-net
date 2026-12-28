//! A device file: magic, format version, the device's sequence number, a fresh random nonce and the encrypted
//! document. The version, the sequence number, the vault and the device are authenticated, so a file renamed or
//! moved to another vault does not open.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::util::{check_identifier, push_field, random};
use crate::{DataKey, Document, Error};

const MAGIC: &[u8; 4] = b"AXSY";
const FORMAT: u8 = 1;
const NONCE_LEN: usize = 24;
const SEQUENCE_LEN: usize = 8;
const HEADER_LEN: usize = MAGIC.len() + 1 + SEQUENCE_LEN + NONCE_LEN;
/// Far above any configuration; bounds what a storage provider can make a device decrypt.
const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

/// What an opened device file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The number of this write by its device.
    pub sequence: u64,
    pub document: Document,
}

/// Whether a file is older than one already seen from the same device: the storage returned an old copy. A
/// device that has not seen the file before cannot tell.
pub fn is_rollback(highest_seen: Option<u64>, sequence: u64) -> bool {
    highest_seen.is_some_and(|highest| sequence < highest)
}

/// The content of `devices/<device>.bin`. `sequence` goes up with every write of this device's file.
pub fn seal_device(
    key: &DataKey,
    vault_id: &str,
    device_id: &str,
    sequence: u64,
    document: &Document,
) -> Result<Vec<u8>, Error> {
    let aad = aad(vault_id, device_id, sequence)?;
    let plain = Zeroizing::new(serde_json::to_vec(document).map_err(|_| Error::BadDocument)?);
    let nonce = random::<NONCE_LEN>()?;
    let sealed = cipher(key)?
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &plain,
                aad: &aad,
            },
        )
        .map_err(|_| Error::TooLarge)?;
    if HEADER_LEN + sealed.len() > MAX_FILE_BYTES {
        return Err(Error::TooLarge);
    }
    let mut file = Vec::with_capacity(HEADER_LEN + sealed.len());
    file.extend_from_slice(MAGIC);
    file.push(FORMAT);
    file.extend_from_slice(&sequence.to_be_bytes());
    file.extend_from_slice(&nonce);
    file.extend_from_slice(&sealed);
    Ok(file)
}

/// The sequence number and document in the file named for `device_id`.
pub fn open_device(
    key: &DataKey,
    vault_id: &str,
    device_id: &str,
    file: &[u8],
) -> Result<Opened, Error> {
    if file.len() > MAX_FILE_BYTES {
        return Err(Error::TooLarge);
    }
    let rest = file.strip_prefix(MAGIC).ok_or(Error::BadDeviceFile)?;
    let (&format, rest) = rest.split_first().ok_or(Error::BadDeviceFile)?;
    if format != FORMAT {
        return Err(Error::UnsupportedVersion);
    }
    if rest.len() < SEQUENCE_LEN + NONCE_LEN {
        return Err(Error::BadDeviceFile);
    }
    let (sequence, rest) = rest.split_at(SEQUENCE_LEN);
    let sequence = u64::from_be_bytes(sequence.try_into().map_err(|_| Error::BadDeviceFile)?);
    let aad = aad(vault_id, device_id, sequence)?;
    let (nonce, sealed) = rest.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::BadDeviceFile)?;
    let plain = cipher(key)?
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: sealed,
                aad: &aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Decrypt)?;
    let document = serde_json::from_slice(&plain).map_err(|_| Error::BadDocument)?;
    Ok(Opened { sequence, document })
}

fn cipher(key: &DataKey) -> Result<XChaCha20Poly1305, Error> {
    XChaCha20Poly1305::new_from_slice(key.as_bytes()).map_err(|_| Error::BadDataKey)
}

fn aad(vault_id: &str, device_id: &str, sequence: u64) -> Result<Vec<u8>, Error> {
    check_identifier(vault_id)?;
    check_identifier(device_id)?;
    let mut aad = b"anixops-sync-device".to_vec();
    aad.push(FORMAT);
    push_field(&mut aad, vault_id.as_bytes());
    push_field(&mut aad, device_id.as_bytes());
    aad.extend_from_slice(&sequence.to_be_bytes());
    Ok(aad)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn key(byte: u8) -> DataKey {
        DataKey::from_bytes(&[byte; 32]).unwrap()
    }

    fn document() -> Document {
        serde_json::from_value(json!({
            "records": [{
                "id": "x",
                "kind": "source",
                "clock": {"ms": 1, "counter": 0, "device": "d"},
                "payload": {"url": "https://secret.example"},
                "addedLater": 1,
            }],
        }))
        .unwrap()
    }

    fn sealed() -> Vec<u8> {
        seal_device(&key(1), "vault", "device", 7, &document()).unwrap()
    }

    #[test]
    fn a_device_file_round_trips_and_hides_its_content() {
        let file = sealed();
        assert_eq!(
            open_device(&key(1), "vault", "device", &file),
            Ok(Opened {
                sequence: 7,
                document: document()
            })
        );
        assert!(!file.windows(6).any(|w| w == b"secret"));
        assert_ne!(file, sealed(), "every write has a new nonce");
    }

    #[test]
    fn another_key_vault_or_device_does_not_open_it() {
        let file = sealed();
        for (key, vault, device) in [
            (key(2), "vault", "device"),
            (key(1), "vault2", "device"),
            (key(1), "vault", "device2"),
            (key(1), "device", "vault"),
        ] {
            assert_eq!(open_device(&key, vault, device, &file), Err(Error::Decrypt));
        }
    }

    #[test]
    fn tampering_and_truncation_are_detected() {
        let file = sealed();
        for at in [
            MAGIC.len() + 1,
            MAGIC.len() + 1 + SEQUENCE_LEN,
            HEADER_LEN,
            file.len() - 1,
        ] {
            let mut changed = file.clone();
            changed[at] ^= 1;
            assert_eq!(
                open_device(&key(1), "vault", "device", &changed),
                Err(Error::Decrypt)
            );
        }
        for length in 0..HEADER_LEN {
            assert!(open_device(&key(1), "vault", "device", &file[..length]).is_err());
        }
        let mut newer = file.clone();
        newer[MAGIC.len()] = 2;
        assert_eq!(
            open_device(&key(1), "vault", "device", &newer),
            Err(Error::UnsupportedVersion)
        );
    }

    #[test]
    fn an_older_sequence_is_a_rollback() {
        assert!(!is_rollback(None, 0));
        assert!(!is_rollback(Some(3), 3));
        assert!(!is_rollback(Some(3), 4));
        assert!(is_rollback(Some(3), 2));
    }

    #[test]
    fn identifiers_that_are_not_file_names_are_refused() {
        assert_eq!(
            seal_device(&key(1), "vault", "../device", 1, &document()),
            Err(Error::BadIdentifier)
        );
    }
}
