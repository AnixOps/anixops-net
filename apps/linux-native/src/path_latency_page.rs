//! The activity page's path latency section: one row per hop from this device to where traffic goes. What the
//! rows say is decided in [`crate::path_latency`]; this asks the daemon and draws the answers. It asks only
//! while the section is shown and the client is connected, one question at a time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use adw::prelude::*;
use client_window::CoreLink;
use gtk::glib;
use serde_json::json;

use crate::activity_page::{ask, caption, heading, local_offset, ASK_PATIENCE};
use crate::optical::OpticalBox;
use crate::path_latency::{self, Latency, Row, Shown};
use crate::Language;

/// A screenshot's flag that is set while it waits for the hops (see [`crate::window`]).
pub type Waiter = Rc<RefCell<Option<Arc<AtomicBool>>>>;

struct Inner {
    language: Language,
    link: Arc<CoreLink>,
    /// The section, held weakly: the timer owns this state and ends with the widget.
    section: glib::WeakRef<gtk::Box>,
    notice: gtk::Label,
    list: gtk::ListBox,
    summary: gtk::Label,
    connected: Cell<bool>,
    /// A question is out.
    asking: Cell<bool>,
    /// Counts the disconnections, so that an answer to a connection that has ended is dropped.
    era: Cell<u32>,
    latest: RefCell<Option<Latency>>,
    drawn: RefCell<Vec<Row>>,
    waiter: Waiter,
}

pub struct PathLatencySection {
    root: gtk::Box,
    inner: Rc<Inner>,
}

impl PathLatencySection {
    pub fn new(language: Language, link: Arc<CoreLink>) -> Self {
        let title = client_strings::text(language, "path.title");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_widget_name("activity.path_latency");
        // A plain box is generic and has no name on the accessibility bus; a group carries the section's name.
        root.set_accessible_role(gtk::AccessibleRole::Group);
        root.update_property(&[gtk::accessible::Property::Label(title)]);
        let notice = caption();
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_valign(gtk::Align::Start);
        let summary = caption();
        root.append(&heading(title, false));
        root.append(&notice);
        root.append(&list);
        root.append(&summary);
        let inner = Rc::new(Inner {
            language,
            link,
            section: root.downgrade(),
            notice,
            list,
            summary,
            connected: Cell::new(false),
            asking: Cell::new(false),
            era: Cell::new(0),
            latest: RefCell::new(None),
            drawn: RefCell::new(Vec::new()),
            waiter: Waiter::default(),
        });
        inner.draw();
        root.connect_map({
            let inner = Rc::downgrade(&inner);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.probe();
                }
            }
        });
        glib::timeout_add_seconds_local(path_latency::PROBE_SECONDS, {
            let inner = Rc::clone(&inner);
            move || {
                if inner.section.upgrade().is_none() {
                    return glib::ControlFlow::Break;
                }
                inner.probe();
                glib::ControlFlow::Continue
            }
        });
        Self { root, inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Where a screenshot puts its flag; it is cleared once an answer with the hops is drawn.
    pub fn waiter(&self) -> Waiter {
        Rc::clone(&self.inner.waiter)
    }

    /// Says whether the client is connected. Disconnecting clears what was measured.
    pub fn set_connected(&self, connected: bool) {
        let inner = &self.inner;
        if inner.connected.replace(connected) == connected {
            return;
        }
        if !connected {
            inner.era.set(inner.era.get().wrapping_add(1));
            inner.latest.borrow_mut().take();
        }
        inner.draw();
        inner.probe();
    }
}

