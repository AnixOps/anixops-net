//! The mesh page's widgets: the header (network name, status, encryption, the switch that joins), the notices,
//! the four segments (members, subnets, paths, this device; only the members are built in this step) and the
//! table of members grouped by region or role. What they say is decided in [`crate::mesh`]; this only draws it.
//!
//! The members are a few dozen rows at most (other regions are one summary line each), so the table is plain
//! boxed lists of rows that are drawn again when what they show changes, not a `GtkColumnView`: the lines of
//! another region, the groups' headings and the children of a member are not made of the same columns as a
//! member's row, and the rounded group cards, the rows' fixed heights and the optical centring of their text
//! (see [`crate::optical`]) are what the geometry check of the screenshots measures. What a table of the
//! guidelines has (N16 to N20) is built on that structure:
//!
//! * the names of the columns are buttons: pressing one sorts by it, pressing it again reverses the order, and the
//!   arrow shows which it is; the menu of the sort order follows;
//! * the columns can be hidden, moved and widened in the menu "Columns", which also restores the defaults; what the
//!   user set is kept ([`crate::mesh_table`]);
//! * the heading of a group that has scrolled out of view stays at the top of the page, and folds the group too;
//! * the search, the menus, the active filter, the count and the columns' menu are one row.
//!
//! Which groups and rows are unfolded is the page's own: the shared layer says what is open by default (the local
//! region, a row the search found something in), and what the user unfolded or folded wins over it. Every row has a
//! fixed height and its columns have fixed widths, so the columns line up from one row to the next. All the
//! secondary text is the body size in the colour of label-2 (the style classes of `data/mesh.css`).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib};

use crate::mesh::{
    filter_label, GroupShown, HeaderShown, NoticeShown, PageKind, Query, RowShown, Shown,
    SummaryShown, Tag, Tone, Words,
};
use crate::mesh_table::{self, Column, Layout as Columns, Width};
use crate::optical::OpticalBox;
use crate::Language;

/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 960;
/// The height of a member row and of a group's heading, in logical pixels.
const ROW_HEIGHT: i32 = 40;
/// The height of a row that belongs to a member (a virtual machine, a subnet, a summary range).
const CHILD_HEIGHT: i32 = 36;
/// The height of the row that holds the network's name.
const TITLE_HEIGHT: i32 = 48;
/// The width of the arrow that unfolds a row, and of the dot of its state.
const ARROW: i32 = 16;
const DOT: i32 = 10;
/// The space between a latency's dot and its number, and between a column's name and its arrow.
const DOT_GAP: i32 = 6;
/// The margin of the content of a row, and the padding a boxed list gives its rows. What stands over a table,
/// the names of the columns, has both on each side, so that it begins and ends where the rows' content does.
const ROW_MARGIN: i32 = 12;
const ROW_PADDING: i32 = 2;

/// The names of what the page area shows.
const MESSAGE: &str = "message";
const NETWORK: &str = "network";
const WAITING: &str = "waiting";

/// The names of the segments' pages, in the order of the buttons.
const SEGMENTS: [(&str, &str); 4] = [
    ("members", "mesh.view.members"),
    ("subnets", "mesh.view.subnets"),
    ("paths", "mesh.view.paths"),
    ("own", "mesh.view.own"),
];

/// The widths of the bars of a skeleton row: the name, the address, the connection and the latency.
const SKELETON: [[i32; 4]; 5] = [
    [150, 110, 70, 36],
    [110, 110, 90, 30],
    [180, 110, 60, 36],
    [130, 110, 80, 30],
    [160, 110, 70, 36],
];

/// What the user asked for on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Narrow the list down to what matches this text.
    Search(String),
    /// Group the list by `region`, `role` or `none`.
    GroupBy(&'static str),
    /// Show only the members this filter leaves.
    Filter(&'static str),
    /// Sort the list by `name`, `latency` or `address`.
    Sort(&'static str),
    /// Join (`true`) or leave (`false`) the network.
    Join(bool),
}

/// What a row of a boxed list does when it is activated.
#[derive(Clone, Debug)]
enum Action {
    /// Unfold or fold the group or member behind this key; the flag is whether it is open now.
    Toggle(String, bool),
    /// Show all the children of the member with this id.
    More(String),
}

/// How the table is sorted: by what, and whether the order is the other way round. The daemon sorts by what; the
/// page turns the order round, within each group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sorting {
    id: &'static str,
    descending: bool,
}

/// What the page remembers between two drawings.
#[derive(Default)]
struct Drawn {
    shown: Option<Shown>,
    /// What the user unfolded or folded, by key (`g:<group>` or `r:<member>`); it wins over what the list says.
    open: HashMap<String, bool>,
    /// The members whose children are all shown, not only the first few.
    all: HashSet<String>,
    notices: Vec<NoticeShown>,
    /// The order the table was last drawn in: it is drawn again when only this changed.
    sorting: Option<Sorting>,
}

/// A group of the table as drawn, for the heading that stays on top.
struct DrawnGroup {
    list: gtk::ListBox,
    /// Its place among the shown groups.
    index: usize,
}

/// The actions of the menu of the columns, one set per column.
struct ColumnActions {
    column: Column,
    visible: gio::SimpleAction,
    width: gio::SimpleAction,
    earlier: gio::SimpleAction,
    later: gio::SimpleAction,
}

/// A line of the header card under the status: the name of a fact and its value, one row of the card. The names
/// of all the facts are one size group, so that the values stand in one column.
struct Fact {
    row: gtk::ListBoxRow,
    key: gtk::Label,
    value: gtk::Label,
}

impl Fact {
    /// `name` is the widget name of the value. An identifier is in the monospace face and can be selected.
    fn new(name: &str, identifier: bool, keys: &gtk::SizeGroup) -> Self {
        let key = gtk::Label::new(None);
        key.set_xalign(0.0);
        key.set_valign(gtk::Align::BaselineFill);
        key.add_css_class("mesh-quiet");
        keys.add_widget(&key);
        let value = gtk::Label::new(None);
        value.set_widget_name(name);
        value.set_xalign(0.0);
        value.set_ellipsize(gtk::pango::EllipsizeMode::End);
        value.set_valign(gtk::Align::BaselineFill);
        if identifier {
            value.set_selectable(true);
            value.add_css_class("monospace");
            value.add_css_class("numeric");
        }
        // The name and the value are one pair on one line: the same size and the same baseline.
        let line = line();
        line.append(&key);
        line.append(&value);
        let row = frame_with(&line, &key, &[&value], true, ROW_HEIGHT);
        row.set_focusable(false);
        Self { row, key, value }
    }

    fn set(&self, name: &str, value: Option<&str>) {
        self.key.set_label(name);
        self.value.set_label(value.unwrap_or_default());
        // A value that is missing is the dash of every other table, in the colour of what carries nothing.
        if value == Some(crate::mesh::UNKNOWN) {
            self.value.add_css_class("mesh-missing");
        } else {
            self.value.remove_css_class("mesh-missing");
        }
        self.row.update_property(&[
            gtk::accessible::Property::Label(name),
            gtk::accessible::Property::Description(value.unwrap_or_default()),
        ]);
        self.row.set_visible(value.is_some());
    }
}

/// One size group for each column after the member's: every cell of a column, its name too, is as wide as the
/// widest of them, so that the name stands where the cells under it stand whatever the language or the width.
#[derive(Clone)]
struct Sizes([gtk::SizeGroup; 4]);

impl Sizes {
    fn new() -> Self {
        Self(std::array::from_fn(|_| {
            gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)
        }))
    }

    fn of(&self, column: Column) -> &gtk::SizeGroup {
        let place = Column::ALL
            .iter()
            .position(|known| *known == column)
            .unwrap_or(0);
        &self.0[place]
    }
}

