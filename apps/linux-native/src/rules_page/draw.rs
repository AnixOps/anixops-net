//! Drawing what the open tab shows: the rules, the hits, the sets, the data and the routing.

use super::*;

impl Inner {
    // ---- Drawing

    pub(super) fn draw_mine(self: &Rc<Self>) {
        let (rows, hits, selected, known, total) = {
            let state = self.state.borrow();
            let fits = state
                .hits
                .as_ref()
                .filter(|hits| hits.fits(&state.document));
            (
                rules::rows(&state.document, fits, &state.filter),
                state.hits.clone(),
                state.selected,
                state.known,
                state.document.count(),
            )
        };
        let filter_on = !self.state.borrow().filter.trim().is_empty();
        self.syncing.set(true);
        self.draw_rows(&rows);
        let place_of_selected = rows.iter().position(|(index, _)| Some(*index) == selected);
        self.state.borrow_mut().shown = rows.iter().map(|(index, _)| *index).collect();
        match place_of_selected.and_then(|place| i32::try_from(place).ok()) {
            Some(place) => self
                .table
                .select_row(self.table.row_at_index(place).as_ref()),
            None => self.table.unselect_all(),
        }
        if place_of_selected.is_none() {
            self.state.borrow_mut().selected = None;
        }
        self.syncing.set(false);

        let count = if filter_on {
            client_strings::format(
                self.language,
                "rules.count.filtered",
                &[&rows.len().to_string(), &total.to_string()],
            )
        } else {
            client_strings::format(self.language, "rules.count", &[&total.to_string()])
        };
        self.count.set_label(&count);
        self.count.set_visible(known);
        let empty = if !known {
            None
        } else if total == 0 {
            Some("rules.empty.mine")
        } else if rows.is_empty() {
            Some("rules.empty.filter")
        } else {
            None
        };
        say(&self.empty, empty.map(|id| self.text(id)));
        self.draw_inspector();
        self.draw_hits(hits.as_ref());
    }

    /// Puts the rows into the table, unless it holds them already: a switch keeps the focus between the polls.
    fn draw_rows(self: &Rc<Self>, rows: &[(usize, Row)]) {
        if self.state.borrow().drawn == rows && !rows.is_empty() {
            return;
        }
        self.state.borrow_mut().drawn = rows.to_vec();
        self.table.remove_all();
        for (place, (index, row)) in rows.iter().enumerate() {
            let name = format!("{} {} {}", row.kind, row.value, row.policy);
            let texts = [
                cell(&row.kind, 14, false),
                cell(&row.value, 0, false),
                cell(&row.policy, 11, false),
                cell(&rules::count(row.hits), 7, true),
            ];
            texts[3].add_css_class("numeric");
            let mut cells: Vec<gtk::Widget> = vec![self.rule_switch(*index, row).upcast()];
            cells.extend(texts.into_iter().map(|text| text.upcast::<gtk::Widget>()));
            self.table.append(&table_row(&cells, place > 0, &name));
        }
    }

    /// The switch at the start of a rule's row; named for the rule it switches.
    fn rule_switch(self: &Rc<Self>, index: usize, row: &Row) -> gtk::Switch {
        let wording = client_strings::format(self.language, "rules.row.enable", &[&row.value]);
        let switch = gtk::Switch::new();
        switch.set_widget_name("rules-enabled");
        switch.set_valign(gtk::Align::Center);
        switch.set_halign(gtk::Align::Start);
        // 1 px above and 3 px below the 22 px switch give the 26 px line content that `remove_button` explains, with
        // the switch's centre on the row's.
        switch.set_margin_top(1);
        switch.set_margin_bottom(3);
        switch.set_active(row.enabled);
        switch.update_property(&[gtk::accessible::Property::Label(&wording)]);
        switch.connect_active_notify({
            let this = Rc::clone(self);
            move |switch| {
                // Off until the core answers; the table is drawn again then.
                switch.set_sensitive(false);
                this.switch_rule(index, switch.is_active());
            }
        });
        switch_column(&switch);
        switch
    }

