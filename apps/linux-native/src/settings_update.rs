//! The settings window's group for the manual check for a newer version (设置 › 通用 › 关于), without GTK: what the
//! core answers to `check_update`, the words for each state, and the command that installs the DEB.
//!
//! The window checks only when the button is pressed and never downloads: a newer version is shown with a button
//! that opens the download page in the browser. A DEB installation also gets the command to copy
//! (`sudo apt install ./<file>`); from the archive the note points to `INSTALL.md`. The Windows window does the same
//! (`Settings.UpdateCheck`).

use std::path::Path;

use client_strings::{format, text, Language};
use serde_json::Value;

/// The core's command.
pub const CHECK: &str = "check_update";

/// The package the DEB installs, and the file that lists what it installed.
const DPKG_LISTING: &str = "/var/lib/dpkg/info/anixops-net.list";

/// What the core says about the newer version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The running version is the newest.
    Current { version: String },
    /// A newer version: where to download it, and for a DEB installation the command that installs it.
    Available {
        version: String,
        page: String,
        command: Option<String>,
    },
}

/// What the window shows in the update group.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    Done(Outcome),
    /// The core's error, `update.<kind>: <English>`.
    Failed(String),
}

/// Whether this installation came from the DEB: the executable is under `/usr/bin` and dpkg lists it.
pub fn installed_from_deb(executable: &Path, listing: &str) -> bool {
    executable.starts_with("/usr/bin")
        && listing
            .lines()
            .any(|line| Path::new(line.trim()) == executable)
}

/// `installed_from_deb` for this process, from the system's own listing.
pub fn running_from_deb() -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    std::fs::read_to_string(DPKG_LISTING)
        .map(|listing| installed_from_deb(&executable, &listing))
        .unwrap_or(false)
}

/// The command that installs a DEB downloaded to the current folder: `sudo apt install ./<file>`. The file name is
/// the last part of the address of the `linux-deb` asset, and only a plain `.deb` name is taken.
pub fn install_command(deb_address: &str) -> Option<String> {
    let file = deb_address.split(['?', '#']).next()?.rsplit('/').next()?;
    let plain = file.len() <= 128
        && file.ends_with(".deb")
        && file.starts_with(|c: char| c.is_ascii_alphanumeric())
        && file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'));
    plain.then(|| format!("sudo apt install ./{file}"))
}

/// Reads the core's answer. `deb` says that this installation came from the DEB. `None` when the answer is not one.
pub fn read(answer: &Value, deb: bool) -> Option<Outcome> {
    let version = answer.get("latest")?.as_str()?.to_owned();
    if answer.get("newer")?.as_bool()? {
        let page = answer
            .get("downloadPage")
            .and_then(Value::as_str)
            .or_else(|| answer.get("url").and_then(Value::as_str))?
            .to_owned();
        let command = deb
            .then(|| {
                answer
                    .get("assets")
                    .and_then(|assets| assets.get("linux-deb"))
                    .and_then(Value::as_str)
                    .and_then(install_command)
            })
            .flatten();
        Some(Outcome::Available {
            version,
            page,
            command,
        })
    } else {
        Some(Outcome::Current { version })
    }
}

/// The words for a failure: the kind the core names before the colon, in the window's language.
pub fn failure_words(language: Language, error: &str) -> String {
    let wording = match error.split(':').next().unwrap_or_default() {
        "update.timeout" => "settings.update.reason.timeout",
        "update.server" => "settings.update.reason.server",
        "update.invalid" => "settings.update.reason.invalid",
        "update.too_large" => "settings.update.reason.too_large",
        _ => "settings.update.reason.unreachable",
    };
    format(
        language,
        "settings.update.failed",
        &[text(language, wording)],
    )
}

/// The line the update group shows for a state; empty while nothing was checked.
pub fn status_words(language: Language, state: &State) -> String {
    match state {
        State::Idle => String::new(),
        State::Checking => text(language, "settings.update.checking").to_owned(),
        State::Done(Outcome::Current { version }) => {
            format(language, "settings.update.current", &[version])
        }
        State::Done(Outcome::Available { version, .. }) => {
            format(language, "settings.update.available", &[version])
        }
        State::Failed(error) => failure_words(language, error),
    }
}

