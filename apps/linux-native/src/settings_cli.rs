//! The settings window's group for the command-line tool `anixops` (docs/desktop-cli.md), without GTK: where the
//! tool is, whether it is on the PATH, and the command the window copies.
//!
//! The tool sits beside the window: `/usr/bin/anixops` from the DEB, `bin/anixops` from the archive. A DEB puts it
//! on the PATH, so the command copied is one that works at once (`anixops status`); from the archive it is the link
//! into `/usr/local/bin`, which a program of the user's session cannot make itself. As on macOS the window only
//! shows and copies the command.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The tool's file name.
pub const TOOL: &str = "anixops";

/// The command the window copies when the tool is on the PATH.
pub const TRY: &str = "anixops status";

/// Where the tool is: beside the window's own executable.
pub fn tool_path(window_executable: &Path) -> PathBuf {
    window_executable
        .parent()
        .map_or_else(|| PathBuf::from(TOOL), |folder| folder.join(TOOL))
}

/// Whether a file named `anixops` is in a folder of `path_variable`; `is_file` says whether a path is one.
pub fn on_path(path_variable: Option<&OsStr>, is_file: impl Fn(&Path) -> bool) -> bool {
    path_variable.is_some_and(|variable| {
        std::env::split_paths(variable)
            .filter(|folder| !folder.as_os_str().is_empty())
            .any(|folder| is_file(&folder.join(TOOL)))
    })
}

/// The command to copy: one that runs the tool when it is on the PATH, else the one that links it there.
pub fn command(tool: &Path, on_path: bool) -> String {
    if on_path {
        TRY.to_string()
    } else {
        format!(
            "sudo ln -sf {} /usr/local/bin/{TOOL}",
            quote(&tool.to_string_lossy())
        )
    }
}

/// The wording id of the sentence under the group.
pub fn note_wording(on_path: bool) -> &'static str {
    if on_path {
        "settings.cli_note_in_path"
    } else {
        "settings.cli_note_link"
    }
}

/// A word for a POSIX shell: in single quotes, with a quote inside closed, escaped and opened again.
fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_strings::{text, Language};

    #[test]
    fn the_tool_is_beside_the_window() {
        assert_eq!(
            tool_path(Path::new("/usr/bin/anixops-net")),
            PathBuf::from("/usr/bin/anixops")
        );
        assert_eq!(
            tool_path(Path::new("/opt/anixops-net-1.2.0/bin/anixops-net")),
            PathBuf::from("/opt/anixops-net-1.2.0/bin/anixops")
        );
    }

    /// A PATH in the separator of the platform the tests run on, which is not always `:`.
    fn joined(folders: &[&str]) -> std::ffi::OsString {
        std::env::join_paths(folders).unwrap()
    }

    #[test]
    fn the_path_is_searched_for_the_tool() {
        // Compared by parts, as the separator between a folder and a file name is the platform's.
        let present = |path: &Path| {
            path.parent() == Some(Path::new("/usr/bin"))
                && path.file_name() == Some(OsStr::new(TOOL))
        };
        assert!(on_path(
            Some(joined(&["/usr/local/bin", "/usr/bin"]).as_os_str()),
            present
        ));
        assert!(!on_path(
            Some(joined(&["/usr/local/bin", "/opt/bin"]).as_os_str()),
            present
        ));
        assert!(!on_path(Some(OsStr::new("")), present));
        assert!(!on_path(None, present));
        // An empty entry is the current folder to a shell, which is not where the tool is looked for.
        assert!(!on_path(
            Some(joined(&["", "/opt/bin"]).as_os_str()),
            |path| path == Path::new(TOOL)
        ));
    }

    #[test]
    fn on_the_path_the_command_runs_the_tool() {
        assert_eq!(
            command(Path::new("/usr/bin/anixops"), true),
            "anixops status"
        );
    }

    #[test]
    fn off_the_path_the_command_links_it_and_quotes_the_place() {
        assert_eq!(
            command(Path::new("/opt/anixops net/bin/anixops"), false),
            "sudo ln -sf '/opt/anixops net/bin/anixops' /usr/local/bin/anixops"
        );
        assert_eq!(
            command(Path::new("/home/o'neil/bin/anixops"), false),
            r"sudo ln -sf '/home/o'\''neil/bin/anixops' /usr/local/bin/anixops"
        );
    }

    #[test]
    fn every_word_of_the_group_is_in_every_language() {
        for id in [
            "settings.cli_group",
            "settings.cli_location",
            "settings.cli_copy",
            "settings.cli_copied",
            note_wording(true),
            note_wording(false),
        ] {
            for language in Language::ALL {
                assert!(!text(language, id).is_empty(), "{id}");
            }
        }
    }
}