struct Inner {
    language: Language,
    root: gtk::Overlay,
    scroller: gtk::ScrolledWindow,
    demo: gtk::Label,
    stack: gtk::Stack,
    message: adw::StatusPage,
    /// The card of the header and its rows: the name, the status with the join switch, and the facts.
    card: gtk::ListBox,
    name_row: gtk::ListBoxRow,
    status_row: gtk::ListBoxRow,
    name: gtk::Label,
    status_dot: gtk::Image,
    status: gtk::Label,
    security: Fact,
    domain: Fact,
    address: Fact,
    region: Fact,
    join: gtk::Switch,
    refusal: gtk::Label,
    notices: gtk::Box,
    views: gtk::Stack,
    /// The button of the segment that stands for the network's own settings: where 「网络设置」 goes.
    own_view: Option<gtk::ToggleButton>,
    members: gtk::Box,
    search: gtk::SearchEntry,
    sort_menu: gtk::DropDown,
    count: gtk::Label,
    columns_button: gtk::MenuButton,
    /// The heading of the group that has scrolled out of view, and the list that holds it.
    sticky: adw::Clamp,
    sticky_list: gtk::ListBox,
    /// Set while the page itself changes a control, so that this is not taken for the user's doing.
    syncing: Rc<Cell<bool>>,
    sorting: Rc<Cell<Sorting>>,
    asked: Rc<dyn Fn(Asked)>,
    /// The columns as set, and what the menu of the columns acts on.
    columns: RefCell<Columns>,
    column_actions: RefCell<Vec<ColumnActions>>,
    /// The groups of the table as drawn, the rows that can take the focus by name, and the one that is to have it
    /// once the table is drawn again.
    drawn_groups: RefCell<Vec<DrawnGroup>>,
    rows: RefCell<HashMap<String, gtk::ListBoxRow>>,
    focus_after: RefCell<Option<String>>,
    /// The group whose heading stays on top now, and what pressing it does.
    sticky_for: Cell<Option<usize>>,
    sticky_action: RefCell<Option<Action>>,
    /// Set when the page is shown, until the search field has the focus (K6).
    focus_wanted: Cell<bool>,
    state: RefCell<Drawn>,
    /// The size groups of the columns of the table as drawn.
    sizes: RefCell<Sizes>,
}

pub struct MeshPage {
    inner: Rc<Inner>,
}

/// Colours a widget for a status; the other tones leave it as it is.
fn paint(widget: &impl IsA<gtk::Widget>, tone: Tone) {
    for class in ["success", "warning", "error", "mesh-info", "mesh-quiet"] {
        widget.remove_css_class(class);
    }
    match tone {
        Tone::Good => widget.add_css_class("success"),
        Tone::Warning => widget.add_css_class("warning"),
        Tone::Danger => widget.add_css_class("error"),
        Tone::Info => widget.add_css_class("mesh-info"),
        Tone::Neutral | Tone::Accent => {}
    }
}

/// A line of secondary text: the body size, in the colour of label-2.
fn quiet(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.add_css_class("mesh-quiet");
    label
}

/// A cell of a fixed width, in characters. `right` puts the text against the right edge, as numbers are.
fn cell(text: &str, chars: i32, right: bool, numeric: bool) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_width_chars(chars);
    label.set_max_width_chars(chars);
    label.set_xalign(if right { 1.0 } else { 0.0 });
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_valign(gtk::Align::BaselineFill);
    if numeric {
        label.add_css_class("numeric");
    }
    label
}

/// A cell of the table that says what the row has: secondary text, or the "—" of what is missing (label-3).
fn data_cell(text: &str, chars: i32, numeric: bool, monospace: bool) -> gtk::Label {
    let label = cell(text, chars, false, numeric);
    if text == crate::mesh::UNKNOWN {
        label.add_css_class("mesh-missing");
    } else {
        label.add_css_class("mesh-quiet");
    }
    if monospace {
        // An identifier is something to compare and copy: the monospace face (N11).
        label.add_css_class("monospace");
    }
    label
}

/// A latency cell: a dot in the tone and, right before the number, the number, which is not coloured
/// (docs/mesh-ui.md); the two are one unit against the right edge of the column. A value that is missing is the
/// quiet "—" of every other column, and has no dot. The cell is in the column's size group, as wide as the
/// column in characters asks. Returns the cell and its number.
fn latency_cell(
    group: &gtk::SizeGroup,
    text: &str,
    tone: Tone,
    chars: i32,
) -> (gtk::Overlay, gtk::Label) {
    let missing = text == crate::mesh::UNKNOWN;
    let number = gtk::Label::new(Some(text));
    number.set_xalign(1.0);
    number.set_valign(gtk::Align::Center);
    number.add_css_class("numeric");
    if missing {
        number.add_css_class("mesh-missing");
    }
    let pair = gtk::Box::new(gtk::Orientation::Horizontal, DOT_GAP);
    pair.set_halign(gtk::Align::End);
    pair.set_valign(gtk::Align::Center);
    if !missing {
        pair.append(&dot(tone));
    }
    pair.append(&number);
    // The cell is as wide as its column and the pair stands against its right edge.
    let width = cell("", chars, true, true);
    let both = gtk::Overlay::new();
    both.set_child(Some(&width));
    both.add_overlay(&pair);
    both.set_measure_overlay(&pair, true);
    group.add_widget(&both);
    (both, number)
}

/// A status dot. The row's text says the state; the dot adds nothing for a screen reader.
fn dot(tone: Tone) -> gtk::Image {
    let image = gtk::Image::from_icon_name("media-record-symbolic");
    image.set_pixel_size(DOT);
    image.set_valign(gtk::Align::Center);
    image.set_accessible_role(gtk::AccessibleRole::Presentation);
    if tone == Tone::Neutral || tone == Tone::Accent {
        image.add_css_class("mesh-quiet");
    } else {
        paint(&image, tone);
    }
    image
}

/// The arrow of a row that unfolds, pointing down while it is open.
fn arrow(open: bool) -> gtk::Image {
    let image = gtk::Image::from_icon_name(if open {
        "pan-down-symbolic"
    } else {
        "pan-end-symbolic"
    });
    image.set_pixel_size(ARROW);
    image.set_valign(gtk::Align::Center);
    image.set_accessible_role(gtk::AccessibleRole::Presentation);
    image
}

/// Room where the arrow of an expandable row would be.
fn spacer(width: i32) -> gtk::Box {
    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_size_request(width, -1);
    space
}

/// The role of a member: a neutral tag after its name. The tag draws the frame; its text is a label of its own, so
/// that the text's frame is the text and nothing else. Returns the tag and the label.
fn role_tag(text: &str) -> (gtk::Box, gtk::Label) {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.add_css_class("badge");
    label.add_css_class("mesh-quiet");
    let tag = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tag.set_valign(gtk::Align::Center);
    tag.add_css_class("mesh-tag");
    tag.append(&label);
    (tag, label)
}

/// A row of a boxed list with a fixed height. The line's text is centred in it by its glyphs, as the other
/// pages' rows are; the line above the row is drawn with the row, over its top edge, so that it takes no height.
fn frame(line: &gtk::Box, reference: &gtk::Label, separated: bool, height: i32) -> gtk::ListBoxRow {
    frame_with(line, reference, &[], separated, height)
}

/// A row whose centred span also counts the glyphs of `also`: the highest top and the lowest baseline of all the
/// texts of the row, which is what the row's text block is made of.
fn frame_with(
    line: &gtk::Box,
    reference: &gtk::Label,
    also: &[&gtk::Label],
    separated: bool,
    height: i32,
) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_valign(gtk::Align::Fill);
    content.set_vexpand(true);
    content.set_margin_top(5);
    content.set_margin_bottom(5);
    content.set_margin_start(ROW_MARGIN);
    content.set_margin_end(ROW_MARGIN);
    let centred = OpticalBox::new(line, reference);
    centred.count_also(also);
    centred.set_valign(gtk::Align::Fill);
    centred.set_vexpand(true);
    content.append(&centred);
    let outer = gtk::Overlay::new();
    outer.set_child(Some(&content));
    if separated {
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        separator.set_valign(gtk::Align::Start);
        separator.set_can_target(false);
        outer.add_overlay(&separator);
    }
    let row = gtk::ListBoxRow::new();
    row.set_activatable(false);
    row.set_height_request(height);
    row.set_child(Some(&outer));
    row
}

fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 12)
}

