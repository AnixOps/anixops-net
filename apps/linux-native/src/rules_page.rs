//! The rules page's widgets: four tabs (my rules, rule sets, data, DNS). My rules are a table with an inspector at its
//! side; the buttons that act on them are the page's toolbar, which the window puts in its header bar
//! ([`RulesPage::toolbar`]). What the answers mean is decided in [`crate::rules`]; this only draws it.
//!
//! The page asks the core itself, through the function the window gives it ([`Asker`]), and every change goes to the
//! core at once: a rule edited in the inspector, a DNS choice, a data list added. The core decides what it accepts
//! and its reason is shown as it is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use client_window::CoreLink;
use gtk::{gio, glib};
use serde_json::{json, Value};

use crate::network::{Network, Routing};
use crate::overview_page::control_row_named;
use crate::rules::{
    self, dns_failure_text, CustomDns, DataList, Device, Document, Hits, Preset, Rule, RuleSets,
    Tab, TestDraft, KINDS, POLICIES,
};
use crate::Language;

/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 1100;
/// The height of a table row, in logical pixels.
const ROW_HEIGHT: i32 = 40;
/// How often the open tab asks the core again, in seconds.
const REFRESH_SECONDS: u32 = 3;
/// The width of the inspector at the side of the table.
const INSPECTOR: i32 = 300;
/// How many of the busiest rules the hit counts list.
const BUSIEST: usize = 8;

/// What the page sends to the core: the command, its arguments, and what to do with the answer, which is called on
/// the interface's thread.
pub type Asker = Rc<dyn Fn(&'static str, Value, Box<dyn FnOnce(Result<Value, String>)>)>;

/// The page's way to the core daemon: each question is asked on another thread.
pub fn link_send(link: Arc<CoreLink>) -> Asker {
    Rc::new(move |command, args, done| {
        let link = Arc::clone(&link);
        let task = gio::spawn_blocking(move || {
            link.ask(command, args, Duration::from_secs(rules::ASK_SECONDS))
        });
        glib::spawn_future_local(async move {
            done(task.await.unwrap_or_else(|_| Err("closed".to_owned())));
        });
    })
}

/// The made-up answers of `--demo-rules`.
pub fn demo_send() -> Asker {
    Rc::new(|command, args, done| {
        let answer = rules::demo::answer(command, &args);
        glib::idle_add_local_once(move || done(answer));
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

thread_local! {
    /// The columns of the tables by their width in characters: every cell of a column is as wide as the widest of them, so
    /// the columns line up, but none asks for more room than its text, so a narrow window can shrink them (an ellipsis).
    static COLUMNS: std::cell::RefCell<std::collections::HashMap<i32, gtk::SizeGroup>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A line of text in a table: one column. `chars` is the most characters the column shows; 0 is the column that takes
/// the room that is left.
fn cell(text: &str, chars: i32, right: bool) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(if right { 1.0 } else { 0.0 });
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_single_line_mode(true);
    label.set_valign(gtk::Align::Center);
    label.set_width_chars(1);
    if chars > 0 {
        label.set_max_width_chars(chars);
        COLUMNS.with(|columns| {
            columns
                .borrow_mut()
                .entry(chars)
                .or_insert_with(|| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal))
                .add_widget(&label);
        });
    } else {
        label.set_hexpand(true);
    }
    label
}

/// The names of the columns, above the rows of a table.
fn header(columns: &[(String, i32, bool)]) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.set_margin_start(12);
    line.set_margin_end(12);
    for (name, chars, right) in columns {
        let label = cell(name, *chars, *right);
        label.add_css_class("caption");
        label.add_css_class("mesh-quiet");
        line.append(&label);
    }
    line
}

/// One row of a table: the cells and, but for the first row, the line above it that a boxed list does not draw
/// itself (it would take height from the row and move its text off the middle).
fn table_row(cells: &[gtk::Widget], separated: bool, name: &str) -> gtk::ListBoxRow {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.set_margin_start(12);
    line.set_margin_end(12);
    // The line box of a label puts the glyphs a little above the middle: three pixels of room above the line bring the
    // text, which is what the eye reads, to the middle of the row (measured by the screenshots' geometry check).
    line.set_margin_top(3);
    line.set_valign(gtk::Align::Center);
    for widget in cells {
        line.append(widget);
    }
    let outer = gtk::Overlay::new();
    outer.set_child(Some(&line));
    if separated {
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        separator.set_valign(gtk::Align::Start);
        separator.set_can_target(false);
        outer.add_overlay(&separator);
    }
    let row = gtk::ListBoxRow::new();
    // The overlay's line is the row's only divider: the stylesheet draws none for it (the row keeps its padding).
    row.add_css_class("anx-own-divider");
    row.set_height_request(ROW_HEIGHT);
    row.set_child(Some(&outer));
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    row
}

fn table_list(name: &str) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_valign(gtk::Align::Start);
    list.set_selection_mode(gtk::SelectionMode::None);
    list.update_property(&[gtk::accessible::Property::Label(name)]);
    list
}

fn quiet(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("caption");
    label.add_css_class("mesh-quiet");
    label
}

fn problem_label() -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_wrap(true);
    // So that the reason can be copied into a message asking for help.
    label.set_selectable(true);
    label.add_css_class("error");
    label.set_visible(false);
    label
}

fn say(label: &gtk::Label, text: Option<&str>) {
    label.set_label(text.unwrap_or_default());
    label.set_visible(text.is_some());
}

/// A heading that has the same words as the control under it: only the control is named for a screen reader.
fn heading(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("heading");
    label.set_accessible_role(gtk::AccessibleRole::Presentation);
    label
}

/// A toolbar button that has only an icon: named for a screen reader and, for a pointer, in a tooltip.
fn tool_button(icon: &str, name: &str, wording: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_widget_name(name);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(wording));
    button.update_property(&[gtk::accessible::Property::Label(wording)]);
    button
}

/// A text button at the end of a section heading: the section's own action, worded in full so it is not mistaken for another.
fn heading_button(name: &str, wording: &str) -> gtk::Button {
    let button = gtk::Button::with_label(wording);
    button.set_widget_name(name);
    button.set_valign(gtk::Align::Center);
    button.update_property(&[gtk::accessible::Property::Label(wording)]);
    button
}

/// A section heading with the section's button at its end.
fn heading_with(title: &gtk::Label, button: &gtk::Button) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    title.set_hexpand(true);
    title.set_valign(gtk::Align::Center);
    row.append(title);
    row.append(button);
    row
}

fn combo(title: &str, choices: &[&str]) -> adw::ComboRow {
    let row = adw::ComboRow::new();
    row.set_title(title);
    row.set_model(Some(&gtk::StringList::new(choices)));
    row
}

/// Shows `value` in a combo row made of `choices`. A value that is not among them (a type or policy
/// this client does not know) is added at the end of the list, so that it can be seen, kept and saved.
fn choose(row: &adw::ComboRow, choices: &[&str], value: &str) {
    let Some(model) = row.model().and_downcast::<gtk::StringList>() else {
        return;
    };
    let known = choices.len() as u32;
    let wanted = match choices.iter().position(|choice| *choice == value) {
        Some(position) => position as u32,
        None => known,
    };
    // Drop any earlier unknown entry, then add this one when it is needed.
    let extras = model.n_items().saturating_sub(known);
    let keep_extra =
        wanted == known && extras == 1 && model.string(known).as_deref() == Some(value);
    if !keep_extra && extras > 0 {
        model.splice(known, extras, &[]);
    }
    if wanted == known && !keep_extra {
        model.append(value);
    }
    if row.selected() != wanted {
        row.set_selected(wanted);
    }
}

/// The text of the entry a combo row shows, whether it is one of the known choices or an added one.
fn chosen(row: &adw::ComboRow) -> Option<String> {
    let model = row.model().and_downcast::<gtk::StringList>()?;
    model.string(row.selected()).map(|text| text.to_string())
}

/// What a multi-line field is: a text view in a frame of its own, named for a screen reader.
fn text_field(name: &str, wording: &str, height: i32) -> (gtk::ScrolledWindow, gtk::TextView) {
    let view = gtk::TextView::new();
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_top_margin(8);
    view.set_bottom_margin(8);
    view.set_left_margin(8);
    view.set_right_margin(8);
    view.set_widget_name(name);
    view.update_property(&[gtk::accessible::Property::Label(wording)]);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_min_content_height(height);
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.add_css_class("card");
    scroller.set_child(Some(&view));
    (scroller, view)
}

