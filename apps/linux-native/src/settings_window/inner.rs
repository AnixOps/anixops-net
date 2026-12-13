//! What the settings window does once it is built: its signals, the update check and the rules.

use super::*;

impl Inner {
    pub(super) fn t(&self, id: &str) -> &'static str {
        text(self.language, id)
    }

    /// Hooks the controls up to the core.
    pub(super) fn connect(this: &Rc<Self>) {
        let w = &this.widgets;
        // A switch that takes effect at once: the command and its arguments for the value the user chose.
        let wire = |switch: &gtk::Switch, make: fn(&Rc<Inner>, bool) -> (&'static str, Value)| {
            let weak = Rc::downgrade(this);
            switch.connect_active_notify(move |switch| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let (command, args) = make(&this, switch.is_active());
                Inner::send(&this, command, args, |_, _| {});
            });
        };
        // The five switches `save_preferences` holds go together: each sends the others as they stand.
        wire(&w.start_after_login, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(0, on))
        });
        wire(&w.auto_connect, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(1, on))
        });
        wire(&w.auto_update_subscriptions, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(2, on))
        });
        wire(&w.auto_recover, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(3, on))
        });
        wire(&w.auto_fastest, |this, on| {
            (settings::SAVE_PREFERENCES, this.preference_args(4, on))
        });
        // TUN mode: saved for the next connection, or the running one is opened again the new way.
        wire(&w.tun, |_, on| ("set_tun_mode", json!({ "enabled": on })));
        w.mode.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let mode = AppMode::ALL
                    .get(popup.selected() as usize)
                    .copied()
                    .unwrap_or_default();
                let chosen = AppPrefs {
                    mode: Some(mode),
                    ..AppPrefs::load()
                };
                if let Err(problem) = chosen.save() {
                    this.fail(&problem);
                }
                if let Some((_, moved)) = this.mode.borrow().as_ref() {
                    moved(mode);
                };
            }
        });
        wire(&w.block_quic, |_, on| {
            (settings::SET_BLOCK_QUIC, json!({ "enabled": on }))
        });
        wire(&w.gateway.switch, |_, on| {
            (crate::settings_gateway::SET, json!({ "enabled": on }))
        });
        wire(&w.crash_reports, |_, on| {
            (settings::SET_CRASH_REPORTS, json!({ "enabled": on }))
        });
        wire(&w.metrics, |_, on| {
            (settings::SET_METRICS, json!({ "enabled": on }))
        });
        wire(&w.agent_read, |this, on| {
            (
                settings::SET_AGENT_ACCESS,
                AgentAccess::args(on, &this.agent_now().content, None),
            )
        });
        wire(&w.agent_act, |this, on| {
            let now = this.agent_now();
            (
                settings::SET_AGENT_ACCESS,
                AgentAccess::args(now.read, &now.content, Some(on)),
            )
        });
        wire(&w.notifications, |this, on| {
            (
                settings::NOTIFICATIONS,
                Notifications::args(this.language, on),
            )
        });
        wire(&w.on_demand_enabled, |this, on| {
            (settings::ON_DEMAND, this.rules_update(Edit::Enabled(on)))
        });

        w.agent_content.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let level = AgentAccess::LEVELS
                    .get(popup.selected() as usize)
                    .copied()
                    .unwrap_or("summary");
                let args = AgentAccess::args(this.agent_now().read, level, None);
                Inner::send(&this, settings::SET_AGENT_ACCESS, args, |_, _| {});
            }
        });

        for (popup, other_wifi) in [(&w.other_wifi, true), (&w.other, false)] {
            let weak = Rc::downgrade(this);
            popup.connect_selected_notify(move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let action = Action::ALL
                    .get(popup.selected() as usize)
                    .copied()
                    .unwrap_or(Action::Connect);
                let edit = if other_wifi {
                    Edit::OtherWifi(action)
                } else {
                    Edit::Other(action)
                };
                Inner::send(
                    &this,
                    settings::ON_DEMAND,
                    this.rules_update(edit),
                    |_, _| {},
                );
            });
        }

        // Buttons that run something in the core and say what came of it under their group.
        w.restore.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                let Some(this) = weak.upgrade() else { return };
                Inner::send(&this, settings::RESTORE, json!({}), |this, result| {
                    if result.is_ok() {
                        this.say(&this.widgets.restore_done, this.t("settings.restore.done"));
                    }
                });
            }
        });
        w.validate.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                let Some(this) = weak.upgrade() else { return };
                Inner::send(&this, settings::VALIDATE, json!({}), |this, result| {
                    if let Ok(answer) = result {
                        let words = settings::validate_result(this.language, answer);
                        this.say(&this.widgets.validate_result, &words);
                    }
                });
            }
        });
        w.restart.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                let Some(this) = weak.upgrade() else { return };
                Inner::send(&this, settings::RESTART, json!({}), |this, result| {
                    if result.is_ok() {
                        this.say(&this.widgets.restart_done, this.t("settings.restart.done"));
                    }
                });
            }
        });

        // The check for a newer version.
        w.update_check.connect_clicked({
            let weak = Rc::downgrade(this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    Inner::check_update(&this);
                }
            }
        });
        w.update_open.connect_clicked({
            let weak = Rc::downgrade(this);
            move |button| {
                let Some(this) = weak.upgrade() else { return };
                let page = match &*this.update.borrow() {
                    UpdateState::Done(Outcome::Available { page, .. }) => Some(page.clone()),
                    _ => None,
                };
                if let Some(page) = page {
                    let window = button.root().and_downcast::<gtk::Window>();
                    gtk::UriLauncher::new(&page).launch(
                        window.as_ref(),
                        gtk::gio::Cancellable::NONE,
                        |_| {},
                    );
                }
            }
        });
        w.update_copy.connect_clicked({
            let weak = Rc::downgrade(this);
            move |button| {
                let Some(this) = weak.upgrade() else { return };
                let command = match &*this.update.borrow() {
                    UpdateState::Done(Outcome::Available { command, .. }) => command.clone(),
                    _ => None,
                };
                if let Some(command) = command {
                    button.clipboard().set_text(&command);
                    let words = this.widgets.update_copy_words.clone();
                    words.set_label(this.t("settings.update.copied"));
                    // The words come back after a moment, in the button's own place (no toast).
                    let language = this.language;
                    glib::timeout_add_local_once(COPIED_FOR, move || {
                        words.set_label(text(language, "settings.update.copy"));
                    });
                }
            }
        });

        // The window's own settings.
        w.appearance.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let appearance = match popup.selected() {
                    1 => Appearance::Light,
                    2 => Appearance::Dark,
                    _ => Appearance::System,
                };
                let mut prefs = this.prefs.get();
                prefs.appearance = appearance;
                this.prefs.set(prefs);
                adw::StyleManager::default().set_color_scheme(match appearance {
                    Appearance::System => adw::ColorScheme::Default,
                    Appearance::Light => adw::ColorScheme::ForceLight,
                    Appearance::Dark => adw::ColorScheme::ForceDark,
                });
                if let Err(problem) = prefs.save() {
                    this.fail(&problem);
                }
            }
        });
        w.language.connect_selected_notify({
            let weak = Rc::downgrade(this);
            move |popup| {
                let Some(this) = weak.upgrade() else { return };
                if this.syncing.get() {
                    return;
                }
                let mut prefs = this.prefs.get();
                prefs.language = match popup.selected() {
                    1 => Some(Language::Chinese),
                    2 => Some(Language::TraditionalChinese),
                    3 => Some(Language::English),
                    _ => None,
                };
                this.prefs.set(prefs);
                if let Err(problem) = prefs.save() {
                    this.fail(&problem);
                }
            }
        });

        this.window.connect_destroy({
            let weak = Rc::downgrade(this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.closed.set(true);
                }
            }
        });
        // The core is asked again while the window is open.
        glib::timeout_add_seconds_local(REFRESH_SECONDS, {
            let weak = Rc::downgrade(this);
            move || match weak.upgrade() {
                Some(this) if !this.closed.get() => {
                    if this.window.is_visible() {
                        Inner::refresh(&this);
                    }
                    glib::ControlFlow::Continue
                }
                _ => glib::ControlFlow::Break,
            }
        });
    }

    /// Asks the core for the newest version, on another thread, and shows what it says.
    fn check_update(this: &Rc<Self>) {
        if matches!(*this.update.borrow(), UpdateState::Checking) {
            return;
        }
        this.show_update(UpdateState::Checking);
        let link = Arc::clone(&this.link);
        let task =
            gio::spawn_blocking(move || link.ask(settings_update::CHECK, json!({}), UPDATE_CHECK));
        let this = Rc::clone(this);
        glib::spawn_future_local(async move {
            let result = task
                .await
                .unwrap_or_else(|_| Err("update.unreachable: closed".to_owned()));
            if !this.closed.get() {
                this.show_update(settings_update::state_of(&result, this.deb));
            }
        });
    }

    /// Puts a state of the check on the update group: the line that says it, and the rows that belong to it.
    pub(super) fn show_update(&self, state: UpdateState) {
        let w = &self.widgets;
        let words = settings_update::status_words(self.language, &state);
        if w.update_status.label().as_str() != words {
            w.update_status.set_label(&words);
        }
        w.update_status_row.set_visible(!words.is_empty());
        let available = match &state {
            UpdateState::Done(Outcome::Available { command, .. }) => Some(command.is_some()),
            _ => None,
        };
        w.update_open_row.set_visible(available.is_some());
        w.update_copy_row.set_visible(available == Some(true));
        w.update_manual
            .set_visible(available == Some(false) && !self.deb);
        w.update_check
            .set_sensitive(!matches!(state, UpdateState::Checking));
        *self.update.borrow_mut() = state;
    }

    /// The arguments of `save_preferences` with switch number `changed` (login, connect, update subscriptions, recover,
    /// fastest) at `on` and the others as they stand.
    fn preference_args(&self, changed: usize, on: bool) -> Value {
        let w = &self.widgets;
        let mut state = [
            w.start_after_login.is_active(),
            w.auto_connect.is_active(),
            w.auto_update_subscriptions.is_active(),
            w.auto_recover.is_active(),
            w.auto_fastest.is_active(),
        ];
        state[changed] = on;
        settings::preference_args(state[0], state[1], state[2], state[3], state[4])
    }

    /// The arguments of `on_demand_settings` that make `edit` to the rules as they are shown.
    fn rules_update(&self, edit: Edit) -> Value {
        match self.last.borrow().as_ref() {
            Some(bundle) => bundle.on_demand.update(edit),
            None => OnDemand::read(&Value::Null).update(edit),
        }
    }

    /// What the core holds about AI tools, as the window last saw it.
    fn agent_now(&self) -> AgentAccess {
        self.last
            .borrow()
            .as_ref()
            .map(|bundle| bundle.agent.clone())
            .unwrap_or_default()
    }

    /// The content level and the action switch are offered while reading is on and the core is there.
    fn update_agent_content(&self, read: bool) {
        let offered = read && !self.unreachable.get();
        self.widgets.agent_content.set_sensitive(offered);
        self.widgets.agent_act.set_sensitive(offered);
    }

    pub(super) fn say(&self, label: &gtk::Label, words: &str) {
        label.set_label(words);
        label.set_visible(!words.is_empty());
    }

    /// Why a change did not work, in the core's words.
    fn fail(&self, problem: &str) {
        let problem = crate::settings_gateway::failure_text(self.language, problem);
        let words = client_strings::format(self.language, "settings.failed", &[&problem]);
        self.say(&self.widgets.notice, &words);
    }

    /// Sends a change to the core on another thread. `after` sees the answer on this one; the controls are put
    /// back to what the core holds, whether it took the change or not.
    fn send(
        this: &Rc<Self>,
        command: &'static str,
        args: Value,
        after: impl Fn(&Rc<Inner>, &Result<Value, String>) + 'static,
    ) {
        this.epoch.set(this.epoch.get() + 1);
        let link = Arc::clone(&this.link);
        let task = gio::spawn_blocking(move || link.ask(command, args, CHANGE));
        let this = Rc::clone(this);
        glib::spawn_future_local(async move {
            let result = task.await.unwrap_or_else(|_| Err("closed".to_owned()));
            match &result {
                Ok(_) => this.say(&this.widgets.notice, ""),
                Err(problem) => this.fail(problem),
            }
            after(&this, &result);
            // A change moves the epoch again, so that what was asked before it is not drawn.
            this.epoch.set(this.epoch.get() + 1);
            Inner::refresh(&this);
        });
    }

    /// Asks the core for everything the window shows, unless a question is still out.
    pub(super) fn refresh(this: &Rc<Self>) {
        if this.asking.get() || this.closed.get() {
            return;
        }
        this.asking.set(true);
        let epoch = this.epoch.get();
        let link = Arc::clone(&this.link);
        let language = this.language;
        let task = gio::spawn_blocking(move || -> Result<Bundle, String> {
            Ok(Bundle {
                basics: Basics::read(&link.ask(settings::SNAPSHOT, json!({}), ASK)?),
                health: Health::read(&link.ask(settings::HEALTH, json!({}), ASK)?),
                notifications: Notifications::read(&link.ask(
                    settings::NOTIFICATIONS,
                    Notifications::ask(language),
                    ASK,
                )?),
                on_demand: OnDemand::read(&link.ask(settings::ON_DEMAND, json!({}), ASK)?),
                agent: AgentAccess::read(&link.ask(settings::AGENT_ACCESS, json!({}), ASK)?),
                agent_log: AgentLogEntry::read_all(
                    &link.ask(settings::AGENT_ACCESS_LOG, json!({}), ASK)?,
                    AGENT_LOG_ROWS,
                ),
                // A core without the gateway (or one that refuses) leaves the group off, not the window unreachable.
                gateway: Gateway::read(
                    &link
                        .ask(crate::settings_gateway::STATUS, json!({}), ASK)
                        .unwrap_or(Value::Null),
                ),
            })
        });
        let this = Rc::clone(this);
        glib::spawn_future_local(async move {
            let result = task.await.unwrap_or_else(|_| Err("closed".to_owned()));
            this.asking.set(false);
            if this.closed.get() || this.epoch.get() != epoch {
                return;
            }
            match result {
                Ok(bundle) => {
                    Inner::show_unreachable(&this, false);
                    Inner::apply(&this, &bundle);
                    *this.last.borrow_mut() = Some(bundle);
                }
                Err(_) => Inner::show_unreachable(&this, true),
            }
        });
    }

    /// Without the core nothing can be changed: the controls wait, and the window says why.
    pub(super) fn show_unreachable(this: &Rc<Self>, unreachable: bool) {
        this.unreachable.set(unreachable);
        for widget in &this.widgets.needs_core {
            widget.set_sensitive(!unreachable);
        }
        this.update_agent_content(this.agent_now().read);
        if unreachable {
            this.say(&this.widgets.notice, this.t("settings.unreachable"));
        } else if this.widgets.notice.text() == this.t("settings.unreachable") {
            this.say(&this.widgets.notice, "");
        }
    }

    /// Puts what the core holds on the controls. Only a change is written to a switch or a pop-up.
    fn apply(this: &Rc<Self>, bundle: &Bundle) {
        let w = &this.widgets;
        this.syncing.set(true);
        let set = |switch: &gtk::Switch, wanted: bool| {
            if switch.is_active() != wanted {
                switch.set_active(wanted);
            }
        };
        set(&w.start_after_login, bundle.basics.start_after_login);
        set(&w.auto_connect, bundle.basics.auto_connect);
        set(&w.tun, bundle.basics.tun);
        set(
            &w.auto_update_subscriptions,
            bundle.basics.auto_update_subscriptions,
        );
        set(&w.auto_recover, bundle.basics.auto_recover);
        set(&w.auto_fastest, bundle.basics.auto_fastest);
        set(&w.block_quic, bundle.basics.block_quic);
        w.gateway.apply(&bundle.gateway);
        set(&w.on_demand_enabled, bundle.on_demand.enabled());
        set(&w.notifications, bundle.notifications.any());
        set(&w.crash_reports, bundle.health.crash_reports);
        set(&w.metrics, bundle.health.metrics_enabled);
        set(&w.agent_read, bundle.agent.read);
        set(&w.agent_act, bundle.agent.act);
        let level = bundle.agent.level_index();
        if w.agent_content.selected() != level {
            w.agent_content.set_selected(level);
        }
        let choose = |popup: &gtk::DropDown, action: Action| {
            let at = Action::ALL
                .iter()
                .position(|candidate| *candidate == action)
                .unwrap_or(0) as u32;
            if popup.selected() != at {
                popup.set_selected(at);
            }
        };
        choose(&w.other_wifi, bundle.on_demand.other_wifi());
        choose(&w.other, bundle.on_demand.other());
        this.syncing.set(false);
        this.update_agent_content(bundle.agent.read);
        if this.shown_log.borrow().as_deref() != Some(bundle.agent_log.as_slice()) {
            // Rebuilt only when the log differs.
            Inner::draw_agent_log(this, &bundle.agent_log);
        }

        let language = this.language;
        w.core_status
            .set_label(&settings::core_state(language, &bundle.basics.core_label));
        w.system_proxy
            .set_label(&settings::proxy_state(language, &bundle.basics.proxy_label));
        w.integrity.set_label(&settings::integrity_state(
            language,
            &bundle.health.integrity,
        ));
        w.cold_start
            .set_label(&settings::cold_start(language, bundle.health.cold_start_ms));
        let address = bundle
            .health
            .metrics_address
            .clone()
            .or_else(|| bundle.health.metrics_error.clone());
        w.metrics_row.set_visible(address.is_some());
        w.metrics_address
            .set_label(address.as_deref().unwrap_or_default());

        let rules = bundle.on_demand.rules();
        if *this.shown_rules.borrow() != rules {
            // Rebuilt only when the rules differ, so that a pop-up the user has open is not torn down.
            Inner::draw_rules(this, &rules);
        }
    }

    /// Fills the list of the AI tools' requests, newest first: time, request and what came of it; or the line that
    /// says there are none. The button that clears the log is the last row, made on the first fill and then kept: a
    /// button replaced between an activation and its `clicked` (a moment later) would lose the click.
    pub(super) fn draw_agent_log(this: &Rc<Self>, entries: &[AgentLogEntry]) {
        let list = &this.widgets.agent_log;
        let kept = list
            .last_child()
            .filter(|row| row.widget_name().as_str() == "agent-log-clear-row");
        while let Some(child) = list
            .first_child()
            .filter(|child| Some(child) != kept.as_ref())
        {
            list.remove(&child);
        }
        let t = |id: &str| text(this.language, id);
        if entries.is_empty() {
            let empty = gtk::Label::new(Some(t("settings.agent_log.empty")));
            empty.set_xalign(0.0);
            empty.add_css_class("mesh-quiet");
            empty.set_margin_start(12);
            empty.set_margin_end(12);
            empty.set_hexpand(true);
            list.insert(&plain_row(&centred(&empty), false), 0);
        }
        for (index, entry) in entries.iter().enumerate() {
            let time = glib::DateTime::from_unix_local((entry.at_ms / 1000) as i64)
                .ok()
                .and_then(|at| at.format("%m-%d %H:%M:%S").ok())
                .map(|at| at.to_string())
                .unwrap_or_default();
            let outcome = t(settings::agent_outcome_wording(&entry.outcome));
            let when = gtk::Label::new(Some(&time));
            when.add_css_class("mesh-quiet");
            when.add_css_class("numeric");
            let call = gtk::Label::new(Some(&entry.call));
            call.set_xalign(0.0);
            call.set_hexpand(true);
            call.set_ellipsize(gtk::pango::EllipsizeMode::End);
            call.add_css_class("monospace");
            let result = gtk::Label::new(Some(outcome));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            line.set_margin_start(12);
            line.set_margin_end(12);
            let call_cell = centred(&call);
            call_cell.set_hexpand(true);
            line.append(&centred(&when));
            line.append(&call_cell);
            line.append(&centred(&result));
            let item = plain_row(&line, index > 0);
            item.update_property(&[gtk::accessible::Property::Label(&format!(
                "{time}, {}, {outcome}",
                entry.call
            ))]);
            list.insert(&item, index as i32);
        }
        if kept.is_none() {
            let clear_label = t("settings.agent_log.clear");
            let clear = gtk::Button::with_label(clear_label);
            clear.set_widget_name("agent-log-clear");
            clear.add_css_class("flat");
            clear.set_halign(gtk::Align::Start);
            clear.set_valign(gtk::Align::Center);
            clear.update_property(&[gtk::accessible::Property::Label(clear_label)]);
            clear.connect_clicked({
                let weak = Rc::downgrade(this);
                move |_| {
                    if let Some(this) = weak.upgrade() {
                        Inner::send(
                            &this,
                            settings::CLEAR_AGENT_ACCESS_LOG,
                            json!({}),
                            |_, _| {},
                        );
                    }
                }
            });
            let holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            holder.set_margin_start(6);
            holder.set_margin_end(6);
            holder.append(&clear);
            let row = plain_row(&holder, true);
            row.set_widget_name("agent-log-clear-row");
            list.append(&row);
        }
        *this.shown_log.borrow_mut() = Some(entries.to_vec());
    }

    /// Fills the list of Wi-Fi rules: a row for each rule, or the line that says there are none, and the button that
    /// adds one at the end.
    pub(super) fn draw_rules(this: &Rc<Self>, rules: &[Rule]) {
        let list = &this.widgets.rules;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let t = |id: &str| text(this.language, id);
        let heading = t("settings.on_demand.heading");
        if rules.is_empty() {
            let empty = gtk::Label::new(Some(t("settings.on_demand.empty")));
            empty.set_xalign(0.0);
            empty.add_css_class("mesh-quiet");
            empty.set_margin_start(12);
            empty.set_margin_end(12);
            empty.set_hexpand(true);
            list.append(&plain_row(&centred(&empty), false));
        }
        let choices: Vec<&str> = Action::ALL
            .iter()
            .map(|action| t(action.wording()))
            .collect();
        for rule in rules {
            let popup = popup(&rule.ssid, "on-demand-rule-action", &choices);
            popup.set_selected(
                Action::ALL
                    .iter()
                    .position(|action| *action == rule.action)
                    .unwrap_or(0) as u32,
            );
            popup.connect_selected_notify({
                let (weak, ssid) = (Rc::downgrade(this), rule.ssid.clone());
                move |popup| {
                    let Some(this) = weak.upgrade() else { return };
                    if this.syncing.get() {
                        return;
                    }
                    let action = Action::ALL
                        .get(popup.selected() as usize)
                        .copied()
                        .unwrap_or(Action::Connect);
                    let args = this.rules_update(Edit::Set(ssid.clone(), action));
                    Inner::send(&this, settings::ON_DEMAND, args, |_, _| {});
                }
            });
            let remove_label =
                client_strings::format(this.language, "settings.on_demand.remove", &[&rule.ssid]);
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.add_css_class("flat");
            remove.set_tooltip_text(Some(&remove_label));
            remove.update_property(&[gtk::accessible::Property::Label(&remove_label)]);
            remove.connect_clicked({
                let (weak, ssid) = (Rc::downgrade(this), rule.ssid.clone());
                move |_| {
                    let Some(this) = weak.upgrade() else { return };
                    let args = this.rules_update(Edit::Remove(ssid.clone()));
                    Inner::send(&this, settings::ON_DEMAND, args, |_, _| {});
                }
            });
            let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            controls.append(&popup);
            controls.append(&remove);
            let line = row(
                heading,
                &rule.ssid,
                &controls,
                !list.first_child().is_none(),
            );
            list.append(&line);
        }
        // The button that adds a rule.
        let add_label = t("settings.on_demand_add");
        let add = gtk::Button::with_label(add_label);
        add.set_widget_name("on-demand-add");
        add.add_css_class("flat");
        add.set_halign(gtk::Align::Start);
        add.set_valign(gtk::Align::Center);
        add.update_property(&[gtk::accessible::Property::Label(add_label)]);
        add.connect_clicked({
            let weak = Rc::downgrade(this);
            move |button| {
                if let Some(this) = weak.upgrade() {
                    Inner::ask_for_rule(&this, button);
                }
            }
        });
        let holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        holder.set_margin_start(6);
        holder.set_margin_end(6);
        holder.append(&add);
        list.append(&plain_row(&holder, !rules.is_empty()));
        *this.shown_rules.borrow_mut() = rules.to_vec();
    }

    /// The question that takes a Wi-Fi name and what to do on it.
    fn ask_for_rule(this: &Rc<Self>, over: &gtk::Button) {
        let t = |id: &str| text(this.language, id);
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(t("settings.on_demand.name")));
        entry.set_activates_default(true);
        entry.update_property(&[gtk::accessible::Property::Label(t(
            "settings.on_demand.name",
        ))]);
        let choices: Vec<&str> = Action::ALL
            .iter()
            .map(|action| t(action.wording()))
            .collect();
        let action = gtk::DropDown::from_strings(&choices);
        crate::overview_page::name_dropdown(&action, t("settings.on_demand"), None);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
        form.append(&entry);
        form.append(&action);
        let dialog = adw::AlertDialog::new(Some(t("settings.on_demand_add")), None);
        dialog.set_extra_child(Some(&form));
        dialog.add_response("cancel", t("action.cancel"));
        dialog.add_response("add", t("settings.on_demand_add"));
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("add"));
        dialog.set_close_response("cancel");
        dialog.connect_response(None, {
            let weak = Rc::downgrade(this);
            move |_, response| {
                let Some(this) = weak.upgrade() else { return };
                let ssid = entry.text().to_string();
                if response != "add" || !settings::ssid_valid(&ssid) {
                    return;
                }
                let action = Action::ALL
                    .get(action.selected() as usize)
                    .copied()
                    .unwrap_or(Action::Connect);
                let args = this.rules_update(Edit::Add(ssid, action));
                Inner::send(&this, settings::ON_DEMAND, args, |_, _| {});
            }
        });
        dialog.present(Some(over));
    }
}
