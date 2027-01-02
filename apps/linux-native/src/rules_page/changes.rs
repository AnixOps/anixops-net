//! What the page changes: saving, removing and choosing, with the dialogs that ask for it.

use super::*;

impl Inner {
    // ---- Changes

    /// Saves the rule text made on the saved text of `version`. `done` is told whether the core took it, and why
    /// not in the window's words. Until the answer the table and the inspector take no input, so that no second change
    /// is made on the version this one replaces.
    pub(super) fn save(
        self: &Rc<Self>,
        text: String,
        version: Option<String>,
        done: impl FnOnce(&Rc<Inner>, Result<(), String>) + 'static,
    ) {
        self.set_editable(false);
        self.ask(
            rules::SAVE_MY_RULES,
            rules::save_args(&text, version.as_deref()),
            move |this, answer| {
                this.set_editable(true);
                match answer {
                    Ok(answer) => {
                        {
                            let mut state = this.state.borrow_mut();
                            state.document = Document::parse(&text);
                            state.saved = text;
                            state.version = rules::read_saved_version(&answer);
                            state.known = true;
                        }
                        say(&this.error, None);
                        this.draw_mine();
                        this.load_hits();
                        done(this, Ok(()));
                    }
                    Err(reason) => {
                        let reason = rules::save_failure_text(this.language, &reason);
                        say(&this.error, Some(reason.as_str()));
                        // What the core holds is what the table shows, its switches too.
                        this.state.borrow_mut().drawn.clear();
                        this.load();
                        done(this, Err(reason));
                    }
                }
            },
        );
    }

    fn set_editable(&self, editable: bool) {
        self.table.set_sensitive(editable);
        self.inspector_form.set_sensitive(editable);
    }

    /// The inspector's fields as a rule, for the selected rule.
    pub(super) fn apply_inspector(self: &Rc<Self>) {
        if self.syncing.get() {
            return;
        }
        let Some(index) = self.state.borrow().selected else {
            return;
        };
        let (Some(kind), Some(policy)) = (chosen(&self.kind), chosen(&self.policy)) else {
            return;
        };
        let value = self.value.text().trim().to_owned();
        if value.is_empty() {
            say(&self.error, Some(self.text("rules.value.empty")));
            return;
        }
        let mut rule = Rule::new(&kind, &value, &policy);
        rule.no_resolve = self.no_resolve.is_active();
        let (mut document, version) = self.editing();
        rule.enabled = document.rules().get(index).is_none_or(|rule| rule.enabled);
        if !document.replace(index, rule) || document.text() == self.state.borrow().saved {
            return;
        }
        self.save(document.text(), version, |_, _| {});
    }

    /// A copy of the rules to change, and the version it was read at.
    fn editing(&self) -> (Document, Option<String>) {
        let state = self.state.borrow();
        (state.document.clone(), state.version.clone())
    }

    /// The switch of a rule's row.
    pub(super) fn switch_rule(self: &Rc<Self>, index: usize, enabled: bool) {
        let (mut document, version) = self.editing();
        if document.set_enabled(index, enabled) {
            self.save(document.text(), version, |_, _| {});
        }
    }

    pub(super) fn confirm_remove(self: &Rc<Self>, button: &gtk::Button) {
        let Some(index) = self.state.borrow().selected else {
            return;
        };
        // The rules as the question names them: a change made elsewhere meanwhile refuses the removal.
        let (asked, version) = self.editing();
        let Some(label) = asked.rules().get(index).map(|rule| rule.label()) else {
            return;
        };
        let heading = client_strings::format(self.language, "rules.remove.confirm", &[&label]);
        let question = adw::AlertDialog::new(Some(&heading), None);
        question.add_response("cancel", self.text("action.cancel"));
        question.add_response("confirm", self.text("rules.remove"));
        question.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
        // Enter removes nothing: the answer that is ready is the harmless one.
        question.set_default_response(Some("cancel"));
        question.set_close_response("cancel");
        question.connect_response(None, {
            let this = Rc::clone(self);
            move |_, response| {
                if response != "confirm" {
                    return;
                }
                let mut document = asked.clone();
                if document.remove(index) {
                    this.state.borrow_mut().selected = None;
                    this.save(document.text(), version.clone(), |_, _| {});
                }
            }
        });
        question.present(Some(button));
    }

