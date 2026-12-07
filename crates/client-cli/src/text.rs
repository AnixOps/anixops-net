//! The tool's wording: the shared catalogue (`client-strings`, ids `cli.*`) in the user's language.

use client_strings::Language;

/// The wording in one language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words(pub Language);

impl Words {
    pub fn t(self, id: &str) -> &'static str {
        client_strings::text(self.0, id)
    }

    pub fn f(self, id: &str, values: &[&str]) -> String {
        client_strings::format(self.0, id, values)
    }
}

/// The language to use: `ANIXOPS_LANG` (a language id such as `zh-Hant`, or a locale) first, then the locale
/// of the environment (`LC_ALL`, `LC_MESSAGES`, `LANG`), then on Windows the user's display language.
/// Anything else reads English.
pub fn detect(
    environment: impl Fn(&str) -> Option<String>,
    system: impl Fn() -> Option<String>,
) -> Language {
    for name in ["ANIXOPS_LANG", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(value) = environment(name).filter(|value| !value.trim().is_empty()) {
            let value = value.trim();
            return Language::from_id(value).unwrap_or_else(|| Language::preferred(value));
        }
    }
    system().map_or(Language::English, |locale| Language::preferred(&locale))
}

/// The user's display language on Windows, such as `zh-CN`; nothing elsewhere.
#[cfg(windows)]
pub fn system_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buffer = [0u16; 85];
    // SAFETY: the buffer is as long as the length told; the call writes a NUL-terminated name into it.
    let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    (length > 1).then(|| String::from_utf16_lossy(&buffer[..(length as usize) - 1]))
}

#[cfg(not(windows))]
pub fn system_locale() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn the_tool_variable_wins() {
        let language = detect(
            env(&[("ANIXOPS_LANG", "zh-Hant"), ("LANG", "en_US.UTF-8")]),
            || None,
        );
        assert_eq!(language, Language::TraditionalChinese);
    }

    #[test]
    fn the_locale_decides_without_it() {
        assert_eq!(
            detect(env(&[("LANG", "zh_CN.UTF-8")]), || None),
            Language::Chinese
        );
        assert_eq!(
            detect(env(&[("LC_ALL", "zh_TW.UTF-8"), ("LANG", "en_US")]), || {
                None
            }),
            Language::TraditionalChinese
        );
        assert_eq!(detect(env(&[("LANG", "C")]), || None), Language::English);
    }

    #[test]
    fn the_system_language_is_the_last_resort() {
        assert_eq!(detect(env(&[]), || Some("zh-CN".into())), Language::Chinese);
        assert_eq!(detect(env(&[]), || None), Language::English);
    }
}
