//! The test environments above the redirects: the choice of the one in use, its direct switch, its entries with
//! what the engine counted for them, and the connection test. The choice and the switch live as long as the page.

use super::*;
use crate::environments as env;

pub(super) struct Widgets {
    pub(super) root: gtk::Box,
    create: gtk::Button,
    add_entry: gtk::Button,
    names: gtk::StringList,
    picker: gtk::DropDown,
    picker_more: gtk::MenuButton,
    direct_row: gtk::ListBoxRow,
    direct: gtk::Switch,
    entries: gtk::ListBox,
}

impl Widgets {
    pub(super) fn new(language: Language) -> Self {
        let t = |id: &str| text(language, id);
        let top = section(t("environment.section"), t("environment.section"));
        let create = text_button(t("environment.new"));
        let add_entry = text_button(t("environment.add_entry"));
        top.actions.append(&create);

        let names = gtk::StringList::new(&[]);
        let picker = gtk::DropDown::new(Some(names.clone()), gtk::Expression::NONE);
        picker.set_valign(gtk::Align::Center);
        crate::overview_page::name_dropdown(&picker, t("environment.picker"), None);
        let picker_more = gtk::MenuButton::new();
        picker_more.set_icon_name("view-more-symbolic");
        picker_more.add_css_class("flat");
        picker_more.set_valign(gtk::Align::Center);
        picker_more.set_tooltip_text(Some(t("environment.section")));
        picker_more.update_property(&[gtk::accessible::Property::Label(&format(
            language,
            "extensions.row_more",
            &[t("environment.section")],
        ))]);
        let (picker_row, picker_line) = list_row_as(t("environment.picker"), true);
        picker_line.append(&picker);
        picker_line.append(&picker_more);
        let direct = gtk::Switch::new();
        direct.set_valign(gtk::Align::Center);
        direct.update_property(&[gtk::accessible::Property::Label(t("environment.direct"))]);
        let (direct_row, direct_line) = list_row_as(t("environment.direct"), true);
        direct_line.append(&quiet(t("environment.direct_note")));
        direct_line.append(&direct);
        top.list.append(&picker_row);
        top.list.append(&direct_row);
        tidy(&top.list);

        let entries = gtk::ListBox::new();
        entries.set_selection_mode(gtk::SelectionMode::None);
        entries.add_css_class("boxed-list");
        entries.update_property(&[gtk::accessible::Property::Label(t("extensions.redirects"))]);
        top.root.append(&entries);
        add_entry.set_halign(gtk::Align::Start);
        top.root.append(&add_entry);
        top.root.append(&note(t("environment.note")));

        Self {
            root: top.root,
            create,
            add_entry,
            names,
            picker,
            picker_more,
            direct_row,
            direct,
            entries,
        }
    }
}