    /// The routing mode is an instant choice: the core restarts a running engine on it and refuses what it cannot do,
    /// and the buttons go back to what the core holds.
    pub(super) fn choose_routing(self: &Rc<Self>, mode: Routing) {
        self.ask(
            "set_routing_mode",
            json!({ "mode": mode.name() }),
            |this, answer| {
                match answer {
                    Ok(_) => say(&this.trouble, None),
                    Err(reason) => say(&this.trouble, Some(reason.as_str())),
                }
                this.load_routing();
            },
        );
    }

    pub(super) fn choose_preset(self: &Rc<Self>, preset: Preset) {
        self.ask(
            Preset::SET,
            preset.args(),
            move |this, answer| match answer {
                Ok(_) => {
                    this.state.borrow_mut().preset = preset;
                    say(&this.dns_error, None);
                    this.draw_dns_choice();
                }
                Err(reason) => {
                    say(&this.dns_error, Some(reason.as_str()));
                    this.draw_dns_choice();
                }
            },
        );
    }

    /// Fake-IP is an instant switch: the core decides, and a refusal puts the switch back.
    pub(super) fn toggle_fake_ip(self: &Rc<Self>, on: bool) {
        let mut custom = self.state.borrow().custom.clone();
        if custom.fake_ip == on {
            return;
        }
        custom.fake_ip = on;
        self.ask(
            CustomDns::SAVE,
            custom.args(),
            move |this, answer| match answer {
                Ok(_) => {
                    this.state.borrow_mut().custom.fake_ip = on;
                    say(&this.dns_error, None);
                }
                Err(reason) => {
                    say(
                        &this.dns_error,
                        Some(&dns_failure_text(this.language, &reason)),
                    );
                    this.draw_dns_text(false);
                }
            },
        );
    }

    pub(super) fn save_custom(self: &Rc<Self>) {
        let custom = CustomDns {
            servers: text_of(&self.dns_servers),
            rules: text_of(&self.dns_rules),
            hosts: text_of(&self.dns_hosts),
            fake_ip: self.fake_ip.is_active(),
        };
        self.dns_saved.set_visible(false);
        self.ask(
            CustomDns::SAVE,
            custom.args(),
            move |this, answer| match answer {
                Ok(_) => {
                    this.state.borrow_mut().custom = custom;
                    say(&this.dns_error, None);
                    this.dns_saved.set_visible(true);
                }
                Err(reason) => say(
                    &this.dns_error,
                    Some(&dns_failure_text(this.language, &reason)),
                ),
            },
        );
    }

    /// Saves or removes a data list or a device name, and reads both lists again.
    pub(super) fn change_data(self: &Rc<Self>, command: &'static str, args: Value) {
        self.ask(command, args, |this, answer| {
            match answer {
                Ok(_) => say(&this.data_error, None),
                Err(reason) => say(&this.data_error, Some(reason.as_str())),
            }
            this.load();
        });
    }

    // ---- Dialogs

