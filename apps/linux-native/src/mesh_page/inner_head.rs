//! Drawing the header, the notices, the member table and its sorting.

use super::*;

impl Inner {
    pub(super) fn draw_header(&self, words: &Words, header: &HeaderShown, join_enabled: bool) {
        self.name.set_label(&header.name);
        self.status.set_label(&header.status);
        self.card
            .update_property(&[gtk::accessible::Property::Label(header.name.as_str())]);
        self.name_row
            .update_property(&[gtk::accessible::Property::Label(header.name.as_str())]);
        self.status_row
            .update_property(&[gtk::accessible::Property::Label(header.status.as_str())]);
        paint(&self.status_dot, header.status_tone);
        if header.status_tone == Tone::Neutral {
            self.status_dot.add_css_class("mesh-quiet");
        }
        self.security
            .set(&words.get("mesh.security"), header.security.as_deref());
        // The names are quiet and the values are not, unless the mode is a warning or a danger (docs/mesh-ui.md).
        paint(
            &self.security.value,
            if matches!(header.security_tone, Tone::Warning | Tone::Danger) {
                header.security_tone
            } else {
                Tone::Accent
            },
        );
        self.domain
            .set(&words.get("mesh.domain"), header.domain.as_deref());
        self.address
            .set(&words.get("mesh.address"), header.address.as_deref());
        self.region
            .set(&words.get("mesh.region"), header.region.as_deref());
        self.syncing.set(true);
        if self.join.is_active() != header.joined {
            self.join.set_active(header.joined);
        }
        self.syncing.set(false);
        self.join.set_sensitive(join_enabled);
    }

