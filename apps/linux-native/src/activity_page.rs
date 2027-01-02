//! The activity page: the state of the session, the packet capture (switch, clear, export, saved sessions), the traffic
//! statistics, the path latency ([`crate::path_latency_page`]) and the app log. What the engine answers is read in
//! [`crate::capture`]; this asks the daemon while the page is shown and draws the answers. The page asks for itself:
//! it owns a timer that runs only while it is mapped, so a page that is not shown costs the daemon nothing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use client_window::CoreLink;
use gtk::{gio, glib};
use serde_json::{json, Value};

use crate::capture::{self, LogLine, Session, Status};
use crate::overview::size;
use crate::overview_page::{control_row, control_row_named, KeyValue};
use crate::path_latency_page::{PathLatencySection, Waiter};
use crate::Language;

/// How long the core gets to answer a question that only reads its state.
pub(crate) const ASK_PATIENCE: Duration = Duration::from_secs(10);
/// How long an export, a save or a configuration check may take.
pub(crate) const SLOW_PATIENCE: Duration = Duration::from_secs(120);
/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 720;
/// How often the page asks again while it is shown, in seconds.
const TICK_SECONDS: u32 = 1;
/// The slower things (sessions, statistics, log) are asked for at every this many ticks.
const SLOW_TICKS: u32 = 3;
/// The most log lines drawn.
const LOG_LINES: usize = 300;
/// The most hosts the statistics list.
const HOSTS: usize = 8;

/// Asks the daemon on a thread of its own and waits for the answer without blocking the interface.
pub(crate) async fn ask(
    link: &Arc<CoreLink>,
    command: &str,
    args: Value,
    patience: Duration,
) -> Result<Value, String> {
    let link = Arc::clone(link);
    let command = command.to_owned();
    gio::spawn_blocking(move || link.ask(&command, args, patience))
        .await
        .unwrap_or_else(|_| Err("the question was stopped".to_owned()))
}

/// Runs `job` on a thread of its own and hands its answer to `done` on the interface's thread; `lost` is the error
/// when the job did not finish. Not generic, so every caller shares one copy of the thread and future code.
pub(crate) fn in_background(
    job: Box<dyn FnOnce() -> Result<Value, String> + Send>,
    lost: &'static str,
    done: Box<dyn FnOnce(Result<Value, String>)>,
) {
    let task = gio::spawn_blocking(job);
    glib::spawn_future_local(async move {
        done(task.await.unwrap_or_else(|_| Err(lost.to_owned())));
    });
}

/// [`in_background`] for one command of the daemon.
pub(crate) fn ask_then(
    link: &Arc<CoreLink>,
    command: &'static str,
    args: Value,
    patience: Duration,
    lost: &'static str,
    done: Box<dyn FnOnce(Result<Value, String>)>,
) {
    let link = Arc::clone(link);
    let job = Box::new(move || link.ask(command, args, patience));
    in_background(job, lost, done);
}

/// The offset of the local time zone from UTC, in seconds.
pub(crate) fn local_offset() -> i64 {
    glib::DateTime::now_local()
        .map(|now| now.utc_offset().as_microseconds() / 1_000_000)
        .unwrap_or(0)
}

/// A heading above a group. A heading over a list or a control of the same name is presentation, so that the name
/// is the control's alone.
pub(crate) fn heading(title: &str, named: bool) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.add_css_class("heading");
    if !named {
        label.set_accessible_role(gtk::AccessibleRole::Presentation);
    }
    label
}

/// A line of small print.
pub(crate) fn caption() -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("caption");
    label.add_css_class("mesh-quiet");
    label
}

/// A boxed list that holds rows, named for a screen reader.
pub(crate) fn boxed_list(name: &str) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.set_valign(gtk::Align::Start);
    list.update_property(&[gtk::accessible::Property::Label(name)]);
    list
}

/// A row that holds one line of text, for the lists of this page and of the requests page.
pub(crate) fn text_row(line: &str, monospace: bool, name: Option<&str>) -> gtk::ListBoxRow {
    let label = gtk::Label::new(Some(line));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_selectable(false);
    if monospace {
        label.add_css_class("monospace");
        label.add_css_class("caption");
    }
    // The glyphs of the text are centred in the row, as the rows of the other pages are (see [`crate::optical`]).
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_valign(gtk::Align::Fill);
    content.set_vexpand(true);
    content.set_margin_top(8);
    content.set_margin_bottom(8);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let centred = crate::optical::OpticalBox::new(&label, &label);
    centred.set_valign(gtk::Align::Fill);
    centred.set_vexpand(true);
    content.append(&centred);
    let row = gtk::ListBoxRow::new();
    // The row has no padding or border of the toolkit's (see `anx-textrow` in the style).
    row.add_css_class("anx-textrow");
    row.set_activatable(false);
    row.set_selectable(false);
    row.set_height_request(40);
    row.set_child(Some(&content));
    row.update_property(&[gtk::accessible::Property::Label(name.unwrap_or(line))]);
    row
}

/// A row of controls that scrolls sideways in a window narrower than it is, rather than widening the page.
fn scrolling(row: &gtk::Box) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    scroller.set_child(Some(row));
    scroller
}