/// Removes everything from a box.
fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// The text of a list of tags, one after the other.
fn tag_text(tags: &[&Tag]) -> String {
    tags.iter()
        .map(|tag| tag.text.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A bar that stands for text that has not come yet.
fn skeleton_bar(width: i32) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("mesh-skeleton");
    bar.set_size_request(width, 12);
    bar.set_valign(gtk::Align::Center);
    bar
}

/// A row of the list that waits for its members: the bars where the dot, the name and the columns will be.
fn skeleton_row(widths: &[i32; 4], separated: bool) -> gtk::ListBoxRow {
    let content = line();
    content.set_margin_top(5);
    content.set_margin_bottom(5);
    content.set_margin_start(ROW_MARGIN);
    content.set_margin_end(ROW_MARGIN);
    content.append(&spacer(ARROW));
    content.append(&skeleton_bar(DOT));
    content.append(&skeleton_bar(widths[0]));
    let rest = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    rest.set_hexpand(true);
    content.append(&rest);
    for width in &widths[1..] {
        content.append(&skeleton_bar(*width));
    }
    let outer = gtk::Overlay::new();
    outer.set_child(Some(&content));
    if separated {
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        separator.set_valign(gtk::Align::Start);
        separator.set_can_target(false);
        outer.add_overlay(&separator);
    }
    let row = gtk::ListBoxRow::new();
    row.set_activatable(false);
    row.set_focusable(false);
    row.set_height_request(ROW_HEIGHT);
    row.set_child(Some(&outer));
    row
}

/// The list of skeleton rows. A screen reader is told that it is loading, in the words of the state.
fn skeleton_list(label: &str) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.set_widget_name("mesh-loading");
    list.update_property(&[gtk::accessible::Property::Label(label)]);
    list.update_state(&[gtk::accessible::State::Busy(true)]);
    for (place, widths) in SKELETON.iter().enumerate() {
        list.append(&skeleton_row(widths, place > 0));
    }
    list
}

