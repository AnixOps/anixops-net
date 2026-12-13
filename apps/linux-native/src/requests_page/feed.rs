//! The feed of requests: polling, drawing and the rows.

use super::*;

impl Inner {
    // ---- the feed

    /// The filter changed (typed, or a quick filter): the list starts over.
    pub(super) fn filter_changed(self: &Rc<Self>) {
        let quick: Vec<&str> = self
            .quick
            .iter()
            .zip(capture::QUICK)
            .filter(|(button, _)| button.is_active())
            .map(|(_, id)| id)
            .collect();
        let args = capture::combine_args(&quick, &self.search.text());
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let combined = ask(&inner.link, "view.combine_filter", args, ASK_PATIENCE).await;
            if let Ok(Value::String(combined)) = combined {
                *inner.filter.borrow_mut() = combined;
            }
            *inner.rows.borrow_mut() = json!([]);
            inner.next_seq.set(0);
            inner.next_rev.set(None);
            inner.poll(true);
        });
    }

    pub(super) fn poll(self: &Rc<Self>, force: bool) {
        if self.polling.replace(true) {
            self.again.set(self.again.get() || force);
            return;
        }
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let force = force || inner.again.replace(false);
            inner.poll_once(force).await;
            inner.polling.set(false);
        });
    }

    async fn poll_once(self: &Rc<Self>, force: bool) {
        if let Ok(answer) = ask(
            &self.link,
            capture::CONTROL,
            capture::request("capture", &[]),
            ASK_PATIENCE,
        )
        .await
        {
            self.capture.set(Status::read(&answer));
            let on = self.capture.get().enabled;
            let (icon, wording) = if on {
                ("media-playback-pause-symbolic", "requests.pause")
            } else {
                ("media-playback-start-symbolic", "requests.resume")
            };
            self.pause.set_icon_name(icon);
            self.pause.set_tooltip_text(Some(self.text(wording)));
            self.pause
                .update_property(&[gtk::accessible::Property::Label(self.text(wording))]);
        }
        let mut fields = vec![
            ("since_seq", json!(self.next_seq.get())),
            ("limit", json!(PAGE)),
        ];
        if let Some(rev) = self.next_rev.get() {
            fields.push(("since_rev", json!(rev)));
        }
        let filter = self.filter.borrow().clone();
        if !filter.is_empty() {
            fields.push(("filter", json!(filter)));
        }
        let Ok(answer) = ask(
            &self.link,
            capture::CONTROL,
            capture::request("capture_requests", &fields),
            ASK_PATIENCE,
        )
        .await
        else {
            return;
        };
        if let Some(error) = answer.get("error").filter(|error| error.is_object()) {
            let at = error.get("at").and_then(Value::as_i64).unwrap_or(0);
            self.say(&self.format("requests.invalid_filter", &[&at.to_string()]));
            return;
        }
        self.say("");
        let fresh = answer
            .get("requests")
            .and_then(Value::as_array)
            .is_some_and(|list| !list.is_empty());
        let dropped = answer
            .get("dropped_before_seq")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            > 0;
        let changed = fresh || dropped || force;
        if fresh || dropped {
            let rows = self.rows.borrow().clone();
            if let Ok(merged) = ask(
                &self.link,
                "view.merge_requests",
                json!({ "rows": rows, "answer": answer }),
                ASK_PATIENCE,
            )
            .await
            {
                *self.rows.borrow_mut() = merged;
            }
        }
        if answer.get("last_rev").is_some_and(|rev| !rev.is_null()) {
            let current = self.next_rev.get();
            if let Ok(next) = ask(
                &self.link,
                "view.next_rev",
                json!({ "current": current, "answer": answer, "page": PAGE }),
                ASK_PATIENCE,
            )
            .await
            {
                if let Some(next) = next.as_u64() {
                    self.next_rev.set(Some(next));
                }
            }
        } else {
            let rows = self.rows.borrow().clone();
            let last = answer.get("last_seq").and_then(Value::as_u64).unwrap_or(0);
            if let Ok(next) = ask(
                &self.link,
                "view.next_since",
                json!({ "rows": rows, "lastSeq": last }),
                ASK_PATIENCE,
            )
            .await
            {
                if let Some(next) = next.as_u64() {
                    self.next_seq.set(next);
                }
            }
        }
        if !changed {
            return;
        }
        let rows = self.rows.borrow().clone();
        let args = json!({
            "rows": rows,
            "by": capture::COLUMNS[self.by.get()],
            "descending": self.descending.get(),
        });
        if let Ok(Value::Array(sorted)) =
            ask(&self.link, "view.request_rows", args, ASK_PATIENCE).await
        {
            let rows: Vec<Row> = sorted.iter().map(Row::read).collect();
            *self.shown.borrow_mut() = rows;
            self.draw();
        }
    }

    /// Draws the table for the rows and the scope that are known now.
    pub(super) fn draw(self: &Rc<Self>) {
        let scope = SCOPES[self.scope.get()];
        let all = self.shown.borrow();
        let rows: Vec<&Row> = all.iter().filter(|row| row.in_scope(scope)).collect();
        let total = self.rows.borrow().as_array().map_or(0, Vec::len);
        self.count.set_label(&self.format(
            "requests.shown",
            &[&rows.len().to_string(), &total.to_string()],
        ));
        self.count.set_visible(true);
        self.placeholder
            .set_label(if !self.filter.borrow().is_empty() || total > 0 {
                self.text("requests.none")
            } else if !self.capture.get().enabled {
                self.text("requests.off")
            } else {
                self.text("requests.empty")
            });
        let wanted = self.selected.borrow().clone();
        self.syncing.set(true);
        // Only what changed is replaced, so the scroll position and the focus stay where they are.
        {
            let mut drawn = self.drawn.borrow_mut();
            let common = drawn
                .iter()
                .zip(rows.iter())
                .take_while(|(old, new)| *old == **new)
                .count();
            if common != drawn.len() || common != rows.len() {
                let items: Vec<glib::BoxedAnyObject> = rows[common..]
                    .iter()
                    .map(|row| glib::BoxedAnyObject::new((*row).clone()))
                    .collect();
                self.store
                    .splice(common as u32, (drawn.len() - common) as u32, &items);
                drawn.truncate(common);
                drawn.extend(rows[common..].iter().map(|row| (*row).clone()));
            }
        }
        let chosen = wanted.as_ref().and_then(|wanted| {
            rows.iter()
                .position(|row| wanted.same_request(row))
                .map(|at| at as u32)
        });
        let place = chosen.unwrap_or(gtk::INVALID_LIST_POSITION);
        if self.selection.selected() != place {
            self.selection.set_selected(place);
        }
        self.placeholder.set_visible(rows.is_empty());
        self.syncing.set(false);
        let still = chosen.is_some();
        drop(all);
        if !still && wanted.is_some() {
            // The request left the list (filtered out or dropped): the inspector keeps what it shows.
            self.replay.set_sensitive(self.exchange.borrow().is_some());
        }
    }

    /// The seven cells of a row, in the order of [`CELLS`].
    pub(super) fn build_row() -> gtk::Box {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.set_margin_start(12);
        line.set_margin_end(12);
        line.set_margin_top(8);
        line.set_margin_bottom(8);
        for (column, right) in CELLS {
            let label = gtk::Label::new(None);
            label.set_xalign(if right { 1.0 } else { 0.0 });
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_single_line_mode(true);
            label.add_css_class("numeric");
            RequestsPage::size_column(&label, column);
            line.append(&label);
        }
        line
    }

    /// Puts a request into the cells of a row that [`Self::build_row`] made.
    pub(super) fn fill_row(line: &gtk::Box, row: &Row) {
        let texts = [
            row.seq.to_string(),
            row.method.clone(),
            row.status_text(),
            row.host.clone(),
            row.path.clone(),
            row.size_text(),
            row.duration_text(),
        ];
        let mut cell = line.first_child();
        for text in &texts {
            let Some(label) = cell.and_downcast_ref::<gtk::Label>() else {
                break;
            };
            label.set_label(text);
            let next = label.next_sibling();
            cell = next;
        }
        if let Some(status) = line
            .first_child()
            .and_then(|seq| seq.next_sibling())
            .and_then(|method| method.next_sibling())
        {
            for class in ["success", "warning", "error"] {
                status.remove_css_class(class);
            }
            if let Some(class) = tone_class(&row.tone) {
                status.add_css_class(class);
            }
        }
        line.update_property(&[gtk::accessible::Property::Label(&row.sentence())]);
    }
}
