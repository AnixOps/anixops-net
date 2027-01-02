//! The overview page's widgets: the state in large letters, the button that connects and disconnects, the
//! node in use, the routing mode and TUN mode, and the traffic counters. The row that counts the open connections opens their list
//! ([`crate::connection_list`]). What they say is decided in [`crate::overview`]; this only draws it.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use adw::prelude::*;

use crate::connection_list::{ConnectionList, Wish};
use crate::connections;
use crate::network::{self, Change, Routing};
use crate::overview::{Overview, Press, Shown};
use crate::overview_panels_page::OverviewPanels;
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
    routing: Vec<(Routing, gtk::ToggleButton)>,
    routing_box: gtk::Box,
    tun_row: gtk::ListBoxRow,
    tun: gtk::Switch,
    tun_note: gtk::Label,
    decrypt_row: gtk::ListBoxRow,
    decrypt: gtk::Switch,
    network_error: gtk::Label,
    /// Set while the page puts the core's state on the controls: that is not the user's change.
    syncing: std::rc::Rc<std::cell::Cell<bool>>,
    download: KeyValue,
    upload: KeyValue,
    connections: gtk::Label,
    /// The list of open connections, a dialog over the page.
    list: std::rc::Rc<ConnectionList>,
    /// The speed chart, subscription, site delays, exit address and the lists of connections under the counters.
    panels: OverviewPanels,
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

/// Names a drop-down by the title of what it chooses. GTK 4 would name its combo box by the selected item (a
/// screen reader would say "Summary only, combo box" with no hint of what it sets), so the title is set as the name
/// (again after every change of the selection, which GTK recomputes the name on), tied to the label of the row when
/// there is one, and the value is kept as the description.
pub(crate) fn name_dropdown(
    dropdown: &gtk::DropDown,
    title: &str,
    title_label: Option<&gtk::Label>,
) {
    use gtk::accessible::{Property, Relation};
    let apply = {
        let title = title.to_owned();
        let label = title_label.cloned();
        move |dropdown: &gtk::DropDown| {
            let shown = dropdown
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|item| item.string().to_string())
                .unwrap_or_default();
            dropdown.update_property(&[Property::Label(&title), Property::Description(&shown)]);
            if let Some(label) = &label {
                dropdown.update_relation(&[Relation::LabelledBy(&[label.upcast_ref()])]);
            }
        }
    };
    apply(dropdown);
    dropdown.connect_selected_notify(apply.clone());
    // GTK recomputes the name when the model is replaced or the shown item changes, which a drop-down that gets its
    // choices after it is built (the interval of a subscription) does after the selection was last reported.
    dropdown.connect_model_notify(apply.clone());
    dropdown.connect_selected_item_notify(apply.clone());
    // A drop-down that is shown only when its row is one that has it (the interval of a link) is mapped after it was
    // named: the name is given again when it is, so that the one the accessibility bus has is the control's.
    dropdown.connect_map(apply);
}

