//! The settings window: a window of its own over the main window, opened from the main window's menu and with
//! Ctrl+, as the macOS Settings are. A strip of tabs under the title (icon above the name), and one page of rounded
//! groups for each. What the pages say is decided in [`crate::settings`]; this draws it and sends the changes.
//!
//! The window asks the core for everything it shows every two seconds while it is open (and at once when it opens
//! and after each change it made). A change goes to the core on another thread; while one is out an older answer
//! is dropped, so that it cannot put the state from before the change back on the controls. A switch is only
//! written when its value differs (GtkSwitch::set_active ends a running toggle animation even for the same value,
//! which would swallow a click).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use client_window::CoreLink;
use gtk::{gio, glib};
use serde_json::{json, Value};

use crate::app_mode::{AppMode, AppPrefs};
use crate::launch::Appearance;
use crate::overview_page::control_row;
use crate::settings::{
    self, Action, AgentAccess, AgentLogEntry, Basics, Bundle, Edit, Health, Notifications,
    OnDemand, Rule, UiPrefs,
};
use crate::settings_cli;
use crate::settings_gateway::Gateway;
use crate::settings_gateway_page::GatewayGroup;
use crate::settings_update::{self, Outcome, State as UpdateState};
use crate::Language;

/// The window's current mode and what to call when the user picks another one.
type ModeBinding = (Rc<Cell<AppMode>>, Rc<dyn Fn(AppMode)>);

/// The width of the window, in logical pixels.
const WIDTH: i32 = 640;
/// The tallest a page gets before it scrolls.
const TALLEST: i32 = 680;
/// The most requests of AI tools the list shows, newest first (the core keeps 200).
const AGENT_LOG_ROWS: usize = 5;
/// How often the core is asked while the window is open.
const REFRESH_SECONDS: u32 = 2;
/// How long the core gets to answer a read, and to take a change.
const ASK: Duration = Duration::from_secs(10);
const CHANGE: Duration = Duration::from_secs(120);
/// How long the check for a newer version gets: the core's own limit is 30 seconds.
const UPDATE_CHECK: Duration = Duration::from_secs(45);
/// How long the copy button says that it copied.
const COPIED_FOR: Duration = Duration::from_millis(1500);

fn text(language: Language, id: &str) -> &'static str {
    client_strings::text(language, id)
}

/// A row with a title on the left and a control at its end. The row is named for a screen reader by its group and
/// title, so that the control carries the title alone.
pub(crate) fn row(
    group: &str,
    title: &str,
    control: &impl IsA<gtk::Widget>,
    separated: bool,
) -> gtk::ListBoxRow {
    let row = control_row(title, control, separated);
    row.update_property(&[gtk::accessible::Property::Label(&format!(
        "{group}, {title}"
    ))]);
    row
}

/// A switch that carries the title as its name.
pub(crate) fn switch(title: &str, name: &str) -> gtk::Switch {
    let switch = gtk::Switch::new();
    switch.set_widget_name(name);
    switch.update_property(&[gtk::accessible::Property::Label(title)]);
    switch
}

/// A push button that opens an address in the browser, named by the title of its row. A plain button, so that a
/// screen reader and the accessibility test find it like every other control of the window.
fn open_link(url: &'static str, label: &str, title: &str, name: &str) -> gtk::Button {
    let button = push(label, title, name);
    button.connect_clicked(move |button| {
        let window = button.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(url).launch(window.as_ref(), gtk::gio::Cancellable::NONE, |_| {});
    });
    button
}

/// A pop-up of choices that carries the title as its name.
fn popup(title: &str, name: &str, items: &[&str]) -> gtk::DropDown {
    let popup = gtk::DropDown::from_strings(items);
    popup.set_widget_name(name);
    crate::overview_page::name_dropdown(&popup, title, None);
    popup
}

/// A push button with its words, named by the title of its row.
pub(crate) fn push(label: &str, title: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::new();
    // The words of the button are centred by their glyphs, as the name beside it is.
    let words = gtk::Label::new(Some(label));
    button.set_child(Some(&centred(&words)));
    button.set_widget_name(name);
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button
}

/// A row of a list that holds one widget and no control of its own: 50 px high like the others, with the line above
/// it that every row but the first has.
fn plain_row(child: &impl IsA<gtk::Widget>, separated: bool) -> gtk::ListBoxRow {
    let outer = gtk::Overlay::new();
    outer.set_child(Some(child));
    if separated {
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        separator.set_valign(gtk::Align::Start);
        separator.set_can_target(false);
        separator.set_margin_start(12);
        outer.add_overlay(&separator);
    }
    let row = gtk::ListBoxRow::new();
    row.add_css_class("anx-keyvalue");
    row.set_activatable(false);
    row.set_selectable(false);
    row.set_height_request(50);
    row.set_child(Some(&outer));
    row
}

/// A row that names something on the left and has its words on the right, on the baseline of the name. The row is
/// named for a screen reader by its group and title.
pub(crate) fn value_row(
    group: &str,
    title: &str,
    separated: bool,
) -> (gtk::ListBoxRow, gtk::Label) {
    let line = crate::overview_page::KeyValue::new(title, separated);
    line.value.set_selectable(true);
    line.root
        .update_property(&[gtk::accessible::Property::Label(&format!(
            "{group}, {title}"
        ))]);
    (line.root, line.value)
}

/// A label that is centred in its row by its glyphs, as the names of the rows are.
fn centred(label: &gtk::Label) -> crate::optical::OpticalBox {
    crate::optical::OpticalBox::new(label, label)
}

/// A rounded group: the rows in it, its heading above.
pub(crate) fn group(heading: &str, rows: &[&gtk::ListBoxRow]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(heading);
    for row in rows {
        group.add(*row);
    }
    group
}

/// A sentence under a group, in small quiet letters.
pub(crate) fn note(words: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(words));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("caption");
    label.add_css_class("mesh-quiet");
    label
}

/// A group with the sentence that belongs to it under it.
pub(crate) fn section(group: &adw::PreferencesGroup, words: Option<&gtk::Label>) -> gtk::Box {
    let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    section.append(group);
    if let Some(words) = words {
        section.append(words);
    }
    section
}

/// A page: a column of sections that scrolls when it is taller than [`TALLEST`].
fn page(sections: &[&gtk::Box]) -> gtk::ScrolledWindow {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 16);
    column.set_margin_top(16);
    column.set_margin_bottom(20);
    column.set_margin_start(20);
    column.set_margin_end(20);
    for section in sections {
        column.append(*section);
    }
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(TALLEST);
    scroller.set_child(Some(&column));
    scroller
}

struct Widgets {
    notice: gtk::Label,
    mode: gtk::DropDown,
    start_after_login: gtk::Switch,
    auto_connect: gtk::Switch,
    tun: gtk::Switch,
    auto_update_subscriptions: gtk::Switch,
    auto_recover: gtk::Switch,
    auto_fastest: gtk::Switch,
    version: gtk::Label,
    update_check: gtk::Button,
    update_status: gtk::Label,
    update_status_row: gtk::ListBoxRow,
    update_open: gtk::Button,
    update_open_row: gtk::ListBoxRow,
    update_copy: gtk::Button,
    update_copy_words: gtk::Label,
    update_copy_row: gtk::ListBoxRow,
    update_manual: gtk::Label,
    block_quic: gtk::Switch,
    gateway: GatewayGroup,
    on_demand_enabled: gtk::Switch,
    rules: gtk::ListBox,
    other_wifi: gtk::DropDown,
    other: gtk::DropDown,
    restore: gtk::Button,
    restore_done: gtk::Label,
    appearance: gtk::DropDown,
    language: gtk::DropDown,
    notifications: gtk::Switch,
    crash_reports: gtk::Switch,
    integrity: gtk::Label,
    cold_start: gtk::Label,
    core_status: gtk::Label,
    system_proxy: gtk::Label,
    validate: gtk::Button,
    validate_result: gtk::Label,
    restart: gtk::Button,
    restart_done: gtk::Label,
    metrics: gtk::Switch,
    metrics_address: gtk::Label,
    metrics_row: gtk::ListBoxRow,
    agent_read: gtk::Switch,
    agent_act: gtk::Switch,
    agent_content: gtk::DropDown,
    agent_log: gtk::ListBox,
    /// Everything that needs the core.
    needs_core: Vec<gtk::Widget>,
}

