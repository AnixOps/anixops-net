//! Drawing the lists of the page: https, setup, phone, plugins, domains, mappings and redirects.

use super::*;

impl Inner {
    /// Puts rows on a list: the first few, a row that opens the rest, or the sentence that says there is nothing.
    fn fill(
        self: &Rc<Self>,
        key: &'static str,
        list: &gtk::ListBox,
        rows: Vec<gtk::ListBoxRow>,
        empty: &str,
    ) {
        clear(list);
        if rows.is_empty() {
            let (row, _) = list_row(empty);
            list.append(&row);
            tidy(list);
            return;
        }
        let total = rows.len();
        let limit = if self.folded(key) {
            ext::LIST_LIMIT
        } else {
            total
        };
        for row in rows.into_iter().take(limit) {
            list.append(&row);
        }
        if total > ext::LIST_LIMIT {
            let label = if self.folded(key) {
                format(
                    self.language,
                    "extensions.more",
                    &[&(total - ext::LIST_LIMIT).to_string()],
                )
            } else {
                self.t("extensions.showing_all").to_owned()
            };
            let more = text_button(&label);
            more.add_css_class("flat");
            more.connect_clicked({
                let me = Rc::downgrade(self);
                move |_| {
                    if let Some(me) = me.upgrade() {
                        me.toggle_fold(key);
                    }
                }
            });
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_child(Some(&more));
            list.append(&row);
        }
        tidy(list);
    }

    pub(super) fn draw(self: &Rc<Self>) {
        let (connected_now, summary) = {
            let state = self.state.borrow();
            let answers = matches!(self.link.state(), LinkState::Connected { .. });
            let summary = if answers {
                format(
                    self.language,
                    "extensions.summary",
                    &[
                        &state.plugins.len().to_string(),
                        self.t(if state.decrypting {
                            "extensions.state.on"
                        } else {
                            "extensions.state.off"
                        }),
                    ],
                )
            } else {
                self.t("extensions.empty.core").to_owned()
            };
            // What the page is for comes first, always: the window's own check finds the page by this sentence.
            let summary = format!("{} {}", self.t("page.extensions.summary"), summary);
            (answers, summary)
        };
        if self.summary.label() != summary {
            self.summary.set_label(&summary);
        }
        let folds = format!(
            "{:?}",
            self.expanded
                .borrow()
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
        );
        self.draw_https(connected_now);
        self.draw_setup(connected_now);
        self.draw_phone(connected_now);
        let (plugins, domains, results, mappings, redirects) = {
            let state = self.state.borrow();
            (
                state.plugins.clone(),
                state.domains.clone(),
                state.results.clone(),
                state.mappings.clone(),
                state.redirects.clone(),
            )
        };
        self.plugin_import.set_sensitive(connected_now);
        self.domain_add.set_sensitive(connected_now);
        self.redirect_add.set_sensitive(connected_now);
        self.draw_environments(connected_now);
        self.mapping_add.set_sensitive(connected_now);
        self.clear_results
            .set_sensitive(connected_now && !results.is_empty());
        if self.fresh("plugins", format!("{plugins:?}{folds}")) {
            self.draw_plugins(plugins);
        }
        if self.fresh("domains", format!("{domains:?}{folds}")) {
            self.draw_domains(domains);
        }
        if self.fresh("results", format!("{results:?}{folds}")) {
            self.draw_results(results);
        }
        if self.fresh("mappings", format!("{mappings:?}{folds}")) {
            self.draw_mappings(mappings);
        }
        let plugin_lines = format!("{:?}", self.state.borrow().plugin_redirects);
        if self.fresh("redirects", format!("{redirects:?}{plugin_lines}{folds}")) {
            self.draw_redirects(redirects);
        }
    }

    fn draw_https(&self, connected: bool) {
        let state = self.state.borrow();
        // Only a change is written: a GtkSwitch that is set to what it already shows ends its toggle animation, and
        // a click that lands during it is swallowed.
        self.syncing.set(true);
        if self.decrypt.is_active() != state.decrypting {
            self.decrypt.set_active(state.decrypting);
        }
        self.syncing.set(false);
        self.decrypt.set_sensitive(connected);
        let (trusted, generated) = state
            .root
            .map_or((false, false), |root| (root.trusted, root.generated));
        let value = match state.root {
            None => self.t("extensions.root.unknown"),
            Some(_) if !generated => self.t("extensions.root.missing"),
            Some(_) if trusted => self.t("extensions.root.trusted"),
            Some(_) => self.t("extensions.root.untrusted"),
        };
        set_named(&self.root_value, value);
        set_named(
            &self.print_value,
            state.fingerprint.as_deref().unwrap_or("—"),
        );
        self.trust.set_sensitive(connected && !trusted);
        self.untrust.set_sensitive(connected && trusted);
        self.import_root.set_sensitive(connected);
    }

