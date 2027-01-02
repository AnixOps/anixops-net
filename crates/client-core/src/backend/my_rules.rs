//! The rules editors' save: the command `save_my_rules`, with the two checks a person's edit gets. Synced rules are
//! written through [`Backend::save_my_rules`] instead, which has neither.

use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use config_core::routing::parse_rule_line;

use crate::refusal;

use super::{Backend, OperationResult};

/// The longest rule list address the engine takes (its `RuleSetConfig::remote`).
const MAX_RULE_SET_URL: usize = 2048;

/// Names the saved text: an editor sends back the version it loaded, and a save over any other text is refused. Only
/// compared with another one made by this same process.
pub(super) fn version_of(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Whether the engine reads the value of an engine line. Saving a list does not check values; starting the engine
/// does.
pub(super) fn engine_reads(line: &str) -> bool {
    let url = line.strip_prefix("RULE-SET,");
    let url = url.and_then(|rest| rest.split(',').next());
    parse_rule_line(line).is_ok() && url.is_none_or(|url| url.len() <= MAX_RULE_SET_URL)
}

/// The engine line of one line of the text; `None` for a comment, a blank line or what is not a rule.
fn engine_line(raw: &str) -> Option<String> {
    desktop_dns::rules::parse(raw).ok()?.pop()
}

/// The number, from 1, of the first line of `text` that adds a rule the engine cannot read. Rules `saved` already
/// has are left alone, so that an old one does not block every later edit.
fn unread_line(saved: &str, text: &str) -> Option<usize> {
    let held: BTreeSet<String> = saved.lines().filter_map(engine_line).collect();
    let unread = |raw: &str| {
        engine_line(raw).is_some_and(|line| !held.contains(&line) && !engine_reads(&line))
    };
    Some(text.lines().position(unread)? + 1)
}

impl Backend {
    /// Saves what an editor wrote. `version` is the `my_rules` version the editor loaded; a caller that sends none
    /// overwrites whatever is saved. The answer carries the new version.
    pub fn edit_my_rules(
        &mut self,
        text: &str,
        version: Option<&str>,
    ) -> Result<OperationResult, String> {
        let saved = desktop_dns::rules::load(&self.my_rules_path());
        if version.is_some_and(|version| version != version_of(&saved)) {
            return Err(refusal::coded(
                "error.rules_changed",
                "the rules were changed elsewhere and this change was not saved",
            ));
        }
        if let Some(line) = unread_line(&saved, text) {
            return Err(refusal::coded_with(
                "error.rules_line_unread",
                format!("line {line} has a value the engine cannot read"),
                &[&line.to_string()],
            ));
        }
        Ok(self.save_my_rules(text)?.with("version", version_of(text)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::backend;

    #[test]
    fn a_save_over_rules_changed_since_they_were_loaded_is_refused() {
        let (mut backend, dir) = backend("my-rules-version");
        let loaded = backend.my_rules().version;
        backend.save_my_rules("DOMAIN,synced.test,DIRECT").unwrap();
        let refused = backend
            .edit_my_rules("DOMAIN,mine.test,DIRECT", Some(&loaded))
            .unwrap_err();
        assert!(refused.starts_with("error.rules_changed: "), "{refused}");
        assert_eq!(backend.my_rules().text, "DOMAIN,synced.test,DIRECT");

        let current = backend.my_rules().version;
        let saved = backend
            .edit_my_rules("DOMAIN,mine.test,DIRECT", Some(&current))
            .unwrap();
        assert_eq!(saved.params["version"], backend.my_rules().version);
        // A caller without a version saves as before.
        backend
            .edit_my_rules("DOMAIN,old.test,DIRECT", None)
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_newly_added_lines_the_engine_cannot_read_are_refused() {
        let (mut backend, dir) = backend("my-rules-unread");
        let old = "DST-PORT,none,DIRECT";
        backend.save_my_rules(old).unwrap();
        backend
            .edit_my_rules(&format!("{old}\nDOMAIN,a.test,DIRECT"), None)
            .unwrap();
        // A switched-off line is a comment; switching it on adds it.
        let off = format!("{old}\n#~ IP-CIDR,nowhere,DIRECT");
        backend.edit_my_rules(&off, None).unwrap();
        let refused = backend
            .edit_my_rules(&off.replace("#~ ", ""), None)
            .unwrap_err();
        assert!(
            refused.starts_with("error.rules_line_unread: line 2 "),
            "{refused}"
        );
        assert_eq!(crate::refusal::params(&refused), ["2"]);
        assert_eq!(backend.my_rules().text, off);
        let _ = std::fs::remove_dir_all(dir);
    }
}
