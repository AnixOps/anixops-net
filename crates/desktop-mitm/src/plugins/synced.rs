//! What configuration sync (`docs/architecture/cloud-sync.md`) carries of the library: the addresses plugins were
//! imported from, and nothing else. The text, the files, the switch and the approvals are this device's own, and
//! plugins opened from a file or pasted stay on it.

use std::collections::BTreeMap;
use std::path::Path;

use super::{hash, is_https, read_library, write_library, StoredPlugin, LIBRARY_FILE};

/// Whether `url` names a plugin by an address that sync carries.
pub fn is_address(url: &str) -> bool {
    url == url.trim() && is_https(url)
}

/// Whether there is no library at all. Removing the last plugin leaves an empty one, so a missing one was lost, not
/// emptied by the user.
pub fn is_missing(directory: &Path) -> bool {
    matches!(directory.join(LIBRARY_FILE).try_exists(), Ok(false))
}

/// The addresses of the plugins imported from one. An error when the library is there and cannot be read.
pub fn addresses(directory: &Path) -> Result<Vec<String>, String> {
    let plugins = read_library(directory)?.plugins.into_iter();
    Ok(plugins
        .map(|plugin| plugin.url)
        .filter(|url| is_address(url))
        .collect())
}

/// Removes the plugins whose address `removed` names, and adds those of `added` that are not here: off, with
/// nothing downloaded, until the user imports the address on this device. A plugin that is here stays as it is.
/// The caller holds [`super::lock`].
pub fn apply(
    directory: &Path,
    added: &[&str],
    removed: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let mut library = read_library(directory)?;
    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut library.plugins)
        .into_iter()
        .partition(|plugin| is_address(&plugin.url) && removed(&plugin.url));
    library.plugins = kept;
    let mut changed = !gone.is_empty();
    for url in added.iter().copied().filter(|url| is_address(url)) {
        if !library.plugins.iter().any(|plugin| plugin.url == url) {
            library.plugins.push(pending(url));
            changed = true;
        }
    }
    if changed {
        write_library(directory, &library)?;
        for plugin in gone {
            plugin.delete_files(directory);
        }
    }
    Ok(())
}

/// A plugin nothing is known of but its address; the id is the one importing it gives.
fn pending(url: &str) -> StoredPlugin {
    StoredPlugin {
        id: format!("{:016x}", hash(url)),
        name: display_name(url),
        url: url.to_string(),
        enabled: false,
        level: String::new(),
        hostnames: Vec::new(),
        text: String::new(),
        scripts: BTreeMap::new(),
        resources: BTreeMap::new(),
        approved_redirects: Vec::new(),
    }
}

/// The host and path of `url`, for the list: a query, fragment or user name can carry a token.
fn display_name(url: &str) -> String {
    reqwest::Url::parse(url).map_or_else(
        |_| "Plugin".to_string(),
        |url| format!("{}{}", url.host_str().unwrap_or_default(), url.path()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::Map;

    use super::super::{details, import, list, set_enabled};
    use super::*;

    const URL: &str = "https://plugins.example/a.plugin?token=secret";
    const PLUGIN: &str = "#!name = a\n[MITM]\nhostname = a.example\n";

    #[test]
    fn the_shown_name_leaves_out_what_can_carry_a_token() {
        assert_eq!(
            display_name("https://user:pass@plugins.example/a/b?token=1#two"),
            "plugins.example/a/b"
        );
    }

    #[test]
    fn an_added_address_is_off_until_it_is_imported_here() {
        let directory =
            std::env::temp_dir().join(format!("anixops-mitm-synced-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        apply(&directory, &[URL, "http://plugins.example/b"], |_| false).unwrap();
        let added = list(&directory).unwrap();
        assert_eq!(added.len(), 1);
        assert!(!added[0].enabled && !added[0].downloaded);
        assert_eq!(added[0].name, "plugins.example/a.plugin");
        assert_eq!(added[0].url, URL);
        assert!(set_enabled(&directory, &added[0].id, true).is_err());
        assert!(details(&directory, &added[0].id).is_err());
        let mut mitm = Map::new();
        super::super::apply(&directory, &mut mitm);
        assert!(mitm.is_empty());

        let fetch = |_: &str, _: usize| Ok(PLUGIN.as_bytes().to_vec());
        let imported = import(&directory, URL, fetch).unwrap();
        assert_eq!(imported.id, added[0].id);
        assert!(!imported.enabled && imported.downloaded);
        set_enabled(&directory, &imported.id, true).unwrap();
        // The same address again changes nothing of what the user turned on.
        apply(&directory, &[URL], |_| false).unwrap();
        assert!(list(&directory).unwrap()[0].enabled);
        assert_eq!(addresses(&directory).unwrap(), [URL]);

        apply(&directory, &[], |url| url == URL).unwrap();
        assert!(list(&directory).unwrap().is_empty());
        let _ = fs::remove_dir_all(&directory);
    }
}
