//! The requests page: the table of captured HTTP requests with a filter, scopes and quick filters, and the inspector
//! on its right (summary, request, response, timeline with messages and frames, connection bytes). The core's own
//! `view.*` commands merge, filter and order the list ([`crate::capture`] reads the answers), so every window shows
//! the same list. The page asks for itself, and only while it is mapped.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use client_window::CoreLink;
use gtk::{gio, glib};
use serde_json::{json, Value};

use crate::activity_page::{ask, boxed_list, caption, local_offset, text_row, tone_class};
use crate::activity_page::{ASK_PATIENCE, SLOW_PATIENCE};
use crate::capture::{self, Exchange, Mode, Row, Side, Status};
use crate::overview::size;
use crate::overview_page::KeyValue;
use crate::Language;

mod feed;
mod inspector;
mod replay;

/// The rows asked for in one page of the core's list.
const PAGE: u64 = 500;
/// The columns of a table row, with whether each is written against the right edge.
const CELLS: [(&str, bool); 7] = [
    ("seq", false),
    ("method", false),
    ("status", false),
    ("host", false),
    ("path", false),
    ("size", true),
    ("duration", true),
];
/// The width of the inspector, in logical pixels.
const INSPECTOR: i32 = 356;

/// The width of the page's content from which the inspector sits beside the table, as on Windows; narrower, under it.
const SIDE_BY_SIDE: f64 = 1100.0;

/// The height of the inspector when it is under the table (as on Windows).
const INSPECTOR_HEIGHT: i32 = 260;
const TABS: [&str; 5] = ["overview", "request", "response", "timeline", "connection"];
const SCOPES: [&str; 4] = ["all", "active", "ended", "failed"];
/// The columns of the table that can order it, with the wording of their names.
const SORTABLE: [(&str, &str); 6] = [
    ("seq", "column.seq"),
    ("status", "column.status"),
    ("host", "column.host"),
    ("path", "column.path"),
    ("size", "column.size"),
    ("duration", "column.duration"),
];

/// A body of one side in the inspector.
struct BodyPanel {
    view: gtk::TextView,
    note: gtk::Label,
    mode: gtk::DropDown,
    save: gtk::Button,
    open: gtk::Button,
    bytes: RefCell<Vec<u8>>,
    side: RefCell<Option<Side>>,
    root: gtk::Box,
}

impl BodyPanel {
    fn new(language: Language, prefix: Option<&str>) -> Rc<Self> {
        let text = |id: &str| client_strings::text(language, id);
        let named = |id: &str| match prefix {
            Some(prefix) => format!("{prefix} {}", text(id)),
            None => text(id).to_owned(),
        };
        let view = gtk::TextView::new();
        view.set_editable(false);
        view.set_cursor_visible(false);
        view.set_monospace(true);
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_top_margin(8);
        view.set_bottom_margin(8);
        view.set_left_margin(8);
        view.set_right_margin(8);
        view.update_property(&[gtk::accessible::Property::Label(&named("requests.body"))]);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_min_content_height(160);
        scroller.set_max_content_height(260);
        scroller.set_propagate_natural_height(true);
        scroller.add_css_class("card");
        scroller.set_child(Some(&view));
        let note = caption();
        let mode = gtk::DropDown::from_strings(&[
            text("requests.body.mode.pretty"),
            text("requests.body.mode.raw"),
            text("requests.body.mode.hex"),
        ]);
        mode.update_property(&[gtk::accessible::Property::Label(&named(
            "requests.body.mode",
        ))]);
        let save = gtk::Button::with_label(text("requests.body_save"));
        let open = gtk::Button::with_label(text("requests.body_open"));
        if prefix.is_some() {
            save.update_property(&[gtk::accessible::Property::Label(&named(
                "requests.body_save",
            ))]);
            open.update_property(&[gtk::accessible::Property::Label(&named(
                "requests.body_open",
            ))]);
        }
        save.set_sensitive(false);
        open.set_sensitive(false);
        // The mode on its own line: the three together are wider than the inspector.
        mode.set_halign(gtk::Align::Start);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.append(&save);
        buttons.append(&open);
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 8);
        tools.append(&mode);
        tools.append(&buttons);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.append(&tools);
        root.append(&scroller);
        root.append(&note);
        let panel = Rc::new(Self {
            view,
            note,
            mode,
            save,
            open,
            bytes: RefCell::new(Vec::new()),
            side: RefCell::new(None),
            root,
        });
        panel.mode.connect_selected_notify({
            let panel = Rc::downgrade(&panel);
            move |_| {
                if let Some(panel) = panel.upgrade() {
                    panel.draw();
                }
            }
        });
        panel
    }

    fn mode(&self) -> Mode {
        match self.mode.selected() {
            1 => Mode::Raw,
            2 => Mode::Hex,
            _ => Mode::Pretty,
        }
    }

    fn draw(&self) {
        let bytes = self.bytes.borrow();
        self.view
            .buffer()
            .set_text(&capture::show(&bytes, self.mode()));
        self.save.set_sensitive(!bytes.is_empty());
        self.open.set_sensitive(!bytes.is_empty());
    }

    fn show(&self, bytes: Vec<u8>, note: Option<String>, empty: &str, side: Option<Side>) {
        *self.bytes.borrow_mut() = bytes;
        *self.side.borrow_mut() = side;
        if self.bytes.borrow().is_empty() {
            self.view.buffer().set_text(empty);
            self.save.set_sensitive(false);
            self.open.set_sensitive(false);
        } else {
            self.draw();
        }
        self.note.set_label(note.as_deref().unwrap_or_default());
        self.note.set_visible(note.is_some());
    }
}

