//! Whether the daemon is the version of the window, and how a command it did not take is worded.
//!
//! The window and the daemon are separate programs: a window can reach a daemon of another version (an older package still
//! running after the window was updated). The window then says so, instead of leaving switches without effect. The
//! Windows window decides the same way (apps/windows-native/src/AnixOps.Net.Presentation/CoreCompat.cs).

use client_strings::Language;

/// This window's own version, as it tells the daemon.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The notice over the page for a daemon of another version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// What is wrong, in a line.
    pub title: String,
    /// The two versions and how to fix it.
    pub message: String,
}

impl Notice {
    /// The notice as the one text of a banner: the title, then the message.
    pub fn text(&self) -> String {
        format!("{}\n{}", self.title, self.message)
    }
}

/// The daemon's version is not the window's. Compared exactly, a pre-release suffix included: the daemon reports its
/// package version, so any difference means another build. A version that is not known is no mismatch.
pub fn mismatch(app: &str, core: &str) -> bool {
    !core.trim().is_empty() && app != core
}

/// The line of the status bar for a connected daemon, marked when its version is not the window's.
pub fn connected_text(language: Language, app: &str, core: &str) -> String {
    if mismatch(app, core) {
        client_strings::format(language, "core.connected_mismatch", &[core, app])
    } else {
        client_strings::format(language, "core.connected", &[core])
    }
}

/// The notice for the window, or none while the versions agree.
pub fn notice(language: Language, app: &str, core: &str) -> Option<Notice> {
    mismatch(app, core).then(|| Notice {
        title: client_strings::text(language, "core.mismatch.title").to_owned(),
        message: client_strings::format(language, "core.mismatch.body.linux", &[core, app]),
    })
}

/// How a failed question is said: a command the daemon does not know is worded (it is older than the window, or built without
/// the feature); anything else is the daemon's own reason, as it came.
pub fn describe(language: Language, problem: &str) -> String {
    if problem.starts_with("unknown command") {
        client_strings::text(language, "core.failure.unsupported").to_owned()
    } else {
        problem.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_exactly() {
        assert!(!mismatch("1.2.1", "1.2.1"));
        assert!(mismatch("1.2.1", "1.2.0"));
        assert!(mismatch("1.2.1", "1.2.1-rc.1"));
        assert!(mismatch("1.2.1-rc.1", "1.2.1"));
        assert!(mismatch("1.2.1", "1.2.10"));
        assert!(mismatch("1.2.1", "1.2.1 "));
        assert!(mismatch("1.2.1", "v1.2.1"));
    }

    #[test]
    fn an_unknown_version_is_no_mismatch() {
        assert!(!mismatch("1.2.1", ""));
        assert!(!mismatch("1.2.1", "  "));
        assert_eq!(notice(Language::English, "1.2.1", ""), None);
    }

    #[test]
    fn the_status_line_keeps_the_daemon_version_and_marks_a_mismatch() {
        for language in Language::ALL {
            let agreed = connected_text(language, "1.2.1", "1.2.1");
            assert_eq!(
                agreed,
                client_strings::format(language, "core.connected", &["1.2.1"])
            );
            let differs = connected_text(language, "1.2.1", "1.2.0");
            // Starts as the plain line does, and names both versions.
            assert!(
                differs.starts_with(&client_strings::format(
                    language,
                    "core.connected",
                    &["1.2.0"]
                )),
                "{differs}"
            );
            assert!(differs.contains("1.2.1"), "{differs}");
            assert_ne!(agreed, differs);
        }
    }

    #[test]
    fn the_notice_names_both_versions_and_the_way_out() {
        for language in Language::ALL {
            assert_eq!(notice(language, "1.2.1", "1.2.1"), None);
            let notice = notice(language, "1.2.1", "1.2.0").expect("a mismatch has a notice");
            assert_eq!(
                notice.title,
                client_strings::text(language, "core.mismatch.title")
            );
            assert!(notice.message.contains("1.2.0"), "{}", notice.message);
            assert!(notice.message.contains("1.2.1"), "{}", notice.message);
            assert!(
                notice.message.contains("anixops-netd.service"),
                "{}",
                notice.message
            );
            assert!(notice.text().starts_with(&notice.title));
            assert!(notice.text().ends_with(&notice.message));
        }
    }

    #[test]
    fn a_release_candidate_daemon_is_not_the_release_window() {
        let notice = notice(Language::English, "1.2.1", "1.2.1-rc.1").unwrap();
        assert!(notice.message.contains("1.2.1-rc.1"));
    }

    #[test]
    fn a_command_the_daemon_does_not_know_is_worded() {
        for language in Language::ALL {
            assert_eq!(
                describe(language, "unknown command connect"),
                client_strings::text(language, "core.failure.unsupported")
            );
            assert_eq!(describe(language, "node is gone"), "node is gone");
        }
    }
}
