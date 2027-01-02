//! How the window is started. The options fix the surroundings for tests and screenshots; a user starts the
//! window without any: `--language zh|zh-Hant|en`, `--theme light|dark`, `--page <id>`, `--size <w>x<h>`,
//! `--screenshot <file.png>`, `--socket <path>`, `--first-run show|skip`, `anixops://…` links (given by the system), `--settings-tab general|network|appearance|notifications|privacy|advanced`, `--show subscriptions|groups|node|connections|connection-decision|path-latency`, `--demo-mesh` (a switch that takes no
//! value) and `--mesh-variant pending|rejected|joining|paths|paths-empty|bidirectional|bidirectional-empty|offline|edit|edit-hidden|edit-error|acquiring|monitors|monitors-open|managed-join|managed-off|managed-pending|managed-active|managed-failed`, `--mesh-view members|subnets|paths|own`, `--mesh-select <name>`, `--mesh-scroll <widget name>` and
//! `--mesh-dialog settings|add|edit|region|path-edit|grant|remove|managed`. What is not understood is ignored.

use std::path::PathBuf;

use client_strings::Language;

use crate::sections;

/// Light, dark, or whatever the desktop says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// The smallest and largest window size `--size` takes, in logical pixels.
pub const SIZE_RANGE: std::ops::RangeInclusive<i32> = 200..=8192;

/// What the command line asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The language to show; `None` follows the desktop.
    pub language: Option<Language>,
    pub appearance: Appearance,
    /// The id of the page to open on.
    pub page: &'static str,
    /// Open the settings window over the main window (`--page settings`, or `--settings-tab`). Settings is a window of
    /// its own and not a page, so the id is taken here and the page stays the overview.
    pub settings: bool,
    /// The tab the settings window opens on (`--settings-tab`); `None` is the first.
    pub settings_tab: Option<&'static str>,
    /// The size to open at; `None` is the usual size.
    pub size: Option<(i32, i32)>,
    /// Draw the window into this PNG once it is shown, then quit.
    pub screenshot: Option<PathBuf>,
    /// The socket the core daemon listens on; `None` is the daemon's usual one.
    pub socket: Option<String>,
    /// Open the proxies page's list of subscriptions over the window (`--show subscriptions`).
    pub subscriptions: bool,
    /// Open the proxies page's list of policy groups over the window (`--show groups`).
    pub groups: bool,
    /// Open the details of the first node of the list over the window (`--show node`).
    pub node: bool,
    /// Open the overview page's list of open connections over the window (`--show connections`).
    pub connections: bool,
    /// Open that list with its first row's route decision opened (`--show connection-decision`); a screenshot waits
    /// for the row.
    pub connection_decision: bool,
    /// A screenshot of the activity page waits for the hops of its path latency section
    /// (`--show path-latency`).
    pub path_latency: bool,
    /// Show the made-up mesh network and send nothing that changes state (`--demo-mesh`): the screenshots of the
    /// mesh page, since the CI core has the mesh closed.
    pub demo_mesh: bool,
    /// With `--demo-mesh`: the demo in which the region change request is `pending` or `rejected`.
    pub mesh_variant: Option<&'static str>,
    /// The segment of the mesh page to open on: `members`, `subnets`, `paths` or `own` (`--mesh-view`).
    pub mesh_view: Option<&'static str>,
    /// The member (by name) or the subnet whose details open at the side of the mesh page (`--mesh-select`).
    pub mesh_select: Option<String>,
    /// The part of the page of this device (by widget name, such as `mesh-own-waypoint-part`) that is scrolled to the top of
    /// the window, so that a picture of a long page shows it at the standard height (`--mesh-scroll`).
    pub mesh_scroll: Option<String>,
    /// The form of the mesh page that opens as soon as the page has what it needs: `settings`, `add`, `edit`, `region`,
    /// `path-edit` (the first custom path), `grant` (adding a waypoint grant), `remove` or `managed` (受管接入) (`--mesh-dialog`). For the screenshots.
    pub mesh_dialog: Option<&'static str>,
    /// Show made-up rules, hits and rule sets and send nothing that changes state (`--demo-rules`): the screenshots of
    /// the rules page, since the CI core has no engine running.
    pub demo_rules: bool,
    /// The tab of the rules page to open on: `mine`, `sets`, `data` or `dns` (`--rules-tab`).
    pub rules_tab: Option<crate::rules::Tab>,
    /// The `anixops://` links the system handed the program (the desktop file starts it with `%u`).
    pub links: Vec<String>,
    /// Ask for the user agreement and the mode (`--first-run show`), or never (`--first-run skip`); `None` asks on a
    /// person's own start only ([`crate::app_mode::asks_on_start`]).
    pub first_run: Option<bool>,
}

