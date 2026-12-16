//! The segment of this device on the mesh page (docs/mesh-ui.md, "本机"): who the device is, its region, the two
//! roles, the subnets it advertises and how it runs. What it says is decided in [`crate::mesh_own`]
//! ([`OwnShown`]); this draws it with the cards, rows and cells of the tables, a native switch for each role (a
//! setting that takes effect at once) and a text button on the rows that ask for something.
//!
//! Each part is a heading over one rounded card of rows with hairlines. The rows are as high as the rows of the
//! tables; a switch row is the libadwaita one. A control that sends something is asked through [`Act`], which
//! gets the control too: the page makes it wait for the answer.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::mesh::{Words, UNKNOWN};
use crate::mesh_own::{
    grants_visible, Advertise, AdvertisedShown, OwnLine, OwnShown, RegionShown, RolesShown,
    WaypointShown, GRANTS_FOLDED,
};
use crate::mesh_page::{dot, frame_with, line, quiet, ROW_HEIGHT};
use crate::mesh_paths_page::{card, section};

/// A row with a second line under its sentence.
const STACKED_HEIGHT: i32 = 56;

/// What the user asked for on this segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// Open the form that asks for another region.
    RequestRegion,
    /// Withdraw the request that waits or was refused.
    WithdrawRegion,
    /// Relay for the other members, or stop.
    Relay(bool),
    /// Host mode on or off.
    HostMode(bool),
    /// Advertise a range this device could.
    Advertise(String),
    /// Stop advertising a range.
    Withdraw(String),
    /// Serve as a bidirectional waypoint, or stop.
    Waypoint(bool),
    /// Open the form that grants a member one range.
    GrantAdd,
    /// Take back the grant at this place of the list (the page says so and offers the way back).
    GrantRemove(usize),
    /// Show all the grants, or fold them to the first five again.
    ToggleGrants,
}

/// What is done with a request, and the control that made it, which waits for the answer.
pub type Act = Rc<dyn Fn(Do, gtk::Widget)>;

/// The side of the square buttons at the end of a row, in logical pixels: the copy button and the menu of a row.
pub(crate) const TOOL: i32 = 28;

/// The parts, one under another.
pub fn build(words: &Words, own: &OwnShown, act: &Act, grants_all: bool) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 24);
    page.set_widget_name("mesh-own-parts");
    // One column of keys for the whole page, so that the values of every card start at the same place.
    let keys = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    if !own.identity.is_empty() {
        let title = words.get("mesh.own.identity");
        page.append(&section(
            &title,
            "mesh-own-identity",
            &facts(
                words,
                "mesh-own-identity-card",
                &title,
                &own.identity,
                &keys,
            ),
            None,
        ));
    }
    if let Some(region) = &own.region {
        let title = words.get("mesh.region");
        page.append(&section(
            &title,
            "mesh-own-region-part",
            &region_card(words, &title, region, act, &keys),
            None,
        ));
    }
    if let Some(roles) = &own.roles {
        let title = words.get("mesh.own.roles");
        page.append(&section(
            &title,
            "mesh-own-roles",
            &roles_card(words, &title, roles, act),
            None,
        ));
    }
    if let Some(waypoint) = &own.waypoint {
        let title = words.get("mesh.waypoint.title");
        page.append(&section(
            &title,
            "mesh-own-waypoint-part",
            &waypoint_card(&title, waypoint, act),
            None,
        ));
        if let Some(part) = grants_part(words, waypoint, act, grants_all) {
            page.append(&part);
        }
    }
    if let Some(rows) = &own.advertising {
        let title = words.get("mesh.own.advertised");
        page.append(&section(
            &title,
            "mesh-own-advertised",
            &advertised_card(words, &title, rows, own.advertising_empty.as_deref(), act),
            None,
        ));
    }
    if !own.running.is_empty() {
        let title = words.get("mesh.own.running");
        page.append(&section(
            &title,
            "mesh-own-running",
            &facts(words, "mesh-own-running-card", &title, &own.running, &keys),
            None,
        ));
    }
    page
}

/// A card of keys and their values, the keys in one column.
fn facts(
    words: &Words,
    name: &str,
    title: &str,
    lines: &[OwnLine],
    keys: &gtk::SizeGroup,
) -> gtk::ListBox {
    let list = card(name, title);
    for (place, fact) in lines.iter().enumerate() {
        list.append(&fact_row(words, fact, keys, place > 0));
    }
    list
}

