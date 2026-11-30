//! The pane at the side of the mesh page that shows the details of the member or the subnet that was chosen
//! (docs/mesh-ui.md, "Members"). What it says is decided in [`crate::mesh`] ([`DetailShown`]); this draws it:
//! a heading with the button that closes it, the name of what is shown, and the lines of its sections, each
//! section a heading over a rounded card of rows. The same rows, hairlines and optical centring as the tables.
//!
//! A line is a label and its value. Where the value is something to copy (a domain, an address) or is long, it
//! goes under its label, so that it has the width of the pane and is cut only when the pane really lacks it, in
//! the middle, so that its end stays readable; the full value is its tooltip and is what the copy button copies,
//! and the button says 「已复制」 for a moment. Addresses and domains are in the monospace face, in the same
//! weight as every other text.

use std::cell::RefCell;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use crate::mesh::{DetailFact, DetailSection, DetailShown, Tone, Words};
use crate::mesh_page::{clear, dot, frame_with, line, paint, quiet, DOT_GAP, ROW_HEIGHT};
use crate::Language;

/// The height of a row whose value is under its label.
const STACKED_HEIGHT: i32 = 56;
/// How long the copy button says that it copied.
const COPIED_FOR: Duration = Duration::from_millis(1500);
/// The space around the pane's content, and between its sections: the desktop gutter of the guidelines (24), the
/// same the main content keeps from the window's edge, so the pane's content is not nearer the edge than the page's.
const MARGIN: i32 = 24;
const SECTION_GAP: i32 = 24;
/// Between a section's heading and its card: closer than the sections are to each other.
const HEADING_GAP: i32 = 8;

/// The pane: put [`DetailPane::widget`] into the sidebar of a split view.
pub struct DetailPane {
    language: Language,
    root: gtk::Box,
    heading: gtk::Label,
    title: gtk::Label,
    close: gtk::Button,
    body: gtk::Box,
    scroller: gtk::ScrolledWindow,
    /// What the pane shows now, so that the same thing is not drawn again every second.
    shown: RefCell<Option<DetailShown>>,
}

impl DetailPane {
    pub fn new(language: Language) -> Self {
        let words = Words(language);
        let heading = quiet("");
        heading.set_widget_name("mesh-detail-heading");
        heading.set_hexpand(true);
        heading.set_valign(gtk::Align::Center);
        let close_label = words.get("mesh.detail.close");
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.set_widget_name("mesh-detail-close");
        close.add_css_class("flat");
        close.add_css_class("circular");
        close.set_valign(gtk::Align::Center);
        close.set_tooltip_text(Some(close_label.as_str()));
        close.update_property(&[gtk::accessible::Property::Label(close_label.as_str())]);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_margin_top(12);
        top.set_margin_bottom(4);
        top.set_margin_start(MARGIN);
        top.set_margin_end(MARGIN - 4);
        top.append(&heading);
        top.append(&close);

        let title = gtk::Label::new(None);
        title.set_widget_name("mesh-detail-title");
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        title.set_selectable(true);
        title.add_css_class("title-3");
        let body = gtk::Box::new(gtk::Orientation::Vertical, SECTION_GAP);
        body.set_widget_name("mesh-detail-body");
        let content = gtk::Box::new(gtk::Orientation::Vertical, MARGIN);
        content.set_margin_top(4);
        content.set_margin_bottom(MARGIN);
        content.set_margin_start(MARGIN);
        content.set_margin_end(MARGIN);
        content.append(&title);
        content.append(&body);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_widget_name("mesh-detail-scroller");
        scroller.set_vexpand(true);
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_child(Some(&content));

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_widget_name("mesh-detail");
        root.add_css_class("mesh-pane");
        root.append(&top);
        root.append(&scroller);
        Self {
            language,
            root,
            heading,
            title,
            close,
            body,
            scroller,
            shown: RefCell::new(None),
        }
    }

    /// The pane, to put into the split view.
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// The button that closes the pane.
    pub fn close_button(&self) -> &gtk::Button {
        &self.close
    }

    /// Draws what is to be shown, unless it is what the pane already shows.
    pub fn show(&self, detail: &DetailShown) {
        let before = self.shown.borrow().clone();
        if before.as_ref() == Some(detail) {
            return;
        }
        self.heading.set_label(&detail.heading);
        self.title.set_label(&detail.title);
        self.title.set_tooltip_text(Some(detail.title.as_str()));
        // A subnet is named by its address.
        if detail.key.starts_with("subnet:") {
            self.title.add_css_class("monospace");
        } else {
            self.title.remove_css_class("monospace");
        }
        clear(&self.body);
        // One column of names for the whole pane, so that the values of every card start at the same place.
        let keys = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        for section in &detail.sections {
            self.body.append(&self.section(section, &keys));
        }
        // Something else than what was shown: from its top. The same thing with other values keeps its place.
        if before.as_ref().map(|old| &old.key) != Some(&detail.key) {
            self.scroller.vadjustment().set_value(0.0);
        }
        self.root
            .update_property(&[gtk::accessible::Property::Label(
                format!("{}: {}", detail.heading, detail.title).as_str(),
            )]);
        *self.shown.borrow_mut() = Some(detail.clone());
    }

    /// Forgets what was shown, so that the next thing is drawn.
    pub fn clear(&self) {
        *self.shown.borrow_mut() = None;
    }

