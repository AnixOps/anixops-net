//! The cells, frames and small widgets the mesh page and its dialogs draw with.

use super::*;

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
pub(super) fn frame_tailed(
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
    let centred = OpticalBox::new(line, reference);
    centred.count_also(also);
    centred.set_valign(gtk::Align::Fill);
    centred.set_vexpand(true);
    content.append(&centred);
    frame_content(&content, separated, height, tail)
}

/// Frames padded row content with an optional divider and trailing overlay control.
pub(crate) fn frame_content(
    content: &impl IsA<gtk::Widget>,
    separated: bool,
    height: i32,
    tail: Option<&gtk::Widget>,
) -> gtk::ListBoxRow {
    content.set_margin_top(5);
    content.set_margin_bottom(5);
    content.set_margin_start(ROW_MARGIN);
    content.set_margin_end(ROW_MARGIN);
    let outer = gtk::Overlay::new();
    outer.set_child(Some(content));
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
    content.append(&spacer(ARROW));
    content.append(&skeleton_bar(DOT));
    content.append(&skeleton_bar(widths[0]));
    let rest = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    rest.set_hexpand(true);
    content.append(&rest);
    for width in &widths[1..] {
        content.append(&skeleton_bar(*width));
    }
    let row = frame_content(&content, separated, ROW_HEIGHT, None);
    row.set_focusable(false);
    row
}

/// The list of skeleton rows. A screen reader is told that it is loading, in the words of the state.
pub(super) fn skeleton_list(label: &str) -> gtk::ListBox {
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