struct Inner {
    window: adw::ApplicationWindow,
    language: Language,
    link: Arc<CoreLink>,
    widgets: Widgets,
    /// Set while the window puts the core's state on the controls: that is not the user's change.
    syncing: Cell<bool>,
    /// Counts the changes sent; an answer asked before one says nothing about the state after it.
    epoch: Cell<u64>,
    /// A question is out; the next one waits for its answer.
    asking: Cell<bool>,
    closed: Cell<bool>,
    last: RefCell<Option<Bundle>>,
    /// The Wi-Fi rules as the list shows them.
    shown_rules: RefCell<Vec<Rule>>,
    prefs: Cell<UiPrefs>,
    /// The mode in use, and what the main window does when it changes (set by [`Opener`]).
    mode: RefCell<Option<ModeBinding>>,
    /// The core is not reachable: what needs it waits.
    unreachable: Cell<bool>,
    /// The log of the AI tools' requests as the list shows it.
    shown_log: RefCell<Option<Vec<AgentLogEntry>>>,
    /// The check for a newer version, as the update group shows it, and whether this is a DEB installation.
    update: RefCell<UpdateState>,
    deb: bool,
}

/// The place of a mode in the pop-up.
fn mode_position(mode: AppMode) -> u32 {
    AppMode::ALL
        .iter()
        .position(|candidate| *candidate == mode)
        .unwrap_or(0) as u32
}

/// The settings window, for the main window to open.
pub struct SettingsWindow {
    inner: Rc<Inner>,
}