/// The tone class of a row's status: libadwaita's own colours, which follow the scheme.
pub(crate) fn tone_class(tone: &str) -> Option<&'static str> {
    match tone {
        "success" => Some("success"),
        "warning" => Some("warning"),
        "danger" => Some("error"),
        _ => None,
    }
}

struct Inner {
    language: Language,
    link: Arc<CoreLink>,
    // The session
    state: KeyValue,
    last_error: KeyValue,
    subscription: KeyValue,
    config_button: gtk::Button,
    config_text: gtk::Label,
    diagnostics: gtk::Button,
    diagnostics_text: gtk::Label,
    // The capture
    switch: gtk::Switch,
    syncing: Cell<bool>,
    toggling: Cell<u32>,
    /// What capture keeps of each connection, and the choices as the daemon lists them.
    limit: adw::ComboRow,
    limits: RefCell<Vec<u64>>,
    capture_text: gtk::Label,
    clear: gtk::Button,
    export: gtk::MenuButton,
    export_popover: gtk::Popover,
    save: gtk::Button,
    notice: gtk::Label,
    sessions: gtk::ListBox,
    sessions_shown: RefCell<Vec<String>>,
    // The statistics
    period: Cell<bool>,
    today: gtk::ToggleButton,
    week: gtk::ToggleButton,
    download: KeyValue,
    upload: KeyValue,
    bars: gtk::Box,
    traffic_empty: gtk::Label,
    hosts: gtk::ListBox,
    hosts_title: gtk::Label,
    // The path latency section asks for itself; it is told whether the client is connected.
    latency: PathLatencySection,
    // The log
    entries: RefCell<Value>,
    level: adw::ComboRow,
    module: adw::ComboRow,
    module_names: RefCell<Vec<String>>,
    syncing_filters: Cell<bool>,
    search: gtk::SearchEntry,
    log: gtk::ListBox,
    log_text: RefCell<Option<String>>,
    copy_text: RefCell<String>,
    copy: gtk::Button,
    clear_log: gtk::Button,
    // Which questions are out, and the count of ticks
    refreshing: Cell<bool>,
    /// The slower questions (sessions, statistics, log) are being asked: they have their own flag so that a slow
    /// answer never holds back the state and the capture switch.
    refreshing_slow: Cell<bool>,
    ticks: Cell<u32>,
    checking: Cell<bool>,
    capture: Cell<Status>,
}

pub struct ActivityPage {
    root: gtk::ScrolledWindow,
    path_waiter: Waiter,
}

const LEVELS: [(&str, &str); 3] = [
    ("all", "activity.log_level.all"),
    ("warn", "activity.log_level.warn"),
    ("error", "activity.log_level.error"),
];

impl ActivityPage {
    pub fn new(language: Language, link: Arc<CoreLink>) -> Self {
        let text = |id: &str| client_strings::text(language, id);

        // ---- the session
        let state = KeyValue::new(text("activity.session.state"), false);
        let last_error = KeyValue::new(text("activity.last_error"), true);
        let subscription = KeyValue::new(text("activity.subscription"), true);
        for value in [&last_error.value, &subscription.value] {
            // A value stays on its line: what does not fit is cut at the end, and the tooltip has all of it.
            value.set_wrap(false);
            value.set_ellipsize(gtk::pango::EllipsizeMode::End);
            value.set_max_width_chars(40);
            value.set_selectable(true);
        }
        let config_button = gtk::Button::with_label(text("activity.config_check.run"));
        let config_row = control_row(text("activity.config_check"), &config_button, true);
        let session_group = adw::PreferencesGroup::new();
        session_group.set_title(text("activity.session"));
        session_group.add(&state.root);
        session_group.add(&last_error.root);
        session_group.add(&subscription.root);
        session_group.add(&config_row);
        let config_text = caption();
        let diagnostics = gtk::Button::with_label(text("activity.diagnostics"));
        diagnostics.set_halign(gtk::Align::Start);
        let diagnostics_text = caption();
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 8);
        tools.append(&config_text);
        tools.append(&diagnostics);
        tools.append(&diagnostics_text);
        let session = gtk::Box::new(gtk::Orientation::Vertical, 8);
        session.append(&session_group);
        session.append(&tools);