impl MeshPage {
    /// Builds the page. `asked` is called with what the user asks for.
    pub fn new(language: Language, asked: impl Fn(Asked) + 'static) -> Self {
        let words = Words(language);
        let asked: Rc<dyn Fn(Asked)> = Rc::new(asked);
        let syncing = Rc::new(Cell::new(false));
        let sorting = Rc::new(Cell::new(Sorting {
            id: Query::SORTS[0],
            descending: false,
        }));

        // The header is one card of rows: the network's name; its status with the switch that joins; then the facts,
        // each a name and a value, the names in one column and the values in another.
        let name = gtk::Label::new(None);
        name.set_widget_name("mesh-network");
        name.set_xalign(0.0);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_selectable(true);
        name.add_css_class("title-2");
        let name_line = line();
        name_line.append(&name);
        let name_row = frame(&name_line, &name, false, TITLE_HEIGHT);
        name_row.set_focusable(false);

        let status_dot = dot(Tone::Neutral);
        let status = gtk::Label::new(None);
        status.set_widget_name("mesh-status");
        status.set_xalign(0.0);
        status.set_hexpand(true);
        status.set_ellipsize(gtk::pango::EllipsizeMode::End);
        status.set_valign(gtk::Align::Center);
        let join = gtk::Switch::new();
        join.set_widget_name("mesh-join");
        join.set_valign(gtk::Align::Center);
        join.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.join").as_str(),
        )]);
        join.set_tooltip_text(Some(words.get("mesh.join").as_str()));
        join.connect_active_notify({
            let asked = Rc::clone(&asked);
            let syncing = Rc::clone(&syncing);
            move |switch| {
                if !syncing.get() {
                    asked(Asked::Join(switch.is_active()));
                }
            }
        });
        let join_caption = gtk::Label::new(Some(words.get("mesh.join").as_str()));
        join_caption.set_valign(gtk::Align::Center);
        let status_line = line();
        status_line.append(&status_dot);
        status_line.append(&status);
        status_line.append(&join_caption);
        status_line.append(&join);
        let status_row = frame_with(&status_line, &status, &[&join_caption], true, ROW_HEIGHT);
        status_row.set_focusable(false);

        let keys = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let security = Fact::new("mesh-security", false, &keys);
        let domain = Fact::new("mesh-domain", true, &keys);
        let address = Fact::new("mesh-address", true, &keys);
        let region = Fact::new("mesh-region", false, &keys);
        let card = gtk::ListBox::new();
        card.set_selection_mode(gtk::SelectionMode::None);
        card.add_css_class("boxed-list");
        card.set_widget_name("mesh-header");
        card.append(&name_row);
        card.append(&status_row);
        for fact in [&security, &domain, &address, &region] {
            card.append(&fact.row);
        }

        let refusal = gtk::Label::new(None);
        refusal.set_widget_name("mesh-refusal");
        refusal.set_xalign(0.0);
        refusal.set_wrap(true);
        refusal.set_selectable(true);
        refusal.add_css_class("error");
        refusal.set_visible(false);
        let notices = gtk::Box::new(gtk::Orientation::Vertical, 8);
        notices.set_widget_name("mesh-notices");
        notices.set_visible(false);

        // The four segments. Only the members are built in this step; the others say so.
        let views = gtk::Stack::new();
        views.set_vexpand(true);
        let segments = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        segments.set_widget_name("mesh-views");
        segments.add_css_class("linked");
        segments.set_halign(gtk::Align::Start);
        let mut first: Option<gtk::ToggleButton> = None;
        let mut own_view: Option<gtk::ToggleButton> = None;
        for (page, id) in SEGMENTS {
            let button = gtk::ToggleButton::with_label(words.get(id).as_str());
            button.set_widget_name(&format!("mesh-view-{page}"));
            match &first {
                Some(head) => button.set_group(Some(head)),
                None => {
                    button.set_active(true);
                    first = Some(button.clone());
                }
            }
            button.connect_toggled({
                let views = views.clone();
                move |button| {
                    if button.is_active() {
                        views.set_visible_child_name(page);
                    }
                }
            });
            if page == "own" {
                own_view = Some(button.clone());
            }
            segments.append(&button);
        }

        // The bar over the table, in one row: the search, the grouping, the sort order, the filter with the tag
        // of the one that is on, how many members there are, and the menu of the columns.
        let search = gtk::SearchEntry::new();
        search.set_widget_name("mesh-search");
        search.set_hexpand(true);
        search.set_placeholder_text(Some(words.get("mesh.search").as_str()));
        search.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.search").as_str(),
        )]);
        search.connect_search_changed({
            let asked = Rc::clone(&asked);
            move |search| asked(Asked::Search(search.text().to_string()))
        });
        let group_menu = menu(
            &words,
            "mesh.group",
            "mesh-group",
            Query::GROUP_BYS
                .iter()
                .map(|id| words.get(&format!("mesh.group.{id}")))
                .collect(),
            {
                let asked = Rc::clone(&asked);
                move |place| {
                    if let Some(id) = Query::GROUP_BYS.get(place).copied() {
                        asked(Asked::GroupBy(id));
                    }
                }
            },
        );
        let sort_menu = menu(
            &words,
            "mesh.sort",
            "mesh-sort",
            Query::SORTS
                .iter()
                .map(|id| words.get(&format!("mesh.sort.{id}")))
                .collect(),
            {
                let asked = Rc::clone(&asked);
                let syncing = Rc::clone(&syncing);
                let sorting = Rc::clone(&sorting);
                move |place| {
                    if syncing.get() {
                        return;
                    }
                    if let Some(id) = Query::SORTS.get(place).copied() {
                        sorting.set(Sorting {
                            id,
                            descending: false,
                        });
                        asked(Asked::Sort(id));
                    }
                }
            },
        );
        // The filter that is on is also a tag: pressing it takes the filter off.
        let tag_label = gtk::Label::new(None);
        let tag_close = gtk::Image::from_icon_name("window-close-symbolic");
        tag_close.set_accessible_role(gtk::AccessibleRole::Presentation);
        let tag_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        tag_line.append(&tag_label);
        tag_line.append(&tag_close);
        let filter_tag = gtk::Button::new();
        filter_tag.set_widget_name("mesh-filter-tag");
        filter_tag.set_child(Some(&tag_line));
        filter_tag.set_valign(gtk::Align::Center);
        filter_tag.set_visible(false);
        filter_tag.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.filter.clear").as_str(),
        )]);
        filter_tag.set_tooltip_text(Some(words.get("mesh.filter.clear").as_str()));
        let filter_menu = menu(
            &words,
            "mesh.filter",
            "mesh-filter",
            Query::FILTERS
                .iter()
                .map(|id| filter_label(&words, id))
                .collect(),
            {
                let asked = Rc::clone(&asked);
                let filter_tag = filter_tag.clone();
                move |place| {
                    if let Some(id) = Query::FILTERS.get(place).copied() {
                        tag_label.set_label(&filter_label(&words, id));
                        filter_tag.set_visible(id != "all");
                        asked(Asked::Filter(id));
                    }
                }
            },
        );
        filter_tag.connect_clicked({
            let filter_menu = filter_menu.clone();
            move |_| filter_menu.set_selected(0)
        });
        let count = quiet("");
        count.set_widget_name("mesh-count");
        count.set_valign(gtk::Align::Center);
        count.set_ellipsize(gtk::pango::EllipsizeMode::None);
        let columns_button = gtk::MenuButton::new();
        columns_button.set_widget_name("mesh-columns-menu");
        columns_button.set_label(words.get("mesh.columns").as_str());
        columns_button.set_valign(gtk::Align::Center);
        columns_button.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.columns").as_str(),
        )]);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_widget_name("mesh-bar");
        bar.append(&search);
        bar.append(&group_menu);
        bar.append(&sort_menu);
        bar.append(&filter_menu);
        bar.append(&filter_tag);
        bar.append(&count);
        bar.append(&columns_button);

        let members = gtk::Box::new(gtk::Orientation::Vertical, 12);
        members.set_widget_name("mesh-members");
        let members_page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        members_page.append(&bar);
        members_page.append(&members);
        views.add_named(&members_page, Some("members"));
        for &(page, id) in &SEGMENTS[1..] {
            let placeholder = adw::StatusPage::new();
            placeholder.set_icon_name(Some("network-workgroup-symbolic"));
            placeholder.set_title(words.get(id).as_str());
            placeholder.set_description(Some(
                glib::markup_escape_text(words.get("page.unfinished").as_str()).as_str(),
            ));
            views.add_named(&placeholder, Some(page));
        }

        let demo = quiet("");
        demo.set_widget_name("mesh-demo");
        demo.set_wrap(true);
        demo.set_ellipsize(gtk::pango::EllipsizeMode::None);
        demo.set_visible(false);

        let network = gtk::Box::new(gtk::Orientation::Vertical, 16);
        // The notices are what is wrong with the network: at the top of the page, over what they are about.
        network.append(&notices);
        network.append(&card);
        network.append(&refusal);
        network.append(&segments);
        network.append(&views);

        let message = adw::StatusPage::new();
        message.set_widget_name("mesh-message");
        message.set_icon_name(Some("network-workgroup-symbolic"));
        // Before the first answer, the list is skeleton rows (F5).
        let waiting = gtk::Box::new(gtk::Orientation::Vertical, 0);
        waiting.append(&skeleton_list(words.get("mesh.state.joining").as_str()));
        let stack = gtk::Stack::new();
        stack.add_named(&message, Some(MESSAGE));
        stack.add_named(&network, Some(NETWORK));
        stack.add_named(&waiting, Some(WAITING));
        stack.set_visible_child_name(WAITING);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
        column.set_margin_top(16);
        column.set_margin_bottom(24);
        column.set_margin_start(16);
        column.set_margin_end(16);
        column.append(&demo);
        column.append(&stack);
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(COLUMN);
        clamp.set_child(Some(&column));
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_widget_name("mesh-page");
        // A narrow window scrolls the table sideways rather than cutting its columns.
        scroller.set_hscrollbar_policy(gtk::PolicyType::Automatic);
        scroller.set_child(Some(&clamp));

        // The heading of the group that has scrolled out of view stays over the page, in the page's column.
        let sticky_list = gtk::ListBox::new();
        sticky_list.set_selection_mode(gtk::SelectionMode::None);
        sticky_list.add_css_class("boxed-list");
        sticky_list.set_widget_name("mesh-sticky");
        sticky_list.set_focusable(false);
        sticky_list.update_state(&[gtk::accessible::State::Hidden(true)]);
        let sticky_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sticky_column.set_margin_start(16);
        sticky_column.set_margin_end(16);
        sticky_column.append(&sticky_list);
        let sticky = adw::Clamp::new();
        sticky.set_maximum_size(COLUMN);
        sticky.set_child(Some(&sticky_column));
        sticky.set_valign(gtk::Align::Start);
        sticky.set_visible(false);
        let root = gtk::Overlay::new();
        root.set_child(Some(&scroller));
        root.add_overlay(&sticky);

        let inner = Rc::new(Inner {
            language,
            root,
            scroller,
            demo,
            stack,
            message,
            card,
            name_row,
            status_row,
            name,
            status_dot,
            status,
            security,
            domain,
            address,
            region,
            join,
            refusal,
            notices,
            views,
            own_view,
            members,
            search,
            sort_menu,
            count,
            columns_button,
            sticky,
            sticky_list,
            syncing,
            sorting,
            asked,
            columns: RefCell::new(mesh_table::load()),
            column_actions: RefCell::new(Vec::new()),
            drawn_groups: RefCell::new(Vec::new()),
            rows: RefCell::new(HashMap::new()),
            focus_after: RefCell::new(None),
            sticky_for: Cell::new(None),
            sticky_action: RefCell::new(None),
            focus_wanted: Cell::new(false),
            state: RefCell::new(Drawn::default()),
            sizes: RefCell::new(Sizes::new()),
        });
        inner.build_columns_menu(&words);
        inner.connect_sticky();
        Self { inner }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::Overlay {
        &self.inner.root
    }

    /// Puts the focus in the search field whenever the page comes into view (K6): the first field of the page, so
    /// that the keyboard can go on from there. Not used while a screenshot is drawn.
    pub fn focus_on_open(&self) {
        let page = Rc::downgrade(&self.inner);
        self.inner.root.connect_map(move |_| {
            if let Some(page) = page.upgrade() {
                page.focus_wanted.set(true);
                page.take_focus_later();
            }
        });
    }

    /// Draws what is known now. `join_enabled` is whether the switch can be used: not in demo mode, not while
    /// the core is joining or leaving, not without a core.
    pub fn show(&self, shown: &Shown, join_enabled: bool) {
        let inner = &self.inner;
        let words = Words(inner.language);
        inner
            .demo
            .set_label(shown.demo.as_deref().unwrap_or_default());
        inner.demo.set_visible(shown.demo.is_some());
        match shown.kind {
            PageKind::Network => {
                inner.stack.set_visible_child_name(NETWORK);
            }
            PageKind::NoNetwork => {
                inner.message.set_title(&shown.message);
                inner.message.set_description(Some(
                    glib::markup_escape_text(words.get("mesh.empty.detail").as_str()).as_str(),
                ));
                inner.stack.set_visible_child_name(MESSAGE);
            }
            PageKind::Message => {
                inner.message.set_title(&shown.message);
                inner.message.set_description(None);
                inner.stack.set_visible_child_name(MESSAGE);
            }
            PageKind::Waiting => {
                inner.stack.set_visible_child_name(WAITING);
            }
        }
        if let Some(header) = &shown.header {
            inner.draw_header(&words, header, join_enabled);
        }
        inner
            .refusal
            .set_label(shown.refusal.as_deref().unwrap_or_default());
        inner.refusal.set_visible(shown.refusal.is_some());
        inner.draw_notices(&shown.notices);

        let sorting = inner.sorting.get();
        let changed = {
            let mut state = inner.state.borrow_mut();
            let changed = state.shown.as_ref().map(|old| &old.members) != Some(&shown.members)
                || state.sorting != Some(sorting);
            state.shown = Some(shown.clone());
            state.sorting = Some(sorting);
            changed
        };
        if changed {
            inner.draw_members();
        }
        if inner.focus_wanted.get() {
            inner.take_focus_later();
        }
    }

    /// Shows one of the segments, as pressing its button does.
    pub fn show_view(&self, page: &str) {
        self.inner.views.set_visible_child_name(page);
    }
}