fn text_of(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

/// The dialog around a form: the form, the reason it was refused, and the button that sends it.
fn dialog_of(title: &str, form: &gtk::Box, width: i32) -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    let holder = adw::PreferencesGroup::new();
    holder.add(form);
    page.add(&holder);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let dialog = adw::Dialog::new();
    dialog.set_title(title);
    dialog.set_content_width(width);
    dialog.set_child(Some(&view));
    dialog
}

/// The state of the page.
struct State {
    tab: Tab,
    /// The rule text as the core saved it, and the rules of it as the table shows them.
    saved: String,
    document: Document,
    /// Whether the core answered the question for the rule text.
    known: bool,
    hits: Option<Hits>,
    /// The number of the selected rule among all the rules, and what the table is filtered by.
    selected: Option<usize>,
    filter: String,
    sets: Option<RuleSets>,
    data: Vec<DataList>,
    devices: Vec<Device>,
    preset: Preset,
    /// The routing mode the core uses, or None while it has not said.
    routing: Option<Routing>,
    custom: CustomDns,
    /// The numbers of the rules the table shows, for the rows.
    shown: Vec<usize>,
}

struct Inner {
    language: Language,
    send: Asker,
    state: RefCell<State>,
    /// Set while the page puts the core's state on the controls: that is not the user's change.
    syncing: Cell<bool>,

    root: gtk::Box,
    toolbar: gtk::Box,
    /// What a narrow window takes out of the toolbar.
    narrow_hidden: [gtk::Widget; 2],
    stack: gtk::Stack,
    tabs: Vec<(Tab, gtk::ToggleButton)>,
    routing: Vec<(Routing, gtk::ToggleButton)>,
    trouble: gtk::Label,

    // Toolbar.
    search: gtk::SearchEntry,
    add: gtk::Button,
    test: gtk::Button,
    edit: gtk::Button,
    clear: gtk::Button,
    inspector_toggle: gtk::ToggleButton,
    update: gtk::Button,
    data_add: gtk::Button,
    device_add: gtk::Button,

    // My rules.
    warnings: gtk::Box,
    warning_text: gtk::Label,
    count: gtk::Label,
    error: gtk::Label,
    table: gtk::ListBox,
    empty: gtk::Label,
    inspector_hint: gtk::Label,
    inspector_form: gtk::Box,
    kind: adw::ComboRow,
    value: adw::EntryRow,
    policy: adw::ComboRow,
    no_resolve: adw::SwitchRow,
    stat_hits: gtk::Label,
    stat_last: gtk::Label,
    remove: gtk::Button,
    hits_list: gtk::ListBox,
    hits_note: gtk::Label,

    // Rule sets.
    sets_table: gtk::ListBox,
    sets_missing: gtk::Label,
    sets_empty: gtk::Label,
    sets_error: gtk::Label,

    // Data.
    data_table: gtk::ListBox,
    data_empty: gtk::Label,
    device_table: gtk::ListBox,
    device_empty: gtk::Label,
    data_error: gtk::Label,

    // DNS.
    presets: Vec<(Preset, gtk::ToggleButton)>,
    preset_note: gtk::Label,
    dns_servers: gtk::TextView,
    dns_rules: gtk::TextView,
    dns_hosts: gtk::TextView,
    fake_ip: gtk::Switch,
    dns_save: gtk::Button,
    dns_saved: gtk::Label,
    dns_error: gtk::Label,
}

pub struct RulesPage {
    inner: Rc<Inner>,
}

