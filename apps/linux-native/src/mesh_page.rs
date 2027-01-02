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
    self, filter_label, member_key, subnet_key, GroupShown, HeaderShown, NoticeAction, NoticeShown,
    PageKind, Query, RowShown, Shown, SubnetShown, SummaryShown, Tag, Tone, Words,
};
use crate::mesh_detail::DetailPane;
use crate::mesh_dialogs::{self, Done, Submit};
use crate::mesh_own::{
    grants_with, waypoint_setting, Change, Forms, GrantShown, Outcome, OwnShown, PathDraft,
    Request, WaypointShown,
};
use crate::mesh_own_page::{self, Act, Do, TOOL};
use crate::mesh_paths_page::{self, PathTable, Sort};
use crate::mesh_table::{self, Column, Layout as Columns, Table, Width};
use crate::optical::OpticalBox;
use crate::Language;

mod cells;
mod inner_columns;
mod inner_forms;
mod inner_head;
mod inner_tables;
mod managed;
mod network;
mod rows;
mod scan;

pub(crate) use self::cells::*;

use self::rows::*;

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
    more: network::NetworkMenu,
    add_button: gtk::Button,
    /// 受管接入: whether its entry is there, and the button where there is no network.
    managed: managed::Entry,
    managed_button: gtk::Button,
    /// All the custom paths are shown, not the first few.
    custom_all: Cell<bool>,
    /// All the grants of the waypoint setting are shown, not the first few.
    grants_all: Cell<bool>,
    /// The part of the segment of this device that a screenshot scrolls to (`--mesh-scroll`), until the page has it.
    scroll_wanted: RefCell<Option<String>>,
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

/// One entry of the menu of a row: its words, whether it is destructive, whether a line stands over it, and what
/// it does.
pub(crate) struct MenuItem {
    pub label: String,
    pub destructive: bool,
    pub separated: bool,
    pub press: Rc<dyn Fn()>,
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
        // The menu of the network (its settings, editing and adding one, removing this one) is at the end of the name's row.
        let more = network::NetworkMenu::new(words);
        more.button.set_visible(false);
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
            Some(more.button.upcast_ref()),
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
        network.append(&more.progress);
        network.append(&refusal);
        network.append(&change_error);
        network.append(&segments);
        network.append(&body);

        let message = adw::StatusPage::new();
        message.set_widget_name("mesh-message");
        message.set_icon_name(Some("network-workgroup-symbolic"));
        let managed_button = gtk::Button::with_label(words.get("mesh.managed.title").as_str());
        managed_button.set_widget_name("mesh-managed");
        managed_button.add_css_class("pill");
        managed_button.set_halign(gtk::Align::Center);
        managed_button.set_visible(false);
        let empty_actions = gtk::Box::new(gtk::Orientation::Vertical, 8);
        empty_actions.append(&add_button);
        empty_actions.append(&managed_button);
        message.set_child(Some(&empty_actions));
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
            managed: Default::default(),
            managed_button,
            custom_all: Cell::new(false),
            grants_all: Cell::new(false),
            scroll_wanted: RefCell::new(None),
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
        inner.connect_managed();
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

    /// Unfolds the monitor group before the first drawing. For the screenshots (`--mesh-variant monitors-open`).
    pub fn open_monitors_on_show(&self) {
        self.inner
            .state
            .borrow_mut()
            .open
            .insert(format!("g:{}", crate::mesh::MONITORS_KEY), true);
    }

    /// Opens the form with this name (`settings`, `add`, `edit`, `region`, `path-edit`, `remove`, `managed`) as soon as the page has
    /// what it needs. For the screenshots (`--mesh-dialog`).
    pub fn open_dialog_on_show(&self, name: &'static str) {
        self.inner.dialog_wanted.set(Some(name));
    }

    /// Scrolls the segment of this device to its part with this widget name once the page has drawn it. For the
    /// screenshots (`--mesh-scroll`), so that a long page is shown at the standard height.
    pub fn scroll_on_show(&self, name: &str) {
        *self.inner.scroll_wanted.borrow_mut() = Some(name.to_owned());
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
        inner.managed_button.set_visible(
            inner.managed.shown.get() && shown.kind == PageKind::NoNetwork && shown.demo.is_none(),
        );
        if matches!(shown.kind, PageKind::Network | PageKind::NoNetwork) {
            inner.look_for_managed(shown.demo.is_some());
        }
        inner
            .add_button
            .set_visible(shown.kind == PageKind::NoNetwork && shown.demo.is_none());

        let editable = |page: &Shown| page.forms.as_ref().is_some_and(Forms::can_edit);
        let was_editable = inner.state.borrow().shown.as_ref().is_some_and(editable);
        if editable(shown) != was_editable {
            inner.network_menu(editable(shown));
        }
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
        inner.scroll_pending();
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
