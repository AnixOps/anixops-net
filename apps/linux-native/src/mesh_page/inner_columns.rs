//! The column menu, the sticky heads, the segments and the detail pane.

use super::*;

impl Inner {
    /// The menus of the columns, one for each table: for each column whether it is shown, which way it moves and
    /// how wide it is, then "Restore defaults". What is chosen takes effect at once and is kept. The button
    /// shows the menu of the table of the segment that is shown.
    pub(super) fn build_columns_menu(self: &Rc<Self>, words: &Words) {
        let page = Rc::downgrade(self);
        let mut all = Vec::new();
        for table in Table::ALL {
            let prefix = format!("mesh-columns-{}", table.key());
            let group = gio::SimpleActionGroup::new();
            let menu = gio::Menu::new();
            for column in table.columns().iter().copied() {
                let id = column.id();
                let visible = gio::SimpleAction::new_stateful(
                    &format!("visible-{id}"),
                    None,
                    &true.to_variant(),
                );
                visible.connect_activate({
                    let page = page.clone();
                    move |action, _| {
                        let on = !action
                            .state()
                            .and_then(|state| state.get::<bool>())
                            .unwrap_or(true);
                        if let Some(page) = page.upgrade() {
                            page.change_columns(table, |columns| columns.set_visible(column, on));
                        }
                    }
                });
                let width = gio::SimpleAction::new_stateful(
                    &format!("width-{id}"),
                    Some(glib::VariantTy::STRING),
                    &Width::Normal.id().to_variant(),
                );
                width.connect_activate({
                    let page = page.clone();
                    move |_, parameter| {
                        let chosen = parameter
                            .and_then(|parameter| parameter.str())
                            .and_then(Width::from_id);
                        if let (Some(width), Some(page)) = (chosen, page.upgrade()) {
                            page.change_columns(table, |columns| columns.set_width(column, width));
                        }
                    }
                });
                let earlier = gio::SimpleAction::new(&format!("earlier-{id}"), None);
                earlier.connect_activate({
                    let page = page.clone();
                    move |_, _| {
                        if let Some(page) = page.upgrade() {
                            page.change_columns(table, |columns| columns.shift(column, true));
                        }
                    }
                });
                let later = gio::SimpleAction::new(&format!("later-{id}"), None);
                later.connect_activate({
                    let page = page.clone();
                    move |_, _| {
                        if let Some(page) = page.upgrade() {
                            page.change_columns(table, |columns| columns.shift(column, false));
                        }
                    }
                });
                for action in [&visible, &width, &earlier, &later] {
                    group.add_action(action);
                }

                let submenu = gio::Menu::new();
                let shown = gio::Menu::new();
                shown.append(
                    Some(words.get("mesh.columns.visible").as_str()),
                    Some(format!("{prefix}.visible-{id}").as_str()),
                );
                submenu.append_section(None, &shown);
                if column.movable() {
                    let moves = gio::Menu::new();
                    moves.append(
                        Some(words.get("mesh.columns.earlier").as_str()),
                        Some(format!("{prefix}.earlier-{id}").as_str()),
                    );
                    moves.append(
                        Some(words.get("mesh.columns.later").as_str()),
                        Some(format!("{prefix}.later-{id}").as_str()),
                    );
                    submenu.append_section(None, &moves);
                }
                let widths = gio::Menu::new();
                for choice in Width::ALL {
                    let item =
                        gio::MenuItem::new(Some(words.get(choice.title_id()).as_str()), None);
                    item.set_action_and_target_value(
                        Some(format!("{prefix}.width-{id}").as_str()),
                        Some(&choice.id().to_variant()),
                    );
                    widths.append_item(&item);
                }
                submenu.append_section(None, &widths);
                menu.append_submenu(Some(words.get(column.title_id()).as_str()), &submenu);
                all.push(ColumnActions {
                    table,
                    column,
                    visible,
                    width,
                    earlier,
                    later,
                });
            }
            let restore = gio::SimpleAction::new("restore", None);
            restore.connect_activate({
                let page = page.clone();
                move |_, _| {
                    if let Some(page) = page.upgrade() {
                        page.change_columns(table, |columns| {
                            *columns = Columns::standard_for(table)
                        });
                    }
                }
            });
            group.add_action(&restore);
            let last = gio::Menu::new();
            last.append(
                Some(words.get("mesh.columns.restore").as_str()),
                Some(format!("{prefix}.restore").as_str()),
            );
            menu.append_section(None, &last);

            self.columns_button
                .insert_action_group(&prefix, Some(&group));
            self.columns_menus.borrow_mut().push((table, menu));
        }
        *self.column_actions.borrow_mut() = all;
        self.sync_column_actions();
        self.sync_bar();
    }