        // ---- the capture
        let switch = gtk::Switch::new();
        switch.update_property(&[gtk::accessible::Property::Label(text("activity.capture"))]);
        let capture_row =
            control_row_named(text("activity.capture"), switch.upcast_ref(), false, false);
        capture_row.set_activatable(true);
        capture_row.connect_activate({
            let switch = switch.clone();
            move |_| switch.set_active(!switch.is_active())
        });
        let capture_group = gtk::ListBox::new();
        capture_group.set_selection_mode(gtk::SelectionMode::None);
        capture_group.add_css_class("boxed-list");
        capture_group.append(&capture_row);
        let limit = adw::ComboRow::new();
        limit.set_title(text("activity.capture.limit"));
        limit.set_model(Some(&gtk::StringList::new(&[capture::limit_label(
            capture::LIMITS[0],
        )
        .as_str()])));
        limit.add_css_class("mesh-combo");
        limit.set_sensitive(false);
        capture_group.append(&limit);
        let capture_text = caption();
        let clear = gtk::Button::with_label(text("activity.capture_clear"));
        let export_popover = gtk::Popover::new();
        let export = gtk::MenuButton::new();
        export.set_label(text("activity.export"));
        export.set_popover(Some(&export_popover));
        let save = gtk::Button::with_label(text("activity.session_save"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.append(&clear);
        buttons.append(&export);
        buttons.append(&save);
        let notice = caption();
        notice.set_selectable(true);
        let capture = gtk::Box::new(gtk::Orientation::Vertical, 8);
        capture.append(&heading(text("activity.capture_section"), true));
        capture.append(&capture_group);
        capture.append(&capture_text);
        capture.append(&scrolling(&buttons));
        capture.append(&notice);

        // ---- saved sessions
        let sessions = boxed_list(text("activity.sessions"));
        sessions.append(&text_row(text("activity.sessions.empty"), false, None));
        let saved = gtk::Box::new(gtk::Orientation::Vertical, 8);
        saved.append(&heading(text("activity.sessions"), false));
        saved.append(&sessions);

        // ---- the statistics
        let today = gtk::ToggleButton::with_label(text("activity.traffic.today"));
        today.set_active(true);
        let week = gtk::ToggleButton::with_label(text("activity.traffic.week"));
        week.set_group(Some(&today));
        let period = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        period.add_css_class("linked");
        period.set_halign(gtk::Align::Start);
        period.update_property(&[gtk::accessible::Property::Label(text(
            "activity.traffic.period",
        ))]);
        period.append(&today);
        period.append(&week);
        let download = KeyValue::new(text("activity.traffic.download"), false);
        let upload = KeyValue::new(text("activity.traffic.upload"), true);
        let totals = adw::PreferencesGroup::new();
        totals.add(&download.root);
        totals.add(&upload.root);
        let bars = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        bars.set_homogeneous(true);
        bars.set_height_request(112);
        bars.update_property(&[gtk::accessible::Property::Label(text(
            "activity.traffic.chart",
        ))]);
        let traffic_empty = caption();
        traffic_empty.set_label(text("activity.traffic.empty"));
        let hosts_title = heading(text("activity.traffic.hosts"), true);
        hosts_title.add_css_class("caption-heading");
        let hosts = gtk::ListBox::new();
        hosts.set_selection_mode(gtk::SelectionMode::None);
        hosts.add_css_class("boxed-list");
        hosts.set_valign(gtk::Align::Start);
        let traffic = gtk::Box::new(gtk::Orientation::Vertical, 8);
        // A plain box is generic and has no name on the accessibility bus; a group carries the section's name.
        traffic.set_accessible_role(gtk::AccessibleRole::Group);
        traffic.update_property(&[gtk::accessible::Property::Label(text(
            "activity.traffic_stats",
        ))]);
        traffic.append(&heading(text("activity.traffic_stats"), false));
        traffic.append(&period);
        traffic.append(&totals);
        traffic.append(&bars);
        traffic.append(&traffic_empty);
        traffic.append(&hosts_title);
        traffic.append(&hosts);

        // ---- the path latency
        let latency = PathLatencySection::new(language, Arc::clone(&link));

        // ---- the log
        let level_names: Vec<&str> = LEVELS.iter().map(|(_, id)| text(id)).collect();
        // The two choices are rows of one rounded group: a combo row centres its choice in the row as the other rows do.
        let level = adw::ComboRow::new();
        level.set_title(text("activity.log_level"));
        level.set_model(Some(&gtk::StringList::new(&level_names)));
        level.add_css_class("mesh-combo");
        let module = adw::ComboRow::new();
        module.set_title(text("activity.log_module"));
        module.set_model(Some(&gtk::StringList::new(&[text(
            "activity.log_module.all",
        )])));
        module.add_css_class("mesh-combo");
        let search = gtk::SearchEntry::new();
        search.set_hexpand(true);
        search.set_placeholder_text(Some(text("activity.log_search")));
        search.update_property(&[gtk::accessible::Property::Label(text(
            "activity.log_search",
        ))]);
        let copy = gtk::Button::with_label(text("activity.logs_copy"));
        let clear_log = gtk::Button::with_label(text("activity.logs_clear"));
        // The search has a line of its own and the two choices are a group under it: all in one line were wider than
        // a narrow window, and the widest page sets the minimum width of the page stack.
        search.set_width_chars(1);
        let choices = adw::PreferencesGroup::new();
        choices.add(&level);
        choices.add(&module);
        let filters = gtk::Box::new(gtk::Orientation::Vertical, 8);
        filters.append(&search);
        filters.append(&choices);
        let log_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        log_buttons.append(&copy);
        log_buttons.append(&clear_log);
        let log = boxed_list(text("activity.logs"));
        log.append(&text_row(text("activity.logs.empty"), false, None));
        let log_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
        log_box.append(&heading(text("activity.logs"), false));
        log_box.append(&filters);
        log_box.append(&scrolling(&log_buttons));
        log_box.append(&log);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 24);
        column.set_margin_top(12);
        column.set_margin_bottom(24);
        column.set_margin_start(16);
        column.set_margin_end(16);
        column.append(&session);
        column.append(&capture);
        column.append(&saved);
        column.append(&traffic);
        column.append(latency.widget());
        column.append(&log_box);
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(COLUMN);
        clamp.set_child(Some(&column));
        let root = gtk::ScrolledWindow::new();
        // A page whose content is wider than the window scrolls sideways, and does not set the width of the page stack.
        root.set_hscrollbar_policy(gtk::PolicyType::Automatic);
        root.set_child(Some(&clamp));

        let path_waiter = latency.waiter();
        let inner = Rc::new(Inner {
            language,
            link,
            state,
            last_error,
            subscription,
            config_button,
            config_text,
            diagnostics,
            diagnostics_text,
            switch,
            syncing: Cell::new(false),
            toggling: Cell::new(0),
            limit,
            limits: RefCell::new(Vec::new()),
            capture_text,
            clear,
            export,
            export_popover,
            save,
            notice,
            sessions,
            sessions_shown: RefCell::new(Vec::new()),
            period: Cell::new(false),
            today,
            week,
            download,
            upload,
            bars,
            traffic_empty,
            hosts,
            hosts_title,
            latency,
            entries: RefCell::new(Value::Null),
            level,
            module,
            module_names: RefCell::new(Vec::new()),
            syncing_filters: Cell::new(false),
            search,
            log,
            log_text: RefCell::new(None),
            copy_text: RefCell::new(String::new()),
            copy,
            clear_log,
            refreshing: Cell::new(false),
            refreshing_slow: Cell::new(false),
            ticks: Cell::new(0),
            checking: Cell::new(false),
            capture: Cell::new(Status::default()),
        });
        inner.idle();
        inner.connect();
        // The page asks while it is shown, and not otherwise.
        let weak = Rc::downgrade(&inner);
        root.connect_map({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.ticks.set(0);
                    inner.refresh();
                }
            }
        });
        // The timer owns the page's state: every signal handler holds it weakly, and `Self` keeps only the
        // widget, so without this strong reference the state is dropped when `new` returns and the page stays
        // idle forever. The timer stops, and lets the state go, once the page's widget is gone.
        glib::timeout_add_seconds_local(TICK_SECONDS, {
            let root = root.downgrade();
            let inner = Rc::clone(&inner);
            move || {
                let Some(root) = root.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if root.is_mapped() {
                    inner.refresh();
                }
                glib::ControlFlow::Continue
            }
        });
        Self { root, path_waiter }
    }

    /// Clears `waiting` once the path latency section shows the hops (`--show path-latency`).
    pub fn wait_for_path(&self, waiting: Arc<AtomicBool>) {
        *self.path_waiter.borrow_mut() = Some(waiting);
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.root
    }
}

