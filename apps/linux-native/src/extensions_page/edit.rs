//! Confirmations, removals and the forms that add or change an entry.

use super::*;

impl Inner {
    // ---- confirmations and forms

    pub(super) fn confirm_delete(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        heading: String,
        body: Option<&str>,
        command: &'static str,
        args: Value,
    ) {
        let me = Rc::clone(self);
        ask(
            parent.upcast_ref(),
            &heading,
            body,
            self.t("extensions.confirm.delete"),
            self.t("extensions.confirm.cancel"),
            true,
            Box::new(move |yes| {
                if yes {
                    me.act(command, args.clone());
                }
            }),
        );
    }

    pub(super) fn remove_plugin(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        plugin: ext::Plugin,
    ) {
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.plugin.remove_title",
                &[&plugin.name],
            ),
            Some(self.t("extensions.plugin.remove_body")),
            ext::REMOVE_PLUGIN,
            ext::id(&plugin.id),
        );
    }

    pub(super) fn remove_domain(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        domain: ext::Domain,
    ) {
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.domain.remove_title",
                &[&domain.pattern],
            ),
            None,
            ext::REMOVE_DOMAIN,
            ext::remove_domain(&domain.pattern),
        );
    }

    pub(super) fn remove_mapping(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        mapping: ext::Mapping,
    ) {
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.mapping.remove_title",
                &[mapping.title()],
            ),
            None,
            ext::REMOVE_MAPPING,
            ext::id(&mapping.id),
        );
    }

    pub(super) fn remove_redirect(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        redirect: ext::Redirect,
    ) {
        let rest: Vec<ext::Redirect> = self
            .state
            .borrow()
            .redirects
            .iter()
            .filter(|entry| entry.id != redirect.id)
            .cloned()
            .collect();
        self.confirm_delete(
            parent,
            format(
                self.language,
                "extensions.redirect.remove_title",
                &[&redirect.title()],
            ),
            None,
            ext::SAVE_REDIRECTS,
            ext::save_redirects(&rest),
        );
    }

    pub(super) fn show_plugin(
        self: &Rc<Self>,
        parent: &impl IsA<gtk::Widget>,
        plugin: ext::Plugin,
    ) {
        let args = ext::id(&plugin.id);
        let me = Rc::clone(self);
        let parent: gtk::Widget = parent.as_ref().clone();
        let answered = move |answer: Result<Value, String>| {
            let Ok(answer) = answer else { return };
            let details = ext::read_plugin_details(&answer);
            let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
            body.append(&note(&plugin.hostnames.join(", ")));
            body.append(&note(&format(
                me.language,
                "extensions.plugin.lines",
                &[
                    &details.supported.to_string(),
                    &details.partial.to_string(),
                    &details.unsupported.to_string(),
                    &details.deferred.to_string(),
                ],
            )));
            if !details.scripts.is_empty() {
                body.append(&note(&format!(
                    "{}: {}",
                    me.t("extensions.plugin.scripts"),
                    details.scripts.join(", ")
                )));
            }
            me.plugin_redirect_details(&body, &plugin, &details);
            let (report, view) = area(&plugin.name, &details.report, 140);
            view.set_editable(false);
            body.append(&report);
            body.set_width_request(420);
            let dialog = adw::AlertDialog::new(
                Some(&format(
                    me.language,
                    "extensions.plugin.details_title",
                    &[&plugin.name],
                )),
                None,
            );
            dialog.set_extra_child(Some(&body));
            dialog.add_response(CANCEL, me.t("action.close"));
            dialog.set_close_response(CANCEL);
            dialog.present(Some(&parent));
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

    pub(super) fn import_plugin(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (url_box, url) = field(self.language, self.t("extensions.plugin.url"), "");
        let (text_box, pasted) = area(self.t("extensions.plugin.text"), "", 110);
        let source = Rc::new(RefCell::new(String::new()));
        let file = text_button(self.t("extensions.plugin.file"));
        file.set_halign(gtk::Align::Start);
        file.connect_clicked({
            let pasted = pasted.clone();
            let url = url.clone();
            let source = Rc::clone(&source);
            move |button| {
                let Some(window) = button.root().and_downcast::<gtk::Window>() else {
                    return;
                };
                let pasted = pasted.clone();
                let url = url.clone();
                let source = Rc::clone(&source);
                glib::spawn_future_local(async move {
                    let chosen = gtk::FileDialog::new().open_future(Some(&window)).await;
                    let Ok(file) = chosen else { return };
                    let Ok((bytes, _)) = file.load_contents_future().await else {
                        return;
                    };
                    pasted.buffer().set_text(&String::from_utf8_lossy(&bytes));
                    *source.borrow_mut() = file
                        .basename()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    url.set_text("");
                });
            }
        });
        body.append(&url_box);
        body.append(&text_box);
        body.append(&file);
        body.append(&note(self.t("extensions.plugin.note")));
        let me = Rc::clone(self);
        form(
            parent.upcast_ref(),
            self.language,
            self.t("extensions.plugin.title"),
            &body,
            self.t("extensions.import"),
            Box::new(move || {
                let address = url.text().trim().to_owned();
                let content = area_text(&pasted);
                if !address.is_empty() {
                    me.act(ext::IMPORT_URL, json!({ "url": address }));
                } else if !content.trim().is_empty() {
                    me.act(
                        ext::IMPORT_TEXT,
                        ext::plugin_text(&content, &source.borrow()),
                    );
                } else {
                    me.say(Some(me.t("extensions.plugin.url")));
                }
            }),
        );
    }

    pub(super) fn import_root_form(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (certificate_box, certificate) = area(self.t("extensions.root_import.cert"), "", 110);
        let (key_box, key) = area(self.t("extensions.root_import.key"), "", 110);
        body.append(&certificate_box);
        body.append(&key_box);
        body.append(&note(self.t("extensions.root_import.note")));
        let me = Rc::clone(self);
        form(
            parent.upcast_ref(),
            self.language,
            self.t("extensions.root_import.title"),
            &body,
            self.t("extensions.import"),
            Box::new(move || {
                let (cert, private) = (area_text(&certificate), area_text(&key));
                if cert.trim().is_empty() {
                    me.say(Some(me.t("extensions.root_import.cert")));
                } else if private.trim().is_empty() {
                    me.say(Some(me.t("extensions.root_import.key")));
                } else {
                    me.act(ext::ROOT_IMPORT, ext::root_import(&cert, &private));
                }
            }),
        );
    }

    pub(super) fn edit_domain(self: &Rc<Self>, parent: &gtk::Widget, domain: Option<ext::Domain>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (host_box, host) = field(
            self.language,
            self.t("extensions.domain.field"),
            domain.as_ref().map_or("", |domain| domain.pattern.as_str()),
        );
        // Whether the domain is decrypted or never decrypted: two kinds, chosen from a list.
        let kind = gtk::DropDown::from_strings(&[
            self.t("extensions.domain.decrypt"),
            self.t("extensions.domain.exclude"),
        ]);
        kind.set_selected(u32::from(
            domain.as_ref().is_some_and(|domain| domain.exclude),
        ));
        crate::overview_page::name_dropdown(&kind, self.t("extensions.domain.kind"), None);
        body.append(&host_box);
        body.append(&kind);
        body.append(&note(self.t("extensions.domain.note")));
        let heading = match &domain {
            Some(domain) => format(
                self.language,
                "extensions.domain.edit_title",
                &[&domain.pattern],
            ),
            None => self.t("extensions.domain.add_title").to_owned(),
        };
        let confirm = self.t(if domain.is_some() {
            "extensions.confirm.save"
        } else {
            "extensions.confirm.add"
        });
        let me = Rc::clone(self);
        form(
            parent,
            self.language,
            &heading,
            &body,
            confirm,
            Box::new(move || {
                let name = host.text().trim().to_owned();
                if name.is_empty() {
                    me.say(Some(me.t("extensions.domain.field")));
                    return;
                }
                match &domain {
                    Some(domain) => me.act(
                        ext::EDIT_DOMAIN,
                        ext::edit_domain(&domain.pattern, &name, kind.selected() == 1),
                    ),
                    None => me.act(
                        ext::ADD_DOMAIN,
                        ext::add_domain(&name, kind.selected() == 1),
                    ),
                }
            }),
        );
    }

    pub(super) fn edit_mapping(self: &Rc<Self>, parent: &gtk::Widget, mapping: ext::Mapping) {
        let new = mapping.id.is_empty();
        let remote = mapping.kind == "remote";
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (name_box, name) = field(
            self.language,
            self.t("extensions.mapping.name"),
            &mapping.name,
        );
        let kinds = ["url", "prefix", "regex"];
        let labels: Vec<&str> = kinds
            .iter()
            .map(|kind| self.t(&format!("extensions.mapping.match.{kind}")))
            .collect();
        let matching = gtk::DropDown::from_strings(&labels);
        matching.set_selected(
            kinds
                .iter()
                .position(|kind| *kind == mapping.matching)
                .unwrap_or(0) as u32,
        );
        crate::overview_page::name_dropdown(&matching, self.t("extensions.mapping.match"), None);
        let (pattern_box, pattern) = field(
            self.language,
            self.t("extensions.mapping.pattern"),
            &mapping.pattern,
        );
        let (status_box, status) = field(
            self.language,
            self.t("extensions.mapping.status"),
            &mapping.status.to_string(),
        );
        let (headers_box, headers) = area(
            self.t("extensions.mapping.headers"),
            &ext::headers_text(&mapping.headers),
            70,
        );
        let (body_box, content) = area(self.t("extensions.mapping.body"), &mapping.body, 100);
        let (target_box, target) = field(
            self.language,
            self.t("extensions.mapping.target"),
            &mapping.target,
        );
        body.append(&name_box);
        body.append(&matching);
        body.append(&pattern_box);
        if remote {
            body.append(&target_box);
        } else {
            body.append(&status_box);
            body.append(&headers_box);
            body.append(&body_box);
        }
        body.append(&note(self.t("extensions.mapping.note")));
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(480);
        scroll.set_child(Some(&body));
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        holder.append(&scroll);
        let heading = if new {
            self.t("extensions.mapping.add_title").to_owned()
        } else {
            format(
                self.language,
                "extensions.mapping.edit_title",
                &[mapping.title()],
            )
        };
        let confirm = self.t(if new {
            "extensions.confirm.add"
        } else {
            "extensions.confirm.save"
        });
        let me = Rc::clone(self);
        form(
            parent,
            self.language,
            &heading,
            &holder,
            confirm,
            Box::new(move || {
                let mut saved = mapping.clone();
                saved.name = name.text().trim().to_owned();
                saved.matching = kinds[(matching.selected() as usize).min(2)].to_owned();
                saved.pattern = pattern.text().trim().to_owned();
                if saved.pattern.is_empty() {
                    me.say(Some(me.t("extensions.mapping.pattern")));
                    return;
                }
                if remote {
                    saved.target = target.text().trim().to_owned();
                    if saved.target.is_empty() {
                        me.say(Some(me.t("extensions.mapping.target")));
                        return;
                    }
                } else {
                    let Ok(code) = status.text().trim().parse::<u16>() else {
                        me.say(Some(me.t("extensions.mapping.status")));
                        return;
                    };
                    saved.status = code;
                    saved.headers = ext::parse_headers(&area_text(&headers));
                    saved.body = area_text(&content);
                }
                me.act(ext::SAVE_MAPPING, ext::save_mapping(&saved));
            }),
        );
    }

    pub(super) fn edit_redirect(
        self: &Rc<Self>,
        parent: &gtk::Widget,
        redirect: Option<ext::Redirect>,
    ) {
        self.edit_redirect_in(parent, redirect, None);
    }

    /// The form of one redirect: a standalone one, or with `environment` one of that environment.
    pub(super) fn edit_redirect_in(
        self: &Rc<Self>,
        parent: &gtk::Widget,
        redirect: Option<ext::Redirect>,
        environment: Option<String>,
    ) {
        let draft = redirect
            .as_ref()
            .and_then(|redirect| redirect.draft.clone());
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (source_box, source) = field(
            self.language,
            self.t("extensions.redirect.source"),
            draft.as_ref().map_or("", |draft| draft.source.as_str()),
        );
        let (ports_box, ports) = field(
            self.language,
            self.t("extensions.redirect.ports"),
            draft.as_ref().map_or("", |draft| draft.ports.as_str()),
        );
        let kinds = ["any", "tcp", "udp"];
        let network =
            gtk::DropDown::from_strings(&[self.t("extensions.redirect.network.any"), "TCP", "UDP"]);
        network.set_selected(
            kinds
                .iter()
                .position(|kind| Some(*kind) == draft.as_ref().map(|draft| draft.network.as_str()))
                .unwrap_or(0) as u32,
        );
        crate::overview_page::name_dropdown(&network, self.t("extensions.redirect.network"), None);
        let (target_box, target) = field(
            self.language,
            self.t("extensions.redirect.target"),
            redirect
                .as_ref()
                .map_or("", |redirect| redirect.target.as_str()),
        );
        body.append(&source_box);
        body.append(&ports_box);
        body.append(&network);
        body.append(&target_box);
        let heading = self.t(if redirect.is_some() {
            "extensions.redirect.edit_title"
        } else {
            "extensions.redirect.add_title"
        });
        let confirm = self.t(if redirect.is_some() {
            "extensions.confirm.save"
        } else {
            "extensions.confirm.add"
        });
        let me = Rc::clone(self);
        form(
            parent,
            self.language,
            heading,
            &body,
            confirm,
            Box::new(move || {
                let (from, to) = (
                    source.text().trim().to_owned(),
                    target.text().trim().to_owned(),
                );
                if from.is_empty() {
                    me.say(Some(me.t("extensions.redirect.source")));
                } else if to.is_empty() {
                    me.say(Some(me.t("extensions.redirect.target")));
                } else {
                    let network = kinds[(network.selected() as usize).min(2)];
                    let replacing = redirect.as_ref().map(|redirect| redirect.id.as_str());
                    match &environment {
                        Some(id) => me.act(
                            crate::environments::ADD_ENTRY,
                            crate::environments::add_entry(
                                id,
                                &from,
                                ports.text().trim(),
                                network,
                                &to,
                                replacing,
                            ),
                        ),
                        None => me.act(
                            ext::ADD_REDIRECT,
                            ext::add_redirect(&from, ports.text().trim(), network, &to, replacing),
                        ),
                    }
                }
            }),
        );
    }
}