/// A menu of a few choices, with a name for a screen reader and a tip. `chosen` is called with the place of what
/// the user picks.
fn menu(
    words: &Words,
    caption_id: &str,
    name: &str,
    items: Vec<String>,
    chosen: impl Fn(usize) + 'static,
) -> gtk::DropDown {
    let label = words.get(caption_id);
    let items: Vec<&str> = items.iter().map(String::as_str).collect();
    let menu = gtk::DropDown::from_strings(&items);
    menu.set_widget_name(name);
    menu.set_valign(gtk::Align::Center);
    menu.set_tooltip_text(Some(label.as_str()));
    menu.update_property(&[gtk::accessible::Property::Label(label.as_str())]);
    menu.connect_selected_notify(move |menu| chosen(menu.selected() as usize));
    menu
}

impl Inner {
    fn draw_header(&self, words: &Words, header: &HeaderShown, join_enabled: bool) {
        self.name.set_label(&header.name);
        self.status.set_label(&header.status);
        self.card
            .update_property(&[gtk::accessible::Property::Label(header.name.as_str())]);
        self.name_row
            .update_property(&[gtk::accessible::Property::Label(header.name.as_str())]);
        self.status_row
            .update_property(&[gtk::accessible::Property::Label(header.status.as_str())]);
        paint(&self.status_dot, header.status_tone);
        if header.status_tone == Tone::Neutral {
            self.status_dot.add_css_class("mesh-quiet");
        }
        self.security
            .set(&words.get("mesh.security"), header.security.as_deref());
        // The names are quiet and the values are not, unless the mode is a warning or a danger (docs/mesh-ui.md).
        paint(
            &self.security.value,
            if matches!(header.security_tone, Tone::Warning | Tone::Danger) {
                header.security_tone
            } else {
                Tone::Accent
            },
        );
        self.domain
            .set(&words.get("mesh.domain"), header.domain.as_deref());
        self.address
            .set(&words.get("mesh.address"), header.address.as_deref());
        self.region
            .set(&words.get("mesh.region"), header.region.as_deref());
        self.syncing.set(true);
        if self.join.is_active() != header.joined {
            self.join.set_active(header.joined);
        }
        self.syncing.set(false);
        self.join.set_sensitive(join_enabled);
    }

    fn draw_notices(&self, notices: &[NoticeShown]) {
        if self.state.borrow().notices == notices {
            return;
        }
        clear(&self.notices);
        for notice in notices {
            // The sentence is shown as it is written; a failure's detail goes under it.
            let text = match &notice.detail {
                Some(detail) => format!("{}\n{detail}", notice.text),
                None => notice.text.clone(),
            };
            let banner = adw::Banner::new(&text);
            banner.set_widget_name("mesh-notice");
            banner.set_use_markup(false);
            banner.set_revealed(true);
            // Only the notices the docs give an action to have a button. The settings of a network are not built
            // yet (staged for L2, docs/mesh-ui.md); the nearest place that exists is this device's segment.
            if let (Some(action), Some(own)) = (notice.action, &self.own_view) {
                banner.set_button_label(Some(Words(self.language).get(action.label_id()).as_str()));
                let own = own.clone();
                banner.connect_button_clicked(move |_| own.set_active(true));
            }
            self.notices.append(&banner);
        }
        self.notices.set_visible(!notices.is_empty());
        self.state.borrow_mut().notices = notices.to_vec();
    }

