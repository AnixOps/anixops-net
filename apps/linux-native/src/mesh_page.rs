//! The mesh page's widgets: the header (network name, status, encryption, the switch that joins), the notices,
//! the four segments (members, subnets, paths, this device), the table of members
//! grouped by region or role, the table of subnets, and the pane at the side that shows the details of the member
//! or the subnet that was chosen ([`crate::mesh_detail`]). What they say is decided in [`crate::mesh`]; this only
//! draws it.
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
//! * the search, the menus, the active filter, the count and the columns' menu are one row;
//! * the table of subnets is the same table: its own names of columns (sorted by the page, since the core does not
//!   sort subnets), its own menu of columns kept under its own key, and a header that stays on top;
//! * a row of a member or a subnet opens its details at the side (a click, Enter or Space), and a row that unfolds
//!   has its arrow as a button of its own.
//!
//! Which groups and rows are unfolded is the page's own: the shared layer says what is open by default (the local
//! region, a row the search found something in), and what the user unfolded or folded wins over it. Every row has a
//! fixed height and its columns have fixed widths, so the columns line up from one row to the next. All the
//! secondary text is the body size in the colour of label-2 (the style classes of `data/mesh.css`).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::mesh::{
    self, filter_label, member_key, subnet_key, GroupShown, HeaderShown, NoticeShown, PageKind,
    Query, RowShown, Shown, SubnetShown, SummaryShown, Tag, Tone, Words,
};
use crate::mesh_detail::DetailPane;
use crate::mesh_dialogs::{self, Done, Submit};
use crate::mesh_own::{
    networks_request, saved_names, Change, Forms, Outcome, OwnShown, PathDraft, Request,
};
use crate::mesh_own_page::{self, Act, Do, TOOL};
use crate::mesh_paths_page::{self, PathTable, Sort};
use crate::mesh_table::{self, Column, Layout as Columns, Table, Width};
use crate::optical::OpticalBox;
use crate::Language;

/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 960;
/// The height of a member row and of a group's heading, in logical pixels.
pub(crate) const ROW_HEIGHT: i32 = 40;
/// The height of a row that belongs to a member (a virtual machine, a subnet, a summary range).
pub(crate) const CHILD_HEIGHT: i32 = 36;
/// The height of the row that holds the network's name.
const TITLE_HEIGHT: i32 = 48;
/// The width of the arrow that unfolds a row, and of the dot of its state.
pub(crate) const ARROW: i32 = 16;
pub(crate) const DOT: i32 = 10;
/// The space between a latency's dot and its number, and between a column's name and its arrow.
pub(crate) const DOT_GAP: i32 = 6;
/// The margin of the content of a row, and the padding a boxed list gives its rows. What stands over a table,
/// the names of the columns, has both on each side, so that it begins and ends where the rows' content does.
pub(crate) const ROW_MARGIN: i32 = 12;
pub(crate) const ROW_PADDING: i32 = 2;

/// The width of the pane of details at the side of the page, in logical pixels: at least and at most.
const PANE_MIN: f64 = 340.0;
const PANE_MAX: f64 = 400.0;
/// Below this width of the page the pane does not stand beside the table but over it.
const FOLD_AT: f64 = 900.0;
/// The least the page is asked to be, so that its breakpoint has a size to work from.
const PAGE_MIN: (i32, i32) = (280, 200);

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
    /// Ask the core again for what it did not answer.
    Retry,
}

/// What the page sends to the core: the request and, once the core has answered, what came of it. Nothing that
/// changes the network is sent in demo mode; the window decides.
pub type Dispatch = Rc<dyn Fn(Request, Box<dyn FnOnce(Outcome)>)>;

/// How long the line that says what was removed, with the button that takes it back, stays.
const BANNER_FOR: Duration = Duration::from_secs(8);

/// What a row of a boxed list does when it is activated.
#[derive(Clone, Debug)]
enum Action {
    /// Unfold or fold the group or member behind this key; the flag is whether it is open now.
    Toggle(String, bool),
    /// Show all the children of the member with this id (`s:<subnet>` for the children of a subnet).
    More(String),
    /// Open the details of the member or subnet with this key ([`member_key`], [`subnet_key`]).
    Select(String),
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
    table: Table,
    column: Column,
    visible: gio::SimpleAction,
    width: gio::SimpleAction,
    earlier: gio::SimpleAction,
    later: gio::SimpleAction,
}

/// A line of the header card under the status: the name of a fact and its value, one row of the card. The names
/// of all the facts are one size group, so that the values stand in one column.
pub(crate) struct Fact {
    pub(crate) row: gtk::ListBoxRow,
    key: gtk::Label,
    value: gtk::Label,
}

impl Fact {
    /// `name` is the widget name of the value. An identifier is in the monospace face and can be selected.
    /// `separated` puts the hairline over the row: every row of a card but its first.
    pub(crate) fn new(
        name: &str,
        identifier: bool,
        keys: &gtk::SizeGroup,
        separated: bool,
    ) -> Self {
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
        let row = frame_with(&line, &key, &[&value], separated, ROW_HEIGHT);
        row.set_focusable(false);
        Self { row, key, value }
    }

