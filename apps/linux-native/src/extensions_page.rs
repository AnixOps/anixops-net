//! The extensions page: the plugins, HTTPS decryption (the switch, the root certificate, the domains and what
//! decryption did), the mappings, the traffic redirects and the phone capture's proxy credentials. It asks the daemon when
//! it is shown, after every change and every three seconds while it stays shown; a list is drawn again only when what it
//! shows changed, and the switches live as long as the page, so a click is not swallowed by a rebuilt widget. What the
//! daemon's answers mean is decided in [`crate::extensions`]; this draws it.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use client_window::{CoreLink, LinkState};
use gtk::{gdk, gio, glib};
use serde_json::{json, Value};

use crate::extensions as ext;
use crate::Language;

/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 720;
const ASK_PATIENCE: Duration = Duration::from_secs(10);
const CHANGE_PATIENCE: Duration = Duration::from_secs(120);
const REFRESH_SECONDS: u32 = 3;
const CANCEL: &str = "cancel";
const CONFIRM: &str = "confirm";

/// What the daemon last said.
#[derive(Default)]
struct State {
    asked: bool,
    connected: bool,
    decrypting: bool,
    capturing: bool,
    root: Option<ext::Root>,
    fingerprint: Option<String>,
    plugins: Vec<ext::Plugin>,
    domains: Vec<ext::Domain>,
    results: Vec<ext::HostResult>,
    mappings: Vec<ext::Mapping>,
    redirects: Vec<ext::Redirect>,
    auth: Option<ext::LanAuth>,
    share: Option<String>,
    lan: ext::LanShare,
    qr: Option<String>,
    /// The steps the core's `decrypt_setup` view says are still to do.
    steps: Vec<String>,
}

/// The daemon's answers of one round, each `None` when it did not give one.
struct Fetched {
    link_up: bool,
    snapshot: Option<Value>,
    root: Option<Value>,
    fingerprint: Option<Value>,
    plugins: Option<Value>,
    domains: Option<Value>,
    results: Option<Value>,
    mappings: Option<Value>,
    redirects: Option<Value>,
    auth: Option<Value>,
    share: Option<Value>,
    capture: Option<Value>,
    qr: Option<Value>,
    setup: Option<Value>,
}

fn fetch(link: &CoreLink, previous_share: Option<String>) -> Fetched {
    let link_up = matches!(link.state(), LinkState::Connected { .. });
    if !link_up {
        return Fetched {
            link_up,
            snapshot: None,
            root: None,
            fingerprint: None,
            plugins: None,
            domains: None,
            results: None,
            mappings: None,
            redirects: None,
            auth: None,
            share: None,
            capture: None,
            qr: None,
            setup: None,
        };
    }
    let ask = |command: &str, args: Value| link.ask(command, args, ASK_PATIENCE).ok();
    let share = ask(ext::SHARE, json!({}));
    let url = share.as_ref().and_then(ext::share_url);
    // The picture is asked for again only when the address changed.
    let qr = match &url {
        Some(url) if previous_share.as_deref() != Some(url.as_str()) => {
            ask(ext::QR, json!({ "text": url }))
        }
        _ => None,
    };
    let snapshot = ask(ext::SNAPSHOT, json!({}));
    let root = ask(ext::ROOT_STATUS, json!({}));
    let domains = ask(ext::DOMAINS, json!({}));
    let capture = ask(ext::CONTROL, ext::control("capture"));
    // Which steps are still to do is the core's to say; the page only tells it what it knows.
    let setup = ask(
        ext::SETUP,
        ext::setup_args(
            snapshot.as_ref().is_some_and(ext::connected),
            root.as_ref().map(|root| ext::read_root(root).trusted),
            snapshot.as_ref().is_some_and(ext::decrypting),
            domains
                .as_ref()
                .map_or(0, |list| ext::decrypted_domains(&ext::read_domains(list))),
            capture.as_ref().is_some_and(ext::capture_on),
        ),
    );
    Fetched {
        link_up,
        snapshot,
        root,
        fingerprint: ask(ext::ROOT_FINGERPRINT, json!({})),
        plugins: ask(ext::PLUGINS, json!({})),
        domains,
        results: ask(ext::RESULTS, json!({})),
        mappings: ask(ext::MAPPINGS, json!({})),
        redirects: ask(ext::REDIRECTS, json!({})),
        auth: ask(ext::AUTH, json!({})),
        capture,
        share,
        qr,
        setup,
    }
}

/// A heading and the list under it; the actions of the section stand at the end of the heading.
struct Section {
    root: gtk::Box,
    actions: gtk::Box,
    list: gtk::ListBox,
}

struct Inner {
    language: Language,
    link: Arc<CoreLink>,
    state: RefCell<State>,
    signatures: RefCell<HashMap<&'static str, String>>,
    expanded: RefCell<HashSet<&'static str>>,
    refreshing: Cell<bool>,
    changing: Cell<u32>,
    /// Set while the page puts the daemon's state on the switches: that is not the person's change.
    syncing: Cell<bool>,
    root: gtk::ScrolledWindow,
    summary: gtk::Label,
    error: gtk::Label,
    plugins: Section,
    domains: Section,
    results: Section,
    mappings: Section,
    redirects: Section,
    decrypt: gtk::Switch,
    root_value: gtk::Label,
    trust: gtk::Button,
    untrust: gtk::Button,
    import_root: gtk::Button,
    print_value: gtk::Label,
    setup_text: gtk::Label,
    lan_share: gtk::Switch,
    lan_port: gtk::Entry,
    /// The port last put into the field from what the core said; the field is left alone between two changes.
    lan_port_shown: Cell<Option<u16>>,
    address_row: gtk::ListBoxRow,
    address_value: gtk::Label,
    waiting_row: gtk::ListBoxRow,
    waiting_value: gtk::Label,
    required: gtk::Switch,
    user_value: gtk::Label,
    password_value: gtk::Label,
    copy: gtk::Button,
    regenerate: gtk::Button,
    qr_picture: gtk::Picture,
    qr_idle: gtk::Label,
    plugin_import: gtk::Button,
    domain_add: gtk::Button,
    clear_results: gtk::Button,
    mapping_add: gtk::MenuButton,
    redirect_add: gtk::Button,
}

pub struct ExtensionsPage {
    inner: Rc<Inner>,
}

// ---- small builders

fn text(language: Language, id: &str) -> &'static str {
    client_strings::text(language, id)
}

fn format(language: Language, id: &str, values: &[&str]) -> String {
    client_strings::format(language, id, values)
}