struct Inner {
    language: Language,
    link: Arc<CoreLink>,
    // The toolbar
    scopes: Vec<gtk::ToggleButton>,
    quick: Vec<gtk::ToggleButton>,
    search: gtk::SearchEntry,
    pause: gtk::Button,
    clear: gtk::Button,
    replay: gtk::Button,
    more_curl: gtk::Button,
    more_popover: gtk::Popover,
    inspector_toggle: gtk::ToggleButton,
    notice: gtk::Label,
    // The table
    list: gtk::ListView,
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    placeholder: gtk::Label,
    /// The rows the store holds now, in order.
    drawn: RefCell<Vec<Row>>,
    headers: Vec<(&'static str, gtk::Button)>,
    count: gtk::Label,
    shown: RefCell<Vec<Row>>,
    // The feed
    rows: RefCell<Value>,
    next_seq: Cell<u64>,
    next_rev: Cell<Option<u64>>,
    filter: RefCell<String>,
    scope: Cell<usize>,
    by: Cell<usize>,
    descending: Cell<bool>,
    capture: Cell<Status>,
    polling: Cell<bool>,
    again: Cell<bool>,
    syncing: Cell<bool>,
    // The inspector
    inspector: gtk::Box,
    tabs: Vec<gtk::ToggleButton>,
    stack: gtk::Stack,
    heading: gtk::Label,
    line: gtk::Label,
    select: gtk::Label,
    fields: gtk::ListBox,
    decrypt: gtk::Button,
    request_headers: gtk::ListBox,
    response_headers: gtk::ListBox,
    request_body: Rc<BodyPanel>,
    response_body: Rc<BodyPanel>,
    timeline: gtk::ListBox,
    siblings: gtk::ListBox,
    messages: gtk::ListBox,
    frames: gtk::ListBox,
    totals: gtk::Label,
    raw: gtk::TextView,
    selected: RefCell<Option<Row>>,
    exchange: RefCell<Option<Exchange>>,
    epoch: Cell<u64>,
}

pub struct RequestsPage {
    root: gtk::Box,
}

fn toggle(label: &str) -> gtk::ToggleButton {
    gtk::ToggleButton::with_label(label)
}

fn linked(name: &str, buttons: &[&gtk::ToggleButton]) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    line.add_css_class("linked");
    line.set_accessible_role(gtk::AccessibleRole::Group);
    line.update_property(&[gtk::accessible::Property::Label(name)]);
    for button in buttons {
        line.append(*button);
    }
    line
}