    /// A heading over a card of rows.
    fn section(&self, section: &DetailSection, keys: &gtk::SizeGroup) -> gtk::Box {
        let column = gtk::Box::new(gtk::Orientation::Vertical, HEADING_GAP);
        column.set_widget_name(&format!("mesh-detail-{}", section.key));
        if let Some(title) = &section.title {
            let heading = gtk::Label::new(Some(title.as_str()));
            heading.set_xalign(0.0);
            heading.add_css_class("heading");
            column.append(&heading);
        }
        let card = gtk::ListBox::new();
        card.set_selection_mode(gtk::SelectionMode::None);
        card.add_css_class("boxed-list");
        card.set_widget_name(&format!("mesh-detail-card-{}", section.key));
        card.update_property(&[gtk::accessible::Property::Label(
            section
                .title
                .as_deref()
                .unwrap_or(self.title.label().as_str()),
        )]);
        // The names of places (hops, machines) are as long as the places are: a column of their own in the card.
        let places = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        for (place, fact) in section.facts.iter().enumerate() {
            let group = if matches!(fact.key, "hop" | "vm" | "advertiser" | "device") {
                &places
            } else {
                keys
            };
            card.append(&self.row(fact, place > 0, group));
        }
        column.append(&card);
        column
    }

    /// One line. The names of the lines that stand beside their value are one size group, so that the values
    /// of a card stand in one column.
    fn row(&self, fact: &DetailFact, separated: bool, keys: &gtk::SizeGroup) -> gtk::ListBoxRow {
        let words = Words(self.language);
        let name = format!("mesh-detail-{}", fact.key);
        let Some(value) = fact.value.as_deref() else {
            // A text of its own: a mark, a hop, a subnet.
            let text = gtk::Label::new(Some(fact.label.as_str()));
            text.set_widget_name(&name);
            text.set_xalign(0.0);
            text.set_hexpand(true);
            text.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text.set_valign(gtk::Align::Center);
            text.set_tooltip_text(Some(fact.label.as_str()));
            if fact.mono {
                text.add_css_class("monospace");
                text.add_css_class("numeric");
                text.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            }
            if fact.mark {
                paint(&text, Tone::Warning);
            }
            let line = line();
            line.append(&text);
            let row = frame_with(&line, &text, &[], separated, ROW_HEIGHT);
            row.set_focusable(false);
            row.update_property(&[gtk::accessible::Property::Label(fact.label.as_str())]);
            return row;
        };

        // A line that only names where something is (a hop and its region, a machine and its domain) is the name
        // in the text's colour and the value, quiet, against the edge; any other has its name quiet.
        let names_a_place = matches!(fact.key, "hop" | "vm" | "advertiser" | "device");
        let key = gtk::Label::new(Some(fact.label.as_str()));
        key.set_xalign(0.0);
        key.set_ellipsize(gtk::pango::EllipsizeMode::End);
        if !names_a_place {
            key.add_css_class("mesh-quiet");
        }
        let text = gtk::Label::new(Some(value));
        text.set_widget_name(&name);
        text.set_xalign(0.0);
        text.set_ellipsize(if fact.mono {
            gtk::pango::EllipsizeMode::Middle
        } else {
            gtk::pango::EllipsizeMode::End
        });
        text.set_tooltip_text(Some(value));
        if fact.mono {
            // An identifier is something to compare and copy: the monospace face, in the weight of every text.
            text.add_css_class("monospace");
            text.add_css_class("numeric");
        }
        let row = if fact.stacked() {
            text.set_hexpand(true);
            text.set_selectable(true);
            let stack = gtk::Box::new(gtk::Orientation::Vertical, 2);
            stack.set_hexpand(true);
            stack.append(&key);
            stack.append(&text);
            let line = line();
            line.append(&stack);
            if let Some(copy) = &fact.copy {
                line.append(&copy_button(&words, copy, value));
            }
            frame_with(&line, &key, &[&text], separated, STACKED_HEIGHT)
        } else {
            key.set_valign(gtk::Align::BaselineFill);
            text.set_valign(gtk::Align::BaselineFill);
            // Every value stands in the column that follows the names, the quiet ones as the others.
            if names_a_place {
                text.add_css_class("mesh-quiet");
            }
            keys.add_widget(&key);
            let line = line();
            line.append(&key);
            match fact.dot {
                // The dot is part of the value: the values of a card begin where their names end, dot or not.
                Some(tone) => {
                    let pair = gtk::Box::new(gtk::Orientation::Horizontal, DOT_GAP);
                    pair.append(&dot(tone));
                    pair.append(&text);
                    line.append(&pair);
                }
                None => line.append(&text),
            }
            frame_with(&line, &key, &[&text], separated, ROW_HEIGHT)
        };
        row.set_focusable(false);
        row.update_property(&[
            gtk::accessible::Property::Label(fact.label.as_str()),
            gtk::accessible::Property::Description(value),
        ]);
        row
    }
}

/// The button that copies a value, whole, whatever the pane shows of it. It says 「已复制」 for a moment.
pub(crate) fn copy_button(words: &Words, name: &str, value: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name("edit-copy-symbolic");
    button.set_widget_name("mesh-detail-copy");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    let copied = words.get("node.copied");
    let (name, value) = (name.to_owned(), value.to_owned());
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&value);
        button.set_label(&copied);
        button.update_property(&[gtk::accessible::Property::Label(copied.as_str())]);
        let button = button.clone();
        let name = name.clone();
        glib::timeout_add_local_once(COPIED_FOR, move || {
            button.set_icon_name("edit-copy-symbolic");
            button.update_property(&[gtk::accessible::Property::Label(name.as_str())]);
        });
    });
    button
}