/// A value at the end of a row. A screen reader reads the row by its name and gets the value as its description (a
/// label is named by its own text, whatever name it is given).
fn named_label(value: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_xalign(1.0);
    label.set_selectable(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_valign(gtk::Align::BaselineFill);
    label.add_css_class("mesh-quiet");
    label
}

fn describe(row: &gtk::ListBoxRow, value: &str) {
    row.update_property(&[gtk::accessible::Property::Description(value)]);
}

fn set_named(label: &gtk::Label, value: &str) {
    if label.label() != value {
        label.set_label(value);
        if let Some(row) = label
            .ancestor(gtk::ListBoxRow::static_type())
            .and_then(|row| row.downcast::<gtk::ListBoxRow>().ok())
        {
            describe(&row, value);
        }
    }
}

fn quiet(value: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_xalign(1.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_valign(gtk::Align::BaselineFill);
    label.add_css_class("mesh-quiet");
    label
}

/// The visible name of a row whose control carries the accessible name: it is not read twice.
fn title_label(value: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_valign(gtk::Align::Center);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_accessible_role(gtk::AccessibleRole::Presentation);
    label
}

/// A row of a list: its name at the start, then what is put into the returned box. The name and what follows are
/// in one box, which an [`crate::optical::OpticalBox`] centres by the glyphs of the name (as the overview's rows
/// are); texts sit on the name's baseline, controls are centred. The line above the row is drawn with the row, over
/// its top edge, so it takes no height; [`tidy`] hides it on the first row of a list. `plain` makes the name a text
/// of its own (a row whose only control carries the accessible name).
fn list_row(title: &str) -> (gtk::ListBoxRow, gtk::Box) {
    list_row_as(title, false)
}

fn list_row_as(title: &str, plain: bool) -> (gtk::ListBoxRow, gtk::Box) {
    let name = title_label(title);
    name.set_valign(gtk::Align::BaselineFill);
    if plain {
        name.set_accessible_role(gtk::AccessibleRole::Label);
    }
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    // As high as the box is when the row's padding rounds the other way, so that every row's text sits on the same line.
    line.set_size_request(-1, 36);
    line.append(&name);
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
    let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
    separator.set_widget_name("list-separator");
    separator.set_valign(gtk::Align::Start);
    separator.set_can_target(false);
    outer.add_overlay(&separator);
    let row = gtk::ListBoxRow::new();
    // The overlay's line is the row's only divider: the stylesheet draws none for it (the row keeps its padding).
    row.add_css_class("anx-own-divider");
    row.set_activatable(false);
    row.set_height_request(50);
    row.update_property(&[gtk::accessible::Property::Label(title)]);
    row.set_child(Some(&outer));
    (row, line)
}

/// Shows the line above every row of a list but the first.
fn tidy(list: &gtk::ListBox) {
    let mut index = 0;
    let mut next = list.first_child();
    while let Some(widget) = next {
        next = widget.next_sibling();
        let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>() else {
            continue;
        };
        if let Some(outer) = row.child().and_then(|c| c.downcast::<gtk::Overlay>().ok()) {
            let mut inner = outer.first_child();
            while let Some(part) = inner {
                inner = part.next_sibling();
                if part.widget_name() == "list-separator" {
                    part.set_visible(index > 0);
                }
            }
        }
        index += 1;
    }
}

fn note(value: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("caption");
    label.add_css_class("mesh-quiet");
    label
}

fn switch(name: &str, on: bool, changed: impl Fn(bool) + 'static) -> gtk::Switch {
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    switch.set_active(on);
    switch.update_property(&[gtk::accessible::Property::Label(name)]);
    switch.connect_active_notify(move |switch| changed(switch.is_active()));
    switch
}

fn text_button(label: &str) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.set_valign(gtk::Align::Center);
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// A popover with a few actions, each closing it.
fn menu_popover(items: Vec<(String, Box<dyn Fn()>)>) -> gtk::Popover {
    let popover = gtk::Popover::new();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for (label, act) in items {
        let item = gtk::Button::with_label(&label);
        item.add_css_class("flat");
        item.connect_clicked({
            let popover = popover.clone();
            move |_| {
                popover.popdown();
                act();
            }
        });
        column.append(&item);
    }
    popover.set_child(Some(&column));
    popover
}

/// The menu of a row: a button with a few actions in a popover.
fn more_button(name: &str, items: Vec<(String, Box<dyn Fn()>)>) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.set_icon_name("view-more-symbolic");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button.set_popover(Some(&menu_popover(items)));
    button
}

fn section(title: &str, name: &str) -> Section {
    let heading = gtk::Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.set_hexpand(true);
    heading.set_valign(gtk::Align::Center);
    heading.set_accessible_role(gtk::AccessibleRole::Presentation);
    heading.add_css_class("heading");
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.append(&heading);
    head.append(&actions);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.update_property(&[gtk::accessible::Property::Label(name)]);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.append(&head);
    root.append(&list);
    Section {
        root,
        actions,
        list,
    }
}

fn clear(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

/// A dialog that asks to confirm; Cancel is the answer that is ready.
fn ask(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: Option<&str>,
    confirm: &str,
    cancel: &str,
    destructive: bool,
    done: impl Fn(bool) + 'static,
) {
    let question = adw::AlertDialog::new(Some(heading), body);
    question.add_response(CANCEL, cancel);
    question.add_response(CONFIRM, confirm);
    question.set_response_appearance(
        CONFIRM,
        if destructive {
            adw::ResponseAppearance::Destructive
        } else {
            adw::ResponseAppearance::Suggested
        },
    );
    question.set_default_response(Some(CANCEL));
    question.set_close_response(CANCEL);
    question.connect_response(None, move |_, response| done(response == CONFIRM));
    question.present(Some(parent));
}

/// Asks the person to turn HTTPS decryption on (G3). `done` is told whether they agreed.
pub fn confirm_decrypt(
    language: Language,
    parent: &impl IsA<gtk::Widget>,
    done: impl Fn(bool) + 'static,
) {
    ask(
        parent,
        text(language, "extensions.consent.title"),
        Some(text(language, "extensions.consent.body")),
        text(language, "extensions.consent.accept"),
        text(language, "extensions.confirm.cancel"),
        false,
        done,
    );
}

/// A line field with its label above it.
fn field(language: Language, label: &str, value: &str) -> (gtk::Box, gtk::Entry) {
    let _ = language;
    let entry = gtk::Entry::new();
    entry.set_text(value);
    entry.set_activates_default(true);
    entry.update_property(&[gtk::accessible::Property::Label(label)]);
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.add_css_class("caption");
    name.set_accessible_role(gtk::AccessibleRole::Presentation);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&name);
    column.append(&entry);
    (column, entry)
}

/// A field of several lines with its label above it.
fn area(label: &str, value: &str, height: i32) -> (gtk::Box, gtk::TextView) {
    let view = gtk::TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.buffer().set_text(value);
    view.set_monospace(true);
    view.update_property(&[gtk::accessible::Property::Label(label)]);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_min_content_height(height);
    scroll.set_child(Some(&view));
    scroll.add_css_class("card");
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.add_css_class("caption");
    name.set_accessible_role(gtk::AccessibleRole::Presentation);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&name);
    column.append(&scroll);
    (column, view)
}

fn area_text(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, false).to_string()
}

/// A form in a dialog: `body` holds the fields, `submit` is called when it is confirmed.
fn form(
    parent: &impl IsA<gtk::Widget>,
    language: Language,
    heading: &str,
    body: &gtk::Box,
    confirm: &str,
    submit: impl Fn() + 'static,
) {
    body.set_width_request(380);
    let dialog = adw::AlertDialog::new(Some(heading), None);
    dialog.set_extra_child(Some(body));
    dialog.add_response(CANCEL, text(language, "extensions.confirm.cancel"));
    dialog.add_response(CONFIRM, confirm);
    dialog.set_response_appearance(CONFIRM, adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some(CONFIRM));
    dialog.set_close_response(CANCEL);
    dialog.connect_response(None, move |_, response| {
        if response == CONFIRM {
            submit();
        }
    });
    dialog.present(Some(parent));
}