    /// The columns of a table as set.
    fn columns_of(&self, table: Table) -> &RefCell<Columns> {
        match table {
            Table::Members => &self.columns,
            Table::Subnets => &self.subnet_columns,
        }
    }

    /// Makes the menus of the columns show the columns as they are set.
    fn sync_column_actions(&self) {
        for actions in self.column_actions.borrow().iter() {
            let columns = self.columns_of(actions.table).borrow();
            let entry = columns.entry(actions.column);
            actions.visible.set_state(&entry.visible.to_variant());
            actions.width.set_state(&entry.width.id().to_variant());
            actions
                .earlier
                .set_enabled(columns.can_shift(actions.column, true));
            actions
                .later
                .set_enabled(columns.can_shift(actions.column, false));
        }
    }

    /// Changes the columns of a table, keeps them and draws the table again.
    fn change_columns(self: &Rc<Self>, table: Table, change: impl FnOnce(&mut Columns)) {
        {
            let mut shown = self.columns_of(table).borrow_mut();
            let columns: &mut Columns = &mut shown;
            change(columns);
            mesh_table::save(columns);
        }
        self.sync_column_actions();
        match table {
            Table::Members => self.draw_members(),
            Table::Subnets => self.draw_subnets(),
        }
    }

    /// Lets the heading of the group stay on top while the group is scrolled, and pressing it fold the group.
    pub(super) fn connect_sticky(self: &Rc<Self>) {
        let adjustment = self.scroller.vadjustment();
        let page = Rc::downgrade(self);
        adjustment.connect_value_changed(move |_| {
            if let Some(page) = page.upgrade() {
                page.update_sticky();
            }
        });
        let page = Rc::downgrade(self);
        adjustment.connect_changed(move |_| {
            if let Some(page) = page.upgrade() {
                page.update_sticky();
            }
        });
        let page = Rc::downgrade(self);
        self.sticky_list.connect_row_activated(move |_, _| {
            let Some(action) = page
                .upgrade()
                .and_then(|page| page.sticky_action.borrow().clone())
            else {
                return;
            };
            let page = page.clone();
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.apply(&action);
                }
            });
        });
    }

    /// Works out the heading on top once the table has been laid out.
    pub(super) fn queue_sticky(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                page.update_sticky();
            }
        });
    }

    /// The heading on top is the one of the last group whose own heading has scrolled out of view and that still
    /// has rows under it.
    fn update_sticky(self: &Rc<Self>) {
        self.update_sticky_group();
        self.update_sticky_head();
        self.sticky
            .set_visible(self.sticky_list.is_visible() || self.sticky_head.is_visible());
    }

    /// The heading of a group that has scrolled out of view, in the table of members.
    fn update_sticky_group(&self) {
        let wanted = {
            let Ok(drawn) = self.drawn_groups.try_borrow() else {
                return;
            };
            let mut wanted = None;
            for group in drawn.iter().filter(|_| self.view.get() == "members") {
                let Some(bounds) = group.list.compute_bounds(&self.scroller) else {
                    continue;
                };
                if bounds.y() < -1.0 && bounds.y() + bounds.height() > (2 * ROW_HEIGHT) as f32 {
                    wanted = Some(group.index);
                }
            }
            wanted
        };
        if wanted == self.sticky_for.get() {
            return;
        }
        self.sticky_for.set(wanted);
        while let Some(row) = self.sticky_list.first_child() {
            self.sticky_list.remove(&row);
        }
        *self.sticky_action.borrow_mut() = None;
        let Some(index) = wanted else {
            self.sticky_list.set_visible(false);
            return;
        };
        let Ok(state) = self.state.try_borrow() else {
            self.sticky_for.set(Some(usize::MAX));
            return;
        };
        let Some(group) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.members.as_ref())
            .and_then(|members| members.groups.get(index))
        else {
            self.sticky_list.set_visible(false);
            return;
        };
        let Some(title) = &group.title else {
            self.sticky_list.set_visible(false);
            return;
        };
        let key = format!("g:{}", group.key);
        let open = state.open.get(&key).copied().unwrap_or(group.open);
        let words = Words(self.language);
        let columns = self.columns.borrow();
        let sizes = self.sizes.borrow().clone();
        let row = group_header(&words, title, group, open, &columns, &sizes);
        row.set_widget_name("mesh-sticky-group");
        row.set_focusable(false);
        row.set_activatable(true);
        self.sticky_list.append(&row);
        *self.sticky_action.borrow_mut() = Some(Action::Toggle(key, open));
        self.sticky_list.set_visible(true);
    }

    /// The names of the columns of the subnets, which stay on top once they have scrolled out of view.
    fn update_sticky_head(self: &Rc<Self>) {
        let wanted = self.view.get() == "subnets"
            && self
                .subnet_head
                .borrow()
                .as_ref()
                .and_then(|head| head.compute_bounds(&self.scroller))
                .is_some_and(|bounds| bounds.y() < -1.0)
            && self
                .subnets
                .compute_bounds(&self.scroller)
                .is_some_and(|bounds| bounds.y() + bounds.height() > (2 * ROW_HEIGHT) as f32);
        if wanted == self.sticky_head_shown.get() {
            return;
        }
        self.sticky_head_shown.set(wanted);
        while let Some(row) = self.sticky_head.first_child() {
            self.sticky_head.remove(&row);
        }
        if wanted {
            let words = Words(self.language);
            let columns = self.subnet_columns.borrow().clone();
            let sizes = self.subnet_sizes.borrow().clone();
            let head = self.subnets_head(&words, &columns, &sizes);
            // The row of a list has its own padding: the names begin where the rows' content does.
            head.set_margin_start(ROW_MARGIN);
            head.set_margin_end(ROW_MARGIN);
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_focusable(false);
            row.set_height_request(ROW_HEIGHT);
            row.set_child(Some(&head));
            self.sticky_head.append(&row);
        }
        self.sticky_head.set_visible(wanted);
    }

    /// The button of a segment.
    pub(super) fn segment(&self, page: &str) -> Option<&gtk::ToggleButton> {
        self.segments
            .iter()
            .find(|(name, _)| *name == page)
            .map(|(_, button)| button)
    }

    /// Follows the segment that is shown: what the bar over the table offers, the count, the menu of the columns
    /// and the heading that stays on top.
    pub(super) fn connect_views(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        self.views.connect_visible_child_name_notify(move |views| {
            let Some(page) = page.upgrade() else {
                return;
            };
            let name = views.visible_child_name().unwrap_or_default();
            if let Some(id) = SEGMENTS
                .iter()
                .map(|(id, _)| *id)
                .find(|id| *id == name.as_str())
            {
                page.view.set(id);
            }
            page.sync_bar();
            page.sync_facts();
            page.sticky_for.set(Some(usize::MAX));
            page.queue_sticky();
        });
    }

    /// Shows in the bar what the segment that is shown has: the search for the members and the subnets, the
    /// grouping, the sort order and the filter for the members only.
    pub(super) fn sync_bar(&self) {
        let view = self.view.get();
        let members = view == "members";
        let subnets = view == "subnets";
        self.bar.set_visible(members || subnets);
        self.group_menu.set_visible(members);
        self.sort_menu.set_visible(members);
        self.filter_menu.set_visible(members);
        self.filter_tag
            .set_visible(members && self.filter_menu.selected() != 0);
        let table = if members {
            Table::Members
        } else {
            Table::Subnets
        };
        let menu = self
            .columns_menus
            .borrow()
            .iter()
            .find(|(known, _)| *known == table)
            .map(|(_, menu)| menu.clone());
        if let Some(menu) = menu {
            self.columns_button.set_menu_model(Some(&menu));
        }
        self.sync_count();
    }

    /// What the count says for the table that is shown.
    fn sync_count(&self) {
        let place = usize::from(self.view.get() == "subnets");
        let counts = self.counts.borrow();
        match &counts[place] {
            Some(text) => {
                self.count.set_label(text);
                self.count.set_visible(true);
            }
            None => self.count.set_visible(false),
        }
    }

    pub(super) fn set_count(&self, table: Table, text: Option<String>) {
        let place = match table {
            Table::Members => 0,
            Table::Subnets => 1,
        };
        self.counts.borrow_mut()[place] = text;
        self.sync_count();
    }

    /// The details at the side: the button closes them, and so does Esc (the pane is an inspector, N21).
    pub(super) fn connect_detail(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        self.detail.close_button().connect_clicked({
            let page = page.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.close_detail();
                }
            }
        });
        // The pane can also be closed by the view itself (a click beside it when it stands over the table).
        self.split.connect_show_sidebar_notify({
            let page = page.clone();
            move |split| {
                if !split.shows_sidebar() {
                    if let Some(page) = page.upgrade() {
                        page.closed_detail();
                    }
                }
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                if let Some(page) = page.upgrade() {
                    if page.split.shows_sidebar() {
                        page.close_detail();
                        return glib::Propagation::Stop;
                    }
                }
            }
            glib::Propagation::Proceed
        });
        self.root.add_controller(keys);
    }

    /// What the answers say about this member or subnet, if they do.
    fn detail_of(&self, key: &str) -> Option<crate::mesh::DetailShown> {
        let state = self.state.borrow();
        state
            .shown
            .as_ref()?
            .details
            .iter()
            .find(|detail| detail.key == key)
            .cloned()
    }

    /// Opens the details of a member or a subnet at the side.
    pub(super) fn open_detail(self: &Rc<Self>, key: &str) {
        let Some(detail) = self.detail_of(key) else {
            return;
        };
        self.detail.show(&detail);
        *self.selected.borrow_mut() = Some(key.to_owned());
        self.split.set_show_sidebar(true);
        self.mark_selected();
        // Over the table the pane takes the focus; beside it the focus stays on the row, and Tab goes on from it.
        if self.split.is_collapsed() {
            let button = self.detail.close_button().clone();
            glib::idle_add_local_once(move || {
                let _ = button.grab_focus();
            });
        }
    }

    fn close_detail(&self) {
        if self.split.shows_sidebar() {
            self.split.set_show_sidebar(false);
        } else {
            self.closed_detail();
        }
    }

    /// The pane is closed: the row it was about is not marked any more and has the focus back (K6).
    fn closed_detail(&self) {
        let key = self.selected.borrow_mut().take();
        self.detail.clear();
        self.mark_selected();
        if let Some(row) = key.and_then(|key| self.selectable.borrow().get(&key).cloned()) {
            glib::idle_add_local_once(move || {
                let _ = row.grab_focus();
            });
        }
    }

    /// The pane follows the answers: what is open is drawn again with what they say now, and closed when what it
    /// was about is gone.
    pub(super) fn sync_detail(self: &Rc<Self>) {
        let Some(key) = self.selected.borrow().clone() else {
            return;
        };
        match self.detail_of(&key) {
            Some(detail) => self.detail.show(&detail),
            None => self.close_detail(),
        }
    }

    /// Opens what `--mesh-select` asked for, as soon as the answers have it.
    pub(super) fn select_pending(self: &Rc<Self>) {
        let Some(wanted) = self.pending_select.borrow().clone() else {
            return;
        };
        let key = {
            let state = self.state.borrow();
            state.shown.as_ref().and_then(|shown| {
                shown
                    .details
                    .iter()
                    .find(|detail| detail.title == wanted || detail.key == wanted)
                    .map(|detail| detail.key.clone())
            })
        };
        if let Some(key) = key {
            self.pending_select.borrow_mut().take();
            self.open_detail(&key);
        }
    }

    /// Marks the row whose details are open.
    pub(super) fn mark_selected(&self) {
        let selected = self.selected.borrow().clone();
        for (key, row) in self.selectable.borrow().iter() {
            let on = selected.as_deref() == Some(key.as_str());
            if on {
                row.add_css_class("mesh-selected");
            } else {
                row.remove_css_class("mesh-selected");
            }
            row.update_state(&[gtk::accessible::State::Selected(Some(on))]);
        }
    }
}