/// One key and its value. An address or a domain is in the address font and can be selected; a value that is
/// copied has the button that does (it says 「已复制」 for a moment).
fn fact_row(
    words: &Words,
    fact: &OwnLine,
    keys: &gtk::SizeGroup,
    separated: bool,
) -> gtk::ListBoxRow {
    let key = gtk::Label::new(Some(fact.label.as_str()));
    key.set_xalign(0.0);
    key.set_valign(gtk::Align::BaselineFill);
    key.add_css_class("mesh-quiet");
    keys.add_widget(&key);
    let value = gtk::Label::new(Some(fact.value.as_str()));
    value.set_widget_name(&format!("mesh-own-{}", fact.key));
    value.set_xalign(0.0);
    value.set_valign(gtk::Align::BaselineFill);
    value.set_tooltip_text(Some(fact.value.as_str()));
    if fact.mono {
        value.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        value.set_selectable(true);
        value.add_css_class("monospace");
        value.add_css_class("numeric");
    } else {
        value.set_ellipsize(gtk::pango::EllipsizeMode::End);
    }
    if fact.value == UNKNOWN {
        value.add_css_class("mesh-missing");
    }
    let row_line = line();
    row_line.append(&key);
    row_line.append(&value);
    // The room that is left is after the value, so that the key and the value are one pair on the left of the row.
    row_line.append(&filler());
    if let Some(copy) = &fact.copy {
        let button = crate::mesh_detail::copy_button(words, copy, &fact.value);
        button.set_widget_name(&format!("mesh-own-{}-copy", fact.key));
        button.add_css_class("mesh-copy");
        button.set_size_request(TOOL, TOOL);
        row_line.append(&button);
    }
    let row = frame_with(&row_line, &key, &[&value], separated, ROW_HEIGHT);
    row.set_focusable(false);
    row.update_property(&[
        gtk::accessible::Property::Label(fact.label.as_str()),
        gtk::accessible::Property::Description(fact.value.as_str()),
    ]);
    row
}

/// The room between what stands at the start of a row and what stands at its end.
fn filler() -> gtk::Box {
    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_hexpand(true);
    space
}

/// A button with words at the end of a row.
fn row_button(label: &str, name: &str, description: &str) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.set_widget_name(name);
    button.add_css_class("mesh-row-button");
    button.set_valign(gtk::Align::Center);
    // Said with what it is about, so that the buttons of a list are told apart.
    button.update_property(&[
        gtk::accessible::Property::Label(label),
        gtk::accessible::Property::Description(description),
    ]);
    button
}

/// A press of a button asks the page for something, and the button waits for the answer.
fn ask(button: &gtk::Button, act: &Act, what: Do) {
    let act = Rc::clone(act);
    button.connect_clicked(move |button| act(what.clone(), button.clone().upcast()));
}

fn region_card(
    words: &Words,
    title: &str,
    region: &RegionShown,
    act: &Act,
    keys: &gtk::SizeGroup,
) -> gtk::ListBox {
    let list = card("mesh-own-region-card", title);
    // The region and why it is there; the button that asks for another one is at the end of the row.
    let key = gtk::Label::new(Some(words.get("mesh.region.current").as_str()));
    key.set_xalign(0.0);
    key.set_valign(gtk::Align::BaselineFill);
    key.add_css_class("mesh-quiet");
    keys.add_widget(&key);
    let value = gtk::Label::new(Some(region.current.as_str()));
    value.set_widget_name("mesh-own-region");
    value.set_xalign(0.0);
    value.set_hexpand(true);
    value.set_valign(gtk::Align::BaselineFill);
    value.set_ellipsize(gtk::pango::EllipsizeMode::End);
    value.set_tooltip_text(Some(region.current.as_str()));
    let first = line();
    first.append(&key);
    first.append(&value);
    if region.can_request {
        let request = words.get("mesh.region.request");
        let button = row_button(&request, "mesh-own-region-request", &region.current);
        ask(&button, act, Do::RequestRegion);
        first.append(&button);
    }
    // The one action of the card is always here, at the end of the region row: ask for a change, or take the
    // request that waits back.
    if region.can_withdraw {
        let withdraw = words.get("mesh.region.withdraw");
        let button = row_button(&withdraw, "mesh-own-region-withdraw", &region.current);
        ask(&button, act, Do::WithdrawRegion);
        first.append(&button);
    }
    let row = frame_with(&first, &key, &[&value], false, ROW_HEIGHT);
    row.set_focusable(false);
    row.update_property(&[
        gtk::accessible::Property::Label(words.get("mesh.region.current").as_str()),
        gtk::accessible::Property::Description(region.current.as_str()),
    ]);
    list.append(&row);

    if let Some(status) = &region.status {
        // The state of the request (a dot and a sentence), and under it, as its subtitle, the reason it was refused.
        let state = line();
        state.append(&dot(status.tone));
        let sentence = gtk::Label::new(Some(status.text.as_str()));
        sentence.set_widget_name("mesh-own-region-status");
        sentence.set_xalign(0.0);
        sentence.set_hexpand(true);
        sentence.set_ellipsize(gtk::pango::EllipsizeMode::End);
        sentence.set_tooltip_text(Some(status.text.as_str()));
        let reason = status.reason.as_ref().map(|reason| {
            let text = quiet(reason);
            text.set_widget_name("mesh-own-region-reason");
            text.set_hexpand(true);
            text.set_tooltip_text(Some(reason.as_str()));
            text
        });
        let row = match &reason {
            Some(text) => {
                let stack = gtk::Box::new(gtk::Orientation::Vertical, 2);
                stack.set_hexpand(true);
                stack.append(&sentence);
                stack.append(text);
                state.append(&stack);
                frame_with(&state, &sentence, &[text], true, STACKED_HEIGHT)
            }
            None => {
                state.append(&sentence);
                frame_with(&state, &sentence, &[], true, ROW_HEIGHT)
            }
        };
        row.set_focusable(false);
        row.update_property(&[gtk::accessible::Property::Label(status.text.as_str())]);
        if let Some(reason) = &status.reason {
            row.update_property(&[gtk::accessible::Property::Description(reason.as_str())]);
        }
        list.append(&row);
    }
    list
}

