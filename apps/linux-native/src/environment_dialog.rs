//! The form that sends what a connection goes to to a test server: the matching fields come from the core, the
//! person chooses or names an environment and gives the new target. What is sent is decided in
//! [`crate::environments`].

use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use client_window::CoreLink;
use gtk::{gio, glib};
use serde_json::Value;

use crate::activity_page::in_background;
use crate::environments as env;
use crate::Language;

const ASK_PATIENCE: Duration = Duration::from_secs(10);
const CHANGE_PATIENCE: Duration = Duration::from_secs(120);
const CANCEL: &str = "cancel";
const CONFIRM: &str = "confirm";
/// The error of a question that did not finish.
const LOST: &str = "the question did not finish";

/// Asks the core what would match the connection to `target`, then shows the form over the window of `parent`.
pub fn open(
    parent: &impl IsA<gtk::Widget>,
    language: Language,
    link: Arc<CoreLink>,
    target: String,
    network: String,
) {
    // The window, not the row's own button: the row goes when the connection closes.
    let Some(window) = parent.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let asked = Arc::clone(&link);
    // Both answers in one: the draft first, then the list.
    let job = move || {
        let draft = asked.ask(env::DRAFT, env::draft(&target, &network), ASK_PATIENCE)?;
        let list = asked.ask(env::LIST, serde_json::json!({}), ASK_PATIENCE)?;
        Ok(Value::Array(vec![draft, list]))
    };
    let answered = move |answer: Result<Value, String>| match answer {
        Ok(both) => {
            let (matching, environments) = (env::read_matching(&both[0]), env::read(&both[1]));
            show(&window, language, link, matching, environments, None);
        }
        Err(problem) => refused(&window, language, &problem),
    };
    in_background(Box::new(job), LOST, Box::new(answered));
}

fn refused(window: &gtk::Window, language: Language, problem: &str) {
    let body = client_strings::format(language, "extensions.failed", &[problem]);
    let dialog = adw::AlertDialog::new(
        Some(client_strings::text(language, "environment.go_title")),
        Some(&body),
    );
    dialog.add_response(CANCEL, client_strings::text(language, "action.close"));
    dialog.set_close_response(CANCEL);
    dialog.present(Some(window));
}

fn field(label: &str) -> (gtk::Box, gtk::Entry) {
    let entry = gtk::Entry::new();
    entry.set_activates_default(true);
    entry.update_property(&[gtk::accessible::Property::Label(label)]);
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.add_css_class("caption");
    name.set_accessible_role(gtk::AccessibleRole::Presentation);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&name);
    column.append(&entry);
    (column, entry)
}

fn note(value: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.add_css_class("caption");
    label.add_css_class("mesh-quiet");
    label
}

/// What was typed when the core refused, shown again with its words.
struct Refused {
    selected: u32,
    name: String,
    target: String,
    problem: String,
}

fn show(
    window: &gtk::Window,
    language: Language,
    link: Arc<CoreLink>,
    matching: env::Matching,
    environments: env::Environments,
    refused_with: Option<Refused>,
) {
    let text = |id: &str| client_strings::text(language, id);
    let ids: Vec<String> = environments.list.iter().map(|one| one.id.clone()).collect();
    let mut names: Vec<&str> = environments
        .list
        .iter()
        .map(|one| one.name.as_str())
        .collect();
    names.push(text("environment.new_choice"));
    let picker = gtk::DropDown::from_strings(&names);
    // The one in use is ready; without one, the first; with none saved, a new one.
    picker.set_selected(environments.selected().saturating_sub(1));
    crate::overview_page::name_dropdown(&picker, text("environment.section"), None);

    let mut matched = matching.source.clone();
    if !matching.ports.is_empty() {
        matched = format!("{matched}:{}", matching.ports);
    }
    if matching.network != "any" {
        matched = format!("{matched} {}", matching.network.to_uppercase());
    }

    let (name_box, name) = field(text("environment.name"));
    let (target_box, target) = field(text("extensions.redirect.target"));
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_width_request(380);
    body.append(&note(&matched));
    body.append(&picker);
    body.append(&name_box);
    body.append(&target_box);
    body.append(&note(text("environment.go_note")));
    if let Some(kept) = &refused_with {
        picker.set_selected(kept.selected);
        name.set_text(&kept.name);
        target.set_text(&kept.target);
        let problem = note(&client_strings::format(
            language,
            "extensions.failed",
            &[&kept.problem],
        ));
        problem.add_css_class("error");
        body.append(&problem);
    }

    let dialog = adw::AlertDialog::new(Some(text("environment.go_title")), None);
    dialog.set_extra_child(Some(&body));
    dialog.add_response(CANCEL, text("extensions.confirm.cancel"));
    dialog.add_response(CONFIRM, text("extensions.confirm.save"));
    dialog.set_response_appearance(CONFIRM, adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some(CONFIRM));
    dialog.set_close_response(CANCEL);

    // Saving waits for a target and, for a new environment, its name.
    let saved = ids.len();
    let check = {
        let dialog = dialog.downgrade();
        let picker = picker.clone();
        let name = name.clone();
        let name_box = name_box.clone();
        let target = target.clone();
        move || {
            let new = picker.selected() as usize >= saved;
            name_box.set_visible(new);
            if let Some(dialog) = dialog.upgrade() {
                let ready =
                    !target.text().trim().is_empty() && (!new || !name.text().trim().is_empty());
                dialog.set_response_enabled(CONFIRM, ready);
            }
        }
    };
    check();
    picker.connect_selected_notify({
        let check = check.clone();
        move |_| check()
    });
    name.connect_changed({
        let check = check.clone();
        move |_| check()
    });
    target.connect_changed(move |_| check());

    dialog.connect_response(None, {
        let window = window.clone();
        move |_, response| {
            if response != CONFIRM {
                return;
            }
            let selected = picker.selected();
            let choice = match ids.get(selected as usize) {
                Some(id) => env::Choice::Saved(id.clone()),
                None => env::Choice::New(name.text().trim().to_owned()),
            };
            let (typed_name, typed_target) = (name.text().to_string(), target.text().to_string());
            let args = env::redirect_connection(&choice, &matching, typed_target.trim());
            let asked = Arc::clone(&link);
            let task = gio::spawn_blocking(move || asked.ask(env::REDIRECT, args, CHANGE_PATIENCE));
            let (window, link) = (window.clone(), Arc::clone(&link));
            let (matching, environments) = (matching.clone(), environments.clone());
            glib::spawn_future_local(async move {
                let problem = match task.await {
                    Ok(Ok(_)) => return,
                    Ok(Err(problem)) => problem,
                    Err(_) => "the question did not finish".to_owned(),
                };
                let kept = Refused {
                    selected,
                    name: typed_name,
                    target: typed_target,
                    problem,
                };
                show(&window, language, link, matching, environments, Some(kept));
            });
        }
    });
    dialog.present(Some(window));
}