    /// Gives the search field the focus once the page is drawn, if it is still wanted by then.
    fn take_focus_later(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                if page.focus_wanted.get() && page.root.is_mapped() && page.search.is_mapped() {
                    page.focus_wanted.set(false);
                    let _ = page.search.grab_focus();
                }
            }
        });
    }

    /// Draws the table of members again.
    fn draw_members(self: &Rc<Self>) {
        clear(&self.members);
        self.rows.borrow_mut().clear();
        self.drawn_groups.borrow_mut().clear();
        // The heading on top is worked out again for what is drawn now.
        self.sticky_for.set(Some(usize::MAX));
        let state = self.state.borrow();
        let words = Words(self.language);
        let Some(members) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.members.as_ref())
        else {
            self.count.set_visible(false);
            self.queue_sticky();
            return;
        };
        if members.loading {
            self.count.set_visible(false);
            self.members
                .append(&skeleton_list(words.get("mesh.state.joining").as_str()));
            self.queue_sticky();
            return;
        }
        if let Some(empty) = &members.empty {
            let label = gtk::Label::new(Some(empty));
            label.set_widget_name("mesh-empty");
            label.add_css_class("mesh-quiet");
            label.set_wrap(true);
            label.set_margin_top(24);
            label.set_margin_bottom(24);
            self.members.append(&label);
            self.count.set_label(&words.fmt("mesh.count", &["0"]));
            self.count.set_visible(true);
            self.queue_sticky();
            return;
        }
        let total: usize = members.groups.iter().map(|group| group.rows.len()).sum();
        self.count
            .set_label(&words.fmt("mesh.count", &[&total.to_string()]));
        self.count.set_visible(true);
        let columns = self.columns.borrow().clone();
        let descending = self.sorting.get().descending;
        // Every column has a new size group, so that the cells of this drawing and the names of its columns agree.
        let sizes = Sizes::new();
        *self.sizes.borrow_mut() = sizes.clone();
        self.members
            .append(&self.columns_head(&words, &columns, &sizes));
        for (index, group) in members.groups.iter().enumerate() {
            let list = self.draw_group(&words, &state, group, &columns, &sizes, descending);
            if group.title.is_some() {
                self.drawn_groups.borrow_mut().push(DrawnGroup {
                    list: list.clone(),
                    index,
                });
            }
            self.members.append(&list);
        }
        drop(state);
        if let Some(name) = self.focus_after.borrow_mut().take() {
            if let Some(row) = self.rows.borrow().get(&name).cloned() {
                glib::idle_add_local_once(move || {
                    let _ = row.grab_focus();
                });
            }
        }
        self.queue_sticky();
    }

    /// The names of the columns, above the first group, in the widths of the rows below. They begin and end where
    /// the content of the rows does (the margin and the padding of a row), and each is in the size group of its
    /// column, so that it is as wide as the cells under it: the left edge of a name is the left edge of the text
    /// below it, the right edge of a number's name is the right edge of the numbers. The ones the daemon can sort
    /// by are buttons; the one the table is sorted by has the arrow.
    fn columns_head(self: &Rc<Self>, words: &Words, columns: &Columns, sizes: &Sizes) -> gtk::Box {
        let head = line();
        head.set_margin_start(ROW_MARGIN + ROW_PADDING);
        head.set_margin_end(ROW_MARGIN + ROW_PADDING);
        head.set_widget_name("mesh-columns");
        head.append(&spacer(ARROW));
        head.append(&spacer(DOT));
        let member = self.head_cell(
            words,
            words.get("mesh.column.member").as_str(),
            Some("name"),
            None,
            false,
        );
        member.set_hexpand(true);
        head.append(&member);
        for entry in columns.shown() {
            let column = entry.column;
            let name = self.head_cell(
                words,
                words.get(column.title_id()).as_str(),
                column.sort(),
                Some(sizes.of(column)),
                column.right(),
            );
            head.append(&name);
        }
        head
    }

    /// The name of one column: the same weight and colour whether it sorts or not, the arrow only on the column
    /// the table is sorted by. `group` is the column's size group, or `None` for the member's, which takes what is
    /// left.
    fn head_cell(
        self: &Rc<Self>,
        words: &Words,
        title: &str,
        sort: Option<&'static str>,
        group: Option<&gtk::SizeGroup>,
        right: bool,
    ) -> gtk::Widget {
        let label = gtk::Label::new(Some(title));
        label.set_xalign(if right { 1.0 } else { 0.0 });
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_valign(gtk::Align::Center);
        label.add_css_class("mesh-quiet");
        let widget: gtk::Widget = match sort {
            None => label.upcast(),
            Some(id) => self.sort_button(words, title, id, label, right),
        };
        if let Some(group) = group {
            group.add_widget(&widget);
        }
        widget
    }

    /// The name of a column that sorts: a flat button with the text of the other names. The arrow stands after
    /// the name, or before it in a column of numbers, which end at the right edge.
    fn sort_button(
        self: &Rc<Self>,
        words: &Words,
        title: &str,
        id: &'static str,
        label: gtk::Label,
        right: bool,
    ) -> gtk::Widget {
        let sorting = self.sorting.get();
        let current = sorting.id == id;
        let mark = gtk::Image::from_icon_name(if sorting.descending {
            "pan-down-symbolic"
        } else {
            "pan-up-symbolic"
        });
        mark.set_pixel_size(ARROW);
        mark.set_valign(gtk::Align::Center);
        mark.add_css_class("mesh-quiet");
        mark.set_accessible_role(gtk::AccessibleRole::Presentation);
        mark.set_visible(current);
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
        button.set_widget_name(&format!("mesh-head-{id}"));
        let state = match (current, sorting.descending) {
            (false, _) => String::new(),
            (true, false) => words.get("mesh.sort.ascending"),
            (true, true) => words.get("mesh.sort.descending"),
        };
        button.update_property(&[
            gtk::accessible::Property::Label(title),
            gtk::accessible::Property::Description(state.as_str()),
        ]);
        let page = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                page.sort_by(id);
            }
        });
        button.upcast()
    }

    /// The name of a column was pressed: sort by it, or turn the order round when the table already is. The sort
    /// menu follows. The table is drawn again once the signal has been handled: the button goes away with it.
    fn sort_by(self: &Rc<Self>, id: &'static str) {
        let before = self.sorting.get();
        let after = Sorting {
            id,
            descending: before.id == id && !before.descending,
        };
        self.sorting.set(after);
        if after.id != before.id {
            self.sync_sort_menu(after.id);
            (self.asked)(Asked::Sort(id));
        }
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                page.state.borrow_mut().sorting = Some(page.sorting.get());
                page.draw_members();
            }
        });
    }

    /// Shows the sort order in the menu without taking it for the user's doing.
    fn sync_sort_menu(&self, id: &str) {
        if let Some(place) = Query::SORTS.iter().position(|sort| *sort == id) {
            self.syncing.set(true);
            self.sort_menu.set_selected(place as u32);
            self.syncing.set(false);
        }
    }

    fn draw_group(
        self: &Rc<Self>,
        words: &Words,
        state: &Drawn,
        group: &GroupShown,
        columns: &Columns,
        sizes: &Sizes,
        descending: bool,
    ) -> gtk::ListBox {
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_widget_name(&format!(
            "mesh-section-{}",
            if group.key.is_empty() {
                "all"
            } else {
                &group.key
            }
        ));
        list.update_property(&[gtk::accessible::Property::Label(
            group
                .title
                .clone()
                .unwrap_or_else(|| words.get("mesh.view.members"))
                .as_str(),
        )]);
        let mut actions: Vec<Option<Action>> = Vec::new();
        let add = |list: &gtk::ListBox,
                   actions: &mut Vec<Option<Action>>,
                   row: gtk::ListBoxRow,
                   action: Option<Action>| {
            row.set_activatable(action.is_some());
            list.append(&row);
            actions.push(action);
        };

        let group_key = format!("g:{}", group.key);
        let open = state.open.get(&group_key).copied().unwrap_or(group.open);
        if let Some(title) = &group.title {
            let row = group_header(words, title, group, open, columns, sizes);
            self.remember(&row);
            add(
                &list,
                &mut actions,
                row,
                Some(Action::Toggle(group_key, open)),
            );
            if !open {
                self.connect(&list, actions);
                return list;
            }
            if let Some(summary) = &group.summary {
                for range in &summary.ranges {
                    let row = range_row(range, columns, sizes);
                    add(&list, &mut actions, row, None);
                }
            }
        }
        let rows: Vec<&RowShown> = if descending {
            group.rows.iter().rev().collect()
        } else {
            group.rows.iter().collect()
        };
        for member in rows {
            let key = format!("r:{}", member.id);
            let expandable = !member.children.is_empty();
            let member_open = expandable && state.open.get(&key).copied().unwrap_or(member.open);
            let row = member_row(
                words,
                member,
                expandable,
                member_open,
                !actions.is_empty(),
                columns,
                sizes,
            );
            self.remember(&row);
            add(
                &list,
                &mut actions,
                row,
                expandable.then_some(Action::Toggle(key, member_open)),
            );
            if !member_open {
                continue;
            }
            let everything = state.all.contains(&member.id);
            let count = if everything {
                member.children.len()
            } else {
                member.visible
            };
            for child in member.children.iter().take(count) {
                add(&list, &mut actions, child_row(child), None);
            }
            if !everything {
                if let Some(remaining) = &member.remaining {
                    let row = more_row(remaining);
                    add(
                        &list,
                        &mut actions,
                        row,
                        Some(Action::More(member.id.clone())),
                    );
                }
            }
        }
        self.connect(&list, actions);
        list
    }

    /// Notes a row that can take the focus again after the table is drawn anew.
    fn remember(&self, row: &gtk::ListBoxRow) {
        let name = row.widget_name().to_string();
        if name.starts_with("mesh-group-") || name.starts_with("mesh-row-") {
            self.rows.borrow_mut().insert(name, row.clone());
        }
    }

    /// Makes a row's activation (a click, Enter, Space) do what the row says. The list is drawn again once the
    /// signal has been handled, not inside it: the row that was activated goes away with it.
    fn connect(self: &Rc<Self>, list: &gtk::ListBox, actions: Vec<Option<Action>>) {
        let page: Weak<Inner> = Rc::downgrade(self);
        list.connect_row_activated(move |_, row| {
            let Some(Some(action)) = usize::try_from(row.index())
                .ok()
                .and_then(|place| actions.get(place))
                .cloned()
            else {
                return;
            };
            let page = page.clone();
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.apply(&action);
                }
            });
        });
    }

    /// Unfolds or folds, or shows the rest. The focus goes back to the row that was pressed, or for the rest of
    /// the children to the member that has them, so that it is not lost with the row that is drawn again.
    fn apply(self: &Rc<Self>, action: &Action) {
        let focus = match action {
            Action::Toggle(key, _) => match key.strip_prefix("g:") {
                Some(group) => format!("mesh-group-{group}"),
                None => format!("mesh-row-{}", key.strip_prefix("r:").unwrap_or(key)),
            },
            Action::More(id) => format!("mesh-row-{id}"),
        };
        {
            let mut state = self.state.borrow_mut();
            match action {
                Action::Toggle(key, open) => {
                    state.open.insert(key.clone(), !open);
                }
                Action::More(id) => {
                    state.all.insert(id.clone());
                }
            }
        }
        *self.focus_after.borrow_mut() = Some(focus);
        self.draw_members();
    }

    /// The menu of the columns: for each column whether it is shown, which way it moves and how wide it is,
    /// then "Restore defaults". What is chosen takes effect at once and is kept.
    fn build_columns_menu(self: &Rc<Self>, words: &Words) {
        const GROUP: &str = "mesh-columns";
        let page = Rc::downgrade(self);
        let group = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        let mut all = Vec::new();
        for column in Column::ALL {
            let id = column.id();
            let visible =
                gio::SimpleAction::new_stateful(&format!("visible-{id}"), None, &true.to_variant());
            visible.connect_activate({
                let page = page.clone();
                move |action, _| {
                    let on = !action
                        .state()
                        .and_then(|state| state.get::<bool>())
                        .unwrap_or(true);
                    if let Some(page) = page.upgrade() {
                        page.change_columns(|columns| columns.set_visible(column, on));
                    }
                }
            });
            let width = gio::SimpleAction::new_stateful(
                &format!("width-{id}"),
                Some(glib::VariantTy::STRING),
                &Width::Normal.id().to_variant(),
            );
            width.connect_activate({
                let page = page.clone();
                move |_, parameter| {
                    let chosen = parameter
                        .and_then(|parameter| parameter.str())
                        .and_then(Width::from_id);
                    if let (Some(width), Some(page)) = (chosen, page.upgrade()) {
                        page.change_columns(|columns| columns.set_width(column, width));
                    }
                }
            });
            let earlier = gio::SimpleAction::new(&format!("earlier-{id}"), None);
            earlier.connect_activate({
                let page = page.clone();
                move |_, _| {
                    if let Some(page) = page.upgrade() {
                        page.change_columns(|columns| columns.shift(column, true));
                    }
                }
            });
            let later = gio::SimpleAction::new(&format!("later-{id}"), None);
            later.connect_activate({
                let page = page.clone();
                move |_, _| {
                    if let Some(page) = page.upgrade() {
                        page.change_columns(|columns| columns.shift(column, false));
                    }
                }
            });
            for action in [&visible, &width, &earlier, &later] {
                group.add_action(action);
            }

            let submenu = gio::Menu::new();
            let shown = gio::Menu::new();
            shown.append(
                Some(words.get("mesh.columns.visible").as_str()),
                Some(format!("{GROUP}.visible-{id}").as_str()),
            );
            submenu.append_section(None, &shown);
            if column.movable() {
                let moves = gio::Menu::new();
                moves.append(
                    Some(words.get("mesh.columns.earlier").as_str()),
                    Some(format!("{GROUP}.earlier-{id}").as_str()),
                );
                moves.append(
                    Some(words.get("mesh.columns.later").as_str()),
                    Some(format!("{GROUP}.later-{id}").as_str()),
                );
                submenu.append_section(None, &moves);
            }
            let widths = gio::Menu::new();
            for choice in Width::ALL {
                let item = gio::MenuItem::new(Some(words.get(choice.title_id()).as_str()), None);
                item.set_action_and_target_value(
                    Some(format!("{GROUP}.width-{id}").as_str()),
                    Some(&choice.id().to_variant()),
                );
                widths.append_item(&item);
            }
            submenu.append_section(None, &widths);
            menu.append_submenu(Some(words.get(column.title_id()).as_str()), &submenu);
            all.push(ColumnActions {
                column,
                visible,
                width,
                earlier,
                later,
            });
        }
        let restore = gio::SimpleAction::new("restore", None);
        restore.connect_activate({
            let page = page.clone();
            move |_, _| {
                if let Some(page) = page.upgrade() {
                    page.change_columns(|columns| *columns = Columns::standard());
                }
            }
        });
        group.add_action(&restore);
        let last = gio::Menu::new();
        last.append(
            Some(words.get("mesh.columns.restore").as_str()),
            Some(format!("{GROUP}.restore").as_str()),
        );
        menu.append_section(None, &last);

        self.columns_button.set_menu_model(Some(&menu));
        self.columns_button.insert_action_group(GROUP, Some(&group));
        *self.column_actions.borrow_mut() = all;
        self.sync_column_actions();
    }

    /// Makes the menu of the columns show the columns as they are set.
    fn sync_column_actions(&self) {
        let columns = self.columns.borrow();
        for actions in self.column_actions.borrow().iter() {
            let entry = columns.entry(actions.column);
            actions.visible.set_state(&entry.visible.to_variant());
            actions.width.set_state(&entry.width.id().to_variant());
            actions
                .earlier
                .set_enabled(columns.can_shift(actions.column, true));
            actions
                .later
                .set_enabled(columns.can_shift(actions.column, false));
        }
    }

    /// Changes the columns, keeps them and draws the table again.
    fn change_columns(self: &Rc<Self>, change: impl FnOnce(&mut Columns)) {
        {
            let mut shown = self.columns.borrow_mut();
            let columns: &mut Columns = &mut shown;
            change(columns);
            mesh_table::save(columns);
        }
        self.sync_column_actions();
        self.draw_members();
    }

    /// Lets the heading of the group stay on top while the group is scrolled, and pressing it fold the group.
    fn connect_sticky(self: &Rc<Self>) {
        let adjustment = self.scroller.vadjustment();
        let page = Rc::downgrade(self);
        adjustment.connect_value_changed(move |_| {
            if let Some(page) = page.upgrade() {
                page.update_sticky();
            }
        });
        let page = Rc::downgrade(self);
        adjustment.connect_changed(move |_| {
            if let Some(page) = page.upgrade() {
                page.update_sticky();
            }
        });
        let page = Rc::downgrade(self);
        self.sticky_list.connect_row_activated(move |_, _| {
            let Some(action) = page
                .upgrade()
                .and_then(|page| page.sticky_action.borrow().clone())
            else {
                return;
            };
            let page = page.clone();
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.apply(&action);
                }
            });
        });
    }

    /// Works out the heading on top once the table has been laid out.
    fn queue_sticky(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                page.update_sticky();
            }
        });
    }

    /// The heading on top is the one of the last group whose own heading has scrolled out of view and that still
    /// has rows under it.
    fn update_sticky(&self) {
        let wanted = {
            let Ok(drawn) = self.drawn_groups.try_borrow() else {
                return;
            };
            let mut wanted = None;
            for group in drawn.iter() {
                let Some(bounds) = group.list.compute_bounds(&self.scroller) else {
                    continue;
                };
                if bounds.y() < -1.0 && bounds.y() + bounds.height() > (2 * ROW_HEIGHT) as f32 {
                    wanted = Some(group.index);
                }
            }
            wanted
        };
        if wanted == self.sticky_for.get() {
            return;
        }
        self.sticky_for.set(wanted);
        while let Some(row) = self.sticky_list.first_child() {
            self.sticky_list.remove(&row);
        }
        *self.sticky_action.borrow_mut() = None;
        let Some(index) = wanted else {
            self.sticky.set_visible(false);
            return;
        };
        let Ok(state) = self.state.try_borrow() else {
            self.sticky_for.set(Some(usize::MAX));
            return;
        };
        let Some(group) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.members.as_ref())
            .and_then(|members| members.groups.get(index))
        else {
            self.sticky.set_visible(false);
            return;
        };
        let Some(title) = &group.title else {
            self.sticky.set_visible(false);
            return;
        };
        let key = format!("g:{}", group.key);
        let open = state.open.get(&key).copied().unwrap_or(group.open);
        let words = Words(self.language);
        let columns = self.columns.borrow();
        let sizes = self.sizes.borrow().clone();
        let row = group_header(&words, title, group, open, &columns, &sizes);
        row.set_widget_name("mesh-sticky-group");
        row.set_focusable(false);
        row.set_activatable(true);
        self.sticky_list.append(&row);
        *self.sticky_action.borrow_mut() = Some(Action::Toggle(key, open));
        self.sticky.set_visible(true);
    }
}

