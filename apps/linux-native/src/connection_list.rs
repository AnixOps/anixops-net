//! The open connections' widgets: a dialog over the overview page with a search, the count, "close all" and
//! one row per connection with the button that opens its route decision and the one that closes it. What the
//! rows say is decided in [`crate::connections`]; this only draws it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use adw::prelude::*;
use gtk::glib;

use crate::connections::{Decision, Kind, Row, Shown};
use crate::optical::OpticalBox;
use crate::Language;

/// The names of the two things the dialog can hold under its search.
const LIST: &str = "list";
const NOTICE: &str = "notice";

/// What the user asked for in the dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// The dialog was opened: what it lists is to be asked for.
    Opened,
    /// The search holds this now.
    Search(String),
    /// Close the connection with this id.
    Close(u64),
    /// Close every open connection.
    CloseAll,
    /// The dialog was closed.
    Closed,
}

/// One connection's two rows in the open dialog.
struct Line {
    id: u64,
    widget: gtk::ListBoxRow,
    /// The row directly after `widget`, shown while the connection is opened.
    detail: gtk::ListBoxRow,
    title: gtk::Label,
    subtitle: gtk::Label,
    toggle: gtk::ToggleButton,
    close: gtk::Button,
    /// What `detail` holds, its heading (which stays), and the box that centres its text.
    decision: gtk::Box,
    heading: gtk::Label,
    centred: OpticalBox,
    drawn: Option<Decision>,
}

/// The dialog while it is shown.
struct Open {
    search: gtk::SearchEntry,
    count: gtk::Label,
    close_all: gtk::Button,
    stack: gtk::Stack,
    notice: adw::StatusPage,
    list: gtk::ListBox,
    lines: Vec<Line>,
}

pub struct ConnectionList {
    language: Language,
    /// For the form that sends a connection to a test server.
    link: Arc<client_window::CoreLink>,
    wished: Rc<dyn Fn(Wish)>,
    /// The list as it is known now, whether or not the dialog is shown.
    shown: RefCell<Option<Shown>>,
    open: Rc<RefCell<Option<Open>>>,
    /// Set by a screenshot that is to show the first row opened; holds its waiting flag.
    reveal: RefCell<Option<Arc<AtomicBool>>>,
}

impl ConnectionList {
    /// `wished` is called with what the user asks for in the dialog.
    pub fn new(
        language: Language,
        link: Arc<client_window::CoreLink>,
        wished: impl Fn(Wish) + 'static,
    ) -> Self {
        Self {
            language,
            link,
            wished: Rc::new(wished),
            shown: RefCell::new(None),
            open: Rc::new(RefCell::new(None)),
            reveal: RefCell::new(None),
        }
    }

    /// Draws what is known now, also into the dialog when it is shown. `None` while the core has not said.
    pub fn show(&self, shown: Option<&Shown>) {
        if self.shown.borrow().as_ref() == shown {
            return;
        }
        *self.shown.borrow_mut() = shown.cloned();
        if let Some(open) = self.open.borrow_mut().as_mut() {
            self.sync(open);
        }
    }

    /// Opens the first row's route decision as soon as there is a row, and then clears `waiting`
    /// (`--show connection-decision`).
    pub fn reveal_first_decision(&self, waiting: Arc<AtomicBool>) {
        *self.reveal.borrow_mut() = Some(waiting);
    }

    /// Shows the dialog over the window `parent` is in, unless it is shown already.
    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        if self.open.borrow().is_some() {
            return;
        }
        let text = |id: &str| client_strings::text(self.language, id);

        let search = gtk::SearchEntry::new();
        search.set_widget_name("search");
        search.set_hexpand(true);
        search.set_placeholder_text(Some(text("connections.search")));
        search.update_property(&[gtk::accessible::Property::Label(text("connections.search"))]);
        search.connect_search_changed({
            let wished = Rc::clone(&self.wished);
            move |search| wished(Wish::Search(search.text().to_string()))
        });
        let close_all = gtk::Button::with_label(text("connections.close_all"));
        close_all.set_widget_name("close-all");
        close_all.connect_clicked({
            let wished = Rc::clone(&self.wished);
            move |_| wished(Wish::CloseAll)
        });
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        tools.append(&search);
        tools.append(&close_all);
        let count = gtk::Label::new(None);
        count.set_widget_name("count");
        count.set_xalign(0.0);
        count.add_css_class("mesh-quiet");
        count.add_css_class("caption");