    pub(crate) fn set(&self, name: &str, value: Option<&str>) {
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
struct Sizes([gtk::SizeGroup; 7]);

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

/// The action of the page banner's button: the undo of what the banner says, where there is one.
type BannerAction = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

struct Inner {
    language: Language,
    /// The page: a split view with the details at its side, in a bin that folds the pane over the page when the
    /// window is narrow.
    root: adw::BreakpointBin,
    split: adw::OverlaySplitView,
    detail: DetailPane,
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
    /// The buttons of the segments, by the name of their page. The one for the network's own settings is where
    /// 「网络设置」 goes.
    segments: Vec<(&'static str, gtk::ToggleButton)>,
    /// The segment that is shown now.
    view: Cell<&'static str>,
    members: gtk::Box,
    subnets: gtk::Box,
    paths: gtk::Box,
    /// The segment of this device: its parts are drawn again when what they say changes.
    own: gtk::Box,
    own_drawn: RefCell<Option<Option<OwnShown>>>,
    /// The name of the control that had the focus when a change was sent: it has it again when its segment is drawn
    /// again.
    own_focus: RefCell<Option<String>>,
    /// Sends to the core.
    send: Dispatch,
    /// Why the last change was refused, under the header.
    change_error: gtk::Label,
    /// What the page says of what it did (a network or a path was removed), with a button that undoes it where it
    /// can, and the number of the saying that is on, so that an old timeout does not hide a newer saying.
    banner: adw::Banner,
    banner_action: BannerAction,
    banner_generation: Cell<u32>,
    /// The menu of the network, and the button that adds a network where there is none.
    more: gtk::MenuButton,
    add_button: gtk::Button,
    /// All the custom paths are shown, not the first few.
    custom_all: Cell<bool>,
    /// A form is open; the form `--mesh-dialog` asked for, until it is open.
    dialog_open: Cell<bool>,
    dialog_wanted: Cell<Option<&'static str>>,
    /// The form that was asked for by `--mesh-dialog` is drawn as it is, with no field in editing.
    dialog_resting: Cell<bool>,
    /// The row over the tables: the search, and for the members the menus, the filter's tag, the count and the
    /// menu of the columns.
    bar: gtk::Box,
    search: gtk::SearchEntry,
    group_menu: gtk::DropDown,
    sort_menu: gtk::DropDown,
    filter_menu: gtk::DropDown,
    filter_tag: gtk::Button,
    count: gtk::Label,
    /// What the count says for each table (members, subnets); `None` while there is nothing to count.
    counts: RefCell<[Option<String>; 2]>,
    columns_button: gtk::MenuButton,
    /// The menu of the columns of each table, which the button shows for the segment that is shown.
    columns_menus: RefCell<Vec<(Table, gio::Menu)>>,
    /// The heading of the group that has scrolled out of view, and the list that holds it.
    sticky: adw::Clamp,
    sticky_list: gtk::ListBox,
    /// The names of the columns of the subnets, which stay on top when they have scrolled out of view.
    sticky_head: gtk::ListBox,
    sticky_head_shown: Cell<bool>,
    /// Set while the page itself changes a control, so that this is not taken for the user's doing.
    syncing: Rc<Cell<bool>>,
    sorting: Rc<Cell<Sorting>>,
    asked: Rc<dyn Fn(Asked)>,
    /// The columns of each table as set, and what the menus of the columns act on.
    columns: RefCell<Columns>,
    subnet_columns: RefCell<Columns>,
    column_actions: RefCell<Vec<ColumnActions>>,
    /// How the two tables of the paths are sorted; `None` is the order the core gave them in.
    link_sorting: Cell<Sort>,
    custom_sorting: Cell<Sort>,
    /// How the subnets are sorted; `None` is the order the core gave them in.
    subnet_sorting: Cell<Option<Sorting>>,
    /// The names of the columns of the subnets as drawn.
    subnet_head: RefCell<Option<gtk::Box>>,
    /// The details that stand at the side (a key of [`member_key`] or [`subnet_key`]), and the rows that open them.
    selected: RefCell<Option<String>>,
    selectable: RefCell<HashMap<String, gtk::ListBoxRow>>,
    /// A member (by name) or a subnet that is to be opened as soon as the page has it (`--mesh-select`).
    pending_select: RefCell<Option<String>>,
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
    /// The size groups of the columns of the tables as drawn.
    sizes: RefCell<Sizes>,
    subnet_sizes: RefCell<Sizes>,
}

pub struct MeshPage {
    inner: Rc<Inner>,
}

/// Colours a widget for a status; the other tones leave it as it is.
pub(crate) fn paint(widget: &impl IsA<gtk::Widget>, tone: Tone) {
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
pub(crate) fn quiet(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.add_css_class("mesh-quiet");
    label
}

/// A cell of a fixed width, in characters. `right` puts the text against the right edge, as numbers are.
pub(crate) fn cell(text: &str, chars: i32, right: bool, numeric: bool) -> gtk::Label {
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
pub(crate) fn data_cell(text: &str, chars: i32, numeric: bool, monospace: bool) -> gtk::Label {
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
pub(crate) fn latency_cell(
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
pub(crate) fn dot(tone: Tone) -> gtk::Image {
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
pub(crate) fn arrow(open: bool) -> gtk::Image {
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

/// The arrow of a row that unfolds, as a button of its own: the row itself opens the details of what it stands
/// for, so folding is a control beside its name. It takes no padding, so that it stands where the arrow of a
/// row that does not unfold has its room.
pub(crate) fn toggle_button(
    words: &Words,
    name: &str,
    open: bool,
    press: Rc<dyn Fn()>,
) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_child(Some(&arrow(open)));
    button.add_css_class("flat");
    button.add_css_class("mesh-toggle");
    button.set_valign(gtk::Align::Center);
    button.set_focus_on_click(false);
    button.update_property(&[
        gtk::accessible::Property::Label(name),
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
    button.connect_clicked(move |_| press());
    button
}

/// Room where the arrow of an expandable row would be.
pub(crate) fn spacer(width: i32) -> gtk::Box {
    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_size_request(width, -1);
    space
}

/// The role of a member: a neutral tag after its name. The tag draws the frame; its text is a label of its own, so
/// that the text's frame is the text and nothing else. Returns the tag and the label.
pub(crate) fn role_tag(text: &str) -> (gtk::Box, gtk::Label) {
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
pub(crate) fn frame(
    line: &gtk::Box,
    reference: &gtk::Label,
    separated: bool,
    height: i32,
) -> gtk::ListBoxRow {
    frame_with(line, reference, &[], separated, height)
}

/// A row whose centred span also counts the glyphs of `also`: the highest top and the lowest baseline of all the
/// texts of the row, which is what the row's text block is made of.
pub(crate) fn frame_with(
    line: &gtk::Box,
    reference: &gtk::Label,
    also: &[&gtk::Label],
    separated: bool,
    height: i32,
) -> gtk::ListBoxRow {
    frame_tailed(line, reference, also, separated, height, None)
}

/// A row like [`frame_with`] with a control at its end that is not part of the line: it is centred in the row
/// itself, where the glyphs of the text are centred too, and so is not moved with the line when the line is
/// shifted to centre the glyphs. The line has to leave room for it.
pub(crate) fn frame_tailed(
    line: &gtk::Box,
    reference: &gtk::Label,
    also: &[&gtk::Label],
    separated: bool,
    height: i32,
    tail: Option<&gtk::Widget>,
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
    if let Some(tail) = tail {
        tail.set_halign(gtk::Align::End);
        tail.set_valign(gtk::Align::Center);
        tail.set_margin_end(ROW_MARGIN);
        outer.add_overlay(tail);
    }
    if separated {
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        separator.set_valign(gtk::Align::Start);
        separator.set_can_target(false);
        outer.add_overlay(&separator);
    }
    let row = gtk::ListBoxRow::new();
    // The overlay's line is the row's only divider: the stylesheet draws none for it (the row keeps its padding).
    row.add_css_class("anx-own-divider");
    row.set_activatable(false);
    row.set_height_request(height);
    row.set_child(Some(&outer));
    row
}

pub(crate) fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 12)
}

/// One entry of the menu of a row: its words, whether it is destructive, whether a line stands over it, and what
/// it does.
pub(crate) struct MenuItem {
    pub label: String,
    pub destructive: bool,
    pub separated: bool,
    pub press: Rc<dyn Fn()>,
}

/// The ⋯ button of a row: a flat square with the icon, named for a screen reader and with a tip.
pub(crate) fn menu_button(label: &str, name: &str) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.set_icon_name("view-more-symbolic");
    button.set_widget_name(name);
    button.add_css_class("flat");
    button.add_css_class("mesh-copy");
    button.set_valign(gtk::Align::Center);
    button.set_size_request(TOOL, TOOL);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Gives a menu button its entries: a popover of flat buttons, a hairline over the ones that are separated and the
/// words of a destructive one in the colour of danger. What an entry does is done after the menu has closed, since
/// it may draw the row (and the menu with it) again.
pub(crate) fn fill_menu(button: &gtk::MenuButton, items: Vec<MenuItem>) {
    let popover = gtk::Popover::new();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for item in items {
        if item.separated {
            column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let label = gtk::Label::new(Some(item.label.as_str()));
        label.set_xalign(0.0);
        if item.destructive {
            label.add_css_class("error");
        }
        let entry = gtk::Button::new();
        entry.set_child(Some(&label));
        entry.add_css_class("flat");
        entry.update_property(&[gtk::accessible::Property::Label(item.label.as_str())]);
        let press = item.press;
        let popover = popover.downgrade();
        entry.connect_clicked(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
            let press = Rc::clone(&press);
            glib::idle_add_local_once(move || press());
        });
        column.append(&entry);
    }
    popover.set_child(Some(&column));
    button.set_popover(Some(&popover));
}

/// Removes everything from a box.
pub(crate) fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// The text of a list of tags, one after the other.
pub(crate) fn tag_text(tags: &[&Tag]) -> String {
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
    row.add_css_class("anx-own-divider");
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
    pub fn new(
        language: Language,
        asked: impl Fn(Asked) + 'static,
        send: impl Fn(Request, Box<dyn FnOnce(Outcome)>) + 'static,
    ) -> Self {
        let send: Dispatch = Rc::new(send);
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
        name.set_hexpand(true);
        // The menu of the network (its settings, adding one, removing this one) is at the end of the name's row.
        let more = menu_button(words.get("mesh.menu").as_str(), "mesh-more");
        more.set_visible(false);
        // The button is centred in the row and not in the line, which is moved to centre the glyphs of the name.
        name.set_margin_end(TOOL + 12);
        let name_line = line();
        name_line.append(&name);
        let name_row = frame_tailed(
            &name_line,
            &name,
            &[],
            false,
            TITLE_HEIGHT,
            Some(more.upcast_ref()),
        );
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
        let security = Fact::new("mesh-security", false, &keys, true);
        let domain = Fact::new("mesh-domain", true, &keys, true);
        let address = Fact::new("mesh-address", true, &keys, true);
        let region = Fact::new("mesh-region", false, &keys, true);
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
        let change_error = gtk::Label::new(None);
        change_error.set_widget_name("mesh-change-error");
        change_error.set_xalign(0.0);
        change_error.set_wrap(true);
        change_error.set_selectable(true);
        change_error.add_css_class("error");
        change_error.set_visible(false);
        let banner = adw::Banner::new("");
        banner.set_widget_name("mesh-banner");
        banner.set_use_markup(false);
        let banner_action: BannerAction = Rc::new(RefCell::new(None));
        banner.connect_button_clicked({
            let banner_action = Rc::clone(&banner_action);
            move |_| {
                let action = banner_action.borrow().clone();
                if let Some(action) = action {
                    action();
                }
            }
        });
        let add_button = gtk::Button::with_label(words.get("mesh.network.add").as_str());
        add_button.set_widget_name("mesh-add-network");
        add_button.add_css_class("suggested-action");
        add_button.add_css_class("pill");
        add_button.set_halign(gtk::Align::Center);
        add_button.set_visible(false);
        let notices = gtk::Box::new(gtk::Orientation::Vertical, 8);
        notices.set_widget_name("mesh-notices");
        notices.set_visible(false);

        // The four segments.
        let views = gtk::Stack::new();
        views.set_vexpand(true);
        let segments = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        segments.set_widget_name("mesh-views");
        segments.add_css_class("linked");
        segments.set_halign(gtk::Align::Start);
        let mut first: Option<gtk::ToggleButton> = None;
        let mut buttons: Vec<(&'static str, gtk::ToggleButton)> = Vec::new();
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
            buttons.push((page, button.clone()));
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
        views.add_named(&members, Some("members"));
        let subnets = gtk::Box::new(gtk::Orientation::Vertical, 12);
        subnets.set_widget_name("mesh-subnets");
        views.add_named(&subnets, Some("subnets"));
        let paths = gtk::Box::new(gtk::Orientation::Vertical, 12);
        paths.set_widget_name("mesh-paths-view");
        views.add_named(&paths, Some("paths"));
        let own = gtk::Box::new(gtk::Orientation::Vertical, 0);
        own.set_widget_name("mesh-own");
        views.add_named(&own, Some("own"));
        // The bar is over the members and the subnets, which share the search; the other segments have none.
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        body.append(&bar);
        body.append(&views);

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
        network.append(&change_error);
        network.append(&segments);
        network.append(&body);

        let message = adw::StatusPage::new();
        message.set_widget_name("mesh-message");
        message.set_icon_name(Some("network-workgroup-symbolic"));
        message.set_child(Some(&add_button));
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
        column.append(&banner);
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
        sticky_list.set_visible(false);
        sticky_list.update_state(&[gtk::accessible::State::Hidden(true)]);
        let sticky_head = gtk::ListBox::new();
        sticky_head.set_selection_mode(gtk::SelectionMode::None);
        sticky_head.add_css_class("boxed-list");
        sticky_head.set_widget_name("mesh-sticky-head");
        sticky_head.set_focusable(false);
        sticky_head.set_visible(false);
        sticky_head.update_state(&[gtk::accessible::State::Hidden(true)]);
        let sticky_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sticky_column.set_margin_start(16);
        sticky_column.set_margin_end(16);
        sticky_column.append(&sticky_list);
        sticky_column.append(&sticky_head);
        let sticky = adw::Clamp::new();
        sticky.set_maximum_size(COLUMN);
        sticky.set_child(Some(&sticky_column));
        sticky.set_valign(gtk::Align::Start);
        sticky.set_visible(false);
        let content_overlay = gtk::Overlay::new();
        content_overlay.set_child(Some(&scroller));
        content_overlay.add_overlay(&sticky);

        // The details of the member or subnet that was chosen stand at the side of the table; the table keeps its
        // place (N21). Where the page is too narrow for both, the pane comes over it.
        let detail = DetailPane::new(language);
        let split = adw::OverlaySplitView::new();
        split.set_sidebar_position(gtk::PackType::End);
        split.set_show_sidebar(false);
        split.set_min_sidebar_width(PANE_MIN);
        split.set_max_sidebar_width(PANE_MAX);
        split.set_sidebar_width_fraction(0.34);
        split.set_enable_show_gesture(false);
        split.set_enable_hide_gesture(false);
        split.set_content(Some(&content_overlay));
        split.set_sidebar(Some(detail.widget()));
        let root = adw::BreakpointBin::new();
        root.set_width_request(PAGE_MIN.0);
        root.set_height_request(PAGE_MIN.1);
        root.set_child(Some(&split));
        let fold = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            FOLD_AT,
            adw::LengthUnit::Sp,
        ));
        fold.add_setter(&split, "collapsed", Some(&true.to_value()));
        root.add_breakpoint(fold);

        let inner = Rc::new(Inner {
            language,
            root,
            split,
            detail,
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
            segments: buttons,
            view: Cell::new("members"),
            members,
            subnets,
            paths,
            own,
            own_drawn: RefCell::new(None),
            own_focus: RefCell::new(None),
            send,
            change_error,
            banner,
            banner_action,
            banner_generation: Cell::new(0),
            more,
            add_button,
            custom_all: Cell::new(false),
            dialog_open: Cell::new(false),
            dialog_wanted: Cell::new(None),
            dialog_resting: Cell::new(false),
            bar,
            search,
            group_menu,
            sort_menu,
            filter_menu,
            filter_tag,
            count,
            counts: RefCell::new([None, None]),
            columns_button,
            columns_menus: RefCell::new(Vec::new()),
            sticky,
            sticky_list,
            sticky_head,
            sticky_head_shown: Cell::new(false),
            syncing,
            sorting,
            asked,
            columns: RefCell::new(mesh_table::load(Table::Members)),
            subnet_columns: RefCell::new(mesh_table::load(Table::Subnets)),
            column_actions: RefCell::new(Vec::new()),
            link_sorting: Cell::new(None),
            custom_sorting: Cell::new(None),
            subnet_sorting: Cell::new(None),
            subnet_head: RefCell::new(None),
            selected: RefCell::new(None),
            selectable: RefCell::new(HashMap::new()),
            pending_select: RefCell::new(None),
            drawn_groups: RefCell::new(Vec::new()),
            rows: RefCell::new(HashMap::new()),
            focus_after: RefCell::new(None),
            sticky_for: Cell::new(None),
            sticky_action: RefCell::new(None),
            focus_wanted: Cell::new(false),
            state: RefCell::new(Drawn::default()),
            sizes: RefCell::new(Sizes::new()),
            subnet_sizes: RefCell::new(Sizes::new()),
        });
        inner.build_columns_menu(&words);
        inner.connect_sticky();
        inner.connect_views();
        inner.connect_detail();
        inner.connect_network_menu();
        inner.sync_bar();
        Self { inner }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &adw::BreakpointBin {
        &self.inner.root
    }

    /// Opens the details of the member with this name, or of the subnet, as soon as the page has them. For the
    /// screenshots (`--mesh-select`).
    pub fn select_on_show(&self, wanted: &str) {
        *self.inner.pending_select.borrow_mut() = Some(wanted.to_owned());
    }

    /// Opens the form with this name (`settings`, `add`, `region`, `path-edit`, `remove`) as soon as the page has
    /// what it needs. For the screenshots (`--mesh-dialog`).
    pub fn open_dialog_on_show(&self, name: &'static str) {
        self.inner.dialog_wanted.set(Some(name));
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

    /// Draws what is known now. `join_enabled` is whether the switch can be used: in demo mode it can (it turns
    /// back and the page says why), otherwise not while the core is joining or leaving, not without a core.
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
        inner.more.set_visible(shown.kind == PageKind::Network);
        inner
            .add_button
            .set_visible(shown.kind == PageKind::NoNetwork && shown.demo.is_none());

        let sorting = inner.sorting.get();
        let (members, subnets, paths) = {
            let mut state = inner.state.borrow_mut();
            let old = state.shown.as_ref();
            let members = old.map(|old| &old.members) != Some(&shown.members)
                || state.sorting != Some(sorting);
            let subnets = old.map(|old| &old.subnets) != Some(&shown.subnets);
            let paths = old.map(|old| &old.paths) != Some(&shown.paths);
            state.shown = Some(shown.clone());
            state.sorting = Some(sorting);
            (members, subnets, paths)
        };
        if members {
            inner.draw_members();
        }
        if subnets {
            inner.draw_subnets();
        }
        if paths {
            inner.draw_paths();
        }
        inner.draw_own();
        inner.sync_facts();
        // The details follow what the answers say now, and what was asked for before they came is opened.
        inner.sync_detail();
        inner.select_pending();
        inner.mark_selected();
        if inner.focus_wanted.get() {
            inner.take_focus_later();
        }
        inner.open_requested();
    }

    /// Shows one of the segments, as pressing its button does.
    pub fn show_view(&self, page: &str) {
        match self.inner.segment(page) {
            Some(button) => button.set_active(true),
            None => self.inner.views.set_visible_child_name(page),
        }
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

    fn draw_notices(self: &Rc<Self>, notices: &[NoticeShown]) {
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
            // A card with the warning icon, the sentence and, for the notices that have one, a button: the
            // library's banner has no icon and no warning style.
            let banner = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            banner.set_widget_name("mesh-notice");
            banner.add_css_class("card");
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.set_valign(gtk::Align::Center);
            icon.set_margin_start(12);
            paint(&icon, Tone::Warning);
            let sentence = gtk::Label::new(Some(text.as_str()));
            sentence.set_xalign(0.0);
            sentence.set_hexpand(true);
            sentence.set_wrap(true);
            sentence.set_selectable(true);
            sentence.set_margin_top(10);
            sentence.set_margin_bottom(10);
            banner.append(&icon);
            banner.append(&sentence);
            banner.update_property(&[gtk::accessible::Property::Label(text.as_str())]);
            // Only the notices the docs give an action to have a button: 「网络设置」 opens the settings.
            if let Some(action) = notice.action {
                let button =
                    gtk::Button::with_label(Words(self.language).get(action.label_id()).as_str());
                button.set_valign(gtk::Align::Center);
                button.set_margin_end(12);
                let page = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(page) = page.upgrade() {
                        page.open_settings();
                    }
                });
                banner.append(&button);
            } else {
                sentence.set_margin_end(12);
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
        self.rows
            .borrow_mut()
            .retain(|name, _| name.starts_with("mesh-subnet-"));
        self.selectable
            .borrow_mut()
            .retain(|key, _| key.starts_with("subnet:"));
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
            self.set_count(Table::Members, None);
            self.queue_sticky();
            return;
        };
        if let Some(text) = &members.failure {
            // What the core did not answer is an error with a way to ask again, not the list it gave before.
            self.set_count(Table::Members, None);
            self.members.append(&self.failure_state(&words, text));
            self.queue_sticky();
            return;
        }
        if members.loading {
            self.set_count(Table::Members, None);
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
            self.set_count(Table::Members, Some(words.fmt("mesh.count", &["0"])));
            self.queue_sticky();
            return;
        }
        let total: usize = members.groups.iter().map(|group| group.rows.len()).sum();
        self.set_count(
            Table::Members,
            Some(words.fmt("mesh.count", &[&total.to_string()])),
        );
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
        self.mark_selected();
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
            Table::Members,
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
                Table::Members,
                words.get(column.title_id()).as_str(),
                column.sort(Table::Members),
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
        table: Table,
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
            Some(id) => self.sort_button(words, table, title, id, label, right),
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
        table: Table,
        title: &str,
        id: &'static str,
        label: gtk::Label,
        right: bool,
    ) -> gtk::Widget {
        let sorting = self.sorting_of(table);
        let current = sorting.is_some_and(|sorting| sorting.id == id);
        let descending = sorting.is_some_and(|sorting| sorting.descending);
        let mark = gtk::Image::from_icon_name(if descending {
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
        let state = match (current, descending) {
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
                page.sort_by(table, id);
            }
        });
        button.upcast()
    }

    /// How a table is sorted now; the subnets are not sorted until a name of a column is pressed.
    fn sorting_of(&self, table: Table) -> Option<Sorting> {
        match table {
            Table::Members => Some(self.sorting.get()),
            Table::Subnets => self.subnet_sorting.get(),
        }
    }

    /// The name of a column was pressed: sort by it, or turn the order round when the table already is. The sort
    /// menu follows. The table is drawn again once the signal has been handled: the button goes away with it.
    fn sort_by(self: &Rc<Self>, table: Table, id: &'static str) {
        if table == Table::Subnets {
            // The core does not sort the subnets: the page does, and draws them again.
            let before = self.subnet_sorting.get();
            self.subnet_sorting.set(Some(Sorting {
                id,
                descending: before.is_some_and(|before| before.id == id && !before.descending),
            }));
            let page = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.draw_subnets();
                }
            });
            return;
        }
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
            // The row opens the details; folding is the arrow's own button.
            let toggle = expandable.then(|| self.folder(Action::Toggle(key, member_open)));
            let row = member_row(
                words,
                member,
                expandable,
                member_open,
                !actions.is_empty(),
                columns,
                sizes,
                toggle,
            );
            self.remember(&row);
            add(
                &list,
                &mut actions,
                row,
                Some(Action::Select(member_key(&member.id))),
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

    /// Notes a row that can take the focus again after the table is drawn anew, and a member's row as the one
    /// that opens the member's details.
    fn remember(&self, row: &gtk::ListBoxRow) {
        let name = row.widget_name().to_string();
        if let Some(id) = name.strip_prefix("mesh-row-") {
            self.selectable
                .borrow_mut()
                .insert(member_key(id), row.clone());
        }
        if let Some(id) = name.strip_prefix("mesh-subnet-") {
            self.selectable
                .borrow_mut()
                .insert(subnet_key(id), row.clone());
        }
        if name.starts_with("mesh-group-")
            || name.starts_with("mesh-row-")
            || name.starts_with("mesh-subnet-")
        {
            self.rows.borrow_mut().insert(name, row.clone());
        }
    }

    /// What the button of an arrow does: the action, once the click has been handled. The table is drawn again
    /// then, not inside the click: the button goes away with it.
    fn folder(self: &Rc<Self>, action: Action) -> Rc<dyn Fn()> {
        let page: Weak<Inner> = Rc::downgrade(self);
        Rc::new(move || {
            let page = page.clone();
            let action = action.clone();
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.apply(&action);
                }
            });
        })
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
        // What is drawn again is the table of the subnets or the table of the members; the focus goes back to
        // the row that was pressed.
        let (focus, subnets) = match action {
            Action::Select(key) => {
                self.open_detail(key);
                return;
            }
            Action::Toggle(key, _) => match (key.strip_prefix("g:"), key.strip_prefix("s:")) {
                (Some(group), _) => (format!("mesh-group-{group}"), false),
                (_, Some(subnet)) => (format!("mesh-subnet-{subnet}"), true),
                _ => (
                    format!("mesh-row-{}", key.strip_prefix("r:").unwrap_or(key)),
                    false,
                ),
            },
            Action::More(id) => match id.strip_prefix("s:") {
                Some(subnet) => (format!("mesh-subnet-{subnet}"), true),
                None => (format!("mesh-row-{id}"), false),
            },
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
                Action::Select(_) => {}
            }
        }
        *self.focus_after.borrow_mut() = Some(focus);
        if subnets {
            self.draw_subnets();
        } else {
            self.draw_members();
        }
    }

    /// The menus of the columns, one for each table: for each column whether it is shown, which way it moves and
    /// how wide it is, then "Restore defaults". What is chosen takes effect at once and is kept. The button
    /// shows the menu of the table of the segment that is shown.
    fn build_columns_menu(self: &Rc<Self>, words: &Words) {
        let page = Rc::downgrade(self);
        let mut all = Vec::new();
        for table in Table::ALL {
            let prefix = format!("mesh-columns-{}", table.key());
            let group = gio::SimpleActionGroup::new();
            let menu = gio::Menu::new();
            for column in table.columns().iter().copied() {
                let id = column.id();
                let visible = gio::SimpleAction::new_stateful(
                    &format!("visible-{id}"),
                    None,
                    &true.to_variant(),
                );
                visible.connect_activate({
                    let page = page.clone();
                    move |action, _| {
                        let on = !action
                            .state()
                            .and_then(|state| state.get::<bool>())
                            .unwrap_or(true);
                        if let Some(page) = page.upgrade() {
                            page.change_columns(table, |columns| columns.set_visible(column, on));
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
                            page.change_columns(table, |columns| columns.set_width(column, width));
                        }
                    }
                });
                let earlier = gio::SimpleAction::new(&format!("earlier-{id}"), None);
                earlier.connect_activate({
                    let page = page.clone();
                    move |_, _| {
                        if let Some(page) = page.upgrade() {
                            page.change_columns(table, |columns| columns.shift(column, true));
                        }
                    }
                });
                let later = gio::SimpleAction::new(&format!("later-{id}"), None);
                later.connect_activate({
                    let page = page.clone();
                    move |_, _| {
                        if let Some(page) = page.upgrade() {
                            page.change_columns(table, |columns| columns.shift(column, false));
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
                    Some(format!("{prefix}.visible-{id}").as_str()),
                );
                submenu.append_section(None, &shown);
                if column.movable() {
                    let moves = gio::Menu::new();
                    moves.append(
                        Some(words.get("mesh.columns.earlier").as_str()),
                        Some(format!("{prefix}.earlier-{id}").as_str()),
                    );
                    moves.append(
                        Some(words.get("mesh.columns.later").as_str()),
                        Some(format!("{prefix}.later-{id}").as_str()),
                    );
                    submenu.append_section(None, &moves);
                }
                let widths = gio::Menu::new();
                for choice in Width::ALL {
                    let item =
                        gio::MenuItem::new(Some(words.get(choice.title_id()).as_str()), None);
                    item.set_action_and_target_value(
                        Some(format!("{prefix}.width-{id}").as_str()),
                        Some(&choice.id().to_variant()),
                    );
                    widths.append_item(&item);
                }
                submenu.append_section(None, &widths);
                menu.append_submenu(Some(words.get(column.title_id()).as_str()), &submenu);
                all.push(ColumnActions {
                    table,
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
                        page.change_columns(table, |columns| {
                            *columns = Columns::standard_for(table)
                        });
                    }
                }
            });
            group.add_action(&restore);
            let last = gio::Menu::new();
            last.append(
                Some(words.get("mesh.columns.restore").as_str()),
                Some(format!("{prefix}.restore").as_str()),
            );
            menu.append_section(None, &last);

            self.columns_button
                .insert_action_group(&prefix, Some(&group));
            self.columns_menus.borrow_mut().push((table, menu));
        }
        *self.column_actions.borrow_mut() = all;
        self.sync_column_actions();
        self.sync_bar();
    }

    /// The columns of a table as set.
    fn columns_of(&self, table: Table) -> &RefCell<Columns> {
        match table {
            Table::Members => &self.columns,
            Table::Subnets => &self.subnet_columns,
        }
    }

    /// Makes the menus of the columns show the columns as they are set.
    fn sync_column_actions(&self) {
        for actions in self.column_actions.borrow().iter() {
            let columns = self.columns_of(actions.table).borrow();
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

    /// Changes the columns of a table, keeps them and draws the table again.
    fn change_columns(self: &Rc<Self>, table: Table, change: impl FnOnce(&mut Columns)) {
        {
            let mut shown = self.columns_of(table).borrow_mut();
            let columns: &mut Columns = &mut shown;
            change(columns);
            mesh_table::save(columns);
        }
        self.sync_column_actions();
        match table {
            Table::Members => self.draw_members(),
            Table::Subnets => self.draw_subnets(),
        }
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
    fn update_sticky(self: &Rc<Self>) {
        self.update_sticky_group();
        self.update_sticky_head();
        self.sticky
            .set_visible(self.sticky_list.is_visible() || self.sticky_head.is_visible());
    }

    /// The heading of a group that has scrolled out of view, in the table of members.
    fn update_sticky_group(&self) {
        let wanted = {
            let Ok(drawn) = self.drawn_groups.try_borrow() else {
                return;
            };
            let mut wanted = None;
            for group in drawn.iter().filter(|_| self.view.get() == "members") {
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
            self.sticky_list.set_visible(false);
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
            self.sticky_list.set_visible(false);
            return;
        };
        let Some(title) = &group.title else {
            self.sticky_list.set_visible(false);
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
        self.sticky_list.set_visible(true);
    }

    /// The names of the columns of the subnets, which stay on top once they have scrolled out of view.
    fn update_sticky_head(self: &Rc<Self>) {
        let wanted = self.view.get() == "subnets"
            && self
                .subnet_head
                .borrow()
                .as_ref()
                .and_then(|head| head.compute_bounds(&self.scroller))
                .is_some_and(|bounds| bounds.y() < -1.0)
            && self
                .subnets
                .compute_bounds(&self.scroller)
                .is_some_and(|bounds| bounds.y() + bounds.height() > (2 * ROW_HEIGHT) as f32);
        if wanted == self.sticky_head_shown.get() {
            return;
        }
        self.sticky_head_shown.set(wanted);
        while let Some(row) = self.sticky_head.first_child() {
            self.sticky_head.remove(&row);
        }
        if wanted {
            let words = Words(self.language);
            let columns = self.subnet_columns.borrow().clone();
            let sizes = self.subnet_sizes.borrow().clone();
            let head = self.subnets_head(&words, &columns, &sizes);
            // The row of a list has its own padding: the names begin where the rows' content does.
            head.set_margin_start(ROW_MARGIN);
            head.set_margin_end(ROW_MARGIN);
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_focusable(false);
            row.set_height_request(ROW_HEIGHT);
            row.set_child(Some(&head));
            self.sticky_head.append(&row);
        }
        self.sticky_head.set_visible(wanted);
    }

    /// The button of a segment.
    fn segment(&self, page: &str) -> Option<&gtk::ToggleButton> {
        self.segments
            .iter()
            .find(|(name, _)| *name == page)
            .map(|(_, button)| button)
    }

    /// Follows the segment that is shown: what the bar over the table offers, the count, the menu of the columns
    /// and the heading that stays on top.
    fn connect_views(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        self.views.connect_visible_child_name_notify(move |views| {
            let Some(page) = page.upgrade() else {
                return;
            };
            let name = views.visible_child_name().unwrap_or_default();
            if let Some(id) = SEGMENTS
                .iter()
                .map(|(id, _)| *id)
                .find(|id| *id == name.as_str())
            {
                page.view.set(id);
            }
            page.sync_bar();
            page.sync_facts();
            page.sticky_for.set(Some(usize::MAX));
            page.queue_sticky();
        });
    }

    /// Shows in the bar what the segment that is shown has: the search for the members and the subnets, the
    /// grouping, the sort order and the filter for the members only.
    fn sync_bar(&self) {
        let view = self.view.get();
        let members = view == "members";
        let subnets = view == "subnets";
        self.bar.set_visible(members || subnets);
        self.group_menu.set_visible(members);
        self.sort_menu.set_visible(members);
        self.filter_menu.set_visible(members);
        self.filter_tag
            .set_visible(members && self.filter_menu.selected() != 0);
        let table = if members {
            Table::Members
        } else {
            Table::Subnets
        };
        let menu = self
            .columns_menus
            .borrow()
            .iter()
            .find(|(known, _)| *known == table)
            .map(|(_, menu)| menu.clone());
        if let Some(menu) = menu {
            self.columns_button.set_menu_model(Some(&menu));
        }
        self.sync_count();
    }

    /// What the count says for the table that is shown.
    fn sync_count(&self) {
        let place = usize::from(self.view.get() == "subnets");
        let counts = self.counts.borrow();
        match &counts[place] {
            Some(text) => {
                self.count.set_label(text);
                self.count.set_visible(true);
            }
            None => self.count.set_visible(false),
        }
    }

    fn set_count(&self, table: Table, text: Option<String>) {
        let place = match table {
            Table::Members => 0,
            Table::Subnets => 1,
        };
        self.counts.borrow_mut()[place] = text;
        self.sync_count();
    }

    /// The details at the side: the button closes them, and so does Esc (the pane is an inspector, N21).
    fn connect_detail(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        self.detail.close_button().connect_clicked({
            let page = page.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.close_detail();
                }
            }
        });
        // The pane can also be closed by the view itself (a click beside it when it stands over the table).
        self.split.connect_show_sidebar_notify({
            let page = page.clone();
            move |split| {
                if !split.shows_sidebar() {
                    if let Some(page) = page.upgrade() {
                        page.closed_detail();
                    }
                }
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                if let Some(page) = page.upgrade() {
                    if page.split.shows_sidebar() {
                        page.close_detail();
                        return glib::Propagation::Stop;
                    }
                }
            }
            glib::Propagation::Proceed
        });
        self.root.add_controller(keys);
    }

    /// What the answers say about this member or subnet, if they do.
    fn detail_of(&self, key: &str) -> Option<crate::mesh::DetailShown> {
        let state = self.state.borrow();
        state
            .shown
            .as_ref()?
            .details
            .iter()
            .find(|detail| detail.key == key)
            .cloned()
    }

    /// Opens the details of a member or a subnet at the side.
    fn open_detail(self: &Rc<Self>, key: &str) {
        let Some(detail) = self.detail_of(key) else {
            return;
        };
        self.detail.show(&detail);
        *self.selected.borrow_mut() = Some(key.to_owned());
        self.split.set_show_sidebar(true);
        self.mark_selected();
        // Over the table the pane takes the focus; beside it the focus stays on the row, and Tab goes on from it.
        if self.split.is_collapsed() {
            let button = self.detail.close_button().clone();
            glib::idle_add_local_once(move || {
                let _ = button.grab_focus();
            });
        }
    }

    fn close_detail(&self) {
        if self.split.shows_sidebar() {
            self.split.set_show_sidebar(false);
        } else {
            self.closed_detail();
        }
    }

    /// The pane is closed: the row it was about is not marked any more and has the focus back (K6).
    fn closed_detail(&self) {
        let key = self.selected.borrow_mut().take();
        self.detail.clear();
        self.mark_selected();
        if let Some(row) = key.and_then(|key| self.selectable.borrow().get(&key).cloned()) {
            glib::idle_add_local_once(move || {
                let _ = row.grab_focus();
            });
        }
    }

    /// The pane follows the answers: what is open is drawn again with what they say now, and closed when what it
    /// was about is gone.
    fn sync_detail(self: &Rc<Self>) {
        let Some(key) = self.selected.borrow().clone() else {
            return;
        };
        match self.detail_of(&key) {
            Some(detail) => self.detail.show(&detail),
            None => self.close_detail(),
        }
    }

    /// Opens what `--mesh-select` asked for, as soon as the answers have it.
    fn select_pending(self: &Rc<Self>) {
        let Some(wanted) = self.pending_select.borrow().clone() else {
            return;
        };
        let key = {
            let state = self.state.borrow();
            state.shown.as_ref().and_then(|shown| {
                shown
                    .details
                    .iter()
                    .find(|detail| detail.title == wanted || detail.key == wanted)
                    .map(|detail| detail.key.clone())
            })
        };
        if let Some(key) = key {
            self.pending_select.borrow_mut().take();
            self.open_detail(&key);
        }
    }

    /// Marks the row whose details are open.
    fn mark_selected(&self) {
        let selected = self.selected.borrow().clone();
        for (key, row) in self.selectable.borrow().iter() {
            let on = selected.as_deref() == Some(key.as_str());
            if on {
                row.add_css_class("mesh-selected");
            } else {
                row.remove_css_class("mesh-selected");
            }
            row.update_state(&[gtk::accessible::State::Selected(Some(on))]);
        }
    }

    /// Draws the table of subnets again.
    fn draw_subnets(self: &Rc<Self>) {
        clear(&self.subnets);
        self.rows
            .borrow_mut()
            .retain(|name, _| !name.starts_with("mesh-subnet-"));
        self.selectable
            .borrow_mut()
            .retain(|key, _| !key.starts_with("subnet:"));
        *self.subnet_head.borrow_mut() = None;
        while let Some(row) = self.sticky_head.first_child() {
            self.sticky_head.remove(&row);
        }
        self.sticky_head.set_visible(false);
        self.sticky_head_shown.set(false);
        let state = self.state.borrow();
        let words = Words(self.language);
        let Some(subnets) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.subnets.as_ref())
        else {
            self.set_count(Table::Subnets, None);
            self.queue_sticky();
            return;
        };
        if let Some(text) = &subnets.failure {
            self.subnets.append(&self.failure_state(&words, text));
            self.set_count(Table::Subnets, None);
            self.queue_sticky();
            return;
        }
        if subnets.loading {
            self.subnets
                .append(&skeleton_list(words.get("mesh.state.joining").as_str()));
            self.set_count(Table::Subnets, None);
            self.queue_sticky();
            return;
        }
        let note = |text: &str| {
            let label = quiet(text);
            label.set_widget_name("mesh-subnets-refused");
            label.set_wrap(true);
            label.set_ellipsize(gtk::pango::EllipsizeMode::None);
            label
        };
        if let Some(empty) = &subnets.empty {
            let label = gtk::Label::new(Some(empty));
            label.set_widget_name("mesh-empty");
            label.add_css_class("mesh-quiet");
            label.set_wrap(true);
            label.set_margin_top(24);
            label.set_margin_bottom(24);
            self.subnets.append(&label);
            if let Some(refused) = &subnets.refused {
                self.subnets.append(&note(refused));
            }
            self.set_count(
                Table::Subnets,
                Some(words.fmt("mesh.count.subnets", &["0"])),
            );
            self.queue_sticky();
            return;
        }
        self.set_count(
            Table::Subnets,
            Some(words.fmt("mesh.count.subnets", &[&subnets.rows.len().to_string()])),
        );
        let columns = self.subnet_columns.borrow().clone();
        let sizes = Sizes::new();
        *self.subnet_sizes.borrow_mut() = sizes.clone();
        let head = self.subnets_head(&words, &columns, &sizes);
        self.subnets.append(&head);
        *self.subnet_head.borrow_mut() = Some(head);

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_widget_name("mesh-subnet-list");
        list.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.view.subnets").as_str(),
        )]);
        let mut actions: Vec<Option<Action>> = Vec::new();
        let sorting = self.subnet_sorting.get();
        let rows = subnets.sorted(
            sorting.map(|sorting| sorting.id),
            sorting.is_some_and(|sorting| sorting.descending),
        );
        for subnet in rows {
            let key = format!("s:{}", subnet.id);
            let expandable = !subnet.children.is_empty();
            // What the search found is shown: the row is open when one of its children matched.
            let open = expandable
                && state
                    .open
                    .get(&key)
                    .copied()
                    .unwrap_or_else(|| subnet.children.iter().any(|child| child.matched));
            let toggle = expandable.then(|| self.folder(Action::Toggle(key, open)));
            let row = subnet_row(
                &words,
                subnet,
                expandable,
                open,
                !actions.is_empty(),
                &columns,
                &sizes,
                toggle,
            );
            self.remember(&row);
            row.set_activatable(true);
            list.append(&row);
            actions.push(Some(Action::Select(subnet_key(&subnet.id))));
            if !open {
                continue;
            }
            let everything = state.all.contains(&format!("s:{}", subnet.id));
            let count = if everything {
                subnet.children.len()
            } else {
                subnet.visible
            };
            for child in subnet.children.iter().take(count) {
                let row = child_row(child);
                row.set_activatable(false);
                list.append(&row);
                actions.push(None);
            }
            if !everything {
                if let Some(remaining) = &subnet.remaining {
                    let row = more_row(remaining);
                    row.set_activatable(true);
                    list.append(&row);
                    actions.push(Some(Action::More(format!("s:{}", subnet.id))));
                }
            }
        }
        self.connect(&list, actions);
        self.subnets.append(&list);
        if let Some(refused) = &subnets.refused {
            self.subnets.append(&note(refused));
        }
        drop(state);
        if let Some(name) = self.focus_after.borrow_mut().take() {
            if let Some(row) = self.rows.borrow().get(&name).cloned() {
                glib::idle_add_local_once(move || {
                    let _ = row.grab_focus();
                });
            }
        }
        self.mark_selected();
        self.queue_sticky();
    }

    /// The names of the columns of the subnets, in the widths of the rows below; the same as the members' head.
    fn subnets_head(self: &Rc<Self>, words: &Words, columns: &Columns, sizes: &Sizes) -> gtk::Box {
        let head = line();
        head.set_margin_start(ROW_MARGIN + ROW_PADDING);
        head.set_margin_end(ROW_MARGIN + ROW_PADDING);
        head.set_widget_name("mesh-subnet-columns");
        head.append(&spacer(ARROW));
        head.append(&spacer(DOT));
        let subnet = self.head_cell(
            words,
            Table::Subnets,
            words.get("mesh.column.subnet").as_str(),
            Some("subnet"),
            None,
            false,
        );
        subnet.set_hexpand(true);
        head.append(&subnet);
        for entry in columns.shown() {
            let column = entry.column;
            let name = self.head_cell(
                words,
                Table::Subnets,
                words.get(column.title_id()).as_str(),
                column.sort(Table::Subnets),
                Some(sizes.of(column)),
                column.right(),
            );
            head.append(&name);
        }
        head
    }

    /// What a segment says when the core did not answer its question: the sentence and the way to ask again (F5).
    fn failure_state(&self, words: &Words, text: &str) -> gtk::Box {
        let label = gtk::Label::new(Some(text));
        label.set_widget_name("mesh-error");
        label.add_css_class("mesh-quiet");
        label.set_wrap(true);
        label.set_halign(gtk::Align::Center);
        let retry = gtk::Button::with_label(words.get("mesh.retry").as_str());
        retry.set_widget_name("mesh-retry");
        retry.add_css_class("suggested-action");
        retry.set_halign(gtk::Align::Center);
        retry.connect_clicked({
            let asked = Rc::clone(&self.asked);
            move |_| asked(Asked::Retry)
        });
        let state = gtk::Box::new(gtk::Orientation::Vertical, 12);
        state.set_margin_top(24);
        state.set_margin_bottom(24);
        state.append(&label);
        state.append(&retry);
        state
    }

    /// The name of a column of one of the two tables of paths was pressed: sort by it, or turn the order round when
    /// the table already is. The segment is drawn again once the signal has been handled: the button goes away with
    /// it, and the focus goes back to the button of the same column.
    fn sort_paths(self: &Rc<Self>, table: PathTable, id: &'static str) {
        let cell = match table {
            PathTable::Links => &self.link_sorting,
            PathTable::Custom => &self.custom_sorting,
        };
        let descending = cell
            .get()
            .is_some_and(|(by, descending)| by == id && !descending);
        cell.set(Some((id, descending)));
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            page.draw_paths();
            if let Some(button) = find_named(
                &page.paths,
                &format!("mesh-paths-head-{}-{id}", table.key()),
            ) {
                let _ = button.grab_focus();
            }
        });
    }

    /// Draws the paths segment again.
    fn draw_paths(self: &Rc<Self>) {
        clear(&self.paths);
        let state = self.state.borrow();
        let words = Words(self.language);
        let Some(paths) = state.shown.as_ref().and_then(|shown| shown.paths.as_ref()) else {
            return;
        };
        if let Some(text) = &paths.failure {
            self.paths.append(&self.failure_state(&words, text));
        } else if paths.loading {
            self.paths
                .append(&skeleton_list(words.get("mesh.state.joining").as_str()));
        } else {
            let page: Weak<Inner> = Rc::downgrade(self);
            let sorting = mesh_paths_page::Sorting {
                links: self.link_sorting.get(),
                custom: self.custom_sorting.get(),
                press: Rc::new(move |table: PathTable, id: &'static str| {
                    if let Some(page) = page.upgrade() {
                        page.sort_paths(table, id);
                    }
                }),
            };
            let editing = self.editing();
            self.paths
                .append(&mesh_paths_page::build(&words, paths, &sorting, &editing));
        }
    }
}

impl Inner {
    /// What the forms work from, as of the last drawing.
    fn forms(&self) -> Option<Forms> {
        self.state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.forms.clone())
    }