/// A role is a native switch that takes effect at once: a press sends it, and a refusal puts it back. A role that
/// needs a word of explanation has it under its name, in the row's secondary line.
fn role_row(
    label: &str,
    note: Option<&str>,
    name: &str,
    on: bool,
    act: &Act,
    what: fn(bool) -> Do,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::new();
    row.set_widget_name(name);
    row.add_css_class("mesh-switch-row");
    row.set_use_markup(false);
    row.set_title(label);
    if let Some(note) = note {
        row.set_subtitle(note);
    }
    row.set_active(on);
    row.connect_active_notify({
        let act = Rc::clone(act);
        move |row| act(what(row.is_active()), row.clone().upcast())
    });
    row
}

fn roles_card(words: &Words, title: &str, roles: &RolesShown, act: &Act) -> gtk::ListBox {
    let list = card("mesh-own-roles-card", title);
    if let Some(relay) = roles.relay {
        list.append(&role_row(
            &words.get("mesh.role.relay"),
            Some(&words.get("mesh.role.relay_note")),
            "mesh-own-relay",
            relay,
            act,
            Do::Relay,
        ));
    }
    if let Some(host) = roles.host_mode {
        list.append(&role_row(
            &words.get("mesh.role.host_mode"),
            None,
            "mesh-own-host-mode",
            host,
            act,
            Do::HostMode,
        ));
    }
    list
}

/// The setting 「作为双向途经点」: a native switch that takes effect at once, alone in its group (N27). Read-only, the
/// switch is not there to press.
fn waypoint_card(title: &str, waypoint: &WaypointShown, act: &Act) -> gtk::ListBox {
    let list = card("mesh-own-waypoint-card", title);
    let switch = role_row(
        title,
        Some(waypoint.note.as_str()),
        "mesh-own-waypoint",
        waypoint.enabled,
        act,
        Do::Waypoint,
    );
    switch.set_sensitive(waypoint.can_switch);
    list.append(&switch);
    list
}