impl Default for Launch {
    fn default() -> Self {
        Launch {
            language: None,
            appearance: Appearance::System,
            page: sections::OVERVIEW,
            settings: false,
            settings_tab: None,
            size: None,
            screenshot: None,
            socket: None,
            subscriptions: false,
            groups: false,
            node: false,
            connections: false,
            connection_decision: false,
            path_latency: false,
            demo_mesh: false,
            mesh_variant: None,
            mesh_view: None,
            mesh_select: None,
            mesh_scroll: None,
            mesh_dialog: None,
            demo_rules: false,
            rules_tab: None,
            links: Vec::new(),
            first_run: None,
        }
    }
}

impl Launch {
    /// Reads the arguments after the program's name. An option takes the next argument or what follows `=`;
    /// the last one of a kind wins; an option that is not known does not take the next argument with it.
    pub fn parse<I, S>(arguments: I) -> Launch
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut launch = Launch::default();
        let mut rest = arguments.into_iter();
        while let Some(argument) = rest.next() {
            let argument = argument.as_ref();
            // A link the system hands the program is not an option, whatever it holds (`import?url=a=b`).
            if argument.to_ascii_lowercase().starts_with("anixops:") {
                launch.links.push(argument.to_owned());
                continue;
            }
            let (name, value) = match argument.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (argument, None),
            };
            // A switch: it takes no value, so the argument after it is still read as an option of its own.
            if name == "--demo-mesh" {
                launch.demo_mesh = !matches!(value.as_deref(), Some("false" | "0"));
                continue;
            }
            if name == "--demo-rules" {
                launch.demo_rules = !matches!(value.as_deref(), Some("false" | "0"));
                continue;
            }
            if !matches!(
                name,
                "--language"
                    | "--theme"
                    | "--page"
                    | "--size"
                    | "--screenshot"
                    | "--socket"
                    | "--show"
                    | "--mesh-variant"
                    | "--mesh-view"
                    | "--mesh-select"
                    | "--mesh-scroll"
                    | "--mesh-dialog"
                    | "--rules-tab"
                    | "--settings-tab"
                    | "--first-run"
            ) {
                continue;
            }
            let Some(value) = value.or_else(|| rest.next().map(|next| next.as_ref().to_owned()))
            else {
                break;
            };
            match name {
                "--language" => {
                    if let Some(language) = Language::from_id(&value) {
                        launch.language = Some(language);
                    }
                }
                "--theme" => match value.as_str() {
                    "light" => launch.appearance = Appearance::Light,
                    "dark" => launch.appearance = Appearance::Dark,
                    _ => {}
                },
                "--page" => {
                    if value == sections::SETTINGS {
                        launch.settings = true;
                    } else if let Some(section) = sections::find(&value) {
                        launch.page = section.id;
                    }
                }
                "--settings-tab" => {
                    if let Some(tab) = crate::settings::TABS.into_iter().find(|tab| *tab == value) {
                        launch.settings = true;
                        launch.settings_tab = Some(tab);
                    }
                }
                "--size" => {
                    if let Some(size) = size(&value) {
                        launch.size = Some(size);
                    }
                }
                "--screenshot" if !value.is_empty() => {
                    launch.screenshot = Some(PathBuf::from(value));
                }
                "--socket" if !value.is_empty() => {
                    launch.socket = Some(value);
                }
                "--mesh-variant" => {
                    if let Some(variant) = crate::mesh::demo::VARIANTS
                        .into_iter()
                        .find(|variant| *variant == value)
                    {
                        launch.mesh_variant = Some(variant);
                    }
                }
                "--mesh-view" => {
                    if let Some(view) = ["members", "subnets", "paths", "own"]
                        .into_iter()
                        .find(|view| *view == value)
                    {
                        launch.mesh_view = Some(view);
                    }
                }
                "--mesh-select" if !value.is_empty() => launch.mesh_select = Some(value),
                "--mesh-scroll" if !value.is_empty() => launch.mesh_scroll = Some(value),
                "--mesh-dialog" => {
                    if let Some(dialog) = [
                        "settings",
                        "add",
                        "edit",
                        "region",
                        "path-edit",
                        "grant",
                        "remove",
                        "managed",
                    ]
                    .into_iter()
                    .find(|dialog| *dialog == value)
                    {
                        launch.mesh_dialog = Some(dialog);
                    }
                }
                "--rules-tab" => launch.rules_tab = crate::rules::Tab::from_id(&value),
                "--first-run" => match value.as_str() {
                    "show" => launch.first_run = Some(true),
                    "skip" => launch.first_run = Some(false),
                    _ => {}
                },
                "--show" if value == "subscriptions" => launch.subscriptions = true,
                "--show" if value == "groups" => launch.groups = true,
                "--show" if value == "node" => launch.node = true,
                "--show" if value == "connections" => launch.connections = true,
                "--show" if value == "connection-decision" => {
                    launch.connections = true;
                    launch.connection_decision = true;
                }
                "--show" if value == "path-latency" => launch.path_latency = true,
                _ => {}
            }
        }
        launch
    }

    /// Whether the screenshot, if one is asked for, waits until the page or dialog has what it is to show.
    pub fn screenshot_waits(&self) -> bool {
        self.screenshot.is_some()
            && (self.demo_mesh && self.page == sections::MESH
                || self.path_latency && self.page == sections::ACTIVITY
                || self.connection_decision)
    }
}

