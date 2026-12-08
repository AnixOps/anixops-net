//! The subscription list's widgets: a dialog over the proxies page with one row per subscription, where a
//! subscription is downloaded again, given another name or removed. What the rows say is decided in
//! [`crate::subscriptions`]; this only draws it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::subscriptions::{interval_choices, interval_label, Change, Row};
use crate::Language;

/// The names of the two things the dialog can hold.
const LIST: &str = "list";
const EMPTY: &str = "empty";

/// The answers of the two questions asked before a change.
const CANCEL: &str = "cancel";
const CONFIRM: &str = "confirm";

/// One subscription's row in the open dialog.
struct Line {
    /// What the row shows now; its buttons read it when they are pressed.
    row: Rc<RefCell<Row>>,
    widget: adw::ActionRow,
    /// The warning in front of a subscription an earlier version imported; shown only then.
    notice: gtk::Box,
    update: gtk::Button,
    rename: gtk::Button,
    remove: gtk::Button,
    /// Makes this the subscription in use.
    use_it: gtk::Button,
    /// How often it updates by itself, and the hours each of its items stands for.
    interval: gtk::DropDown,
    choices: Rc<RefCell<Vec<u32>>>,
    /// Set while the dialog itself moves the interval box, so that this is not taken for the user choosing.
    syncing: Rc<Cell<bool>>,
}

/// The dialog while it is shown.
struct Open {
    dialog: adw::Dialog,
    stack: gtk::Stack,
    list: gtk::ListBox,
    lines: Vec<Line>,
}

pub struct SubscriptionList {
    language: Language,
    changed: Rc<dyn Fn(Change)>,
    /// The rows as they are known now, whether or not the dialog is shown.
    rows: RefCell<Vec<Row>>,
    open: Rc<RefCell<Option<Open>>>,
}

/// A small button with only a picture; what it does is said in its tooltip and to a screen reader.
fn picture_button(icon: &str, name: &str, says: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_widget_name(name);
    button.set_valign(gtk::Align::Center);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(says));
    button.update_property(&[gtk::accessible::Property::Label(says)]);
    button
}

impl SubscriptionList {
    /// `changed` is called with what the user asks for on a subscription.
    pub fn new(language: Language, changed: impl Fn(Change) + 'static) -> Self {
        Self {
            language,
            changed: Rc::new(changed),
            rows: RefCell::new(Vec::new()),
            open: Rc::new(RefCell::new(None)),
        }
    }

    /// Draws what is known now, also into the dialog when it is shown.
    pub fn show(&self, rows: &[Row]) {
        if *self.rows.borrow() == rows {
            return;
        }
        self.rows.borrow_mut().clear();
        self.rows.borrow_mut().extend_from_slice(rows);
        if let Some(open) = self.open.borrow_mut().as_mut() {
            self.sync(open);
        }
    }

    /// Shows the dialog over the window `parent` is in, unless it is shown already.
    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        if self.open.borrow().is_some() {
            return;
        }
        let text = |id: &str| client_strings::text(self.language, id);