    fn draw_setup(&self, connected: bool) {
        let state = self.state.borrow();
        // While the core does not answer there is no view to read: the first step is to connect.
        let waiting = [String::from("connect")];
        let steps = if connected {
            &state.steps
        } else {
            &waiting[..]
        };
        let body = if steps.is_empty() {
            self.t("extensions.setup.ready").to_owned()
        } else {
            steps
                .iter()
                .enumerate()
                .map(|(index, step)| format!("{}. {}", index + 1, self.t(&ext::step_wording(step))))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if self.setup_text.label() != body {
            self.setup_text.set_label(&body);
            self.setup_text.update_property(&[
                gtk::accessible::Property::Label(self.t("extensions.debug_setup")),
                gtk::accessible::Property::Description(&body),
            ]);
        }
    }

    fn draw_phone(&self, connected: bool) {
        let state = self.state.borrow();
        self.syncing.set(true);
        let required = state.auth.as_ref().is_none_or(|auth| auth.required);
        if self.required.is_active() != required {
            self.required.set_active(required);
        }
        if self.lan_share.is_active() != state.lan.enabled {
            self.lan_share.set_active(state.lan.enabled);
        }
        self.syncing.set(false);
        self.lan_share.set_sensitive(connected);
        self.lan_port.set_sensitive(connected);
        // The field follows the core when the core's port changes; between two changes it keeps what is typed.
        if self.lan_port_shown.get() != Some(state.lan.port) && state.lan.port != 0 {
            self.lan_port_shown.set(Some(state.lan.port));
            self.lan_port.set_text(&state.lan.port.to_string());
        }
        match ext::share_address(&state.lan) {
            Some(address) => {
                set_named(&self.address_value, &address);
                self.address_row.set_visible(true);
            }
            None => self.address_row.set_visible(false),
        }
        let waiting = state.lan.enabled && !state.lan.running;
        self.waiting_row.set_visible(waiting);
        self.required
            .set_sensitive(connected && state.auth.is_some());
        set_named(
            &self.user_value,
            state
                .auth
                .as_ref()
                .map_or("—", |auth| auth.username.as_str()),
        );
        set_named(
            &self.password_value,
            state
                .auth
                .as_ref()
                .map_or("—", |auth| auth.password.as_str()),
        );
        self.copy.set_sensitive(state.auth.is_some());
        self.regenerate
            .set_sensitive(connected && state.auth.is_some());
        let picture = state
            .qr
            .as_ref()
            .and_then(|svg| gdk::Texture::from_bytes(&glib::Bytes::from(svg.as_bytes())).ok());
        match picture {
            Some(texture) => {
                self.qr_picture.set_paintable(Some(&texture));
                self.qr_picture.set_visible(true);
                self.qr_idle.set_visible(false);
            }
            None => {
                self.qr_picture.set_visible(false);
                self.qr_idle.set_visible(true);
            }
        }
    }

    fn draw_plugins(self: &Rc<Self>, plugins: Vec<ext::Plugin>) {
        let rows = plugins
            .into_iter()
            .map(|plugin| {
                let (row, line) = list_row(&plugin.name);
                line.append(&quiet(&ext::domains_text(self.language, &plugin.hostnames)));
                line.append(&quiet(self.t(ext::level_wording(&plugin.level))));
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&plugin.name]),
                    plugin.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let plugin = plugin.clone();
                        let line = line.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                me.switch_plugin(&line, plugin.clone(), on);
                            }
                        }
                    },
                ));
                let me = Rc::downgrade(self);
                let for_view = (me.clone(), plugin.clone(), line.clone());
                let for_remove = (me, plugin.clone(), line.clone());
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&plugin.name]),
                    vec![
                        (
                            self.t("extensions.menu.view").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_view.0.upgrade() {
                                    me.show_plugin(&for_view.2, for_view.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                        (
                            self.t("extensions.menu.delete").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_remove.0.upgrade() {
                                    me.remove_plugin(&for_remove.2, for_remove.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                    ],
                ));
                row
            })
            .collect();
        self.fill(
            "plugins",
            &self.plugins.list,
            rows,
            self.t("extensions.plugin.empty"),
        );
    }

    fn draw_domains(self: &Rc<Self>, domains: Vec<ext::Domain>) {
        let rows = domains
            .into_iter()
            .map(|domain| {
                let (row, line) = list_row(&domain.pattern);
                line.append(&quiet(self.t(if domain.exclude {
                    "extensions.domain.exclude"
                } else {
                    "extensions.domain.decrypt"
                })));
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&domain.pattern]),
                    domain.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let pattern = domain.pattern.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                me.act(ext::DOMAIN_ENABLED, ext::domain_enabled(&pattern, on));
                            }
                        }
                    },
                ));
                let me = Rc::downgrade(self);
                let for_edit = (me.clone(), domain.clone(), line.clone());
                let for_remove = (me, domain.clone(), line.clone());
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&domain.pattern]),
                    vec![
                        (
                            self.t("extensions.menu.edit").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_edit.0.upgrade() {
                                    me.edit_domain(
                                        for_edit.2.upcast_ref(),
                                        Some(for_edit.1.clone()),
                                    );
                                }
                            }) as Box<dyn Fn()>,
                        ),
                        (
                            self.t("extensions.menu.delete").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_remove.0.upgrade() {
                                    me.remove_domain(&for_remove.2, for_remove.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                    ],
                ));
                row
            })
            .collect();
        self.fill(
            "domains",
            &self.domains.list,
            rows,
            self.t("extensions.domain.empty"),
        );
    }

    fn draw_results(self: &Rc<Self>, results: Vec<ext::HostResult>) {
        let rows = results
            .into_iter()
            .map(|result| {
                let (row, line) = list_row(&result.host);
                if let Some(reason) = result.last_failure.as_deref().filter(|_| result.failed > 0) {
                    line.append(&quiet(&format(
                        self.language,
                        "extensions.result.reason",
                        &[reason],
                    )));
                }
                let count = if result.failed > 0 {
                    format(
                        self.language,
                        "extensions.result.failed",
                        &[&result.decrypted.to_string(), &result.failed.to_string()],
                    )
                } else {
                    format(
                        self.language,
                        "extensions.result.ok",
                        &[&result.decrypted.to_string()],
                    )
                };
                line.append(&quiet(&count));
                row
            })
            .collect();
        self.fill(
            "results",
            &self.results.list,
            rows,
            self.t("extensions.results.empty"),
        );
    }

    fn draw_mappings(self: &Rc<Self>, mappings: Vec<ext::Mapping>) {
        let rows = mappings
            .into_iter()
            .map(|mapping| {
                let title = mapping.title().to_owned();
                let (row, line) = list_row(&title);
                line.append(&quiet(self.t(if mapping.kind == "remote" {
                    "extensions.mapping.remote"
                } else {
                    "extensions.mapping.local"
                })));
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&title]),
                    mapping.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let mapping = mapping.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                let mut changed = mapping.clone();
                                changed.enabled = on;
                                me.act(ext::SAVE_MAPPING, ext::save_mapping(&changed));
                            }
                        }
                    },
                ));
                let me = Rc::downgrade(self);
                let for_edit = (me.clone(), mapping.clone(), line.clone());
                let for_remove = (me, mapping.clone(), line.clone());
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&title]),
                    vec![
                        (
                            self.t("extensions.menu.edit").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_edit.0.upgrade() {
                                    me.edit_mapping(for_edit.2.upcast_ref(), for_edit.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                        (
                            self.t("extensions.menu.delete").to_owned(),
                            Box::new(move || {
                                if let Some(me) = for_remove.0.upgrade() {
                                    me.remove_mapping(&for_remove.2, for_remove.1.clone());
                                }
                            }) as Box<dyn Fn()>,
                        ),
                    ],
                ));
                row
            })
            .collect();
        self.fill(
            "mappings",
            &self.mappings.list,
            rows,
            self.t("extensions.mapping.empty"),
        );
    }

    fn draw_redirects(self: &Rc<Self>, redirects: Vec<ext::Redirect>) {
        let all = Rc::new(redirects.clone());
        let rows = redirects
            .into_iter()
            .map(|redirect| {
                let title = redirect.title();
                let (row, line) = list_row(&title);
                line.append(&switch(
                    &format(self.language, "extensions.toggle", &[&title]),
                    redirect.enabled,
                    {
                        let me = Rc::downgrade(self);
                        let all = Rc::clone(&all);
                        let id = redirect.id.clone();
                        move |on| {
                            if let Some(me) = me.upgrade() {
                                let changed: Vec<ext::Redirect> = all
                                    .iter()
                                    .cloned()
                                    .map(|mut entry| {
                                        if entry.id == id {
                                            entry.enabled = on;
                                        }
                                        entry
                                    })
                                    .collect();
                                me.act(ext::SAVE_REDIRECTS, ext::save_redirects(&changed));
                            }
                        }
                    },
                ));
                let mut items: Vec<(String, Box<dyn Fn()>)> = Vec::new();
                if redirect.draft.is_some() {
                    let me = Rc::downgrade(self);
                    let entry = redirect.clone();
                    let line = line.clone();
                    items.push((
                        self.t("extensions.menu.edit").to_owned(),
                        Box::new(move || {
                            if let Some(me) = me.upgrade() {
                                me.edit_redirect(line.upcast_ref(), Some(entry.clone()));
                            }
                        }) as Box<dyn Fn()>,
                    ));
                }
                {
                    let me = Rc::downgrade(self);
                    let entry = redirect.clone();
                    let line = line.clone();
                    items.push((
                        self.t("extensions.menu.delete").to_owned(),
                        Box::new(move || {
                            if let Some(me) = me.upgrade() {
                                me.remove_redirect(&line, entry.clone());
                            }
                        }) as Box<dyn Fn()>,
                    ));
                }
                line.append(&more_button(
                    &format(self.language, "extensions.row_more", &[&title]),
                    items,
                ));
                row
            })
            .chain(self.plugin_redirect_rows())
            .collect();
        self.fill(
            "redirects",
            &self.redirects.list,
            rows,
            self.t("extensions.redirect.empty"),
        );
    }
}
