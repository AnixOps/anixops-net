//! The sync passphrase as the key derivation takes it: every device derives from the same bytes, however its
//! keyboard composed them. Spaces of any width become U+0020, then the text is put in NFC. Nothing is trimmed,
//! case-folded or compatibility-mapped.

use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::Error;

/// The fewest characters (Unicode scalar values after normalization) of a new passphrase.
pub const MIN_PASSPHRASE_CHARS: usize = 12;

/// The Unicode space separators (category Zs).
fn is_space_separator(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// The normalized copy is wiped when dropped. It is sized ahead so that growing leaves no copy behind; the
/// normalizer's few characters of working memory are not wiped.
pub(crate) fn normalize(passphrase: &str) -> Zeroizing<String> {
    let spaced = passphrase
        .chars()
        .map(|c| if is_space_separator(c) { ' ' } else { c });
    let mut out = Zeroizing::new(String::with_capacity(passphrase.len() * 3));
    out.extend(spaced.nfc());
    out
}

/// Whether a normalized passphrase may protect a vault. Opening one does not ask this.
pub(crate) fn check_new(normalized: &str) -> Result<(), Error> {
    if normalized.is_empty() {
        return Err(Error::EmptyPassphrase);
    }
    if normalized.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(Error::PassphraseTooShort);
    }
    Ok(())
}
