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

mod draw;
mod edit;
mod environments;
mod plugin_redirects;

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
    decrypting: bool,
    capturing: bool,
    root: Option<ext::Root>,
    fingerprint: Option<String>,
    plugins: Vec<ext::Plugin>,
    domains: Vec<ext::Domain>,
    results: Vec<ext::HostResult>,
    mappings: Vec<ext::Mapping>,
    redirects: Vec<ext::Redirect>,
    environments: crate::environments::Environments,
    environment_status: crate::environments::Status,
    /// What the latest connection test of an entry said, by entry id.
    probes: HashMap<String, String>,
    plugin_redirects: Vec<ext::PluginRedirect>,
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
    environments: Option<Value>,
    environment_status: Option<Value>,
    plugin_redirects: Option<Value>,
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
            environments: None,
            environment_status: None,
            plugin_redirects: None,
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
        environments: ask(crate::environments::LIST, json!({})),
        environment_status: ask(crate::environments::STATUS, json!({})),
        plugin_redirects: ask(ext::PLUGIN_REDIRECTS, json!({})),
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
    /// What the latest deletion removed, by name (D8).
    done: gtk::Label,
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
    environment_widgets: environments::Widgets,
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
    parent: &gtk::Widget,
    heading: &str,
    body: Option<&str>,
    confirm: &str,
    cancel: &str,
    destructive: bool,
    done: Box<dyn Fn(bool)>,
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
pub fn confirm_decrypt(language: Language, parent: &gtk::Widget, done: Box<dyn Fn(bool)>) {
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
    parent: &gtk::Widget,
    language: Language,
    heading: &str,
    body: &gtk::Box,
    confirm: &str,
    submit: Box<dyn Fn()>,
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
        let environment_widgets = environments::Widgets::new(language);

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
        gtk::prelude::EditableExt::set_alignment(&lan_port, 1.0);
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
        let (waiting_row, _) = list_row(t("extensions.lan_share.waiting"));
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
        let done = gtk::Label::new(None);
        done.set_widget_name("extensions-done");
        done.set_xalign(0.0);
        done.set_wrap(true);
        done.set_visible(false);
        column.append(&done);
        for part in [&plugins, &https, &setup, &domains, &results, &mappings] {
            column.append(&part.root);
        }
        column.append(&environment_widgets.root);
        for part in [&redirects, &phone] {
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
            done,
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
            environment_widgets,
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
                let root = me.root.upcast_ref();
                confirm_decrypt(
                    me.language,
                    root,
                    Box::new(move |accepted| {
                        if accepted {
                            page.act(ext::ENABLE, json!({}));
                        } else {
                            page.syncing.set(true);
                            if switch.is_active() {
                                switch.set_active(false);
                            }
                            page.syncing.set(false);
                        }
                    }),
                );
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
                    button.upcast_ref(),
                    me.t("extensions.lan_auth.regenerate_title"),
                    Some(me.t("extensions.lan_auth.regenerate_body")),
                    me.t("extensions.confirm.regenerate"),
                    me.t("extensions.confirm.cancel"),
                    false,
                    Box::new(move |yes| {
                        if yes {
                            page.act(ext::REGENERATE_AUTH, json!({}));
                        }
                    }),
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
                    me.edit_domain(button.upcast_ref(), None);
                }
            }
        });
        me.redirect_add.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.edit_redirect(button.upcast_ref(), None);
                }
            }
        });
        Self::wire_environments(me);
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
                        me.edit_mapping(parent.upcast_ref(), ext::Mapping::new(kind));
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
        self.done.set_visible(false);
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
        self.act_saying(command, args, None);
    }

    /// As [`Self::act`], then says `done` once the daemon has taken the change.
    fn act_saying(self: &Rc<Self>, command: &'static str, args: Value, done: Option<String>) {
        self.changing.set(self.changing.get() + 1);
        self.say(None);
        let me = Rc::clone(self);
        let answered = move |answer: Result<Value, String>| {
            me.changing.set(me.changing.get().saturating_sub(1));
            match answer {
                Err(problem) => {
                    // The lists still show what was refused: draw them again from the core.
                    me.signatures.borrow_mut().clear();
                    me.say(Some(&problem));
                }
                Ok(_) => {
                    if let Some(done) = done {
                        me.done.set_label(&done);
                        me.done.set_visible(true);
                    }
                }
            }
            me.refresh();
        };
        crate::activity_page::ask_then(
            &self.link,
            command,
            args,
            CHANGE_PATIENCE,
            "the question did not finish",
            Box::new(answered),
        );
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
            return;
        }
        if let Some(snapshot) = &fetched.snapshot {
            state.decrypting = ext::decrypting(snapshot);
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
        if let Some(environments) = &fetched.environments {
            let environments = crate::environments::read(environments);
            // A test belongs to the entry as it was: another environment or a changed entry starts over.
            if environments != state.environments {
                state.probes.clear();
            }
            state.environments = environments;
        }
        if let Some(status) = &fetched.environment_status {
            state.environment_status = crate::environments::read_status(status);
        }
        if let Some(redirects) = &fetched.plugin_redirects {
            state.plugin_redirects = ext::read_plugin_redirects(redirects);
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
}
