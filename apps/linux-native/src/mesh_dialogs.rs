//! The forms of the mesh page: the request to change the region, the network settings, 添加网络, 编辑网络 (the same form, filled in), the editor of a
//! custom path and the question that comes before removing a network. Each is a libadwaita dialog made of groups of
//! rows; what it sends is the page's ([`Submit`]: a change and what to do with the reason it was refused, or
//! `None`), so that demo mode, the link and the refusals are dealt with in one place. What a sentence says is the
//! catalogue's; the rules of what is valid are in [`crate::mesh_own`].
//!
//! A form with edits that is cancelled (the button, Esc or the close gesture) asks 放弃更改？ first (C4); with no edit
//! it closes at once. The dialog never closes by itself while it can be asked to: `can-close` is off, and what
//! closes it is [`adw::Dialog::force_close`] after the question or after the change was taken.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;

use crate::mesh::{self, region_name, Words};
use crate::mesh_own::{
    self, Change, Forms, NetworkForm, PathDraft, PathSlot, RegionTarget, Settings,
};
use crate::Language;

/// What is done with the reason a change was refused, or `None` when it was taken.
pub type Done = Box<dyn FnOnce(Option<String>)>;

/// Sends a change. The page works out the command, sends it (nothing in demo mode) and calls `Done` when it knows.
pub type Submit = Rc<dyn Fn(Change, Done)>;

/// 编辑操作的显示时序。锁由调用方立即设置，并在完成回调中释放。
pub(crate) fn edit_progress(show: impl Fn(bool) + 'static) -> impl FnOnce(Box<dyn FnOnce()>) {
    let shown = Rc::new(Cell::new(None::<Instant>));
    let show = Rc::new(show);
    let timers = [(300, false), (2000, true)].map(|(delay, detailed)| {
        let id = Rc::new(Cell::new(None));
        let (timer, shown, show) = (id.clone(), shown.clone(), show.clone());
        id.set(Some(glib::timeout_add_local_once(
            Duration::from_millis(delay),
            move || {
                let _ = timer.take();
                if shown.get().is_none() {
                    shown.set(Some(Instant::now()));
                }
                show(detailed);
            },
        )));
        id
    });
    move |finish| {
        for id in timers.into_iter().filter_map(|timer| timer.take()) {
            id.remove();
        }
        let remaining = shown.get().map_or(Duration::ZERO, |at| {
            Duration::from_millis(400).saturating_sub(at.elapsed())
        });
        if remaining.is_zero() {
            finish();
        } else {
            glib::timeout_add_local_once(remaining + Duration::from_millis(1), finish);
        }
    }
}

/// The answers of the question that comes before leaving a form with edits, and before removing a network.
const KEEP: &str = "keep";
const DISCARD: &str = "discard";
const CANCEL: &str = "cancel";
const REMOVE: &str = "remove";

/// The width of every dialog of the page, in logical pixels.
const WIDTH: i32 = 480;

fn markup(text: &str) -> String {
    glib::markup_escape_text(text).to_string()
}

/// A line of explanation: the body size in the colour of label-2.
fn note(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("mesh-quiet");
    label
}

/// A group of rows with a heading, or without.
fn group(title: Option<&str>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    if let Some(title) = title {
        group.set_title(&markup(title));
    }
    group
}