        let list = gtk::ListBox::new();
        list.set_widget_name("subscriptions");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_valign(gtk::Align::Start);
        list.set_margin_top(12);
        list.set_margin_bottom(12);
        list.set_margin_start(12);
        list.set_margin_end(12);
        list.update_property(&[gtk::accessible::Property::Label(text(
            "proxies.subscriptions",
        ))]);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_child(Some(&list));
        let empty = adw::StatusPage::new();
        empty.set_icon_name(Some("network-server-symbolic"));
        empty.set_description(Some(
            glib::markup_escape_text(text("subscriptions.empty")).as_str(),
        ));
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some(LIST));
        stack.add_named(&empty, Some(EMPTY));

        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&stack));
        let dialog = adw::Dialog::new();
        dialog.set_title(text("proxies.subscriptions"));
        dialog.set_content_width(560);
        dialog.set_content_height(480);
        dialog.set_child(Some(&view));
        dialog.connect_closed({
            let open = Rc::clone(&self.open);
            move |_| {
                open.borrow_mut().take();
            }
        });

        let mut open = Open {
            dialog: dialog.clone(),
            stack,
            list,
            lines: Vec::new(),
        };
        self.sync(&mut open);
        *self.open.borrow_mut() = Some(open);
        dialog.present(Some(parent));
    }

    /// Closes the dialog if it is shown: what it lists belongs to a core that is gone.
    pub fn close(&self) {
        let dialog = self.open.borrow().as_ref().map(|open| open.dialog.clone());
        if let Some(dialog) = dialog {
            dialog.close();
        }
    }

    /// Makes the open dialog show [`Self::rows`]. The same subscriptions in the same order keep their
    /// rows, so that the keyboard focus stays on the button that was pressed.
    fn sync(&self, open: &mut Open) {
        let rows = self.rows.borrow();
        let same = open.lines.len() == rows.len()
            && open
                .lines
                .iter()
                .zip(rows.iter())
                .all(|(line, row)| line.row.borrow().id == row.id);
        if !same {
            open.list.remove_all();
            open.lines = rows.iter().map(|row| self.line(row)).collect();
            for line in &open.lines {
                open.list.append(&line.widget);
            }
        }
        for (line, row) in open.lines.iter().zip(rows.iter()) {
            line.widget.set_title(&row.title);
            let below = [
                Some(row.details.as_str()).filter(|details| !details.is_empty()),
                row.needs_reimport.as_deref(),
                row.error.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
            line.widget.set_subtitle(&below);
            // The warning sign in front of the row says the same sentence as the subtitle, to a screen reader and
            // in its tooltip.
            line.notice.set_visible(row.needs_reimport.is_some());
            line.notice.set_tooltip_text(row.needs_reimport.as_deref());
            if let Some(says) = row.needs_reimport.as_deref() {
                line.notice
                    .update_property(&[gtk::accessible::Property::Label(says)]);
            }
            line.update.set_visible(row.update.is_some());
            line.update
                .set_label(row.update.as_deref().unwrap_or_default());
            line.update.set_sensitive(row.enabled);
            line.rename.set_sensitive(row.enabled);
            line.remove.set_sensitive(row.enabled);
            let text = |id: &str| client_strings::text(self.language, id);
            // The shown label says "In use" for the subscription that is; the accessible name stays "Use" (the
            // wording of the control) and the state is its description.
            // The words are those of a label inside the button, not the button's own label: setting a button's
            // label is a change of its content, which the accessibility tree may take for a new name.
            if let Some(shown) = line.use_it.child().and_downcast::<gtk::Label>() {
                shown.set_label(text(if row.selected {
                    "subscriptions.in_use"
                } else {
                    "subscriptions.use"
                }));
            }
            line.use_it.update_property(&[
                gtk::accessible::Property::Label(text("subscriptions.use")),
                gtk::accessible::Property::Description(if row.selected {
                    text("subscriptions.in_use")
                } else {
                    ""
                }),
            ]);
            line.use_it.set_sensitive(row.enabled && !row.selected);
            // Only a link updates by itself: another subscription has no interval to show, in place of one that is off.
            line.interval.set_visible(row.can_set_interval);
            line.interval.set_sensitive(row.enabled);
            self.sync_interval(line, row);
            *line.row.borrow_mut() = row.clone();
        }
        open.stack
            .set_visible_child_name(if rows.is_empty() { EMPTY } else { LIST });
    }

    /// Makes the interval box of a row offer the intervals and show the one the subscription has.
    fn sync_interval(&self, line: &Line, row: &Row) {
        let choices = interval_choices(row.interval_hours);
        line.syncing.set(true);
        if *line.choices.borrow() != choices {
            let labels: Vec<String> = choices
                .iter()
                .map(|hours| interval_label(self.language, *hours))
                .collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            line.interval
                .set_model(Some(&gtk::StringList::new(&labels)));
            line.choices.replace(choices.clone());
        }
        let place = row
            .interval_hours
            .and_then(|hours| choices.iter().position(|each| *each == hours))
            .and_then(|place| u32::try_from(place).ok())
            .unwrap_or(gtk::INVALID_LIST_POSITION);
        if line.interval.selected() != place {
            line.interval.set_selected(place);
        }
        line.syncing.set(false);
    }

    /// Makes the widgets of one subscription's row.
    fn line(&self, row: &Row) -> Line {
        let language = self.language;
        let text = move |id: &str| client_strings::text(language, id);
        let row = Rc::new(RefCell::new(row.clone()));

        let widget = adw::ActionRow::new();
        // Names and the core's sentences are shown as they are written, not read as markup.
        widget.set_use_markup(false);
        widget.set_subtitle_lines(0);

        let update = gtk::Button::new();
        update.set_widget_name("update");
        update.set_valign(gtk::Align::Center);
        update.connect_clicked({
            let row = Rc::clone(&row);
            let changed = Rc::clone(&self.changed);
            move |_| changed(Change::Update(row.borrow().id.clone()))
        });

        let rename = picture_button(
            "document-edit-symbolic",
            "rename",
            text("subscriptions.rename"),
        );
        rename.connect_clicked({
            let row = Rc::clone(&row);
            let changed = Rc::clone(&self.changed);
            move |button| {
                let (id, name) = {
                    let row = row.borrow();
                    (row.id.clone(), row.name.clone())
                };
                let entry = gtk::Entry::new();
                entry.set_widget_name("name");
                entry.set_text(&name);
                entry.set_activates_default(true);
                entry.update_property(&[gtk::accessible::Property::Label(text(
                    "subscriptions.name",
                ))]);
                let question = adw::AlertDialog::new(Some(text("subscriptions.rename")), None);
                question.set_extra_child(Some(&entry));
                question.add_response(CANCEL, text("action.cancel"));
                question.add_response(CONFIRM, text("subscriptions.save"));
                question.set_response_appearance(CONFIRM, adw::ResponseAppearance::Suggested);
                question.set_default_response(Some(CONFIRM));
                question.set_close_response(CANCEL);
                question.connect_response(None, {
                    let changed = Rc::clone(&changed);
                    move |_, response| {
                        let name = entry.text().trim().to_owned();
                        // A name of nothing is no name; the core would say so too.
                        if response == CONFIRM && !name.is_empty() {
                            changed(Change::Rename(id.clone(), name));
                        }
                    }
                });
                question.present(Some(button));
            }
        });

        let remove = picture_button(
            "user-trash-symbolic",
            "remove",
            text("subscriptions.remove"),
        );
        remove.connect_clicked({
            let row = Rc::clone(&row);
            let changed = Rc::clone(&self.changed);
            move |button| {
                let (id, title) = {
                    let row = row.borrow();
                    (row.id.clone(), row.title.clone())
                };
                let heading = client_strings::format(
                    language,
                    "subscriptions.remove.confirm",
                    &[title.as_str()],
                );
                let question = adw::AlertDialog::new(Some(&heading), None);
                question.add_response(CANCEL, text("action.cancel"));
                question.add_response(CONFIRM, text("subscriptions.remove"));
                question.set_response_appearance(CONFIRM, adw::ResponseAppearance::Destructive);
                // Enter does not remove anything: the answer that is ready is the harmless one.
                question.set_default_response(Some(CANCEL));
                question.set_close_response(CANCEL);
                question.connect_response(None, {
                    let changed = Rc::clone(&changed);
                    move |_, response| {
                        if response == CONFIRM {
                            changed(Change::Remove(id.clone()));
                        }
                    }
                });
                question.present(Some(button));
            }
        });

        let use_it = gtk::Button::new();
        use_it.set_widget_name("use");
        use_it.set_valign(gtk::Align::Center);
        use_it.set_child(Some(&gtk::Label::new(Some(text("subscriptions.use")))));
        use_it.update_property(&[gtk::accessible::Property::Label(text("subscriptions.use"))]);
        use_it.connect_clicked({
            let row = Rc::clone(&row);
            let changed = Rc::clone(&self.changed);
            move |_| changed(Change::Use(row.borrow().id.clone()))
        });

        // The drop-down is made with its choices and the chosen one, as every drop-down that a screen reader finds by
        // its name is: one whose model is put in afterwards has its name taken from the shown item by the toolkit, after
        // the name was given, and the name that the accessibility bus keeps is then the item's, not the control's.
        let first = row.borrow().clone();
        let first_choices = interval_choices(first.interval_hours);
        let labels: Vec<String> = first_choices
            .iter()
            .map(|hours| interval_label(language, *hours))
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let choices = Rc::new(RefCell::new(first_choices.clone()));
        let syncing = Rc::new(Cell::new(false));
        let interval = gtk::DropDown::from_strings(&labels);
        if let Some(place) = first
            .interval_hours
            .and_then(|hours| first_choices.iter().position(|each| *each == hours))
            .and_then(|place| u32::try_from(place).ok())
        {
            interval.set_selected(place);
        }
        interval.set_widget_name("interval");
        interval.set_valign(gtk::Align::Center);
        // The row shows no title for the drop-down, and the name set as a property alone is replaced on the bus by the
        // shown item ("Every day"); a label it is labelled by is what names it, as the labelled drop-downs of the other
        // pages are. The label is not shown (the row's own words say what it is); the drop-down's handlers keep it.
        let interval_title = gtk::Label::new(Some(text("subscriptions.interval")));
        crate::overview_page::name_dropdown(
            &interval,
            text("subscriptions.interval"),
            Some(&interval_title),
        );
        interval.connect_selected_notify({
            let row = Rc::clone(&row);
            let changed = Rc::clone(&self.changed);
            let choices = Rc::clone(&choices);
            let syncing = Rc::clone(&syncing);
            move |interval| {
                if syncing.get() {
                    return;
                }
                let chosen = choices.borrow().get(interval.selected() as usize).copied();
                let row = row.borrow();
                if let Some(hours) = chosen.filter(|hours| row.interval_hours != Some(*hours)) {
                    changed(Change::Interval(row.id.clone(), hours));
                }
            }
        });

        // A label that needs an accessible name sits in a group; here the group is the warning sign, named by the
        // sentence the row shows below its title.
        let notice = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        notice.set_widget_name("subscriptions.needs_reimport");
        notice.set_accessible_role(gtk::AccessibleRole::Group);
        notice.set_valign(gtk::Align::Center);
        notice.set_visible(false);
        let sign = gtk::Image::from_icon_name("dialog-warning-symbolic");
        sign.add_css_class("warning");
        notice.append(&sign);
        widget.add_prefix(&notice);

        widget.add_suffix(&interval);
        widget.add_suffix(&use_it);
        widget.add_suffix(&update);
        widget.add_suffix(&rename);
        widget.add_suffix(&remove);
        Line {
            row,
            widget,
            notice,
            update,
            rename,
            remove,
            use_it,
            interval,
            choices,
            syncing,
        }
    }
}