    fn draw_hits(&self, hits: Option<&Hits>) {
        self.hits_list.remove_all();
        self.clear.set_sensitive(hits.is_some());
        let Some(hits) = hits else {
            self.hits_note.set_label(self.text("rules.hits.offline"));
            self.hits_note.set_visible(true);
            return;
        };
        let mut place = 0;
        let mut add = |rule: &str, target: &str, count: u64| {
            let cells: [gtk::Widget; 3] = [
                cell(rule, 0, false).upcast(),
                cell(target, 14, false).upcast(),
                {
                    let number = cell(&rules::count(Some(count)), 7, true);
                    number.add_css_class("numeric");
                    number.upcast()
                },
            ];
            self.hits_list
                .append(&table_row(&cells, place > 0, &format!("{rule} {target}")));
            place += 1;
        };
        for (_, hit) in hits.busiest(BUSIEST) {
            add(&hit.rule, &hit.target, hit.hits);
        }
        if let Some(last) = &hits.fin {
            add(&last.rule, &last.target, last.hits);
        }
        let unused = hits.unused();
        let note = if place == 0 {
            Some(self.text("rules.hits.empty").to_owned())
        } else if unused > 0 {
            Some(client_strings::format(
                self.language,
                "rules.hits.unused",
                &[&unused.to_string()],
            ))
        } else {
            None
        };
        say(&self.hits_note, note.as_deref());
    }

    pub(super) fn draw_inspector(&self) {
        let (rule, hit) = {
            let state = self.state.borrow();
            let rule = state.selected.and_then(|index| {
                state
                    .document
                    .rules()
                    .get(index)
                    .map(|rule| (*rule).clone())
            });
            let hit = state
                .selected
                .and_then(|index| state.document.hit_place(index))
                .and_then(|place| {
                    state
                        .hits
                        .as_ref()
                        .filter(|hits| hits.fits(&state.document))
                        .and_then(|hits| hits.rules.get(place).cloned())
                });
            (rule, hit)
        };
        self.inspector_hint.set_visible(rule.is_none());
        self.inspector_form.set_visible(rule.is_some());
        let Some(rule) = rule else {
            return;
        };
        self.syncing.set(true);
        choose(&self.kind, &KINDS, &rule.kind);
        choose(&self.policy, &POLICIES, &rule.policy);
        if self.value.text().as_str() != rule.value {
            self.value.set_text(&rule.value);
        }
        if self.no_resolve.is_active() != rule.no_resolve {
            self.no_resolve.set_active(rule.no_resolve);
        }
        self.syncing.set(false);
        self.stat_hits
            .set_label(&rules::count(hit.as_ref().map(|hit| hit.hits)));
        let last = hit
            .and_then(|hit| hit.last_ms)
            .map(|then| rules::ago(self.language, now_ms(), then))
            .unwrap_or_else(|| "\u{2014}".to_owned());
        self.stat_last.set_label(&last);
    }

    pub(super) fn draw_sets(&self) {
        self.sets_table.remove_all();
        let state = self.state.borrow();
        let Some(sets) = &state.sets else {
            self.sets_empty.set_visible(true);
            self.sets_missing.set_visible(false);
            self.update.set_sensitive(false);
            return;
        };
        self.update.set_sensitive(true);
        let now = now_ms();
        for (place, set) in sets.sets.iter().enumerate() {
            let status = set.status(self.language);
            let cells: [gtk::Widget; 5] = [
                cell(&set.name, 0, false).upcast(),
                cell(&set.source_label(self.language), 8, false).upcast(),
                {
                    let number = cell(&rules::count(Some(set.entries)), 7, true);
                    number.add_css_class("numeric");
                    number.upcast()
                },
                cell(&set.updated_label(self.language, now), 12, false).upcast(),
                {
                    let status = cell(&status, 18, false);
                    if set.last_error.is_some() {
                        status.add_css_class("error");
                    }
                    status.upcast()
                },
            ];
            self.sets_table.append(&table_row(
                &cells,
                place > 0,
                &format!("{} {}", set.name, status),
            ));
        }
        self.sets_empty.set_visible(sets.sets.is_empty());
        if sets.missing.is_empty() {
            self.sets_missing.set_visible(false);
        } else {
            self.sets_missing.set_label(&client_strings::format(
                self.language,
                "rules.sets.missing",
                &[&sets.missing.join(", ")],
            ));
            self.sets_missing.set_visible(true);
        }
    }