/// Takes the focus off the first field of a form and gives it to the form's cancel button, so that a field that is
/// not being edited is drawn as it is when it is empty (its title in the middle of the row, not above the text).
/// For the screenshots; a form that a person opens has the focus in its first field.
pub fn rest_focus(dialog: &adw::Dialog) {
    fn cancel(widget: &gtk::Widget) -> Option<gtk::Widget> {
        if widget.is::<gtk::Button>() && widget.widget_name().ends_with("-cancel") {
            return Some(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            if let Some(found) = cancel(&current) {
                return Some(found);
            }
            child = current.next_sibling();
        }
        None
    }
    if let Some(button) = cancel(dialog.upcast_ref()) {
        dialog.set_focus(Some(&button));
    }
}

/// The dialog with its footer: where the form's mistakes and refusals are said, the cancel button and the one
/// button that sends (E1).
#[derive(Clone)]
struct Frame {
    dialog: adw::Dialog,
    page: adw::PreferencesPage,
    /// For a dialog that is as high as its groups (a negative height): they stand in this box, which does not
    /// scroll, in place of the page.
    body: Option<gtk::Box>,
    errors: adw::PreferencesGroup,
    error: gtk::Label,
    close: gtk::Button,
    primary: Option<gtk::Button>,
    spinner: gtk::Spinner,
    progress: gtk::Label,
    saving: Rc<Cell<bool>>,
}

impl Frame {
    /// `primary` is the label of the button that sends, or `None` for a dialog that only closes. `dirty` says
    /// whether the form holds edits, which are asked about before they are thrown away.
    fn new(
        language: Language,
        name: &str,
        title: &str,
        primary: Option<&str>,
        cancel: &str,
        height: i32,
        dirty: Option<Rc<dyn Fn() -> bool>>,
    ) -> Self {
        let words = Words(language);
        let page = adw::PreferencesPage::new();
        let error = gtk::Label::new(None);
        error.set_widget_name(&format!("{name}-error"));
        error.set_xalign(0.0);
        error.set_wrap(true);
        // So that the reason can be copied into a message asking for help.
        error.set_selectable(true);
        error.add_css_class("error");
        let errors = group(None);
        errors.add(&error);
        errors.set_visible(false);

        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        let progress = note(&words.get("mesh.edit.saving"));
        progress.set_visible(false);
        let running = if name == "mesh-edit" {
            "mesh.edit.saving"
        } else {
            "checkup.running"
        };
        spinner.update_property(&[gtk::accessible::Property::Label(&words.get(running))]);
        let close = gtk::Button::with_label(cancel);
        close.set_widget_name(&format!("{name}-cancel"));
        let primary = primary.map(|label| {
            let button = gtk::Button::with_label(label);
            button.set_widget_name(&format!("{name}-primary"));
            button.add_css_class("suggested-action");
            button
        });
        // The strongest at the end, the buttons 8 apart (O1, O2).
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        footer.set_halign(gtk::Align::End);
        footer.set_margin_top(12);
        footer.set_margin_bottom(12);
        footer.set_margin_start(12);
        footer.set_margin_end(12);
        let header = adw::HeaderBar::new();
        match &primary {
            Some(button) => {
                if name == "mesh-edit" {
                    footer.append(&progress);
                }
                footer.append(&spinner);
                footer.append(&close);
                footer.append(button);
            }
            // A dialog that only closes has the close button of its title bar and no footer: a second way to
            // close it would only repeat the first.
            None => header.pack_start(&spinner),
        }

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        let body = (height < 0).then(|| {
            // The margins and the gap of an AdwPreferencesPage.
            let body = gtk::Box::new(gtk::Orientation::Vertical, 32);
            body.set_margin_top(24);
            body.set_margin_bottom(24);
            body.set_margin_start(12);
            body.set_margin_end(12);
            body
        });
        match &body {
            Some(body) => view.set_content(Some(body)),
            None => view.set_content(Some(&page)),
        }
        // 编辑表单可滚动，拒绝原因须始终与保存按钮一同可见。
        if name == "mesh-edit" {
            errors.set_margin_start(12);
            errors.set_margin_end(12);
            view.add_bottom_bar(&errors);
        }
        if primary.is_some() {
            view.add_bottom_bar(&footer);
        }
        let dialog = adw::Dialog::new();
        dialog.set_title(title);
        dialog.set_content_width(WIDTH);
        dialog.set_content_height(height);
        dialog.set_child(Some(&view));
        if let Some(button) = &primary {
            dialog.set_default_widget(Some(button));
        }
        // Closing is asked about: the dialog does not close by itself, whatever closes it asks first.
        dialog.set_can_close(false);
        let cancel_button = close.downgrade();
        dialog.connect_close_attempt(move |dialog| {
            if cancel_button
                .upgrade()
                .is_some_and(|button| !button.is_sensitive())
            {
                return;
            }
            if dirty.as_ref().is_some_and(|dirty| dirty()) {
                discard(language, dialog);
            } else {
                dialog.force_close();
            }
        });
        close.connect_clicked({
            let dialog = dialog.clone();
            move |_| {
                dialog.close();
            }
        });
        Self {
            dialog,
            page,
            body,
            errors,
            error,
            close,
            primary,
            spinner,
            progress,
            saving: Rc::new(Cell::new(false)),
        }
    }

    /// Says a mistake or a refusal in the dialog, or nothing.
    fn say(&self, text: Option<&str>) {
        self.error.set_label(text.unwrap_or_default());
        self.errors.set_visible(text.is_some());
    }

    /// The change is out: the button waits for it, and its own spinner shows that (V3, V5).
    fn busy(&self, on: bool) {
        self.spinner.set_visible(on);
        self.spinner.set_spinning(on);
        if let Some(button) = &self.primary {
            button.set_sensitive(!on);
        }
    }

    /// Sends a change. A refusal is said in the dialog, which stays; a change that was taken closes it.
    fn send(&self, words: Words, submit: &Submit, change: Change) {
        let editing = matches!(&change, Change::Edit { .. });
        if editing && self.saving.replace(true) {
            return;
        }
        self.say(None);
        let progress = if editing {
            self.close.set_sensitive(false);
            self.page.set_sensitive(false);
            if let Some(button) = &self.primary {
                button.set_sensitive(false);
            }
            let frame = self.clone();
            Some(edit_progress(move |detailed| {
                frame.spinner.set_visible(true);
                frame.spinner.start();
                frame.progress.set_visible(detailed);
            }))
        } else {
            self.busy(true);
            None
        };
        let frame = self.clone();
        submit(
            change,
            Box::new(move |code| {
                let finish = move || frame.finish_send(words, code, editing);
                match progress {
                    Some(progress) => progress(Box::new(finish)),
                    None => finish(),
                }
            }),
        );
    }

    fn finish_send(&self, words: Words, code: Option<String>, editing: bool) {
        self.busy(false);
        if editing {
            self.saving.set(false);
            self.progress.set_visible(false);
            self.page.set_sensitive(true);
            self.close.set_sensitive(true);
        }
        match code.as_deref() {
            None => self.dialog.force_close(),
            Some("not_found") if editing => {
                self.say(Some(&words.get("mesh.failure.edit_switched")))
            }
            Some("other") if editing => self.say(Some(&words.get("mesh.failure.edit_save_failed"))),
            Some(code) => self.say(Some(&mesh::failure(&words, Some(code)))),
        }
    }

    /// Makes the groups the dialog shows: the ones of the form, then the place of the errors.
    fn fill(&self, groups: &[&adw::PreferencesGroup]) {
        match &self.body {
            Some(body) => {
                for group in groups {
                    body.append(*group);
                }
                body.append(&self.errors);
            }
            None => {
                for group in groups {
                    self.page.add(*group);
                }
                if self.errors.parent().is_none() {
                    self.page.add(&self.errors);
                }
            }
        }
    }
}

/// 放弃更改？ (C4): asked once when a form with edits is cancelled. 继续编辑 is the default; 放弃 is the destructive
/// one. Neither the form nor what was typed in it is touched by 继续编辑.
fn discard(language: Language, dialog: &adw::Dialog) {
    let text = |id: &str| client_strings::text(language, id);
    let question = adw::AlertDialog::new(
        Some(text("form.discard_title")),
        Some(text("form.discard_body")),
    );
    question.add_response(KEEP, text("action.keep_editing"));
    question.add_response(DISCARD, text("action.discard"));
    question.set_response_appearance(DISCARD, adw::ResponseAppearance::Destructive);
    question.set_default_response(Some(KEEP));
    question.set_close_response(KEEP);
    question.connect_response(None, {
        let dialog = dialog.clone();
        move |_, response| {
            if response == DISCARD {
                dialog.force_close();
            }
        }
    });
    question.present(Some(dialog));
}

/// A radio row: its title, and a check button that is the row's own activation.
fn radio_row(
    title: &str,
    name: &str,
    first: Option<&gtk::CheckButton>,
) -> (adw::ActionRow, gtk::CheckButton) {
    let row = adw::ActionRow::new();
    row.set_use_markup(false);
    row.set_title(title);
    row.set_widget_name(name);
    let check = gtk::CheckButton::new();
    if let Some(first) = first {
        check.set_group(Some(first));
    }
    check.set_valign(gtk::Align::Center);
    check.update_property(&[gtk::accessible::Property::Label(title)]);
    row.add_prefix(&check);
    row.set_activatable_widget(Some(&check));
    (row, check)
}

/// A box of text to type into, with the card around it that the rows have, and a name for a screen reader. At
/// most `limit` characters are kept.
fn text_box(name: &str, label: &str, limit: Option<usize>) -> (gtk::ScrolledWindow, gtk::TextView) {
    let view = gtk::TextView::new();
    view.set_widget_name(name);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(false);
    view.set_top_margin(8);
    view.set_bottom_margin(8);
    view.set_left_margin(12);
    view.set_right_margin(12);
    view.update_property(&[gtk::accessible::Property::Label(label)]);
    if let Some(limit) = limit {
        view.buffer().connect_changed(move |buffer| {
            if buffer.char_count() > limit as i32 {
                let mut start = buffer.iter_at_offset(limit as i32);
                let mut end = buffer.end_iter();
                buffer.delete(&mut start, &mut end);
            }
        });
    }
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_min_content_height(88);
    scroller.add_css_class("card");
    scroller.add_css_class("mesh-text-box");
    // The card's rounded corners clip the text view, which otherwise paints its own square background over them.
    scroller.set_overflow(gtk::Overflow::Hidden);
    scroller.set_child(Some(&view));
    (scroller, view)
}

fn typed(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

// ---------------------------------------------------------------------------------------------------------------

/// 申请变更: the target region (each with its median latency where one was measured), an optional reason, and the
/// line that says what a change does to the virtual address.
pub fn region(
    language: Language,
    targets: &[RegionTarget],
    preselected: Option<&str>,
    submit: Submit,
) -> adw::Dialog {
    let words = Words(language);
    let wanted = targets
        .iter()
        .position(|target| Some(target.code.as_str()) == preselected)
        .unwrap_or(0);
    let targets: Vec<RegionTarget> = targets.to_vec();

    let choices = group(Some(&words.get("mesh.region.target")));
    let mut checks: Vec<gtk::CheckButton> = Vec::new();
    for target in &targets {
        let name = region_name(&words, Some(target.code.as_str()));
        let (row, check) = radio_row(
            &name,
            &format!("mesh-region-target-{}", target.code),
            checks.first(),
        );
        if let Some(ms) = target.latency_ms {
            let latency = gtk::Label::new(Some(
                words.fmt("proxies.delay.ms", &[&ms.to_string()]).as_str(),
            ));
            latency.add_css_class("mesh-quiet");
            latency.add_css_class("numeric");
            latency.set_valign(gtk::Align::Center);
            row.add_suffix(&latency);
        }
        choices.add(&row);
        checks.push(check);
    }
    if let Some(check) = checks.get(wanted) {
        check.set_active(true);
    }
    if targets.is_empty() {
        let none = note(&words.get("mesh.region.no_targets"));
        none.set_widget_name("mesh-region-none");
        choices.add(&none);
    }
    let reason_title = words.get("mesh.region.reason_field");
    let reasons = group(Some(&reason_title));
    let (scroller, reason_view) = text_box(
        "mesh-region-reason",
        &reason_title,
        Some(mesh_own::MAX_REASON),
    );
    reasons.add(&scroller);
    let warning = group(None);
    let sentence = note(&words.get("mesh.region.warning"));
    sentence.set_widget_name("mesh-region-warning");
    warning.add(&sentence);

    let chosen = {
        let checks = checks.clone();
        move || checks.iter().position(|check| check.is_active())
    };
    let state = {
        let chosen = chosen.clone();
        let reason_view = reason_view.clone();
        move || format!("{:?}|{}", chosen(), typed(&reason_view))
    };
    let initial = state();
    let dirty: Rc<dyn Fn() -> bool> = Rc::new(move || state() != initial);
    let frame = Frame::new(
        language,
        "mesh-region",
        &words.get("mesh.region.request"),
        Some(&words.get("mesh.region.submit")),
        &words.get("action.cancel"),
        560,
        Some(dirty),
    );
    frame.fill(&[&choices, &reasons, &warning]);
    if targets.is_empty() {
        if let Some(button) = &frame.primary {
            button.set_sensitive(false);
        }
    }
    if let Some(button) = &frame.primary {
        button.connect_clicked({
            let frame = frame.clone();
            move |_| match chosen().and_then(|at| targets.get(at)) {
                Some(target) => frame.send(
                    words,
                    &submit,
                    Change::RequestRegion {
                        region: target.code.clone(),
                        reason: mesh_own::reason(&typed(&reason_view)),
                    },
                ),
                None => frame.say(Some(
                    mesh::failure(&words, Some("invalid_argument")).as_str(),
                )),
            }
        });
    }
    frame.dialog
}

/// 网络设置: whether internal domain names resolve (a switch, in effect at once), their suffix (kept with the
/// button of its row) and the default routing (in effect at once). A part the snapshot has no field for is not
/// offered. A refusal puts the control back as it was and is said in the dialog.
pub fn settings(language: Language, settings: &Settings, submit: Submit) -> adw::Dialog {
    let words = Words(language);
    let frame = Frame::new(
        language,
        "mesh-settings",
        &words.get("mesh.action.network_settings"),
        None,
        &words.get("action.close"),
        // The dialog is as high as its groups: no height is guessed, so nothing scrolls and nothing is left over.
        -1,
        None,
    );
    let mut groups: Vec<adw::PreferencesGroup> = Vec::new();
    // What the core has now: the controls go back to it when a change is refused.
    let enabled = Rc::new(Cell::new(settings.dns_enabled.unwrap_or(false)));
    let suffix = Rc::new(RefCell::new(
        settings
            .suffix
            .clone()
            .unwrap_or_else(|| Settings::DEFAULT_SUFFIX.to_owned()),
    ));
    let policy = Rc::new(RefCell::new(
        if settings.policy.as_deref() == Some("hops") {
            "hops"
        } else {
            "latency"
        }
        .to_owned(),
    ));
    // Set while the dialog puts a control back, so that this is not taken for the user's doing.
    let syncing = Rc::new(Cell::new(false));

    if settings.dns_enabled.is_some() {
        let domains = group(Some(&words.get("mesh.domain")));
        let toggle = adw::SwitchRow::new();
        toggle.set_widget_name("mesh-settings-dns");
        toggle.set_title(&markup(&words.get("mesh.settings.dns_enabled")));
        toggle.set_active(enabled.get());
        let field = adw::EntryRow::new();
        field.set_widget_name("mesh-settings-suffix");
        field.set_title(&markup(&words.get("mesh.settings.suffix")));
        field.set_text(&suffix.borrow());
        field.set_show_apply_button(true);
        domains.add(&toggle);
        domains.add(&field);

        toggle.connect_active_notify({
            let (frame, submit) = (frame.clone(), Rc::clone(&submit));
            let (enabled, suffix, syncing) =
                (Rc::clone(&enabled), Rc::clone(&suffix), Rc::clone(&syncing));
            move |toggle| {
                let wanted = toggle.is_active();
                if syncing.get() || wanted == enabled.get() {
                    return;
                }
                toggle.set_sensitive(false);
                frame.say(None);
                let change = Change::Dns {
                    enabled: wanted,
                    suffix: suffix.borrow().clone(),
                };
                let (toggle, frame2) = (toggle.clone(), frame.clone());
                let (enabled, syncing) = (Rc::clone(&enabled), Rc::clone(&syncing));
                submit(
                    change,
                    Box::new(move |code| {
                        match code {
                            None => enabled.set(wanted),
                            Some(code) => {
                                frame2
                                    .say(Some(mesh::failure(&words, Some(code.as_str())).as_str()));
                                syncing.set(true);
                                toggle.set_active(enabled.get());
                                syncing.set(false);
                            }
                        }
                        toggle.set_sensitive(true);
                    }),
                );
            }
        });
        field.connect_apply({
            let (frame, submit) = (frame.clone(), Rc::clone(&submit));
            let (enabled, suffix) = (Rc::clone(&enabled), Rc::clone(&suffix));
            move |field| {
                let wanted = field.text().trim().to_owned();
                frame.say(None);
                if wanted == *suffix.borrow() {
                    return;
                }
                if !Settings::valid_suffix(&wanted) {
                    frame.say(Some(words.get("mesh.settings.suffix_invalid").as_str()));
                    return;
                }
                field.set_sensitive(false);
                let (field, frame2, suffix) = (field.clone(), frame.clone(), Rc::clone(&suffix));
                submit(
                    Change::Dns {
                        enabled: enabled.get(),
                        suffix: wanted.clone(),
                    },
                    Box::new(move |code| {
                        match code {
                            None => *suffix.borrow_mut() = wanted,
                            Some(code) => {
                                frame2
                                    .say(Some(mesh::failure(&words, Some(code.as_str())).as_str()));
                            }
                        }
                        field.set_sensitive(true);
                    }),
                );
            }
        });
        groups.push(domains);
    }

    if let Some(sentence_key) =
        crate::mesh::read_only_note(settings.device_managed, settings.not_saved)
            .filter(|_| settings.policy.is_some())
    {
        // Device-managed: the routing as text and the one sentence that says why it is not a choice.
        let routing = group(Some(&words.get("mesh.paths.default")));
        let row = adw::ActionRow::new();
        row.set_use_markup(false);
        row.set_title(&words.get("mesh.paths.policy"));
        row.set_subtitle(&words.get(&format!("mesh.policy.{}", policy.borrow())));
        row.set_widget_name("mesh-settings-policy-managed");
        routing.add(&row);
        let sentence = note(&words.get(sentence_key));
        sentence.set_widget_name("mesh-settings-managed-note");
        routing.add(&sentence);
        groups.push(routing);
    } else if settings.policy.is_some() {
        let routing = group(Some(&words.get("mesh.paths.default")));
        let mut checks: Vec<(&'static str, gtk::CheckButton)> = Vec::new();
        for value in ["latency", "hops"] {
            let (row, check) = radio_row(
                &words.get(&format!("mesh.policy.{value}")),
                &format!("mesh-settings-policy-{value}"),
                checks.first().map(|(_, check)| check),
            );
            routing.add(&row);
            checks.push((value, check));
        }
        for (value, check) in &checks {
            check.set_active(*value == policy.borrow().as_str());
        }
        let all: Vec<(&'static str, gtk::CheckButton)> = checks.clone();
        for (value, check) in &checks {
            let value = *value;
            check.connect_toggled({
                let (frame, submit) = (frame.clone(), Rc::clone(&submit));
                let (policy, syncing, all) = (Rc::clone(&policy), Rc::clone(&syncing), all.clone());
                let routing = routing.clone();
                move |check| {
                    if !check.is_active() || syncing.get() || *policy.borrow() == value {
                        return;
                    }
                    routing.set_sensitive(false);
                    frame.say(None);
                    let (frame2, policy, syncing, all, routing) = (
                        frame.clone(),
                        Rc::clone(&policy),
                        Rc::clone(&syncing),
                        all.clone(),
                        routing.clone(),
                    );
                    submit(
                        Change::Policy(value.to_owned()),
                        Box::new(move |code| {
                            match code {
                                None => *policy.borrow_mut() = value.to_owned(),
                                Some(code) => {
                                    frame2.say(Some(
                                        mesh::failure(&words, Some(code.as_str())).as_str(),
                                    ));
                                    syncing.set(true);
                                    for (known, check) in &all {
                                        check.set_active(*known == policy.borrow().as_str());
                                    }
                                    syncing.set(false);
                                }
                            }
                            routing.set_sensitive(true);
                        }),
                    );
                }
            });
        }
        groups.push(routing);
    }

    if settings.dns_enabled.is_none() && settings.policy.is_none() {
        let none = group(None);
        // With no engine running nothing was refused: the settings wait for it.
        let sentence = note(&words.get(if settings.engine_running {
            "mesh.failure.unsupported"
        } else {
            "mesh.settings.offline"
        }));
        sentence.set_widget_name("mesh-settings-none");
        none.add(&sentence);
        groups.push(none);
    }
    let refs: Vec<&adw::PreferencesGroup> = groups.iter().collect();
    frame.fill(&refs);
    frame.dialog
}

/// 添加网络 (`prefill` is `None`) and 编辑网络 (the saved values, and whether the listening port is shown): name, secret,
/// peers, virtual address, listening port and encryption, the same controls for both. The region is the network's to
/// assign. `taken` are the names a new network cannot have: the saved ones; an edit keeps the name it opened with.
pub fn network(
    language: Language,
    taken: Vec<String>,
    prefill: Option<(NetworkForm, bool)>,
    submit: Submit,
) -> adw::Dialog {
    let words = Words(language);
    let editing = prefill.is_some();

    let name = adw::EntryRow::new();
    name.set_widget_name("mesh-add-name");
    name.set_title(&markup(&words.get("mesh.add.name")));
    let secret = adw::PasswordEntryRow::new();
    secret.set_widget_name("mesh-add-secret");
    secret.set_title(&markup(&words.get("mesh.add.secret")));
    let identity = group(None);
    identity.add(&name);
    identity.add(&secret);

    let peers_group = group(Some(&words.get("mesh.add.peers")));
    peers_group.set_description(Some(&markup(&words.get("mesh.add.peers_hint"))));
    let (scroller, peers) = text_box("mesh-add-peers", &words.get("mesh.add.peers"), None);
    peers_group.add(&scroller);

    let address = adw::EntryRow::new();
    address.set_widget_name("mesh-add-address");
    address.set_title(&markup(&words.get("mesh.address")));
    // The note is a row of the same card, under the field: outside the card it read as a field of its own.
    let address_group = group(None);
    address_group.add(&address);
    let hint = adw::ActionRow::new();
    hint.set_widget_name("mesh-add-address-hint");
    hint.set_title(&markup(&words.get("mesh.add.address_hint")));
    hint.set_activatable(false);
    hint.set_selectable(false);
    hint.add_css_class("mesh-quiet");
    address_group.add(&hint);
    // The listening port (Linux only) is one more row of the same card, so the form keeps fitting the dialog: empty
    // keeps the core's default, which its title says.
    let listen = adw::EntryRow::new();
    listen.set_widget_name("mesh-add-listen");
    let port_label = words.get(if editing {
        "mesh.edit.listen"
    } else {
        "mesh.add.listen"
    });
    listen.set_title(&markup(&port_label));
    listen
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(port_label.as_str())]);
    listen.set_input_purpose(gtk::InputPurpose::Digits);
    address_group.add(&listen);

    // Forward secrecy or the standard mode: two ways, one chosen by the user. Neither radio is active at first.
    let security = group(Some(&words.get("mesh.security")));
    let (secure_row, secure) = radio_row(
        &words.get("mesh.security.forward_secrecy"),
        "mesh-add-security-forward-secrecy",
        None,
    );
    let (standard_row, standard) = radio_row(
        &words.get("mesh.add.standard"),
        "mesh-add-security-standard",
        Some(&secure),
    );
    security.add(&secure_row);
    security.add(&standard_row);
    standard.connect_toggled({
        let security = security.clone();
        move |standard| {
            let note = standard
                .is_active()
                .then(|| markup(&words.get("mesh.add.standard_note")));
            security.set_description(note.as_deref());
        }
    });

    if let Some((saved, show_listen)) = prefill {
        identity.set_description(Some(&markup(&words.get("mesh.edit.keep_secret"))));
        address_group.set_description(Some(&markup(&words.get("mesh.edit.reconnect"))));
        name.set_text(&saved.name);
        name.set_editable(false);
        peers.buffer().set_text(&saved.peers);
        address.set_text(&saved.address);
        listen.set_text(&saved.listen);
        listen.set_visible(show_listen);
        standard.set_active(saved.standard == Some(true));
        secure.set_active(saved.standard == Some(false));
        crate::optical::centre_preference_rows(&[&identity, &address_group, &security]);
    }
    let form = {
        let (name, secret, address, listen, peers, secure, standard) = (
            name.clone(),
            secret.clone(),
            address.clone(),
            listen.clone(),
            peers.clone(),
            secure.clone(),
            standard.clone(),
        );
        move || NetworkForm {
            name: name.text().to_string(),
            secret: secret.text().to_string(),
            peers: typed(&peers),
            address: address.text().to_string(),
            listen: listen.text().to_string(),
            standard: if standard.is_active() {
                Some(true)
            } else if secure.is_active() {
                Some(false)
            } else {
                None
            },
        }
    };
    let initial = form();
    let dirty: Rc<dyn Fn() -> bool> = {
        let form = form.clone();
        let initial = initial.clone();
        Rc::new(move || {
            let current = form();
            if editing {
                current.review(Some(&initial))["changed"] == true
            } else {
                current != initial
            }
        })
    };
    let (id, title, action, height) = if editing {
        (
            "mesh-edit",
            words.fmt("mesh.edit.title", &[&initial.name]),
            "action.save",
            820,
        )
    } else {
        ("mesh-add", words.get("mesh.network.add"), "mesh.join", -1)
    };
    let frame = Frame::new(
        language,
        id,
        &title,
        Some(&words.get(action)),
        &words.get("action.cancel"),
        // As high as its groups, like the settings: a guessed height left the second encryption choice under the
        // footer once the listening port row was added. The edit form scrolls, so it has a height of its own.
        height,
        Some(dirty.clone()),
    );
    frame.fill(&[&identity, &peers_group, &address_group, &security]);
    // The form joins only when the kernel takes it: the button stays off until every field is valid. The address is the
    // field that can be the last one wrong, so its problem is said at once, and so is the encryption mode left unchosen;
    // the others are said on pressing the button. An edit is saved only when it changes something.
    if let Some(button) = &frame.primary {
        let refresh: Rc<dyn Fn()> = Rc::new({
            let (button, form, frame) = (button.clone(), form.clone(), frame.clone());
            let initial = initial.clone();
            move || {
                if frame.saving.get() {
                    return;
                }
                let current = form();
                let review = current.review(editing.then_some(&initial));
                let problem = current.problem_with_review(editing, &review);
                button.set_sensitive(
                    problem.is_none() && review["changed"] == true && !frame.spinner.is_visible(),
                );
                match problem {
                    Some(problem) if editing => {
                        frame.say(Some(&NetworkForm::problem_text(&words, &problem)))
                    }
                    Some(
                        problem @ (mesh_own::FormProblem::AddressMissing
                        | mesh_own::FormProblem::Address
                        | mesh_own::FormProblem::EncryptionMissing),
                    ) => frame.say(Some(NetworkForm::problem_text(&words, &problem).as_str())),
                    _ => frame.say(None),
                }
            }
        });
        for entry in [
            name.upcast_ref::<gtk::Editable>(),
            secret.upcast_ref::<gtk::Editable>(),
            address.upcast_ref::<gtk::Editable>(),
            listen.upcast_ref::<gtk::Editable>(),
        ] {
            let refresh = refresh.clone();
            entry.connect_changed(move |_| refresh());
        }
        let again = refresh.clone();
        peers.buffer().connect_changed(move |_| again());
        for radio in [&secure, &standard] {
            let again = refresh.clone();
            radio.connect_toggled(move |_| again());
        }
        refresh();
    }
    if let Some(button) = &frame.primary {
        button.connect_clicked({
            let frame = frame.clone();
            move |_| {
                if frame.saving.get() {
                    return;
                }
                let form = form();
                if let Some(problem) = form.problem_for(editing) {
                    frame.say(Some(NetworkForm::problem_text(&words, &problem).as_str()));
                    return;
                }
                if editing {
                    if !dirty() {
                        return;
                    }
                    return frame.send(
                        words,
                        &submit,
                        Change::Edit {
                            current: form,
                            initial: initial.clone(),
                        },
                    );
                }
                if taken.iter().any(|known| known == form.trimmed_name()) {
                    frame.say(Some(words.get("mesh.add.taken").as_str()));
                    return;
                }
                match form.config() {
                    Some(config) => frame.send(words, &submit, Change::Save(config)),
                    None => frame.say(Some(words.get("mesh.add.failed").as_str())),
                }
            }
        });
    }
    frame.dialog
}

/// What the editor of a path holds while it is open.
struct PathState {
    is_member: bool,
    target: String,
    via: Vec<String>,
}

/// The editor of a path: everything it draws again when something changes.
struct Editor {
    words: Words,
    forms: Forms,
    state: RefCell<PathState>,
    /// Set while the editor puts a control right, so that this is not taken for the user's doing.
    filling: Cell<bool>,
    target: adw::ComboRow,
    advertiser: gtk::Label,
    waypoints: gtk::ListBox,
    add_waypoint: gtk::Button,
    preview: gtk::Label,
}

impl Editor {
    fn draft(&self) -> PathDraft {
        let state = self.state.borrow();
        PathDraft {
            is_member: state.is_member,
            target: state.target.clone(),
            via: state.via.clone(),
        }
    }

    fn key(&self) -> String {
        let state = self.state.borrow();
        format!(
            "{}|{}|{}",
            state.is_member,
            state.target,
            state.via.join(",")
        )
    }

    /// The choices of the target box: the members, or the subnets that have a route.
    fn fill_targets(&self) {
        self.filling.set(true);
        let state = self.state.borrow();
        let (names, at): (Vec<String>, Option<usize>) = if state.is_member {
            (
                self.forms
                    .path_members
                    .iter()
                    .map(|member| member.name.clone())
                    .collect(),
                self.forms
                    .path_members
                    .iter()
                    .position(|member| member.id == state.target),
            )
        } else {
            (
                self.forms
                    .path_subnets
                    .iter()
                    .map(|subnet| subnet.display.clone())
                    .collect(),
                self.forms
                    .path_subnets
                    .iter()
                    .position(|subnet| subnet.cidr == state.target),
            )
        };
        drop(state);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.target.set_model(Some(&gtk::StringList::new(&refs)));
        self.target
            .set_selected(at.map_or(gtk::INVALID_LIST_POSITION, |at| at as u32));
        self.filling.set(false);
        self.show_advertiser();
    }

    /// A path to a subnet says who advertises it.
    fn show_advertiser(&self) {
        let state = self.state.borrow();
        let who = if state.is_member {
            None
        } else {
            self.forms
                .path_subnets
                .iter()
                .find(|subnet| subnet.cidr == state.target)
                .and_then(|subnet| subnet.advertiser.clone())
        };
        self.advertiser
            .set_label(&who.as_deref().map_or_else(String::new, |who| {
                self.words.fmt("mesh.path.advertiser", &[who])
            }));
        self.advertiser.set_visible(who.is_some());
    }

    fn update_preview(&self) {
        self.preview.set_label(&mesh_own::path_preview(
            &self.words,
            &self.draft(),
            &self.forms.path_members,
        ));
    }

    /// The rows of the waypoints (a member each, with its place in the order), and the line of the path.
    fn rebuild(self: &Rc<Self>) {
        while let Some(row) = self.waypoints.first_child() {
            self.waypoints.remove(&row);
        }
        let (via, target) = {
            let state = self.state.borrow();
            (state.via.clone(), state.target.clone())
        };
        let choices: Vec<&mesh_own::PathMember> = self
            .forms
            .path_members
            .iter()
            .filter(|member| member.id != target)
            .collect();
        let names: Vec<&str> = choices.iter().map(|member| member.name.as_str()).collect();
        for (at, id) in via.iter().enumerate() {
            let row = adw::ComboRow::new();
            let title = format!("{} {}", self.words.get("mesh.path.waypoints"), at + 1);
            row.set_title(&markup(&title));
            row.set_widget_name(&format!("mesh-path-waypoint-{at}"));
            row.add_css_class("mesh-combo");
            row.set_model(Some(&gtk::StringList::new(&names)));
            row.set_selected(
                choices
                    .iter()
                    .position(|member| &member.id == id)
                    .map_or(gtk::INVALID_LIST_POSITION, |place| place as u32),
            );
            let ids: Vec<String> = choices.iter().map(|member| member.id.clone()).collect();
            row.connect_selected_notify({
                let editor = Rc::downgrade(self);
                move |row| {
                    let Some(editor) = editor.upgrade() else {
                        return;
                    };
                    if let Some(chosen) = ids.get(row.selected() as usize) {
                        let changed = {
                            let mut state = editor.state.borrow_mut();
                            match state.via.get_mut(at) {
                                Some(slot) if slot != chosen => {
                                    *slot = chosen.clone();
                                    true
                                }
                                _ => false,
                            }
                        };
                        if changed {
                            editor.update_preview();
                        }
                    }
                }
            });
            row.add_suffix(&self.tool(
                "go-up-symbolic",
                &self.words.get("mesh.path.up"),
                &format!("mesh-path-up-{at}"),
                at > 0,
                move |editor| editor.state.borrow_mut().via.swap(at, at - 1),
            ));
            row.add_suffix(&self.tool(
                "go-down-symbolic",
                &self.words.get("mesh.path.down"),
                &format!("mesh-path-down-{at}"),
                at + 1 < via.len(),
                move |editor| editor.state.borrow_mut().via.swap(at, at + 1),
            ));
            row.add_suffix(&self.tool(
                "list-remove-symbolic",
                &self.words.get("mesh.path.waypoint_remove"),
                &format!("mesh-path-remove-{at}"),
                true,
                move |editor| {
                    editor.state.borrow_mut().via.remove(at);
                },
            ));
            self.waypoints.append(&row);
        }
        self.waypoints.set_visible(!via.is_empty());
        let free = choices.iter().any(|member| !via.contains(&member.id));
        self.add_waypoint
            .set_sensitive(via.len() < mesh_own::MAX_WAYPOINTS && free);
        self.update_preview();
    }

    /// One icon button of a waypoint's row: a name for a screen reader and a tip (A9).
    fn tool(
        self: &Rc<Self>,
        icon: &str,
        name: &str,
        widget: &str,
        enabled: bool,
        press: impl Fn(&Editor) + 'static,
    ) -> gtk::Button {
        let button = gtk::Button::from_icon_name(icon);
        button.set_widget_name(widget);
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        button.set_sensitive(enabled);
        button.set_tooltip_text(Some(name));
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        let editor = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(editor) = editor.upgrade() {
                press(editor.as_ref());
                // The rows are made again after the signal has been handled: this button goes away with them.
                let editor = Rc::downgrade(&editor);
                glib::idle_add_local_once(move || {
                    if let Some(editor) = editor.upgrade() {
                        editor.rebuild();
                    }
                });
            }
        });
        button
    }
}

