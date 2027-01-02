//! 受管接入: joining with a credential of the control panel, leaving, and the native protocol switch of each managed
//! network. The dialog asks the core what it shows (`mesh_device`, `mesh_native`, then `view.mesh_managed`), again
//! every two seconds while it is open; the credential is only ever sent, never kept or shown.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use serde_json::{json, Value};

use super::{edit_progress, group, note, Frame};
use crate::mesh::managed::{self, ManagedShown, NetworkShown};
use crate::mesh::Words;
use crate::mesh_own::{Outcome, Request};
use crate::mesh_page::Dispatch;
use crate::Language;

const EVERY: Duration = Duration::from_secs(2);

fn request(command: &'static str, args: Value, changes: bool) -> Request {
    Request {
        command,
        args,
        changes,
    }
}

/// Asks what the dialog shows; `None` where the entry is not shown (an older service, any error, no capability).
pub struct Ask;

impl Ask {
    pub fn managed(
        words: Words,
        send: &Dispatch,
        answered: impl FnOnce(Option<ManagedShown>) + 'static,
    ) {
        let next = Rc::clone(send);
        send(
            request("mesh_device", json!({}), false),
            Box::new(move |device: Outcome| {
                if device.code.is_some() {
                    return answered(None);
                }
                let last = Rc::clone(&next);
                next(
                    request("mesh_native", json!({}), false),
                    Box::new(move |native: Outcome| {
                        let native = match native.code {
                            None => native.answer,
                            Some(_) => Value::Null,
                        };
                        let args = json!({ "device": device.answer, "native": native });
                        last(
                            request("view.mesh_managed", args, false),
                            Box::new(move |view: Outcome| {
                                answered(match view.code {
                                    None => managed::managed(&words, &view.answer),
                                    Some(_) => None,
                                });
                            }),
                        );
                    }),
                );
            }),
        );
    }
}

struct State {
    words: Words,
    frame: Frame,
    send: Dispatch,
    /// What was drawn last: nothing yet, or the answer, which is `None` after an error.
    shown: RefCell<Option<Option<ManagedShown>>>,
    /// The groups on the page, taken off before it is drawn again.
    drawn: RefCell<Vec<adw::PreferencesGroup>>,
    /// The fields of the join form, kept over a redraw of the same form.
    control: adw::EntryRow,
    credential: adw::PasswordEntryRow,
}