impl RequestsPage {
    pub fn new(language: Language, link: Arc<CoreLink>) -> Self {
        let text = |id: &str| client_strings::text(language, id);

        // ---- the toolbar
        let scopes: Vec<gtk::ToggleButton> = SCOPES
            .iter()
            .map(|scope| toggle(text(&format!("requests.scope.{scope}"))))
            .collect();
        for button in scopes.iter().skip(1) {
            button.set_group(Some(&scopes[0]));
        }
        scopes[0].set_active(true);
        let scope_box = linked(text("requests.scope"), &scopes.iter().collect::<Vec<_>>());
        let pause = gtk::Button::from_icon_name("media-playback-pause-symbolic");
        pause.set_tooltip_text(Some(text("requests.pause")));
        pause.update_property(&[gtk::accessible::Property::Label(text("requests.pause"))]);
        let clear = gtk::Button::from_icon_name("user-trash-symbolic");
        clear.set_tooltip_text(Some(text("requests.clear")));
        clear.update_property(&[gtk::accessible::Property::Label(text("requests.clear"))]);
        let replay = gtk::Button::from_icon_name("media-playlist-repeat-symbolic");
        replay.set_tooltip_text(Some(text("requests.replay")));
        replay.update_property(&[
            gtk::accessible::Property::Label(text("requests.replay")),
            gtk::accessible::Property::Description("Ctrl+R"),
        ]);
        replay.set_sensitive(false);
        let more_popover = gtk::Popover::new();
        let more = gtk::MenuButton::new();
        more.set_icon_name("view-more-symbolic");
        more.set_popover(Some(&more_popover));
        more.set_tooltip_text(Some(text("requests.more")));
        more.update_property(&[gtk::accessible::Property::Label(text("requests.more"))]);
        let more_curl = gtk::Button::with_label(text("requests.export_curl"));
        more_curl.set_sensitive(false);
        let inspector_toggle = gtk::ToggleButton::new();
        inspector_toggle.set_icon_name("sidebar-show-right-symbolic");
        inspector_toggle.set_active(true);
        inspector_toggle.set_tooltip_text(Some(text("requests.inspector_toggle")));
        inspector_toggle.update_property(&[gtk::accessible::Property::Label(text(
            "requests.inspector_toggle",
        ))]);
        let search = gtk::SearchEntry::new();
        search.set_hexpand(true);
        search.set_width_chars(1);
        search.set_placeholder_text(Some(text("requests.filter")));
        search.update_property(&[gtk::accessible::Property::Label(text("requests.filter"))]);
        // The search and the tools are one row, the scope under it: together they were wider than a narrow window, and the
        // widest page sets the minimum width of the page stack.
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.append(&search);
        bar.append(&replay);
        bar.append(&pause);
        bar.append(&clear);
        bar.append(&more);
        bar.append(&inspector_toggle);

        let quick: Vec<gtk::ToggleButton> = capture::QUICK
            .iter()
            .map(|id| toggle(text(&format!("requests.quick.{id}"))))
            .collect();
        let quick_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        // A plain box is a generic, unnamed node to assistive technology; as a group it carries its name.
        quick_box.set_accessible_role(gtk::AccessibleRole::Group);
        quick_box.update_property(&[gtk::accessible::Property::Label(text(
            "requests.quick_filter",
        ))]);
        for button in &quick {
            button.add_css_class("chip");
            quick_box.append(button);
        }
        // The chips scroll sideways in a window narrower than they are, rather than widening the page.
        let quick_scroller = gtk::ScrolledWindow::new();
        quick_scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        quick_scroller.set_child(Some(&quick_box));
        let notice = caption();
        notice.set_selectable(true);
        // Hidden until there is something to say, so that it leaves no gap above the table.
        notice.set_visible(false);

        // ---- the table
        let mut headers = Vec::new();
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.set_margin_start(12);
        head.set_margin_end(12);
        for (index, (id, wording)) in SORTABLE.iter().enumerate() {
            let button = gtk::Button::with_label(text(wording));
            button.set_halign(gtk::Align::Start);
            button.add_css_class("flat");
            button.add_css_class("caption");
            let name = client_strings::format(language, "requests.sort", &[text(wording)]);
            button.update_property(&[gtk::accessible::Property::Label(&name)]);
            Self::size_column(&button, id);
            head.append(&button);
            if index == 0 {
                let method = gtk::Label::new(Some(text("column.method")));
                method.set_xalign(0.0);
                // As the other headers: a caption in the text colour, set in by the padding of their buttons.
                method.add_css_class("caption");
                method.add_css_class("anx-header");
                method.set_margin_start(12);
                Self::size_column(&method, "method");
                head.append(&method);
            }
            headers.push((*id, button));
        }
        // A virtualised list: only the rows near the viewport exist as widgets, so the whole live list is shown.
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, object| {
            if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
                item.set_child(Some(&Inner::build_row()));
            }
        });
        factory.connect_bind(|_, object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            if let (Some(line), Some(boxed)) = (
                item.child().and_downcast::<gtk::Box>(),
                item.item().and_downcast::<glib::BoxedAnyObject>(),
            ) {
                let row = boxed.borrow::<Row>().clone();
                Inner::fill_row(&line, &row);
            }
        });
        let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
        list.add_css_class("rich-list");
        list.update_property(&[
            gtk::accessible::Property::Label(text("requests.table")),
            gtk::accessible::Property::Description(text("requests.table.keys")),
        ]);
        let placeholder = caption();
        placeholder.set_margin_top(24);
        placeholder.set_margin_bottom(24);
        placeholder.set_halign(gtk::Align::Center);
        placeholder.set_valign(gtk::Align::Start);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&list));
        // The keys that move between requests are said on the group around the list as well as on the list: the
        // description of a list is not always handed on to the accessibility bus, that of a group is.
        let table_group = gtk::Box::new(gtk::Orientation::Vertical, 0);
        table_group.set_vexpand(true);
        table_group.set_accessible_role(gtk::AccessibleRole::Group);
        table_group.update_property(&[
            gtk::accessible::Property::Label(text("requests.table")),
            gtk::accessible::Property::Description(text("requests.table.keys")),
        ]);
        table_group.append(&scroller);
        // The line that says why the list is empty lies over the list, which stays in the tree.
        placeholder.set_can_target(false);
        let table_stack = gtk::Overlay::new();
        table_stack.set_vexpand(true);
        table_stack.set_child(Some(&table_group));
        table_stack.add_overlay(&placeholder);
        let count = gtk::Label::new(None);
        count.set_xalign(0.0);
        count.add_css_class("caption");
        count.add_css_class("mesh-quiet");
        // A label's accessible name is always its text ("12 / 40 requests"), so the name the parity manifest knows
        // it by sits on a group around it, as for the quick filters.
        // Nothing to say yet: the label takes no room until it has text, and the group stays in the tree.
        count.set_visible(false);
        count.set_margin_bottom(6);
        let count_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        count_box.set_accessible_role(gtk::AccessibleRole::Group);
        count_box.update_property(&[gtk::accessible::Property::Label(text("requests.count"))]);
        count_box.append(&count);
        let table = gtk::Box::new(gtk::Orientation::Vertical, 0);
        table.set_hexpand(true);
        // The same gap on the table's side of the divider (none when the inspector is under the table).
        table.set_margin_end(16);
        // The header and the rows have columns of fixed widths, which together are wider than a narrow window: they
        // scroll sideways as one, and the page is not as wide as the table's columns.
        // The rounded card is the list and nothing else (its corners are the list's corners); the header stands over it
        // and scrolls sideways with it, on the same adjustment.
        let table_scroller = gtk::ScrolledWindow::new();
        table_scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        table_scroller.set_min_content_width(0);
        table_scroller.set_vexpand(true);
        table_scroller.set_child(Some(&table_stack));
        let head_scroller = gtk::ScrolledWindow::new();
        head_scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        head_scroller.set_min_content_width(0);
        head_scroller.set_hadjustment(Some(&table_scroller.hadjustment()));
        head_scroller.set_child(Some(&head));
        head.set_margin_bottom(4);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("anx-table-card");
        card.set_overflow(gtk::Overflow::Hidden);
        card.set_vexpand(true);
        card.append(&table_scroller);
        // The count sits directly above the header, as on Windows.
        table.append(&count_box);
        table.append(&head_scroller);
        table.append(&card);

        // ---- the inspector
        let heading = gtk::Label::new(None);
        heading.set_xalign(0.0);
        heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        heading.add_css_class("heading");
        // Empty until a request is chosen: neither takes room before that.
        heading.set_visible(false);
        let line = caption();
        line.set_visible(false);
        line.set_ellipsize(gtk::pango::EllipsizeMode::End);
        line.set_wrap(false);
        let tabs: Vec<gtk::ToggleButton> = TABS
            .iter()
            .map(|tab| toggle(text(&format!("requests.tab.{tab}"))))
            .collect();
        for button in tabs.iter().skip(1) {
            button.set_group(Some(&tabs[0]));
        }
        tabs[0].set_active(true);
        // The tabs are one linked row, the same segmented control and text size as the scopes.
        let tab_scroller = linked(
            text("requests.inspector_tabs"),
            &tabs.iter().collect::<Vec<_>>(),
        );
        tab_scroller.set_halign(gtk::Align::Start);
        let stack = gtk::Stack::new();
        // Only the tab in view sets the width of the inspector.
        stack.set_hhomogeneous(false);

        let select = caption();
        select.set_label(text("requests.select"));
        let fields = gtk::ListBox::new();
        fields.set_selection_mode(gtk::SelectionMode::None);
        fields.add_css_class("boxed-list");
        let decrypt = gtk::Button::with_label(text("requests.decrypt_host"));
        decrypt.set_halign(gtk::Align::Start);
        decrypt.set_sensitive(false);
        let summary = gtk::Box::new(gtk::Orientation::Vertical, 8);
        summary.append(&select);
        summary.append(&fields);
        summary.append(&decrypt);

        let section = |title: &str, list: &gtk::ListBox, named: bool| {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
            column.append(&crate::activity_page::heading(title, named));
            column.append(list);
            column
        };
        let request_headers = boxed_list("");
        let response_headers = boxed_list("");
        let request_body = BodyPanel::new(language, Some(text("requests.tab.request")));
        let response_body = BodyPanel::new(language, None);
        let request_panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
        request_panel.append(&section(text("requests.headers"), &request_headers, true));
        request_panel.append(&request_body.root);
        let response_panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
        response_panel.append(&section(text("requests.headers"), &response_headers, true));
        response_panel.append(&response_body.root);

        let timeline = boxed_list(text("requests.timeline"));
        let siblings = boxed_list(text("requests.timeline.siblings"));
        let messages = boxed_list(text("requests.messages"));
        let frames = boxed_list(text("requests.frames"));
        let timeline_panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
        timeline_panel.append(&section(text("requests.timeline"), &timeline, false));
        timeline_panel.append(&section(
            text("requests.timeline.siblings"),
            &siblings,
            false,
        ));
        timeline_panel.append(&section(text("requests.messages"), &messages, false));
        timeline_panel.append(&section(text("requests.frames"), &frames, false));

        let totals = caption();
        let raw = gtk::TextView::new();
        raw.set_editable(false);
        raw.set_cursor_visible(false);
        raw.set_monospace(true);
        raw.set_wrap_mode(gtk::WrapMode::Char);
        raw.set_top_margin(8);
        raw.set_bottom_margin(8);
        raw.set_left_margin(8);
        raw.set_right_margin(8);
        // The name sits on the text view itself, as the body's does (the body view is found by its name in the tree; a
        // group around a scroller was not).
        raw.update_property(&[gtk::accessible::Property::Label(text(
            "requests.connection_raw",
        ))]);
        let raw_scroller = gtk::ScrolledWindow::new();
        raw_scroller.set_min_content_height(200);
        raw_scroller.set_max_content_height(360);
        raw_scroller.set_propagate_natural_height(true);
        raw_scroller.add_css_class("card");
        raw_scroller.set_child(Some(&raw));
        let connection_panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
        connection_panel.append(&totals);
        connection_panel.append(&raw_scroller);

        for (tab, panel) in TABS.iter().zip([
            &summary,
            &request_panel,
            &response_panel,
            &timeline_panel,
            &connection_panel,
        ]) {
            panel.set_margin_top(8);
            panel.set_margin_bottom(12);
            panel.set_margin_start(0);
            panel.set_margin_end(0);
            let scroller = gtk::ScrolledWindow::new();
            scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
            scroller.set_vexpand(true);
            scroller.set_child(Some(panel));
            stack.add_named(&scroller, Some(tab));
        }
        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 8);
        inspector.set_width_request(INSPECTOR);
        // The page margin between the divider and the inspector's content; the tab strip and the panels share it.
        inspector.set_margin_start(16);
        inspector.set_accessible_role(gtk::AccessibleRole::Group);
        inspector.update_property(&[gtk::accessible::Property::Label(text("requests.inspector"))]);
        inspector.append(&heading);
        inspector.append(&line);
        inspector.append(&tab_scroller);
        inspector.append(&stack);

        // Neither side sets the width of the page. Side by side, the inspector keeps its width and the table takes the rest;
        // narrower than `SIDE_BY_SIDE` (as on Windows) the inspector sits under the table.
        let body = gtk::Paned::new(gtk::Orientation::Horizontal);
        body.set_vexpand(true);
        body.set_wide_handle(true);
        body.add_css_class("anx-split");
        body.set_start_child(Some(&table));
        body.set_end_child(Some(&inspector));
        body.set_resize_start_child(true);
        body.set_resize_end_child(false);
        body.set_shrink_start_child(true);
        body.set_shrink_end_child(false);
        // Far past the end: the end child keeps its own size and the table takes the rest, whichever way they are split.
        body.set_position(100_000);
        body.connect_orientation_notify(|body| body.set_position(100_000));
        let beside = adw::BreakpointBin::new();
        beside.set_width_request(280);
        beside.set_height_request(200);
        beside.set_vexpand(true);
        beside.set_child(Some(&body));
        let under = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            SIDE_BY_SIDE,
            adw::LengthUnit::Px,
        ));
        under.add_setter(
            &body,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        under.add_setter(&inspector, "width-request", Some(&(-1i32).to_value()));
        under.add_setter(
            &inspector,
            "height-request",
            Some(&INSPECTOR_HEIGHT.to_value()),
        );
        under.add_setter(&inspector, "margin-start", Some(&0i32.to_value()));
        // Under the table, the same 16 px below the divider as elsewhere on the page.
        under.add_setter(&inspector, "margin-top", Some(&16i32.to_value()));
        under.add_setter(&table, "margin-end", Some(&0i32.to_value()));
        beside.add_breakpoint(under);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        root.set_margin_start(16);
        root.set_margin_end(16);
        // A row of several controls scrolls sideways in a window narrower than it is, rather than widening the page.
        let bar_scroller = gtk::ScrolledWindow::new();
        bar_scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        bar_scroller.set_child(Some(&bar));
        root.append(&bar_scroller);
        scope_box.set_halign(gtk::Align::Start);
        let scope_scroller = gtk::ScrolledWindow::new();
        scope_scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        scope_scroller.set_child(Some(&scope_box));
        root.append(&scope_scroller);
        root.append(&quick_scroller);
        root.append(&notice);
        root.append(&beside);

        let inner = Rc::new(Inner {
            language,
            link,
            scopes,
            quick,
            search,
            pause,
            clear,
            replay,
            more_curl,
            more_popover,
            inspector_toggle,
            notice,
            list,
            store,
            selection,
            placeholder,
            drawn: RefCell::new(Vec::new()),
            headers,
            count,
            shown: RefCell::new(Vec::new()),
            rows: RefCell::new(json!([])),
            next_seq: Cell::new(0),
            next_rev: Cell::new(None),
            filter: RefCell::new(String::new()),
            scope: Cell::new(0),
            by: Cell::new(0),
            descending: Cell::new(false),
            capture: Cell::new(Status::default()),
            polling: Cell::new(false),
            again: Cell::new(false),
            syncing: Cell::new(false),
            inspector,
            tabs,
            stack,
            heading,
            line,
            select,
            fields,
            decrypt,
            request_headers,
            response_headers,
            request_body,
            response_body,
            timeline,
            siblings,
            messages,
            frames,
            totals,
            raw,
            selected: RefCell::new(None),
            exchange: RefCell::new(None),
            epoch: Cell::new(0),
        });
        inner.placeholder.set_label(inner.text("requests.empty"));
        inner.connect(&more);
        inner.mark_sorted();

        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>r"),
            Some(gtk::CallbackAction::new({
                let inner = Rc::downgrade(&inner);
                move |_, _| {
                    if let Some(inner) = inner.upgrade() {
                        if inner.replay.is_sensitive() {
                            inner.open_replay();
                        }
                    }
                    glib::Propagation::Stop
                }
            })),
        ));
        root.add_controller(shortcuts);

        let weak = Rc::downgrade(&inner);
        root.connect_map({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.filter_changed();
                }
            }
        });
        // The timer owns the page's state: every signal handler holds it weakly, and `Self` keeps only the
        // widget, so without this strong reference the state is dropped when `new` returns and no handler of the
        // page does anything. The timer stops, and lets the state go, once the page's widget is gone.
        glib::timeout_add_seconds_local(1, {
            let root = root.downgrade();
            let inner = Rc::clone(&inner);
            move || {
                let Some(root) = root.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if root.is_mapped() {
                    inner.poll(false);
                }
                glib::ControlFlow::Continue
            }
        });
        Self { root }
    }

    /// The width of the column `column` of the table, for the header and for every row.
    fn size_column(widget: &impl IsA<gtk::Widget>, column: &str) {
        match column {
            "seq" => widget.set_width_request(44),
            "method" => widget.set_width_request(52),
            "status" => widget.set_width_request(44),
            "host" => widget.set_width_request(100),
            "path" => {
                // The column that takes the rest has a width of its own, so that a narrow table scrolls instead of clipping it.
                widget.set_width_request(160);
                widget.set_hexpand(true);
            }
            _ => widget.set_width_request(64),
        }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::Box {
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

    fn say(&self, line: &str) {
        self.notice.set_label(line);
        self.notice.set_visible(!line.is_empty());
    }

    fn connect(self: &Rc<Self>, more: &gtk::MenuButton) {
        let weak = Rc::downgrade(self);
        let run = |weak: &std::rc::Weak<Self>, act: fn(&Rc<Self>)| {
            let weak = weak.clone();
            move || {
                if let Some(inner) = weak.upgrade() {
                    act(&inner);
                }
            }
        };
        for (index, button) in self.scopes.iter().enumerate() {
            button.connect_toggled({
                let weak = weak.clone();
                move |button| {
                    if let Some(inner) = weak.upgrade() {
                        if button.is_active() && inner.scope.get() != index {
                            inner.scope.set(index);
                            inner.draw();
                        }
                    }
                }
            });
        }
        for button in &self.quick {
            button.connect_toggled({
                let again = run(&weak, Self::filter_changed);
                move |_| again()
            });
        }
        self.search.connect_search_changed({
            let again = run(&weak, Self::filter_changed);
            move |_| again()
        });
        self.pause.connect_clicked({
            let act = run(&weak, Self::toggle_capture);
            move |_| act()
        });
        self.clear.connect_clicked({
            let act = run(&weak, Self::clear_capture);
            move |_| act()
        });
        self.replay.connect_clicked({
            let act = run(&weak, Self::open_replay);
            move |_| act()
        });
        self.decrypt.connect_clicked({
            let act = run(&weak, Self::decrypt_host);
            move |_| act()
        });
        self.more_curl.connect_clicked({
            let act = run(&weak, Self::export_curl);
            move |_| act()
        });
        self.inspector_toggle.connect_toggled({
            let weak = weak.clone();
            move |button| {
                if let Some(inner) = weak.upgrade() {
                    inner.inspector.set_visible(button.is_active());
                }
            }
        });
        for (index, button) in self.tabs.iter().enumerate() {
            button.connect_toggled({
                let weak = weak.clone();
                move |button| {
                    if let Some(inner) = weak.upgrade() {
                        if button.is_active() {
                            inner.stack.set_visible_child_name(TABS[index]);
                            if index >= 3 {
                                inner.load_connection();
                            }
                        }
                    }
                }
            });
        }
        // The column names order the table; so do the items of the more menu, which a keyboard reaches.
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for (index, (_, wording)) in SORTABLE.iter().enumerate() {
            let name = self.format("requests.sort", &[self.text(wording)]);
            let item = gtk::Button::with_label(&name);
            item.add_css_class("flat");
            item.connect_clicked({
                let weak = weak.clone();
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        inner.more_popover.popdown();
                        inner.sort_by(index);
                    }
                }
            });
            menu.append(&item);
            let header = &self.headers[index].1;
            header.connect_clicked({
                let weak = weak.clone();
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        inner.sort_by(index);
                    }
                }
            });
        }
        self.more_curl.add_css_class("flat");
        menu.append(&self.more_curl);
        self.more_popover.set_child(Some(&menu));
        let _ = more;
        for panel in [&self.request_body, &self.response_body] {
            for (button, open) in [(&panel.save, false), (&panel.open, true)] {
                button.connect_clicked({
                    let weak = weak.clone();
                    let panel = Rc::clone(panel);
                    move |_| {
                        if let Some(inner) = weak.upgrade() {
                            inner.save_body(&panel, open);
                        }
                    }
                });
            }
        }
        self.selection.connect_selection_changed({
            let weak = weak.clone();
            move |selection, _, _| {
                if let Some(inner) = weak.upgrade() {
                    if !inner.syncing.get() {
                        let at = selection.selected();
                        let at = (at != gtk::INVALID_LIST_POSITION).then_some(at as usize);
                        inner.select_at(at);
                    }
                }
            }
        });
        // j and k move to the next and the previous request.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, state| {
                if !state.is_empty() {
                    return glib::Propagation::Proceed;
                }
                let step: i32 = match key {
                    gtk::gdk::Key::j => 1,
                    gtk::gdk::Key::k => -1,
                    _ => return glib::Propagation::Proceed,
                };
                if let Some(inner) = weak.upgrade() {
                    inner.step(step);
                }
                glib::Propagation::Stop
            }
        });
        self.list.add_controller(keys);
    }

    fn step(&self, by: i32) {
        let count = self.store.n_items() as i64;
        if count == 0 {
            return;
        }
        let at = self.selection.selected();
        let current = if at == gtk::INVALID_LIST_POSITION {
            -1
        } else {
            i64::from(at)
        };
        let next = (current + i64::from(by)).clamp(0, count - 1) as u32;
        if next != at {
            self.selection.set_selected(next);
        }
        self.list.scroll_to(next, gtk::ListScrollFlags::FOCUS, None);
    }

    fn mark_sorted(&self) {
        let arrow = if self.descending.get() {
            " ↓"
        } else {
            " ↑"
        };
        for (index, (_, button)) in self.headers.iter().enumerate() {
            let name = self.text(SORTABLE[index].1);
            if index == self.by.get() {
                button.set_label(&format!("{name}{arrow}"));
            } else {
                button.set_label(name);
            }
        }
    }

    fn sort_by(self: &Rc<Self>, index: usize) {
        if self.by.get() == index {
            self.descending.set(!self.descending.get());
        } else {
            self.by.set(index);
            self.descending.set(false);
        }
        self.mark_sorted();
        self.poll(true);
    }
}