/// 添加自定义路径 and 编辑路径: the kind of target, the target, the waypoints in order (up to six) and the path they
/// make, this device first. A path to a subnet says who advertises it. `editing` is the path that is changed, or
/// `None` for a new one.
pub fn path(
    language: Language,
    forms: &Forms,
    editing: Option<&PathSlot>,
    submit: Submit,
) -> adw::Dialog {
    let words = Words(language);
    let replaced = editing.map(|slot| slot.id.clone());
    let (member_row, member_check) = radio_row(
        &words.get("mesh.view.members"),
        "mesh-path-kind-member",
        None,
    );
    let (subnet_row, subnet_check) = radio_row(
        &words.get("mesh.view.subnets"),
        "mesh-path-kind-subnet",
        Some(&member_check),
    );
    let is_member = editing.is_none_or(|slot| slot.draft.is_member);
    if is_member {
        member_check.set_active(true);
    } else {
        subnet_check.set_active(true);
    }
    let target = adw::ComboRow::new();
    target.set_widget_name("mesh-path-target");
    target.add_css_class("mesh-combo");
    target.set_title(&markup(&words.get("mesh.column.target")));
    let advertiser = note("");
    advertiser.set_widget_name("mesh-path-advertiser");
    advertiser.set_visible(false);
    let waypoints = gtk::ListBox::new();
    waypoints.set_selection_mode(gtk::SelectionMode::None);
    waypoints.add_css_class("boxed-list");
    waypoints.set_widget_name("mesh-path-waypoints");
    let add_waypoint = gtk::Button::with_label(&words.get("mesh.path.waypoint_add"));
    add_waypoint.set_widget_name("mesh-path-add-waypoint");
    add_waypoint.set_halign(gtk::Align::Start);
    let preview = gtk::Label::new(None);
    preview.set_widget_name("mesh-path-preview");
    preview.set_xalign(0.0);
    preview.set_wrap(true);
    preview.set_selectable(true);

    let editor = Rc::new(Editor {
        words,
        forms: forms.clone(),
        state: RefCell::new(PathState {
            is_member,
            target: editing
                .map(|slot| slot.draft.target.clone())
                .unwrap_or_default(),
            via: editing
                .map(|slot| slot.draft.via.clone())
                .unwrap_or_default(),
        }),
        filling: Cell::new(false),
        target: target.clone(),
        advertiser: advertiser.clone(),
        waypoints: waypoints.clone(),
        add_waypoint: add_waypoint.clone(),
        preview: preview.clone(),
    });

    let kind = group(Some(&words.get("mesh.path.target_kind")));
    kind.add(&member_row);
    kind.add(&subnet_row);
    let choose = group(None);
    choose.add(&target);
    choose.add(&advertiser);
    let via = group(Some(&words.get("mesh.path.waypoints")));
    via.add(&waypoints);
    via.add(&add_waypoint);
    let made = group(Some(&words.get("mesh.path.preview")));
    made.add(&preview);

    let initial = editor.key();
    let dirty: Rc<dyn Fn() -> bool> = {
        let editor = Rc::clone(&editor);
        Rc::new(move || editor.key() != initial)
    };
    let frame = Frame::new(
        language,
        "mesh-path",
        &words.get(if editing.is_some() {
            "mesh.path.edit"
        } else {
            "mesh.path.add"
        }),
        Some(&words.get("action.save")),
        &words.get("action.cancel"),
        640,
        Some(dirty),
    );
    frame.fill(&[&kind, &choose, &via, &made]);

    editor.fill_targets();
    editor.rebuild();

    // The kind of target changed: another list to choose from.
    for (check, member) in [(&member_check, true), (&subnet_check, false)] {
        check.connect_toggled({
            let editor = Rc::downgrade(&editor);
            move |check| {
                let Some(editor) = editor.upgrade() else {
                    return;
                };
                if !check.is_active()
                    || editor.filling.get()
                    || editor.state.borrow().is_member == member
                {
                    return;
                }
                {
                    let mut state = editor.state.borrow_mut();
                    state.is_member = member;
                    state.target.clear();
                }
                editor.fill_targets();
                editor.rebuild();
            }
        });
    }
    target.connect_selected_notify({
        let editor = Rc::downgrade(&editor);
        move |row| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            if editor.filling.get() {
                return;
            }
            let at = row.selected() as usize;
            let chosen = {
                let state = editor.state.borrow();
                if state.is_member {
                    editor
                        .forms
                        .path_members
                        .get(at)
                        .map(|member| member.id.clone())
                } else {
                    editor
                        .forms
                        .path_subnets
                        .get(at)
                        .map(|subnet| subnet.cidr.clone())
                }
            };
            if let Some(chosen) = chosen {
                {
                    let mut state = editor.state.borrow_mut();
                    // The target is not a waypoint of its own path.
                    state.via.retain(|id| *id != chosen);
                    state.target = chosen;
                }
                editor.show_advertiser();
                editor.rebuild();
            }
        }
    });
    add_waypoint.connect_clicked({
        let editor = Rc::downgrade(&editor);
        move |_| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            let free = {
                let state = editor.state.borrow();
                editor
                    .forms
                    .path_members
                    .iter()
                    .find(|member| member.id != state.target && !state.via.contains(&member.id))
                    .map(|member| member.id.clone())
            };
            if let Some(free) = free {
                if editor.state.borrow().via.len() < mesh_own::MAX_WAYPOINTS {
                    editor.state.borrow_mut().via.push(free);
                    editor.rebuild();
                }
            }
        }
    });
    if let Some(button) = &frame.primary {
        button.connect_clicked({
            let frame = frame.clone();
            let editor = Rc::clone(&editor);
            move |_| {
                let draft = editor.draft();
                if let Some(problem) = mesh_own::path_problem(&draft) {
                    frame.say(Some(mesh_own::path_problem_text(&words, problem).as_str()));
                    return;
                }
                frame.send(
                    words,
                    &submit,
                    Change::Paths {
                        remove: replaced.clone(),
                        add: Some(draft),
                    },
                );
            }
        });
    }
    frame.dialog
}