impl SettingsWindow {
    /// Builds the window over `parent`, on the tab `tab` (one of [`settings::TABS`]).
    pub fn new(
        parent: &adw::ApplicationWindow,
        language: Language,
        appearance: Appearance,
        link: Arc<CoreLink>,
        tab: Option<&str>,
    ) -> Self {
        let t = |id: &str| text(language, id);

        // ---- 通用: what happens at launch, and the version and the texts.
        // How the app is used: the pages the sidebar offers and where the window opens.
        let mode_heading = t("settings.group.mode");
        let mode_names: Vec<&str> = AppMode::ALL.iter().map(|mode| t(mode.wording())).collect();
        let mode = popup(t("settings.mode"), "app-mode", &mode_names);
        let mode_row = row(mode_heading, t("settings.mode"), &mode, false);
        let mode_group = group(mode_heading, &[&mode_row]);
        let mode_note = note(t("settings.mode.note"));

        // A row whose switch is flipped by pressing the row.
        let toggle_row = |heading: &str, title: &str, switch: &gtk::Switch, separated: bool| {
            let line = row(heading, title, switch, separated);
            line.set_activatable(true);
            line.connect_activate({
                let switch = switch.clone();
                move |_| switch.set_active(!switch.is_active())
            });
            line
        };
        let start_after_login = switch(t("settings.start_after_login"), "start-after-login");
        let auto_connect = switch(t("settings.auto_connect"), "auto-connect");
        let startup = t("settings.group.startup");
        let login_row = toggle_row(
            startup,
            t("settings.start_after_login"),
            &start_after_login,
            false,
        );
        let connect_row = toggle_row(startup, t("settings.auto_connect"), &auto_connect, true);
        let startup_group = group(startup, &[&login_row, &connect_row]);

        // The connection: TUN mode, and what the core does by itself.
        let connection = t("settings.group.connection");
        let tun = switch(t("settings.tun"), "tun-mode");
        let auto_update_subscriptions = switch(
            t("settings.auto_update_subscriptions"),
            "auto-update-subscriptions",
        );
        let auto_recover = switch(t("settings.auto_recover"), "auto-recover");
        let auto_fastest = switch(t("settings.auto_fastest"), "auto-fastest");
        let tun_row = toggle_row(connection, t("settings.tun"), &tun, false);
        let update_row = toggle_row(
            connection,
            t("settings.auto_update_subscriptions"),
            &auto_update_subscriptions,
            true,
        );
        let recover_row = toggle_row(connection, t("settings.auto_recover"), &auto_recover, true);
        let fastest_row = toggle_row(connection, t("settings.auto_fastest"), &auto_fastest, true);
        let connection_group = group(
            connection,
            &[&tun_row, &update_row, &recover_row, &fastest_row],
        );
        let connection_section = section(&connection_group, Some(&note(t("settings.tun.note"))));
        connection_section.append(&note(t("settings.auto.note")));

        let about = t("settings.group.about");
        let (version_row, version) = value_row(about, t("settings.version"), false);
        let terms = open_link(
            settings::TERMS_URL,
            t("settings.view"),
            t("settings.terms"),
            "terms",
        );
        let terms_row = row(about, t("settings.terms"), &terms, true);
        let privacy = open_link(
            settings::PRIVACY_URL,
            t("settings.view"),
            t("settings.privacy_policy"),
            "privacy-policy",
        );
        let privacy_row = row(about, t("settings.privacy_policy"), &privacy, true);

        // The check for a newer version: only when pressed, and it opens the download page (nothing is downloaded).
        let update_check = push(
            t("settings.update_check"),
            t("settings.update_check"),
            "update-check",
        );
        let update_row = row(about, t("settings.update"), &update_check, true);
        let (update_status_row, update_status) =
            value_row(about, t("settings.update.status"), true);
        let update_open = push(
            t("settings.update.open"),
            t("settings.update.open"),
            "update-open",
        );
        let update_open_row = row(about, t("settings.update.page"), &update_open, true);
        let update_copy_words = gtk::Label::new(Some(t("settings.update.copy")));
        let update_copy = push(
            t("settings.update.copy"),
            t("settings.update.copy"),
            "update-copy",
        );
        update_copy.set_child(Some(&centred(&update_copy_words)));
        let update_copy_row = row(about, t("settings.update.command"), &update_copy, true);
        let about_group = group(
            about,
            &[
                &version_row,
                &update_row,
                &update_status_row,
                &update_open_row,
                &update_copy_row,
                &terms_row,
                &privacy_row,
            ],
        );
        let update_manual = note(t("settings.update.manual"));
        let about_section = section(&about_group, Some(&update_manual));
        let general = page(&[
            &section(&mode_group, Some(&mode_note)),
            &section(&startup_group, None),
            &connection_section,
            &about_section,
        ]);

        // ---- 网络: QUIC, the rules by network, recovery.
        let traffic = t("settings.group.traffic");
        let block_quic = switch(t("settings.block_quic"), "block-quic");
        let quic_row = row(traffic, t("settings.block_quic"), &block_quic, false);
        quic_row.set_activatable(true);
        quic_row.connect_activate({
            let switch = block_quic.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let traffic_group = group(traffic, &[&quic_row]);
        let quic_note = note(t("settings.block_quic.note"));

        let by_network = t("settings.group.on_demand");
        let on_demand_enabled = switch(t("settings.on_demand.enabled"), "on-demand-enabled");
        let enabled_row = row(
            by_network,
            t("settings.on_demand.enabled"),
            &on_demand_enabled,
            false,
        );
        enabled_row.set_activatable(true);
        enabled_row.connect_activate({
            let switch = on_demand_enabled.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let choices: Vec<&str> = Action::ALL
            .iter()
            .map(|action| t(action.wording()))
            .collect();
        let other_wifi = popup(
            t("settings.on_demand.other_wifi"),
            "on-demand-other-wifi",
            &choices,
        );
        let other_wifi_row = row(
            by_network,
            t("settings.on_demand.other_wifi"),
            &other_wifi,
            true,
        );
        let other = popup(t("settings.on_demand.other"), "on-demand-other", &choices);
        let other_row = row(by_network, t("settings.on_demand.other"), &other, true);
        let on_demand_group = group(by_network, &[&enabled_row, &other_wifi_row, &other_row]);
        let on_demand_note = note(t("settings.on_demand.note"));

        // The Wi-Fi rules: a list of rows, the last of them the button that adds one.
        let rules = gtk::ListBox::new();
        rules.set_widget_name("on-demand-rules");
        rules.set_selection_mode(gtk::SelectionMode::None);
        rules.add_css_class("boxed-list");
        rules.update_property(&[gtk::accessible::Property::Label(t("settings.on_demand"))]);
        let rules_heading = gtk::Label::new(Some(t("settings.on_demand.heading")));
        rules_heading.set_xalign(0.0);
        rules_heading.add_css_class("heading");
        let rules_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        rules_section.append(&rules_heading);
        rules_section.append(&rules);

        let recovery = t("settings.group.recovery");
        let restore = push(
            t("settings.restore"),
            t("settings.restore_network"),
            "restore-network",
        );
        let restore_row = row(recovery, t("settings.restore_network"), &restore, false);
        let recovery_group = group(recovery, &[&restore_row]);
        let restore_note = note(t("settings.restore.note"));
        let restore_done = note("");
        restore_done.set_visible(false);
        let recovery_section = section(&recovery_group, Some(&restore_note));
        recovery_section.append(&restore_done);
        let gateway = GatewayGroup::new(language);
        let network = page(&[
            &section(&traffic_group, Some(&quic_note)),
            &gateway.section,
            &section(&on_demand_group, Some(&on_demand_note)),
            &rules_section,
            &recovery_section,
        ]);

        // ---- 外观: the colour scheme and the language.
        let look = t("settings.tab.appearance");
        let appearance_names = [
            t("settings.follow_system"),
            t("settings.appearance.light"),
            t("settings.appearance.dark"),
        ];
        let appearance_popup = popup(t("settings.appearance"), "appearance", &appearance_names);
        let appearance_row = row(look, t("settings.appearance"), &appearance_popup, false);
        let language_names = [
            t("settings.follow_system"),
            Language::Chinese.name(),
            Language::TraditionalChinese.name(),
            Language::English.name(),
        ];
        let language_popup = popup(t("settings.language"), "language", &language_names);
        let language_row = row(look, t("settings.language"), &language_popup, true);
        let look_group = group(look, &[&appearance_row, &language_row]);
        let language_note = note(t("settings.language.note"));
        let appearance_page = page(&[&section(&look_group, Some(&language_note))]);

        // ---- 通知
        let alerts = t("settings.tab.notifications");
        let notifications = switch(t("settings.notifications"), "notifications");
        let notifications_row = row(alerts, t("settings.notifications"), &notifications, false);
        notifications_row.set_activatable(true);
        notifications_row.connect_activate({
            let switch = notifications.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let alerts_group = group(alerts, &[&notifications_row]);
        let alerts_note = note(t("settings.notifications.note"));
        let notifications_page = page(&[&section(&alerts_group, Some(&alerts_note))]);

        // ---- 隐私
        let privacy_heading = t("settings.tab.privacy");
        let crash_reports = switch(t("settings.crash_reports"), "crash-reports");
        let crash_row = row(
            privacy_heading,
            t("settings.crash_reports"),
            &crash_reports,
            false,
        );
        crash_row.set_activatable(true);
        crash_row.connect_activate({
            let switch = crash_reports.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let (integrity_row, integrity) = value_row(privacy_heading, t("settings.integrity"), true);
        let (cold_row, cold_start) = value_row(privacy_heading, t("settings.cold_start"), true);
        let privacy_group = group(privacy_heading, &[&crash_row, &integrity_row, &cold_row]);
        let crash_note = note(t("settings.crash_reports.note"));
        let privacy_page = page(&[&section(&privacy_group, Some(&crash_note))]);

        // ---- 高级: the core, and the metrics.
        let core_heading = t("settings.group.core");
        let (core_row, core_status) = value_row(core_heading, t("settings.core_status"), false);
        let (proxy_row, system_proxy) =
            value_row(core_heading, t("settings.system_proxy_status"), true);
        let validate = push(
            t("settings.validate.run"),
            t("settings.validate"),
            "validate-configuration",
        );
        let validate_row = row(core_heading, t("settings.validate"), &validate, true);
        let restart = push(
            t("settings.restart.run"),
            t("settings.restart_core"),
            "restart-core",
        );
        let restart_row = row(core_heading, t("settings.restart_core"), &restart, true);
        let core_group = group(
            core_heading,
            &[&core_row, &proxy_row, &validate_row, &restart_row],
        );
        let validate_result = note("");
        validate_result.set_visible(false);
        validate_result.set_selectable(true);
        let restart_done = note("");
        restart_done.set_visible(false);
        let core_section = section(&core_group, Some(&validate_result));
        core_section.append(&restart_done);

        let metrics_heading = t("settings.group.metrics");
        let metrics = switch(t("settings.metrics"), "metrics");
        let metrics_row_switch = row(metrics_heading, t("settings.metrics"), &metrics, false);
        metrics_row_switch.set_activatable(true);
        metrics_row_switch.connect_activate({
            let switch = metrics.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let (metrics_row, metrics_address) =
            value_row(metrics_heading, t("settings.metrics.address"), true);
        metrics_row.set_visible(false);
        let metrics_group = group(metrics_heading, &[&metrics_row_switch, &metrics_row]);
        let metrics_note = note(t("settings.metrics.note"));

        // External tool access: whether AI tools may read the state, how much of a request they see, the
        // configuration to give them, and what they asked for.
        let agent_heading = t("settings.group.agent");
        let agent_read = switch(t("settings.agent_access"), "agent-access");
        let agent_read_row = row(
            agent_heading,
            t("settings.agent_access"),
            &agent_read,
            false,
        );
        agent_read_row.set_activatable(true);
        agent_read_row.connect_activate({
            let switch = agent_read.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let levels: Vec<&str> = AgentAccess::LEVELS
            .iter()
            .map(|level| t(settings::agent_content_wording(level)))
            .collect();
        // Actions: each one is confirmed by the user in a dialog of this app (docs/mcp-desktop.md §6). Off by
        // default, and only offered while reading is on.
        let agent_act = switch(t("settings.agent_act"), "agent-act");
        agent_act.set_sensitive(false);
        let agent_act_row = row(agent_heading, t("settings.agent_act"), &agent_act, true);
        agent_act_row.set_activatable(true);
        agent_act_row.connect_activate({
            let switch = agent_act.clone();
            move |_| {
                if switch.is_sensitive() {
                    switch.set_active(!switch.is_active())
                }
            }
        });
        let agent_content = popup(t("settings.agent_content"), "agent-content", &levels);
        agent_content.set_sensitive(false);
        let agent_content_row = row(
            agent_heading,
            t("settings.agent_content"),
            &agent_content,
            true,
        );
        let configuration = settings::agent_configuration(&settings::agent_tool_path());
        let copy_words = gtk::Label::new(Some(t("settings.agent_config.copy")));
        let agent_copy = gtk::Button::new();
        agent_copy.set_child(Some(&centred(&copy_words)));
        agent_copy.set_widget_name("agent-config-copy");
        agent_copy.update_property(&[gtk::accessible::Property::Label(t("settings.agent_config"))]);
        agent_copy.connect_clicked({
            let (words, configuration) = (copy_words.clone(), configuration.clone());
            let copied = t("settings.agent_config.copied");
            let copy = t("settings.agent_config.copy");
            move |button| {
                button.clipboard().set_text(&configuration);
                words.set_label(copied);
                let words = words.clone();
                glib::timeout_add_local_once(Duration::from_millis(1500), move || {
                    words.set_label(copy)
                });
            }
        });
        let agent_copy_row = row(agent_heading, t("settings.agent_config"), &agent_copy, true);
        let agent_config = gtk::Label::new(Some(&configuration));
        agent_config.set_widget_name("agent-config");
        agent_config.set_xalign(0.0);
        agent_config.set_wrap(true);
        agent_config.set_selectable(true);
        agent_config.add_css_class("monospace");
        agent_config.add_css_class("caption");
        // Under the group like the sentence of a group, not a row of it: a row measures its text block by the first
        // line of a text, which a configuration of several lines does not fit (G6, G7).
        // One group, so that the page is no taller than it needs to be: a second group with its own heading would
        // push the last rows under the edge of the window in the pictures, where a row is cut through.
        let agent_group = group(
            agent_heading,
            &[
                &agent_read_row,
                &agent_act_row,
                &agent_content_row,
                &agent_copy_row,
            ],
        );
        let agent_note = note(t("settings.agent_access.note"));
        let agent_act_note = note(t("settings.agent_act.note"));
        let agent_section = section(&agent_group, Some(&agent_note));
        agent_section.append(&agent_act_note);
        agent_section.append(&agent_config);
        let agent_log = gtk::ListBox::new();
        agent_log.set_widget_name("agent-log");
        agent_log.set_selection_mode(gtk::SelectionMode::None);
        agent_log.add_css_class("boxed-list");
        agent_log.update_property(&[gtk::accessible::Property::Label(t("settings.agent_log"))]);
        let agent_log_heading = gtk::Label::new(Some(t("settings.agent_log")));
        agent_log_heading.set_xalign(0.0);
        agent_log_heading.add_css_class("heading");
        let agent_log_note = note(t("settings.agent_log.note"));
        let agent_log_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        agent_log_section.append(&agent_log_heading);
        agent_log_section.append(&agent_log);
        agent_log_section.append(&agent_log_note);
        // The command-line tool (docs/desktop-cli.md): where it is, and the command to copy. It needs no core.
        let cli_heading = t("settings.cli_group");
        let tool = settings_cli::tool_path(&std::env::current_exe().unwrap_or_default());
        let tool_on_path =
            settings_cli::on_path(std::env::var_os("PATH").as_deref(), |path| path.is_file());
        let (cli_location_row, cli_location) =
            value_row(cli_heading, t("settings.cli_location"), false);
        cli_location.set_label(&tool.to_string_lossy());
        let copy = push(t("settings.cli_copy"), t("settings.cli_copy"), "cli-copy");
        let copy_words = gtk::Label::new(Some(t("settings.cli_copy")));
        copy.set_child(Some(&centred(&copy_words)));
        let copied = settings_cli::command(&tool, tool_on_path);
        copy.connect_clicked(move |button| {
            button.clipboard().set_text(&copied);
            copy_words.set_label(text(language, "settings.cli_copied"));
            // The words come back after a moment, in the button's own place (no toast).
            let words = copy_words.clone();
            glib::timeout_add_local_once(Duration::from_millis(1500), move || {
                words.set_label(text(language, "settings.cli_copy"));
            });
        });
        let copy_row = row(cli_heading, t("settings.cli_copy"), &copy, true);
        let cli_group = group(cli_heading, &[&cli_location_row, &copy_row]);
        let cli_note = note(t(settings_cli::note_wording(tool_on_path)));
        // The window shows 664 px of this page in the pictures and the rest scrolls: the order puts the edge of the
        // view under a sentence of the AI tools' group, not through the rows of a list, which a cut row fails (G6, G7).
        let advanced = page(&[
            &core_section,
            &section(&metrics_group, Some(&metrics_note)),
            &agent_section,
            &agent_log_section,
            &section(&cli_group, Some(&cli_note)),
        ]);

        // ---- the window
        let notice = gtk::Label::new(None);
        notice.set_widget_name("settings-notice");
        notice.set_xalign(0.0);
        notice.set_wrap(true);
        notice.set_selectable(true);
        notice.add_css_class("error");
        notice.set_margin_top(8);
        notice.set_margin_start(20);
        notice.set_margin_end(20);
        notice.set_visible(false);

        let pages: Vec<(&str, gtk::ScrolledWindow)> = vec![
            ("general", general),
            ("network", network),
            ("appearance", appearance_page),
            ("notifications", notifications_page),
            ("privacy", privacy_page),
            ("advanced", advanced),
        ];
        let stack = gtk::Stack::new();
        stack.set_vhomogeneous(false);
        stack.set_hhomogeneous(true);
        stack.set_interpolate_size(true);
        for (id, scroller) in &pages {
            stack.add_named(scroller, Some(*id));
        }
        let title = adw::WindowTitle::new("", "");

        // The tabs: an icon above the name, one chosen at a time.
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        strip.set_halign(gtk::Align::Center);
        strip.set_margin_bottom(8);
        // The buttons are not a GTK group: the tab opened on is checked by `select`, one place that sets the
        // page, the title and every button together, so the checked button is always the page shown.
        let mut buttons: Vec<(&'static str, gtk::ToggleButton)> = Vec::new();
        for id in settings::TABS {
            let name = t(settings::tab_wording(id));
            let icon = gtk::Image::from_icon_name(settings::tab_icon(id));
            icon.set_pixel_size(20);
            icon.set_accessible_role(gtk::AccessibleRole::Presentation);
            let label = gtk::Label::new(Some(name));
            label.add_css_class("caption");
            let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
            content.set_margin_start(10);
            content.set_margin_end(10);
            content.set_margin_top(4);
            content.set_margin_bottom(4);
            content.append(&icon);
            content.append(&label);
            let button = gtk::ToggleButton::new();
            button.set_child(Some(&content));
            button.add_css_class("flat");
            button.add_css_class("settings-tab");
            button.set_widget_name(&format!("settings-tab-{id}"));
            button.update_property(&[gtk::accessible::Property::Label(name)]);
            strip.append(&button);
            buttons.push((id, button));
        }
        let current: Rc<Cell<&'static str>> = Rc::new(Cell::new(settings::TABS[0]));
        let busy = Rc::new(Cell::new(false));
        let select: Rc<dyn Fn(&'static str)> = Rc::new({
            let (stack, title, buttons) = (stack.clone(), title.clone(), buttons.clone());
            let (current, busy) = (current.clone(), busy.clone());
            move |wanted: &'static str| {
                current.set(wanted);
                stack.set_visible_child_name(wanted);
                title.set_title(text(language, settings::tab_wording(wanted)));
                busy.set(true);
                for (id, button) in &buttons {
                    let on = *id == wanted;
                    if button.is_active() != on {
                        button.set_active(on);
                    }
                }
                busy.set(false);
            }
        });
        for (id, button) in &buttons {
            let (select, current, busy, id) = (select.clone(), current.clone(), busy.clone(), *id);
            button.connect_toggled(move |button| {
                if busy.get() {
                    return;
                }
                if button.is_active() {
                    select(id);
                } else if current.get() == id {
                    // Pressing the tab that is shown must not uncheck it.
                    busy.set(true);
                    button.set_active(true);
                    busy.set(false);
                }
            });
        }
        let chosen = tab
            .and_then(|wanted| buttons.iter().find(|(id, _)| *id == wanted))
            .or_else(|| buttons.first());
        if let Some((id, _)) = chosen {
            select(id);
        }

        let bar = adw::HeaderBar::new();
        bar.set_title_widget(Some(&title));
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&notice);
        body.append(&stack);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&bar);
        view.add_top_bar(&strip);
        view.set_content(Some(&body));

        let window = adw::ApplicationWindow::builder()
            .default_width(WIDTH)
            .width_request(WIDTH)
            .resizable(false)
            .title(t("nav.settings"))
            .build();
        window.set_transient_for(Some(parent));
        window.set_content(Some(&view));
        // Focus starts on the tab that is shown, so the keyboard focus ring never marks another tab on open;
        // the arrow and Tab keys still move between the tabs.
        if let Some((_, button)) = buttons.iter().find(|(id, _)| *id == current.get()) {
            gtk::prelude::GtkWindowExt::set_focus(&window, Some(button));
        }

        let needs_core: Vec<gtk::Widget> = vec![
            start_after_login.clone().upcast(),
            auto_connect.clone().upcast(),
            tun.clone().upcast(),
            auto_update_subscriptions.clone().upcast(),
            auto_recover.clone().upcast(),
            auto_fastest.clone().upcast(),
            block_quic.clone().upcast(),
            gateway.switch.clone().upcast(),
            on_demand_enabled.clone().upcast(),
            other_wifi.clone().upcast(),
            other.clone().upcast(),
            restore.clone().upcast(),
            update_check.clone().upcast(),
            notifications.clone().upcast(),
            crash_reports.clone().upcast(),
            validate.clone().upcast(),
            restart.clone().upcast(),
            metrics.clone().upcast(),
            rules.clone().upcast(),
            agent_read.clone().upcast(),
            agent_log.clone().upcast(),
        ];
        let widgets = Widgets {
            notice,
            mode,
            start_after_login,
            auto_connect,
            tun,
            auto_update_subscriptions,
            auto_recover,
            auto_fastest,
            version,
            update_check,
            update_status,
            update_status_row,
            update_open,
            update_open_row,
            update_copy,
            update_copy_words,
            update_copy_row,
            update_manual,
            block_quic,
            gateway,
            on_demand_enabled,
            rules,
            other_wifi,
            other,
            restore,
            restore_done,
            appearance: appearance_popup,
            language: language_popup,
            notifications,
            crash_reports,
            integrity,
            cold_start,
            core_status,
            system_proxy,
            validate,
            validate_result,
            restart,
            restart_done,
            metrics,
            metrics_address,
            metrics_row,
            agent_read,
            agent_act,
            agent_content,
            agent_log,
            needs_core,
        };
        let prefs = UiPrefs {
            appearance,
            language: UiPrefs::load().language,
        };
        let inner = Rc::new(Inner {
            window,
            language,
            link,
            widgets,
            syncing: Cell::new(false),
            epoch: Cell::new(0),
            asking: Cell::new(false),
            closed: Cell::new(false),
            last: RefCell::new(None),
            shown_rules: RefCell::new(Vec::new()),
            prefs: Cell::new(prefs),
            mode: RefCell::new(None),
            unreachable: Cell::new(true),
            shown_log: RefCell::new(None),
            update: RefCell::new(UpdateState::Idle),
            deb: settings_update::running_from_deb(),
        });
        Inner::connect(&inner);
        inner.show_update(UpdateState::Idle);
        Inner::draw_rules(&inner, &[]);
        Inner::draw_agent_log(&inner, &[]);
        Inner::show_unreachable(&inner, true);
        inner.syncing.set(true);
        inner
            .widgets
            .mode
            .set_selected(mode_position(AppPrefs::load().mode_in_use()));
        inner.widgets.appearance.set_selected(match appearance {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        });
        inner.widgets.language.set_selected(match prefs.language {
            None => 0,
            Some(Language::Chinese) => 1,
            Some(Language::TraditionalChinese) => 2,
            Some(Language::English) => 3,
        });
        inner.syncing.set(false);
        Self { inner }
    }

    /// Tells the window which mode is in use and what to do when the user chooses another.
    pub fn set_mode(&self, mode: Rc<Cell<AppMode>>, moved: Rc<dyn Fn(AppMode)>) {
        let inner = &self.inner;
        inner.syncing.set(true);
        inner.widgets.mode.set_selected(mode_position(mode.get()));
        inner.syncing.set(false);
        *inner.mode.borrow_mut() = Some((mode, moved));
    }

    /// The window.
    pub fn window(&self) -> &adw::ApplicationWindow {
        &self.inner.window
    }

    /// Shows the window and asks the core what it holds now.
    pub fn present(&self) {
        self.inner.window.present();
        Inner::refresh(&self.inner);
    }

    /// Tells the window the version of the core it is connected to (`None` while there is none).
    pub fn set_core(&self, version: Option<&str>) {
        self.inner
            .widgets
            .version
            .set_label(version.unwrap_or("\u{2013}"));
    }
}

impl Inner {
    fn t(&self, id: &str) -> &'static str {
        text(self.language, id)
    }

    /// Hooks the controls up to the core.
    fn connect(this: &Rc<Self>) {
        let w = &this.widgets;
        // A switch that takes effect at once: the command and its arguments for the value the user chose.
        let wire = |switch: &gtk::Switch, make: fn(&Rc<Inner>, bool) -> (&'static str, Value)| {
            let weak = Rc::downgrade(this);
            switch.connect_active_notify(move |switch| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let (command, args) = make(&this, switch.is_active());
                Inner::send(&this, command, args, |_, _| {});
            });
        };
        // The five switches `save_preferences` holds go together: each sends the others as they stand.
        wire(&w.start_after_login, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(0, on))
        });
        wire(&w.auto_connect, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(1, on))
        });
        wire(&w.auto_update_subscriptions, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(2, on))
        });
        wire(&w.auto_recover, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(3, on))
        });
        wire(&w.auto_fastest, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(4, on))
        });
        // TUN mode: saved for the next connection, or the running one is opened again the new way.
        wire(&w.tun, |_, on| ("set_tun_mode", json!({ "enabled": on })));
        w.mode.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let mode = AppMode::ALL
                    .get(popup.selected() as usize)
                    .copied()
                    .unwrap_or_default();
                let chosen = AppPrefs {
                    mode: Some(mode),
                    ..AppPrefs::load()
                };
                if let Err(problem) = chosen.save() {
                    this.fail(&problem);
                }
                if let Some((_, moved)) = this.mode.borrow().as_ref() {
                    moved(mode);
                };
            }
        });
        wire(&w.block_quic, |_, on| {
            (settings::SET_BLOCK_QUIC, json!({ "enabled": on }))
        });
        wire(&w.gateway.switch, |_, on| {
            (crate::settings_gateway::SET, json!({ "enabled": on }))
        });
        wire(&w.crash_reports, |_, on| {
            (settings::SET_CRASH_REPORTS, json!({ "enabled": on }))
        });
        wire(&w.metrics, |_, on| {
            (settings::SET_METRICS, json!({ "enabled": on }))
        });
        wire(&w.agent_read, |this, on| {
            (
                settings::SET_AGENT_ACCESS,
                AgentAccess::args(on, &this.agent_now().content, None),
            )
        });
        wire(&w.agent_act, |this, on| {
            let now = this.agent_now();
            (
                settings::SET_AGENT_ACCESS,
                AgentAccess::args(now.read, &now.content, Some(on)),
            )
        });
        wire(&w.notifications, |this, on| {
            (
                settings::NOTIFICATIONS,
                Notifications::args(this.language, on),
            )
        });
        wire(&w.on_demand_enabled, |this, on| {
            (settings::ON_DEMAND, this.rules_update(Edit::Enabled(on)))
        });

        w.agent_content.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let level = AgentAccess::LEVELS
                    .get(popup.selected() as usize)
                    .copied()
                    .unwrap_or("summary");
                let args = AgentAccess::args(this.agent_now().read, level, None);
                Inner::send(&this, settings::SET_AGENT_ACCESS, args, |_, _| {});
            }
        });

        for (popup, other_wifi) in [(&w.other_wifi, true), (&w.other, false)] {
            let weak = Rc::downgrade(this);
            popup.connect_selected_notify(move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let action = Action::ALL
                    .get(popup.selected() as usize)
                    .copied()
                    .unwrap_or(Action::Connect);
                let edit = if other_wifi {
                    Edit::OtherWifi(action)
                } else {
                    Edit::Other(action)
                };
                Inner::send(
                    &this,
                    settings::ON_DEMAND,
                    this.rules_update(edit),
                    |_, _| {},
                );
            });
        }

        // Buttons that run something in the core and say what came of it under their group.
        w.restore.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                let Some(this) = weak.upgrade() else { return };
                Inner::send(&this, settings::RESTORE, json!({}), |this, result| {
                    if result.is_ok() {
                        this.say(&this.widgets.restore_done, this.t("settings.restore.done"));
                    }
                });
            }
        });
        w.validate.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                let Some(this) = weak.upgrade() else { return };
                Inner::send(&this, settings::VALIDATE, json!({}), |this, result| {
                    if let Ok(answer) = result {
                        let words = settings::validate_result(this.language, answer);
                        this.say(&this.widgets.validate_result, &words);
                    }
                });
            }
        });
        w.restart.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                let Some(this) = weak.upgrade() else { return };
                Inner::send(&this, settings::RESTART, json!({}), |this, result| {
                    if result.is_ok() {
                        this.say(&this.widgets.restart_done, this.t("settings.restart.done"));
                    }
                });
            }
        });

        // The check for a newer version.
        w.update_check.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    Inner::check_update(&this);
                }
            }
        });
        w.update_open.connect_clicked({
            let weak = Rc::downgrade(this);
            move |button| {
                let Some(this) = weak.upgrade() else { return };
                let page = match &*this.update.borrow() {
                    UpdateState::Done(Outcome::Available { page, .. }) => Some(page.clone()),
                    _ => None,
                };
                if let Some(page) = page {
                    let window = button.root().and_downcast::<gtk::Window>();
                    gtk::UriLauncher::new(&page).launch(
                        window.as_ref(),
                        gtk::gio::Cancellable::NONE,
                        |_| {},
                    );
                }
            }
        });
        w.update_copy.connect_clicked({
            let weak = Rc::downgrade(this);
            move |button| {
                let Some(this) = weak.upgrade() else { return };
                let command = match &*this.update.borrow() {
                    UpdateState::Done(Outcome::Available { command, .. }) => command.clone(),
                    _ => None,
                };
                if let Some(command) = command {
                    button.clipboard().set_text(&command);
                    let words = this.widgets.update_copy_words.clone();
                    words.set_label(this.t("settings.update.copied"));
                    // The words come back after a moment, in the button's own place (no toast).
                    let language = this.language;
                    glib::timeout_add_local_once(COPIED_FOR, move || {
                        words.set_label(text(language, "settings.update.copy"));
                    });
                }
            }
        });

        // The window's own settings.
        w.appearance.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let appearance = match popup.selected() {
                    1 => Appearance::Light,
                    2 => Appearance::Dark,
                    _ => Appearance::System,
                };
                let mut prefs = this.prefs.get();
                prefs.appearance = appearance;
                this.prefs.set(prefs);
                adw::StyleManager::default().set_color_scheme(match appearance {
                    Appearance::System => adw::ColorScheme::Default,
                    Appearance::Light => adw::ColorScheme::ForceLight,
                    Appearance::Dark => adw::ColorScheme::ForceDark,
                });
                if let Err(problem) = prefs.save() {
                    this.fail(&problem);
                }
            }
        });
        w.language.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let mut prefs = this.prefs.get();
                prefs.language = match popup.selected() {
                    1 => Some(Language::Chinese),
                    2 => Some(Language::TraditionalChinese),
                    3 => Some(Language::English),
                    _ => None,
                };
                this.prefs.set(prefs);
                if let Err(problem) = prefs.save() {
                    this.fail(&problem);
                }
            }
        });

        this.window.connect_destroy({
            let weak = Rc::downgrade(this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.closed.set(true);
                }
            }
        });
        // The core is asked again while the window is open.
        glib::timeout_add_seconds_local(REFRESH_SECONDS, {
            let weak = Rc::downgrade(this);
            move || match weak.upgrade() {
                Some(this) if !this.closed.get() => {
                    if this.window.is_visible() {
                        Inner::refresh(&this);
                    }
                    glib::ControlFlow::Continue
                }
                _ => glib::ControlFlow::Break,
            }
        });
    }

    /// Asks the core for the newest version, on another thread, and shows what it says.
    fn check_update(this: &Rc<Self>) {
        if matches!(*this.update.borrow(), UpdateState::Checking) {
            return;
        }
        this.show_update(UpdateState::Checking);
        let link = Arc::clone(&this.link);
        let task =
            gio::spawn_blocking(move || link.ask(settings_update::CHECK, json!({}), UPDATE_CHECK));
        let this = Rc::clone(this);
        glib::spawn_future_local(async move {
            let result = task
                .await
                .unwrap_or_else(|_| Err("update.unreachable: closed".to_owned()));
            if !this.closed.get() {
                this.show_update(settings_update::state_of(&result, this.deb));
            }
        });
    }

    /// Puts a state of the check on the update group: the line that says it, and the rows that belong to it.
    fn show_update(&self, state: UpdateState) {
        let w = &self.widgets;
        let words = settings_update::status_words(self.language, &state);
        if w.update_status.label().as_str() != words {
            w.update_status.set_label(&words);
        }
        w.update_status_row.set_visible(!words.is_empty());
        let available = match &state {
            UpdateState::Done(Outcome::Available { command, .. }) => Some(command.is_some()),
            _ => None,
        };
        w.update_open_row.set_visible(available.is_some());
        w.update_copy_row.set_visible(available == Some(true));
        w.update_manual
            .set_visible(available == Some(false) && !self.deb);
        w.update_check
            .set_sensitive(!matches!(state, UpdateState::Checking));
        *self.update.borrow_mut() = state;
    }

    /// The arguments of `save_preferences` with switch number `changed` (login, connect, update subscriptions, recover,
    /// fastest) at `on` and the others as they stand.
    fn preference_args(&self, changed: usize, on: bool) -> Value {
        let w = &self.widgets;
        let mut state = [
            w.start_after_login.is_active(),
            w.auto_connect.is_active(),
            w.auto_update_subscriptions.is_active(),
            w.auto_recover.is_active(),
            w.auto_fastest.is_active(),
        ];
        state[changed] = on;
        settings::preference_args(state[0], state[1], state[2], state[3], state[4])
    }

    /// The arguments of `on_demand_settings` that make `edit` to the rules as they are shown.
    fn rules_update(&self, edit: Edit) -> Value {
        match self.last.borrow().as_ref() {
            Some(bundle) => bundle.on_demand.update(edit),
            None => OnDemand::read(&Value::Null).update(edit),
        }
    }

    /// What the core holds about AI tools, as the window last saw it.
    fn agent_now(&self) -> AgentAccess {
        self.last
            .borrow()
            .as_ref()
            .map(|bundle| bundle.agent.clone())
            .unwrap_or_default()
    }

    /// The content level and the action switch are offered while reading is on and the core is there.
    fn update_agent_content(&self, read: bool) {
        let offered = read && !self.unreachable.get();
        self.widgets.agent_content.set_sensitive(offered);
        self.widgets.agent_act.set_sensitive(offered);
    }

    fn say(&self, label: &gtk::Label, words: &str) {
        label.set_label(words);
        label.set_visible(!words.is_empty());
    }

    /// Why a change did not work, in the core's words.
    fn fail(&self, problem: &str) {
        let problem = crate::settings_gateway::failure_text(self.language, problem);
        let words = client_strings::format(self.language, "settings.failed", &[&problem]);
        self.say(&self.widgets.notice, &words);
    }

    /// Sends a change to the core on another thread. `after` sees the answer on this one; the controls are put
    /// back to what the core holds, whether it took the change or not.
    fn send(
        this: &Rc<Self>,
        command: &'static str,
        args: Value,
        after: impl Fn(&Rc<Inner>, &Result<Value, String>) + 'static,
    ) {
        this.epoch.set(this.epoch.get() + 1);
        let link = Arc::clone(&this.link);
        let task = gio::spawn_blocking(move || link.ask(command, args, CHANGE));
        let this = Rc::clone(this);
        glib::spawn_future_local(async move {
            let result = task.await.unwrap_or_else(|_| Err("closed".to_owned()));
            match &result {
                Ok(_) => this.say(&this.widgets.notice, ""),
                Err(problem) => this.fail(problem),
            }
            after(&this, &result);
            // A change moves the epoch again, so that what was asked before it is not drawn.
            this.epoch.set(this.epoch.get() + 1);
            Inner::refresh(&this);
        });
    }

    /// Asks the core for everything the window shows, unless a question is still out.
    fn refresh(this: &Rc<Self>) {
        if this.asking.get() || this.closed.get() {
            return;
        }
        this.asking.set(true);
        let epoch = this.epoch.get();
        let link = Arc::clone(&this.link);
        let language = this.language;
        let task = gio::spawn_blocking(move || -> Result<Bundle, String> {
            Ok(Bundle {
                basics: Basics::read(&link.ask(settings::SNAPSHOT, json!({}), ASK)?),
                health: Health::read(&link.ask(settings::HEALTH, json!({}), ASK)?),
                notifications: Notifications::read(&link.ask(
                    settings::NOTIFICATIONS,
                    Notifications::ask(language),
                    ASK,
                )?),
                on_demand: OnDemand::read(&link.ask(settings::ON_DEMAND, json!({}), ASK)?),
                agent: AgentAccess::read(&link.ask(settings::AGENT_ACCESS, json!({}), ASK)?),
                agent_log: AgentLogEntry::read_all(
                    &link.ask(settings::AGENT_ACCESS_LOG, json!({}), ASK)?,
                    AGENT_LOG_ROWS,
                ),
                // A core without the gateway (or one that refuses) leaves the group off, not the window unreachable.
                gateway: Gateway::read(
                    &link
                        .ask(crate::settings_gateway::STATUS, json!({}), ASK)
                        .unwrap_or(Value::Null),
                ),
            })
        });
        let this = Rc::clone(this);
        glib::spawn_future_local(async move {
            let result = task.await.unwrap_or_else(|_| Err("closed".to_owned()));
            this.asking.set(false);
            if this.closed.get() || this.epoch.get() != epoch {
                return;
            }
            match result {
                Ok(bundle) => {
                    Inner::show_unreachable(&this, false);
                    Inner::apply(&this, &bundle);
                    *this.last.borrow_mut() = Some(bundle);
                }
                Err(_) => Inner::show_unreachable(&this, true),
            }
        });
    }

    /// Without the core nothing can be changed: the controls wait, and the window says why.
    fn show_unreachable(this: &Rc<Self>, unreachable: bool) {
        this.unreachable.set(unreachable);
        for widget in &this.widgets.needs_core {
            widget.set_sensitive(!unreachable);
        }
        this.update_agent_content(this.agent_now().read);
        if unreachable {
            this.say(&this.widgets.notice, this.t("settings.unreachable"));
        } else if this.widgets.notice.text() == this.t("settings.unreachable") {
            this.say(&this.widgets.notice, "");
        }
    }

    /// Puts what the core holds on the controls. Only a change is written to a switch or a pop-up.
    fn apply(this: &Rc<Self>, bundle: &Bundle) {
        let w = &this.widgets;
        this.syncing.set(true);
        let set = |switch: &gtk::Switch, wanted: bool| {
            if switch.is_active() != wanted {
                switch.set_active(wanted);
            }
        };
        set(&w.start_after_login, bundle.basics.start_after_login);
        set(&w.auto_connect, bundle.basics.auto_connect);
        set(&w.tun, bundle.basics.tun);
        set(
            &w.auto_update_subscriptions,
            bundle.basics.auto_update_subscriptions,
        );
        set(&w.auto_recover, bundle.basics.auto_recover);
        set(&w.auto_fastest, bundle.basics.auto_fastest);
        set(&w.block_quic, bundle.basics.block_quic);
        w.gateway.apply(&bundle.gateway);
        set(&w.on_demand_enabled, bundle.on_demand.enabled());
        set(&w.notifications, bundle.notifications.any());
        set(&w.crash_reports, bundle.health.crash_reports);
        set(&w.metrics, bundle.health.metrics_enabled);
        set(&w.agent_read, bundle.agent.read);
        set(&w.agent_act, bundle.agent.act);
        let level = bundle.agent.level_index();
        if w.agent_content.selected() != level {
            w.agent_content.set_selected(level);
        }
        let choose = |popup: &gtk::DropDown, action: Action| {
            let at = Action::ALL
                .iter()
                .position(|candidate| *candidate == action)
                .unwrap_or(0) as u32;
            if popup.selected() != at {
                popup.set_selected(at);
            }
        };
        choose(&w.other_wifi, bundle.on_demand.other_wifi());
        choose(&w.other, bundle.on_demand.other());
        this.syncing.set(false);
        this.update_agent_content(bundle.agent.read);
        if this.shown_log.borrow().as_deref() != Some(bundle.agent_log.as_slice()) {
            // Rebuilt only when the log differs.
            Inner::draw_agent_log(this, &bundle.agent_log);
        }

        let language = this.language;
        w.core_status
            .set_label(&settings::core_state(language, &bundle.basics.core_label));
        w.system_proxy
            .set_label(&settings::proxy_state(language, &bundle.basics.proxy_label));
        w.integrity.set_label(&settings::integrity_state(
            language,
            &bundle.health.integrity,
        ));
        w.cold_start
            .set_label(&settings::cold_start(language, bundle.health.cold_start_ms));
        let address = bundle
            .health
            .metrics_address
            .clone()
            .or_else(|| bundle.health.metrics_error.clone());
        w.metrics_row.set_visible(address.is_some());
        w.metrics_address
            .set_label(address.as_deref().unwrap_or_default());

        let rules = bundle.on_demand.rules();
        if *this.shown_rules.borrow() != rules {
            // Rebuilt only when the rules differ, so that a pop-up the user has open is not torn down.
            Inner::draw_rules(this, &rules);
        }
    }

    /// Fills the list of the AI tools' requests, newest first: time, request and what came of it; or the line that
    /// says there are none. The button that clears the log is the last row.
    fn draw_agent_log(this: &Rc<Self>, entries: &[AgentLogEntry]) {
        let list = &this.widgets.agent_log;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let t = |id: &str| text(this.language, id);
        if entries.is_empty() {
            let empty = gtk::Label::new(Some(t("settings.agent_log.empty")));
            empty.set_xalign(0.0);
            empty.add_css_class("mesh-quiet");
            empty.set_margin_start(12);
            empty.set_margin_end(12);
            empty.set_hexpand(true);
            list.append(&plain_row(&centred(&empty), false));
        }
        for (index, entry) in entries.iter().enumerate() {
            let time = glib::DateTime::from_unix_local((entry.at_ms / 1000) as i64)
                .ok()
                .and_then(|at| at.format("%m-%d %H:%M:%S").ok())
                .map(|at| at.to_string())
                .unwrap_or_default();
            let outcome = t(settings::agent_outcome_wording(&entry.outcome));
            let when = gtk::Label::new(Some(&time));
            when.add_css_class("mesh-quiet");
            when.add_css_class("numeric");
            let call = gtk::Label::new(Some(&entry.call));
            call.set_xalign(0.0);
            call.set_hexpand(true);
            call.set_ellipsize(gtk::pango::EllipsizeMode::End);
            call.add_css_class("monospace");
            let result = gtk::Label::new(Some(outcome));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            line.set_margin_start(12);
            line.set_margin_end(12);
            let call_cell = centred(&call);
            call_cell.set_hexpand(true);
            line.append(&centred(&when));
            line.append(&call_cell);
            line.append(&centred(&result));
            let item = plain_row(&line, index > 0);
            item.update_property(&[gtk::accessible::Property::Label(&format!(
                "{time}, {}, {outcome}",
                entry.call
            ))]);
            list.append(&item);
        }
        let clear_label = t("settings.agent_log.clear");
        let clear = gtk::Button::with_label(clear_label);
        clear.set_widget_name("agent-log-clear");
        clear.add_css_class("flat");
        clear.set_halign(gtk::Align::Start);
        clear.set_valign(gtk::Align::Center);
        clear.update_property(&[gtk::accessible::Property::Label(clear_label)]);
        clear.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    Inner::send(
                        &this,
                        settings::CLEAR_AGENT_ACCESS_LOG,
                        json!({}),
                        |_, _| {},
                    );
                }
            }
        });
        let holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        holder.set_margin_start(6);
        holder.set_margin_end(6);
        holder.append(&clear);
        list.append(&plain_row(&holder, true));
        *this.shown_log.borrow_mut() = Some(entries.to_vec());
    }

    /// Fills the list of Wi-Fi rules: a row for each rule, or the line that says there are none, and the button that
    /// adds one at the end.
    fn draw_rules(this: &Rc<Self>, rules: &[Rule]) {
        let list = &this.widgets.rules;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let t = |id: &str| text(this.language, id);
        let heading = t("settings.on_demand.heading");
        if rules.is_empty() {
            let empty = gtk::Label::new(Some(t("settings.on_demand.empty")));
            empty.set_xalign(0.0);
            empty.add_css_class("mesh-quiet");
            empty.set_margin_start(12);
            empty.set_margin_end(12);
            empty.set_hexpand(true);
            list.append(&plain_row(&centred(&empty), false));
        }
        let choices: Vec<&str> = Action::ALL
            .iter()
            .map(|action| t(action.wording()))
            .collect();
        for rule in rules {
            let popup = popup(&rule.ssid, "on-demand-rule-action", &choices);
            popup.set_selected(
                Action::ALL
                    .iter()
                    .position(|action| *action == rule.action)
                    .unwrap_or(0) as u32,
            );
            popup.connect_selected_notify({
                let (weak, ssid) = (Rc::downgrade(this), rule.ssid.clone());
                move |popup| {
                    let Some(this) = weak.upgrade() else { return };
                    if this.syncing.get() {
                        return;
                    }
                    let action = Action::ALL
                        .get(popup.selected() as usize)
                        .copied()
                        .unwrap_or(Action::Connect);
                    let args = this.rules_update(Edit::Set(ssid.clone(), action));
                    Inner::send(&this, settings::ON_DEMAND, args, |_, _| {});
                }
            });
            let remove_label =
                client_strings::format(this.language, "settings.on_demand.remove", &[&rule.ssid]);
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.add_css_class("flat");
            remove.set_tooltip_text(Some(&remove_label));
            remove.update_property(&[gtk::accessible::Property::Label(&remove_label)]);
            remove.connect_clicked({
                let (weak, ssid) = (Rc::downgrade(this), rule.ssid.clone());
                move |_| {
                    let Some(this) = weak.upgrade() else { return };
                    let args = this.rules_update(Edit::Remove(ssid.clone()));
                    Inner::send(&this, settings::ON_DEMAND, args, |_, _| {});
                }
            });
            let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            controls.append(&popup);
            controls.append(&remove);
            let line = row(
                heading,
                &rule.ssid,
                &controls,
                !list.first_child().is_none(),
            );
            list.append(&line);
        }
        // The button that adds a rule.
        let add_label = t("settings.on_demand_add");
        let add = gtk::Button::with_label(add_label);
        add.set_widget_name("on-demand-add");
        add.add_css_class("flat");
        add.set_halign(gtk::Align::Start);
        add.set_valign(gtk::Align::Center);
        add.update_property(&[gtk::accessible::Property::Label(add_label)]);
        add.connect_clicked({
            let weak = Rc::downgrade(this);
            move |button| {
                if let Some(this) = weak.upgrade() {
                    Inner::ask_for_rule(&this, button);
                }
            }
        });
        let holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        holder.set_margin_start(6);
        holder.set_margin_end(6);
        holder.append(&add);
        list.append(&plain_row(&holder, !rules.is_empty()));
        *this.shown_rules.borrow_mut() = rules.to_vec();
    }

    /// The question that takes a Wi-Fi name and what to do on it.
    fn ask_for_rule(this: &Rc<Self>, over: &gtk::Button) {
        let t = |id: &str| text(this.language, id);
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(t("settings.on_demand.name")));
        entry.set_activates_default(true);
        entry.update_property(&[gtk::accessible::Property::Label(t(
            "settings.on_demand.name",
        ))]);
        let choices: Vec<&str> = Action::ALL
            .iter()
            .map(|action| t(action.wording()))
            .collect();
        let action = gtk::DropDown::from_strings(&choices);
        crate::overview_page::name_dropdown(&action, t("settings.on_demand"), None);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
        form.append(&entry);
        form.append(&action);
        let dialog = adw::AlertDialog::new(Some(t("settings.on_demand_add")), None);
        dialog.set_extra_child(Some(&form));
        dialog.add_response("cancel", t("action.cancel"));
        dialog.add_response("add", t("settings.on_demand_add"));
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("add"));
        dialog.set_close_response("cancel");
        dialog.connect_response(None, {
            let weak = Rc::downgrade(this);
            move |_, response| {
                let Some(this) = weak.upgrade() else { return };
                let ssid = entry.text().to_string();
                if response != "add" || !settings::ssid_valid(&ssid) {
                    return;
                }
                let action = Action::ALL
                    .get(action.selected() as usize)
                    .copied()
                    .unwrap_or(Action::Connect);
                let args = this.rules_update(Edit::Add(ssid, action));
                Inner::send(&this, settings::ON_DEMAND, args, |_, _| {});
            }
        });
        dialog.present(Some(over));
    }
}

