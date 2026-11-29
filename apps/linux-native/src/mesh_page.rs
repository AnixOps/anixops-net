//! The mesh page's widgets: the header (network name, status, encryption, the switch that joins), the notices,
//! the four segments (members, subnets, paths, this device; only the members are built in this step) and the
//! list of members grouped by region or role. What they say is decided in [`crate::mesh`]; this only draws it.
//!
//! The members are a few dozen rows at most (other regions are one summary line each), so the list is plain
//! boxed lists of rows that are drawn again when what they show changes, not a `GtkListView`. Which groups and rows
//! are unfolded is the page's own: the shared layer says what is open by default (the local region, a row the
//! search found something in), and what the user unfolded or folded wins over it. Every row has a fixed height
//! and its columns have fixed widths, so the columns line up from one row to the next.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::glib;

use crate::mesh::{
    filter_label, GroupShown, HeaderShown, NoticeShown, PageKind, Query, RowShown, Shown,
    SummaryShown, Tag, Tone, Words,
};
use crate::optical::OpticalBox;
use crate::Language;

/// The widest the page's column gets, in logical pixels.
const COLUMN: i32 = 960;
/// The height of a member row and of a group's heading, in logical pixels.
const ROW_HEIGHT: i32 = 40;
/// The height of a row that belongs to a member (a virtual machine, a subnet, a summary range).
const CHILD_HEIGHT: i32 = 36;
/// The width of the arrow that unfolds a row, and of the dot of its state.
const ARROW: i32 = 16;
const DOT: i32 = 10;
/// The widths of the columns after the name, in characters.
const ADDRESS_CHARS: i32 = 18;
const CONNECTION_CHARS: i32 = 16;
const TRANSPORT_CHARS: i32 = 5;
const LATENCY_CHARS: i32 = 8;

/// The names of what the page area shows.
const MESSAGE: &str = "message";
const NETWORK: &str = "network";