/// 移除网络: the platform's own question; it names the network and the button repeats the verb (D2), with no name to
/// type. Cancel is the answer that is ready (D6), and the confirming button is the destructive one (E4). `removed` is
/// told what came of the removal: the reason the core refused it, or `None`.
pub fn remove(
    language: Language,
    name: &str,
    submit: Submit,
    removed: Rc<dyn Fn(Option<String>)>,
) -> adw::AlertDialog {
    let words = Words(language);
    let heading = words.fmt("mesh.network.remove_title", &[name]);
    let body = words.get("mesh.network.remove_body");
    let question = adw::AlertDialog::new(Some(heading.as_str()), Some(body.as_str()));
    question.set_widget_name("mesh-remove");
    question.add_response(CANCEL, &words.get("action.cancel"));
    question.add_response(REMOVE, &words.get("mesh.network.remove"));
    question.set_response_appearance(REMOVE, adw::ResponseAppearance::Destructive);
    // Enter does not remove anything: the answer that is ready is the harmless one.
    question.set_default_response(Some(CANCEL));
    question.set_close_response(CANCEL);
    let wanted = name.to_owned();
    question.connect_response(None, move |_, response| {
        if response == REMOVE {
            let removed = Rc::clone(&removed);
            submit(
                Change::Remove(wanted.clone()),
                Box::new(move |code| removed(code)),
            );
        }
    });
    question
}

#[cfg(test)]
mod tests;