impl Inner {
    /// Asks for the path, unless the section is not shown, not connected, or a question is out already. The
    /// question waits on a thread of its own; a failure keeps the last answer and is not said.
    fn probe(self: &Rc<Self>) {
        let shown = self.section.upgrade().is_some_and(|root| root.is_mapped());
        if !shown || !self.connected.get() || self.asking.replace(true) {
            return;
        }
        let inner = Rc::clone(self);
        let era = self.era.get();
        glib::spawn_future_local(async move {
            let answer = ask(&inner.link, path_latency::COMMAND, json!({}), ASK_PATIENCE).await;
            inner.asking.set(false);
            if era != inner.era.get() {
                return;
            }
            if let Ok(answer) = answer {
                let latency = path_latency::read(&answer);
                let answered = latency.running;
                *inner.latest.borrow_mut() = Some(latency);
                inner.draw();
                if answered {
                    if let Some(waiting) = inner.waiter.borrow_mut().take() {
                        waiting.store(false, Ordering::SeqCst);
                    }
                }
            }
        });
    }

    fn draw(&self) {
        let Shown {
            rows,
            summary,
            notice,
        } = path_latency::shown(
            self.language,
            self.connected.get(),
            self.latest.borrow().as_ref(),
            local_offset(),
        );
        say(&self.notice, notice.as_deref());
        say(&self.summary, summary.as_deref());
        self.list.set_visible(!rows.is_empty());
        // The rows stay as they are while they say the same, so that the keyboard focus stays on one.
        if *self.drawn.borrow() != rows {
            self.list.remove_all();
            for row in &rows {
                self.list.append(&hop_row(row));
            }
            *self.drawn.borrow_mut() = rows;
        }
    }
}

/// Puts the sentence on the label, which is hidden when there is none.
fn say(label: &gtk::Label, sentence: Option<&str>) {
    label.set_label(sentence.unwrap_or_default());
    label.set_visible(sentence.is_some());
}

fn value_label(hop: &Row) -> gtk::Label {
    let value = gtk::Label::new(Some(&hop.value));
    value.add_css_class("numeric");
    if let Some(tone) = hop.tone {
        value.add_css_class(tone);
    }
    value.set_xalign(1.0);
    value.set_valign(gtk::Align::BaselineFill);
    value
}

/// One hop: its name with the delay at the end, and what was probed under them.
fn hop_row(hop: &Row) -> gtk::ListBoxRow {
    let name = gtk::Label::new(Some(&hop.name));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_valign(gtk::Align::BaselineFill);
    // This device has no value, and an empty label is left out of the row and of its optical centring.
    let value = (!hop.value.is_empty()).then(|| value_label(hop));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.append(&name);
    if let Some(value) = &value {
        line.append(value);
    }
    let block = gtk::Box::new(gtk::Orientation::Vertical, 2);
    block.append(&line);
    let mut others: Vec<gtk::Label> = value.into_iter().collect();
    for text in &hop.lines {
        // Each stays on its line: what does not fit is cut at the end, and the tooltip has all of it.
        let under = gtk::Label::new(Some(text));
        under.set_xalign(0.0);
        under.set_ellipsize(gtk::pango::EllipsizeMode::End);
        under.set_tooltip_text(Some(text));
        under.add_css_class("caption");
        under.add_css_class("mesh-quiet");
        block.append(&under);
        others.push(under);
    }
    // The glyphs of the whole row are centred in it (see [`crate::optical`]).
    let centred = OpticalBox::new(&block, &name);
    centred.count_also(&others.iter().collect::<Vec<_>>());
    centred.set_valign(gtk::Align::Fill);
    centred.set_vexpand(true);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_valign(gtk::Align::Fill);
    content.set_vexpand(true);
    content.set_margin_top(8);
    content.set_margin_bottom(8);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&centred);
    let row = gtk::ListBoxRow::new();
    row.set_widget_name(&format!("activity.path_latency.hop.{}", hop.kind));
    // The row has no padding or border of the toolkit's (see `anx-textrow` in the style).
    row.add_css_class("anx-textrow");
    row.set_activatable(false);
    row.set_selectable(false);
    row.set_height_request(40);
    row.set_child(Some(&content));
    row.update_property(&[gtk::accessible::Property::Label(&hop.name)]);
    row
}
