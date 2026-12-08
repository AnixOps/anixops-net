//! The first start: the user agreement, then the choice of how the app is used (`first_run.terms`,
//! `first_run.mode_choice`), as the Apple clients ask them (docs/debug-mode.md). What was agreed to and chosen is kept
//! in [`AppPrefs`], so each is asked once; an earlier user of this account (one with a saved colour scheme or language)
//! keeps the proxy and is asked for the agreement only.
//!
//! Three dialogs of libadwaita over the main window, one after the other: the agreement (agree or decline), the
//! words that say that the app cannot be used without agreement (read again, or quit), and the mode.

use std::rc::Rc;

use adw::prelude::*;
use client_strings::Language;

use crate::app_mode::{AppMode, AppPrefs, TERMS_VERSION};
use crate::settings::TERMS_URL;

fn text(language: Language, id: &str) -> &'static str {
    client_strings::text(language, id)
}

/// Asks what `prefs` says is still to be asked, over `parent`, and calls `done` with the preferences as they are
/// after each answer (saved before it is called). Nothing is shown when there is nothing to ask.
pub fn present(
    parent: &adw::ApplicationWindow,
    language: Language,
    prefs: AppPrefs,
    done: Rc<dyn Fn(AppPrefs)>,
) {
    if prefs.needs_terms() {
        terms(parent, language, prefs, done);
    } else if prefs.needs_mode() {
        mode(parent, language, prefs, done);
    }
}

fn save(prefs: AppPrefs) {
    // A configuration folder that cannot be written asks again at the next start; the app is usable meanwhile.
    let _ = prefs.save();
}

fn terms(
    parent: &adw::ApplicationWindow,
    language: Language,
    prefs: AppPrefs,
    done: Rc<dyn Fn(AppPrefs)>,
) {
    let t = |id: &str| text(language, id);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    for id in ["first_run.terms.summary", "first_run.terms.data"] {
        let words = gtk::Label::new(Some(t(id)));
        words.set_wrap(true);
        words.set_xalign(0.0);
        words.add_css_class("caption");
        column.append(&words);
    }
    let full = gtk::Button::with_label(t("first_run.terms.full"));
    full.add_css_class("flat");
    full.set_halign(gtk::Align::Start);
    full.update_property(&[gtk::accessible::Property::Label(t("first_run.terms.full"))]);
    full.connect_clicked(|button| {
        let window = button.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(TERMS_URL).launch(
            window.as_ref(),
            gtk::gio::Cancellable::NONE,
            |_| {},
        );
    });
    column.append(&full);

    let dialog = adw::AlertDialog::new(Some(t("first_run.terms")), None);
    dialog.set_extra_child(Some(&column));
    dialog.add_response("decline", t("first_run.terms.decline"));
    dialog.add_response("accept", t("first_run.terms.accept"));
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("decline");
    dialog.connect_response(None, {
        let parent = parent.clone();
        move |_, response| {
            if response == "accept" {
                let agreed = AppPrefs {
                    terms: Some(TERMS_VERSION),
                    ..prefs
                };
                save(agreed);
                done(agreed);
                if agreed.needs_mode() {
                    mode(&parent, language, agreed, Rc::clone(&done));
                }
            } else {
                declined(&parent, language, prefs, Rc::clone(&done));
            }
        }
    });
    dialog.present(Some(parent));
}

/// The app cannot be used without agreement: read it again, or quit.
fn declined(
    parent: &adw::ApplicationWindow,
    language: Language,
    prefs: AppPrefs,
    done: Rc<dyn Fn(AppPrefs)>,
) {
    let t = |id: &str| text(language, id);
    let dialog = adw::AlertDialog::new(
        Some(t("first_run.terms")),
        Some(t("first_run.terms.declined")),
    );
    dialog.add_response("quit", t("action.quit"));
    dialog.add_response("again", t("first_run.terms.full"));
    dialog.set_response_appearance("again", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("again"));
    dialog.set_close_response("again");
    dialog.connect_response(None, {
        let parent = parent.clone();
        move |_, response| {
            if response == "quit" {
                if let Some(application) = parent.application() {
                    application.quit();
                }
            } else {
                terms(&parent, language, prefs, Rc::clone(&done));
            }
        }
    });
    dialog.present(Some(parent));
}

fn mode(
    parent: &adw::ApplicationWindow,
    language: Language,
    prefs: AppPrefs,
    done: Rc<dyn Fn(AppPrefs)>,
) {
    let t = |id: &str| text(language, id);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let summary = gtk::Label::new(Some(t("first_run.mode_choice.summary")));
    summary.set_wrap(true);
    summary.set_xalign(0.0);
    summary.add_css_class("caption");
    column.append(&summary);
    // Network debugging is chosen at first (docs/debug-mode.md); the proxy is one click away.
    let debug = gtk::CheckButton::with_label(t("first_run.mode_choice.debug"));
    let proxy = gtk::CheckButton::with_label(t("first_run.mode_choice.proxy"));
    proxy.set_group(Some(&debug));
    debug.set_active(true);
    for button in [&debug, &proxy] {
        if let Some(label) = button.last_child() {
            if let Some(label) = label.downcast_ref::<gtk::Label>() {
                label.set_wrap(true);
            }
        }
        column.append(button);
    }
    let dialog = adw::AlertDialog::new(Some(t("first_run.mode_choice")), None);
    dialog.set_extra_child(Some(&column));
    dialog.add_response("start", t("first_run.mode_choice.start"));
    dialog.set_response_appearance("start", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("start"));
    dialog.set_close_response("start");
    dialog.connect_response(None, move |_, _| {
        let chosen = AppPrefs {
            mode: Some(if proxy.is_active() {
                AppMode::Proxy
            } else {
                AppMode::Debug
            }),
            ..prefs
        };
        save(chosen);
        done(chosen);
    });
    dialog.present(Some(parent));
}
