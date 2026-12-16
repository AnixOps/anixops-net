//! The paths segment of the mesh page (docs/mesh-ui.md, "Paths"): the default routing, the cross-region links and
//! the custom paths. It shows them and asks for the changes of a custom path (add, edit, remove) through
//! [`Editing`]; the page does the rest. What it says is decided in
//! [`crate::mesh`] ([`PathsShown`]); this draws it with the cards, rows and cells of the tables.
//!
//! Each section has a heading over its content. Links use fixed table columns and custom paths use two lines
//! per row. Both lists have headers that sort the rows and cards that separate the rows with hairlines.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};

use crate::mesh::{CustomShown, LinkShown, PathsShown, Tone, Words, CUSTOM_SORTS, LINK_SORTS};
use crate::mesh_own_page::TOOL;
use crate::mesh_page::{
    cell, dot, fill_menu, frame_content, frame_with, latency_cell, line, menu_button, quiet,
    spacer, Fact, MenuItem, ARROW, DOT_GAP, ROW_HEIGHT, ROW_MARGIN, ROW_PADDING,
};
use crate::optical::OpticalBox;

/// How one of the two tables is sorted: the column (one of [`LINK_SORTS`] or [`CUSTOM_SORTS`]) and whether the
/// order is turned round; `None` keeps the core's order.
pub type Sort = Option<(&'static str, bool)>;

/// Which of the two tables of the segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathTable {
    Links,
    Custom,
}

impl PathTable {
    /// The part of the names of the column buttons that tells the table.
    pub fn key(self) -> &'static str {
        match self {
            PathTable::Links => "links",
            PathTable::Custom => "custom",
        }
    }
}

/// How the two tables are sorted, and what to do when the name of a column is pressed.
pub struct Sorting {
    pub links: Sort,
    pub custom: Sort,
    pub press: Rc<dyn Fn(PathTable, &'static str)>,
}

/// What the custom paths let the user do: add one, edit or remove a row (by the path's id), and show all of them
/// or fold them to the first few.
pub struct Editing {
    /// All the rows are shown, not only the first [`FOLDED`].
    pub all: bool,
    pub toggle_all: Rc<dyn Fn()>,
    pub add: Rc<dyn Fn()>,
    pub edit: Rc<dyn Fn(&str)>,
    pub remove: Rc<dyn Fn(&str)>,
}

/// How many custom paths show before the rest fold under 「显示全部」.
pub const FOLDED: usize = 5;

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
/// The height of a two-line custom path row, including about 12 px above and below its text.
const CUSTOM_ROW_HEIGHT: i32 = 64;
/// Between the two lines of a custom path row.
const CUSTOM_LINE_GAP: i32 = 2;

/// The paths as one column of sections.
pub fn build(words: &Words, paths: &PathsShown, sorting: &Sorting, editing: &Editing) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, SECTION_GAP);
    page.set_widget_name("mesh-paths");
    let default = policy(words, paths);
    let default = if let Some(sentence) = &paths.managed_note {
        // Device-managed: the policy as text and the one sentence that says why nothing here changes.
        let column = gtk::Box::new(gtk::Orientation::Vertical, HEADING_GAP);
        column.append(&default);
        column.append(&nothing(sentence, "mesh-paths-managed-note"));
        column.upcast::<gtk::Widget>()
    } else {
        default.upcast::<gtk::Widget>()
    };
    page.append(&section(
        &words.get("mesh.paths.default"),
        "mesh-paths-default",
        &default,
        None,
    ));
    page.append(&section(
        &words.get("mesh.paths.links"),
        "mesh-paths-links",
        &links(words, paths, sorting),
        None,
    ));
    // 添加自定义路径 is drawn only when the engine reports custom paths, runs `mesh_set_paths` and the network is
    // neither device-managed nor unsaved here; otherwise the paths are read-only.
    let add = (paths.custom_supported && paths.can_edit && !paths.read_only).then(|| {
        let add = gtk::Button::with_label(words.get("mesh.path.add").as_str());
        add.set_widget_name("mesh-paths-add");
        add.add_css_class("mesh-row-button");
        add.connect_clicked({
            let add_path = Rc::clone(&editing.add);
            move |_| add_path()
        });
        add
    });
    page.append(&section(
        &words.get("mesh.paths.custom"),
        "mesh-paths-custom",
        &custom(words, paths, sorting, editing),
        add.as_ref(),
    ));
    page
}