impl RulesPage {
    /// Builds the page. `tab` is the tab it opens on.
    pub fn new(language: Language, send: Asker, tab: Tab) -> Self {
        let text = move |id: &str| client_strings::text(language, id);

        // The tabs.
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        strip.add_css_class("linked");
        strip.set_halign(gtk::Align::Center);
        strip.set_margin_top(12);
        strip.set_margin_bottom(4);
        strip.update_property(&[gtk::accessible::Property::Label(text("rules.tabs"))]);
        let mut tabs: Vec<(Tab, gtk::ToggleButton)> = Vec::new();
        for each in Tab::ALL {
            let button = gtk::ToggleButton::with_label(text(each.wording()));
            button.set_widget_name(&format!("rules-tab-{}", each.id()));
            button.update_property(&[gtk::accessible::Property::Label(text(each.wording()))]);
            if let Some((_, first)) = tabs.first() {
                button.set_group(Some(first));
            }
            strip.append(&button);
            tabs.push((each, button));
        }

        // The routing mode, on every tab: three buttons of which one is chosen, linked into one control that carries the name.
        let routing_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        routing_box.add_css_class("linked");
        routing_box.set_valign(gtk::Align::Center);
        routing_box.set_widget_name("rules-routing-mode");
        routing_box.set_accessible_role(gtk::AccessibleRole::Group);
        routing_box
            .update_property(&[gtk::accessible::Property::Label(text("rules.routing_mode"))]);
        let mut routing: Vec<(Routing, gtk::ToggleButton)> = Vec::new();
        for mode in Routing::ALL {
            let button = gtk::ToggleButton::with_label(text(mode.wording()));
            button.set_widget_name(&format!("rules-routing-{}", mode.name()));
            button.update_property(&[gtk::accessible::Property::Label(text(mode.wording()))]);
            if let Some((_, first)) = routing.first() {
                button.set_group(Some(first));
            }
            routing_box.append(&button);
            routing.push((mode, button));
        }
        let routing_caption = gtk::Label::new(Some(text("rules.routing_mode")));
        routing_caption.set_accessible_role(gtk::AccessibleRole::Presentation);
        let routing_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        routing_line.set_halign(gtk::Align::Center);
        routing_line.set_margin_bottom(4);
        routing_line.append(&routing_caption);
        routing_line.append(&routing_box);

        let trouble = problem_label();
        trouble.set_margin_start(12);
        trouble.set_margin_end(12);

        // The toolbar.
        let search = gtk::SearchEntry::new();
        search.set_widget_name("rules-search");
        search.set_width_chars(14);
        search.set_placeholder_text(Some(text("rules.search")));
        search.update_property(&[gtk::accessible::Property::Label(text("rules.search"))]);
        let add = tool_button("list-add-symbolic", "rules-add", text("rules.add"));
        let test = tool_button(
            "media-playback-start-symbolic",
            "rules-test",
            text("rules.test"),
        );
        let edit = tool_button(
            "document-edit-symbolic",
            "rules-edit",
            text("rules.my_edit"),
        );
        let clear = tool_button(
            "edit-clear-all-symbolic",
            "rules-hits-clear",
            text("rules.hits_clear"),
        );
        let inspector_toggle = gtk::ToggleButton::new();
        inspector_toggle.set_icon_name("sidebar-show-right-symbolic");
        inspector_toggle.set_widget_name("rules-inspector");
        inspector_toggle.add_css_class("flat");
        inspector_toggle.set_active(true);
        inspector_toggle.set_tooltip_text(Some(text("rules.inspector")));
        inspector_toggle
            .update_property(&[gtk::accessible::Property::Label(text("rules.inspector"))]);
        let update = tool_button(
            "view-refresh-symbolic",
            "rules-sets-update",
            text("rules.rule_sets_update"),
        );
        let data_add = heading_button("rules-data-add", text("rules.data_list_add"));
        let device_add = heading_button("rules-device-add", text("rules.device_add"));
        // The search and the inspector's button stand in boxes of their own: a narrow window hides the boxes (the header bar
        // has no room for them), and the page shows and hides the controls themselves with its tabs.
        let search_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        search_slot.append(&search);
        let inspector_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        inspector_slot.append(&inspector_toggle);
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        // The toolbar is the header bar's end: its icon buttons are the theme's flat 28x28 ones (the rule for the buttons of
        // `headerbar box.end`), not the 42 px push buttons, which made the header bar wider than a 420 px window.
        toolbar.add_css_class("end");
        for widget in [
            search_slot.upcast_ref::<gtk::Widget>(),
            add.upcast_ref(),
            test.upcast_ref(),
            edit.upcast_ref(),
            clear.upcast_ref(),
            inspector_slot.upcast_ref(),
            update.upcast_ref(),
        ] {
            toolbar.append(widget);
        }

        // My rules: what importing left out, the table with the inspector, and the hit counts.
        let warning_text = quiet("");
        warning_text.set_selectable(true);
        let warning_title = gtk::Label::new(Some(text("rules.import_warnings")));
        warning_title.set_xalign(0.0);
        warning_title.set_widget_name("rules-import-warnings");
        warning_title.add_css_class("heading");
        let warnings = gtk::Box::new(gtk::Orientation::Vertical, 4);
        warnings.append(&warning_title);
        warnings.append(&warning_text);
        warnings.set_visible(false);

        let count = quiet("");
        let error = problem_label();

        let columns = [
            (text("rules.col.kind").to_owned(), 14, false),
            (text("rules.col.value").to_owned(), 0, false),
            (text("rules.col.policy").to_owned(), 11, false),
            (text("rules.col.hits").to_owned(), 7, true),
        ];
        let table = table_list(text("rules.list"));
        table.set_widget_name("rules-table");
        table.set_selection_mode(gtk::SelectionMode::Single);
        let empty = quiet("");
        empty.set_margin_top(12);
        let table_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        table_box.append(&header(&columns));
        table_box.append(&table);
        table_box.append(&empty);

        // The hit counts: the busiest rules and the one that decides the rest.
        let hits_list = table_list(text("rules.hits"));
        hits_list.set_widget_name("rules-hits");
        let hits_note = quiet("");
        let hits_head = gtk::Label::new(Some(text("rules.hits.title")));
        hits_head.set_xalign(0.0);
        hits_head.add_css_class("heading");
        let hits_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        hits_box.append(&hits_head);
        hits_box.append(&hits_list);
        hits_box.append(&hits_note);

        let left = gtk::Box::new(gtk::Orientation::Vertical, 12);
        left.set_hexpand(true);
        // The gutter is the column's own, so the scroller's content starts 12 px in from the window.
        left.set_margin_start(12);
        left.set_margin_end(12);
        left.append(&warnings);
        left.append(&count);
        left.append(&error);
        left.append(&table_box);
        left.append(&hits_box);
        let left_scroller = gtk::ScrolledWindow::new();
        left_scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        left_scroller.set_hexpand(true);
        left_scroller.set_vexpand(true);
        left_scroller.set_min_content_height(160);
        left_scroller.set_child(Some(&left));

        // The inspector: the selected rule's type, value and policy, its hits, and the button that removes it.
        let kind = combo(text("rules.field.kind"), &KINDS);
        kind.set_widget_name("rules-kind");
        let value = adw::EntryRow::new();
        value.set_title(text("rules.field.value"));
        value.set_widget_name("rules-value");
        value.set_show_apply_button(true);
        let policy = combo(text("rules.field.policy"), &POLICIES);
        policy.set_widget_name("rules-policy");
        let no_resolve = adw::SwitchRow::new();
        no_resolve.set_title(text("rules.field.no_resolve"));
        no_resolve.set_widget_name("rules-no-resolve");
        let edit_group = adw::PreferencesGroup::new();
        edit_group.add(&kind);
        edit_group.add(&value);
        edit_group.add(&policy);
        edit_group.add(&no_resolve);
        let stat_hits = gtk::Label::new(None);
        stat_hits.add_css_class("numeric");
        let stat_last = gtk::Label::new(None);
        stat_last.add_css_class("numeric");
        let hits_row = adw::ActionRow::new();
        hits_row.set_title(text("rules.stat.hits"));
        hits_row.add_suffix(&stat_hits);
        let last_row = adw::ActionRow::new();
        last_row.set_title(text("rules.stat.last"));
        last_row.add_suffix(&stat_last);
        let stat_group = adw::PreferencesGroup::new();
        stat_group.add(&hits_row);
        stat_group.add(&last_row);
        let remove = gtk::Button::with_label(text("rules.remove"));
        remove.set_widget_name("rules-remove");
        remove.set_halign(gtk::Align::Start);
        remove.add_css_class("destructive-action");
        let inspector_form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        inspector_form.append(&edit_group);
        inspector_form.append(&stat_group);
        inspector_form.append(&remove);
        let inspector_hint = quiet(text("rules.inspector.none"));
        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 12);
        inspector.set_width_request(INSPECTOR);
        inspector.set_margin_top(12);
        inspector.set_margin_start(12);
        inspector.set_margin_end(12);
        inspector.append(&inspector_hint);
        inspector.append(&inspector_form);
        inspector_form.set_visible(false);
        let inspector_scroller = gtk::ScrolledWindow::new();
        inspector_scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        inspector_scroller.set_propagate_natural_height(true);
        inspector_scroller.set_child(Some(&inspector));

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&left_scroller);
        body.append(&inspector_scroller);
        let mine = adw::BreakpointBin::new();
        mine.set_width_request(300);
        mine.set_height_request(200);
        mine.set_child(Some(&body));
        // A narrow window puts the inspector under the table.
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            720.0,
            adw::LengthUnit::Px,
        ));
        narrow.add_setter(
            &body,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        mine.add_breakpoint(narrow);

        // Rule sets.
        let set_columns = [
            (text("rules.col.name").to_owned(), 0, false),
            (text("rules.col.source").to_owned(), 8, false),
            (text("rules.col.entries").to_owned(), 7, true),
            (text("rules.col.updated").to_owned(), 12, false),
            (text("rules.col.status").to_owned(), 18, false),
        ];
        let sets_table = table_list(text("rules.rule_sets"));
        sets_table.set_widget_name("rules-sets");
        let sets_empty = quiet(text("rules.empty.sets"));
        let sets_missing = quiet("");
        sets_missing.set_visible(false);
        let sets_error = problem_label();
        let sets_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        sets_box.set_margin_start(12);
        sets_box.set_margin_end(12);
        sets_box.set_margin_top(12);
        sets_box.set_margin_bottom(12);
        sets_box.append(&sets_error);
        sets_box.append(&header(&set_columns));
        sets_box.append(&sets_table);
        sets_box.append(&sets_empty);
        sets_box.append(&sets_missing);
        let sets_scroller = gtk::ScrolledWindow::new();
        sets_scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        sets_scroller.set_child(Some(&sets_box));

        // Data: the data lists and the device names.
        let data_table = table_list(text("rules.data_lists"));
        data_table.set_widget_name("rules-data-lists");
        let data_empty = quiet(text("rules.empty.data"));
        let device_table = table_list(text("rules.device_names"));
        device_table.set_widget_name("rules-device-names");
        let device_empty = quiet(text("rules.empty.devices"));
        let data_error = problem_label();
        let data_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        data_box.set_margin_start(12);
        data_box.set_margin_end(12);
        data_box.set_margin_top(12);
        data_box.set_margin_bottom(12);
        data_box.append(&data_error);
        data_box.append(&heading_with(&heading(text("rules.data_lists")), &data_add));
        data_box.append(&quiet(text("rules.data_lists.note")));
        data_box.append(&header(&[
            (text("rules.col.name").to_owned(), 14, false),
            (text("rules.col.url").to_owned(), 0, false),
            (String::new(), 3, false),
        ]));
        data_box.append(&data_table);
        data_box.append(&data_empty);
        let devices_head = heading_with(&heading(text("rules.device_names")), &device_add);
        devices_head.set_margin_top(18);
        data_box.append(&devices_head);
        data_box.append(&quiet(text("rules.device_names.note")));
        data_box.append(&header(&[
            (text("rules.col.address").to_owned(), 16, false),
            (text("rules.col.name").to_owned(), 0, false),
            (String::new(), 3, false),
        ]));
        data_box.append(&device_table);
        data_box.append(&device_empty);
        let data_scroller = gtk::ScrolledWindow::new();
        data_scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        data_scroller.set_child(Some(&data_box));

        // DNS: the choice, and the custom servers, rules and hosts with the Fake-IP switch.
        let preset_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        preset_box.add_css_class("linked");
        preset_box.set_halign(gtk::Align::Start);
        preset_box.set_widget_name("rules-dns-preset");
        preset_box.set_accessible_role(gtk::AccessibleRole::Group);
        preset_box.update_property(&[gtk::accessible::Property::Label(text("rules.dns_preset"))]);
        let mut presets: Vec<(Preset, gtk::ToggleButton)> = Vec::new();
        for each in Preset::ALL {
            let button = gtk::ToggleButton::with_label(text(each.wording()));
            button.set_widget_name(&format!("rules-dns-{}", each.name()));
            button.update_property(&[gtk::accessible::Property::Label(text(each.wording()))]);
            if let Some((_, first)) = presets.first() {
                button.set_group(Some(first));
            }
            preset_box.append(&button);
            presets.push((each, button));
        }
        let preset_note = quiet("");
        let (servers_box, dns_servers) =
            text_field("rules-dns-servers", text("rules.custom_dns"), 72);
        let (rules_box, dns_rules) =
            text_field("rules-dns-rules", text("rules.custom_dns.rules"), 72);
        let (hosts_box, dns_hosts) =
            text_field("rules-dns-hosts", text("rules.custom_dns.hosts"), 72);
        // A plain switch, named for a screen reader, in a row that activates it: a switch row would name the row, which
        // offers no action to a screen reader.
        let fake_ip = gtk::Switch::new();
        fake_ip.set_widget_name("rules-fake-ip");
        fake_ip.update_property(&[gtk::accessible::Property::Label(text("rules.fake_ip"))]);
        let fake_row = control_row_named(text("rules.fake_ip"), &fake_ip, false, false);
        fake_row.set_activatable(true);
        fake_row.connect_activate({
            let fake_ip = fake_ip.clone();
            move |_| fake_ip.set_active(!fake_ip.is_active())
        });
        let fake_group = adw::PreferencesGroup::new();
        fake_group.add(&fake_row);
        let dns_save = gtk::Button::with_label(text("rules.custom_dns_save"));
        dns_save.set_widget_name("rules-dns-save");
        dns_save.add_css_class("suggested-action");
        dns_save.set_halign(gtk::Align::Start);
        let dns_saved = quiet(text("rules.saved"));
        dns_saved.set_visible(false);
        let dns_error = problem_label();
        let save_line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        save_line.append(&dns_save);
        save_line.append(&dns_saved);
        let dns_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        dns_box.set_margin_start(12);
        dns_box.set_margin_end(12);
        dns_box.set_margin_top(12);
        dns_box.set_margin_bottom(12);
        dns_box.append(&heading(text("rules.dns_preset")));
        dns_box.append(&preset_box);
        dns_box.append(&preset_note);
        let custom_head = heading(text("rules.dns.custom"));
        custom_head.set_margin_top(18);
        dns_box.append(&custom_head);
        dns_box.append(&quiet(text("rules.custom_dns.note")));
        for (title, field) in [
            (text("rules.custom_dns"), &servers_box),
            (text("rules.custom_dns.rules"), &rules_box),
            (text("rules.custom_dns.hosts"), &hosts_box),
        ] {
            let caption = gtk::Label::new(Some(title));
            caption.set_xalign(0.0);
            caption.add_css_class("caption-heading");
            caption.set_margin_top(6);
            caption.set_accessible_role(gtk::AccessibleRole::Presentation);
            dns_box.append(&caption);
            dns_box.append(field);
        }
        let fake_note = quiet(text("rules.fake_ip.note"));
        fake_group.set_margin_top(12);
        dns_box.append(&fake_group);
        dns_box.append(&fake_note);
        dns_box.append(&dns_error);
        dns_box.append(&save_line);
        let dns_scroller = gtk::ScrolledWindow::new();
        dns_scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        dns_scroller.set_child(Some(&dns_box));

        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        stack.add_named(&mine, Some(Tab::Mine.id()));
        for (tab, pane) in [
            (Tab::Sets, &sets_scroller),
            (Tab::Data, &data_scroller),
            (Tab::Dns, &dns_scroller),
        ] {
            let clamp = adw::Clamp::new();
            clamp.set_maximum_size(COLUMN);
            clamp.set_child(Some(pane));
            stack.add_named(&clamp, Some(tab.id()));
        }

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_widget_name("rules-page");
        root.append(&strip);
        root.append(&routing_line);
        root.append(&trouble);
        root.append(&stack);

        let inner = Rc::new(Inner {
            language,
            send,
            state: RefCell::new(State {
                tab,
                saved: String::new(),
                document: Document::default(),
                known: false,
                hits: None,
                selected: None,
                filter: String::new(),
                sets: None,
                data: Vec::new(),
                devices: Vec::new(),
                preset: Preset::System,
                routing: None,
                custom: CustomDns::default(),
                shown: Vec::new(),
            }),
            syncing: Cell::new(false),
            root,
            toolbar,
            narrow_hidden: [search_slot.upcast(), inspector_slot.upcast()],
            stack,
            tabs,
            routing,
            trouble,
            search,
            add,
            test,
            edit,
            clear,
            inspector_toggle,
            update,
            data_add,
            device_add,
            warnings,
            warning_text,
            count,
            error,
            table,
            empty,
            inspector_hint,
            inspector_form,
            kind,
            value,
            policy,
            no_resolve,
            stat_hits,
            stat_last,
            remove,
            hits_list,
            hits_note,
            sets_table,
            sets_missing,
            sets_empty,
            sets_error,
            data_table,
            data_empty,
            device_table,
            device_empty,
            data_error,
            presets,
            preset_note,
            dns_servers,
            dns_rules,
            dns_hosts,
            fake_ip,
            dns_save,
            dns_saved,
            dns_error,
        });
        Inner::wire(&inner);
        inner.show_tab(tab);
        Self { inner }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    /// The buttons that act on the page, for the window's header bar.
    pub fn toolbar(&self) -> &gtk::Box {
        &self.inner.toolbar
    }

    /// The parts of the toolbar a narrow window hides: the search and the inspector's button, which the header bar has
    /// no room for beside the others (the inspector stands under the table there anyway).
    pub fn narrow_hidden(&self) -> &[gtk::Widget; 2] {
        &self.inner.narrow_hidden
    }

    /// Asks the core again for what the open tab shows; the window calls it when the page comes up.
    pub fn refresh(&self) {
        self.inner.load();
    }

    /// Opens the tab with this id, as pressing its name does.
    pub fn open_tab(&self, tab: Tab) {
        if let Some((_, button)) = self.inner.tabs.iter().find(|(each, _)| *each == tab) {
            button.set_active(true);
        }
    }
}

