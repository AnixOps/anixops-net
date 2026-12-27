//! The subnets and the paths tables.

use super::*;

impl Inner {
    /// Draws the table of subnets again.
    pub(super) fn draw_subnets(self: &Rc<Self>) {
        clear(&self.subnets);
        self.rows
            .borrow_mut()
            .retain(|name, _| !name.starts_with("mesh-subnet-"));
        self.selectable
            .borrow_mut()
            .retain(|key, _| !key.starts_with("subnet:"));
        *self.subnet_head.borrow_mut() = None;
        while let Some(row) = self.sticky_head.first_child() {
            self.sticky_head.remove(&row);
        }
        self.sticky_head.set_visible(false);
        self.sticky_head_shown.set(false);
        let state = self.state.borrow();
        let words = Words(self.language);
        let Some(subnets) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.subnets.as_ref())
        else {
            self.set_count(Table::Subnets, None);
            self.queue_sticky();
            return;
        };
        if let Some(text) = &subnets.failure {
            self.subnets.append(&self.failure_state(&words, text));
            self.set_count(Table::Subnets, None);
            self.queue_sticky();
            return;
        }
        if subnets.loading {
            self.subnets
                .append(&skeleton_list(words.get("mesh.state.joining").as_str()));
            self.set_count(Table::Subnets, None);
            self.queue_sticky();
            return;
        }
        let note = |text: &str| {
            let label = quiet(text);
            label.set_widget_name("mesh-subnets-refused");
            label.set_wrap(true);
            label.set_ellipsize(gtk::pango::EllipsizeMode::None);
            label
        };
        if let Some(empty) = &subnets.empty {
            let label = gtk::Label::new(Some(empty));
            label.set_widget_name("mesh-empty");
            label.add_css_class("mesh-quiet");
            label.set_wrap(true);
            label.set_margin_top(24);
            label.set_margin_bottom(24);
            self.subnets.append(&label);
            if let Some(refused) = &subnets.refused {
                self.subnets.append(&note(refused));
            }
            self.set_count(
                Table::Subnets,
                Some(words.fmt("mesh.count.subnets", &["0"])),
            );
            self.queue_sticky();
            return;
        }
        self.set_count(
            Table::Subnets,
            Some(words.fmt("mesh.count.subnets", &[&subnets.rows.len().to_string()])),
        );
        let columns = self.subnet_columns.borrow().clone();
        let sizes = Sizes::new();
        *self.subnet_sizes.borrow_mut() = sizes.clone();
        let head = self.subnets_head(&words, &columns, &sizes);
        self.subnets.append(&head);
        *self.subnet_head.borrow_mut() = Some(head);

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_widget_name("mesh-subnet-list");
        list.update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.view.subnets").as_str(),
        )]);
        let mut actions: Vec<Option<Action>> = Vec::new();
        let sorting = self.subnet_sorting.get();
        let rows = subnets.sorted(
            sorting.map(|sorting| sorting.id),
            sorting.is_some_and(|sorting| sorting.descending),
        );
        for subnet in rows {
            let key = format!("s:{}", subnet.id);
            let expandable = !subnet.children.is_empty();
            // What the search found is shown: the row is open when one of its children matched.
            let open = expandable
                && state
                    .open
                    .get(&key)
                    .copied()
                    .unwrap_or_else(|| subnet.children.iter().any(|child| child.matched));
            let toggle = expandable.then(|| self.folder(Action::Toggle(key, open)));
            let row = subnet_row(
                &words,
                subnet,
                expandable,
                open,
                !actions.is_empty(),
                &columns,
                &sizes,
                toggle,
            );
            self.remember(&row);
            row.set_activatable(true);
            list.append(&row);
            actions.push(Some(Action::Select(subnet_key(&subnet.id))));
            if !open {
                continue;
            }
            let everything = state.all.contains(&format!("s:{}", subnet.id));
            let count = if everything {
                subnet.children.len()
            } else {
                subnet.visible
            };
            for child in subnet.children.iter().take(count) {
                let row = child_row(child, &[]);
                row.set_activatable(false);
                list.append(&row);
                actions.push(None);
            }
            if !everything {
                if let Some(remaining) = &subnet.remaining {
                    let row = more_row(remaining);
                    row.set_activatable(true);
                    list.append(&row);
                    actions.push(Some(Action::More(format!("s:{}", subnet.id))));
                }
            }
        }
        self.connect(&list, actions);
        self.subnets.append(&list);
        if let Some(refused) = &subnets.refused {
            self.subnets.append(&note(refused));
        }
        drop(state);
        if let Some(name) = self.focus_after.borrow_mut().take() {
            if let Some(row) = self.rows.borrow().get(&name).cloned() {
                glib::idle_add_local_once(move || {
                    let _ = row.grab_focus();
                });
            }
        }
        self.mark_selected();
        self.queue_sticky();
    }

    /// The names of the columns of the subnets, in the widths of the rows below; the same as the members' head.
    pub(super) fn subnets_head(
        self: &Rc<Self>,
        words: &Words,
        columns: &Columns,
        sizes: &Sizes,
    ) -> gtk::Box {
        let head = line();
        head.set_margin_start(ROW_MARGIN + ROW_PADDING);
        head.set_margin_end(ROW_MARGIN + ROW_PADDING);
        head.set_widget_name("mesh-subnet-columns");
        head.append(&spacer(ARROW));
        head.append(&spacer(DOT));
        let subnet = self.head_cell(
            words,
            Table::Subnets,
            words.get("mesh.column.subnet").as_str(),
            Some("subnet"),
            None,
            false,
        );
        subnet.set_hexpand(true);
        head.append(&subnet);
        for entry in columns.shown() {
            let column = entry.column;
            let name = self.head_cell(
                words,
                Table::Subnets,
                words.get(column.title_id()).as_str(),
                column.sort(Table::Subnets),
                Some(sizes.of(column)),
                column.right(),
            );
            head.append(&name);
        }
        head
    }

    /// What a segment says when the core did not answer its question: the sentence and the way to ask again (F5).
    pub(super) fn failure_state(&self, words: &Words, text: &str) -> gtk::Box {
        let label = gtk::Label::new(Some(text));
        label.set_widget_name("mesh-error");
        label.add_css_class("mesh-quiet");
        label.set_wrap(true);
        label.set_halign(gtk::Align::Center);
        let retry = gtk::Button::with_label(words.get("mesh.retry").as_str());
        retry.set_widget_name("mesh-retry");
        retry.add_css_class("suggested-action");
        retry.set_halign(gtk::Align::Center);
        retry.connect_clicked({
            let asked = Rc::clone(&self.asked);
            move |_| asked(Asked::Retry)
        });
        let state = gtk::Box::new(gtk::Orientation::Vertical, 12);
        state.set_margin_top(24);
        state.set_margin_bottom(24);
        state.append(&label);
        state.append(&retry);
        state
    }

    /// The name of a column of one of the two tables of paths was pressed: sort by it, or turn the order round when
    /// the table already is. The segment is drawn again once the signal has been handled: the button goes away with
    /// it, and the focus goes back to the button of the same column.
    fn sort_paths(self: &Rc<Self>, table: PathTable, id: &'static str) {
        let cell = match table {
            PathTable::Links => &self.link_sorting,
            PathTable::Custom => &self.custom_sorting,
        };
        let descending = cell
            .get()
            .is_some_and(|(by, descending)| by == id && !descending);
        cell.set(Some((id, descending)));
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            page.draw_paths();
            if let Some(button) = find_named(
                &page.paths,
                &format!("mesh-paths-head-{}-{id}", table.key()),
            ) {
                let _ = button.grab_focus();
            }
        });
    }

    /// Draws the paths segment again.
    pub(super) fn draw_paths(self: &Rc<Self>) {
        clear(&self.paths);
        let state = self.state.borrow();
        let words = Words(self.language);
        let Some(paths) = state.shown.as_ref().and_then(|shown| shown.paths.as_ref()) else {
            return;
        };
        if let Some(text) = &paths.failure {
            self.paths.append(&self.failure_state(&words, text));
        } else if paths.loading {
            self.paths
                .append(&skeleton_list(words.get("mesh.state.joining").as_str()));
        } else {
            let page: Weak<Inner> = Rc::downgrade(self);
            let sorting = mesh_paths_page::Sorting {
                links: self.link_sorting.get(),
                custom: self.custom_sorting.get(),
                press: Rc::new(move |table: PathTable, id: &'static str| {
                    if let Some(page) = page.upgrade() {
                        page.sort_paths(table, id);
                    }
                }),
            };
            let editing = self.editing();
            self.paths
                .append(&mesh_paths_page::build(&words, paths, &sorting, &editing));
        }
    }
}