/// The names of the segments' pages, in the order of the buttons.
const SEGMENTS: [(&str, &str); 4] = [
    ("members", "mesh.view.members"),
    ("subnets", "mesh.view.subnets"),
    ("paths", "mesh.view.paths"),
    ("own", "mesh.view.own"),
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

/// What the page remembers between two drawings.
#[derive(Default)]
struct Drawn {
    shown: Option<Shown>,
    /// What the user unfolded or folded, by key (`g:<group>` or `r:<member>`); it wins over what the list says.
    open: HashMap<String, bool>,
    /// The members whose children are all shown, not only the first few.
    all: HashSet<String>,
    notices: Vec<NoticeShown>,
}

struct Inner {
    language: Language,
    root: gtk::ScrolledWindow,
    demo: gtk::Label,
    stack: gtk::Stack,
    message: adw::StatusPage,
    name: gtk::Label,
    status_dot: gtk::Image,
    status: gtk::Label,
    security: gtk::Label,
    domain: gtk::Label,
    address: gtk::Label,
    region: gtk::Label,
    join: gtk::Switch,
    refusal: gtk::Label,
    notices: gtk::Box,
    views: gtk::Stack,
    members: gtk::Box,
    /// Set while the page itself changes a control, so that this is not taken for the user's doing.
    syncing: Rc<Cell<bool>>,
    state: RefCell<Drawn>,
}

pub struct MeshPage {
    inner: Rc<Inner>,
}

/// Colours a widget for a status; the other tones leave it as it is.
fn paint(widget: &impl IsA<gtk::Widget>, tone: Tone) {
    for class in ["success", "warning", "error", "accent", "dim-label"] {
        widget.remove_css_class(class);
    }
    match tone {
        Tone::Good => widget.add_css_class("success"),
        Tone::Warning => widget.add_css_class("warning"),
        Tone::Danger => widget.add_css_class("error"),
        Tone::Info => widget.add_css_class("accent"),
        Tone::Neutral | Tone::Accent => {}
    }
}

/// A line of small, quiet text.
fn caption(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.add_css_class("caption");
    label.add_css_class("dim-label");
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

/// A latency cell: the tone colours the number; a value that is missing is the quiet "—" of every other column.
fn latency_cell(text: &str, tone: Tone) -> gtk::Label {
    let label = cell(text, LATENCY_CHARS, true, true);
    if text == crate::mesh::UNKNOWN {
        label.add_css_class("dim-label");
    } else {
        paint(&label, tone);
    }
    label
}

/// A status dot. The row's text says the state; the dot adds nothing for a screen reader.
fn dot(tone: Tone) -> gtk::Image {
    let image = gtk::Image::from_icon_name("media-record-symbolic");
    image.set_pixel_size(DOT);
    image.set_valign(gtk::Align::Center);
    image.set_accessible_role(gtk::AccessibleRole::Presentation);
    if tone == Tone::Neutral || tone == Tone::Accent {
        image.add_css_class("dim-label");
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
    content.set_margin_start(12);
    content.set_margin_end(12);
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

impl MeshPage {
    /// Builds the page. `asked` is called with what the user asks for.
    pub fn new(language: Language, asked: impl Fn(Asked) + 'static) -> Self {
        let words = Words(language);
        let asked: Rc<dyn Fn(Asked)> = Rc::new(asked);
        let syncing = Rc::new(Cell::new(false));

        // The header: the network's name and state on the left, the switch that joins on the right.
        let name = gtk::Label::new(None);
        name.set_widget_name("mesh-network");
        name.set_xalign(0.0);
        name.set_wrap(true);
        name.set_selectable(true);
        name.add_css_class("title-2");
        let status_dot = dot(Tone::Neutral);
        let status = gtk::Label::new(None);
        status.set_widget_name("mesh-status");
        status.set_xalign(0.0);
        status.set_wrap(true);
        let status_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        status_line.append(&status_dot);
        status_line.append(&status);
        let security = gtk::Label::new(None);
        security.set_widget_name("mesh-security");
        security.set_xalign(0.0);
        security.add_css_class("caption");
        let domain = caption("");
        domain.set_widget_name("mesh-domain");
        domain.set_selectable(true);
        let address = caption("");
        address.set_widget_name("mesh-address");
        address.set_selectable(true);
        let region = caption("");
        region.set_widget_name("mesh-region");
        let facts = gtk::Box::new(gtk::Orientation::Vertical, 2);
        facts.append(&security);
        facts.append(&domain);
        facts.append(&address);
        facts.append(&region);
        let identity = gtk::Box::new(gtk::Orientation::Vertical, 4);
        identity.set_hexpand(true);
        identity.append(&name);
        identity.append(&status_line);
        identity.append(&facts);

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
        let join_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        join_line.set_valign(gtk::Align::Start);
        join_line.append(&join_caption);
        join_line.append(&join);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        header.append(&identity);
        header.append(&join_line);

        let refusal = gtk::Label::new(None);
        refusal.set_widget_name("mesh-refusal");
        refusal.set_xalign(0.0);
        refusal.set_wrap(true);
        refusal.set_selectable(true);
        refusal.add_css_class("error");
        refusal.set_visible(false);
        let notices = gtk::Box::new(gtk::Orientation::Vertical, 8);
        notices.set_widget_name("mesh-notices");

        // The four segments. Only the members are built in this step; the others say so.
        let views = gtk::Stack::new();
        views.set_vexpand(true);
        let segments = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        segments.set_widget_name("mesh-views");
        segments.add_css_class("linked");
        segments.set_halign(gtk::Align::Start);
        let mut first: Option<gtk::ToggleButton> = None;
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
            segments.append(&button);
        }

        // The members: the search, the three menus, the columns' names and the groups.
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
        let menus = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        menus.append(&menu(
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
        ));
        menus.append(&menu(
            &words,
            "mesh.filter",
            "mesh-filter",
            Query::FILTERS
                .iter()
                .map(|id| filter_label(&words, id))
                .collect(),
            {
                let asked = Rc::clone(&asked);
                move |place| {
                    if let Some(id) = Query::FILTERS.get(place).copied() {
                        asked(Asked::Filter(id));
                    }
                }
            },
        ));
        menus.append(&menu(
            &words,
            "mesh.sort",
            "mesh-sort",
            Query::SORTS
                .iter()
                .map(|id| words.get(&format!("mesh.sort.{id}")))
                .collect(),
            {
                let asked = Rc::clone(&asked);
                move |place| {
                    if let Some(id) = Query::SORTS.get(place).copied() {
                        asked(Asked::Sort(id));
                    }
                }
            },
        ));
        let members = gtk::Box::new(gtk::Orientation::Vertical, 12);
        members.set_widget_name("mesh-members");
        let members_page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        members_page.append(&search);
        members_page.append(&menus);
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

        let demo = gtk::Label::new(None);
        demo.set_widget_name("mesh-demo");
        demo.set_xalign(0.0);
        demo.set_wrap(true);
        demo.add_css_class("caption");
        demo.add_css_class("dim-label");
        demo.set_visible(false);

        let network = gtk::Box::new(gtk::Orientation::Vertical, 16);
        network.append(&header);
        network.append(&refusal);
        network.append(&notices);
        network.append(&segments);
        network.append(&views);

        let message = adw::StatusPage::new();
        message.set_widget_name("mesh-message");
        message.set_icon_name(Some("network-workgroup-symbolic"));
        let stack = gtk::Stack::new();
        stack.add_named(&message, Some(MESSAGE));
        stack.add_named(&network, Some(NETWORK));
        stack.set_visible_child_name(MESSAGE);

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
        let root = gtk::ScrolledWindow::new();
        root.set_widget_name("mesh-page");
        // A narrow window scrolls the table sideways rather than cutting its columns.
        root.set_hscrollbar_policy(gtk::PolicyType::Automatic);
        root.set_child(Some(&clamp));

        Self {
            inner: Rc::new(Inner {
                language,
                root,
                demo,
                stack,
                message,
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
                members,
                syncing,
                state: RefCell::new(Drawn::default()),
            }),
        }
    }

    /// The page, to put into the window.
    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.inner.root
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
                inner.message.set_title("");
                inner.message.set_description(None);
                inner.stack.set_visible_child_name(MESSAGE);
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

        let changed = {
            let mut state = inner.state.borrow_mut();
            let changed = state.shown.as_ref().map(|old| &old.members) != Some(&shown.members);
            state.shown = Some(shown.clone());
            changed
        };
        if changed {
            inner.draw_members();
        }
    }

    /// Shows one of the segments, as pressing its button does.
    pub fn show_view(&self, page: &str) {
        self.inner.views.set_visible_child_name(page);
    }
}

/// A caption and the menu it names, side by side. `chosen` is called with the place of what the user picks.
fn menu(
    words: &Words,
    caption_id: &str,
    name: &str,
    items: Vec<String>,
    chosen: impl Fn(usize) + 'static,
) -> gtk::Box {
    let label = words.get(caption_id);
    let caption_label = gtk::Label::new(Some(label.as_str()));
    caption_label.add_css_class("caption");
    caption_label.add_css_class("dim-label");
    let items: Vec<&str> = items.iter().map(String::as_str).collect();
    let menu = gtk::DropDown::from_strings(&items);
    menu.set_widget_name(name);
    menu.update_property(&[gtk::accessible::Property::Label(label.as_str())]);
    menu.connect_selected_notify(move |menu| chosen(menu.selected() as usize));
    let both = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    both.set_valign(gtk::Align::Center);
    both.append(&caption_label);
    both.append(&menu);
    both
}

impl Inner {
    fn draw_header(&self, words: &Words, header: &HeaderShown, join_enabled: bool) {
        self.name.set_label(&header.name);
        self.status.set_label(&header.status);
        paint(&self.status_dot, header.status_tone);
        if header.status_tone == Tone::Neutral {
            self.status_dot.add_css_class("dim-label");
        }
        let fact = |label: &gtk::Label, id: &str, value: Option<&str>| {
            let text = value.map(|value| format!("{} · {value}", words.get(id)));
            label.set_label(text.as_deref().unwrap_or_default());
            label.set_visible(text.is_some());
        };
        fact(&self.security, "mesh.security", header.security.as_deref());
        // Like the lines under it: quiet, unless the mode is a warning or a danger (docs/mesh-ui.md).
        paint(&self.security, header.security_tone);
        if !matches!(header.security_tone, Tone::Warning | Tone::Danger) {
            self.security.add_css_class("dim-label");
        }
        fact(&self.domain, "mesh.domain", header.domain.as_deref());
        fact(&self.address, "mesh.address", header.address.as_deref());
        fact(&self.region, "mesh.region", header.region.as_deref());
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
            self.notices.append(&banner);
        }
        self.notices.set_visible(!notices.is_empty());
        self.state.borrow_mut().notices = notices.to_vec();
    }

    /// Draws the list of members again.
    fn draw_members(self: &Rc<Self>) {
        clear(&self.members);
        let state = self.state.borrow();
        let Some(members) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.members.as_ref())
        else {
            return;
        };
        let words = Words(self.language);
        if let Some(empty) = &members.empty {
            let label = gtk::Label::new(Some(empty));
            label.set_widget_name("mesh-empty");
            label.add_css_class("dim-label");
            label.set_wrap(true);
            label.set_margin_top(24);
            label.set_margin_bottom(24);
            self.members.append(&label);
            return;
        }
        self.members.append(&columns(&words));
        for group in &members.groups {
            self.members.append(&self.draw_group(&words, &state, group));
        }
    }

    fn draw_group(
        self: &Rc<Self>,
        words: &Words,
        state: &Drawn,
        group: &GroupShown,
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
            let separated = false;
            let row = match &group.summary {
                Some(summary) => summary_row(words, title, summary, open, separated),
                None => heading_row(title, group, open, separated),
            };
            row.set_widget_name(&format!("mesh-group-{}", group.key));
            row.update_property(&[
                gtk::accessible::Property::Label(title.as_str()),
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
                    let row = range_row(range);
                    add(&list, &mut actions, row, None);
                }
            }
        }
        for member in &group.rows {
            let key = format!("r:{}", member.id);
            let expandable = !member.children.is_empty();
            let member_open = expandable && state.open.get(&key).copied().unwrap_or(member.open);
            let row = member_row(words, member, expandable, member_open, !actions.is_empty());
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

    fn apply(self: &Rc<Self>, action: &Action) {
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
        self.draw_members();
    }
}

/// The names of the columns, above the first group, in the widths of the rows below.
fn columns(words: &Words) -> gtk::Box {
    let head = line();
    head.set_margin_start(12);
    head.set_margin_end(12);
    head.set_widget_name("mesh-columns");
    head.append(&spacer(ARROW));
    head.append(&spacer(DOT));
    let member = caption(words.get("mesh.column.member").as_str());
    member.set_hexpand(true);
    head.append(&member);
    for (id, chars, right) in [
        ("mesh.address", ADDRESS_CHARS, false),
        ("mesh.column.connection", CONNECTION_CHARS, false),
        ("mesh.column.transport", TRANSPORT_CHARS, false),
        ("mesh.column.latency", LATENCY_CHARS, true),
    ] {
        let label = cell(words.get(id).as_str(), chars, right, false);
        label.add_css_class("caption");
        label.add_css_class("dim-label");
        head.append(&label);
    }
    head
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
    let note = gtk::Label::new(Some(detail.as_str()));
    note.set_xalign(0.0);
    note.set_ellipsize(gtk::pango::EllipsizeMode::End);
    note.add_css_class("dim-label");
    note.set_valign(gtk::Align::BaselineFill);
    note.set_hexpand(true);
    row.append(&note);
    frame(&row, &name, separated, ROW_HEIGHT)
}

/// Another region as one line: its name, whether it can be reached, the way out and the latency.
fn summary_row(
    words: &Words,
    title: &str,
    summary: &SummaryShown,
    open: bool,
    separated: bool,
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
    let note = caption(&detail);
    note.set_hexpand(true);
    row.append(&note);
    let latency = latency_cell(&summary.latency, summary.latency_tone);
    latency.set_tooltip_text(Some(words.get("mesh.column.latency").as_str()));
    row.append(&latency);
    frame(&row, &name, separated, ROW_HEIGHT)
}

/// A summary range of another region: its network, its kind and the latency.
fn range_row(range: &crate::mesh::RangeShown) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&dot(range.state));
    let text = gtk::Label::new(Some(range.text.as_str()));
    text.set_xalign(0.0);
    text.add_css_class("numeric");
    text.add_css_class("monospace");
    row.append(&text);
    let kind = caption(range.kind.as_ref().map_or("", |kind| kind.text.as_str()));
    kind.set_hexpand(true);
    row.append(&kind);
    let latency = latency_cell(&range.latency, range.latency_tone);
    row.append(&latency);
    let row = frame(&row, &text, true, CHILD_HEIGHT);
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
    // The role and what the member holds are quiet text; the marks are a status and have the warning colour.
    let quiet: Vec<&Tag> = member
        .tags
        .iter()
        .filter(|tag| tag.tone != Tone::Warning)
        .collect();
    let marks: Vec<&Tag> = member
        .tags
        .iter()
        .filter(|tag| tag.tone == Tone::Warning)
        .collect();
    let mut quiet_text = tag_text(&quiet);
    if let Some(contains) = &member.contains {
        if !quiet_text.is_empty() {
            quiet_text.push_str(" · ");
        }
        quiet_text.push_str(contains);
    }
    let tags = caption(&quiet_text);
    tags.set_visible(!quiet_text.is_empty());
    let mark_text = tag_text(&marks);
    let flags = gtk::Label::new(Some(mark_text.as_str()));
    flags.set_xalign(0.0);
    flags.set_ellipsize(gtk::pango::EllipsizeMode::End);
    flags.add_css_class("caption");
    paint(&flags, Tone::Warning);
    flags.set_visible(!mark_text.is_empty());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&name);
    who.append(&tags);
    who.append(&flags);
    row.append(&who);
    let address = cell(&member.address, ADDRESS_CHARS, false, true);
    address.add_css_class("dim-label");
    // An address is something to compare and copy: the monospace face (N11).
    address.add_css_class("monospace");
    row.append(&address);
    let connection = cell(&member.connection, CONNECTION_CHARS, false, false);
    row.append(&connection);
    let transport = cell(&member.transport, TRANSPORT_CHARS, false, false);
    transport.add_css_class("dim-label");
    row.append(&transport);
    let latency = latency_cell(&member.latency, member.latency_tone);
    row.append(&latency);

    // Every text of the row counts, as it does in the row's text block: a name without an ascender is lower
    // than the connection beside it, and a mark in another font is higher than both.
    let frame = frame_with(
        &row,
        &name,
        &[&tags, &flags, &address, &connection, &transport, &latency],
        separated,
        ROW_HEIGHT,
    );
    frame.set_widget_name(&format!("mesh-row-{}", member.id));
    let mut description = vec![
        member.address.clone(),
        member.connection.clone(),
        member.latency.clone(),
    ];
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

/// What a member unfolds into: a virtual machine, a subnet or a named device, with its domain or address.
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
    icon.add_css_class("dim-label");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.append(&icon);
    let name = gtk::Label::new(Some(child.name.as_str()));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if child.matched {
        // What the search found.
        name.add_css_class("heading");
    }
    row.append(&name);
    let detail = caption(child.detail.as_deref().unwrap_or_default());
    detail.set_hexpand(true);
    detail.set_visible(child.detail.is_some());
    row.append(&detail);
    let row = frame(&row, &name, true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(child.name.as_str())]);
    row
}

/// The row that shows the children the list cut off ("3 more").
fn more_row(text: &str) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&spacer(DOT));
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("caption");
    row.append(&label);
    let row = frame(&row, &label, true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(text)]);
    row
}