impl Inner {
    fn text(&self, id: &str) -> &'static str {
        client_strings::text(self.language, id)
    }

    fn format(&self, id: &str, values: &[&str]) -> String {
        client_strings::format(self.language, id, values)
    }

    /// What the page says before the daemon has answered.
    fn idle(&self) {
        self.latency.set_connected(false);
        self.state.value.set_label("—");
        self.last_error
            .value
            .set_label(self.text("activity.last_error.none"));
        self.subscription
            .value
            .set_label(self.text("activity.subscription.never"));
        self.config_text
            .set_label(self.text("activity.config_check.idle"));
        self.capture_text
            .set_label(self.text("activity.capture.off"));
        for button in [&self.clear, &self.save, &self.copy, &self.clear_log] {
            button.set_sensitive(false);
        }
        self.export.set_sensitive(false);
        self.config_button.set_sensitive(false);
        self.diagnostics.set_sensitive(false);
        self.switch.set_sensitive(false);
        self.download.value.set_label(&size(0));
        self.upload.value.set_label(&size(0));
        self.hosts.set_visible(false);
        self.hosts_title.set_visible(false);
    }

    fn say(&self, line: &str) {
        self.notice.set_label(line);
    }

    /// Puts the saved limit and the choices on the row; only a change is written.
    fn draw_limit(&self, answer: &Value) {
        let (bytes, options) = capture::read_limit(answer);
        self.syncing.set(true);
        if *self.limits.borrow() != options {
            let labels: Vec<String> = options.iter().copied().map(capture::limit_label).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            self.limit.set_model(Some(&gtk::StringList::new(&labels)));
            self.limits.replace(options);
        }
        let chosen = self.limits.borrow().iter().position(|&each| each == bytes);
        if let Some(index) = chosen.and_then(|index| u32::try_from(index).ok()) {
            if self.limit.selected() != index {
                self.limit.set_selected(index);
            }
        }
        self.syncing.set(false);
        self.limit.set_sensitive(true);
    }

    fn set_limit(self: &Rc<Self>, bytes: u64) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            match ask(
                &inner.link,
                capture::SET_LIMIT,
                json!({ "bytes": bytes }),
                SLOW_PATIENCE,
            )
            .await
            {
                Ok(answer) => inner.draw_limit(&answer),
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }

    /// Connects the controls to what they do.
    fn connect(self: &Rc<Self>) {
        self.limit.connect_selected_notify({
            let inner = Rc::downgrade(self);
            move |row| {
                if let Some(inner) = inner.upgrade() {
                    let bytes = inner.limits.borrow().get(row.selected() as usize).copied();
                    if let Some(bytes) = bytes.filter(|_| !inner.syncing.get()) {
                        inner.set_limit(bytes);
                    }
                }
            }
        });
        self.switch.connect_active_notify({
            let inner = Rc::downgrade(self);
            move |switch| {
                if let Some(inner) = inner.upgrade() {
                    if !inner.syncing.get() {
                        inner.set_capture(switch.is_active());
                    }
                }
            }
        });
        self.config_button.connect_clicked({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.check_config();
                }
            }
        });
        self.diagnostics.connect_clicked({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.diagnose();
                }
            }
        });
        self.clear.connect_clicked({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.clear_capture();
                }
            }
        });
        self.save.connect_clicked({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.save_session();
                }
            }
        });
        let formats = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for (format, id) in [
            ("pcapng", "activity.export.pcapng"),
            ("har", "activity.export.har"),
            ("zip", "activity.export.zip"),
        ] {
            let item = gtk::Button::with_label(self.text(id));
            item.add_css_class("flat");
            item.connect_clicked({
                let inner = Rc::downgrade(self);
                move |_| {
                    if let Some(inner) = inner.upgrade() {
                        inner.export_popover.popdown();
                        inner.export_capture(format);
                    }
                }
            });
            formats.append(&item);
        }
        self.export_popover.set_child(Some(&formats));
        for (button, week) in [(&self.today, false), (&self.week, true)] {
            button.connect_toggled({
                let inner = Rc::downgrade(self);
                move |button| {
                    if let Some(inner) = inner.upgrade() {
                        if button.is_active() && inner.period.get() != week {
                            inner.period.set(week);
                            inner.show_traffic();
                        }
                    }
                }
            });
        }
        self.level.connect_selected_notify({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    if !inner.syncing_filters.get() {
                        inner.draw_log();
                    }
                }
            }
        });
        self.module.connect_selected_notify({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    if !inner.syncing_filters.get() {
                        inner.draw_log();
                    }
                }
            }
        });
        self.search.connect_search_changed({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.draw_log();
                }
            }
        });
        self.copy.connect_clicked({
            let inner = Rc::downgrade(self);
            move |button| {
                if let Some(inner) = inner.upgrade() {
                    button.clipboard().set_text(&inner.copy_text.borrow());
                }
            }
        });
        self.clear_log.connect_clicked({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.clear_log();
                }
            }
        });
    }

    // ---- the polling

    fn refresh(self: &Rc<Self>) {
        if self.refreshing.replace(true) {
            return;
        }
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let snapshot = ask(&inner.link, "runtime_snapshot", json!({}), ASK_PATIENCE).await;
            match snapshot {
                Ok(snapshot) => inner.draw_session(&snapshot),
                Err(_) => inner.idle(),
            }
            let control = ask(
                &inner.link,
                capture::CONTROL,
                capture::request("capture", &[]),
                ASK_PATIENCE,
            )
            .await;
            match control {
                Ok(answer) => {
                    if inner.toggling.get() == 0 {
                        inner.draw_capture(Status::read(&answer));
                    }
                }
                // Capture belongs to the running engine: with none, the daemon refuses and the switch waits for a
                // connection.
                Err(_) => inner.capture_unavailable(),
            }
            if let Ok(answer) = ask(&inner.link, capture::LIMIT, json!({}), ASK_PATIENCE).await {
                inner.draw_limit(&answer);
            }
            let tick = inner.ticks.get();
            inner.ticks.set(tick.wrapping_add(1));
            inner.refreshing.set(false);
            // Each of these can take as long as the patience (the daemon reads the session key, the statistics, the
            // log); the state and the capture switch must not wait for them, so they run on their own.
            if tick.is_multiple_of(SLOW_TICKS) && !inner.refreshing_slow.replace(true) {
                inner.list_sessions().await;
                inner.traffic().await;
                inner.logs().await;
                inner.refreshing_slow.set(false);
            }
        });
    }

    fn draw_session(&self, snapshot: &Value) {
        let word = |name: &str| {
            snapshot
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        self.latency
            .set_connected(word("connection") == "Connected");
        self.state.value.set_label(match word("connection") {
            "Connected" => self.text("overview.state.connected"),
            "Core error" => self.text("overview.state.core_error"),
            "Connection failed" => self.text("overview.state.failed"),
            _ => self.text("overview.state.disconnected"),
        });
        let mut error = word("lastError");
        if error.is_empty() {
            error = word("configurationError");
        }
        self.last_error.value.set_label(if error.is_empty() {
            self.text("activity.last_error.none")
        } else {
            error
        });
        self.last_error
            .value
            .set_tooltip_text(Some(self.last_error.value.label().as_str()));
        let failure = word("subscriptionError");
        let updated = word("subscriptionLastUpdated");
        let line = if !failure.is_empty() {
            self.format("activity.subscription.error", &[failure])
        } else if !updated.is_empty() {
            // The core writes the time in UTC; the page shows it on the local clock.
            let local = crate::capture::local_from_core(updated, local_offset());
            self.format(
                "subscriptions.updated",
                &[local.as_deref().unwrap_or(updated)],
            )
        } else {
            self.text("activity.subscription.never").to_owned()
        };
        self.subscription.value.set_label(&line);
        self.subscription.value.set_tooltip_text(Some(&line));
        self.config_button.set_sensitive(!self.checking.get());
        self.diagnostics.set_sensitive(true);
    }

    fn capture_unavailable(&self) {
        if self.toggling.get() != 0 {
            return;
        }
        self.switch.set_sensitive(false);
        self.capture_text
            .set_label(self.text("activity.capture.idle"));
        for button in [&self.clear, &self.save] {
            button.set_sensitive(false);
        }
        self.export.set_sensitive(false);
    }

    fn draw_capture(&self, status: Status) {
        self.capture.set(status);
        self.syncing.set(true);
        // Only a change is written: GtkSwitch::set_active ends a toggle animation even when the value is the same,
        // and a click toggles the switch at the end of that animation.
        if self.switch.is_active() != status.enabled {
            self.switch.set_active(status.enabled);
        }
        self.syncing.set(false);
        self.switch.set_sensitive(true);
        self.capture_text.set_label(&if status.enabled {
            self.format(
                "activity.capture.state",
                &[
                    &size(status.used),
                    &size(status.budget),
                    &status.connections.to_string(),
                ],
            )
        } else {
            self.text("activity.capture.off").to_owned()
        });
        let kept = status.connections > 0 || status.used > 0;
        self.clear.set_sensitive(kept);
        self.export.set_sensitive(status.connections > 0);
        self.save.set_sensitive(status.connections > 0);
    }

    // ---- what the user does

    fn set_capture(self: &Rc<Self>, enabled: bool) {
        self.toggling.set(self.toggling.get() + 1);
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let answer = ask(
                &inner.link,
                capture::CONTROL,
                capture::request("set_capture", &[("enabled", json!(enabled))]),
                SLOW_PATIENCE,
            )
            .await;
            inner.toggling.set(inner.toggling.get().saturating_sub(1));
            match answer {
                Ok(answer) => inner.draw_capture(Status::read(&answer)),
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }

    fn clear_capture(self: &Rc<Self>) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            match ask(
                &inner.link,
                capture::CONTROL,
                capture::request("clear_capture", &[]),
                ASK_PATIENCE,
            )
            .await
            {
                Ok(answer) => inner.draw_capture(Status::read(&answer)),
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }

    fn check_config(self: &Rc<Self>) {
        if self.checking.replace(true) {
            return;
        }
        self.config_button.set_sensitive(false);
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let line = match ask(
                &inner.link,
                "validate_configuration",
                json!({}),
                SLOW_PATIENCE,
            )
            .await
            {
                Ok(answer) => {
                    let count = |name: &str| {
                        answer
                            .get("params")
                            .and_then(|params| params.get(name))
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            .to_string()
                    };
                    inner.format(
                        "activity.config_check.ok",
                        &[&count("supported"), &count("total")],
                    )
                }
                Err(error) => inner.format("activity.config_check.failed", &[&error]),
            };
            inner.config_text.set_label(&line);
            inner.checking.set(false);
            inner.config_button.set_sensitive(true);
        });
    }

    fn diagnose(self: &Rc<Self>) {
        self.diagnostics.set_sensitive(false);
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let line = match ask(&inner.link, "create_diagnostics", json!({}), SLOW_PATIENCE).await
            {
                Ok(answer) => {
                    let place = ["location", "message"]
                        .iter()
                        .find_map(|name| answer.get(*name).and_then(Value::as_str))
                        .unwrap_or_default()
                        .to_owned();
                    inner.format("activity.diagnostics.saved", &[&place])
                }
                Err(error) => inner.format("activity.diagnostics.failed", &[&error]),
            };
            inner.diagnostics_text.set_label(&line);
            inner.diagnostics.set_sensitive(true);
        });
    }

    fn export_capture(self: &Rc<Self>, format: &'static str) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let line = match ask(
                &inner.link,
                "export_capture",
                json!({ "format": format }),
                SLOW_PATIENCE,
            )
            .await
            {
                Ok(answer) => {
                    let place = answer
                        .get("location")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    inner.format("activity.export.saved", &[place])
                }
                Err(error) => inner.format("activity.export.failed", &[&error]),
            };
            inner.say(&line);
        });
    }

    // ---- saved sessions

    async fn list_sessions(self: &Rc<Self>) {
        let Ok(answer) = ask(
            &self.link,
            "capture_session",
            capture::session_action("list", None),
            ASK_PATIENCE,
        )
        .await
        else {
            return;
        };
        let mut list = capture::read_sessions(&answer);
        list.sort_by_key(|session| std::cmp::Reverse(session.saved_ms));
        let ids: Vec<String> = list.iter().map(|session| session.id.clone()).collect();
        if *self.sessions_shown.borrow() == ids && !ids.is_empty() {
            return;
        }
        *self.sessions_shown.borrow_mut() = ids;
        self.sessions.remove_all();
        if list.is_empty() {
            self.sessions
                .append(&text_row(self.text("activity.sessions.empty"), false, None));
            return;
        }
        let offset = local_offset();
        for session in &list {
            self.sessions.append(&self.session_row(session, offset));
        }
    }

    fn session_row(self: &Rc<Self>, session: &Session, offset: i64) -> adw::ActionRow {
        let title = session.name.clone().unwrap_or_else(|| {
            self.format(
                "activity.session.unnamed",
                &[&capture::stamp(session.saved_ms, offset)],
            )
        });
        let row = adw::ActionRow::new();
        row.set_use_markup(false);
        row.set_title(&title);
        row.set_subtitle(&if session.unreadable {
            self.text("activity.sessions.unreadable").to_owned()
        } else {
            self.format(
                "activity.sessions.item",
                &[
                    &session.requests.unwrap_or(0).to_string(),
                    &size(session.size),
                ],
            )
        });
        let id = session.id.clone();
        let open = gtk::Button::with_label(self.text("activity.session.load"));
        open.set_valign(gtk::Align::Center);
        open.set_sensitive(!session.unreadable);
        let label = format!("{}: {title}", self.text("activity.session.load"));
        open.update_property(&[gtk::accessible::Property::Label(&label)]);
        open.connect_clicked({
            let inner = Rc::downgrade(self);
            let id = id.clone();
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.load_session(&id);
                }
            }
        });
        let delete = gtk::Button::with_label(self.text("activity.session.delete"));
        delete.set_valign(gtk::Align::Center);
        let label = format!("{}: {title}", self.text("activity.session.delete"));
        delete.update_property(&[gtk::accessible::Property::Label(&label)]);
        delete.connect_clicked({
            let inner = Rc::downgrade(self);
            move |button| {
                if let Some(inner) = inner.upgrade() {
                    inner.confirm_delete(button, &id, &title);
                }
            }
        });
        row.add_suffix(&open);
        row.add_suffix(&delete);
        row
    }

    fn save_session(self: &Rc<Self>) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            match ask(
                &inner.link,
                "capture_session",
                capture::session_action("save", None),
                SLOW_PATIENCE,
            )
            .await
            {
                Ok(_) => {
                    inner.say(inner.text("activity.session_save.saved"));
                    inner.sessions_shown.borrow_mut().clear();
                    inner.list_sessions().await;
                }
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }

    fn load_session(self: &Rc<Self>, id: &str) {
        let inner = Rc::clone(self);
        let id = id.to_owned();
        glib::spawn_future_local(async move {
            match ask(
                &inner.link,
                "capture_session",
                capture::session_action("load", Some(&id)),
                SLOW_PATIENCE,
            )
            .await
            {
                Ok(_) => inner.say(inner.text("activity.session.loaded")),
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }

    fn confirm_delete(self: &Rc<Self>, parent: &gtk::Button, id: &str, title: &str) {
        let body = self.format("activity.session.delete.confirm", &[title]);
        let dialog = adw::AlertDialog::new(None, Some(body.as_str()));
        dialog.add_response("cancel", self.text("action.cancel"));
        dialog.add_response("delete", self.text("activity.session.delete"));
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let inner = Rc::clone(self);
        let id = id.to_owned();
        dialog.connect_response(None, move |_, response| {
            if response != "delete" {
                return;
            }
            let inner = Rc::clone(&inner);
            let id = id.clone();
            glib::spawn_future_local(async move {
                match ask(
                    &inner.link,
                    "capture_session",
                    capture::session_action("delete", Some(&id)),
                    ASK_PATIENCE,
                )
                .await
                {
                    Ok(_) => {
                        inner.sessions_shown.borrow_mut().clear();
                        inner.list_sessions().await;
                    }
                    Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
                }
            });
        });
        dialog.present(Some(parent));
    }

    // ---- the statistics

    fn show_traffic(self: &Rc<Self>) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move { inner.traffic().await });
    }

    async fn traffic(self: &Rc<Self>) {
        let Ok(stats) = ask(
            &self.link,
            "traffic_stats",
            json!({ "clear": false }),
            ASK_PATIENCE,
        )
        .await
        else {
            return;
        };
        let now = glib::real_time() / 1_000_000;
        let offset = local_offset();
        let week = self.period.get();
        let args = capture::traffic_args(
            stats.get("hours").unwrap_or(&Value::Null),
            if week { "week" } else { "today" },
            now,
            offset,
        );
        let Ok(page) = ask(&self.link, "view.traffic_stats", args, ASK_PATIENCE).await else {
            return;
        };
        let number = |value: &Value, name: &str| {
            value.get(name).and_then(Value::as_i64).unwrap_or(0).max(0) as u64
        };
        let download = number(&page, "download");
        let upload = number(&page, "upload");
        self.download.value.set_label(&size(download));
        self.upload.value.set_label(&size(upload));
        let empty = download + upload == 0;
        self.traffic_empty.set_visible(empty);
        self.bars.set_visible(!empty);
        while let Some(child) = self.bars.first_child() {
            self.bars.remove(&child);
        }
        let bars: Vec<&Value> = page
            .get("bars")
            .and_then(Value::as_array)
            .map_or(Vec::new(), |list| list.iter().collect());
        let highest = bars
            .iter()
            .map(|bar| number(bar, "bytes"))
            .max()
            .unwrap_or(0);
        for bar in &bars {
            let bytes = number(bar, "bytes");
            let start = bar.get("start").and_then(Value::as_i64).unwrap_or(0);
            let stamp = capture::stamp(start * 1000, offset);
            let label = if week {
                stamp.get(5..10).unwrap_or_default()
            } else {
                stamp.get(11..16).unwrap_or_default()
            };
            let level = gtk::ProgressBar::new();
            level.set_orientation(gtk::Orientation::Vertical);
            level.set_inverted(true);
            level.set_vexpand(true);
            level.set_fraction(if highest == 0 {
                0.0
            } else {
                bytes as f64 / highest as f64
            });
            let line = self.format("activity.traffic.bar", &[label, &size(bytes)]);
            level.set_tooltip_text(Some(&line));
            level.update_property(&[gtk::accessible::Property::Label(&line)]);
            self.bars.append(&level);
        }
        self.hosts.remove_all();
        let hosts: Vec<&Value> = page
            .get("hosts")
            .and_then(Value::as_array)
            .map_or(Vec::new(), |list| list.iter().take(HOSTS).collect());
        for (index, host) in hosts.iter().enumerate() {
            let name = host.get("name").and_then(Value::as_str).unwrap_or_default();
            let name = if name == "*" {
                self.text("activity.traffic.other")
            } else {
                name
            };
            let line = KeyValue::new(name, index > 0);
            line.value.set_label(&size(number(host, "bytes")));
            self.hosts.append(&line.root);
        }
        self.hosts.set_visible(!hosts.is_empty());
        self.hosts_title.set_visible(!hosts.is_empty());
    }

    // ---- the log

    async fn logs(self: &Rc<Self>) {
        let Ok(answer) = ask(
            &self.link,
            "app_logs",
            json!({ "clear": false }),
            ASK_PATIENCE,
        )
        .await
        else {
            return;
        };
        *self.entries.borrow_mut() = answer;
        self.draw_log();
    }

    fn draw_log(self: &Rc<Self>) {
        let entries = self.entries.borrow().clone();
        let level = LEVELS
            .get(self.level.selected() as usize)
            .map_or("all", |(id, _)| *id);
        let module = {
            let names = self.module_names.borrow();
            match self.module.selected() as usize {
                0 => String::new(),
                index => names.get(index - 1).cloned().unwrap_or_default(),
            }
        };
        let args = capture::logs_args(&entries, level, &module, &self.search.text());
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let Ok(page) = ask(&inner.link, "view.logs", args, ASK_PATIENCE).await else {
                return;
            };
            inner.sync_modules(&page, &module);
            let all = entries.as_array().map_or(0, Vec::len);
            let text = page
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let changed = inner.log_text.borrow().as_deref() != Some(text.as_str());
            if changed {
                let offset = local_offset();
                inner.log.remove_all();
                let lines: Vec<String> =
                    page.get("shown")
                        .and_then(Value::as_array)
                        .map_or(Vec::new(), |shown| {
                            shown
                                .iter()
                                .take(LOG_LINES)
                                .map(|line| LogLine::read(line).text(offset))
                                .collect()
                        });
                if lines.is_empty() {
                    inner.log.append(&text_row(
                        inner.text(if all == 0 {
                            "activity.logs.empty"
                        } else {
                            "activity.logs.none"
                        }),
                        false,
                        None,
                    ));
                }
                for line in &lines {
                    inner.log.append(&text_row(line, true, None));
                }
                *inner.log_text.borrow_mut() = Some(text.clone());
            }
            inner.copy.set_sensitive(!text.is_empty());
            inner.clear_log.set_sensitive(all > 0);
            *inner.copy_text.borrow_mut() = text;
        });
    }

    /// Puts the modules the log knows into the module choice, keeping the one that is chosen.
    fn sync_modules(&self, page: &Value, chosen: &str) {
        let modules: Vec<String> =
            page.get("modules")
                .and_then(Value::as_array)
                .map_or(Vec::new(), |list| {
                    list.iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                });
        if *self.module_names.borrow() == modules {
            return;
        }
        self.syncing_filters.set(true);
        let model = gtk::StringList::new(&[self.text("activity.log_module.all")]);
        for name in &modules {
            model.append(name);
        }
        self.module.set_model(Some(&model));
        let at = modules
            .iter()
            .position(|name| name == chosen)
            .map_or(0, |index| index + 1);
        self.module.set_selected(at as u32);
        *self.module_names.borrow_mut() = modules;
        self.syncing_filters.set(false);
    }

    fn clear_log(self: &Rc<Self>) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            match ask(
                &inner.link,
                "app_logs",
                json!({ "clear": true }),
                ASK_PATIENCE,
            )
            .await
            {
                Ok(_) => {
                    *inner.log_text.borrow_mut() = None;
                    inner.logs().await;
                }
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }
}