/// Opens the settings window over the main window, or brings the one that is open to the front. One window at a
/// time; it is made again when it was closed, with the tab asked for.
pub struct Opener {
    parent: adw::ApplicationWindow,
    language: Language,
    link: Arc<CoreLink>,
    appearance: Appearance,
    current: Rc<RefCell<Option<Rc<SettingsWindow>>>>,
    version: RefCell<Option<String>>,
    mode: RefCell<Option<ModeBinding>>,
}

impl Opener {
    pub fn new(
        parent: &adw::ApplicationWindow,
        language: Language,
        appearance: Appearance,
        link: Arc<CoreLink>,
    ) -> Self {
        Self {
            parent: parent.clone(),
            language,
            link,
            appearance,
            current: Rc::new(RefCell::new(None)),
            version: RefCell::new(None),
            mode: RefCell::new(None),
        }
    }

    /// Gives the windows this opens the mode in use and what to do when it is changed.
    pub fn set_mode(&self, mode: Rc<Cell<AppMode>>, moved: Rc<dyn Fn(AppMode)>) {
        *self.mode.borrow_mut() = Some((mode, moved));
    }

    /// Opens the window on `tab` and returns it.
    pub fn open(&self, tab: Option<&str>) -> adw::ApplicationWindow {
        if let Some(open) = self.current.borrow().as_ref() {
            open.present();
            return open.window().clone();
        }
        let appearance = match adw::StyleManager::default().color_scheme() {
            adw::ColorScheme::ForceLight => Appearance::Light,
            adw::ColorScheme::ForceDark => Appearance::Dark,
            _ => self.appearance,
        };
        let window = Rc::new(SettingsWindow::new(
            &self.parent,
            self.language,
            appearance,
            Arc::clone(&self.link),
            tab,
        ));
        window.set_core(self.version.borrow().as_deref());
        if let Some((mode, moved)) = self.mode.borrow().as_ref() {
            window.set_mode(Rc::clone(mode), Rc::clone(moved));
        }
        window.window().connect_destroy({
            let current = Rc::clone(&self.current);
            move |_| {
                // Dropped on idle: the window that is destroyed may be the one this call came from.
                let current = Rc::clone(&current);
                glib::idle_add_local_once(move || {
                    current.borrow_mut().take();
                });
            }
        });
        let shown = window.window().clone();
        *self.current.borrow_mut() = Some(Rc::clone(&window));
        window.present();
        shown
    }

    /// Tells the open window which core it is connected to.
    pub fn set_core(&self, version: Option<&str>) {
        let version = version.map(str::to_owned);
        if *self.version.borrow() == version {
            return;
        }
        if let Some(open) = self.current.borrow().as_ref() {
            open.set_core(version.as_deref());
        }
        *self.version.borrow_mut() = version;
    }

    /// Closes the window that is open, if any.
    pub fn close(&self) {
        let open = self
            .current
            .borrow()
            .as_ref()
            .map(|open| open.window().clone());
        if let Some(window) = open {
            window.destroy();
        }
    }
}
