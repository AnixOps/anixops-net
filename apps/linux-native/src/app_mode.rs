//! How the app is used (proxy or network debugging) and what the first start has settled (the user agreement, the
//! mode), without GTK. The same two things the Apple apps keep (`AppMode`, `TermsConsent`): the choice is the window's
//! own and is kept in `app.json` beside `ui.json`, so a window that is started again opens as it was left.
//!
//! The mode decides which pages the sidebar offers and where the window opens: the proxy mode has them all and opens
//! on the overview; the debugging mode puts requests, rewrites (extensions) and the exit (proxies, rules) first and
//! opens on the requests ([`visible`], [`home`]). Nothing is deleted by a change of mode, and the core does not know
//! it: both modes use the same engine (docs/debug-mode.md).

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::sections;

/// The version of the user agreement the user agreed to; a newer text asks again.
pub const TERMS_VERSION: u32 = 1;

/// The two ways the app is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppMode {
    /// Subscriptions, nodes and routing rules, for everyday browsing.
    #[default]
    Proxy,
    /// Capture, HTTPS decryption, rewrites and replay.
    Debug,
}

impl AppMode {
    /// The modes in the order the pop-up offers them.
    pub const ALL: [AppMode; 2] = [AppMode::Proxy, AppMode::Debug];

    pub fn id(self) -> &'static str {
        match self {
            AppMode::Proxy => "proxy",
            AppMode::Debug => "debug",
        }
    }

    pub fn from_id(id: &str) -> Option<AppMode> {
        match id {
            "proxy" => Some(AppMode::Proxy),
            "debug" => Some(AppMode::Debug),
            _ => None,
        }
    }

    /// The wording id of the mode's name.
    pub fn wording(self) -> &'static str {
        match self {
            AppMode::Proxy => "settings.mode.proxy",
            AppMode::Debug => "settings.mode.debug",
        }
    }
}

/// Whether the sidebar row of a section is offered in `mode`. The page that is open stays (`current`), so that a
/// change of mode never leaves the window on a page without a row.
pub fn visible(mode: AppMode, section: &str, current: bool) -> bool {
    match mode {
        AppMode::Proxy => true,
        AppMode::Debug => {
            current
                || matches!(
                    section,
                    sections::REQUESTS
                        | sections::EXTENSIONS
                        | sections::PROXIES
                        | sections::RULES
                        | sections::MESH
                )
        }
    }
}

/// The wording id of a section's name in `mode`: the extensions are "Rewrite" in debug mode.
pub fn title(mode: AppMode, section: &sections::Section) -> &'static str {
    match mode {
        AppMode::Debug if section.id == sections::EXTENSIONS => "nav.rewrite",
        _ => section.title,
    }
}

/// The page the window opens on when the user did not ask for one.
pub fn home(mode: AppMode) -> &'static str {
    match mode {
        AppMode::Proxy => sections::OVERVIEW,
        AppMode::Debug => sections::REQUESTS,
    }
}

/// What the first start settled and what the user chose since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppPrefs {
    /// `None` until the user chose (or until an earlier user of this account is recognised, [`AppPrefs::settle_existing`]).
    pub mode: Option<AppMode>,
    /// The version of the user agreement that was agreed to.
    pub terms: Option<u32>,
}

impl AppPrefs {
    /// `$XDG_CONFIG_HOME/anixops-net/app.json`, else `~/.config/anixops-net/app.json`.
    pub fn path() -> Option<PathBuf> {
        crate::settings::UiPrefs::path().map(|path| path.with_file_name("app.json"))
    }