fn size(value: &str) -> Option<(i32, i32)> {
    let (width, height) = value.split_once('x')?;
    let side = |text: &str| {
        // Plain digits only: no sign, no spaces.
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        text.parse::<i32>()
            .ok()
            .filter(|side| SIZE_RANGE.contains(side))
    };
    Some((side(width)?, side(height)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_asked_follows_the_desktop() {
        assert_eq!(Launch::parse(Vec::<String>::new()), Launch::default());
        assert_eq!(Launch::default().page, sections::OVERVIEW);
    }

    #[test]
    fn options_take_the_next_argument() {
        let launch = Launch::parse(["--language", "en", "--theme", "dark", "--page", "rules"]);
        assert_eq!(launch.language, Some(Language::English));
        assert_eq!(launch.appearance, Appearance::Dark);
        assert_eq!(launch.page, sections::RULES);
    }

    #[test]
    fn the_list_of_subscriptions_is_opened_when_asked_for() {
        assert!(!Launch::default().subscriptions);
        assert!(Launch::parse(["--show", "subscriptions"]).subscriptions);
        assert!(Launch::parse(["--show=subscriptions"]).subscriptions);
        assert!(!Launch::parse(["--show", "everything"]).subscriptions);
        assert!(!Launch::default().groups);
        assert!(Launch::parse(["--show", "groups"]).groups);
        assert!(!Launch::parse(["--show", "groups"]).subscriptions);
        assert!(!Launch::default().node);
        assert!(Launch::parse(["--show=node"]).node);
        assert!(!Launch::parse(["--show", "node"]).groups);
        assert!(!Launch::default().connections);
        assert!(Launch::parse(["--show", "connections"]).connections);
        assert!(!Launch::parse(["--show", "connections"]).node);
    }

    #[test]
    fn a_screenshot_waits_for_what_it_is_to_show() {
        let decision = Launch::parse(["--show", "connection-decision", "--screenshot", "a.png"]);
        assert!(decision.connections && decision.connection_decision);
        assert!(decision.screenshot_waits());
        assert!(!Launch::parse(["--show", "connections"]).connection_decision);
        let path = ["--page", "activity", "--show=path-latency"];
        assert!(Launch::parse(path).path_latency);
        assert!(!Launch::parse(path).screenshot_waits());
        assert!(Launch::parse(path.iter().chain(&["--screenshot=a.png"])).screenshot_waits());
        // The section is on the activity page: elsewhere there is nothing to wait for.
        let elsewhere = Launch::parse(["--show=path-latency", "--screenshot=a.png"]);
        assert!(!elsewhere.screenshot_waits());
        let plain = Launch::parse(["--page", "activity", "--screenshot", "a.png"]);
        assert!(!plain.screenshot_waits());
    }

    #[test]
    fn links_are_kept_whole_and_the_first_start_can_be_forced() {
        let launch = Launch::parse([
            "anixops://import?url=https%3A%2F%2Fa.example%2Fsub%3Fa%3Db",
            "--language",
            "en",
            "ANIXOPS://toggle",
        ]);
        assert_eq!(launch.links.len(), 2);
        assert_eq!(launch.language, Some(Language::English));
        assert!(Launch::default().links.is_empty());
        assert_eq!(Launch::default().first_run, None);
        assert_eq!(Launch::parse(["--first-run", "show"]).first_run, Some(true));
        assert_eq!(Launch::parse(["--first-run=skip"]).first_run, Some(false));
        assert_eq!(Launch::parse(["--first-run", "later"]).first_run, None);
    }

    #[test]
    fn the_rules_tab_and_the_demo_are_options() {
        assert!(!Launch::default().demo_rules);
        let launch = Launch::parse(["--demo-rules", "--rules-tab", "dns", "--page", "rules"]);
        assert!(launch.demo_rules);
        assert_eq!(launch.rules_tab, Some(crate::rules::Tab::Dns));
        assert_eq!(launch.page, sections::RULES);
        assert_eq!(Launch::parse(["--rules-tab", "elsewhere"]).rules_tab, None);
    }

    #[test]
    fn the_mesh_segment_and_the_chosen_member_are_options() {
        let launch = Launch::parse([
            "--demo-mesh",
            "--mesh-view",
            "subnets",
            "--mesh-select=10.0.0.0/24",
        ]);
        assert_eq!(launch.mesh_view, Some("subnets"));
        assert_eq!(launch.mesh_select.as_deref(), Some("10.0.0.0/24"));
        assert_eq!(Launch::parse(["--mesh-view", "elsewhere"]).mesh_view, None);
        assert_eq!(Launch::parse(["--mesh-select", ""]).mesh_select, None);
        assert_eq!(
            Launch::parse(["--mesh-scroll", "mesh-own-waypoint-part"])
                .mesh_scroll
                .as_deref(),
            Some("mesh-own-waypoint-part")
        );
        assert_eq!(Launch::parse(["--mesh-scroll", ""]).mesh_scroll, None);
        assert_eq!(Launch::default().mesh_view, None);
    }

    #[test]
    fn the_mesh_form_that_opens_is_an_option() {
        assert_eq!(Launch::default().mesh_dialog, None);
        assert_eq!(
            Launch::parse(["--mesh-dialog", "path-edit"]).mesh_dialog,
            Some("path-edit")
        );
        assert_eq!(
            Launch::parse(["--mesh-dialog=settings"]).mesh_dialog,
            Some("settings")
        );
        let edit = Launch::parse(["--demo-mesh", "--mesh-variant=edit", "--mesh-dialog=edit"]);
        assert_eq!(edit.mesh_variant, Some("edit"));
        assert_eq!(edit.mesh_dialog, Some("edit"));
        assert_eq!(Launch::parse(["--mesh-dialog", "other"]).mesh_dialog, None);
        assert_eq!(
            Launch::parse(["--mesh-dialog", "grant"]).mesh_dialog,
            Some("grant")
        );
    }

    #[test]
    fn the_demo_mesh_is_a_switch() {
        // A switch takes no value: the option after it is still read.
        let launch = Launch::parse([
            "--demo-mesh",
            "--page",
            "mesh",
            "--mesh-variant",
            "rejected",
        ]);
        assert!(launch.demo_mesh);
        assert_eq!(launch.page, sections::MESH);
        assert_eq!(launch.mesh_variant, Some("rejected"));

        let plain = Launch::parse(["--page", "mesh"]);
        assert!(!plain.demo_mesh);
        assert_eq!(plain.mesh_variant, None);
        assert_eq!(Launch::parse(Vec::<String>::new()), Launch::default());

        assert_eq!(
            Launch::parse(["--demo-mesh", "--mesh-variant", "sideways"]).mesh_variant,
            None
        );
        assert_eq!(
            Launch::parse(["--mesh-variant=pending"]).mesh_variant,
            Some("pending")
        );
        assert!(!Launch::parse(["--demo-mesh=false"]).demo_mesh);
        assert_eq!(
            Launch::parse(["--demo-mesh", "--theme", "dark"]).appearance,
            Appearance::Dark
        );
    }

    #[test]
    fn options_take_an_equals_sign() {
        let launch = Launch::parse([
            "--language=zh-Hant",
            "--theme=light",
            "--page=settings",
            "--size=420x700",
        ]);
        assert_eq!(launch.language, Some(Language::TraditionalChinese));
        assert_eq!(launch.appearance, Appearance::Light);
        // Settings is a window, not a page: the page stays the overview.
        assert!(launch.settings);
        assert_eq!(launch.page, sections::OVERVIEW);
        assert_eq!(launch.size, Some((420, 700)));
    }

    #[test]
    fn the_settings_window_and_its_tab_are_options() {
        assert!(!Launch::default().settings);
        assert_eq!(Launch::default().settings_tab, None);
        let launch = Launch::parse(["--settings-tab", "advanced"]);
        assert!(launch.settings);
        assert_eq!(launch.settings_tab, Some("advanced"));
        let launch = Launch::parse(["--page", "settings"]);
        assert!(launch.settings);
        assert_eq!(launch.settings_tab, None);
        // A tab that is not there opens nothing.
        assert_eq!(
            Launch::parse(["--settings-tab", "elsewhere"]),
            Launch::default()
        );
    }

    #[test]
    fn what_is_not_understood_is_ignored() {
        for (name, value) in [
            ("--language", "fr"),
            ("--theme", "purple"),
            ("--page", "nowhere"),
            ("--size", "big"),
            ("--size", "100x100"),
            ("--size", "-800x600"),
            ("--size", "800x"),
            ("--size", "800x600x2"),
            ("--screenshot", ""),
            ("--socket", ""),
            ("--unknown", "value"),
        ] {
            assert_eq!(
                Launch::parse([name, value]),
                Launch::default(),
                "{name} {value}"
            );
            assert_eq!(
                Launch::parse([format!("{name}={value}")]),
                Launch::default(),
                "{name}={value}"
            );
        }
    }

    #[test]
    fn an_option_without_a_value_is_ignored() {
        assert_eq!(Launch::parse(["--theme"]), Launch::default());
        let launch = Launch::parse(["--theme", "dark", "--page"]);
        assert_eq!(launch.appearance, Appearance::Dark);
        assert_eq!(launch.page, sections::OVERVIEW);
    }

    #[test]
    fn the_last_value_wins() {
        assert_eq!(
            Launch::parse(["--theme", "dark", "--theme", "light"]).appearance,
            Appearance::Light
        );
    }

    #[test]
    fn an_unknown_option_does_not_swallow_the_next_one() {
        assert_eq!(
            Launch::parse(["--verbose", "--theme", "dark"]).appearance,
            Appearance::Dark
        );
    }

    #[test]
    fn a_screenshot_names_a_file() {
        let launch = Launch::parse(["--screenshot", "/tmp/shots/overview.png"]);
        assert_eq!(
            launch.screenshot,
            Some(PathBuf::from("/tmp/shots/overview.png"))
        );
        // A path may hold an equals sign after the first one.
        let launch = Launch::parse(["--screenshot=/tmp/a=b.png"]);
        assert_eq!(launch.screenshot, Some(PathBuf::from("/tmp/a=b.png")));
    }

    #[test]
    fn a_socket_names_where_the_daemon_listens() {
        assert_eq!(Launch::default().socket, None);
        let launch = Launch::parse(["--socket", "/tmp/anixops/core.sock"]);
        assert_eq!(launch.socket.as_deref(), Some("/tmp/anixops/core.sock"));
        let launch = Launch::parse(["--socket=/tmp/core.sock", "--theme", "dark"]);
        assert_eq!(launch.socket.as_deref(), Some("/tmp/core.sock"));
        assert_eq!(launch.appearance, Appearance::Dark);
    }
}
