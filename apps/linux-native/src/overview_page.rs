//! The overview page's widgets: the state in large letters, the button that connects and disconnects, the
//! node in use and the traffic counters. The row that counts the open connections opens their list
//! ([`crate::connection_list`]). What they say is decided in [`crate::overview`]; this only draws it.

use adw::prelude::*;

use crate::connection_list::{ConnectionList, Wish};
use crate::connections;
use crate::overview::{Press, Shown};
use crate::Language;

/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 640;

pub struct OverviewPage {
    root: gtk::ScrolledWindow,
    headline: gtk::Label,
    detail: gtk::Label,
    error: gtk::Label,
    button: gtk::Button,
    node: adw::ActionRow,
    download: KeyValue,
    upload: KeyValue,
    connections: gtk::Label,
    /// The list of open connections, a dialog over the page.
    list: std::rc::Rc<ConnectionList>,
}

/// A line of text that wraps and sits in the middle.
fn centred(classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_wrap(true);
    label.set_justify(gtk::Justification::Center);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// A row that names something on the left; its value goes on the right or underneath.
fn row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    // Names of nodes are shown as they are written, not read as markup.
    row.set_use_markup(false);
    row.set_title(title);
    row
}

/// A row of a group that names something on the left and has its value on the right. The name and the value are
/// in one box and both sit on its baseline, so they stay on one line whatever fonts the two texts come from (a
/// Chinese name falls back to another font than the number next to it). What the value adds (a total) goes
/// under the name.
struct KeyValue {
    root: gtk::ListBoxRow,
    line: gtk::Box,
    value: gtk::Label,
    detail: gtk::Label,
}

impl KeyValue {
    /// `separated` puts a line above the row, which every row but the first of a group has.
    fn new(title: &str, separated: bool) -> Self {
        let name = gtk::Label::new(Some(title));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_valign(gtk::Align::BaselineFill);
        let value = gtk::Label::new(None);
        value.add_css_class("numeric");
        value.set_xalign(1.0);
        value.set_valign(gtk::Align::BaselineFill);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&name);
        line.append(&value);
        let detail = gtk::Label::new(None);
        detail.set_xalign(0.0);
        detail.set_wrap(true);
        detail.add_css_class("caption");
        detail.add_css_class("mesh-quiet");
        detail.set_visible(false);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
        content.set_valign(gtk::Align::Fill);
        content.set_vexpand(true);
        // The row is 50 px high, as a libadwaita row is: the 38 px of the button, the margins and the line above fit in it.
        content.set_margin_top(5);
        content.set_margin_bottom(5);
        content.set_margin_start(12);
        content.set_margin_end(12);
        // The glyphs of the name, and the value on its baseline, are centred in the row.
        // The box spans the whole content height, so its middle is the row's middle.
        let centred = crate::optical::OpticalBox::new(&line, &name);
        // The value is part of the row's text too: the span that is centred runs from the higher top of the
        // two to their common baseline, as the geometry check reads it.
        centred.count_also(&[&value]);
        centred.set_valign(gtk::Align::Fill);
        centred.set_vexpand(true);
        content.append(&centred);
        content.append(&detail);
        // A row of a boxed list has no line of its own here: it is drawn with the row, over its top edge, so
        // that it takes no height and the content is centred in the row.
        let outer = gtk::Overlay::new();
        outer.set_child(Some(&content));
        if separated {
            let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
            separator.set_valign(gtk::Align::Start);
            separator.set_can_target(false);
            // The divider is inset by the section's padding, as the dividers of the other rows are.
            separator.set_margin_start(12);
            outer.add_overlay(&separator);
        }
        let root = gtk::ListBoxRow::new();
        // Its divider is the overlay's, not the stylesheet's inset line.
        root.add_css_class("anx-keyvalue");
        root.set_activatable(false);
        // A screen reader names the row by what it names, as it did the libadwaita row.
        root.update_property(&[gtk::accessible::Property::Label(title)]);
        // The height of a libadwaita row.
        root.set_height_request(50);
        root.set_child(Some(&outer));
        Self {
            root,
            line,
            value,
            detail,
        }
    }

    /// The words under the name; none hides the line.
    fn set_detail(&self, text: &str) {
        self.detail.set_label(text);
        self.detail.set_visible(!text.is_empty());
    }
}