/// The heading of a group: the line of another region, or the name of a group with its count and worst state.
/// The row is named so that the focus can come back to it.
fn group_header(
    words: &Words,
    title: &str,
    group: &GroupShown,
    open: bool,
    columns: &Columns,
    sizes: &Sizes,
) -> gtk::ListBoxRow {
    let separated = false;
    let row = match &group.summary {
        Some(summary) => summary_row(words, title, summary, open, separated, columns, sizes),
        None => heading_row(title, group, open, separated),
    };
    row.set_widget_name(&format!("mesh-group-{}", group.key));
    row.update_property(&[
        gtk::accessible::Property::Label(title),
        gtk::accessible::Property::Description(
            words
                .get(if open {
                    "mesh.expanded"
                } else {
                    "mesh.collapsed"
                })
                .as_str(),
        ),
    ]);
    row
}

/// The heading of a group that is not another region: its name, how many members and the worst thing in it.
fn heading_row(title: &str, group: &GroupShown, open: bool, separated: bool) -> gtk::ListBoxRow {
    let row = line();
    row.append(&arrow(open));
    let name = gtk::Label::new(Some(title));
    name.set_xalign(0.0);
    name.add_css_class("heading");
    name.set_valign(gtk::Align::BaselineFill);
    row.append(&name);
    let detail = [group.count.as_deref(), group.detail.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    // The count is the name's pair on one line: the same size and the same baseline, quieter only by its colour.
    let note = quiet(detail.as_str());
    note.set_valign(gtk::Align::BaselineFill);
    note.set_hexpand(true);
    row.append(&note);
    frame_with(&row, &name, &[&note], separated, ROW_HEIGHT)
}

/// Another region as one line: its name, whether it can be reached, the way out and the latency.
fn summary_row(
    words: &Words,
    title: &str,
    summary: &SummaryShown,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
) -> gtk::ListBoxRow {
    let row = line();
    row.append(&arrow(open));
    let name = gtk::Label::new(Some(title));
    name.set_xalign(0.0);
    name.add_css_class("heading");
    row.append(&name);
    row.append(&dot(summary.state_tone));
    let state = gtk::Label::new(Some(summary.state.as_str()));
    state.set_xalign(0.0);
    paint(&state, summary.state_tone);
    row.append(&state);
    let detail = [summary.via.as_deref(), summary.detail.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let note = quiet(&detail);
    note.set_hexpand(true);
    row.append(&note);
    let mut also = vec![state, note];
    if let Some(entry) = columns
        .shown()
        .find(|entry| entry.column == Column::Latency)
    {
        let (latency, number) = latency_cell(
            sizes.of(Column::Latency),
            &summary.latency,
            summary.latency_tone,
            Column::Latency.chars(entry.width),
        );
        latency.set_tooltip_text(Some(words.get("mesh.column.latency").as_str()));
        row.append(&latency);
        also.push(number);
    }
    let also: Vec<&gtk::Label> = also.iter().collect();
    frame_with(&row, &name, &also, separated, ROW_HEIGHT)
}

/// A summary range of another region: its network, its kind and the latency.
fn range_row(range: &crate::mesh::RangeShown, columns: &Columns, sizes: &Sizes) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&dot(range.state));
    let text = gtk::Label::new(Some(range.text.as_str()));
    text.set_xalign(0.0);
    text.add_css_class("numeric");
    text.add_css_class("monospace");
    row.append(&text);
    let kind = quiet(range.kind.as_ref().map_or("", |kind| kind.text.as_str()));
    kind.set_hexpand(true);
    row.append(&kind);
    let mut also = vec![kind];
    if let Some(entry) = columns
        .shown()
        .find(|entry| entry.column == Column::Latency)
    {
        let (latency, number) = latency_cell(
            sizes.of(Column::Latency),
            &range.latency,
            range.latency_tone,
            Column::Latency.chars(entry.width),
        );
        row.append(&latency);
        also.push(number);
    }
    let also: Vec<&gtk::Label> = also.iter().collect();
    let row = frame_with(&row, &text, &also, true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(range.text.as_str())]);
    row
}