/// A heading over what it is about, with the button of the section (adding to it) at the heading's end.
pub(crate) fn section(
    title: &str,
    name: &str,
    body: &impl IsA<gtk::Widget>,
    action: Option<&gtk::Button>,
) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, HEADING_GAP);
    column.set_widget_name(name);
    let heading = gtk::Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.set_hexpand(true);
    heading.set_valign(gtk::Align::Center);
    heading.add_css_class("heading");
    match action {
        Some(action) => {
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            top.append(&heading);
            top.append(action);
            column.append(&top);
        }
        None => column.append(&heading),
    }
    column.append(body);
    column
}

/// A rounded card of rows with a name for a screen reader.
pub(crate) fn card(name: &str, label: &str) -> gtk::ListBox {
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

/// The name of a column over its cells: the text of the names of every table, in the column's size group. It is a
/// flat button without padding that sorts by the column (N16): pressing it again turns the order round, and the arrow
/// stands after the name (before it in a column of numbers, which end at the right edge).
#[allow(clippy::too_many_arguments)]
fn head_label(
    words: &Words,
    sorting: &Sorting,
    table: PathTable,
    title: &str,
    id: &'static str,
    name: &str,
    group: Option<&gtk::SizeGroup>,
    right: bool,
) -> gtk::Button {
    let current = match table {
        PathTable::Links => sorting.links,
        PathTable::Custom => sorting.custom,
    }
    .filter(|(by, _)| *by == id);
    let label = gtk::Label::new(Some(title));
    label.set_xalign(if right { 1.0 } else { 0.0 });
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_valign(gtk::Align::Center);
    label.add_css_class("mesh-quiet");
    let mark = gtk::Image::from_icon_name(if current.is_some_and(|(_, descending)| descending) {
        "pan-down-symbolic"
    } else {
        "pan-up-symbolic"
    });
    mark.set_pixel_size(ARROW);
    mark.set_valign(gtk::Align::Center);
    mark.add_css_class("mesh-quiet");
    mark.set_accessible_role(gtk::AccessibleRole::Presentation);
    mark.set_visible(current.is_some());
    let content = gtk::Box::new(gtk::Orientation::Horizontal, DOT_GAP);
    content.set_halign(if right {
        gtk::Align::End
    } else {
        gtk::Align::Start
    });
    if right {
        content.append(&mark);
        content.append(&label);
    } else {
        content.append(&label);
        content.append(&mark);
    }
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("flat");
    button.add_css_class("mesh-head");
    button.set_widget_name(name);
    let state = match current {
        None => String::new(),
        Some((_, false)) => words.get("mesh.sort.ascending"),
        Some((_, true)) => words.get("mesh.sort.descending"),
    };
    button.update_property(&[
        gtk::accessible::Property::Label(title),
        gtk::accessible::Property::Description(state.as_str()),
    ]);
    let press = Rc::clone(&sorting.press);
    button.connect_clicked(move |_| press(table, id));
    if let Some(group) = group {
        group.add_widget(&button);
    }
    button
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

/// A status as a dot in the tone and a word in the colour of the text; the word is the label.
fn status(text: &str, tone: Tone) -> (gtk::Box, gtk::Label) {
    let word = gtk::Label::new(Some(text));
    word.set_xalign(0.0);
    word.set_ellipsize(gtk::pango::EllipsizeMode::End);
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

fn links(words: &Words, paths: &PathsShown, sorting: &Sorting) -> gtk::Widget {
    if let Some(none) = &paths.links_empty {
        return nothing(none, "mesh-paths-links-empty").upcast();
    }
    let table = gtk::Box::new(gtk::Orientation::Vertical, TABLE_GAP);
    let states = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let borders = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let latencies = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let losses = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);

    let names = head("mesh-paths-links-head");
    let sortable = |title: &str, id: &'static str, group: Option<&gtk::SizeGroup>, right: bool| {
        head_label(
            words,
            sorting,
            PathTable::Links,
            title,
            id,
            &format!("mesh-paths-head-links-{id}"),
            group,
            right,
        )
    };
    let first = sortable(&words.get("mesh.column.link"), LINK_SORTS[0], None, false);
    first.set_hexpand(true);
    names.append(&first);
    let columns = [
        ("mesh.column.state", LINK_SORTS[1], &states, false),
        ("mesh.column.border", LINK_SORTS[2], &borders, false),
        ("mesh.column.latency", LINK_SORTS[3], &latencies, true),
        ("mesh.column.loss", LINK_SORTS[4], &losses, true),
    ];
    for (title, id, group, right) in columns {
        names.append(&sortable(&words.get(title), id, Some(group), right));
    }
    table.append(&names);

    let list = card("mesh-paths-links-card", &words.get("mesh.paths.links"));
    let (by, descending) = sorting
        .links
        .map_or((None, false), |(by, down)| (Some(by), down));
    for (place, link) in paths.sorted_links(by, descending).into_iter().enumerate() {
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

fn custom(words: &Words, paths: &PathsShown, sorting: &Sorting, editing: &Editing) -> gtk::Widget {
    if let Some(none) = &paths.custom_empty {
        return nothing(none, "mesh-paths-custom-empty").upcast();
    }
    let table = gtk::Box::new(gtk::Orientation::Vertical, TABLE_GAP);
    // The proportional member names and monospace CIDRs share one first-line height.
    let target_heights = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
    let content_heights = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
    let row_heights = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);

    let names = head("mesh-paths-custom-head");
    let sortable = |title: &str, id: &'static str, name: &str, right: bool| {
        head_label(
            words,
            sorting,
            PathTable::Custom,
            title,
            id,
            name,
            None,
            right,
        )
    };
    // Both sort keys for the two-line text block sit together at its leading edge.
    names.append(&sortable(
        &words.get("mesh.column.target"),
        CUSTOM_SORTS[0],
        "mesh-paths-head-custom-target",
        false,
    ));
    names.append(&sortable(
        &words.get("column.path"),
        CUSTOM_SORTS[1],
        "mesh-paths-head-custom-via",
        false,
    ));
    let state = sortable(
        &words.get("mesh.column.state"),
        CUSTOM_SORTS[2],
        "mesh-paths-head-custom-state",
        true,
    );
    state.set_hexpand(true);
    names.append(&state);
    // Room for the menu at the end of each row, so that the names stand over their columns.
    if paths.can_edit && !paths.read_only {
        names.append(&spacer(TOOL));
    }
    table.append(&names);

    let list = card("mesh-paths-custom-card", &words.get("mesh.paths.custom"));
    let (by, descending) = sorting
        .custom
        .map_or((None, false), |(by, down)| (Some(by), down));
    let sorted = paths.sorted_custom(by, descending);
    let total = sorted.len();
    let shown = if editing.all {
        total
    } else {
        total.min(FOLDED)
    };
    for (place, path) in sorted.into_iter().take(shown).enumerate() {
        let row = custom_row(
            words,
            path,
            place > 0,
            editing,
            paths.can_edit && !paths.read_only,
            &content_heights,
            &target_heights,
        );
        row_heights.add_widget(&row);
        list.append(&row);
    }
    table.append(&list);
    if total > FOLDED {
        let label = if editing.all {
            words.get("mesh.path.show_less")
        } else {
            words.fmt("mesh.path.show_all", &[&total.to_string()])
        };
        let toggle = gtk::Button::with_label(&label);
        toggle.set_widget_name("mesh-paths-custom-all");
        toggle.add_css_class("flat");
        toggle.set_halign(gtk::Align::Start);
        toggle.connect_clicked({
            let toggle_all = Rc::clone(&editing.toggle_all);
            move |_| toggle_all()
        });
        table.append(&toggle);
    }
    table.upcast()
}

/// The target sits above the advertiser, route and any warning, with the state and menu beside both lines.
fn custom_row(
    words: &Words,
    path: &CustomShown,
    separated: bool,
    editing: &Editing,
    editable: bool,
    content_heights: &gtk::SizeGroup,
    target_heights: &gtk::SizeGroup,
) -> gtk::ListBoxRow {
    let name = format!("mesh-custom-{}", path.id);
    let target = gtk::Label::new(Some(path.target.as_str()));
    target.set_widget_name(&format!("{name}-target"));
    target.set_xalign(0.0);
    target.set_single_line_mode(true);
    if path.mono {
        target.add_css_class("monospace");
        target.add_css_class("numeric");
    }
    target.set_tooltip_text(Some(path.target.as_str()));
    target_heights.add_widget(&target);

    let secondary = custom_secondary(path);
    secondary.set_widget_name(&format!("{name}-secondary"));
    let text = gtk::Box::new(gtk::Orientation::Vertical, CUSTOM_LINE_GAP);
    text.append(&target);
    text.append(&secondary);

    // The state and menu share the text block's vertical centre.
    let centred = OpticalBox::new(&text, &target);
    centred.count_also(&[&secondary]);
    centred.request_even_height();
    centred.set_hexpand(true);
    centred.set_valign(gtk::Align::Fill);
    let row = line();
    // Match the content heights and centre them within the available space of each frame.
    row.set_valign(gtk::Align::Center);
    row.set_vexpand(false);
    row.append(&centred);
    row.append(&custom_state(path, &format!("{name}-state")));
    if editable {
        row.append(&custom_menu(words, path, editing));
    }
    content_heights.add_widget(&row);
    let frame = frame_content(&row, separated, CUSTOM_ROW_HEIGHT, None);
    frame.set_focusable(false);
    frame.set_widget_name(&name);
    let description = match &path.note {
        Some(note) => format!("{}, {}. {note}", path.state, secondary.text()),
        None => format!("{}, {}", path.state, secondary.text()),
    };
    frame.update_property(&[
        gtk::accessible::Property::Label(path.target.as_str()),
        gtk::accessible::Property::Description(&description),
    ]);
    frame
}

/// The state and its decorative dot share the text block's centre.
fn custom_state(path: &CustomShown, name: &str) -> gtk::Box {
    let state = gtk::Label::new(Some(path.state.as_str()));
    state.set_widget_name(name);
    state.set_single_line_mode(true);
    let pair = gtk::Box::new(gtk::Orientation::Horizontal, DOT_GAP);
    pair.append(&dot(path.state_tone));
    pair.append(&OpticalBox::new(&state, &state));
    pair
}

/// A single label gives the whole secondary line one width and one trailing ellipsis.
fn custom_secondary(path: &CustomShown) -> gtk::Label {
    const SEPARATOR: &str = " · ";
    let mut text = match &path.detail {
        Some(detail) => format!("{detail}{SEPARATOR}{}", path.via),
        None => path.via.clone(),
    };
    let warning = path.problem.as_ref().map(|problem| {
        text.push_str(SEPARATOR);
        let start = text.len();
        text.push_str(problem);
        start..text.len()
    });
    let secondary = quiet(&text);
    secondary.set_single_line_mode(true);
    // The tooltip is the whole detail: the line and, for a bidirectional path, its explanations.
    match &path.note {
        Some(note) => secondary.set_tooltip_text(Some(&format!("{text}\n{note}"))),
        None => secondary.set_tooltip_text(Some(&text)),
    }
    if let Some(warning) = warning {
        colour_span(&secondary, warning, "warning_color");
    }
    secondary
}

/// Resolve the theme's colour for an inline text span and refresh it on appearance changes.
fn colour_span(label: &gtk::Label, bytes: std::ops::Range<usize>, token: &'static str) {
    let (start, end) = (bytes.start as u32, bytes.end as u32);
    let recolour = move |label: &gtk::Label| {
        // Inline text attributes take RGB values.
        #[allow(deprecated)]
        let colour = label.style_context().lookup_color(token);
        let attrs = colour.map(|colour| {
            let channel = |value: f32| (value * f32::from(u16::MAX)).round() as u16;
            let mut attr = pango::AttrColor::new_foreground(
                channel(colour.red()),
                channel(colour.green()),
                channel(colour.blue()),
            );
            attr.set_start_index(start);
            attr.set_end_index(end);
            let attrs = pango::AttrList::new();
            attrs.insert(attr);
            attrs
        });
        label.set_attributes(attrs.as_ref());
    };
    label.connect_map(recolour);
    let weak = label.downgrade();
    let refresh = glib::RustClosure::new_local(move |_| {
        if let Some(label) = weak.upgrade() {
            recolour(&label);
        }
        None
    });
    label.watch_closure(&refresh);
    let style = adw::StyleManager::default();
    style.connect_closure("notify::dark", true, refresh.clone());
    style.connect_closure("notify::high-contrast", true, refresh);
}

/// One menu for the row: edit, and under a line, remove.
fn custom_menu(words: &Words, path: &CustomShown, editing: &Editing) -> gtk::MenuButton {
    let more = menu_button(
        &words.get("mesh.menu"),
        &format!("mesh-custom-{}-menu", path.id),
    );
    more.update_property(&[gtk::accessible::Property::Description(path.target.as_str())]);
    let id = path.id.clone();
    fill_menu(
        &more,
        vec![
            MenuItem {
                label: words.get("action.edit"),
                destructive: false,
                separated: false,
                press: {
                    let edit = Rc::clone(&editing.edit);
                    let id = id.clone();
                    Rc::new(move || edit(id.as_str()))
                },
            },
            MenuItem {
                label: words.get("action.remove"),
                destructive: true,
                separated: true,
                press: {
                    let remove = Rc::clone(&editing.remove);
                    Rc::new(move || remove(id.as_str()))
                },
            },
        ],
    );
    more
}