impl OverviewPage {
    /// Builds the page. `pressed` is called when the user presses the button, `wished` with what the user
    /// asks for in the list of open connections.
    pub fn new(
        language: Language,
        pressed: impl Fn() + 'static,
        wished: impl Fn(Wish) + 'static,
    ) -> Self {
        let text = |id: &str| client_strings::text(language, id);

        let headline = centred(&["title-1"]);
        let detail = centred(&["mesh-quiet"]);
        let error = centred(&["error"]);
        // So that the reason can be copied into a message asking for help.
        error.set_selectable(true);
        let button = gtk::Button::new();
        button.set_widget_name("connect");
        button.add_css_class("pill");
        button.set_halign(gtk::Align::Center);
        button.connect_clicked(move |_| pressed());
        let top = gtk::Box::new(gtk::Orientation::Vertical, 12);
        top.set_margin_top(24);
        top.append(&headline);
        top.append(&detail);
        top.append(&button);
        top.append(&error);

        let node = row(text("overview.node"));
        // The value under the name, in the larger letters.
        node.add_css_class("property");
        let node_group = adw::PreferencesGroup::new();
        node_group.add(&node);

        let download = KeyValue::new(text("overview.download"), false);
        let upload = KeyValue::new(text("overview.upload"), true);
        let connection_row = KeyValue::new(text("overview.connections"), true);
        let list = std::rc::Rc::new(ConnectionList::new(language, wished));
        // The row opens the list of the connections it counts. To a screen reader the button is called by
        // the row's title; what it does is in its tooltip.
        let open = gtk::Button::from_icon_name("go-next-symbolic");
        open.set_widget_name("connections");
        open.set_valign(gtk::Align::Center);
        open.add_css_class("flat");
        open.set_tooltip_text(Some(text("overview.connections.open")));
        open.update_property(&[gtk::accessible::Property::Label(text(
            "overview.connections",
        ))]);
        open.connect_clicked({
            let list = std::rc::Rc::clone(&list);
            move |button| list.present(button)
        });
        connection_row.line.append(&open);
        connection_row.root.set_activatable(true);
        connection_row.root.connect_activate({
            let open = open.clone();
            move |_| open.emit_clicked()
        });
        let traffic_group = adw::PreferencesGroup::new();
        traffic_group.set_title(text("overview.traffic"));
        traffic_group.add(&download.root);
        traffic_group.add(&upload.root);
        traffic_group.add(&connection_row.root);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 24);
        column.set_margin_top(12);
        column.set_margin_bottom(24);
        column.set_margin_start(16);
        column.set_margin_end(16);
        column.append(&top);
        column.append(&node_group);
        column.append(&traffic_group);
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(COLUMN);
        clamp.set_child(Some(&column));
        let root = gtk::ScrolledWindow::new();
        root.set_hscrollbar_policy(gtk::PolicyType::Never);
        root.set_child(Some(&clamp));

        Self {
            root,
            headline,
            detail,
            error,
            button,
            node,
            download,
            upload,
            connections: connection_row.value,
            list,
        }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.root
    }

    /// Opens the list of open connections over the window the page is in.
    pub fn open_connections(&self) {
        self.list.present(&self.root);
    }

    /// Draws what is known now: the page, and the list of open connections while it is shown.
    pub fn show(&self, shown: &Shown, connections: Option<&connections::Shown>) {
        self.headline.set_label(&shown.headline);
        for (label, text) in [(&self.detail, &shown.detail), (&self.error, &shown.error)] {
            label.set_label(text.as_deref().unwrap_or_default());
            label.set_visible(text.is_some());
        }
        self.button.set_label(&shown.button);
        self.button.set_sensitive(shown.enabled);
        // Connecting is the thing to do on this page; disconnecting is offered, not urged.
        if shown.press == Press::Connect {
            self.button.add_css_class("suggested-action");
        } else {
            self.button.remove_css_class("suggested-action");
        }
        self.node.set_subtitle(&shown.node);
        self.download.value.set_label(&shown.download_rate);
        self.download
            .set_detail(shown.download_total.as_deref().unwrap_or_default());
        self.upload.value.set_label(&shown.upload_rate);
        self.upload
            .set_detail(shown.upload_total.as_deref().unwrap_or_default());
        self.connections.set_label(&shown.connections);
        self.list.show(connections);
    }
}
