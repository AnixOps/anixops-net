//! The paths segment of the mesh page (docs/mesh-ui.md, "Paths"): the default routing, the cross-region links and
//! the custom paths. It only shows; adding and removing a path comes later. What it says is decided in
//! [`crate::mesh`] ([`PathsShown`]); this draws it with the cards, rows and cells of the tables.
//!
//! Each of the three is a heading over its content, and the heading is closer to its own content than to the
//! section before it. The links and the custom paths are tables: the names of the columns over a rounded card of
//! rows with hairlines, the first column taking what is left and the others fixed, as in every other table. The
//! core does not sort either, so the names of the columns are plain text. What is missing is the quiet "—".

use adw::prelude::*;

use crate::mesh::{CustomShown, LinkShown, PathsShown, Tone, Words};
use crate::mesh_page::{
    cell, dot, frame_with, latency_cell, line, paint, quiet, Fact, DOT_GAP, ROW_HEIGHT, ROW_MARGIN,
    ROW_PADDING,
};

/// Between the three sections.
const SECTION_GAP: i32 = 24;
/// Between a section's heading and what it is about.
const HEADING_GAP: i32 = 8;
/// Between the names of the columns and the card under them, as in the members table.
const TABLE_GAP: i32 = 12;
/// The widths of the fixed columns, in characters.
const STATE_CHARS: i32 = 12;
const BORDER_CHARS: i32 = 18;
const LATENCY_CHARS: i32 = 8;
const LOSS_CHARS: i32 = 7;
const VIA_CHARS: i32 = 28;

/// The paths as one column of sections.
pub fn build(words: &Words, paths: &PathsShown) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, SECTION_GAP);
    page.set_widget_name("mesh-paths");
    page.append(&section(
        &words.get("mesh.paths.default"),
        "mesh-paths-default",
        &policy(words, paths),
    ));
    // A core that lists no link while a notice says one is down would be contradicted by "no links": the
    // section is left out then, and the notice says what there is to say.
    if !paths.links_hidden {
        page.append(&section(
            &words.get("mesh.paths.links"),
            "mesh-paths-links",
            &links(words, paths),
        ));
    }
    page.append(&section(
        &words.get("mesh.paths.custom"),
        "mesh-paths-custom",
        &custom(words, paths),
    ));
    page
}

/// A heading over what it is about.
fn section(title: &str, name: &str, body: &impl IsA<gtk::Widget>) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, HEADING_GAP);
    column.set_widget_name(name);
    let heading = gtk::Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("heading");
    column.append(&heading);
    column.append(body);
    column
}

/// A rounded card of rows with a name for a screen reader.
fn card(name: &str, label: &str) -> gtk::ListBox {
    let card = gtk::ListBox::new();
    card.set_selection_mode(gtk::SelectionMode::None);
    card.add_css_class("boxed-list");
    card.set_widget_name(name);
    card.update_property(&[gtk::accessible::Property::Label(label)]);
    card
}

/// What stands where a section has nothing to list.
fn nothing(text: &str, name: &str) -> gtk::Label {
    let label = quiet(text);
    label.set_widget_name(name);
    label.set_wrap(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::None);
    label
}

/// The default routing: one row, the policy.
fn policy(words: &Words, paths: &PathsShown) -> gtk::ListBox {
    let keys = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let fact = Fact::new("mesh-paths-policy", false, &keys, false);
    fact.set(&words.get("mesh.paths.policy"), Some(paths.policy.as_str()));
    let card = card("mesh-paths-policy-card", &words.get("mesh.paths.default"));
    card.append(&fact.row);
    card
}

/// The name of a column over its cells: the same text as the names of every table, in the column's size group.
fn head_label(title: &str, group: Option<&gtk::SizeGroup>, right: bool) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.set_xalign(if right { 1.0 } else { 0.0 });
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_valign(gtk::Align::Center);
    label.add_css_class("mesh-quiet");
    if let Some(group) = group {
        group.add_widget(&label);
    }
    label
}