    pub(super) fn draw_notices(self: &Rc<Self>, notices: &[NoticeShown]) {
        if self.state.borrow().notices == notices {
            return;
        }
        clear(&self.notices);
        for notice in notices {
            // The sentence is shown as it is written; a failure's detail goes under it.
            let text = match &notice.detail {
                Some(detail) => format!("{}\n{detail}", notice.text),
                None => notice.text.clone(),
            };
            // A card with the warning icon, the sentence and, for the notices that have one, a button: the
            // library's banner has no icon and no warning style.
            let banner = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            banner.set_widget_name("mesh-notice");
            banner.add_css_class("card");
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.set_valign(gtk::Align::Center);
            icon.set_margin_start(12);
            paint(&icon, Tone::Warning);
            let sentence = gtk::Label::new(Some(text.as_str()));
            sentence.set_xalign(0.0);
            sentence.set_hexpand(true);
            sentence.set_wrap(true);
            sentence.set_selectable(true);
            sentence.set_margin_top(10);
            sentence.set_margin_bottom(10);
            banner.append(&icon);
            banner.append(&sentence);
            banner.update_property(&[gtk::accessible::Property::Label(text.as_str())]);
            // Only the notices the docs give an action to have a button: 「网络设置」 opens the settings.
            if let Some(action) = notice.action {
                let button =
                    gtk::Button::with_label(Words(self.language).get(action.label_id()).as_str());
                button.set_valign(gtk::Align::Center);
                button.set_margin_end(12);
                let page = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(page) = page.upgrade() {
                        // The range of an automatic address is written in the editor of the network; a network that
                        // cannot be edited has the settings only.
                        let editable = page.forms().is_some_and(|forms| forms.can_edit());
                        if action == NoticeAction::Range && editable {
                            page.open_edit();
                        } else {
                            page.open_settings();
                        }
                    }
                });
                banner.append(&button);
            } else {
                sentence.set_margin_end(12);
            }
            self.notices.append(&banner);
        }
        self.notices.set_visible(!notices.is_empty());
        self.state.borrow_mut().notices = notices.to_vec();
    }

    /// Gives the search field the focus once the page is drawn, if it is still wanted by then.
    pub(super) fn take_focus_later(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                if page.focus_wanted.get() && page.root.is_mapped() && page.search.is_mapped() {
                    page.focus_wanted.set(false);
                    let _ = page.search.grab_focus();
                }
            }
        });
    }

    /// Draws the table of members again.
    pub(super) fn draw_members(self: &Rc<Self>) {
        clear(&self.members);
        self.rows
            .borrow_mut()
            .retain(|name, _| name.starts_with("mesh-subnet-"));
        self.selectable
            .borrow_mut()
            .retain(|key, _| key.starts_with("subnet:"));
        self.drawn_groups.borrow_mut().clear();
        // The heading on top is worked out again for what is drawn now.
        self.sticky_for.set(Some(usize::MAX));
        let state = self.state.borrow();
        let words = Words(self.language);
        let Some(members) = state
            .shown
            .as_ref()
            .and_then(|shown| shown.members.as_ref())
        else {
            self.set_count(Table::Members, None);
            self.queue_sticky();
            return;
        };
        if let Some(text) = &members.failure {
            // What the core did not answer is an error with a way to ask again, not the list it gave before.
            self.set_count(Table::Members, None);
            self.members.append(&self.failure_state(&words, text));
            self.queue_sticky();
            return;
        }
        if members.loading {
            self.set_count(Table::Members, None);
            self.members
                .append(&skeleton_list(words.get("mesh.state.joining").as_str()));
            self.queue_sticky();
            return;
        }
        if let Some(empty) = &members.empty {
            let label = gtk::Label::new(Some(empty));
            label.set_widget_name("mesh-empty");
            label.add_css_class("mesh-quiet");
            label.set_wrap(true);
            label.set_margin_top(24);
            label.set_margin_bottom(24);
            self.members.append(&label);
            self.set_count(Table::Members, Some(words.fmt("mesh.count", &["0"])));
            self.queue_sticky();
            return;
        }
        let total: usize = members.groups.iter().map(|group| group.rows.len()).sum();
        self.set_count(
            Table::Members,
            Some(words.fmt("mesh.count", &[&total.to_string()])),
        );
        let columns = self.columns.borrow().clone();
        let descending = self.sorting.get().descending;
        // Every column has a new size group, so that the cells of this drawing and the names of its columns agree.
        let sizes = Sizes::new();
        *self.sizes.borrow_mut() = sizes.clone();
        self.members
            .append(&self.columns_head(&words, &columns, &sizes));
        for (index, group) in members.groups.iter().enumerate() {
            let list = self.draw_group(&words, &state, group, &columns, &sizes, descending);
            if group.title.is_some() {
                self.drawn_groups.borrow_mut().push(DrawnGroup {
                    list: list.clone(),
                    index,
                });
            }
            self.members.append(&list);
        }
        // The monitor group closes the table; it is not a region or a role, so it has no sticky header.
        if let Some(monitors) = &members.monitors {
            let list = self.draw_group(&words, &state, monitors, &columns, &sizes, descending);
            self.members.append(&list);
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

    /// The names of the columns, above the first group, in the widths of the rows below. They begin and end where
    /// the content of the rows does (the margin and the padding of a row), and each is in the size group of its
    /// column, so that it is as wide as the cells under it: the left edge of a name is the left edge of the text
    /// below it, the right edge of a number's name is the right edge of the numbers. The ones the daemon can sort
    /// by are buttons; the one the table is sorted by has the arrow.
    fn columns_head(self: &Rc<Self>, words: &Words, columns: &Columns, sizes: &Sizes) -> gtk::Box {
        let head = line();
        head.set_margin_start(ROW_MARGIN + ROW_PADDING);
        head.set_margin_end(ROW_MARGIN + ROW_PADDING);
        head.set_widget_name("mesh-columns");
        head.append(&spacer(ARROW));
        head.append(&spacer(DOT));
        let member = self.head_cell(
            words,
            Table::Members,
            words.get("mesh.column.member").as_str(),
            Some("name"),
            None,
            false,
        );
        member.set_hexpand(true);
        head.append(&member);
        for entry in columns.shown() {
            let column = entry.column;
            let name = self.head_cell(
                words,
                Table::Members,
                words.get(column.title_id()).as_str(),
                column.sort(Table::Members),
                Some(sizes.of(column)),
                column.right(),
            );
            head.append(&name);
        }
        head
    }

    /// The name of one column: the same weight and colour whether it sorts or not, the arrow only on the column
    /// the table is sorted by. `group` is the column's size group, or `None` for the member's, which takes what is
    /// left.
    pub(super) fn head_cell(
        self: &Rc<Self>,
        words: &Words,
        table: Table,
        title: &str,
        sort: Option<&'static str>,
        group: Option<&gtk::SizeGroup>,
        right: bool,
    ) -> gtk::Widget {
        let label = gtk::Label::new(Some(title));
        label.set_xalign(if right { 1.0 } else { 0.0 });
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_valign(gtk::Align::Center);
        label.add_css_class("mesh-quiet");
        let widget: gtk::Widget = match sort {
            None => label.upcast(),
            Some(id) => self.sort_button(words, table, title, id, label, right),
        };
        if let Some(group) = group {
            group.add_widget(&widget);
        }
        widget
    }

    /// The name of a column that sorts: a flat button with the text of the other names. The arrow stands after
    /// the name, or before it in a column of numbers, which end at the right edge.
    fn sort_button(
        self: &Rc<Self>,
        words: &Words,
        table: Table,
        title: &str,
        id: &'static str,
        label: gtk::Label,
        right: bool,
    ) -> gtk::Widget {
        let sorting = self.sorting_of(table);
        let current = sorting.is_some_and(|sorting| sorting.id == id);
        let descending = sorting.is_some_and(|sorting| sorting.descending);
        let mark = gtk::Image::from_icon_name(if descending {
            "pan-down-symbolic"
        } else {
            "pan-up-symbolic"
        });
        mark.set_pixel_size(ARROW);
        mark.set_valign(gtk::Align::Center);
        mark.add_css_class("mesh-quiet");
        mark.set_accessible_role(gtk::AccessibleRole::Presentation);
        mark.set_visible(current);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, DOT_GAP);
        content.set_halign(if right {
            gtk::Align::End
        } else {
            gtk::Align::Start
        });
        if right {
            content.append(&mark);
            content.append(&label);
        } else {
            content.append(&label);
            content.append(&mark);
        }
        let button = gtk::Button::new();
        button.set_child(Some(&content));
        button.add_css_class("flat");
        button.add_css_class("mesh-head");
        button.set_widget_name(&format!("mesh-head-{id}"));
        let state = match (current, descending) {
            (false, _) => String::new(),
            (true, false) => words.get("mesh.sort.ascending"),
            (true, true) => words.get("mesh.sort.descending"),
        };
        button.update_property(&[
            gtk::accessible::Property::Label(title),
            gtk::accessible::Property::Description(state.as_str()),
        ]);
        let page = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                page.sort_by(table, id);
            }
        });
        button.upcast()
    }

    /// How a table is sorted now; the subnets are not sorted until a name of a column is pressed.
    fn sorting_of(&self, table: Table) -> Option<Sorting> {
        match table {
            Table::Members => Some(self.sorting.get()),
            Table::Subnets => self.subnet_sorting.get(),
        }
    }

    /// The name of a column was pressed: sort by it, or turn the order round when the table already is. The sort
    /// menu follows. The table is drawn again once the signal has been handled: the button goes away with it.
    fn sort_by(self: &Rc<Self>, table: Table, id: &'static str) {
        if table == Table::Subnets {
            // The core does not sort the subnets: the page does, and draws them again.
            let before = self.subnet_sorting.get();
            self.subnet_sorting.set(Some(Sorting {
                id,
                descending: before.is_some_and(|before| before.id == id && !before.descending),
            }));
            let page = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.draw_subnets();
                }
            });
            return;
        }
        let before = self.sorting.get();
        let after = Sorting {
            id,
            descending: before.id == id && !before.descending,
        };
        self.sorting.set(after);
        if after.id != before.id {
            self.sync_sort_menu(after.id);
            (self.asked)(Asked::Sort(id));
        }
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                page.state.borrow_mut().sorting = Some(page.sorting.get());
                page.draw_members();
            }
        });
    }

    /// Shows the sort order in the menu without taking it for the user's doing.
    fn sync_sort_menu(&self, id: &str) {
        if let Some(place) = Query::SORTS.iter().position(|sort| *sort == id) {
            self.syncing.set(true);
            self.sort_menu.set_selected(place as u32);
            self.syncing.set(false);
        }
    }

    fn draw_group(
        self: &Rc<Self>,
        words: &Words,
        state: &Drawn,
        group: &GroupShown,
        columns: &Columns,
        sizes: &Sizes,
        descending: bool,
    ) -> gtk::ListBox {
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_widget_name(&format!(
            "mesh-section-{}",
            if group.key.is_empty() {
                "all"
            } else {
                &group.key
            }
        ));
        list.update_property(&[gtk::accessible::Property::Label(
            group
                .title
                .clone()
                .unwrap_or_else(|| words.get("mesh.view.members"))
                .as_str(),
        )]);
        let mut actions: Vec<Option<Action>> = Vec::new();
        let add = |list: &gtk::ListBox,
                   actions: &mut Vec<Option<Action>>,
                   row: gtk::ListBoxRow,
                   action: Option<Action>| {
            row.set_activatable(action.is_some());
            list.append(&row);
            actions.push(action);
        };

        let group_key = format!("g:{}", group.key);
        let open = state.open.get(&group_key).copied().unwrap_or(group.open);
        if let Some(title) = &group.title {
            let row = group_header(words, title, group, open, columns, sizes);
            self.remember(&row);
            add(
                &list,
                &mut actions,
                row,
                Some(Action::Toggle(group_key, open)),
            );
            if !open {
                self.connect(&list, actions);
                return list;
            }
            if let Some(summary) = &group.summary {
                for range in &summary.ranges {
                    let row = range_row(range, columns, sizes);
                    add(&list, &mut actions, row, None);
                }
            }
        }
        let rows: Vec<&RowShown> = if descending {
            group.rows.iter().rev().collect()
        } else {
            group.rows.iter().collect()
        };
        for member in rows {
            let key = format!("r:{}", member.id);
            let expandable = !member.children.is_empty();
            let member_open = expandable && state.open.get(&key).copied().unwrap_or(member.open);
            // The row opens the details; folding is the arrow's own button.
            let toggle = expandable.then(|| self.folder(Action::Toggle(key, member_open)));
            let row = member_row(
                words,
                member,
                expandable,
                member_open,
                !actions.is_empty(),
                columns,
                sizes,
                toggle,
            );
            self.remember(&row);
            add(
                &list,
                &mut actions,
                row,
                Some(Action::Select(member_key(&member.id))),
            );
            if !member_open {
                continue;
            }
            let everything = state.all.contains(&member.id);
            let count = if everything {
                member.children.len()
            } else {
                member.visible
            };
            for child in member.children.iter().take(count) {
                for row in self.child_rows(words, &member.id, child) {
                    add(&list, &mut actions, row, None);
                }
            }
            if !everything {
                if let Some(remaining) = &member.remaining {
                    let row = more_row(remaining);
                    add(
                        &list,
                        &mut actions,
                        row,
                        Some(Action::More(member.id.clone())),
                    );
                }
            }
        }
        self.connect(&list, actions);
        list
    }

    /// Notes a row that can take the focus again after the table is drawn anew, and a member's row as the one
    /// that opens the member's details.
    pub(super) fn remember(&self, row: &gtk::ListBoxRow) {
        let name = row.widget_name().to_string();
        if let Some(id) = name.strip_prefix("mesh-row-") {
            self.selectable
                .borrow_mut()
                .insert(member_key(id), row.clone());
        }
        if let Some(id) = name.strip_prefix("mesh-subnet-") {
            self.selectable
                .borrow_mut()
                .insert(subnet_key(id), row.clone());
        }
        if name.starts_with("mesh-group-")
            || name.starts_with("mesh-row-")
            || name.starts_with("mesh-subnet-")
        {
            self.rows.borrow_mut().insert(name, row.clone());
        }
    }

    /// What the button of an arrow does: the action, once the click has been handled. The table is drawn again
    /// then, not inside the click: the button goes away with it.
    pub(super) fn folder(self: &Rc<Self>, action: Action) -> Rc<dyn Fn()> {
        let page: Weak<Inner> = Rc::downgrade(self);
        Rc::new(move || {
            let page = page.clone();
            let action = action.clone();
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    page.apply(&action);
                }
            });
        })
    }

    /// Makes a row's activation (a click, Enter, Space) do what the row says. The list is drawn again once the
    /// signal has been handled, not inside it: the row that was activated goes away with it.
    pub(super) fn connect(self: &Rc<Self>, list: &gtk::ListBox, actions: Vec<Option<Action>>) {
        let page: Weak<Inner> = Rc::downgrade(self);
        list.connect_row_activated(move |_, row| {
            let Some(Some(action)) = usize::try_from(row.index())
                .ok()
                .and_then(|place| actions.get(place))
                .cloned()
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

    /// Unfolds or folds, or shows the rest. The focus goes back to the row that was pressed, or for the rest of
    /// the children to the member that has them, so that it is not lost with the row that is drawn again.
    pub(super) fn apply(self: &Rc<Self>, action: &Action) {
        // What is drawn again is the table of the subnets or the table of the members; the focus goes back to
        // the row that was pressed.
        let (focus, subnets) = match action {
            Action::Select(key) => {
                self.open_detail(key);
                return;
            }
            Action::Toggle(key, _) => match (key.strip_prefix("g:"), key.strip_prefix("s:")) {
                (Some(group), _) => (format!("mesh-group-{group}"), false),
                (_, Some(subnet)) => (format!("mesh-subnet-{subnet}"), true),
                _ => (
                    format!("mesh-row-{}", key.strip_prefix("r:").unwrap_or(key)),
                    false,
                ),
            },
            Action::More(id) => match id.strip_prefix("s:") {
                Some(subnet) => (format!("mesh-subnet-{subnet}"), true),
                None => (format!("mesh-row-{id}"), false),
            },
        };
        {
            let mut state = self.state.borrow_mut();
            match action {
                Action::Toggle(key, open) => {
                    state.open.insert(key.clone(), !open);
                }
                Action::More(id) => {
                    state.all.insert(id.clone());
                }
                Action::Select(_) => {}
            }
        }
        *self.focus_after.borrow_mut() = Some(focus);
        if subnets {
            self.draw_subnets();
        } else {
            self.draw_members();
        }
    }
}
