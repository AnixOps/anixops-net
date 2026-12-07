//! The sections, in order: the same list as the other desktop clients (a test compares it with the Windows one).
//! The mesh section has a row in the sidebar like the others, but the row is only visible while the core has a mesh
//! (the daemon answers `mesh_status` as available) or the window runs in demo mode: the mesh UI is behind a release
//! gate. See [`is_visible`].

/// One entry of the sidebar and the page behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    /// Stable id: what `--page` takes, the same on every platform.
    pub id: &'static str,
    /// Wording id of the name shown in the sidebar and as the page heading.
    pub title: &'static str,
    /// Wording id of the line under the heading.
    pub summary: &'static str,
    /// Name of a symbolic icon in the system's icon theme.
    pub icon: &'static str,
    /// Whether the entry sits at the bottom of the sidebar.
    pub footer: bool,
}

pub const OVERVIEW: &str = "overview";
pub const PROXIES: &str = "proxies";
pub const MESH: &str = "mesh";
pub const RULES: &str = "rules";
pub const EXTENSIONS: &str = "extensions";
pub const ACTIVITY: &str = "activity";
pub const REQUESTS: &str = "requests";
pub const SETTINGS: &str = "settings";

/// Every section, in the order of the sidebar.
pub const ALL: [Section; 8] = [
    Section {
        id: OVERVIEW,
        title: "nav.overview",
        summary: "page.overview.summary",
        icon: "go-home-symbolic",
        footer: false,
    },
    Section {
        id: PROXIES,
        title: "nav.proxies",
        summary: "page.proxies.summary",
        icon: "network-server-symbolic",
        footer: false,
    },
    Section {
        id: MESH,
        title: "nav.mesh",
        summary: "page.mesh.summary",
        icon: "network-workgroup-symbolic",
        footer: false,
    },
    Section {
        id: RULES,
        title: "nav.rules",
        summary: "page.rules.summary",
        icon: "view-list-symbolic",
        footer: false,
    },
    Section {
        id: EXTENSIONS,
        title: "nav.extensions",
        summary: "page.extensions.summary",
        icon: "application-x-addon-symbolic",
        footer: false,
    },
    Section {
        id: ACTIVITY,
        title: "nav.activity",
        summary: "page.activity.summary",
        icon: "network-transmit-receive-symbolic",
        footer: false,
    },
    Section {
        id: REQUESTS,
        title: "nav.requests",
        summary: "page.requests.summary",
        icon: "view-list-bullet-symbolic",
        footer: false,
    },
    Section {
        id: SETTINGS,
        title: "nav.settings",
        summary: "page.settings.summary",
        icon: "emblem-system-symbolic",
        footer: true,
    },
];

/// Whether the section has a row in the sidebar (and so a page that `--page` can open). Every section has one; the
/// mesh row is made visible or hidden by [`is_visible`], so the places of the rows do not change with it.
pub fn is_shown(_section: &Section) -> bool {
    true
}

/// Whether the row of the section is visible. Gated like Windows: the mesh row shows only when the daemon answers
/// `mesh_status` as available (`mesh_available`) or in demo mode (`demo`); the page that is open stays reachable
/// (`current`), so that it can say why there is nothing to show. The other rows are always visible.
pub fn is_visible(section: &Section, mesh_available: bool, demo: bool, current: bool) -> bool {
    section.id != MESH || mesh_available || demo || current
}

/// The sections that are in the sidebar, in order.
pub fn shown() -> impl Iterator<Item = &'static Section> {
    ALL.iter().filter(|section| is_shown(section))
}

/// The place in [`ALL`] of the shown section with this id.
pub fn position(id: &str) -> Option<usize> {
    ALL.iter()
        .position(|section| section.id == id && is_shown(section))
}

/// The shown section with this id.
pub fn find(id: &str) -> Option<&'static Section> {
    position(id).map(|index| &ALL[index])
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_strings::{find as wording, Language};

    #[test]
    fn every_section_has_wording_in_every_language() {
        for section in ALL {
            for language in Language::ALL {
                for id in [section.title, section.summary] {
                    let sentence = wording(language, id);
                    assert!(
                        sentence.is_some_and(|sentence| !sentence.is_empty()),
                        "{id} in {}",
                        language.id()
                    );
                }
            }
        }
    }

    #[test]
    fn ids_are_unique() {
        for (index, section) in ALL.iter().enumerate() {
            assert!(!section.icon.is_empty());
            if is_shown(section) {
                assert_eq!(position(section.id), Some(index));
            }
        }
    }

    #[test]
    fn the_mesh_row_follows_the_core_or_the_demo() {
        let mesh = find(MESH).expect("the mesh row exists");
        // Without a mesh in the core, and not open: hidden. With one, in demo mode, or while open: visible.
        assert!(!is_visible(mesh, false, false, false));
        assert!(is_visible(mesh, true, false, false));
        assert!(is_visible(mesh, false, true, false));
        assert!(is_visible(mesh, false, false, true));
        // The other rows do not depend on it, and the seven of them are all there is without a mesh.
        let visible: Vec<_> = shown()
            .filter(|section| is_visible(section, false, false, false))
            .collect();
        assert_eq!(visible.len(), 7);
        assert!(visible.iter().all(|section| section.id != MESH));
        assert_eq!(shown().count(), 8);
    }

    #[test]
    fn the_entry_sits_right_after_the_proxies() {
        let ids: Vec<_> = ALL.iter().map(|section| section.id).collect();
        let proxies = ids.iter().position(|id| *id == PROXIES).unwrap();
        assert_eq!(ids.iter().position(|id| *id == MESH), Some(proxies + 1));
    }

    #[test]
    fn settings_sits_at_the_bottom() {
        let footers: Vec<_> = ALL.iter().filter(|section| section.footer).collect();
        assert_eq!(footers.len(), 1);
        assert_eq!(footers[0].id, SETTINGS);
        assert_eq!(ALL[ALL.len() - 1].id, SETTINGS);
        assert_eq!(shown().last().map(|section| section.id), Some(SETTINGS));
    }

    #[test]
    fn find_knows_every_id_and_nothing_else() {
        for section in shown() {
            assert_eq!(find(section.id), Some(section));
        }
        assert_eq!(find("nowhere"), None);
        assert_eq!(find(""), None);
    }

    #[test]
    fn the_pages_are_the_ones_the_windows_window_has() {
        // apps/windows-native/src/AnixOps.Net.Presentation/Section.cs lists the same pages in the same order.
        let source = include_str!("../../windows-native/src/AnixOps.Net.Presentation/Section.cs");
        let mut theirs = Vec::new();
        for line in source.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("new(") {
                let fields: Vec<&str> = rest.split('"').collect();
                // new(Name, "title", "summary", "glyph"…
                theirs.push((
                    fields[1].to_owned(),
                    fields[3].to_owned(),
                    line.contains("Footer: true"),
                ));
            }
        }
        let ours: Vec<_> = ALL
            .iter()
            .map(|section| {
                (
                    section.title.to_owned(),
                    section.summary.to_owned(),
                    section.footer,
                )
            })
            .collect();
        assert_eq!(ours, theirs);
    }
}