/// The grants, in the group under the switch: a verified member and one range each (the range in the address font, on
/// the row's one line), with the button that takes it back. More than five fold (N26). The group says what turning the
/// setting off or taking a grant back does in its last line; it is in the section's heading that a grant is added.
fn grants_part(words: &Words, waypoint: &WaypointShown, act: &Act, all: bool) -> Option<gtk::Box> {
    if waypoint.grants.is_empty() && !waypoint.can_edit {
        return None;
    }
    let title = words.get("mesh.waypoint.grants");
    let list = card("mesh-own-waypoint-grants-card", &title);
    if waypoint.grants.is_empty() {
        let note = quiet(&words.get("mesh.waypoint.grant_none"));
        note.set_widget_name("mesh-own-waypoint-none");
        note.set_hexpand(true);
        let item = line();
        item.append(&note);
        let row = frame_with(&item, &note, &[], false, ROW_HEIGHT);
        row.set_focusable(false);
        row.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.waypoint.grant_none").as_str(),
        )]);
        list.append(&row);
    }
    let shown = grants_visible(waypoint.grants.len(), all);
    for (place, grant) in waypoint.grants.iter().take(shown).enumerate() {
        let name = gtk::Label::new(Some(grant.name.as_str()));
        name.set_widget_name(&format!("mesh-own-waypoint-grant-{place}"));
        name.set_xalign(0.0);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_tooltip_text(Some(grant.name.as_str()));
        let target = gtk::Label::new(Some(grant.target.as_str()));
        target.set_xalign(0.0);
        target.set_hexpand(true);
        target.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        target.set_selectable(true);
        target.add_css_class("monospace");
        target.add_css_class("numeric");
        target.set_tooltip_text(Some(grant.target.as_str()));
        let item = line();
        item.append(&name);
        item.append(&target);
        if waypoint.can_edit {
            let button = row_button(
                &words.get("mesh.waypoint.grant_remove"),
                &format!("mesh-own-waypoint-grant-{place}-remove"),
                &format!("{} {}", grant.name, grant.target),
            );
            ask(&button, act, Do::GrantRemove(place));
            item.append(&button);
        }
        let row = frame_with(&item, &name, &[&target], place > 0, ROW_HEIGHT);
        row.set_focusable(false);
        row.update_property(&[
            gtk::accessible::Property::Label(grant.name.as_str()),
            gtk::accessible::Property::Description(grant.target.as_str()),
        ]);
        list.append(&row);
    }
    if waypoint.can_edit {
        let revoke = quiet(&words.get("mesh.waypoint.revoke_note"));
        revoke.set_widget_name("mesh-own-waypoint-revoke-note");
        revoke.set_wrap(true);
        let item = line();
        item.append(&revoke);
        let row = frame_with(&item, &revoke, &[], true, ROW_HEIGHT);
        row.set_focusable(false);
        list.append(&row);
    }
    let add = waypoint.can_edit.then(|| {
        let add = row_button(
            &words.get("mesh.waypoint.grant_add"),
            "mesh-own-waypoint-grant-add",
            &title,
        );
        ask(&add, act, Do::GrantAdd);
        add
    });
    let part = section(&title, "mesh-own-grants-part", &list, add.as_ref());
    if waypoint.grants.len() > GRANTS_FOLDED {
        let label = if all {
            words.get("mesh.path.show_less")
        } else {
            words.fmt("mesh.path.show_all", &[&waypoint.grants.len().to_string()])
        };
        let toggle = gtk::Button::with_label(&label);
        toggle.set_widget_name("mesh-own-waypoint-grants-all");
        toggle.add_css_class("flat");
        toggle.set_halign(gtk::Align::Start);
        ask(&toggle, act, Do::ToggleGrants);
        part.append(&toggle);
    }
    Some(part)
}

fn advertised_card(
    words: &Words,
    title: &str,
    rows: &[AdvertisedShown],
    empty: Option<&str>,
    act: &Act,
) -> gtk::ListBox {
    let list = card("mesh-own-advertised-card", title);
    if let Some(empty) = empty {
        let note = quiet(empty);
        note.set_widget_name("mesh-own-advertised-none");
        note.set_hexpand(true);
        let none = line();
        none.append(&note);
        let row = frame_with(&none, &note, &[], false, ROW_HEIGHT);
        row.set_focusable(false);
        row.update_property(&[gtk::accessible::Property::Label(empty)]);
        list.append(&row);
        return list;
    }
    for (place, row) in rows.iter().enumerate() {
        let cidr = gtk::Label::new(Some(row.cidr.as_str()));
        cidr.set_widget_name(&format!("mesh-own-subnet-{}", row.cidr));
        cidr.set_xalign(0.0);
        cidr.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        cidr.set_selectable(true);
        cidr.add_css_class("monospace");
        cidr.add_css_class("numeric");
        cidr.set_tooltip_text(Some(row.cidr.as_str()));
        let hint = quiet(row.hint.as_deref().unwrap_or_default());
        hint.set_visible(row.hint.is_some());
        if let Some(text) = &row.hint {
            hint.set_tooltip_text(Some(text.as_str()));
        } else {
            cidr.set_hexpand(true);
        }
        let item = line();
        item.append(&cidr);
        item.append(&hint);
        if row.hint.is_some() {
            item.append(&filler());
        }
        if let Some(action) = row.action {
            let (label, what, kind) = match action {
                Advertise::Start => (
                    words.get("mesh.advertise.start"),
                    Do::Advertise(row.cidr.clone()),
                    "advertise",
                ),
                Advertise::Stop => (
                    words.get("mesh.advertise.stop"),
                    Do::Withdraw(row.cidr.clone()),
                    "withdraw",
                ),
            };
            let button = row_button(
                &label,
                &format!("mesh-own-subnet-{}-{kind}", row.cidr),
                &row.cidr,
            );
            ask(&button, act, what);
            item.append(&button);
        }
        let frame = frame_with(&item, &cidr, &[&hint], place > 0, ROW_HEIGHT);
        frame.set_focusable(false);
        frame.update_property(&[
            gtk::accessible::Property::Label(row.cidr.as_str()),
            gtk::accessible::Property::Description(row.hint.as_deref().unwrap_or_default()),
        ]);
        list.append(&frame);
    }
    list
}

/// A refusal of a change is drawn again after the signal that asked for it has been handled: the control that
/// asked goes away with the segment.
pub fn later(work: impl FnOnce() + 'static) {
    glib::idle_add_local_once(work);
}