/// The dialog over the mesh page.
pub fn managed(language: Language, send: Dispatch) -> adw::Dialog {
    let words = Words(language);
    let control = adw::EntryRow::new();
    control.set_widget_name("mesh-managed-control");
    control.set_title(&words.get("mesh.managed.control"));
    let credential = adw::PasswordEntryRow::new();
    credential.set_widget_name("mesh-managed-credential");
    credential.set_title(&words.get("mesh.managed.credential"));
    // A credential that was typed and not sent is asked about before it is thrown away.
    let typed = credential.clone();
    let frame = Frame::new(
        language,
        "mesh-managed",
        &words.get("mesh.managed.title"),
        None,
        &words.get("action.close"),
        560,
        Some(Rc::new(move || !typed.text().is_empty())),
    );
    let dialog = frame.dialog.clone();
    let state = Rc::new(State {
        words,
        frame,
        send,
        shown: RefCell::new(None),
        drawn: RefCell::new(Vec::new()),
        control,
        credential,
    });
    // Enter in a field joins.
    let weak = Rc::downgrade(&state);
    state.control.connect_entry_activated(move |_| {
        if let Some(state) = weak.upgrade() {
            State::join(&state);
        }
    });
    let weak = Rc::downgrade(&state);
    state.credential.connect_entry_activated(move |_| {
        if let Some(state) = weak.upgrade() {
            State::join(&state);
        }
    });
    State::reload(&state);
    // The dialog owns the state; the timer only looks at it while it is there.
    let weak = Rc::downgrade(&state);
    glib::timeout_add_local(EVERY, move || match weak.upgrade() {
        Some(state) => {
            State::reload(&state);
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
    let held = RefCell::new(Some(state));
    dialog.connect_closed(move |_| {
        let state = held.borrow_mut().take();
        if let Some(state) = state {
            state.credential.set_text("");
        }
    });
    dialog
}

impl State {
    fn reload(state: &Rc<State>) {
        let weak = Rc::downgrade(state);
        Ask::managed(state.words, &state.send, move |shown| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            // Drawn again only when it says something else, so that what is being typed stays.
            let same = state.shown.borrow().as_ref() == Some(&shown);
            if !same {
                state.shown.replace(Some(shown));
                State::draw(&state);
            }
        });
    }

    /// Sends a command that changes the device; a refusal is said in the dialog.
    fn change(state: &Rc<State>, command: &'static str, args: Value) {
        state.frame.say(None);
        state.frame.dialog.set_sensitive(false);
        let frame = state.frame.clone();
        // The spinner comes after 300 ms and then stays for at least 400 (M15).
        let finish = edit_progress(move |_| frame.busy(true));
        let weak = Rc::downgrade(state);
        (state.send)(
            request(command, args, true),
            Box::new(move |outcome: Outcome| {
                finish(Box::new(move || {
                    if let Some(state) = weak.upgrade() {
                        State::changed(&state, outcome.code);
                    }
                }));
            }),
        );
    }

    fn changed(state: &Rc<State>, code: Option<String>) {
        state.frame.busy(false);
        state.frame.dialog.set_sensitive(true);
        match code {
            Some(code) => state
                .frame
                .say(Some(&managed::refusal(&state.words, &code))),
            None => state.credential.set_text(""),
        }
        // Also after a refusal: a switch goes back to where the core has it.
        state.shown.replace(None);
        State::reload(state);
    }

    fn join(state: &Rc<State>) {
        let args = json!({
            "control": state.control.text().trim(),
            "credential": state.credential.text().trim(),
        });
        State::change(state, "mesh_device_enroll", args);
    }

    /// The question before a change that cannot be undone, or that leaves a network.
    fn confirm(
        state: &Rc<State>,
        title: &str,
        message: &str,
        accept: &str,
        command: &'static str,
        args: Value,
    ) {
        let question = adw::AlertDialog::new(Some(title), Some(message));
        question.set_widget_name("mesh-managed-confirm");
        question.add_response("cancel", &state.words.get("action.cancel"));
        question.add_response("accept", accept);
        question.set_response_appearance("accept", adw::ResponseAppearance::Destructive);
        question.set_default_response(Some("cancel"));
        question.set_close_response("cancel");
        let weak = Rc::downgrade(state);
        question.connect_response(None, move |_, response| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            if response == "accept" {
                State::change(&state, command, args.clone());
            } else {
                // A switch that asked goes back to where it was.
                State::draw(&state);
            }
        });
        question.present(Some(&state.frame.dialog));
    }

    fn draw(state: &Rc<State>) {
        let drawn = state.drawn.take();
        for old in drawn {
            for row in [
                state.control.upcast_ref::<gtk::Widget>(),
                state.credential.upcast_ref::<gtk::Widget>(),
            ] {
                if row.is_ancestor(&old) {
                    old.remove(row);
                }
            }
            state.frame.page.remove(&old);
        }
        let shown = state.shown.borrow().clone().flatten();
        let groups = match &shown {
            Some(shown) => State::groups(state, shown),
            None => {
                let failed = group(None);
                failed.add(&note(&state.words.get("mesh.managed.error.other")));
                vec![failed]
            }
        };
        // The place of the errors stays last.
        if state.frame.errors.parent().is_some() {
            state.frame.page.remove(&state.frame.errors);
        }
        for group in &groups {
            state.frame.page.add(group);
        }
        state.frame.page.add(&state.frame.errors);
        state.drawn.replace(groups);
    }

    fn groups(state: &Rc<State>, shown: &ManagedShown) -> Vec<adw::PreferencesGroup> {
        let words = state.words;
        // A group draws its rows above anything else it holds, so the explanation has a group of its own.
        let about = group(None);
        about.add(&note(&words.get("mesh.managed.note")));
        let head = group(None);
        let status = adw::ActionRow::new();
        status.set_widget_name("mesh-managed-status");
        status.set_use_markup(false);
        status.set_title(&shown.status);
        status.set_subtitle(&shown.notes.join("\n"));
        head.add(&status);
        if let Some(control) = shown.control.as_deref().filter(|_| !shown.can_join) {
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            row.set_title(&words.get("mesh.managed.control"));
            row.set_subtitle(control);
            head.add(&row);
        }
        let mut groups = vec![about, head];
        if shown.can_join {
            groups.push(State::form(state, shown.control.as_deref()));
        } else {
            state.credential.set_text("");
        }
        for (place, network) in shown.networks.iter().enumerate() {
            let title = (place == 0).then(|| words.get("mesh.managed.networks"));
            groups.push(State::network(state, title.as_deref(), network));
        }
        if shown.can_leave || shown.can_reset {
            groups.push(State::endings(state, shown));
        }
        groups
    }

    /// The form that joins, with the address of the last time filled in.
    fn form(state: &Rc<State>, control: Option<&str>) -> adw::PreferencesGroup {
        let form = group(None);
        if state.control.text().is_empty() {
            state.control.set_text(control.unwrap_or_default());
        }
        form.add(&state.control);
        form.add(&state.credential);
        let join = gtk::Button::with_label(&state.words.get("mesh.managed.join"));
        join.set_widget_name("mesh-managed-join");
        join.add_css_class("suggested-action");
        join.set_halign(gtk::Align::End);
        join.set_margin_top(12);
        let weak = Rc::downgrade(state);
        join.connect_clicked(move |_| {
            if let Some(state) = weak.upgrade() {
                State::join(&state);
            }
        });
        form.add(&join);
        form
    }

    fn endings(state: &Rc<State>, shown: &ManagedShown) -> adw::PreferencesGroup {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if shown.can_leave {
            row.append(&State::ending(
                state,
                "mesh-managed-leave",
                "mesh.managed.leave",
                "mesh_device_leave",
                "mesh.managed.leave",
            ));
        }
        if shown.can_reset {
            row.append(&State::ending(
                state,
                "mesh-managed-reset",
                "mesh.managed.reset",
                "mesh_device_reset",
                "mesh.managed.reset.accept",
            ));
        }
        let end = group(None);
        end.add(&row);
        end
    }

    /// The native protocol switch of one network, with what is said under it and the paths to its members.
    fn network(
        state: &Rc<State>,
        title: Option<&str>,
        network: &NetworkShown,
    ) -> adw::PreferencesGroup {
        let words = state.words;
        let group = group(title);
        let row = adw::SwitchRow::new();
        row.set_widget_name(&format!("mesh-native-{}", network.id));
        row.set_use_markup(false);
        row.set_title(&format!(
            "{} · {}",
            network.id,
            words.get("mesh.native.switch")
        ));
        row.set_subtitle(&network.lines.join("\n"));
        row.set_subtitle_lines(0);
        row.set_active(network.checked);
        row.set_sensitive(network.available);
        let weak = Rc::downgrade(state);
        let (id, confirm) = (network.id.clone(), network.confirm.clone());
        row.connect_active_notify(move |row| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            let on = row.is_active();
            let args = json!({ "network": id, "on": on });
            match &confirm {
                Some([title, message, accept]) if !on => {
                    State::confirm(&state, title, message, accept, "set_mesh_native", args);
                }
                _ => State::change(&state, "set_mesh_native", args),
            }
        });
        group.add(&row);
        for (address, path) in &network.peers {
            let peer = adw::ActionRow::new();
            peer.set_use_markup(false);
            peer.set_title(address);
            let how = gtk::Label::new(Some(path));
            how.add_css_class("mesh-quiet");
            peer.add_suffix(&how);
            group.add(&peer);
        }
        group
    }

    /// A destructive button, which asks first.
    fn ending(
        state: &Rc<State>,
        name: &str,
        label: &'static str,
        command: &'static str,
        accept: &'static str,
    ) -> gtk::Button {
        let button = gtk::Button::with_label(&state.words.get(label));
        button.set_widget_name(name);
        button.add_css_class("destructive-action");
        button.set_halign(gtk::Align::Start);
        let weak = Rc::downgrade(state);
        button.connect_clicked(move |_| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            let words = state.words;
            State::confirm(
                &state,
                &words.get(&format!("{label}.title")),
                &words.get(&format!("{label}.message")),
                &words.get(accept),
                command,
                json!({}),
            );
        });
        button
    }
}