    /// What was saved; nothing chosen when nothing was or the file does not read.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read(path).ok())
            .map(|bytes| Self::parse(&bytes))
            .unwrap_or_default()
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
            return Self::default();
        };
        Self {
            mode: value
                .get("mode")
                .and_then(Value::as_str)
                .and_then(AppMode::from_id),
            terms: value
                .get("terms")
                .and_then(Value::as_u64)
                .and_then(|version| u32::try_from(version).ok()),
        }
    }

    pub fn to_json(self) -> Value {
        json!({
            "mode": self.mode.map(AppMode::id),
            "terms": self.terms,
        })
    }

    pub fn save(self) -> Result<(), String> {
        let path = Self::path().ok_or("no configuration folder")?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec(&self.to_json()).map_err(|error| error.to_string())?;
        std::fs::write(path, bytes).map_err(|error| error.to_string())
    }

    /// The mode in use: the proxy until another is chosen.
    pub fn mode_in_use(self) -> AppMode {
        self.mode.unwrap_or_default()
    }

    /// Whether the user agreement is still to be agreed to.
    pub fn needs_terms(self) -> bool {
        self.terms.is_none_or(|version| version < TERMS_VERSION)
    }

    /// Whether the mode is still to be chosen.
    pub fn needs_mode(self) -> bool {
        self.mode.is_none()
    }

    /// Someone who used the app before there were modes (they saved a colour scheme or a language, or have nodes) keeps
    /// the proxy and is not asked which mode they want (docs/debug-mode.md).
    pub fn settle_existing(self, used_before: bool) -> Self {
        if self.mode.is_none() && used_before {
            Self {
                mode: Some(AppMode::Proxy),
                ..self
            }
        } else {
            self
        }
    }
}

/// What the window does on a start: the user agreement and the mode choice are only asked of a person's own start. A
/// window that is pointed at a core of its own (`--socket`), or that takes a picture, is a test's or a screenshot's
/// and is not asked; `--first-run show` asks anyway (for the test of the first start itself).
pub fn asks_on_start(socket_given: bool, screenshot: bool, forced: Option<bool>) -> bool {
    forced.unwrap_or(!(socket_given || screenshot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extensions_are_called_rewrite_in_debug_mode() {
        let extensions = sections::find(sections::EXTENSIONS).expect("the extensions");
        assert_eq!(title(AppMode::Proxy, extensions), "nav.extensions");
        assert_eq!(title(AppMode::Debug, extensions), "nav.rewrite");
        for language in client_strings::Language::ALL {
            assert!(client_strings::find(language, "nav.rewrite").is_some());
        }
    }

    #[test]
    fn the_proxy_has_every_page_and_debugging_the_four_that_matter() {
        for section in sections::ALL {
            assert!(visible(AppMode::Proxy, section.id, false));
        }
        assert!(!visible(AppMode::Debug, sections::OVERVIEW, false));
        assert!(!visible(AppMode::Debug, sections::ACTIVITY, false));
        for id in [
            sections::REQUESTS,
            sections::EXTENSIONS,
            sections::PROXIES,
            sections::RULES,
        ] {
            assert!(visible(AppMode::Debug, id, false), "{id}");
        }
        // The page that is open keeps its row.
        assert!(visible(AppMode::Debug, sections::OVERVIEW, true));
        assert_eq!(home(AppMode::Proxy), sections::OVERVIEW);
        assert_eq!(home(AppMode::Debug), sections::REQUESTS);
        assert!(sections::find(home(AppMode::Debug)).is_some());
    }

    #[test]
    fn the_choice_is_read_and_written_as_it_was() {
        let prefs = AppPrefs {
            mode: Some(AppMode::Debug),
            terms: Some(1),
        };
        let bytes = serde_json::to_vec(&prefs.to_json()).unwrap();
        assert_eq!(AppPrefs::parse(&bytes), prefs);
        assert_eq!(AppPrefs::parse(b"not json"), AppPrefs::default());
        assert_eq!(
            AppPrefs::parse(br#"{"mode":"elsewhere","terms":-1}"#),
            AppPrefs::default()
        );
    }

    #[test]
    fn the_first_start_asks_for_both_and_an_earlier_user_only_for_the_agreement() {
        let fresh = AppPrefs::default();
        assert!(fresh.needs_terms() && fresh.needs_mode());
        let earlier = fresh.settle_existing(true);
        assert_eq!(earlier.mode, Some(AppMode::Proxy));
        assert!(earlier.needs_terms() && !earlier.needs_mode());
        let agreed = AppPrefs {
            terms: Some(TERMS_VERSION),
            ..earlier
        };
        assert!(!agreed.needs_terms());
        // A chosen mode is not replaced.
        let chosen = AppPrefs {
            mode: Some(AppMode::Debug),
            terms: None,
        };
        assert_eq!(chosen.settle_existing(true).mode, Some(AppMode::Debug));
    }

    #[test]
    fn a_test_or_a_picture_is_not_asked() {
        assert!(asks_on_start(false, false, None));
        assert!(!asks_on_start(true, false, None));
        assert!(!asks_on_start(false, true, None));
        assert!(asks_on_start(true, true, Some(true)));
        assert!(!asks_on_start(false, false, Some(false)));
    }
}