/// What the answer to the button is: the state to show.
pub fn state_of(result: &Result<Value, String>, deb: bool) -> State {
    match result {
        Ok(answer) => match read(answer, deb) {
            Some(outcome) => State::Done(outcome),
            None => State::Failed("update.invalid".to_owned()),
        },
        Err(error) => State::Failed(error.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn newer(deb: &str) -> Value {
        json!({
            "current": "1.2.0", "latest": "1.3.0", "newer": true,
            "url": "https://github.com/AnixOps/anixops-net/releases/tag/v1.3.0",
            "downloadPage": "https://anixops.github.io/anixops-net/",
            "assets": { "linux-deb": deb },
        })
    }

    const DEB: &str =
        "https://github.com/AnixOps/anixops-net/releases/download/v1.3.0/anixops-net-1.3.0-linux-amd64.deb";

    #[test]
    fn a_newer_version_opens_the_download_page_and_a_deb_gets_its_command() {
        let outcome = read(&newer(DEB), true).unwrap();
        assert_eq!(
            outcome,
            Outcome::Available {
                version: "1.3.0".into(),
                page: "https://anixops.github.io/anixops-net/".into(),
                command: Some("sudo apt install ./anixops-net-1.3.0-linux-amd64.deb".into()),
            }
        );
        // From the archive there is no command.
        assert!(matches!(
            read(&newer(DEB), false),
            Some(Outcome::Available { command: None, .. })
        ));
    }

    #[test]
    fn the_same_version_is_current() {
        let answer = json!({ "latest": "1.2.0", "newer": false });
        assert_eq!(
            read(&answer, true),
            Some(Outcome::Current {
                version: "1.2.0".into()
            })
        );
    }

    #[test]
    fn an_answer_without_the_fields_is_not_read() {
        for answer in [
            json!({}),
            json!(null),
            json!({ "latest": "1.0.0" }),
            json!({ "newer": true }),
        ] {
            assert_eq!(read(&answer, true), None, "{answer}");
        }
        assert_eq!(
            state_of(&Ok(json!({})), true),
            State::Failed("update.invalid".into())
        );
    }

    #[test]
    fn only_a_plain_deb_name_makes_a_command() {
        assert_eq!(
            install_command("https://x.example/a/b-1.3.0_amd64.deb?x=1").as_deref(),
            Some("sudo apt install ./b-1.3.0_amd64.deb")
        );
        for bad in [
            "",
            "https://x.example/a.tar.gz",
            "https://x.example/a b.deb",
            "https://x.example/$(reboot).deb",
            "https://x.example/;rm.deb",
            "https://x.example/-rf.deb",
            "https://x.example/a'b.deb",
            "https://x.example/",
        ] {
            assert_eq!(install_command(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_deb_installation_is_one_dpkg_lists_under_usr_bin() {
        let listing = "/.\n/usr\n/usr/bin\n/usr/bin/anixops-net\n/usr/bin/anixops-netd\n";
        assert!(installed_from_deb(
            Path::new("/usr/bin/anixops-net"),
            listing
        ));
        assert!(!installed_from_deb(Path::new("/usr/bin/other"), listing));
        assert!(!installed_from_deb(
            Path::new("/opt/x/bin/anixops-net"),
            listing
        ));
        assert!(!installed_from_deb(Path::new("/usr/bin/anixops-net"), ""));
        assert!(!installed_from_deb(
            Path::new("/usr/bin/anixops-net/x"),
            listing
        ));
    }

    #[test]
    fn every_state_has_words_in_every_language() {
        let available = State::Done(Outcome::Available {
            version: "1.3.0".into(),
            page: String::new(),
            command: None,
        });
        let states = [
            State::Checking,
            State::Done(Outcome::Current {
                version: "1.2.0".into(),
            }),
            available,
            State::Failed("update.timeout: x".into()),
            State::Failed("update.server: x".into()),
            State::Failed("update.invalid: x".into()),
            State::Failed("update.too_large: x".into()),
            State::Failed("update.unreachable: x".into()),
            State::Failed("something else".into()),
        ];
        for language in Language::ALL {
            assert_eq!(status_words(language, &State::Idle), "");
            for state in &states {
                let words = status_words(language, state);
                assert!(!words.is_empty(), "{state:?}");
                assert!(!words.contains('{'), "{words}");
            }
            for id in [
                "settings.update",
                "settings.update_check",
                "settings.update.status",
                "settings.update.open",
                "settings.update.page",
                "settings.update.command",
                "settings.update.copy",
                "settings.update.copied",
                "settings.update.manual",
                "settings.update.unsigned",
            ] {
                assert!(!text(language, id).is_empty(), "{id}");
            }
        }
        assert_eq!(
            status_words(Language::English, &states[2]),
            "Version 1.3.0 is available"
        );
        assert_eq!(
            status_words(Language::Chinese, &states[3]),
            "检查失败：连接超时"
        );
    }
}