/// One member: the arrow when it unfolds, the dot of its state, its name with its role and marks, and its columns.
fn member_row(
    words: &Words,
    member: &RowShown,
    expandable: bool,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
) -> gtk::ListBoxRow {
    let row = line();
    if expandable {
        row.append(&arrow(open));
    } else {
        row.append(&spacer(ARROW));
    }
    row.append(&dot(member.state));
    let name = gtk::Label::new(Some(member.name.as_str()));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_tooltip_text(Some(member.tooltip.as_str()));
    // The role is a neutral tag after the name (N34); what else the member says about itself (that it is this
    // device, what it holds) is quiet text, and the marks are a status and have the warning colour.
    let role = member
        .tags
        .first()
        .filter(|tag| tag.tone == Tone::Accent)
        .map(|tag| tag.text.as_str());
    let quiet_tags: Vec<&Tag> = member
        .tags
        .iter()
        .skip(usize::from(role.is_some()))
        .filter(|tag| tag.tone != Tone::Warning)
        .collect();
    let marks: Vec<&Tag> = member
        .tags
        .iter()
        .filter(|tag| tag.tone == Tone::Warning)
        .collect();
    let mut quiet_text = tag_text(&quiet_tags);
    if let Some(contains) = &member.contains {
        if !quiet_text.is_empty() {
            quiet_text.push_str(" · ");
        }
        quiet_text.push_str(contains);
    }
    let tags = quiet(&quiet_text);
    tags.set_visible(!quiet_text.is_empty());
    let mark_text = tag_text(&marks);
    let flags = gtk::Label::new(Some(mark_text.as_str()));
    flags.set_xalign(0.0);
    flags.set_ellipsize(gtk::pango::EllipsizeMode::End);
    paint(&flags, Tone::Warning);
    flags.set_visible(!mark_text.is_empty());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&name);
    if let Some(role) = role {
        // Not one of the texts the row is centred by: the tag is a badge, with a frame of its own.
        who.append(&role_tag(role).0);
    }
    who.append(&tags);
    who.append(&flags);
    row.append(&who);
    let mut also = vec![tags, flags];
    for entry in columns.shown() {
        let chars = entry.column.chars(entry.width);
        match entry.column {
            Column::Address => {
                let address = data_cell(&member.address, chars, true, true);
                sizes.of(entry.column).add_widget(&address);
                row.append(&address);
                also.push(address);
            }
            Column::Connection => {
                let connection = cell(&member.connection, chars, false, false);
                sizes.of(entry.column).add_widget(&connection);
                row.append(&connection);
                also.push(connection);
            }
            Column::Transport => {
                let transport = data_cell(&member.transport, chars, false, false);
                sizes.of(entry.column).add_widget(&transport);
                row.append(&transport);
                also.push(transport);
            }
            Column::Latency => {
                let (latency, number) = latency_cell(
                    sizes.of(entry.column),
                    &member.latency,
                    member.latency_tone,
                    chars,
                );
                row.append(&latency);
                also.push(number);
            }
        }
    }

    // Every text of the row counts, as it does in the row's text block: a name without an ascender is lower
    // than the connection beside it, and a mark in another font is higher than both.
    let also: Vec<&gtk::Label> = also.iter().collect();
    let frame = frame_with(&row, &name, &also, separated, ROW_HEIGHT);
    frame.set_widget_name(&format!("mesh-row-{}", member.id));
    let mut description = vec![
        member.address.clone(),
        member.connection.clone(),
        member.latency.clone(),
    ];
    if let Some(role) = role {
        description.insert(0, role.to_owned());
    }
    if !mark_text.is_empty() {
        description.push(mark_text);
    }
    if expandable {
        description.push(words.get(if open {
            "mesh.expanded"
        } else {
            "mesh.collapsed"
        }));
    }
    frame.update_property(&[
        gtk::accessible::Property::Label(member.name.as_str()),
        gtk::accessible::Property::Description(description.join(", ").as_str()),
    ]);
    frame
}

/// What a member unfolds into: a virtual machine, a subnet or a named device, with its domain or address. What
/// the search found has the soft highlight of the brand behind its name, and is not set in another weight (H10).
fn child_row(child: &crate::mesh::ChildShown) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    let icon = gtk::Image::from_icon_name(match child.kind.as_str() {
        "vm" => "computer-symbolic",
        "device" => "network-server-symbolic",
        _ => "network-wired-symbolic",
    });
    icon.set_pixel_size(DOT);
    icon.set_valign(gtk::Align::Center);
    icon.add_css_class("mesh-quiet");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.append(&icon);
    let name = gtk::Label::new(Some(child.name.as_str()));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if child.matched {
        let found = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        found.add_css_class("mesh-match");
        found.append(&name);
        row.append(&found);
    } else {
        row.append(&name);
    }
    let detail = quiet(child.detail.as_deref().unwrap_or_default());
    detail.set_hexpand(true);
    detail.set_visible(child.detail.is_some());
    row.append(&detail);
    let row = frame_with(&row, &name, &[&detail], true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(child.name.as_str())]);
    row
}

/// The row that shows the children the list cut off ("3 more").
fn more_row(text: &str) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&spacer(DOT));
    let label = quiet(text);
    row.append(&label);
    let row = frame(&row, &label, true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(text)]);
    row
}