/// The line of the names of the columns: it begins and ends where the content of the rows below it does.
fn head(name: &str) -> gtk::Box {
    let head = line();
    head.set_widget_name(name);
    head.set_margin_start(ROW_MARGIN + ROW_PADDING);
    head.set_margin_end(ROW_MARGIN + ROW_PADDING);
    head
}

/// A cell of a column of fixed width whose content (a dot and a word) stands against its left edge, or against its
/// right edge for the last column of a table, so that the row ends where the card's content does. The cell is
/// as wide as the column's characters ask and as the names of the column and its other cells.
fn pinned(
    group: &gtk::SizeGroup,
    content: &impl IsA<gtk::Widget>,
    chars: i32,
    right: bool,
) -> gtk::Overlay {
    content.set_halign(if right {
        gtk::Align::End
    } else {
        gtk::Align::Start
    });
    content.set_valign(gtk::Align::Center);
    let width = cell("", chars, false, false);
    let both = gtk::Overlay::new();
    both.set_child(Some(&width));
    both.add_overlay(content);
    both.set_measure_overlay(content, true);
    group.add_widget(&both);
    both
}

/// A status as a dot and a word in the tone; the word is the label.
fn status(text: &str, tone: Tone) -> (gtk::Box, gtk::Label) {
    let word = gtk::Label::new(Some(text));
    word.set_xalign(0.0);
    word.set_ellipsize(gtk::pango::EllipsizeMode::End);
    paint(&word, tone);
    let pair = gtk::Box::new(gtk::Orientation::Horizontal, DOT_GAP);
    pair.append(&dot(tone));
    pair.append(&word);
    (pair, word)
}

/// A cell of text of a column of fixed width, with the whole text as its tip: the quiet text, or the "—".
fn text_cell(text: &str, group: &gtk::SizeGroup, chars: i32, right: bool) -> gtk::Label {
    let label = cell(text, chars, right, right);
    if text == crate::mesh::UNKNOWN {
        label.add_css_class("mesh-missing");
    } else {
        label.add_css_class("mesh-quiet");
        label.set_tooltip_text(Some(text));
    }
    group.add_widget(&label);
    label
}

fn links(words: &Words, paths: &PathsShown) -> gtk::Widget {
    if let Some(none) = &paths.links_empty {
        return nothing(none, "mesh-paths-links-empty").upcast();
    }
    let table = gtk::Box::new(gtk::Orientation::Vertical, TABLE_GAP);
    let states = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let borders = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let latencies = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let losses = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);

    let names = head("mesh-paths-links-head");
    let first = head_label(&words.get("mesh.column.link"), None, false);
    first.set_hexpand(true);
    names.append(&first);
    names.append(&head_label(
        &words.get("mesh.column.state"),
        Some(&states),
        false,
    ));
    names.append(&head_label(
        &words.get("mesh.column.border"),
        Some(&borders),
        false,
    ));
    names.append(&head_label(
        &words.get("mesh.column.latency"),
        Some(&latencies),
        true,
    ));
    names.append(&head_label(
        &words.get("mesh.column.loss"),
        Some(&losses),
        true,
    ));
    table.append(&names);

    let list = card("mesh-paths-links-card", &words.get("mesh.paths.links"));
    for (place, link) in paths.links.iter().enumerate() {
        list.append(&link_row(
            link,
            place > 0,
            [&states, &borders, &latencies, &losses],
        ));
    }
    table.append(&list);
    table.upcast()
}