impl Inner {
    pub(super) fn wire_environments(me: &Rc<Self>) {
        let widgets = &me.environment_widgets;
        widgets.picker.connect_selected_notify({
            let me = Rc::downgrade(me);
            move |picker| {
                let Some(me) = me.upgrade() else { return };
                if me.syncing.get() {
                    return;
                }
                let chosen = {
                    let state = me.state.borrow();
                    let environments = &state.environments;
                    if picker.selected() == environments.selected() {
                        return;
                    }
                    environments.id_at(picker.selected()).map(str::to_owned)
                };
                me.act(env::ACTIVATE, env::activate(chosen.as_deref()));
            }
        });
        widgets.direct.connect_active_notify({
            let me = Rc::downgrade(me);
            move |switch| {
                let Some(me) = me.upgrade() else { return };
                if me.syncing.get() {
                    return;
                }
                let id = me.state.borrow().environments.active.clone();
                if let Some(id) = id {
                    me.act(env::SET_DIRECT, env::set_direct(&id, switch.is_active()));
                }
            }
        });
        widgets.create.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.new_environment(button);
                }
            }
        });
        widgets.add_entry.connect_clicked({
            let me = Rc::downgrade(me);
            move |button| {
                if let Some(me) = me.upgrade() {
                    me.edit_environment_entry(button.upcast_ref(), None);
                }
            }
        });
        let items: Vec<(String, Box<dyn Fn()>)> = vec![
            (
                me.t("environment.rename").to_owned(),
                Box::new({
                    let me = Rc::downgrade(me);
                    move || {
                        if let Some(me) = me.upgrade() {
                            me.rename_environment();
                        }
                    }
                }) as Box<dyn Fn()>,
            ),
            (
                me.t("extensions.menu.delete").to_owned(),
                Box::new({
                    let me = Rc::downgrade(me);
                    move || {
                        if let Some(me) = me.upgrade() {
                            me.delete_environment();
                        }
                    }
                }) as Box<dyn Fn()>,
            ),
        ];
        widgets.picker_more.set_popover(Some(&menu_popover(items)));
    }

    fn active_environment(&self) -> Option<env::Environment> {
        self.state
            .borrow()
            .environments
            .active_environment()
            .cloned()
    }

    pub(super) fn draw_environments(self: &Rc<Self>, connected: bool) {
        let (environments, status, probes) = {
            let state = self.state.borrow();
            (
                state.environments.clone(),
                state.environment_status.clone(),
                state.probes.clone(),
            )
        };
        let widgets = &self.environment_widgets;
        let active = environments.active_environment();
        self.syncing.set(true);
        let mut names = vec![self.t("environment.none")];
        names.extend(environments.list.iter().map(|one| one.name.as_str()));
        let shown: Vec<String> = (0..widgets.names.n_items())
            .filter_map(|index| widgets.names.string(index).map(|name| name.to_string()))
            .collect();
        if shown != names {
            widgets.names.splice(0, widgets.names.n_items(), &names);
        }
        if widgets.picker.selected() != environments.selected() {
            widgets.picker.set_selected(environments.selected());
        }
        let direct = active.is_none_or(|one| one.direct);
        if widgets.direct.is_active() != direct {
            widgets.direct.set_active(direct);
        }
        self.syncing.set(false);
        widgets.picker.set_sensitive(connected);
        widgets.direct.set_sensitive(connected);
        widgets.direct_row.set_visible(active.is_some());
        widgets.create.set_sensitive(connected);
        widgets.add_entry.set_visible(active.is_some());
        widgets.add_entry.set_sensitive(connected);
        widgets.picker_more.set_visible(active.is_some());
        widgets.picker_more.set_sensitive(connected);
        widgets.entries.set_visible(active.is_some());
        let signature = format!(
            "{active:?}{status:?}{probes:?}{}",
            self.folded("environment")
        );
        if self.fresh("environments", signature) {
            clear(&widgets.entries);
            if let Some(active) = active {
                self.draw_environment_entries(active, &status, &probes);
            }
        }
    }

    fn draw_environment_entries(
        self: &Rc<Self>,
        environment: &env::Environment,
        status: &env::Status,
        probes: &HashMap<String, String>,
    ) {
        let list = &self.environment_widgets.entries;
        if environment.entries.is_empty() {
            let (row, _) = list_row(self.t("environment.entries_empty"));
            list.append(&row);
        }
        // Five entries at first, as every list the person adds to (N26).
        let total = environment.entries.len();
        let shown = if self.folded("environment") {
            ext::LIST_LIMIT
        } else {
            total
        };
        for entry in environment.entries.iter().take(shown) {
            list.append(&self.environment_entry_row(environment, entry));
            if !status.supported {
                continue;
            }
            let counted = status
                .entries
                .iter()
                .find(|one| one.id == entry.redirect.id);
            // While a test runs its own button says so and takes no second press.
            let testing = self.t("environment.probing");
            let busy = probes
                .get(&entry.redirect.id)
                .is_some_and(|one| one == testing);
            let sentence = match probes.get(&entry.redirect.id).filter(|_| !busy) {
                Some(probe) => probe.clone(),
                None => match counted {
                    Some(counted) => env::status_sentence(self.language, counted),
                    None if entry.udp => self.t("environment.probe_udp").to_owned(),
                    None if entry.probe.is_none() => {
                        self.t("environment.probe_no_target").to_owned()
                    }
                    None => String::new(),
                },
            };
            if sentence.is_empty() && entry.probe.is_none() {
                continue;
            }
            let (row, line) = list_row(&sentence);
            row.add_css_class("numeric");
            if let Some((host, port)) = entry.probe.clone() {
                let button = text_button(if busy {
                    testing
                } else {
                    self.t("environment.probe")
                });
                button.set_sensitive(!busy);
                button.update_property(&[gtk::accessible::Property::Label(&format(
                    self.language,
                    "environment.probe_named",
                    &[&entry.redirect.title()],
                ))]);
                let me = Rc::downgrade(self);
                let id = entry.redirect.id.clone();
                let direct = environment.direct;
                button.connect_clicked(move |_| {
                    if let Some(me) = me.upgrade() {
                        me.probe_target(id.clone(), env::probe(&host, port, direct));
                    }
                });
                line.append(&button);
            } else if entry.udp && counted.is_some() {
                line.append(&quiet(self.t("environment.probe_udp")));
            }
            list.append(&row);
        }
        if total > ext::LIST_LIMIT {
            let label = if self.folded("environment") {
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
            let me = Rc::downgrade(self);
            more.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    me.toggle_fold("environment");
                }
            });
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_child(Some(&more));
            list.append(&row);
        }
        tidy(list);
    }

    fn environment_entry_row(
        self: &Rc<Self>,
        environment: &env::Environment,
        entry: &env::Entry,
    ) -> gtk::ListBoxRow {
        let title = entry.redirect.title();
        let (row, line) = list_row(&title);
        line.append(&switch(
            &format(self.language, "extensions.toggle", &[&title]),
            entry.redirect.enabled,
            {
                let me = Rc::downgrade(self);
                let environment = environment.clone();
                let id = entry.redirect.id.clone();
                move |on| {
                    if let Some(me) = me.upgrade() {
                        let mut entries = environment.entries.clone();
                        for entry in &mut entries {
                            if entry.redirect.id == id {
                                entry.redirect.enabled = on;
                            }
                        }
                        me.act(
                            env::SAVE_ENTRIES,
                            env::save_entries(&environment.id, &entries),
                        );
                    }
                }
            },
        ));
        let mut items: Vec<(String, Box<dyn Fn()>)> = Vec::new();
        if entry.redirect.draft.is_some() {
            let me = Rc::downgrade(self);
            let redirect = entry.redirect.clone();
            let line = line.clone();
            items.push((
                self.t("extensions.menu.edit").to_owned(),
                Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        me.edit_environment_entry(line.upcast_ref(), Some(redirect.clone()));
                    }
                }),
            ));
        }
        {
            let me = Rc::downgrade(self);
            let environment = environment.clone();
            let redirect = entry.redirect.clone();
            let line = line.clone();
            items.push((
                self.t("extensions.menu.delete").to_owned(),
                Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        let mut rest = environment.entries.clone();
                        rest.retain(|entry| entry.redirect.id != redirect.id);
                        me.confirm_removal(
                            line.upcast_ref(),
                            format(
                                me.language,
                                "extensions.redirect.remove_title",
                                &[&redirect.title()],
                            ),
                            None,
                            redirect.title(),
                            env::SAVE_ENTRIES,
                            env::save_entries(&environment.id, &rest),
                        );
                    }
                }),
            ));
        }
        line.append(&more_button(
            &format(self.language, "extensions.row_more", &[&title]),
            items,
        ));
        row
    }

    fn probe_target(self: &Rc<Self>, id: String, args: Value) {
        let testing = self.t("environment.probing").to_owned();
        self.state.borrow_mut().probes.insert(id.clone(), testing);
        self.draw();
        let me = Rc::clone(self);
        let answered = move |answer: Result<Value, String>| {
            let sentence = match answer {
                Ok(answer) => env::probe_sentence(me.language, &answer),
                Err(problem) => {
                    me.say(Some(&problem));
                    None
                }
            };
            match sentence {
                Some(sentence) => me.state.borrow_mut().probes.insert(id, sentence),
                None => me.state.borrow_mut().probes.remove(&id),
            };
            me.draw();
        };
        crate::activity_page::ask_then(
            &self.link,
            env::PROBE,
            args,
            ASK_PATIENCE,
            "the question did not finish",
            Box::new(answered),
        );
    }

    fn new_environment(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (name_box, name) = field(self.language, self.t("environment.name"), "");
        body.append(&name_box);
        body.append(&note(self.t("environment.note")));
        let me = Rc::clone(self);
        form(
            parent.upcast_ref(),
            self.language,
            self.t("environment.new_title"),
            &body,
            self.t("environment.confirm_new"),
            Box::new(move || {
                let name = name.text().trim().to_owned();
                if name.is_empty() {
                    me.say(Some(me.t("environment.name")));
                    return;
                }
                me.create_environment(name);
            }),
        );
    }

    /// Creates and puts in use, as two commands of one change.
    fn create_environment(self: &Rc<Self>, name: String) {
        self.changing.set(self.changing.get() + 1);
        self.say(None);
        let link = Arc::clone(&self.link);
        let job = move || {
            let ask = |command: &'static str, args: Value| link.ask(command, args, CHANGE_PATIENCE);
            env::create_in_use(ask, &name).map(|()| Value::Null)
        };
        let me = Rc::clone(self);
        let answered = move |answer: Result<Value, String>| {
            me.changing.set(me.changing.get().saturating_sub(1));
            if let Err(problem) = answer {
                me.say(Some(&problem));
            }
            me.refresh();
        };
        crate::activity_page::in_background(
            Box::new(job),
            "the question did not finish",
            Box::new(answered),
        );
    }

    fn rename_environment(self: &Rc<Self>) {
        let Some(environment) = self.active_environment() else {
            return;
        };
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let (name_box, name) = field(self.language, self.t("environment.name"), &environment.name);
        body.append(&name_box);
        let me = Rc::clone(self);
        form(
            self.environment_widgets.picker_more.upcast_ref(),
            self.language,
            self.t("environment.rename_title"),
            &body,
            self.t("extensions.confirm.save"),
            Box::new(move || {
                let name = name.text().trim().to_owned();
                if name.is_empty() {
                    me.say(Some(me.t("environment.name")));
                } else {
                    me.act(env::RENAME, env::rename(&environment.id, &name));
                }
            }),
        );
    }

    fn delete_environment(self: &Rc<Self>) {
        let Some(environment) = self.active_environment() else {
            return;
        };
        self.confirm_removal(
            self.environment_widgets.picker_more.upcast_ref(),
            format(
                self.language,
                "environment.remove_title",
                &[&environment.name],
            ),
            Some(self.t("environment.remove_body")),
            environment.name.clone(),
            env::DELETE,
            ext::id(&environment.id),
        );
    }

    /// Asks before deleting `name`, and says so once it is gone.
    #[allow(clippy::too_many_arguments)]
    fn confirm_removal(
        self: &Rc<Self>,
        parent: &gtk::Widget,
        heading: String,
        body: Option<&str>,
        name: String,
        command: &'static str,
        args: Value,
    ) {
        let me = Rc::clone(self);
        let done = format(self.language, "environment.removed", &[&name]);
        ask(
            parent,
            &heading,
            body,
            self.t("extensions.confirm.delete"),
            self.t("extensions.confirm.cancel"),
            true,
            Box::new(move |yes| {
                if yes {
                    me.act_saying(command, args.clone(), Some(done.clone()));
                }
            }),
        );
    }

    /// The redirect editor, saving into the environment in use.
    fn edit_environment_entry(
        self: &Rc<Self>,
        parent: &gtk::Widget,
        redirect: Option<ext::Redirect>,
    ) {
        if let Some(environment) = self.active_environment() {
            self.edit_redirect_in(parent, redirect, Some(environment.id));
        }
    }
}