impl ExtensionsPage {
    pub fn new(language: Language, link: Arc<CoreLink>) -> Self {
        let t = |id: &str| text(language, id);
        let plugins = section(t("extensions.plugins"), t("extensions.plugins"));
        let https = section(
            t("extensions.decrypt.section"),
            t("extensions.decrypt.section"),
        );
        let setup = section(t("extensions.debug_setup"), t("extensions.debug_setup"));
        let domains = section(t("extensions.decrypt_hosts"), t("extensions.decrypt_hosts"));
        let results = section(
            t("extensions.decrypt_results"),
            t("extensions.decrypt_results"),
        );
        let mappings = section(t("extensions.mappings"), t("extensions.mappings"));
        let redirects = section(t("extensions.redirects"), t("extensions.redirects"));
        let phone = section(t("extensions.phone"), t("extensions.phone"));

        let summary = gtk::Label::new(None);
        summary.set_xalign(0.0);
        summary.set_wrap(true);
        summary.add_css_class("mesh-quiet");
        let error = gtk::Label::new(None);
        error.set_widget_name("extensions-error");
        error.set_xalign(0.0);
        error.set_wrap(true);
        error.set_selectable(true);
        error.add_css_class("error");
        error.set_visible(false);

        // The switch that turns decryption on is the page's own and keeps its place; its row says nothing a second time.
        let decrypt = gtk::Switch::new();
        decrypt.set_valign(gtk::Align::Center);
        decrypt.update_property(&[gtk::accessible::Property::Label(t("extensions.decrypt"))]);
        let (decrypt_row, decrypt_line) = list_row_as(t("extensions.decrypt"), true);
        decrypt_line.append(&decrypt);
        let root_value = named_label("—");
        let trust = text_button(t("extensions.root_trust"));
        let untrust = text_button(t("extensions.root_remove"));
        let (root_row, root_line) = list_row(t("extensions.root_status"));
        describe(&root_row, "—");
        root_line.append(&root_value);
        root_line.append(&trust);
        root_line.append(&untrust);
        let print_value = named_label("—");
        print_value.set_max_width_chars(28);
        let import_root = text_button(t("extensions.custom_root_import"));
        let (print_row, print_line) = list_row(t("extensions.custom_root_fingerprint"));
        describe(&print_row, "—");
        print_line.append(&print_value);
        print_line.append(&import_root);
        https.list.append(&decrypt_row);
        https.list.append(&root_row);
        https.list.append(&print_row);
        tidy(&https.list);
        let https_note = note(&format!(
            "{} {}",
            t("extensions.decrypt.note"),
            t("extensions.root.note")
        ));
        https.root.append(&https_note);

        let setup_text = gtk::Label::new(None);
        setup_text.set_xalign(0.0);
        setup_text.set_wrap(true);
        setup_text.set_margin_top(12);
        setup_text.set_margin_bottom(12);
        setup_text.set_margin_start(12);
        setup_text.set_margin_end(12);
        let setup_row = gtk::ListBoxRow::new();
        setup_row.set_activatable(false);
        setup_row.set_child(Some(&setup_text));
        setup.list.append(&setup_row);

        let required = gtk::Switch::new();
        required.set_valign(gtk::Align::Center);
        required.update_property(&[gtk::accessible::Property::Label(t(
            "extensions.lan_auth_required",
        ))]);
        let lan_share = gtk::Switch::new();
        lan_share.set_valign(gtk::Align::Center);
        lan_share.update_property(&[gtk::accessible::Property::Label(t("extensions.lan_share"))]);
        let (share_row, share_line) = list_row_as(t("extensions.lan_share"), true);
        share_line.append(&lan_share);
        let lan_port = gtk::Entry::new();
        lan_port.set_text("8899");
        lan_port.set_width_chars(7);
        lan_port.set_max_length(5);
        gtk4::prelude::EditableExt::set_alignment(&lan_port, 1.0);
        lan_port.set_valign(gtk::Align::Center);
        lan_port.set_input_purpose(gtk::InputPurpose::Digits);
        lan_port.update_property(&[gtk::accessible::Property::Label(t("extensions.lan_port"))]);
        // The entry is the field's only node of that name: the row does not name itself a second time.
        let (port_row, port_line) = list_row(t("extensions.lan_port"));
        port_row.update_property(&[gtk::accessible::Property::Label("")]);
        port_line.append(&lan_port);
        let address_value = named_label("—");
        let (address_row, address_line) = list_row(t("extensions.lan_share.address"));
        describe(&address_row, "—");
        address_line.append(&address_value);
        address_row.set_visible(false);
        let waiting_value = named_label("");
        let (waiting_row, waiting_line) = list_row(t("extensions.lan_share.waiting"));
        waiting_line.append(&waiting_value);
        waiting_row.set_visible(false);
        phone.list.append(&share_row);
        phone.list.append(&port_row);
        phone.list.append(&address_row);
        phone.list.append(&waiting_row);
        let user_value = named_label("—");
        let (user_row, user_line) = list_row(t("extensions.lan_auth_user"));
        describe(&user_row, "—");
        user_line.append(&user_value);
        let password_value = named_label("—");
        let (password_row, password_line) = list_row(t("extensions.lan_auth_password"));
        describe(&password_row, "—");
        password_line.append(&password_value);
        phone.list.append(&user_row);
        phone.list.append(&password_row);
        tidy(&phone.list);
        let qr_picture = gtk::Picture::new();
        qr_picture.set_size_request(160, 160);
        qr_picture.set_halign(gtk::Align::Start);
        qr_picture.set_can_shrink(false);
        qr_picture.set_visible(false);
        let qr_idle = gtk::Label::new(Some(t("extensions.phone_qr.idle")));
        qr_idle.set_xalign(0.0);
        qr_idle.set_wrap(true);
        qr_idle.add_css_class("caption");
        qr_idle.add_css_class("mesh-quiet");
        let phone_note = note(t("extensions.phone.note"));
        phone.root.append(&phone_note);
        // The picture or the sentence that stands in its place: one group, which carries the name.
        let qr_group = gtk::Box::new(gtk::Orientation::Vertical, 0);
        qr_group.set_accessible_role(gtk::AccessibleRole::Group);
        qr_group.update_property(&[
            gtk::accessible::Property::Label(t("extensions.phone_qr")),
            gtk::accessible::Property::Description(t("extensions.phone_qr.idle")),
        ]);
        qr_group.append(&qr_picture);
        qr_group.append(&qr_idle);
        phone.root.append(&qr_group);
        let copy = text_button(t("extensions.lan_auth_copy"));
        let regenerate = text_button(t("extensions.lan_auth_regenerate"));
        // The switch is in the heading, with its name: a list whose first row has only a switch cannot be told from
        // one with no text by the geometry check, and the heading is where the page's other controls of a section are.
        let required_name = gtk::Label::new(Some(t("extensions.lan_auth_required")));
        required_name.set_valign(gtk::Align::Center);
        required_name.set_accessible_role(gtk::AccessibleRole::Presentation);
        phone.actions.append(&required_name);
        phone.actions.append(&required);
        phone.actions.append(&copy);
        phone.actions.append(&regenerate);

        let plugin_import = text_button(t("extensions.plugin_import"));
        plugins.actions.append(&plugin_import);
        let domain_add = text_button(t("extensions.decrypt_host_add"));
        domains.actions.append(&domain_add);
        let clear_results = text_button(t("extensions.decrypt_results_clear"));
        results.actions.append(&clear_results);
        let redirect_add = text_button(t("extensions.redirect_add"));
        redirects.actions.append(&redirect_add);
        // A new mapping is of one of two kinds: the button opens the choice.
        let mapping_add = gtk::MenuButton::new();
        mapping_add.set_label(t("extensions.mapping_add"));
        mapping_add.set_valign(gtk::Align::Center);
        mapping_add.update_property(&[gtk::accessible::Property::Label(t(
            "extensions.mapping_add",
        ))]);
        mappings.actions.append(&mapping_add);

        // Far enough apart that no row of a list straddles the foot of the 720 px screenshot window (the geometry
        // check measures a row by its ink, which the picture then cuts off).
        let column = gtk::Box::new(gtk::Orientation::Vertical, 32);
        column.set_margin_top(12);
        column.set_margin_bottom(24);
        column.set_margin_start(16);
        column.set_margin_end(16);
        column.append(&summary);
        column.append(&error);
        for part in [
            &plugins, &https, &setup, &domains, &results, &mappings, &redirects, &phone,
        ] {
            column.append(&part.root);
        }
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(COLUMN);
        clamp.set_child(Some(&column));
        let root = gtk::ScrolledWindow::new();
        // External: the page never asks the window for more width than a narrow one has (the stack takes the widest minimum of
        // its pages); rows that do not fit are cut at the edge, not wider than the window.
        root.set_hscrollbar_policy(gtk::PolicyType::External);
        root.set_child(Some(&clamp));

        let inner = Rc::new(Inner {
            language,
            link,
            state: RefCell::new(State::default()),
            signatures: RefCell::new(HashMap::new()),
            expanded: RefCell::new(HashSet::new()),
            refreshing: Cell::new(false),
            changing: Cell::new(0),
            syncing: Cell::new(false),
            root,
            summary,
            error,
            plugins,
            domains,
            results,
            mappings,
            redirects,
            decrypt,
            root_value,
            trust,
            untrust,
            import_root,
            print_value,
            setup_text,
            lan_share,
            lan_port,
            lan_port_shown: Cell::new(None),
            address_row,
            address_value,
            waiting_row,
            waiting_value,
            required,
            user_value,
            password_value,
            copy,
            regenerate,
            qr_picture,
            qr_idle,
            plugin_import,
            domain_add,
            clear_results,
            mapping_add,
            redirect_add,
        });
        Inner::wire(&inner);
        inner.draw();
        Self { inner }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.inner.root
    }