    /// Says why a change was refused, under the header, or says nothing.
    fn say(&self, text: Option<&str>) {
        self.change_error.set_label(text.unwrap_or_default());
        self.change_error.set_visible(text.is_some());
    }

    /// Says the refusal with this code.
    fn say_refusal(&self, code: &str) {
        let words = Words(self.language);
        self.say(Some(mesh::failure(&words, Some(code)).as_str()));
    }

    /// What the forms call to send a change.
    fn submit(self: &Rc<Self>) -> Submit {
        let page = Rc::downgrade(self);
        Rc::new(move |change: Change, done: Done| match page.upgrade() {
            Some(page) => page.send_change(change, done),
            None => done(None),
        })
    }

    /// Works out the command of a change and sends it; `done` is told the code of why it was refused, or nothing.
    fn send_change(&self, change: Change, done: Done) {
        let forms = self.forms().unwrap_or_default();
        match change.request(&forms) {
            Ok(request) => (self.send)(request, Box::new(move |outcome| done(outcome.code))),
            Err(code) => done(Some(code.to_owned())),
        }
    }

    /// Shows a form over the page, one at a time.
    fn present(self: &Rc<Self>, dialog: &impl IsA<adw::Dialog>) {
        if self.dialog_open.replace(true) {
            return;
        }
        let page = Rc::downgrade(self);
        dialog.connect_closed(move |_| {
            if let Some(page) = page.upgrade() {
                page.dialog_open.set(false);
            }
        });
        let resting = self.dialog_resting.replace(false);
        if resting {
            mesh_dialogs::rest_focus(dialog.upcast_ref());
        }
        dialog.present(Some(&self.root));
        if resting {
            mesh_dialogs::rest_focus(dialog.upcast_ref());
        }
    }