        let list = gtk::ListBox::new();
        list.set_widget_name("connections");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_valign(gtk::Align::Start);
        list.update_property(&[gtk::accessible::Property::Label(text(
            "overview.connections",
        ))]);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&list));
        let notice = adw::StatusPage::new();
        notice.set_icon_name(Some("network-transmit-receive-symbolic"));
        notice.set_vexpand(true);
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some(LIST));
        stack.add_named(&notice, Some(NOTICE));

        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.append(&tools);
        content.append(&count);
        content.append(&stack);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&content));
        let dialog = adw::Dialog::new();
        dialog.set_title(text("overview.connections"));
        dialog.set_content_width(640);
        dialog.set_content_height(520);
        dialog.set_child(Some(&view));
        dialog.connect_closed({
            let open = Rc::clone(&self.open);
            let wished = Rc::clone(&self.wished);
            move |_| {
                open.borrow_mut().take();
                wished(Wish::Closed);
            }
        });

        let mut open = Open {
            search,
            count,
            close_all,
            stack,
            notice,
            list,
            lines: Vec::new(),
        };
        self.sync(&mut open);
        *self.open.borrow_mut() = Some(open);
        dialog.present(Some(parent));
        (self.wished)(Wish::Opened);
    }

    /// Makes the open dialog show [`Self::shown`]. The same connections in the same order keep their rows,
    /// so that the keyboard focus stays where it was while the numbers change.
    fn sync(&self, open: &mut Open) {
        let shown = self.shown.borrow();
        let Some(shown) = shown.as_ref() else {
            // The core has not said yet: nothing to search or close, and no sentence about it either.
            open.count.set_label("");
            open.search.set_sensitive(false);
            open.close_all.set_sensitive(false);
            open.notice.set_description(None);
            open.stack.set_visible_child_name(NOTICE);
            return;
        };
        self.arrange(open, &shown.rows);
        for (line, row) in open.lines.iter_mut().zip(shown.rows.iter()) {
            line.title.set_label(&row.title);
            line.subtitle.set_label(&row.details);
            line.close.set_sensitive(row.enabled);
            line.widget
                .update_property(&[gtk::accessible::Property::Label(&row.title)]);
            if line.drawn.as_ref() != Some(&row.decision) {
                self.draw_decision(line, &row.decision);
                line.drawn = Some(row.decision.clone());
            }
        }
        if let Some(first) = open.lines.first() {
            if let Some(waiting) = self.reveal.borrow_mut().take() {
                first.toggle.set_active(true);
                waiting.store(false, Ordering::SeqCst);
            }
        }
        open.count.set_label(&shown.count);
        // The search stays usable while it leaves nothing, so that it can be changed.
        open.search
            .set_sensitive(shown.can_search || !open.search.text().is_empty());
        open.close_all.set_sensitive(shown.can_close_all);
        match &shown.notice {
            Some(notice) => {
                open.notice
                    .set_description(Some(glib::markup_escape_text(notice).as_str()));
                open.stack.set_visible_child_name(NOTICE);
            }
            None => open.stack.set_visible_child_name(LIST),
        }
    }

    /// Makes the list hold one line per row, in the rows' order: a line is its header row and, directly after
    /// it, its decision row, so line `at` is at list indexes `2 * at` and `2 * at + 1`. A connection that stays
    /// keeps its widgets, so that it stays open and the keyboard focus stays where it was while others come and
    /// go.
    fn arrange(&self, open: &mut Open, rows: &[Row]) {
        let list = &open.list;
        let remove = |line: &Line| {
            list.remove(&line.widget);
            list.remove(&line.detail);
        };
        open.lines.retain(|line| {
            let stays = rows.iter().any(|row| row.id == line.id);
            if !stays {
                remove(line);
            }
            stays
        });
        for (at, row) in rows.iter().enumerate() {
            if open.lines.get(at).is_some_and(|line| line.id == row.id) {
                continue;
            }
            let line = match open.lines.iter().position(|line| line.id == row.id) {
                Some(found) => {
                    let line = open.lines.remove(found);
                    remove(&line);
                    line
                }
                None => self.line(row),
            };
            let index = i32::try_from(2 * at).unwrap_or(-1);
            list.insert(&line.widget, index);
            list.insert(&line.detail, if index < 0 { -1 } else { index + 1 });
            open.lines.insert(at, line);
        }
    }

    /// Makes one connection's rows, closed, with the buttons that open and close it.
    fn line(&self, row: &Row) -> Line {
        let title = written(&[]);
        let subtitle = written(&["caption", "mesh-quiet"]);
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        words.append(&title);
        words.append(&subtitle);
        // The glyphs of the words are centred in the row (see [`crate::optical`]), and the buttons with it.
        let named = OpticalBox::new(&words, &title);
        named.count_also(&[&subtitle]);
        named.set_hexpand(true);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.append(&named);

        let says = client_strings::text(self.language, "connections.trace.title");
        let decision = gtk::Box::new(gtk::Orientation::Vertical, 4);
        decision.set_widget_name("connections.decision");
        // A plain box has no name on the accessibility bus; a group carries the view's name.
        decision.set_accessible_role(gtk::AccessibleRole::Group);
        decision.update_property(&[gtk::accessible::Property::Label(says)]);
        let heading = written(&["caption-heading"]);
        heading.set_label(says);
        heading.set_accessible_role(gtk::AccessibleRole::Presentation);
        decision.append(&heading);
        let centred = OpticalBox::new(&decision, &heading);
        let opened = gtk::Box::new(gtk::Orientation::Vertical, 0);
        opened.append(&centred);
        let detail = text_row(&opened, &centred);
        // No line between a connection and its decision.
        detail.add_css_class("anx-own-divider");
        detail.set_focusable(false);
        detail.set_visible(false);
        detail.update_property(&[gtk::accessible::Property::Label(says)]);

        let toggle = self.toggle(&detail);
        header.append(&toggle);
        header.append(&self.more_button(row));
        let close = self.close_button(row.id);
        header.append(&close);
        let widget = text_row(&header, &named);
        Line {
            id: row.id,
            widget,
            detail,
            title,
            subtitle,
            toggle,
            close,
            decision,
            heading,
            centred,
            drawn: None,
        }
    }

    /// The button that shows and hides the row `detail`, named for what it does next.
    fn toggle(&self, detail: &gtk::ListBoxRow) -> gtk::ToggleButton {
        let toggle = gtk::ToggleButton::new();
        toggle.set_widget_name("connections.detail_toggle");
        toggle.set_valign(gtk::Align::Center);
        toggle.add_css_class("flat");
        let language = self.language;
        let say = move |toggle: &gtk::ToggleButton| {
            let (icon, id) = if toggle.is_active() {
                ("pan-up-symbolic", "connections.trace.hide")
            } else {
                ("pan-down-symbolic", "connections.trace.show")
            };
            let says = client_strings::text(language, id);
            toggle.set_icon_name(icon);
            toggle.set_tooltip_text(Some(says));
            toggle.update_property(&[gtk::accessible::Property::Label(says)]);
        };
        say(&toggle);
        toggle.connect_toggled({
            let detail = detail.clone();
            move |toggle| {
                detail.set_visible(toggle.is_active());
                say(toggle);
            }
        });
        toggle
    }

    /// The menu of a connection. Its target and network do not change while it is listed.
    fn more_button(&self, row: &Row) -> gtk::MenuButton {
        let says =
            client_strings::format(self.language, "extensions.row_more", &[row.title.as_str()]);
        let more = gtk::MenuButton::new();
        more.set_widget_name("connections.more");
        more.set_icon_name("view-more-symbolic");
        more.set_valign(gtk::Align::Center);
        more.add_css_class("flat");
        more.set_tooltip_text(Some(&says));
        more.update_property(&[gtk::accessible::Property::Label(&says)]);
        let popover = gtk::Popover::new();
        let item = gtk::Button::with_label(client_strings::text(self.language, "environment.go"));
        item.add_css_class("flat");
        item.connect_clicked({
            let popover = popover.clone();
            let more = more.downgrade();
            let (language, link) = (self.language, Arc::clone(&self.link));
            let (target, network) = (row.title.clone(), row.network.clone());
            move |_| {
                popover.popdown();
                if let Some(more) = more.upgrade() {
                    crate::environment_dialog::open(
                        &more,
                        language,
                        Arc::clone(&link),
                        target.clone(),
                        network.clone(),
                    );
                }
            }
        });
        popover.set_child(Some(&item));
        more.set_popover(Some(&popover));
        more
    }

    fn close_button(&self, id: u64) -> gtk::Button {
        let says = client_strings::text(self.language, "connections.close");
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.set_widget_name("close");
        close.set_valign(gtk::Align::Center);
        close.add_css_class("flat");
        // The button shows only a picture: what it does is said in its tooltip and to a screen reader.
        close.set_tooltip_text(Some(says));
        close.update_property(&[gtk::accessible::Property::Label(says)]);
        close.connect_clicked({
            let wished = Rc::clone(&self.wished);
            move |_| wished(Wish::Close(id))
        });
        close
    }

    /// Draws into a decision row, under its heading. It holds only text, so redrawing it moves no focus.
    fn draw_decision(&self, line: &Line, decision: &Decision) {
        let into = &line.decision;
        while let Some(child) = line.heading.next_sibling() {
            into.remove(&child);
        }
        let mut drawn = Vec::new();
        for (kind, line) in &decision.lines {
            let classes: &[&str] = match kind {
                Kind::Note | Kind::Unmatched => &["caption", "mesh-quiet"],
                Kind::Matched => &["heading"],
                Kind::Step => &[],
            };
            let label = written(classes);
            label.set_label(line);
            if *kind == Kind::Unmatched {
                into.append(&self.crossed(&label));
            } else {
                into.append(&label);
            }
            drawn.push(label);
        }
        for (name, value) in &decision.facts {
            let named = written(&["caption", "mesh-quiet"]);
            named.set_label(name);
            named.set_valign(gtk::Align::Start);
            let said = written(&["caption"]);
            said.set_label(value);
            said.set_hexpand(true);
            said.set_xalign(1.0);
            let fact = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            fact.append(&named);
            fact.append(&said);
            into.append(&fact);
            drawn.extend([named, said]);
        }
        line.centred.count_also(&drawn.iter().collect::<Vec<_>>());
    }

    /// A rule that did not match: the line behind a cross.
    fn crossed(&self, label: &gtk::Label) -> gtk::Box {
        let cross = gtk::Image::from_icon_name("window-close-symbolic");
        cross.set_pixel_size(12);
        cross.add_css_class("mesh-quiet");
        cross.set_valign(gtk::Align::Start);
        // As high as one line of the label, so that the picture in it sits on the middle of the first line.
        cross.set_height_request(label.create_pango_layout(Some("M")).pixel_size().1);
        let says = client_strings::text(self.language, "connections.trace.unmatched");
        cross.update_property(&[gtk::accessible::Property::Label(says)]);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.append(&cross);
        line.append(label);
        line
    }
}

/// A list row around `content`, whose `centred` part fills its height. The row has no padding or border of the
/// toolkit's (see `anx-textrow` in the style), so the margins of `content` are equal above and below.
fn text_row(content: &gtk::Box, centred: &OpticalBox) -> gtk::ListBoxRow {
    centred.set_valign(gtk::Align::Fill);
    centred.set_vexpand(true);
    content.set_valign(gtk::Align::Fill);
    content.set_vexpand(true);
    content.set_margin_top(8);
    content.set_margin_bottom(8);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let row = gtk::ListBoxRow::new();
    row.add_css_class("anx-textrow");
    row.set_activatable(false);
    row.set_selectable(false);
    row.set_child(Some(content));
    row
}

/// A label for text that is shown as it is written (hosts, rules, paths) and wraps where it must.
fn written(classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    for class in classes {
        label.add_css_class(class);
    }
    label
}
