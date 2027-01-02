//! A plugin's redirect lines: shown and approved before they apply, and listed read-only with the user's own.

use super::*;

const ALLOW: &str = "allow";
const SKIP: &str = "skip";

/// The lines as the confirmation and the details show them, one per line.
fn lines_text(lines: &[ext::RedirectLine]) -> String {
    lines
        .iter()
        .map(|line| format!("{} → {}", line.matching, line.to))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The list of lines, selectable, scrolling when it is long.
fn lines_view(language: Language, lines: &[ext::RedirectLine]) -> gtk::ScrolledWindow {
    let list = note(&lines_text(lines));
    list.set_selectable(true);
    list.update_property(&[gtk::accessible::Property::Label(text(
        language,
        "extensions.plugin.redirects",
    ))]);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(220);
    scroll.set_child(Some(&list));
    scroll
}

impl Inner {
    /// Asks whether `plugin` may redirect what its lines match. `done` is told the answer: the approved lines,
    /// none to go on without them, or `None` when the person cancelled.
    fn ask_redirects(
        self: &Rc<Self>,
        parent: &gtk::Widget,
        name: &str,
        lines: Vec<ext::RedirectLine>,
        skip: bool,
        done: Box<dyn Fn(Option<Vec<String>>)>,
    ) {
        let question = adw::AlertDialog::new(
            Some(&format(
                self.language,
                "extensions.plugin.redirects.ask_title",
                &[name],
            )),
            Some(self.t("extensions.plugin.redirects.ask_body")),
        );
        let view = lines_view(self.language, &lines);
        view.set_width_request(380);
        question.set_extra_child(Some(&view));
        question.add_response(CANCEL, self.t("extensions.confirm.cancel"));
        if skip {
            question.add_response(SKIP, self.t("extensions.plugin.redirects.skip"));
        }
        question.add_response(ALLOW, self.t("extensions.plugin.redirects.allow"));
        question.set_response_appearance(ALLOW, adw::ResponseAppearance::Suggested);
        question.set_default_response(Some(CANCEL));
        question.set_close_response(CANCEL);
        question.connect_response(None, move |_, response| {
            done(match response {
                ALLOW => Some(lines.iter().map(|line| line.rule.clone()).collect()),
                SKIP => Some(Vec::new()),
                _ => None,
            });
        });
        question.present(Some(parent));
    }

    /// The person's switch of a plugin. Turning on one whose redirects are not approved asks first.
    pub(super) fn switch_plugin(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        plugin: ext::Plugin,
        on: bool,
    ) {
        if !on || plugin.redirect_count == 0 || plugin.redirects_approved {
            self.act(ext::PLUGIN_ENABLED, ext::plugin_enabled(&plugin.id, on));
            return;
        }
        let args = ext::id(&plugin.id);
        let me = Rc::clone(self);
        let parent: gtk::Widget = parent.as_ref().clone();
        let answered = move |answer: Result<Value, String>| {
            let Ok(answer) = answer else {
                me.restore_plugins();
                return;
            };
            let lines = ext::read_plugin_details(&answer).redirects;
            let page = Rc::clone(&me);
            let id = plugin.id.clone();
            me.ask_redirects(
                &parent,
                &plugin.name,
                lines,
                true,
                Box::new(move |rules| match rules {
                    Some(rules) => {
                        page.act(ext::PLUGIN_ENABLED, ext::plugin_approved(&id, true, &rules))
                    }
                    None => page.restore_plugins(),
                }),
            );
        };
        crate::activity_page::ask_then(
            &self.link,
            ext::PLUGIN_DETAILS,
            args,
            ASK_PATIENCE,
            "the question did not finish",
            Box::new(answered),
        );
    }

    /// Draws the plugin rows again, so that a switch the person did not confirm shows what is saved.
    fn restore_plugins(self: &Rc<Self>) {
        self.signatures.borrow_mut().remove("plugins");
        self.draw();
    }

    /// The redirects of a plugin in its details: the lines, and the switch that allows them.
    pub(super) fn plugin_redirect_details(
        self: &Rc<Self>,
        body: &gtk::Box,
        plugin: &ext::Plugin,
        details: &ext::PluginDetails,
    ) {
        if details.redirects.is_empty() {
            return;
        }
        let name = self.t("extensions.plugin.redirects.switch");
        let allow = gtk::Switch::new();
        allow.set_valign(gtk::Align::Center);
        allow.set_active(details.redirects_approved);
        allow.update_property(&[gtk::accessible::Property::Label(name)]);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let title = title_label(name);
        row.append(&title);
        row.append(&allow);
        body.append(&row);
        body.append(&lines_view(self.language, &details.redirects));
        // Set while the switch is put back after a cancelled confirmation.
        let restoring = Rc::new(Cell::new(false));
        let me = Rc::downgrade(self);
        let (plugin, lines) = (plugin.clone(), details.redirects.clone());
        allow.connect_active_notify(move |allow| {
            let Some(me) = me.upgrade() else { return };
            if restoring.get() {
                return;
            }
            if !allow.is_active() {
                me.act(
                    ext::PLUGIN_ENABLED,
                    ext::plugin_approved(&plugin.id, plugin.enabled, &[]),
                );
                return;
            }
            let (page, allow, restoring) = (Rc::clone(&me), allow.clone(), Rc::clone(&restoring));
            let (id, enabled) = (plugin.id.clone(), plugin.enabled);
            me.ask_redirects(
                allow.clone().upcast_ref(),
                &plugin.name,
                lines.clone(),
                false,
                Box::new(move |rules| match rules {
                    Some(rules) => page.act(
                        ext::PLUGIN_ENABLED,
                        ext::plugin_approved(&id, enabled, &rules),
                    ),
                    None => {
                        restoring.set(true);
                        allow.set_active(false);
                        restoring.set(false);
                    }
                }),
            );
        });
    }

    /// The rows of the plugins' redirects, below the user's own: read-only, each naming its plugin.
    pub(super) fn plugin_redirect_rows(&self) -> Vec<gtk::ListBoxRow> {
        self.state
            .borrow()
            .plugin_redirects
            .iter()
            .map(|redirect| {
                let (row, line) = list_row(&format!("{} → {}", redirect.matching, redirect.to));
                let mut source = format(
                    self.language,
                    "extensions.redirect.from_plugin",
                    &[&redirect.plugin],
                );
                if redirect.over_limit {
                    source = format!("{source} · {}", self.t("extensions.redirect.over_limit"));
                }
                line.append(&quiet(&source));
                describe(&row, &source);
                row
            })
            .collect()
    }
}