    fn open_settings(self: &Rc<Self>) {
        let Some(settings) = self.forms().and_then(|forms| forms.settings) else {
            return;
        };
        self.say(None);
        let dialog = mesh_dialogs::settings(self.language, &settings, self.submit());
        self.present(&dialog);
    }

    fn open_region(self: &Rc<Self>) {
        let Some(forms) = self.forms() else {
            return;
        };
        if forms.targets.is_empty() {
            return;
        }
        let preselected = self
            .state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.own.as_ref())
            .and_then(|own| own.region.as_ref())
            .and_then(|region| region.preselected.clone());
        self.say(None);
        let dialog = mesh_dialogs::region(
            self.language,
            &forms.targets,
            preselected.as_deref(),
            self.submit(),
        );
        self.present(&dialog);
    }

    /// The names of the networks that are saved are asked for first, so that the form can say a name is taken.
    fn open_add(self: &Rc<Self>) {
        self.say(None);
        let page = Rc::downgrade(self);
        (self.send)(
            networks_request(),
            Box::new(move |outcome| {
                if let Some(page) = page.upgrade() {
                    let taken = saved_names(&outcome.answer);
                    let dialog = mesh_dialogs::add(page.language, taken, page.submit());
                    page.present(&dialog);
                }
            }),
        );
    }

    fn open_path(self: &Rc<Self>, id: Option<&str>) {
        let Some(forms) = self.forms().filter(Forms::custom_paths_supported) else {
            return;
        };
        let slot = id.and_then(|id| forms.paths.iter().find(|slot| slot.id == id).cloned());
        if id.is_some() && slot.is_none() {
            return;
        }
        self.say(None);
        let dialog = mesh_dialogs::path(self.language, &forms, slot.as_ref(), self.submit());
        self.present(&dialog);
    }

    fn open_remove(self: &Rc<Self>) {
        let Some(name) = self.forms().map(|forms| forms.network_name) else {
            return;
        };
        self.say(None);
        let page = Rc::downgrade(self);
        let removed_name = name.clone();
        let removed: Rc<dyn Fn(Option<String>)> = Rc::new(move |code| {
            let Some(page) = page.upgrade() else {
                return;
            };
            match code {
                None => {
                    let words = Words(page.language);
                    let text = words.fmt("mesh.network.removed", &[removed_name.as_str()]);
                    page.show_banner(&text, None);
                }
                // The question has closed by now, so the refusal is said on the page.
                Some(code) => page.say_refusal(&code),
            }
        });
        let alert = mesh_dialogs::remove(self.language, &name, self.submit(), removed);
        self.present(&alert);
    }

    /// Takes a custom path out at once; the banner that says so has the button that puts it back.
    fn remove_path(self: &Rc<Self>, id: &str) {
        let Some(forms) = self.forms() else {
            return;
        };
        let Some(slot) = forms.paths.iter().find(|slot| slot.id == id).cloned() else {
            return;
        };
        let target = self
            .state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.paths.as_ref())
            .and_then(|paths| paths.custom.iter().find(|path| path.id == id))
            .map(|path| path.target.clone())
            .unwrap_or_else(|| slot.draft.target.clone());
        self.say(None);
        let page = Rc::downgrade(self);
        self.send_change(
            Change::Paths {
                remove: Some(id.to_owned()),
                add: None,
            },
            Box::new(move |code| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                if let Some(code) = code {
                    page.say_refusal(&code);
                    return;
                }
                let words = Words(page.language);
                let undo: Rc<dyn Fn()> = {
                    let page = Rc::downgrade(&page);
                    let draft = slot.draft.clone();
                    Rc::new(move || {
                        if let Some(page) = page.upgrade() {
                            page.restore_path(draft.clone());
                        }
                    })
                };
                page.show_banner(
                    &words.fmt("mesh.path.removed", &[target.as_str()]),
                    Some((words.get("mesh.path.undo"), undo)),
                );
            }),
        );
    }

    /// Puts back the path that was taken out.
    fn restore_path(self: &Rc<Self>, draft: PathDraft) {
        self.hide_banner();
        self.say(None);
        let page = Rc::downgrade(self);
        self.send_change(
            Change::Paths {
                remove: None,
                add: Some(draft),
            },
            Box::new(move |code| {
                if let (Some(code), Some(page)) = (code, page.upgrade()) {
                    page.say_refusal(&code);
                }
            }),
        );
    }

    /// Says what was done, for a few seconds, with the button that undoes it where there is one.
    fn show_banner(self: &Rc<Self>, text: &str, action: Option<(String, Rc<dyn Fn()>)>) {
        let generation = self.banner_generation.get().wrapping_add(1);
        self.banner_generation.set(generation);
        self.banner.set_title(text);
        match action {
            Some((label, press)) => {
                self.banner.set_button_label(Some(label.as_str()));
                *self.banner_action.borrow_mut() = Some(press);
            }
            None => {
                self.banner.set_button_label(None);
                *self.banner_action.borrow_mut() = None;
            }
        }
        self.banner.set_revealed(true);
        let page = Rc::downgrade(self);
        glib::timeout_add_local_once(BANNER_FOR, move || {
            if let Some(page) = page.upgrade() {
                if page.banner_generation.get() == generation {
                    page.banner.set_revealed(false);
                }
            }
        });
    }

    fn hide_banner(&self) {
        self.banner_generation
            .set(self.banner_generation.get().wrapping_add(1));
        self.banner.set_revealed(false);
    }

    /// The menu of the network, and the button that adds one where there is none.
    fn connect_network_menu(self: &Rc<Self>) {
        let words = Words(self.language);
        let page = Rc::downgrade(self);
        let item = |label: String, destructive: bool, separated: bool, press: fn(&Rc<Inner>)| {
            let page = page.clone();
            MenuItem {
                label,
                destructive,
                separated,
                press: Rc::new(move || {
                    if let Some(page) = page.upgrade() {
                        press(&page);
                    }
                }),
            }
        };
        fill_menu(
            &self.more,
            vec![
                item(
                    words.get("mesh.action.network_settings"),
                    false,
                    false,
                    Inner::open_settings,
                ),
                item(words.get("mesh.network.add"), false, false, Inner::open_add),
                item(
                    words.get("mesh.network.remove"),
                    true,
                    true,
                    Inner::open_remove,
                ),
            ],
        );
        self.add_button.connect_clicked({
            let page = page.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.open_add();
                }
            }
        });
    }

    /// While the segment of this device shows, the domain, the address and the region are its identity and its
    /// region, so the header does not say them twice.
    fn sync_facts(&self) {
        let own = self.view.get() == "own";
        for fact in [&self.domain, &self.address, &self.region] {
            fact.row.set_visible(!own && !fact.value.label().is_empty());
        }
    }

    /// What the custom paths ask of the page.
    fn editing(self: &Rc<Self>) -> mesh_paths_page::Editing {
        let page = Rc::downgrade(self);
        mesh_paths_page::Editing {
            all: self.custom_all.get(),
            toggle_all: {
                let page = page.clone();
                Rc::new(move || {
                    if let Some(page) = page.upgrade() {
                        page.toggle_custom_all();
                    }
                })
            },
            add: {
                let page = page.clone();
                Rc::new(move || {
                    if let Some(page) = page.upgrade() {
                        page.open_path(None);
                    }
                })
            },
            edit: {
                let page = page.clone();
                Rc::new(move |id: &str| {
                    if let Some(page) = page.upgrade() {
                        page.open_path(Some(id));
                    }
                })
            },
            remove: {
                let page = page.clone();
                Rc::new(move |id: &str| {
                    if let Some(page) = page.upgrade() {
                        page.remove_path(id);
                    }
                })
            },
        }
    }

    /// Shows all the custom paths, or folds them again. The segment is drawn again once the signal has been handled
    /// (the button goes away with it), and the focus goes back to the button.
    fn toggle_custom_all(self: &Rc<Self>) {
        self.custom_all.set(!self.custom_all.get());
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            page.draw_paths();
            if let Some(button) = find_named(&page.paths, "mesh-paths-custom-all") {
                let _ = button.grab_focus();
            }
        });
    }

    /// What the segment of this device asks of the page.
    fn act(self: &Rc<Self>) -> Act {
        let page = Rc::downgrade(self);
        Rc::new(move |what, widget| {
            if let Some(page) = page.upgrade() {
                page.do_own(what, widget);
            }
        })
    }

    /// The name of the control of the segment that has the focus, when there is one.
    fn focused_own(&self) -> Option<String> {
        let root = self.own.root()?;
        let focus = gtk::prelude::RootExt::focus(&root)?;
        let name = focus.widget_name().to_string();
        (focus.is_ancestor(&self.own) && name.starts_with("mesh-")).then_some(name)
    }

    /// Draws the segment of this device again when what it says has changed. The control that had the focus has it
    /// again.
    fn draw_own(self: &Rc<Self>) {
        let own = match self.state.borrow().shown.as_ref() {
            Some(shown) => shown.own.clone(),
            None => return,
        };
        if self.own_drawn.borrow().as_ref() == Some(&own) {
            return;
        }
        let focused = self
            .own_focus
            .borrow_mut()
            .take()
            .or_else(|| self.focused_own());
        clear(&self.own);
        let words = Words(self.language);
        match &own {
            Some(own) => self
                .own
                .append(&mesh_own_page::build(&words, own, &self.act())),
            None => {
                let none = quiet(words.get("mesh.own.none").as_str());
                none.set_widget_name("mesh-own-none");
                none.set_wrap(true);
                none.set_ellipsize(gtk::pango::EllipsizeMode::None);
                none.set_margin_top(24);
                none.set_margin_bottom(24);
                self.own.append(&none);
            }
        }
        *self.own_drawn.borrow_mut() = Some(own);
        if let Some(name) = focused {
            let page = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    if let Some(widget) = find_named(&page.own, &name) {
                        let _ = widget.grab_focus();
                    }
                }
            });
        }
    }

    /// A control of the segment of this device asked for something. A form is opened; anything else is sent, and the
    /// control waits for the answer. A refusal puts the segment back as the core says it is (a switch goes back).
    fn do_own(self: &Rc<Self>, what: Do, widget: gtk::Widget) {
        let change = match what {
            Do::RequestRegion => {
                self.open_region();
                return;
            }
            Do::WithdrawRegion => Change::WithdrawRegion,
            Do::Relay(on) => Change::Relay(on),
            Do::HostMode(on) => Change::HostMode(on),
            Do::Advertise(cidr) => Change::Advertise(cidr),
            Do::Withdraw(cidr) => Change::Withdraw(cidr),
        };
        let role = match &change {
            Change::Relay(on) => Some((true, *on)),
            Change::HostMode(on) => Some((false, *on)),
            _ => None,
        };
        self.say(None);
        let name = widget.widget_name().to_string();
        if name.starts_with("mesh-") {
            *self.own_focus.borrow_mut() = Some(name);
        }
        widget.set_sensitive(false);
        let page = Rc::downgrade(self);
        self.send_change(
            change,
            Box::new(move |code| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                widget.set_sensitive(true);
                match code {
                    None => {
                        if let Some((relay, on)) = role {
                            page.keep_role(relay, on);
                        }
                        page.own_focus.borrow_mut().take();
                        if widget.is_mapped() {
                            let _ = widget.grab_focus();
                        }
                    }
                    Some(code) => {
                        page.say_refusal(&code);
                        let again = Rc::clone(&page);
                        mesh_own_page::later(move || {
                            *again.own_drawn.borrow_mut() = None;
                            again.draw_own();
                        });
                    }
                }
            }),
        );
    }

    /// A role the core took is what the segment now shows, so that the next round of answers does not draw it again.
    fn keep_role(&self, relay: bool, on: bool) {
        if let Some(Some(own)) = self.own_drawn.borrow_mut().as_mut() {
            if let Some(roles) = own.roles.as_mut() {
                if relay {
                    roles.relay = Some(on);
                } else {
                    roles.host_mode = Some(on);
                }
            }
        }
    }

    /// Opens the form `--mesh-dialog` asked for, once the page has what it needs.
    fn open_requested(self: &Rc<Self>) {
        let Some(wanted) = self.dialog_wanted.get() else {
            return;
        };
        let Some(forms) = self.forms() else {
            return;
        };
        let ready = match wanted {
            "settings" => forms.settings.is_some(),
            "region" => !forms.targets.is_empty(),
            "path-edit" => !forms.paths.is_empty(),
            _ => true,
        };
        if !ready || self.dialog_open.get() {
            return;
        }
        self.dialog_wanted.set(None);
        self.dialog_resting.set(true);
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            match wanted {
                "settings" => page.open_settings(),
                "add" => page.open_add(),
                "region" => page.open_region(),
                "remove" => page.open_remove(),
                _ => {
                    let first = page
                        .forms()
                        .and_then(|forms| forms.paths.first().map(|slot| slot.id.clone()));
                    page.open_path(first.as_deref());
                }
            }
        });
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
    // The dot says the state; the word is in the colour of the text.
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
#[allow(clippy::too_many_arguments)]
fn member_row(
    words: &Words,
    member: &RowShown,
    expandable: bool,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
    toggle: Option<Rc<dyn Fn()>>,
) -> gtk::ListBoxRow {
    let row = line();
    match toggle {
        Some(press) if expandable => row.append(&toggle_button(words, &member.name, open, press)),
        _ => row.append(&spacer(ARROW)),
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
            // The columns of the subnets are not the members'.
            Column::Type | Column::Advertiser | Column::Region => {}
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

/// One subnet: the arrow when it unfolds, the dot of its state, its address (with the name the panel gave it and
/// what is wrong with it) and its columns: the type as a tag, the advertiser, the region and the latency.
#[allow(clippy::too_many_arguments)]
fn subnet_row(
    words: &Words,
    subnet: &SubnetShown,
    expandable: bool,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
    toggle: Option<Rc<dyn Fn()>>,
) -> gtk::ListBoxRow {
    let row = line();
    match toggle {
        Some(press) if expandable => {
            row.append(&toggle_button(words, &subnet.display, open, press))
        }
        _ => row.append(&spacer(ARROW)),
    }
    row.append(&dot(subnet.state));
    // An address is something to compare and copy: the monospace face, in the weight of every text (N11). A subnet
    // the panel named is written as that name, and the address follows it as secondary text.
    let first = subnet.label.as_deref().unwrap_or(subnet.display.as_str());
    let name = gtk::Label::new(Some(first));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    if subnet.label.is_none() {
        name.add_css_class("monospace");
        name.add_css_class("numeric");
    }
    name.set_tooltip_text(Some(subnet.display.as_str()));
    let label = quiet(if subnet.label.is_some() {
        subnet.display.as_str()
    } else {
        ""
    });
    label.add_css_class("monospace");
    label.add_css_class("numeric");
    label.set_visible(subnet.label.is_some());
    let mark_text = subnet.marks.join(" · ");
    let marks = gtk::Label::new(Some(mark_text.as_str()));
    marks.set_xalign(0.0);
    marks.set_ellipsize(gtk::pango::EllipsizeMode::End);
    paint(&marks, Tone::Warning);
    marks.set_visible(!mark_text.is_empty());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&name);
    who.append(&label);
    who.append(&marks);
    row.append(&who);
    let mut also = vec![label, marks];
    for entry in columns.shown() {
        let chars = entry.column.chars(entry.width);
        match entry.column {
            Column::Type => {
                // The type is a tag; a subnet of a LAN has none and says so with the quiet dash.
                match &subnet.kind {
                    Some(kind) => {
                        let width = cell("", chars, false, false);
                        let (tag, _) = role_tag(kind);
                        tag.set_halign(gtk::Align::Start);
                        let both = gtk::Overlay::new();
                        both.set_child(Some(&width));
                        both.add_overlay(&tag);
                        both.set_measure_overlay(&tag, true);
                        sizes.of(entry.column).add_widget(&both);
                        row.append(&both);
                    }
                    None => {
                        let none = data_cell(crate::mesh::UNKNOWN, chars, false, false);
                        sizes.of(entry.column).add_widget(&none);
                        row.append(&none);
                        also.push(none);
                    }
                }
            }
            Column::Advertiser => {
                let advertiser = data_cell(&subnet.advertiser, chars, false, false);
                sizes.of(entry.column).add_widget(&advertiser);
                row.append(&advertiser);
                also.push(advertiser);
            }
            Column::Region => {
                let region = data_cell(&subnet.region, chars, false, false);
                sizes.of(entry.column).add_widget(&region);
                row.append(&region);
                also.push(region);
            }
            Column::Latency => {
                let (latency, number) = latency_cell(
                    sizes.of(entry.column),
                    &subnet.latency,
                    subnet.latency_tone,
                    chars,
                );
                row.append(&latency);
                also.push(number);
            }
            // The columns of the members are not the subnets'.
            Column::Address | Column::Connection | Column::Transport => {}
        }
    }
    let also: Vec<&gtk::Label> = also.iter().collect();
    let frame = frame_with(&row, &name, &also, separated, ROW_HEIGHT);
    frame.set_widget_name(&format!("mesh-subnet-{}", subnet.id));
    let mut description = vec![
        subnet.advertiser.clone(),
        subnet.region.clone(),
        subnet.latency.clone(),
    ];
    if let Some(kind) = &subnet.kind {
        description.insert(0, kind.clone());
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
        gtk::accessible::Property::Label(subnet.display.as_str()),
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
        "device" | "member" => "network-server-symbolic",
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

/// The first widget of this name under `root`, if there is one.
fn find_named(root: &impl IsA<gtk::Widget>, name: &str) -> Option<gtk::Widget> {
    let mut child = root.first_child();
    while let Some(widget) = child {
        if widget.widget_name() == name {
            return Some(widget);
        }
        if let Some(found) = find_named(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}
