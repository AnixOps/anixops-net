//! The confirmation the user answers before an AI tool's action is taken (docs/mcp-desktop.md §6): a dialog of the
//! window's own, which the AI tool cannot answer, with the action in words, the choice to allow actions of the same
//! kind for 15 minutes, and 拒绝 and 允许. Refusing is the default: Return and Escape both refuse, so a key meant for
//! another window cannot allow an action. No choice within 60 seconds counts as no answer, and so does nothing else:
//! closing the dialog refuses. The words are in [`crate::agent_confirm`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use adw::prelude::*;
use gtk::glib;
use serde_json::Value;

use crate::agent_confirm::{answer, describe, no_answer, PATIENCE_SECONDS};
use crate::Language;

const DENY: &str = "deny";
const ALLOW: &str = "allow";

/// Asks the user about `action` over the window that is active, and sends the answer through `reply`. `open` is set
/// while a confirmation is on the screen: one at a time, so a second question is refused at once.
pub fn ask(
    language: Language,
    action: &Value,
    reply: Sender<Result<Value, String>>,
    open: &Rc<Cell<bool>>,
) {
    let t = |id: &str| client_strings::text(language, id);
    if open.get() {
        let _ = reply.send(Err("another confirmation is open".to_owned()));
        return;
    }
    let Some(words) = describe(language, action) else {
        let _ = reply.send(Err("this window does not know that action".to_owned()));
        return;
    };
    let application = relm4::main_application();
    let Some(window) = application
        .active_window()
        .or_else(|| application.windows().into_iter().next())
    else {
        let _ = reply.send(Err("no window is open to ask in".to_owned()));
        return;
    };
    open.set(true);
    window.present();

    let grant = gtk::CheckButton::with_label(t("agent_confirm.grant"));
    grant.set_widget_name("agent-confirm-grant");
    // A choice submitted with the buttons, not a setting that takes effect at once: a check box.
    let note = gtk::Label::new(Some(t("agent_confirm.note")));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("caption");
    note.add_css_class("mesh-quiet");
    let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
    form.append(&grant);
    form.append(&note);

    let dialog = adw::AlertDialog::new(Some(t("agent_confirm.title")), Some(words.as_str()));
    dialog.set_extra_child(Some(&form));
    dialog.add_response(DENY, t("agent_confirm.deny"));
    dialog.add_response(ALLOW, t("agent_confirm.allow"));
    dialog.set_response_appearance(ALLOW, adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some(DENY));
    dialog.set_close_response(DENY);

    // Answered once: the choice, the timer or the close, whichever comes first.
    let finished = Rc::new(Cell::new(false));
    let finish = {
        let (finished, open, reply) = (Rc::clone(&finished), Rc::clone(open), reply);
        move |result: Value| {
            if finished.replace(true) {
                return;
            }
            open.set(false);
            let _ = reply.send(Ok(result));
        }
    };
    let finish = Rc::new(finish);
    dialog.connect_response(None, {
        let (finish, grant) = (Rc::clone(&finish), grant.clone());
        move |_, response| finish(answer(response == ALLOW, grant.is_active()))
    });
    glib::timeout_add_seconds_local_once(PATIENCE_SECONDS, {
        let (finish, dialog) = (Rc::clone(&finish), dialog.clone());
        move || {
            finish(no_answer());
            dialog.force_close();
        }
    });
    dialog.present(Some(&window));
}
