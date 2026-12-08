//! `anixops://` links in the window that is open: every second it takes the links the core has kept for it
//! ([`crate::app_links`]), does what they ask, and brings itself forward. An import is asked of the user first; a link
//! that cannot be done is said in a dialog, not dropped.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use client_window::CoreLink;
use gtk::{gio, glib};
use serde_json::json;

use crate::app_links::{self, Failure, Outcome};
use crate::Language;

const EVERY_SECONDS: u32 = 1;
const ASK: Duration = Duration::from_secs(10);
const CHANGE: Duration = Duration::from_secs(120);

/// Starts taking links for `window`, for as long as it lives.
pub fn install(window: &adw::ApplicationWindow, language: Language, link: Arc<CoreLink>) {
    let asking = Rc::new(Cell::new(false));
    let weak = window.downgrade();
    glib::timeout_add_seconds_local(EVERY_SECONDS, move || {
        let Some(window) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if asking.get() {
            return glib::ControlFlow::Continue;
        }
        asking.set(true);
        let (taker, asking) = (Arc::clone(&link), Rc::clone(&asking));
        let task = gio::spawn_blocking(move || -> Vec<(String, Outcome)> {
            let Ok(taken) = taker.ask(app_links::TAKE, json!({}), ASK) else {
                return Vec::new();
            };
            app_links::read(&taken)
                .into_iter()
                .map(|url| {
                    let outcome = app_links::execute(
                        &mut |command, args| taker.ask(command, args, CHANGE),
                        &url,
                    );
                    (url, outcome)
                })
                .collect()
        });
        let link = Arc::clone(&link);
        glib::spawn_future_local(async move {
            let results = task.await.unwrap_or_default();
            asking.set(false);
            if results.is_empty() {
                return;
            }
            window.present();
            for (_, outcome) in results {
                match outcome {
                    Outcome::Done => {}
                    Outcome::Import(url) => ask_import(&window, language, &link, url),
                    Outcome::Failed(failure) => say(&window, language, &failure),
                }
            }
        });
        glib::ControlFlow::Continue
    });
}

fn t(language: Language, id: &str) -> &'static str {
    client_strings::text(language, id)
}

/// Nothing is saved by the link: the user sees the address and agrees first.
fn ask_import(
    window: &adw::ApplicationWindow,
    language: Language,
    link: &Arc<CoreLink>,
    url: String,
) {
    let address = gtk::Label::new(Some(&url));
    address.set_wrap(true);
    address.set_selectable(true);
    address.set_xalign(0.0);
    address.add_css_class("monospace");
    let dialog = adw::AlertDialog::new(Some(t(language, "applink.import.title")), None);
    dialog.set_extra_child(Some(&address));
    dialog.add_response("cancel", t(language, "action.cancel"));
    dialog.add_response("import", t(language, "applink.import.confirm"));
    dialog.set_response_appearance("import", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(None, {
        let (window, link) = (window.clone(), Arc::clone(link));
        move |_, response| {
            if response != "import" {
                return;
            }
            let (link, url, window) = (Arc::clone(&link), url.clone(), window.clone());
            let task = gio::spawn_blocking(move || {
                link.ask("import_subscription", json!({ "location": url }), CHANGE)
            });
            glib::spawn_future_local(async move {
                if let Ok(Err(problem)) = task.await {
                    say(&window, language, &Failure::Core(problem));
                }
            });
        }
    });
    dialog.present(Some(window));
}

fn say(window: &adw::ApplicationWindow, language: Language, failure: &Failure) {
    let words = match failure {
        Failure::Invalid(what) => {
            client_strings::format(language, "applink.invalid", &[what.as_str()])
        }
        Failure::Missing(name) => {
            client_strings::format(language, "applink.node_missing", &[name.as_str()])
        }
        Failure::Core(problem) => {
            let problem = crate::settings_gateway::failure_text(language, problem);
            client_strings::format(language, "applink.failed", &[problem.as_str()])
        }
    };
    let dialog = adw::AlertDialog::new(Some(&words), None);
    dialog.add_response("close", t(language, "action.close"));
    dialog.set_close_response("close");
    dialog.present(Some(window));
}

/// The program the system started for a link gives the links to the core, which keeps them for the window that is open
/// (or the one this program starts): the program is a window of its own for as long as it takes, and goes on to its
/// usual start afterwards (a second start of the application hands over to the first one).
pub fn hand_over(links: &[String], socket: Option<String>) {
    use client_session::session::LocalSession;
    use client_session::system_proxy::Desktop;
    use client_window::{LinkOptions, WindowEnd};
    use std::time::Instant;

    let desktop = Desktop::from_env();
    let session = LocalSession::new(desktop, None, std::env::current_exe().unwrap_or_default());
    let end = WindowEnd::new(desktop, Box::new(session), |_, _| {});
    let mut options = LinkOptions::new(env!("CARGO_PKG_VERSION"));
    if let Some(socket) = socket {
        options.endpoint = socket;
    }
    let link = CoreLink::start(options, Arc::new(end), |_| {});
    // The core may not be up yet (a start at login): it is looked for for a few seconds.
    let deadline = Instant::now() + Duration::from_secs(8);
    while link
        .ask(app_links::RECEIVE, json!({ "urls": links }), ASK)
        .is_err()
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(250));
    }
}