/// One link: its two regions (and the way round, for a detour), its state, the border members, latency and loss.
fn link_row(link: &LinkShown, separated: bool, groups: [&gtk::SizeGroup; 4]) -> gtk::ListBoxRow {
    let [states, borders, latencies, losses] = groups;
    let row = line();
    let title = gtk::Label::new(Some(link.title.as_str()));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let via = quiet(link.via.as_deref().unwrap_or_default());
    via.set_visible(link.via.is_some());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&title);
    who.append(&via);
    row.append(&who);
    let (pair, word) = status(&link.state, link.state_tone);
    row.append(&pinned(states, &pair, STATE_CHARS, false));
    let border = text_cell(&link.borders, borders, BORDER_CHARS, false);
    row.append(&border);
    let (latency, number) =
        latency_cell(latencies, &link.latency, link.latency_tone, LATENCY_CHARS);
    row.append(&latency);
    let loss = text_cell(&link.loss, losses, LOSS_CHARS, true);
    row.append(&loss);
    let also = [&via, &word, &border, &number, &loss];
    let frame = frame_with(&row, &title, &also, separated, ROW_HEIGHT);
    frame.set_focusable(false);
    frame.update_property(&[
        gtk::accessible::Property::Label(link.title.as_str()),
        gtk::accessible::Property::Description(
            [
                link.state.as_str(),
                link.via.as_deref().unwrap_or_default(),
                link.borders.as_str(),
                link.latency.as_str(),
                link.loss.as_str(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
            .as_str(),
        ),
    ]);
    frame
}

fn custom(words: &Words, paths: &PathsShown) -> gtk::Widget {
    if let Some(none) = &paths.custom_empty {
        return nothing(none, "mesh-paths-custom-empty").upcast();
    }
    let table = gtk::Box::new(gtk::Orientation::Vertical, TABLE_GAP);
    let routes = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let states = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);

    let names = head("mesh-paths-custom-head");
    let first = head_label(&words.get("mesh.column.target"), None, false);
    first.set_hexpand(true);
    names.append(&first);
    names.append(&head_label(
        &words.get("mesh.column.via"),
        Some(&routes),
        false,
    ));
    names.append(&head_label(
        &words.get("mesh.column.state"),
        Some(&states),
        true,
    ));
    table.append(&names);

    let list = card("mesh-paths-custom-card", &words.get("mesh.paths.custom"));
    for (place, path) in paths.custom.iter().enumerate() {
        list.append(&custom_row(path, place > 0, &routes, &states));
    }
    table.append(&list);
    table.upcast()
}

/// One custom path: where it goes (a member, or a subnet and who advertises it), the members it goes through,
/// and whether it holds or has fallen back to the default, with the member that cannot be reached.
fn custom_row(
    path: &CustomShown,
    separated: bool,
    routes: &gtk::SizeGroup,
    states: &gtk::SizeGroup,
) -> gtk::ListBoxRow {
    let row = line();
    let target = gtk::Label::new(Some(path.target.as_str()));
    target.set_xalign(0.0);
    if path.mono {
        // A subnet is an address: the monospace face, cut in the middle only when the room really is short.
        target.add_css_class("monospace");
        target.add_css_class("numeric");
        target.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    } else {
        target.set_ellipsize(gtk::pango::EllipsizeMode::End);
    }
    target.set_tooltip_text(Some(path.target.as_str()));
    let detail = quiet(path.detail.as_deref().unwrap_or_default());
    detail.set_visible(path.detail.is_some());
    let problem = gtk::Label::new(Some(path.problem.as_deref().unwrap_or_default()));
    problem.set_xalign(0.0);
    problem.set_ellipsize(gtk::pango::EllipsizeMode::End);
    paint(&problem, Tone::Warning);
    problem.set_visible(path.problem.is_some());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&target);
    who.append(&detail);
    who.append(&problem);
    row.append(&who);
    let via = text_cell(&path.via, routes, VIA_CHARS, false);
    row.append(&via);
    let (pair, word) = status(&path.state, path.state_tone);
    row.append(&pinned(states, &pair, STATE_CHARS, true));
    let also = [&detail, &problem, &via, &word];
    let frame = frame_with(&row, &target, &also, separated, ROW_HEIGHT);
    frame.set_focusable(false);
    frame.set_widget_name(&format!("mesh-custom-{}", path.id));
    frame.update_property(&[
        gtk::accessible::Property::Label(path.target.as_str()),
        gtk::accessible::Property::Description(
            [
                path.detail.as_deref().unwrap_or_default(),
                path.via.as_str(),
                path.state.as_str(),
                path.problem.as_deref().unwrap_or_default(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
            .as_str(),
        ),
    ]);
    frame
}
