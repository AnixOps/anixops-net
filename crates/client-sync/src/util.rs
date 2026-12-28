use crate::Error;

const HEX: &[u8; 16] = b"0123456789abcdef";
/// The longest vault or device identifier.
pub const MAX_IDENTIFIER: usize = 64;

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// Bytes of a lower or upper case hex string; `None` when it is not one.
pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| {
        char::from(c)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    (0..bytes.len())
        .step_by(2)
        .map(|at| Some((digit(bytes[at])? << 4) | digit(bytes[at + 1])?))
        .collect()
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes)
}

/// Vault and device identifiers name files and are authenticated, so they are kept plain.
pub(crate) fn check_identifier(id: &str) -> Result<(), Error> {
    let allowed = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
    if id.is_empty() || id.len() > MAX_IDENTIFIER || !id.bytes().all(allowed) {
        return Err(Error::BadIdentifier);
    }
    Ok(())
}

/// A new random device identifier, made once per installation.
pub fn new_device_id() -> Result<String, Error> {
    Ok(hex(&random::<16>()?))
}

/// Appends `bytes` with its length in front, so that concatenated fields cannot be read in two ways.
pub(crate) fn push_field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        let bytes = [0u8, 1, 0x7f, 0x80, 0xff];
        assert_eq!(unhex(&hex(&bytes)).as_deref(), Some(&bytes[..]));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
        assert_eq!(unhex("é"), None);
    }

    #[test]
    fn identifiers_are_checked() {
        assert!(check_identifier(&new_device_id().unwrap()).is_ok());
        for bad in ["", "../x", "a/b", "a b", &"a".repeat(65)] {
            assert_eq!(check_identifier(bad), Err(Error::BadIdentifier));
        }
    }
}