impl Inner {
    fn text(&self, id: &str) -> &'static str {
        client_strings::text(self.language, id)
    }

    fn ask(
        self: &Rc<Self>,
        command: &'static str,
        args: Value,
        then: impl FnOnce(&Rc<Inner>, Result<Value, String>) + 'static,
    ) {
        let this = Rc::clone(self);
        (self.send)(command, args, Box::new(move |answer| then(&this, answer)));
    }

    /// Connects the controls.
    fn wire(this: &Rc<Self>) {
        for (tab, button) in &this.tabs {
            let tab = *tab;
            button.connect_toggled({
                let this = Rc::clone(this);
                move |button| {
                    if button.is_active() && this.state.borrow().tab != tab {
                        this.show_tab(tab);
                    }
                }
            });
        }
        for (mode, button) in &this.routing {
            let mode = *mode;
            button.connect_toggled({
                let this = Rc::clone(this);
                move |button| {
                    if button.is_active()
                        && !this.syncing.get()
                        && this.state.borrow().routing != Some(mode)
                    {
                        this.choose_routing(mode);
                    }
                }
            });
        }
        this.root.connect_map({
            let this = Rc::clone(this);
            move |_| this.load()
        });
        glib::timeout_add_seconds_local(REFRESH_SECONDS, {
            let this = Rc::downgrade(this);
            move || match this.upgrade() {
                Some(this) => {
                    if this.root.is_mapped() {
                        this.tick();
                    }
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            }
        });

        // The toolbar.
        this.search.connect_search_changed({
            let this = Rc::clone(this);
            move |search| {
                this.state.borrow_mut().filter = search.text().to_string();
                this.draw_mine();
            }
        });
        this.add.connect_clicked({
            let this = Rc::clone(this);
            move |button| this.open_add(button)
        });
        this.test.connect_clicked({
            let this = Rc::clone(this);
            move |button| this.open_test(button)
        });
        this.edit.connect_clicked({
            let this = Rc::clone(this);
            move |button| this.open_edit(button)
        });
        this.clear.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let (command, args) = Hits::clear_request();
                this.ask(command, args, |this, answer| {
                    if let Ok(answer) = answer {
                        this.state.borrow_mut().hits = Some(Hits::read(&answer));
                        this.draw_mine();
                    }
                });
            }
        });
        this.inspector_toggle.connect_toggled({
            let this = Rc::clone(this);
            move |toggle| {
                if let Some(pane) = this.inspector_pane() {
                    pane.set_visible(toggle.is_active());
                }
            }
        });
        this.update.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let (command, args) = RuleSets::update_request();
                this.ask(command, args, |this, answer| match answer {
                    Ok(answer) => {
                        this.state.borrow_mut().sets = Some(RuleSets::read(&answer));
                        say(&this.sets_error, None);
                        this.draw_sets();
                    }
                    Err(reason) => say(&this.sets_error, Some(reason.as_str())),
                });
            }
        });
        this.data_add.connect_clicked({
            let this = Rc::clone(this);
            move |button| this.open_data_add(button)
        });
        this.device_add.connect_clicked({
            let this = Rc::clone(this);
            move |button| this.open_device_add(button)
        });

        // The table and the inspector.
        this.table.connect_row_selected({
            let this = Rc::clone(this);
            move |_, row| {
                if this.syncing.get() {
                    return;
                }
                let place = row.map(|row| row.index());
                let selected = place
                    .and_then(|place| usize::try_from(place).ok())
                    .and_then(|place| this.state.borrow().shown.get(place).copied());
                this.state.borrow_mut().selected = selected;
                this.draw_inspector();
            }
        });
        this.kind.connect_selected_notify({
            let this = Rc::clone(this);
            move |_| this.apply_inspector()
        });
        this.policy.connect_selected_notify({
            let this = Rc::clone(this);
            move |_| this.apply_inspector()
        });
        this.no_resolve.connect_active_notify({
            let this = Rc::clone(this);
            move |_| this.apply_inspector()
        });
        this.value.connect_apply({
            let this = Rc::clone(this);
            move |_| this.apply_inspector()
        });
        this.remove.connect_clicked({
            let this = Rc::clone(this);
            move |button| this.confirm_remove(button)
        });

        // DNS.
        for (preset, button) in &this.presets {
            let preset = *preset;
            button.connect_toggled({
                let this = Rc::clone(this);
                move |button| {
                    if button.is_active()
                        && !this.syncing.get()
                        && this.state.borrow().preset != preset
                    {
                        this.choose_preset(preset);
                    }
                }
            });
        }
        this.fake_ip.connect_active_notify({
            let this = Rc::clone(this);
            move |switch| {
                if !this.syncing.get() {
                    this.toggle_fake_ip(switch.is_active());
                }
            }
        });
        this.dns_save.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.save_custom()
        });
    }

    fn inspector_pane(&self) -> Option<gtk::Widget> {
        self.inspector_form
            .ancestor(gtk::ScrolledWindow::static_type())
    }

    // ---- What the open tab shows

    fn show_tab(self: &Rc<Self>, tab: Tab) {
        self.state.borrow_mut().tab = tab;
        self.stack.set_visible_child_name(tab.id());
        for (each, button) in &self.tabs {
            if (*each == tab) != button.is_active() {
                button.set_active(*each == tab);
            }
        }
        let mine = tab == Tab::Mine;
        for widget in [
            self.search.upcast_ref::<gtk::Widget>(),
            self.add.upcast_ref(),
            self.test.upcast_ref(),
            self.edit.upcast_ref(),
            self.clear.upcast_ref(),
            self.inspector_toggle.upcast_ref(),
        ] {
            widget.set_visible(mine);
        }
        self.update.set_visible(tab == Tab::Sets);
        self.load();
    }

    /// Asks the core for what the open tab shows.
    fn load(self: &Rc<Self>) {
        let tab = self.state.borrow().tab;
        self.load_routing();
        match tab {
            Tab::Mine => {
                self.ask(rules::MY_RULES, json!({}), |this, answer| match answer {
                    Ok(answer) => {
                        let text = rules::read_text(&answer);
                        {
                            let mut state = this.state.borrow_mut();
                            state.document = Document::parse(&text);
                            state.saved = text;
                            state.known = true;
                        }
                        say(&this.trouble, None);
                        this.draw_mine();
                    }
                    Err(_) => {
                        this.state.borrow_mut().known = false;
                        say(&this.trouble, Some(this.text("rules.unavailable")));
                        this.draw_mine();
                    }
                });
                self.ask(rules::ROUTING_WARNINGS, json!({}), |this, answer| {
                    let warnings = answer.map(|answer| rules::read_warnings(&answer));
                    let warnings = warnings.unwrap_or_default();
                    this.warning_text.set_label(&warnings.join("\n"));
                    this.warnings.set_visible(!warnings.is_empty());
                });
                self.load_hits();
            }
            Tab::Sets => self.load_sets(),
            Tab::Data => {
                self.ask(rules::DATA_SOURCES, json!({}), |this, answer| {
                    if let Ok(answer) = answer {
                        this.state.borrow_mut().data = rules::read_data_lists(&answer);
                        this.draw_data();
                    }
                });
                self.ask(rules::DEVICES, json!({}), |this, answer| {
                    if let Ok(answer) = answer {
                        this.state.borrow_mut().devices = rules::read_devices(&answer);
                        this.draw_data();
                    }
                });
            }
            Tab::Dns => {
                self.ask(Preset::SNAPSHOT, json!({}), |this, answer| {
                    if let Ok(answer) = answer {
                        this.state.borrow_mut().preset = Preset::read(&answer);
                        this.draw_dns_choice();
                    }
                });
                self.ask(CustomDns::READ, json!({}), |this, answer| {
                    if let Ok(answer) = answer {
                        this.state.borrow_mut().custom = CustomDns::read(&answer);
                        this.draw_dns_text(true);
                    }
                });
            }
        }
    }

    fn load_routing(self: &Rc<Self>) {
        self.ask(Network::COMMAND, json!({}), |this, answer| {
            this.state.borrow_mut().routing =
                answer.ok().map(|answer| Network::read(&answer).routing);
            this.draw_routing();
        });
    }

    fn load_hits(self: &Rc<Self>) {
        let (command, args) = Hits::request();
        self.ask(command, args, |this, answer| {
            // An engine that does not run has nothing to count.
            this.state.borrow_mut().hits = answer.ok().map(|answer| Hits::read(&answer));
            this.draw_mine();
        });
    }

    fn load_sets(self: &Rc<Self>) {
        let (command, args) = RuleSets::request();
        self.ask(command, args, |this, answer| {
            this.state.borrow_mut().sets = answer.ok().map(|answer| RuleSets::read(&answer));
            this.draw_sets();
        });
    }

    fn tick(self: &Rc<Self>) {
        match self.state.borrow().tab {
            Tab::Mine => self.load_hits(),
            Tab::Sets => self.load_sets(),
            Tab::Data | Tab::Dns => {}
        }
    }

    // ---- Drawing

    fn draw_mine(self: &Rc<Self>) {
        let (rows, hits, selected, known, total) = {
            let state = self.state.borrow();
            let fits = state
                .hits
                .as_ref()
                .filter(|hits| hits.fits(&state.document));
            (
                rules::rows(&state.document, fits, &state.filter),
                state.hits.clone(),
                state.selected,
                state.known,
                state.document.count(),
            )
        };
        let filter_on = !self.state.borrow().filter.trim().is_empty();
        self.syncing.set(true);
        self.table.remove_all();
        let mut place_of_selected = None;
        for (place, (index, row)) in rows.iter().enumerate() {
            let name = format!("{} {} {}", row.kind, row.value, row.policy);
            let cells: [gtk::Widget; 4] = [
                cell(&row.kind, 14, false).upcast(),
                cell(&row.value, 0, false).upcast(),
                cell(&row.policy, 11, false).upcast(),
                {
                    let hits = cell(&rules::count(row.hits), 7, true);
                    hits.add_css_class("numeric");
                    hits.upcast()
                },
            ];
            self.table.append(&table_row(&cells, place > 0, &name));
            if Some(*index) == selected {
                place_of_selected = Some(place);
            }
        }
        self.state.borrow_mut().shown = rows.iter().map(|(index, _)| *index).collect();
        match place_of_selected.and_then(|place| i32::try_from(place).ok()) {
            Some(place) => self
                .table
                .select_row(self.table.row_at_index(place).as_ref()),
            None => self.table.unselect_all(),
        }
        if place_of_selected.is_none() {
            self.state.borrow_mut().selected = None;
        }
        self.syncing.set(false);

        let count = if filter_on {
            client_strings::format(
                self.language,
                "rules.count.filtered",
                &[&rows.len().to_string(), &total.to_string()],
            )
        } else {
            client_strings::format(self.language, "rules.count", &[&total.to_string()])
        };
        self.count.set_label(&count);
        self.count.set_visible(known);
        let empty = if !known {
            None
        } else if total == 0 {
            Some("rules.empty.mine")
        } else if rows.is_empty() {
            Some("rules.empty.filter")
        } else {
            None
        };
        say(&self.empty, empty.map(|id| self.text(id)));
        self.draw_inspector();
        self.draw_hits(hits.as_ref());
    }

    fn draw_hits(&self, hits: Option<&Hits>) {
        self.hits_list.remove_all();
        self.clear.set_sensitive(hits.is_some());
        let Some(hits) = hits else {
            self.hits_note.set_label(self.text("rules.hits.offline"));
            self.hits_note.set_visible(true);
            return;
        };
        let mut place = 0;
        let mut add = |rule: &str, target: &str, count: u64| {
            let cells: [gtk::Widget; 3] = [
                cell(rule, 0, false).upcast(),
                cell(target, 14, false).upcast(),
                {
                    let number = cell(&rules::count(Some(count)), 7, true);
                    number.add_css_class("numeric");
                    number.upcast()
                },
            ];
            self.hits_list
                .append(&table_row(&cells, place > 0, &format!("{rule} {target}")));
            place += 1;
        };
        for (_, hit) in hits.busiest(BUSIEST) {
            add(&hit.rule, &hit.target, hit.hits);
        }
        if let Some(last) = &hits.fin {
            add(&last.rule, &last.target, last.hits);
        }
        let unused = hits.unused();
        let note = if place == 0 {
            Some(self.text("rules.hits.empty").to_owned())
        } else if unused > 0 {
            Some(client_strings::format(
                self.language,
                "rules.hits.unused",
                &[&unused.to_string()],
            ))
        } else {
            None
        };
        say(&self.hits_note, note.as_deref());
    }

    fn draw_inspector(&self) {
        let (rule, hit) = {
            let state = self.state.borrow();
            let rule = state.selected.and_then(|index| {
                state
                    .document
                    .rules()
                    .get(index)
                    .map(|rule| (*rule).clone())
            });
            let hit = state.selected.and_then(|index| {
                state
                    .hits
                    .as_ref()
                    .filter(|hits| hits.fits(&state.document))
                    .and_then(|hits| hits.rules.get(index).cloned())
            });
            (rule, hit)
        };
        self.inspector_hint.set_visible(rule.is_none());
        self.inspector_form.set_visible(rule.is_some());
        let Some(rule) = rule else {
            return;
        };
        self.syncing.set(true);
        choose(&self.kind, &KINDS, &rule.kind);
        choose(&self.policy, &POLICIES, &rule.policy);
        if self.value.text().as_str() != rule.value {
            self.value.set_text(&rule.value);
        }
        if self.no_resolve.is_active() != rule.no_resolve {
            self.no_resolve.set_active(rule.no_resolve);
        }
        self.syncing.set(false);
        self.stat_hits
            .set_label(&rules::count(hit.as_ref().map(|hit| hit.hits)));
        let last = hit
            .and_then(|hit| hit.last_ms)
            .map(|then| rules::ago(self.language, now_ms(), then))
            .unwrap_or_else(|| "\u{2014}".to_owned());
        self.stat_last.set_label(&last);
    }

    fn draw_sets(&self) {
        self.sets_table.remove_all();
        let state = self.state.borrow();
        let Some(sets) = &state.sets else {
            self.sets_empty.set_visible(true);
            self.sets_missing.set_visible(false);
            self.update.set_sensitive(false);
            return;
        };
        self.update.set_sensitive(true);
        let now = now_ms();
        for (place, set) in sets.sets.iter().enumerate() {
            let status = set.status(self.language);
            let cells: [gtk::Widget; 5] = [
                cell(&set.name, 0, false).upcast(),
                cell(&set.source_label(self.language), 8, false).upcast(),
                {
                    let number = cell(&rules::count(Some(set.entries)), 7, true);
                    number.add_css_class("numeric");
                    number.upcast()
                },
                cell(&set.updated_label(self.language, now), 12, false).upcast(),
                {
                    let status = cell(&status, 18, false);
                    if set.last_error.is_some() {
                        status.add_css_class("error");
                    }
                    status.upcast()
                },
            ];
            self.sets_table.append(&table_row(
                &cells,
                place > 0,
                &format!("{} {}", set.name, status),
            ));
        }
        self.sets_empty.set_visible(sets.sets.is_empty());
        if sets.missing.is_empty() {
            self.sets_missing.set_visible(false);
        } else {
            self.sets_missing.set_label(&client_strings::format(
                self.language,
                "rules.sets.missing",
                &[&sets.missing.join(", ")],
            ));
            self.sets_missing.set_visible(true);
        }
    }

    fn draw_data(self: &Rc<Self>) {
        let (data, devices) = {
            let state = self.state.borrow();
            (state.data.clone(), state.devices.clone())
        };
        self.data_table.remove_all();
        for (place, list) in data.iter().enumerate() {
            let remove = self.remove_button(&list.name);
            remove.connect_clicked({
                let this = Rc::clone(self);
                let name = list.name.clone();
                move |_| {
                    this.change_data(rules::REMOVE_DATA_SOURCE, json!({ "name": name }));
                }
            });
            let cells: [gtk::Widget; 3] = [
                cell(&list.name, 14, false).upcast(),
                cell(&list.url, 0, false).upcast(),
                remove.upcast(),
            ];
            self.data_table
                .append(&table_row(&cells, place > 0, &list.name));
        }
        self.data_empty.set_visible(data.is_empty());
        self.device_table.remove_all();
        for (place, device) in devices.iter().enumerate() {
            let remove = self.remove_button(&device.address);
            remove.connect_clicked({
                let this = Rc::clone(self);
                let address = device.address.clone();
                move |_| {
                    this.change_data(rules::REMOVE_DEVICE, json!({ "address": address }));
                }
            });
            let cells: [gtk::Widget; 3] = [
                cell(&device.address, 16, false).upcast(),
                cell(&device.name, 0, false).upcast(),
                remove.upcast(),
            ];
            self.device_table.append(&table_row(
                &cells,
                place > 0,
                &format!("{} {}", device.address, device.name),
            ));
        }
        self.device_empty.set_visible(devices.is_empty());
    }

    /// The icon button at the end of a row; named for what it removes.
    fn remove_button(&self, what: &str) -> gtk::Button {
        let wording = client_strings::format(self.language, "rules.row.remove", &[what]);
        let button = gtk::Button::from_icon_name("user-trash-symbolic");
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        // The row's line has 3 px above it (see `table_row`) and the row's 1 px separator takes 1 px from the bottom of
        // its 40 px, so 2 px below the 24 px button give a 26 px line content whose top lands at 188: the button's centre
        // is the row's centre (200) and the 16 px labels, centred in 26 px, keep their glyphs on the row's centre.
        button.set_margin_bottom(2);
        button.set_tooltip_text(Some(&wording));
        button.update_property(&[gtk::accessible::Property::Label(&wording)]);
        button
    }

    /// Puts the routing mode on its buttons; they stay off while the core has not said which it uses.
    fn draw_routing(&self) {
        let routing = self.state.borrow().routing;
        self.syncing.set(true);
        for (mode, button) in &self.routing {
            let wanted = Some(*mode) == routing;
            if button.is_active() != wanted {
                button.set_active(wanted);
            }
            button.set_sensitive(routing.is_some());
        }
        self.syncing.set(false);
    }

    fn draw_dns_choice(&self) {
        let preset = self.state.borrow().preset;
        self.syncing.set(true);
        for (each, button) in &self.presets {
            if (*each == preset) != button.is_active() {
                button.set_active(*each == preset);
            }
        }
        self.syncing.set(false);
        self.preset_note.set_label(self.text(preset.note()));
    }

    /// Puts the saved custom DNS on the fields. `force` replaces what is typed (the first reading, or a refused
    /// save, which goes back to what the core holds); otherwise the fields are left to the user.
    fn draw_dns_text(&self, force: bool) {
        let custom = self.state.borrow().custom.clone();
        self.syncing.set(true);
        if force {
            for (view, text) in [
                (&self.dns_servers, &custom.servers),
                (&self.dns_rules, &custom.rules),
                (&self.dns_hosts, &custom.hosts),
            ] {
                if text_of(view) != *text {
                    view.buffer().set_text(text);
                }
            }
        }
        if self.fake_ip.is_active() != custom.fake_ip {
            self.fake_ip.set_active(custom.fake_ip);
        }
        self.syncing.set(false);
    }

    // ---- Changes

    /// Saves the rule text. `done` is told whether the core took it.
    fn save(
        self: &Rc<Self>,
        text: String,
        done: impl FnOnce(&Rc<Inner>, Result<(), String>) + 'static,
    ) {
        self.ask(
            rules::SAVE_MY_RULES,
            rules::save_args(&text),
            move |this, answer| match answer {
                Ok(_) => {
                    {
                        let mut state = this.state.borrow_mut();
                        state.document = Document::parse(&text);
                        state.saved = text;
                        state.known = true;
                    }
                    say(&this.error, None);
                    this.draw_mine();
                    this.load_hits();
                    done(this, Ok(()));
                }
                Err(reason) => {
                    say(&this.error, Some(reason.as_str()));
                    // What the core holds is what the table shows.
                    this.load();
                    done(this, Err(reason));
                }
            },
        );
    }

    /// The inspector's fields as a rule, for the selected rule.
    fn apply_inspector(self: &Rc<Self>) {
        if self.syncing.get() {
            return;
        }
        let Some(index) = self.state.borrow().selected else {
            return;
        };
        let (Some(kind), Some(policy)) = (chosen(&self.kind), chosen(&self.policy)) else {
            return;
        };
        let value = self.value.text().trim().to_owned();
        if value.is_empty() {
            say(&self.error, Some(self.text("rules.value.empty")));
            return;
        }
        let mut rule = Rule::new(&kind, &value, &policy);
        rule.no_resolve = self.no_resolve.is_active();
        let mut document = self.state.borrow().document.clone();
        if !document.replace(index, rule) || document.text() == self.state.borrow().saved {
            return;
        }
        self.save(document.text(), |_, _| {});
    }

    fn confirm_remove(self: &Rc<Self>, button: &gtk::Button) {
        let Some(index) = self.state.borrow().selected else {
            return;
        };
        let label = {
            let state = self.state.borrow();
            let Some(rule) = state.document.rules().get(index).map(|rule| rule.label()) else {
                return;
            };
            rule
        };
        let heading = client_strings::format(self.language, "rules.remove.confirm", &[&label]);
        let question = adw::AlertDialog::new(Some(&heading), None);
        question.add_response("cancel", self.text("action.cancel"));
        question.add_response("confirm", self.text("rules.remove"));
        question.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
        // Enter removes nothing: the answer that is ready is the harmless one.
        question.set_default_response(Some("cancel"));
        question.set_close_response("cancel");
        question.connect_response(None, {
            let this = Rc::clone(self);
            move |_, response| {
                if response != "confirm" {
                    return;
                }
                let mut document = this.state.borrow().document.clone();
                if document.remove(index) {
                    this.state.borrow_mut().selected = None;
                    this.save(document.text(), |_, _| {});
                }
            }
        });
        question.present(Some(button));
    }

    /// The routing mode is an instant choice: the core restarts a running engine on it and refuses what it cannot do,
    /// and the buttons go back to what the core holds.
    fn choose_routing(self: &Rc<Self>, mode: Routing) {
        self.ask(
            "set_routing_mode",
            json!({ "mode": mode.name() }),
            |this, answer| {
                match answer {
                    Ok(_) => say(&this.trouble, None),
                    Err(reason) => say(&this.trouble, Some(reason.as_str())),
                }
                this.load_routing();
            },
        );
    }

    fn choose_preset(self: &Rc<Self>, preset: Preset) {
        self.ask(
            Preset::SET,
            preset.args(),
            move |this, answer| match answer {
                Ok(_) => {
                    this.state.borrow_mut().preset = preset;
                    say(&this.dns_error, None);
                    this.draw_dns_choice();
                }
                Err(reason) => {
                    say(&this.dns_error, Some(reason.as_str()));
                    this.draw_dns_choice();
                }
            },
        );
    }

    /// Fake-IP is an instant switch: the core decides, and a refusal puts the switch back.
    fn toggle_fake_ip(self: &Rc<Self>, on: bool) {
        let mut custom = self.state.borrow().custom.clone();
        if custom.fake_ip == on {
            return;
        }
        custom.fake_ip = on;
        self.ask(
            CustomDns::SAVE,
            custom.args(),
            move |this, answer| match answer {
                Ok(_) => {
                    this.state.borrow_mut().custom.fake_ip = on;
                    say(&this.dns_error, None);
                }
                Err(reason) => {
                    say(
                        &this.dns_error,
                        Some(&dns_failure_text(this.language, &reason)),
                    );
                    this.draw_dns_text(false);
                }
            },
        );
    }

    fn save_custom(self: &Rc<Self>) {
        let custom = CustomDns {
            servers: text_of(&self.dns_servers),
            rules: text_of(&self.dns_rules),
            hosts: text_of(&self.dns_hosts),
            fake_ip: self.fake_ip.is_active(),
        };
        self.dns_saved.set_visible(false);
        self.ask(
            CustomDns::SAVE,
            custom.args(),
            move |this, answer| match answer {
                Ok(_) => {
                    this.state.borrow_mut().custom = custom;
                    say(&this.dns_error, None);
                    this.dns_saved.set_visible(true);
                }
                Err(reason) => say(
                    &this.dns_error,
                    Some(&dns_failure_text(this.language, &reason)),
                ),
            },
        );
    }

    /// Saves or removes a data list or a device name, and reads both lists again.
    fn change_data(self: &Rc<Self>, command: &'static str, args: Value) {
        self.ask(command, args, |this, answer| {
            match answer {
                Ok(_) => say(&this.data_error, None),
                Err(reason) => say(&this.data_error, Some(reason.as_str())),
            }
            this.load();
        });
    }

    // ---- Dialogs

    fn open_add(self: &Rc<Self>, parent: &gtk::Button) {
        let kind = combo(self.text("rules.field.kind"), &KINDS);
        let value = adw::EntryRow::new();
        value.set_title(self.text("rules.field.value"));
        let policy = combo(self.text("rules.field.policy"), &POLICIES);
        let group = adw::PreferencesGroup::new();
        group.add(&kind);
        group.add(&value);
        group.add(&policy);
        let problem = problem_label();
        let confirm = gtk::Button::with_label(self.text("rules.add.confirm"));
        confirm.add_css_class("suggested-action");
        confirm.set_halign(gtk::Align::End);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&group);
        form.append(&problem);
        form.append(&confirm);
        let dialog = dialog_of(self.text("rules.add.title"), &form, 420);
        let send = {
            let this = Rc::clone(self);
            let dialog = dialog.clone();
            let (kind, value, policy, problem) =
                (kind.clone(), value.clone(), policy.clone(), problem.clone());
            move || {
                let text = value.text().trim().to_owned();
                if text.is_empty() {
                    say(&problem, Some(this.text("rules.value.empty")));
                    return;
                }
                let (Some(kind), Some(policy)) = (
                    KINDS.get(kind.selected() as usize),
                    POLICIES.get(policy.selected() as usize),
                ) else {
                    return;
                };
                let mut document = this.state.borrow().document.clone();
                let after = this.state.borrow().selected;
                document.insert(after, Rule::new(kind, &text, policy));
                let (dialog, problem) = (dialog.clone(), problem.clone());
                this.save(document.text(), move |_, done| match done {
                    Ok(()) => {
                        dialog.close();
                    }
                    Err(reason) => say(&problem, Some(reason.as_str())),
                });
            }
        };
        confirm.connect_clicked({
            let send = send.clone();
            move |_| send()
        });
        value.connect_entry_activated(move |_| send());
        dialog.present(Some(parent));
    }

    fn open_edit(self: &Rc<Self>, parent: &gtk::Button) {
        let saved = self.state.borrow().saved.clone();
        let (scroller, view) = text_field("rules-my-rules", self.text("rules.my_rules"), 260);
        view.buffer().set_text(&saved);
        let note = quiet(self.text("rules.my_edit.note"));
        let problem = problem_label();
        let save = gtk::Button::with_label(self.text("rules.my_save"));
        save.set_widget_name("rules-my-save");
        save.add_css_class("suggested-action");
        save.set_sensitive(false);
        let revert = gtk::Button::with_label(self.text("rules.my_revert"));
        revert.set_widget_name("rules-my-revert");
        revert.set_sensitive(false);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&revert);
        buttons.append(&save);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&note);
        form.append(&scroller);
        form.append(&problem);
        form.append(&buttons);
        let dialog = dialog_of(self.text("rules.my_edit.title"), &form, 560);
        // What the core saved last: Save and Revert are for what differs from it.
        let base = Rc::new(RefCell::new(saved));
        view.buffer().connect_changed({
            let (view, save, revert, base) =
                (view.clone(), save.clone(), revert.clone(), Rc::clone(&base));
            move |_| {
                let changed = text_of(&view) != *base.borrow();
                save.set_sensitive(changed);
                revert.set_sensitive(changed);
            }
        });
        revert.connect_clicked({
            let (view, base, problem) = (view.clone(), Rc::clone(&base), problem.clone());
            move |_| {
                view.buffer().set_text(&base.borrow());
                say(&problem, None);
            }
        });
        save.connect_clicked({
            let this = Rc::clone(self);
            let (view, base, problem) = (view.clone(), Rc::clone(&base), problem.clone());
            move |_| {
                let text = text_of(&view);
                let (view, base, problem) = (view.clone(), Rc::clone(&base), problem.clone());
                this.save(text.clone(), move |_, done| match done {
                    Ok(()) => {
                        *base.borrow_mut() = text;
                        // Notifies the buffer's change handler, which turns the buttons off.
                        let again = text_of(&view);
                        view.buffer().set_text(&again);
                        say(&problem, None);
                    }
                    Err(reason) => say(&problem, Some(reason.as_str())),
                });
            }
        });
        dialog.present(Some(parent));
    }

    fn open_test(self: &Rc<Self>, parent: &gtk::Button) {
        let host = adw::EntryRow::new();
        host.set_title(self.text("rules.test_input"));
        host.set_widget_name("rules-test-input");
        let port = adw::EntryRow::new();
        port.set_title(self.text("rules.test.port"));
        port.set_input_purpose(gtk::InputPurpose::Digits);
        let protocol = combo(
            self.text("rules.test.protocol"),
            &[self.text("rules.test.tcp"), self.text("rules.test.udp")],
        );
        let process = adw::EntryRow::new();
        process.set_title(self.text("rules.test.process"));
        let group = adw::PreferencesGroup::new();
        group.add(&host);
        group.add(&port);
        group.add(&protocol);
        group.add(&process);
        let note = quiet(self.text("rules.test.note"));
        let run = gtk::Button::with_label(self.text("rules.test_run"));
        run.set_widget_name("rules-test-run");
        run.add_css_class("suggested-action");
        run.set_halign(gtk::Align::End);
        run.set_sensitive(false);
        let result_title = gtk::Label::new(Some(self.text("rules.test_result")));
        result_title.set_xalign(0.0);
        result_title.set_widget_name("rules-test-result");
        result_title.add_css_class("heading");
        let result = gtk::Label::new(None);
        result.set_xalign(0.0);
        result.set_wrap(true);
        result.set_selectable(true);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&note);
        form.append(&group);
        form.append(&run);
        form.append(&result_title);
        form.append(&result);
        let dialog = dialog_of(self.text("rules.test.title"), &form, 460);
        host.connect_changed({
            let run = run.clone();
            move |host| run.set_sensitive(!host.text().trim().is_empty())
        });
        let ask = {
            let this = Rc::clone(self);
            let (host, port, protocol, process, result) = (
                host.clone(),
                port.clone(),
                protocol.clone(),
                process.clone(),
                result.clone(),
            );
            move || {
                let draft = TestDraft {
                    host: host.text().to_string(),
                    port: port.text().to_string(),
                    udp: protocol.selected() == 1,
                    process: process.text().to_string(),
                };
                let (command, args) = match draft.request() {
                    Ok(request) => request,
                    Err(id) => {
                        result.remove_css_class("mesh-quiet");
                        result.add_css_class("error");
                        result.set_label(this.text(id));
                        return;
                    }
                };
                let result = result.clone();
                this.ask(command, args, move |this, answer| {
                    result.remove_css_class("error");
                    match answer {
                        Ok(answer) => {
                            result.set_label(&rules::read_test(&answer, this.language).join("\n"));
                        }
                        Err(reason) => {
                            result.add_css_class("error");
                            result.set_label(&reason);
                        }
                    }
                });
            }
        };
        run.connect_clicked({
            let ask = ask.clone();
            move |_| ask()
        });
        host.connect_entry_activated(move |_| ask());
        dialog.present(Some(parent));
    }

    /// A dialog of two entries and the button that sends them, for a data list or a device name.
    fn open_pair(
        self: &Rc<Self>,
        parent: &gtk::Button,
        title: &str,
        first: &str,
        second: &str,
        command: &'static str,
        keys: (&'static str, &'static str),
    ) {
        let one = adw::EntryRow::new();
        one.set_title(first);
        let two = adw::EntryRow::new();
        two.set_title(second);
        let group = adw::PreferencesGroup::new();
        group.add(&one);
        group.add(&two);
        let problem = problem_label();
        let confirm = gtk::Button::with_label(self.text("rules.add.confirm"));
        confirm.add_css_class("suggested-action");
        confirm.set_halign(gtk::Align::End);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&group);
        form.append(&problem);
        form.append(&confirm);
        let dialog = dialog_of(title, &form, 460);
        let send = {
            let this = Rc::clone(self);
            let dialog = dialog.clone();
            let (one, two, problem) = (one.clone(), two.clone(), problem.clone());
            move || {
                let (a, b) = (one.text().trim().to_owned(), two.text().trim().to_owned());
                if a.is_empty() || b.is_empty() {
                    say(&problem, Some(this.text("rules.value.empty")));
                    return;
                }
                let (dialog, problem) = (dialog.clone(), problem.clone());
                this.ask(
                    command,
                    json!({ keys.0: a, keys.1: b }),
                    move |this, answer| match answer {
                        Ok(_) => {
                            dialog.close();
                            say(&this.data_error, None);
                            this.load();
                        }
                        Err(reason) => say(&problem, Some(reason.as_str())),
                    },
                );
            }
        };
        confirm.connect_clicked({
            let send = send.clone();
            move |_| send()
        });
        two.connect_entry_activated(move |_| send());
        dialog.present(Some(parent));
    }

    fn open_data_add(self: &Rc<Self>, parent: &gtk::Button) {
        self.open_pair(
            parent,
            self.text("rules.data_list_add.title"),
            self.text("rules.data.name"),
            self.text("rules.data.url"),
            rules::SAVE_DATA_SOURCE,
            ("name", "url"),
        );
    }

    fn open_device_add(self: &Rc<Self>, parent: &gtk::Button) {
        self.open_pair(
            parent,
            self.text("rules.device_add.title"),
            self.text("rules.device.address"),
            self.text("rules.device.name"),
            rules::SAVE_DEVICE,
            ("address", "name"),
        );
    }
}