    pub(super) fn draw_data(self: &Rc<Self>) {
        let (data, devices) = {
            let state = self.state.borrow();
            (state.data.clone(), state.devices.clone())
        };
        self.data_table.remove_all();
        for (place, list) in data.iter().enumerate() {
            let remove = self.remove_button(&list.name);
            remove.connect_clicked({
                let this = Rc::clone(self);
                let name = list.name.clone();
                move |_| {
                    this.change_data(rules::REMOVE_DATA_SOURCE, json!({ "name": name }));
                }
            });
            let cells: [gtk::Widget; 3] = [
                cell(&list.name, 14, false).upcast(),
                cell(&list.url, 0, false).upcast(),
                remove.upcast(),
            ];
            self.data_table
                .append(&table_row(&cells, place > 0, &list.name));
        }
        self.data_empty.set_visible(data.is_empty());
        self.device_table.remove_all();
        for (place, device) in devices.iter().enumerate() {
            let remove = self.remove_button(&device.address);
            remove.connect_clicked({
                let this = Rc::clone(self);
                let address = device.address.clone();
                move |_| {
                    this.change_data(rules::REMOVE_DEVICE, json!({ "address": address }));
                }
            });
            let cells: [gtk::Widget; 3] = [
                cell(&device.address, 16, false).upcast(),
                cell(&device.name, 0, false).upcast(),
                remove.upcast(),
            ];
            self.device_table.append(&table_row(
                &cells,
                place > 0,
                &format!("{} {}", device.address, device.name),
            ));
        }
        self.device_empty.set_visible(devices.is_empty());
    }

    /// The icon button at the end of a row; named for what it removes.
    fn remove_button(&self, what: &str) -> gtk::Button {
        let wording = client_strings::format(self.language, "rules.row.remove", &[what]);
        let button = gtk::Button::from_icon_name("user-trash-symbolic");
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        // The row's line has 3 px above it (see `table_row`) and the row's 1 px separator takes 1 px from the bottom of
        // its 40 px, so 2 px below the 24 px button give a 26 px line content whose top lands at 188: the button's centre
        // is the row's centre (200) and the 16 px labels, centred in 26 px, keep their glyphs on the row's centre.
        button.set_margin_bottom(2);
        button.set_tooltip_text(Some(&wording));
        button.update_property(&[gtk::accessible::Property::Label(&wording)]);
        button
    }

    /// Puts the routing mode on its buttons; they stay off while the core has not said which it uses.
    pub(super) fn draw_routing(&self) {
        let routing = self.state.borrow().routing;
        self.syncing.set(true);
        for (mode, button) in &self.routing {
            let wanted = Some(*mode) == routing;
            if button.is_active() != wanted {
                button.set_active(wanted);
            }
            button.set_sensitive(routing.is_some());
        }
        self.syncing.set(false);
    }

    pub(super) fn draw_dns_choice(&self) {
        let preset = self.state.borrow().preset;
        self.syncing.set(true);
        for (each, button) in &self.presets {
            if (*each == preset) != button.is_active() {
                button.set_active(*each == preset);
            }
        }
        self.syncing.set(false);
        self.preset_note.set_label(self.text(preset.note()));
    }

    /// Puts the saved custom DNS on the fields. `force` replaces what is typed (the first reading, or a refused
    /// save, which goes back to what the core holds); otherwise the fields are left to the user.
    pub(super) fn draw_dns_text(&self, force: bool) {
        let custom = self.state.borrow().custom.clone();
        self.syncing.set(true);
        if force {
            for (view, text) in [
                (&self.dns_servers, &custom.servers),
                (&self.dns_rules, &custom.rules),
                (&self.dns_hosts, &custom.hosts),
            ] {
                if text_of(view) != *text {
                    view.buffer().set_text(text);
                }
            }
        }
        if self.fake_ip.is_active() != custom.fake_ip {
            self.fake_ip.set_active(custom.fake_ip);
        }
        self.syncing.set(false);
    }
}