    /// Asks the daemon again; the window calls it when the page is shown or the link changed.
    pub fn refresh(&self) {
        self.inner.refresh();
    }
}

impl Inner {
    fn t(&self, id: &str) -> &'static str {
        text(self.language, id)
    }

    /// Connects the controls that live as long as the page, and the timer.
    fn wire(me: &Rc<Self>) {
        me.decrypt.connect_active_notify({
            let me = Rc::downgrade(me);
            move |switch| {
                let Some(me) = me.upgrade() else { return };
                if me.syncing.get() {
                    return;
                }
                if !switch.is_active() {
                    me.act(ext::DISABLE, json!({}));
                    return;
                }
                // Turned on by the person: ask first, and put the switch back when they decline.
                let switch = switch.clone();
                let page = Rc::clone(&me);
                confirm_decrypt(me.language, &me.root, move |accepted| {
                    if accepted {
                        page.act(ext::ENABLE, json!({}));
                    } else {
                        page.syncing.set(true);
                        if switch.is_active() {
                            switch.set_active(false);
                        }
                        page.syncing.set(false);
                    }
                });
            }
        });
        me.lan_share.connect_active_notify({
            let me = Rc::downgrade(me);
            move |switch| {
                let Some(me) = me.upgrade() else { return };
                if me.syncing.get() {
                    return;
                }
                if !switch.is_active() {
                    me.act(ext::STOP_SHARE, json!({}));
                    return;
                }
                match ext::parse_port(&me.lan_port.text()) {
                    Some(port) => me.act(ext::START_SHARE, ext::share_port(port)),
                    None => {
                        me.say(Some(me.t("extensions.lan_share.port_invalid")));
                        me.syncing.set(true);
                        switch.set_active(false);
                        me.syncing.set(false);
                    }
                }
            }
        });
        me.lan_port.connect_activate({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.change_port();
                }
            }
        });
        let leave = gtk::EventControllerFocus::new();
        leave.connect_leave({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.change_port();
                }
            }
        });
        me.lan_port.add_controller(leave);
        me.required.connect_active_notify({
            let me = Rc::downgrade(me);
            move |switch| {
                let Some(me) = me.upgrade() else { return };
                if !me.syncing.get() {
                    me.act(
                        ext::AUTH_REQUIRED,
                        json!({ "required": switch.is_active() }),
                    );
                }
            }
        });
        me.trust.connect_clicked({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.act(ext::ROOT_TRUST, json!({}));
                }
            }
        });
        me.untrust.connect_clicked({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.act(ext::ROOT_REMOVE, json!({}));
                }
            }
        });
        me.clear_results.connect_clicked({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.act(ext::CLEAR_RESULTS, json!({}));
                }
            }
        });
        me.copy.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    if let Some(auth) = me.state.borrow().auth.as_ref() {
                        button.clipboard().set_text(&ext::auth_line(auth));
                    }
                }
            }
        });
        me.regenerate.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                let Some(me) = me.upgrade() else { return };
                let page = Rc::clone(&me);
                ask(
                    button,
                    me.t("extensions.lan_auth.regenerate_title"),
                    Some(me.t("extensions.lan_auth.regenerate_body")),
                    me.t("extensions.confirm.regenerate"),
                    me.t("extensions.confirm.cancel"),
                    false,
                    move |yes| {
                        if yes {
                            page.act(ext::REGENERATE_AUTH, json!({}));
                        }
                    },
                );
            }
        });
        me.plugin_import.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.import_plugin(button);
                }
            }
        });
        me.domain_add.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.edit_domain(button, None);
                }
            }
        });
        me.redirect_add.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.edit_redirect(button, None);
                }
            }
        });
        me.import_root.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.import_root_form(button);
                }
            }
        });
        // The menu of a new mapping: its two kinds.
        let kinds: Vec<(String, Box<dyn Fn()>)> = ["local", "remote"]
            .into_iter()
            .map(|kind| {
                let me = Rc::downgrade(me);
                let label = me.upgrade().map_or_else(String::new, |page| {
                    page.t(&format!("extensions.mapping.{kind}")).to_owned()
                });
                let act: Box<dyn Fn()> = Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        let parent = me.mapping_add.clone();
                        me.edit_mapping(&parent, ext::Mapping::new(kind));
                    }
                });
                (label, act)
            })
            .collect();
        me.mapping_add.set_popover(Some(&menu_popover(kinds)));
        me.root.connect_map({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.refresh();
                }
            }
        });
        glib::timeout_add_seconds_local(REFRESH_SECONDS, {
            let me = Rc::downgrade(me);
            move || match me.upgrade() {
                Some(me) => {
                    if me.root.is_mapped() {
                        me.refresh();
                    }
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            }
        });
    }

    fn say(&self, problem: Option<&str>) {
        match problem {
            Some(problem) => {
                self.error
                    .set_label(&format(self.language, "extensions.failed", &[problem]));
                self.error.set_visible(true);
            }
            None => self.error.set_visible(false),
        }
    }

    /// Sends a change; the page then reads the daemon again. A refusal is said at the top of the page.
    fn act(self: &Rc<Self>, command: &'static str, args: Value) {
        self.changing.set(self.changing.get() + 1);
        self.say(None);
        let link = Arc::clone(&self.link);
        let task = gio::spawn_blocking(move || link.ask(command, args, CHANGE_PATIENCE));
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            let answer = task
                .await
                .unwrap_or_else(|_| Err("the question did not finish".to_owned()));
            me.changing.set(me.changing.get().saturating_sub(1));
            if let Err(problem) = answer {
                me.say(Some(&problem));
            }
            me.refresh();
        });
    }

    /// A new port while the share is on starts it again there; while it is off the port is only kept for the switch.
    fn change_port(self: &Rc<Self>) {
        let (enabled, port) = {
            let state = self.state.borrow();
            (state.lan.enabled, state.lan.port)
        };
        match ext::parse_port(&self.lan_port.text()) {
            Some(new) if enabled && new != port => self.act(ext::START_SHARE, ext::share_port(new)),
            Some(_) => {}
            None => self.say(Some(self.t("extensions.lan_share.port_invalid"))),
        }
    }

    fn refresh(self: &Rc<Self>) {
        if self.refreshing.get() || self.changing.get() > 0 {
            return;
        }
        self.refreshing.set(true);
        let link = Arc::clone(&self.link);
        let share = self.state.borrow().share.clone();
        let task = gio::spawn_blocking(move || fetch(&link, share));
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            let fetched = task.await.ok();
            me.refreshing.set(false);
            if let Some(fetched) = fetched {
                if me.changing.get() == 0 {
                    me.take(fetched);
                    me.draw();
                }
            }
        });
    }

    fn take(&self, fetched: Fetched) {
        let mut state = self.state.borrow_mut();
        state.asked = true;
        if !fetched.link_up {
            state.connected = false;
            return;
        }
        if let Some(snapshot) = &fetched.snapshot {
            state.decrypting = ext::decrypting(snapshot);
            state.connected = ext::connected(snapshot);
        }
        if let Some(root) = &fetched.root {
            state.root = Some(ext::read_root(root));
        }
        state.fingerprint = fetched.fingerprint.as_ref().and_then(ext::read_fingerprint);
        if let Some(plugins) = &fetched.plugins {
            state.plugins = ext::read_plugins(plugins);
        }
        if let Some(domains) = &fetched.domains {
            state.domains = ext::read_domains(domains);
        }
        if let Some(results) = &fetched.results {
            state.results = ext::read_results(results);
        }
        if let Some(mappings) = &fetched.mappings {
            state.mappings = ext::read_mappings(mappings);
        }
        if let Some(redirects) = &fetched.redirects {
            state.redirects = ext::read_redirects(redirects);
        }
        if let Some(auth) = &fetched.auth {
            state.auth = Some(ext::read_auth(auth));
        }
        state.capturing = fetched.capture.as_ref().is_some_and(ext::capture_on);
        if let Some(setup) = &fetched.setup {
            state.steps = ext::read_steps(setup);
        }
        if let Some(answer) = &fetched.share {
            state.lan = ext::read_share(answer);
        }
        let share = fetched.share.as_ref().and_then(ext::share_url);
        if share != state.share {
            state.qr = None;
        }
        if let Some(Value::String(svg)) = &fetched.qr {
            state.qr = Some(svg.clone());
        }
        state.share = share;
    }

    // ---- drawing

    /// Whether the section with this signature changed since it was drawn.
    fn fresh(&self, key: &'static str, signature: String) -> bool {
        let mut signatures = self.signatures.borrow_mut();
        if signatures.get(key) == Some(&signature) {
            return false;
        }
        signatures.insert(key, signature);
        true
    }

    fn folded(&self, key: &'static str) -> bool {
        !self.expanded.borrow().contains(key)
    }

    fn toggle_fold(self: &Rc<Self>, key: &'static str) {
        {
            let mut expanded = self.expanded.borrow_mut();
            if !expanded.remove(key) {
                expanded.insert(key);
            }
        }
        self.draw();
    }

    /// Puts rows on a list: the first few, a row that opens the rest, or the sentence that says there is nothing.
    fn fill(
        self: &Rc<Self>,
        key: &'static str,
        list: &gtk::ListBox,
        rows: Vec<gtk::ListBoxRow>,
        empty: &str,
    ) {
        clear(list);
        if rows.is_empty() {
            let (row, _) = list_row(empty);
            list.append(&row);
            tidy(list);
            return;
        }
        let total = rows.len();
        let limit = if self.folded(key) {
            ext::LIST_LIMIT
        } else {
            total
        };
        for row in rows.into_iter().take(limit) {
            list.append(&row);
        }
        if total > ext::LIST_LIMIT {
            let label = if self.folded(key) {
                format(
                    self.language,
                    "extensions.more",
                    &[&(total - ext::LIST_LIMIT).to_string()],
                )
            } else {
                self.t("extensions.showing_all").to_owned()
            };
            let more = text_button(&label);
            more.add_css_class("flat");
            more.connect_clicked({
                let me = Rc::downgrade(self);
                move |_| {
                    if let Some(me) = me.upgrade() {
                        me.toggle_fold(key);
                    }
                }
            });
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_child(Some(&more));
            list.append(&row);
        }
        tidy(list);
    }

    fn draw(self: &Rc<Self>) {
        let (connected_now, summary) = {
            let state = self.state.borrow();
            let answers = matches!(self.link.state(), LinkState::Connected { .. });
            let summary = if answers {
                format(
                    self.language,
                    "extensions.summary",
                    &[
                        &state.plugins.len().to_string(),
                        self.t(if state.decrypting {
                            "extensions.state.on"
                        } else {
                            "extensions.state.off"
                        }),
                    ],
                )
            } else {
                self.t("extensions.empty.core").to_owned()
            };
            // What the page is for comes first, always: the window's own check finds the page by this sentence.
            let summary = format!("{} {}", self.t("page.extensions.summary"), summary);
            (answers && state.connected, summary)
        };
        if self.summary.label() != summary {
            self.summary.set_label(&summary);
        }
        let folds = format!(
            "{:?}",
            self.expanded
                .borrow()
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
        );
        self.draw_https(connected_now);
        self.draw_setup(connected_now);
        self.draw_phone(connected_now);
        let (plugins, domains, results, mappings, redirects) = {
            let state = self.state.borrow();
            (
                state.plugins.clone(),
                state.domains.clone(),
                state.results.clone(),
                state.mappings.clone(),
                state.redirects.clone(),
            )
        };
        self.plugin_import.set_sensitive(connected_now);
        self.domain_add.set_sensitive(connected_now);
        self.redirect_add.set_sensitive(connected_now);
        self.mapping_add.set_sensitive(connected_now);
        self.clear_results
            .set_sensitive(connected_now && !results.is_empty());
        if self.fresh("plugins", format!("{plugins:?}{folds}")) {
            self.draw_plugins(plugins);
        }
        if self.fresh("domains", format!("{domains:?}{folds}")) {
            self.draw_domains(domains);
        }
        if self.fresh("results", format!("{results:?}{folds}")) {
            self.draw_results(results);
        }
        if self.fresh("mappings", format!("{mappings:?}{folds}")) {
            self.draw_mappings(mappings);
        }
        if self.fresh("redirects", format!("{redirects:?}{folds}")) {
            self.draw_redirects(redirects);
        }
    }

    fn draw_https(&self, connected: bool) {
        let state = self.state.borrow();
        // Only a change is written: a GtkSwitch that is set to what it already shows ends its toggle animation, and
        // a click that lands during it is swallowed.
        self.syncing.set(true);
        if self.decrypt.is_active() != state.decrypting {
            self.decrypt.set_active(state.decrypting);
        }
        self.syncing.set(false);
        self.decrypt.set_sensitive(connected);
        let (trusted, generated) = state
            .root
            .map_or((false, false), |root| (root.trusted, root.generated));
        let value = match state.root {
            None => self.t("extensions.root.unknown"),
            Some(_) if !generated => self.t("extensions.root.missing"),
            Some(_) if trusted => self.t("extensions.root.trusted"),
            Some(_) => self.t("extensions.root.untrusted"),
        };
        set_named(&self.root_value, value);
        set_named(
            &self.print_value,
            state.fingerprint.as_deref().unwrap_or("—"),
        );
        self.trust.set_sensitive(connected && !trusted);
        self.untrust.set_sensitive(connected && trusted);
        self.import_root.set_sensitive(connected);
    }

    fn draw_setup(&self, connected: bool) {
        let state = self.state.borrow();
        // While the core does not answer there is no view to read: the first step is to connect.
        let waiting = [String::from("connect")];
        let steps = if connected {
            &state.steps
        } else {
            &waiting[..]
        };
        let body = if steps.is_empty() {
            self.t("extensions.setup.ready").to_owned()
        } else {
            steps
                .iter()
                .enumerate()
                .map(|(index, step)| format!("{}. {}", index + 1, self.t(&ext::step_wording(step))))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if self.setup_text.label() != body {
            self.setup_text.set_label(&body);
            self.setup_text.update_property(&[
                gtk::accessible::Property::Label(self.t("extensions.debug_setup")),
                gtk::accessible::Property::Description(&body),
            ]);
        }
    }

    fn draw_phone(&self, connected: bool) {
        let state = self.state.borrow();
        self.syncing.set(true);
        let required = state.auth.as_ref().is_none_or(|auth| auth.required);
        if self.required.is_active() != required {
            self.required.set_active(required);
        }
        if self.lan_share.is_active() != state.lan.enabled {
            self.lan_share.set_active(state.lan.enabled);
        }
        self.syncing.set(false);
        self.lan_share.set_sensitive(connected);
        self.lan_port.set_sensitive(connected);
        // The field follows the core when the core's port changes; between two changes it keeps what is typed.
        if self.lan_port_shown.get() != Some(state.lan.port) && state.lan.port != 0 {
            self.lan_port_shown.set(Some(state.lan.port));
            self.lan_port.set_text(&state.lan.port.to_string());
        }
        match ext::share_address(&state.lan) {
            Some(address) => {
                set_named(&self.address_value, &address);
                self.address_row.set_visible(true);
            }
            None => self.address_row.set_visible(false),
        }
        let waiting = state.lan.enabled && !state.lan.running;
        self.waiting_row.set_visible(waiting);
        self.required
            .set_sensitive(connected && state.auth.is_some());
        set_named(
            &self.user_value,
            state
                .auth
                .as_ref()
                .map_or("—", |auth| auth.username.as_str()),
        );
        set_named(
            &self.password_value,
            state
                .auth
                .as_ref()
                .map_or("—", |auth| auth.password.as_str()),
        );
        self.copy.set_sensitive(state.auth.is_some());
        self.regenerate
            .set_sensitive(connected && state.auth.is_some());
        let picture = state
            .qr
            .as_ref()
            .and_then(|svg| gdk::Texture::from_bytes(&glib::Bytes::from(svg.as_bytes())).ok());
        match picture {
            Some(texture) => {
                self.qr_picture.set_paintable(Some(&texture));
                self.qr_picture.set_visible(true);
                self.qr_idle.set_visible(false);
            }
            None => {
                self.qr_picture.set_visible(false);
                self.qr_idle.set_visible(true);
            }
        }
    }

    fn draw_plugins(self: &Rc<Self>, plugins: Vec<ext::Plugin>) {
        let rows = plugins
            .into_iter()
            .map(|plugin| {
                let (row, line) = list_row(&plugin.name);
                line.append(&quiet(&ext::domains_text(self.language, &plugin.hostnames)));
                line.append(&quiet(self.t(ext::level_wording(&plugin.level))));
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&plugin.name]),
                    plugin.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let id = plugin.id.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                me.act(ext::PLUGIN_ENABLED, ext::plugin_enabled(&id, on));
                            }
                        }
                    },
                ));
                let me = Rc::downgrade(self);
                let for_view = (me.clone(), plugin.clone(), line.clone());
                let for_remove = (me, plugin.clone(), line.clone());
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&plugin.name]),
                    vec![
                        (
                            self.t("extensions.menu.view").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_view.0.upgrade() {
                                    me.show_plugin(&for_view.2, for_view.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                        (
                            self.t("extensions.menu.delete").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_remove.0.upgrade() {
                                    me.remove_plugin(&for_remove.2, for_remove.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                    ],
                ));
                row
            })
            .collect();
        self.fill(
            "plugins",
            &self.plugins.list,
            rows,
            self.t("extensions.plugin.empty"),
        );
    }

    fn draw_domains(self: &Rc<Self>, domains: Vec<ext::Domain>) {
        let rows = domains
            .into_iter()
            .map(|domain| {
                let (row, line) = list_row(&domain.pattern);
                line.append(&quiet(self.t(if domain.exclude {
                    "extensions.domain.exclude"
                } else {
                    "extensions.domain.decrypt"
                })));
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&domain.pattern]),
                    domain.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let pattern = domain.pattern.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                me.act(ext::DOMAIN_ENABLED, ext::domain_enabled(&pattern, on));
                            }
                        }
                    },
                ));
                let me = Rc::downgrade(self);
                let for_edit = (me.clone(), domain.clone(), line.clone());
                let for_remove = (me, domain.clone(), line.clone());
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&domain.pattern]),
                    vec![
                        (
                            self.t("extensions.menu.edit").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_edit.0.upgrade() {
                                    me.edit_domain(&for_edit.2, Some(for_edit.1.clone()));
                                }
                            }) as Box<dyn Fn()>,
                        ),
                        (
                            self.t("extensions.menu.delete").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_remove.0.upgrade() {
                                    me.remove_domain(&for_remove.2, for_remove.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                    ],
                ));
                row
            })
            .collect();
        self.fill(
            "domains",
            &self.domains.list,
            rows,
            self.t("extensions.domain.empty"),
        );
    }

    fn draw_results(self: &Rc<Self>, results: Vec<ext::HostResult>) {
        let rows = results
            .into_iter()
            .map(|result| {
                let (row, line) = list_row(&result.host);
                if let Some(reason) = result.last_failure.as_deref().filter(|_| result.failed > 0) {
                    line.append(&quiet(&format(
                        self.language,
                        "extensions.result.reason",
                        &[reason],
                    )));
                }
                let count = if result.failed > 0 {
                    format(
                        self.language,
                        "extensions.result.failed",
                        &[&result.decrypted.to_string(), &result.failed.to_string()],
                    )
                } else {
                    format(
                        self.language,
                        "extensions.result.ok",
                        &[&result.decrypted.to_string()],
                    )
                };
                line.append(&quiet(&count));
                row
            })
            .collect();
        self.fill(
            "results",
            &self.results.list,
            rows,
            self.t("extensions.results.empty"),
        );
    }

    fn draw_mappings(self: &Rc<Self>, mappings: Vec<ext::Mapping>) {
        let rows = mappings
            .into_iter()
            .map(|mapping| {
                let title = mapping.title().to_owned();
                let (row, line) = list_row(&title);
                line.append(&quiet(self.t(if mapping.kind == "remote" {
                    "extensions.mapping.remote"
                } else {
                    "extensions.mapping.local"
                })));
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&title]),
                    mapping.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let mapping = mapping.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                let mut changed = mapping.clone();
                                changed.enabled = on;
                                me.act(ext::SAVE_MAPPING, ext::save_mapping(&changed));
                            }
                        }
                    },
                ));
                let me = Rc::downgrade(self);
                let for_edit = (me.clone(), mapping.clone(), line.clone());
                let for_remove = (me, mapping.clone(), line.clone());
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&title]),
                    vec![
                        (
                            self.t("extensions.menu.edit").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_edit.0.upgrade() {
                                    me.edit_mapping(&for_edit.2, for_edit.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                        (
                            self.t("extensions.menu.delete").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_remove.0.upgrade() {
                                    me.remove_mapping(&for_remove.2, for_remove.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                    ],
                ));
                row
            })
            .collect();
        self.fill(
            "mappings",
            &self.mappings.list,
            rows,
            self.t("extensions.mapping.empty"),
        );
    }

    fn draw_redirects(self: &Rc<Self>, redirects: Vec<ext::Redirect>) {
        let all = Rc::new(redirects.clone());
        let rows = redirects
            .into_iter()
            .map(|redirect| {
                let title = redirect.title();
                let (row, line) = list_row(&title);
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&title]),
                    redirect.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let all = Rc::clone(&all);
                        let id = redirect.id.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                let changed: Vec<ext::Redirect> = all
                                    .iter()
                                    .cloned()
                                    .map(|mut entry| {
                                        if entry.id == id {
                                            entry.enabled = on;
                                        }
                                        entry
                                    })
                                    .collect();
                                me.act(ext::SAVE_REDIRECTS, ext::save_redirects(&changed));
                            }
                        }
                    },
                ));
                let mut items: Vec<(String, Box<dyn Fn()>)> = Vec::new();
                if redirect.draft.is_some() {
                    let me = Rc::downgrade(self);
                    let entry = redirect.clone();
                    let line = line.clone();
                    items.push((
                        self.t("extensions.menu.edit").to_owned(),
                        Box::new(move || {
                            if let Some(me) = me.upgrade() {
                                me.edit_redirect(&line, Some(entry.clone()));
                            }
                        }) as Box<dyn Fn()>,
                    ));
                }
                {
                    let me = Rc::downgrade(self);
                    let entry = redirect.clone();
                    let line = line.clone();
                    items.push((
                        self.t("extensions.menu.delete").to_owned(),
                        Box::new(move || {
                            if let Some(me) = me.upgrade() {
                                me.remove_redirect(&line, entry.clone());
                            }
                        }) as Box<dyn Fn()>,
                    ));
                }
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&title]),
                    items,
                ));
                row
            })
            .collect();
        self.fill(
            "redirects",
            &self.redirects.list,
            rows,
            self.t("extensions.redirect.empty"),
        );
    }

    // ---- confirmations and forms

    fn confirm_delete(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        heading: String,
        body: Option<&str>,
        command: &'static str,
        args: Value,
    ) {
        let me = Rc::clone(self);
        ask(
            parent,
            &heading,
            body,
            self.t("extensions.confirm.delete"),
            self.t("extensions.confirm.cancel"),
            true,
            move |yes| {
                if yes {
                    me.act(command, args.clone());
                }
            },
        );
    }

    fn remove_plugin(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, plugin: ext::Plugin) {
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.plugin.remove_title",
                &[&plugin.name],
            ),
            Some(self.t("extensions.plugin.remove_body")),
            ext::REMOVE_PLUGIN,
            ext::id(&plugin.id),
        );
    }

    fn remove_domain(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, domain: ext::Domain) {
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.domain.remove_title",
                &[&domain.pattern],
            ),
            None,
            ext::REMOVE_DOMAIN,
            ext::remove_domain(&domain.pattern),
        );
    }

    fn remove_mapping(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, mapping: ext::Mapping) {
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.mapping.remove_title",
                &[mapping.title()],
            ),
            None,
            ext::REMOVE_MAPPING,
            ext::id(&mapping.id),
        );
    }

    fn remove_redirect(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, redirect: ext::Redirect) {
        let rest: Vec<ext::Redirect> = self
            .state
            .borrow()
            .redirects
            .iter()
            .filter(|entry| entry.id != redirect.id)
            .cloned()
            .collect();
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.redirect.remove_title",
                &[&redirect.title()],
            ),
            None,
            ext::SAVE_REDIRECTS,
            ext::save_redirects(&rest),
        );
    }

    fn show_plugin(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, plugin: ext::Plugin) {
        let link = Arc::clone(&self.link);
        let id = plugin.id.clone();
        let task =
            gio::spawn_blocking(move || link.ask(ext::PLUGIN_DETAILS, ext::id(&id), ASK_PATIENCE));
        let me = Rc::clone(self);
        let parent: gtk::Widget = parent.as_ref().clone();
        glib::spawn_future_local(async move {
            let Ok(Ok(answer)) = task.await else { return };
            let details = ext::read_plugin_details(&answer);
            let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
            body.append(&note(&plugin.hostnames.join(", ")));
            body.append(&note(&format(
                me.language,
                "extensions.plugin.lines",
                &[
                    &details.supported.to_string(),
                    &details.partial.to_string(),
                    &details.unsupported.to_string(),
                    &details.deferred.to_string(),
                ],
            )));
            if !details.scripts.is_empty() {
                body.append(&note(&format!(
                    "{}: {}",
                    me.t("extensions.plugin.scripts"),
                    details.scripts.join(", ")
                )));
            }
            let (report, view) = area(&plugin.name, &details.report, 140);
            view.set_editable(false);
            body.append(&report);
            body.set_width_request(420);
            let dialog = adw::AlertDialog::new(
                Some(&format(
                    me.language,
                    "extensions.plugin.details_title",
                    &[&plugin.name],
                )),
                None,
            );
            dialog.set_extra_child(Some(&body));
            dialog.add_response(CANCEL, me.t("action.close"));
            dialog.set_close_response(CANCEL);
            dialog.present(Some(&parent));
        });
    }

    fn import_plugin(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (url_box, url) = field(self.language, self.t("extensions.plugin.url"), "");
        let (text_box, pasted) = area(self.t("extensions.plugin.text"), "", 110);
        let source = Rc::new(RefCell::new(String::new()));
        let file = text_button(self.t("extensions.plugin.file"));
        file.set_halign(gtk::Align::Start);
        file.connect_clicked({
            let pasted = pasted.clone();
            let url = url.clone();
            let source = Rc::clone(&source);
            move |button| {
                let Some(window) = button.root().and_downcast::<gtk::Window>() else {
                    return;
                };
                let pasted = pasted.clone();
                let url = url.clone();
                let source = Rc::clone(&source);
                glib::spawn_future_local(async move {
                    let chosen = gtk::FileDialog::new().open_future(Some(&window)).await;
                    let Ok(file) = chosen else { return };
                    let Ok((bytes, _)) = file.load_contents_future().await else {
                        return;
                    };
                    pasted.buffer().set_text(&String::from_utf8_lossy(&bytes));
                    *source.borrow_mut() = file
                        .basename()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    url.set_text("");
                });
            }
        });
        body.append(&url_box);
        body.append(&text_box);
        body.append(&file);
        body.append(&note(self.t("extensions.plugin.note")));
        let me = Rc::clone(self);
        form(
            parent,
            self.language,
            self.t("extensions.plugin.title"),
            &body,
            self.t("extensions.import"),
            move || {
                let address = url.text().trim().to_owned();
                let content = area_text(&pasted);
                if !address.is_empty() {
                    me.act(ext::IMPORT_URL, json!({ "url": address }));
                } else if !content.trim().is_empty() {
                    me.act(
                        ext::IMPORT_TEXT,
                        ext::plugin_text(&content, &source.borrow()),
                    );
                } else {
                    me.say(Some(me.t("extensions.plugin.url")));
                }
            },
        );
    }

    fn import_root_form(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (certificate_box, certificate) = area(self.t("extensions.root_import.cert"), "", 110);
        let (key_box, key) = area(self.t("extensions.root_import.key"), "", 110);
        body.append(&certificate_box);
        body.append(&key_box);
        body.append(&note(self.t("extensions.root_import.note")));
        let me = Rc::clone(self);
        form(
            parent,
            self.language,
            self.t("extensions.root_import.title"),
            &body,
            self.t("extensions.import"),
            move || {
                let (cert, private) = (area_text(&certificate), area_text(&key));
                if cert.trim().is_empty() {
                    me.say(Some(me.t("extensions.root_import.cert")));
                } else if private.trim().is_empty() {
                    me.say(Some(me.t("extensions.root_import.key")));
                } else {
                    me.act(ext::ROOT_IMPORT, ext::root_import(&cert, &private));
                }
            },
        );
    }

    fn edit_domain(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, domain: Option<ext::Domain>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (host_box, host) = field(
            self.language,
            self.t("extensions.domain.field"),
            domain.as_ref().map_or("", |domain| domain.pattern.as_str()),
        );
        // Whether the domain is decrypted or never decrypted: two kinds, chosen from a list.
        let kind = gtk::DropDown::from_strings(&[
            self.t("extensions.domain.decrypt"),
            self.t("extensions.domain.exclude"),
        ]);
        kind.set_selected(u32::from(
            domain.as_ref().is_some_and(|domain| domain.exclude),
        ));
        crate::overview_page::name_dropdown(&kind, self.t("extensions.domain.kind"), None);
        body.append(&host_box);
        body.append(&kind);
        body.append(&note(self.t("extensions.domain.note")));
        let heading = match &domain {
            Some(domain) => format(
                self.language,
                "extensions.domain.edit_title",
                &[&domain.pattern],
            ),
            None => self.t("extensions.domain.add_title").to_owned(),
        };
        let confirm = self.t(if domain.is_some() {
            "extensions.confirm.save"
        } else {
            "extensions.confirm.add"
        });
        let me = Rc::clone(self);
        form(parent, self.language, &heading, &body, confirm, move || {
            let name = host.text().trim().to_owned();
            if name.is_empty() {
                me.say(Some(me.t("extensions.domain.field")));
                return;
            }
            match &domain {
                Some(domain) => me.act(
                    ext::EDIT_DOMAIN,
                    ext::edit_domain(&domain.pattern, &name, kind.selected() == 1),
                ),
                None => me.act(
                    ext::ADD_DOMAIN,
                    ext::add_domain(&name, kind.selected() == 1),
                ),
            }
        });
    }

    fn edit_mapping(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, mapping: ext::Mapping) {
        let new = mapping.id.is_empty();
        let remote = mapping.kind == "remote";
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (name_box, name) = field(
            self.language,
            self.t("extensions.mapping.name"),
            &mapping.name,
        );
        let kinds = ["url", "prefix", "regex"];
        let labels: Vec<&str> = kinds
            .iter()
            .map(|kind| self.t(&format!("extensions.mapping.match.{kind}")))
            .collect();
        let matching = gtk::DropDown::from_strings(&labels);
        matching.set_selected(
            kinds
                .iter()
                .position(|kind| *kind == mapping.matching)
                .unwrap_or(0) as u32,
        );
        crate::overview_page::name_dropdown(&matching, self.t("extensions.mapping.match"), None);
        let (pattern_box, pattern) = field(
            self.language,
            self.t("extensions.mapping.pattern"),
            &mapping.pattern,
        );
        let (status_box, status) = field(
            self.language,
            self.t("extensions.mapping.status"),
            &mapping.status.to_string(),
        );
        let (headers_box, headers) = area(
            self.t("extensions.mapping.headers"),
            &ext::headers_text(&mapping.headers),
            70,
        );
        let (body_box, content) = area(self.t("extensions.mapping.body"), &mapping.body, 100);
        let (target_box, target) = field(
            self.language,
            self.t("extensions.mapping.target"),
            &mapping.target,
        );
        body.append(&name_box);
        body.append(&matching);
        body.append(&pattern_box);
        if remote {
            body.append(&target_box);
        } else {
            body.append(&status_box);
            body.append(&headers_box);
            body.append(&body_box);
        }
        body.append(&note(self.t("extensions.mapping.note")));
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(480);
        scroll.set_child(Some(&body));
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        holder.append(&scroll);
        let heading = if new {
            self.t("extensions.mapping.add_title").to_owned()
        } else {
            format(
                self.language,
                "extensions.mapping.edit_title",
                &[mapping.title()],
            )
        };
        let confirm = self.t(if new {
            "extensions.confirm.add"
        } else {
            "extensions.confirm.save"
        });
        let me = Rc::clone(self);
        form(
            parent,
            self.language,
            &heading,
            &holder,
            confirm,
            move || {
                let mut saved = mapping.clone();
                saved.name = name.text().trim().to_owned();
                saved.matching = kinds[(matching.selected() as usize).min(2)].to_owned();
                saved.pattern = pattern.text().trim().to_owned();
                if saved.pattern.is_empty() {
                    me.say(Some(me.t("extensions.mapping.pattern")));
                    return;
                }
                if remote {
                    saved.target = target.text().trim().to_owned();
                    if saved.target.is_empty() {
                        me.say(Some(me.t("extensions.mapping.target")));
                        return;
                    }
                } else {
                    let Ok(code) = status.text().trim().parse::<u16>() else {
                        me.say(Some(me.t("extensions.mapping.status")));
                        return;
                    };
                    saved.status = code;
                    saved.headers = ext::parse_headers(&area_text(&headers));
                    saved.body = area_text(&content);
                }
                me.act(ext::SAVE_MAPPING, ext::save_mapping(&saved));
            },
        );
    }

    fn edit_redirect(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        redirect: Option<ext::Redirect>,
    ) {
        let draft = redirect
            .as_ref()
            .and_then(|redirect| redirect.draft.clone());
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (source_box, source) = field(
            self.language,
            self.t("extensions.redirect.source"),
            draft.as_ref().map_or("", |draft| draft.source.as_str()),
        );
        let (ports_box, ports) = field(
            self.language,
            self.t("extensions.redirect.ports"),
            draft.as_ref().map_or("", |draft| draft.ports.as_str()),
        );
        let kinds = ["any", "tcp", "udp"];
        let network =
            gtk::DropDown::from_strings(&[self.t("extensions.redirect.network.any"), "TCP", "UDP"]);
        network.set_selected(
            kinds
                .iter()
                .position(|kind| Some(*kind) == draft.as_ref().map(|draft| draft.network.as_str()))
                .unwrap_or(0) as u32,
        );
        crate::overview_page::name_dropdown(&network, self.t("extensions.redirect.network"), None);
        let (target_box, target) = field(
            self.language,
            self.t("extensions.redirect.target"),
            redirect
                .as_ref()
                .map_or("", |redirect| redirect.target.as_str()),
        );
        body.append(&source_box);
        body.append(&ports_box);
        body.append(&network);
        body.append(&target_box);
        let heading = self.t(if redirect.is_some() {
            "extensions.redirect.edit_title"
        } else {
            "extensions.redirect.add_title"
        });
        let confirm = self.t(if redirect.is_some() {
            "extensions.confirm.save"
        } else {
            "extensions.confirm.add"
        });
        let me = Rc::clone(self);
        form(parent, self.language, heading, &body, confirm, move || {
            let (from, to) = (
                source.text().trim().to_owned(),
                target.text().trim().to_owned(),
            );
            if from.is_empty() {
                me.say(Some(me.t("extensions.redirect.source")));
            } else if to.is_empty() {
                me.say(Some(me.t("extensions.redirect.target")));
            } else {
                me.act(
                    ext::ADD_REDIRECT,
                    ext::add_redirect(
                        &from,
                        ports.text().trim(),
                        kinds[(network.selected() as usize).min(2)],
                        &to,
                        redirect.as_ref().map(|redirect| redirect.id.as_str()),
                    ),
                );
            }
        });
    }
}