/// A row of a list that holds one widget and no control of its own: 50 px high like the others, with the line above
/// it that every row but the first has.
pub(crate) fn plain_row(child: &impl IsA<gtk::Widget>, separated: bool) -> gtk::ListBoxRow {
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

/// A row of a group with its name on the left and a control at its end. It is built as [`KeyValue`] is: the
/// name and the control are in one box, which an [`crate::optical::OpticalBox`] centres by the glyphs of the
/// name (a name with a descender, like "Routing mode", sits above the middle of a plain row). The control is
/// centred in the box, which is the middle of the row.
pub(crate) fn control_row(
    title: &str,
    control: &impl IsA<gtk::Widget>,
    separated: bool,
) -> gtk::ListBoxRow {
    control_row_named(title, control.upcast_ref(), separated, true)
}

/// [`control_row`] where `named` says whether the row carries the name for a screen reader. A row around a switch or
/// a button of the same name is not named, and its title is presentation: one control of that name is left.
pub(crate) fn control_row_named(
    title: &str,
    control: &gtk::Widget,
    separated: bool,
    named: bool,
) -> gtk::ListBoxRow {
    let name = gtk::Label::new(Some(title));
    if !named {
        name.set_accessible_role(gtk::AccessibleRole::Presentation);
    }
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_valign(gtk::Align::BaselineFill);
    control.set_halign(gtk::Align::End);
    control.set_valign(gtk::Align::Center);
    // A drop-down is named by the title of its row, not by the value it shows (GTK 4 names a combo box by its
    // selected item unless the name is tied to a label).
    if let Some(dropdown) = control.dynamic_cast_ref::<gtk::DropDown>() {
        name_dropdown(dropdown, title, Some(&name));
    }
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.append(&name);
    line.append(control);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_valign(gtk::Align::Fill);
    content.set_vexpand(true);
    content.set_margin_top(5);
    content.set_margin_bottom(5);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let centred = crate::optical::OpticalBox::new(&line, &name);
    centred.set_valign(gtk::Align::Fill);
    centred.set_vexpand(true);
    content.append(&centred);
    let outer = gtk::Overlay::new();
    outer.set_child(Some(&content));
    if separated {
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        separator.set_valign(gtk::Align::Start);
        separator.set_can_target(false);
        // The divider is inset by the section's padding, as the dividers of the key-value rows are.
        separator.set_margin_start(12);
        outer.add_overlay(&separator);
    }
    let root = gtk::ListBoxRow::new();
    // Its divider is the overlay's, not the stylesheet's inset line, and the row has no padding of the toolkit's.
    root.add_css_class("anx-keyvalue");
    root.set_activatable(false);
    if named {
        root.update_property(&[gtk::accessible::Property::Label(title)]);
    }
    root.set_height_request(50);
    root.set_child(Some(&outer));
    root
}

/// A row of a group that names something on the left and has its value on the right. The name and the value are
/// in one box and both sit on its baseline, so they stay on one line whatever fonts the two texts come from (a
/// Chinese name falls back to another font than the number next to it). What the value adds (a total) goes
/// under the name.
pub(crate) struct KeyValue {
    pub(crate) root: gtk::ListBoxRow,
    #[allow(dead_code)]
    pub(crate) line: gtk::Box,
    pub(crate) value: gtk::Label,
    pub(crate) detail: gtk::Label,
}

impl KeyValue {
    /// `separated` puts a line above the row, which every row but the first of a group has.
    pub(crate) fn new(title: &str, separated: bool) -> Self {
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
    pub(crate) fn set_detail(&self, text: &str) {
        self.detail.set_label(text);
        self.detail.set_visible(!text.is_empty());
    }
}

impl OverviewPage {
    /// Builds the page. `pressed` is called when the user presses the button, `wished` with what the user
    /// asks for in the list of open connections, `changed` with a routing mode or TUN mode the user chose.
    pub fn new(
        language: Language,
        link: std::sync::Arc<client_window::CoreLink>,
        pressed: impl Fn() + 'static,
        wished: impl Fn(Wish) + 'static,
        changed: impl Fn(Change) + 'static,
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
        // The shortcut works anywhere in the window (the window's `win.connect` action); to a screen reader the
        // button says which keys press it.
        button.set_tooltip_text(Some(text("overview.shortcut")));
        button.update_property(&[gtk::accessible::Property::Description(text(
            "overview.shortcut",
        ))]);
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

        // The routing mode: three buttons of which one is chosen, linked into one control, and the TUN switch.
        let changed = std::rc::Rc::new(changed);
        let syncing = std::rc::Rc::new(std::cell::Cell::new(false));
        let routing_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        routing_box.add_css_class("linked");
        routing_box.set_valign(gtk::Align::Center);
        routing_box.set_widget_name("routing-mode");
        routing_box.update_property(&[gtk::accessible::Property::Label(text(
            "overview.routing_mode",
        ))]);
        let mut routing: Vec<(Routing, gtk::ToggleButton)> = Vec::new();
        for mode in Routing::ALL {
            let button = gtk::ToggleButton::with_label(text(mode.wording()));
            button.set_widget_name(&format!("routing-mode-{}", mode.name()));
            button.update_property(&[gtk::accessible::Property::Label(text(mode.wording()))]);
            if let Some((_, first)) = routing.first() {
                button.set_group(Some(first));
            }
            button.connect_toggled({
                let changed = std::rc::Rc::clone(&changed);
                let syncing = std::rc::Rc::clone(&syncing);
                move |button| {
                    crate::net_trace!(
                        "routing {} toggled: active={} syncing={}",
                        mode.name(),
                        button.is_active(),
                        syncing.get()
                    );
                    if button.is_active() && !syncing.get() {
                        changed(Change::Routing(mode));
                    }
                }
            });
            routing_box.append(&button);
            routing.push((mode, button));
        }
        let routing_row = control_row(text("overview.routing_mode"), &routing_box, false);
        // A row with a switch at its end, as libadwaita's switch row is, but with the switch named for a screen
        // reader and the whole row activating it.
        let tun = gtk::Switch::new();
        let tun_row = control_row(text("overview.tun"), &tun, true);
        tun_row.set_activatable(true);
        tun_row.connect_activate({
            let tun = tun.clone();
            move |_| tun.set_active(!tun.is_active())
        });
        tun.set_widget_name("tun-mode");
        tun.update_property(&[gtk::accessible::Property::Label(text("overview.tun"))]);
        tun.connect_active_notify({
            let changed = std::rc::Rc::clone(&changed);
            let syncing = std::rc::Rc::clone(&syncing);
            move |tun| {
                crate::net_trace!(
                    "tun switch notify::active: active={} syncing={} sensitive={}",
                    tun.is_active(),
                    syncing.get(),
                    tun.is_sensitive()
                );
                if !syncing.get() {
                    changed(Change::Tun(tun.is_active()));
                }
            }
        });
        // HTTPS decryption asks for the person's confirmation before it is turned on (G3).
        let decrypt = gtk::Switch::new();
        let decrypt_row = control_row(text("overview.decrypt"), &decrypt, true);
        decrypt_row.set_activatable(true);
        decrypt_row.connect_activate({
            let decrypt = decrypt.clone();
            move |_| decrypt.set_active(!decrypt.is_active())
        });
        decrypt.set_widget_name("overview-decrypt");
        decrypt.update_property(&[gtk::accessible::Property::Label(text("overview.decrypt"))]);
        decrypt.connect_active_notify({
            let changed = std::rc::Rc::clone(&changed);
            let syncing = std::rc::Rc::clone(&syncing);
            move |decrypt| {
                if syncing.get() {
                    return;
                }
                if !decrypt.is_active() {
                    changed(Change::Decrypt(false));
                    return;
                }
                // Turned on by the person: ask first, and put the switch back when they decline.
                let changed = std::rc::Rc::clone(&changed);
                let syncing = std::rc::Rc::clone(&syncing);
                let decrypt = decrypt.clone();
                crate::extensions_page::confirm_decrypt(
                    language,
                    decrypt.clone().upcast_ref(),
                    Box::new(move |accepted| {
                        if accepted {
                            changed(Change::Decrypt(true));
                        } else {
                            syncing.set(true);
                            if decrypt.is_active() {
                                decrypt.set_active(false);
                            }
                            syncing.set(false);
                        }
                    }),
                );
            }
        });
        let network_group = adw::PreferencesGroup::new();
        network_group.add(&routing_row);
        network_group.add(&tun_row);
        network_group.add(&decrypt_row);
        // What TUN mode does stands under the group; the core's refusal after it.
        let tun_note = gtk::Label::new(Some(text("network.tun.note")));
        tun_note.set_widget_name("tun-note");
        tun_note.set_xalign(0.0);
        tun_note.set_wrap(true);
        tun_note.add_css_class("caption");
        tun_note.add_css_class("mesh-quiet");
        let network_error = gtk::Label::new(None);
        network_error.set_widget_name("network-error");
        network_error.set_xalign(0.0);
        network_error.set_wrap(true);
        // So that the reason can be copied into a message asking for help.
        network_error.set_selectable(true);
        network_error.add_css_class("error");
        network_error.set_visible(false);
        let network_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        network_section.append(&network_group);
        network_section.append(&tun_note);
        network_section.append(&network_error);

        let download = KeyValue::new(text("overview.download"), false);
        let upload = KeyValue::new(text("overview.upload"), true);
        let connection_row = KeyValue::new(text("overview.connections"), true);
        let list = std::rc::Rc::new(ConnectionList::new(
            language,
            std::sync::Arc::clone(&link),
            wished,
        ));
        // The row opens the list of the connections it counts. To a screen reader the button is called by
        // the row's title; what it does is in its tooltip.
        let open = gtk::Button::from_icon_name("go-next-symbolic");
        open.set_widget_name("connections");
        open.set_valign(gtk::Align::Center);
        open.add_css_class("flat");
        open.set_tooltip_text(Some(text("overview.connections.open")));
        open.update_property(&[gtk::accessible::Property::Label(text(
            "overview.connections.open",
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
        column.append(&network_section);
        column.append(&traffic_group);
        let panels = OverviewPanels::new(language, link);
        column.append(panels.widget());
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
            routing,
            routing_box,
            tun_row,
            tun,
            tun_note,
            decrypt_row,
            decrypt,
            network_error,
            syncing,
            download,
            upload,
            connections: connection_row.value,
            list,
            panels,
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

    /// Has that list open its first row's route decision, for a screenshot that waits on `waiting`.
    pub fn reveal_first_decision(&self, waiting: Arc<AtomicBool>) {
        self.list.reveal_first_decision(waiting);
    }

    /// Draws what is known now: the page, and the list of open connections while it is shown.
    pub fn show(
        &self,
        shown: &Shown,
        network: &network::Shown,
        connections: Option<&connections::Shown>,
        overview: Option<&Overview>,
    ) {
        self.panels.show(overview);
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
        self.show_network(network);
        self.list.show(connections);
    }

    /// Puts the routing mode and TUN mode on the controls. While a change is out the window shows what the user
    /// chose; the core's state is put back once it answers, which undoes a refused change.
    fn show_network(&self, network: &network::Shown) {
        crate::net_trace!(
            "show_network: routing={:?} tun_on={} sensitive={} (switch was active={})",
            network.routing,
            network.tun_on,
            network.tun_sensitive,
            self.tun.is_active()
        );
        self.syncing.set(true);
        // Only a change is written: GtkSwitch::set_active ends a toggle animation even when the value is the
        // same, and a click toggles the switch only at the end of that animation, so writing the unchanged
        // state on every refresh would swallow a click that lands during it.
        for (mode, button) in &self.routing {
            let wanted = Some(*mode) == network.routing;
            if button.is_active() != wanted {
                button.set_active(wanted);
            }
        }
        if self.tun.is_active() != network.tun_on {
            self.tun.set_active(network.tun_on);
        }
        if self.decrypt.is_active() != network.decrypt_on {
            self.decrypt.set_active(network.decrypt_on);
        }
        self.syncing.set(false);
        self.routing_box.set_sensitive(network.routing_sensitive);
        self.tun_row.set_sensitive(network.tun_sensitive);
        self.decrypt_row.set_sensitive(network.tun_sensitive);
        self.tun_note.set_label(&network.tun_note);
        self.network_error
            .set_label(network.error.as_deref().unwrap_or_default());
        self.network_error.set_visible(network.error.is_some());
    }
}