    pub(super) fn open_add(self: &Rc<Self>, parent: &gtk::Button) {
        let kind = combo(self.text("rules.field.kind"), &KINDS);
        let value = adw::EntryRow::new();
        value.set_title(self.text("rules.field.value"));
        let policy = combo(self.text("rules.field.policy"), &POLICIES);
        let group = adw::PreferencesGroup::new();
        group.add(&kind);
        group.add(&value);
        group.add(&policy);
        let problem = problem_label();
        let confirm = gtk::Button::with_label(self.text("rules.add.confirm"));
        confirm.add_css_class("suggested-action");
        confirm.set_halign(gtk::Align::End);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&group);
        form.append(&problem);
        form.append(&confirm);
        let dialog = dialog_of(self.text("rules.add.title"), &form, 420);
        let send = {
            let this = Rc::clone(self);
            let dialog = dialog.clone();
            let (kind, value, policy, problem) =
                (kind.clone(), value.clone(), policy.clone(), problem.clone());
            move || {
                let text = value.text().trim().to_owned();
                if text.is_empty() {
                    say(&problem, Some(this.text("rules.value.empty")));
                    return;
                }
                let (Some(kind), Some(policy)) = (
                    KINDS.get(kind.selected() as usize),
                    POLICIES.get(policy.selected() as usize),
                ) else {
                    return;
                };
                let (mut document, version) = this.editing();
                let after = this.state.borrow().selected;
                document.insert(after, Rule::new(kind, &text, policy));
                let (dialog, problem) = (dialog.clone(), problem.clone());
                this.save(document.text(), version, move |_, done| match done {
                    Ok(()) => {
                        dialog.close();
                    }
                    Err(reason) => say(&problem, Some(reason.as_str())),
                });
            }
        };
        confirm.connect_clicked({
            let send = send.clone();
            move |_| send()
        });
        value.connect_entry_activated(move |_| send());
        dialog.present(Some(parent));
    }

    pub(super) fn open_edit(self: &Rc<Self>, parent: &gtk::Button) {
        let saved = self.state.borrow().saved.clone();
        let version = Rc::new(RefCell::new(self.state.borrow().version.clone()));
        let (scroller, view) = text_field("rules-my-rules", self.text("rules.my_rules"), 260);
        view.buffer().set_text(&saved);
        let note = quiet(self.text("rules.my_edit.note"));
        let problem = problem_label();
        let save = gtk::Button::with_label(self.text("rules.my_save"));
        save.set_widget_name("rules-my-save");
        save.add_css_class("suggested-action");
        save.set_sensitive(false);
        let revert = gtk::Button::with_label(self.text("rules.my_revert"));
        revert.set_widget_name("rules-my-revert");
        revert.set_sensitive(false);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&revert);
        buttons.append(&save);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&note);
        form.append(&quiet(self.text("rules.my_edit.disabled")));
        form.append(&scroller);
        form.append(&problem);
        form.append(&buttons);
        let dialog = dialog_of(self.text("rules.my_edit.title"), &form, 560);
        // What the core saved last: Save and Revert are for what differs from it.
        let base = Rc::new(RefCell::new(saved));
        view.buffer().connect_changed({
            let (view, save, revert, base) =
                (view.clone(), save.clone(), revert.clone(), Rc::clone(&base));
            move |_| {
                let changed = text_of(&view) != *base.borrow();
                save.set_sensitive(changed);
                revert.set_sensitive(changed);
            }
        });
        revert.connect_clicked({
            let this = Rc::clone(self);
            let (view, base, problem) = (view.clone(), Rc::clone(&base), problem.clone());
            let version = Rc::clone(&version);
            move |_| {
                // What the core holds now, which after a refused save is not what the dialog opened with.
                let latest = this.state.borrow().saved.clone();
                *version.borrow_mut() = this.state.borrow().version.clone();
                *base.borrow_mut() = latest.clone();
                view.buffer().set_text(&latest);
                say(&problem, None);
            }
        });
        save.connect_clicked({
            let this = Rc::clone(self);
            let (view, base, problem) = (view.clone(), Rc::clone(&base), problem.clone());
            move |_| {
                let text = text_of(&view);
                let (view, base, problem) = (view.clone(), Rc::clone(&base), problem.clone());
                let (loaded, version) = (version.borrow().clone(), Rc::clone(&version));
                this.save(text.clone(), loaded, move |this, done| match done {
                    Ok(()) => {
                        *version.borrow_mut() = this.state.borrow().version.clone();
                        *base.borrow_mut() = text;
                        // Notifies the buffer's change handler, which turns the buttons off.
                        let again = text_of(&view);
                        view.buffer().set_text(&again);
                        say(&problem, None);
                    }
                    Err(reason) => say(&problem, Some(reason.as_str())),
                });
            }
        });
        dialog.present(Some(parent));
    }

    pub(super) fn open_test(self: &Rc<Self>, parent: &gtk::Button) {
        let host = adw::EntryRow::new();
        host.set_title(self.text("rules.test_input"));
        host.set_widget_name("rules-test-input");
        let port = adw::EntryRow::new();
        port.set_title(self.text("rules.test.port"));
        port.set_input_purpose(gtk::InputPurpose::Digits);
        let protocol = combo(
            self.text("rules.test.protocol"),
            &[self.text("rules.test.tcp"), self.text("rules.test.udp")],
        );
        let process = adw::EntryRow::new();
        process.set_title(self.text("rules.test.process"));
        let group = adw::PreferencesGroup::new();
        group.add(&host);
        group.add(&port);
        group.add(&protocol);
        group.add(&process);
        let note = quiet(self.text("rules.test.note"));
        let run = gtk::Button::with_label(self.text("rules.test_run"));
        run.set_widget_name("rules-test-run");
        run.add_css_class("suggested-action");
        run.set_halign(gtk::Align::End);
        run.set_sensitive(false);
        let result_title = gtk::Label::new(Some(self.text("rules.test_result")));
        result_title.set_xalign(0.0);
        result_title.set_widget_name("rules-test-result");
        result_title.add_css_class("heading");
        let result = gtk::Label::new(None);
        result.set_xalign(0.0);
        result.set_wrap(true);
        result.set_selectable(true);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&note);
        form.append(&group);
        form.append(&run);
        form.append(&result_title);
        form.append(&result);
        let dialog = dialog_of(self.text("rules.test.title"), &form, 460);
        host.connect_changed({
            let run = run.clone();
            move |host| run.set_sensitive(!host.text().trim().is_empty())
        });
        let ask = {
            let this = Rc::clone(self);
            let (host, port, protocol, process, result) = (
                host.clone(),
                port.clone(),
                protocol.clone(),
                process.clone(),
                result.clone(),
            );
            move || {
                let draft = TestDraft {
                    host: host.text().to_string(),
                    port: port.text().to_string(),
                    udp: protocol.selected() == 1,
                    process: process.text().to_string(),
                };
                let (command, args) = match draft.request() {
                    Ok(request) => request,
                    Err(id) => {
                        result.remove_css_class("mesh-quiet");
                        result.add_css_class("error");
                        result.set_label(this.text(id));
                        return;
                    }
                };
                let result = result.clone();
                this.ask(command, args, move |this, answer| {
                    result.remove_css_class("error");
                    match answer {
                        Ok(answer) => {
                            result.set_label(&rules::read_test(&answer, this.language).join("\n"));
                        }
                        Err(reason) => {
                            result.add_css_class("error");
                            result.set_label(&reason);
                        }
                    }
                });
            }
        };
        run.connect_clicked({
            let ask = ask.clone();
            move |_| ask()
        });
        host.connect_entry_activated(move |_| ask());
        dialog.present(Some(parent));
    }

    /// A dialog of two entries and the button that sends them, for a data list or a device name.
    fn open_pair(
        self: &Rc<Self>,
        parent: &gtk::Button,
        title: &str,
        first: &str,
        second: &str,
        command: &'static str,
        keys: (&'static str, &'static str),
    ) {
        let one = adw::EntryRow::new();
        one.set_title(first);
        let two = adw::EntryRow::new();
        two.set_title(second);
        let group = adw::PreferencesGroup::new();
        group.add(&one);
        group.add(&two);
        let problem = problem_label();
        let confirm = gtk::Button::with_label(self.text("rules.add.confirm"));
        confirm.add_css_class("suggested-action");
        confirm.set_halign(gtk::Align::End);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
        form.append(&group);
        form.append(&problem);
        form.append(&confirm);
        let dialog = dialog_of(title, &form, 460);
        let send = {
            let this = Rc::clone(self);
            let dialog = dialog.clone();
            let (one, two, problem) = (one.clone(), two.clone(), problem.clone());
            move || {
                let (a, b) = (one.text().trim().to_owned(), two.text().trim().to_owned());
                if a.is_empty() || b.is_empty() {
                    say(&problem, Some(this.text("rules.value.empty")));
                    return;
                }
                let (dialog, problem) = (dialog.clone(), problem.clone());
                this.ask(
                    command,
                    json!({ keys.0: a, keys.1: b }),
                    move |this, answer| match answer {
                        Ok(_) => {
                            dialog.close();
                            say(&this.data_error, None);
                            this.load();
                        }
                        Err(reason) => say(&problem, Some(reason.as_str())),
                    },
                );
            }
        };
        confirm.connect_clicked({
            let send = send.clone();
            move |_| send()
        });
        two.connect_entry_activated(move |_| send());
        dialog.present(Some(parent));
    }

    pub(super) fn open_data_add(self: &Rc<Self>, parent: &gtk::Button) {
        self.open_pair(
            parent,
            self.text("rules.data_list_add.title"),
            self.text("rules.data.name"),
            self.text("rules.data.url"),
            rules::SAVE_DATA_SOURCE,
            ("name", "url"),
        );
    }

    pub(super) fn open_device_add(self: &Rc<Self>, parent: &gtk::Button) {
        self.open_pair(
            parent,
            self.text("rules.device_add.title"),
            self.text("rules.device.address"),
            self.text("rules.device.name"),
            rules::SAVE_DEVICE,
            ("address", "name"),
        );
    }
}
