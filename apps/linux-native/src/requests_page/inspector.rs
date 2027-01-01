//! The user's actions on the capture and the inspector of one request.

use super::*;

impl Inner {
    // ---- the user's actions

    pub(super) fn toggle_capture(self: &Rc<Self>) {
        let enabled = !self.capture.get().enabled;
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            if let Ok(answer) = ask(
                &inner.link,
                capture::CONTROL,
                capture::request("set_capture", &[("enabled", json!(enabled))]),
                SLOW_PATIENCE,
            )
            .await
            {
                inner.capture.set(Status::read(&answer));
            }
            inner.poll(true);
        });
    }

    pub(super) fn clear_capture(self: &Rc<Self>) {
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let _ = ask(
                &inner.link,
                capture::CONTROL,
                capture::request("clear_capture", &[]),
                ASK_PATIENCE,
            )
            .await;
            *inner.rows.borrow_mut() = json!([]);
            inner.next_seq.set(0);
            inner.next_rev.set(None);
            inner.select_at(None);
            inner.poll(true);
        });
    }

    pub(super) fn decrypt_host(self: &Rc<Self>) {
        let Some(row) = self.selected.borrow().clone() else {
            return;
        };
        if row.host.is_empty() {
            return;
        }
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let args = json!({ "host": row.host, "exclude": false });
            match ask(&inner.link, "add_decrypt_host", args, ASK_PATIENCE).await {
                Ok(_) => inner.say(&inner.format("requests.decrypt_host.done", &[&row.host])),
                Err(error) => inner.say(&inner.format("activity.failed", &[&error])),
            }
        });
    }

    pub(super) fn export_curl(self: &Rc<Self>) {
        let Some(row) = self.selected.borrow().clone() else {
            return;
        };
        self.more_popover.popdown();
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let args = json!({
                "format": "curl",
                "id": row.connection,
                "options": { "exchange": row.index },
            });
            let line = match ask(&inner.link, "export_capture", args, SLOW_PATIENCE).await {
                Ok(answer) => {
                    let place = answer
                        .get("location")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    inner.format("activity.export.saved", &[place])
                }
                Err(error) => inner.format("activity.export.failed", &[&error]),
            };
            inner.say(&line);
        });
    }

    pub(super) fn save_body(self: &Rc<Self>, panel: &Rc<BodyPanel>, open: bool) {
        let bytes = panel.bytes.borrow().clone();
        if bytes.is_empty() {
            return;
        }
        let content_type = panel
            .side
            .borrow()
            .as_ref()
            .and_then(|side| side.header("Content-Type").map(str::to_owned))
            .unwrap_or_default();
        let selected = self.selected.borrow().clone();
        let name = selected
            .as_ref()
            .and_then(|row| {
                row.path
                    .split('?')
                    .next()
                    .and_then(|path| path.rsplit('/').find(|part| !part.is_empty()))
                    .map(str::to_owned)
                    .or_else(|| Some(row.host.clone()))
            })
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "body".to_owned());
        let args = json!({ "file": {
            "data_base64": capture::encode_base64(&bytes),
            "content_type": content_type,
            "name": name,
        }});
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let command = if open { "open_body" } else { "save_body" };
            let line = match ask(&inner.link, command, args, SLOW_PATIENCE).await {
                Ok(answer) => {
                    let place = answer
                        .get("location")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    inner.format("requests.body.saved", &[place])
                }
                Err(error) => inner.format("activity.failed", &[&error]),
            };
            inner.say(&line);
        });
    }

    // ---- the inspector

    pub(super) fn select_at(self: &Rc<Self>, at: Option<usize>) {
        let row = at.and_then(|at| {
            let scope = SCOPES[self.scope.get()];
            self.shown
                .borrow()
                .iter()
                .filter(|row| row.in_scope(scope))
                .nth(at)
                .cloned()
        });
        self.epoch.set(self.epoch.get() + 1);
        *self.selected.borrow_mut() = row.clone();
        *self.exchange.borrow_mut() = None;
        let present = row.is_some();
        self.more_curl.set_sensitive(present);
        self.decrypt.set_sensitive(present);
        self.replay.set_sensitive(false);
        match row {
            None => self.clear_inspector(),
            Some(row) => {
                self.heading.set_label(&row.host);
                self.line.set_label(&row.sentence());
                self.heading.set_visible(true);
                self.line.set_visible(true);
                self.select.set_visible(false);
                self.draw_fields(&row, None);
                let inner = Rc::clone(self);
                glib::spawn_future_local(async move { inner.load_exchange(row).await });
            }
        }
    }

    fn clear_inspector(&self) {
        self.heading.set_label("");
        self.line.set_label("");
        self.heading.set_visible(false);
        self.line.set_visible(false);
        self.select.set_label(self.text("requests.select"));
        self.select.set_visible(true);
        self.fields.remove_all();
        for list in [
            &self.request_headers,
            &self.response_headers,
            &self.timeline,
            &self.siblings,
            &self.messages,
            &self.frames,
        ] {
            list.remove_all();
        }
        let empty = self.text("requests.body.empty");
        self.request_body.show(Vec::new(), None, empty, None);
        self.response_body.show(Vec::new(), None, empty, None);
        self.totals.set_label("");
        self.raw.buffer().set_text("");
    }

    fn draw_fields(&self, row: &Row, found: Option<&Exchange>) {
        self.fields.remove_all();
        let mut lines: Vec<(String, String)> = vec![
            (self.text("requests.field.url").to_owned(), row.url.clone()),
            (self.text("column.method").to_owned(), row.method.clone()),
            (self.text("column.status").to_owned(), row.status_text()),
            (self.text("column.type").to_owned(), row.kind.clone()),
            (self.text("column.duration").to_owned(), row.duration_text()),
            (
                self.text("requests.field.started").to_owned(),
                capture::clock_local(row.started_ms, local_offset()),
            ),
            (
                self.text("requests.field.version").to_owned(),
                row.version.clone(),
            ),
            (
                self.text("requests.field.connection").to_owned(),
                row.connection.to_string(),
            ),
            (
                self.text("requests.field.response_size").to_owned(),
                row.size_text(),
            ),
        ];
        if let Some(found) = found {
            lines.insert(
                8,
                (
                    self.text("requests.field.request_size").to_owned(),
                    size(found.request.body.size),
                ),
            );
            if let Some(note) = found.note.as_deref().filter(|note| !note.is_empty()) {
                let key = format!("requests.note.{note}");
                let said = client_strings::find(self.language, &key).unwrap_or("");
                lines.push((
                    self.text("requests.field.note").to_owned(),
                    if said.is_empty() {
                        note.to_owned()
                    } else {
                        said.to_owned()
                    },
                ));
            }
        }
        for (index, (name, value)) in lines.iter().enumerate() {
            if value.is_empty() {
                continue;
            }
            let line = KeyValue::new(name, index > 0);
            line.value.set_label(value);
            line.value.set_wrap(true);
            line.value.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            line.value.set_max_width_chars(36);
            line.value.set_selectable(true);
            self.fields.append(&line.root);
        }
    }

    /// The body of one side with its Content-Encoding undone by the core, and what to say about it.
    async fn undo(&self, side: &Side) -> (Vec<u8>, Option<String>) {
        let mut bytes = side.body.bytes.clone();
        let mut note = side.body.truncated.then(|| {
            self.format(
                "requests.body.truncated",
                &[&size(bytes.len() as u64), &size(side.body.size)],
            )
        });
        let coding = side.header("Content-Encoding").map(str::trim).unwrap_or("");
        if !bytes.is_empty() && !coding.is_empty() && !coding.eq_ignore_ascii_case("identity") {
            let args = json!({ "request": {
                "data_base64": capture::encode_base64(&bytes),
                "content_encoding": coding,
                "complete": !side.body.truncated,
            }});
            if let Ok(decoded) = ask(&self.link, "decode_body", args, ASK_PATIENCE).await {
                if let Some(data) = decoded.get("data_base64").and_then(Value::as_str) {
                    bytes = capture::decode_base64(data);
                    note = Some(self.format("requests.body.decoded", &[coding]));
                }
            }
        }
        (bytes, note)
    }

    async fn load_exchange(self: &Rc<Self>, row: Row) {
        let mine = self.epoch.get();
        let args = capture::request(
            "capture_exchange",
            &[
                ("id", json!(row.connection)),
                ("index", json!(row.index)),
                ("since_message", json!(0)),
            ],
        );
        let Ok(answer) = ask(&self.link, capture::CONTROL, args, ASK_PATIENCE).await else {
            return;
        };
        let found = Exchange::read(&answer);
        let Some(found) = found else {
            if mine == self.epoch.get() {
                self.select.set_label(self.text("requests.gone"));
                self.select.set_visible(true);
            }
            return;
        };
        let request = self.undo(&found.request).await;
        let response = self.undo(&found.response).await;
        if mine != self.epoch.get() {
            return;
        }
        let headers = |list: &gtk::ListBox, side: &Side| {
            list.remove_all();
            if side.headers.is_empty() {
                list.append(&text_row(self.text("requests.headers.empty"), false, None));
            }
            for header in &side.headers {
                list.append(&text_row(
                    &format!("{}: {}", header.name, header.value),
                    true,
                    None,
                ));
            }
        };
        headers(&self.request_headers, &found.request);
        headers(&self.response_headers, &found.response);
        let empty = self.text("requests.body.empty");
        self.request_body
            .show(request.0, request.1, empty, Some(found.request.clone()));
        self.response_body
            .show(response.0, response.1, empty, Some(found.response.clone()));
        self.draw_fields(&row, Some(&found));
        self.draw_timeline(&found);
        self.replay.set_sensitive(true);
        *self.exchange.borrow_mut() = Some(found);
        self.load_connection();
    }

    fn fill(&self, list: &gtk::ListBox, lines: Vec<String>, empty: &str) {
        list.remove_all();
        if lines.is_empty() && !empty.is_empty() {
            list.append(&text_row(empty, false, None));
        }
        for line in lines {
            list.append(&text_row(&line, true, None));
        }
    }

    fn draw_timeline(&self, found: &Exchange) {
        let offset = local_offset();
        let mut lines = vec![format!(
            "{}  {}",
            capture::clock_local(found.started_ms, offset),
            self.text("requests.timeline.started")
        )];
        match found.ended_ms {
            Some(ended) => lines.push(format!(
                "{}  {}, {}",
                capture::clock_local(ended, offset),
                self.text("requests.timeline.ended"),
                capture::duration((ended - found.started_ms).max(0))
            )),
            None => lines.push(self.text("requests.timeline.waiting").to_owned()),
        }
        self.fill(&self.timeline, lines, "");
        let messages = found
            .messages
            .iter()
            .map(|message| {
                let way = self.text(if message.up {
                    "requests.messages.up"
                } else {
                    "requests.messages.down"
                });
                let body = if message.text.is_empty() {
                    size(message.size)
                } else {
                    message.text.replace(['\r', '\n'], " ")
                };
                let label = message
                    .label
                    .as_deref()
                    .map_or(String::new(), |l| format!(" {l}"));
                format!(
                    "{}  {way}  {}{label}  {body}",
                    capture::clock_local(message.at_ms, offset),
                    message.kind
                )
            })
            .collect();
        self.fill(
            &self.messages,
            messages,
            self.text("requests.messages.empty"),
        );
    }

    /// The bytes of the connection and its frames, asked for when the tab that shows them is open.
    pub(super) fn load_connection(self: &Rc<Self>) {
        let Some(row) = self.selected.borrow().clone() else {
            return;
        };
        let mine = self.epoch.get();
        let inner = Rc::clone(self);
        glib::spawn_future_local(async move {
            let kept = ask(
                &inner.link,
                capture::CONTROL,
                capture::request("capture_connection", &[("id", json!(row.connection))]),
                ASK_PATIENCE,
            )
            .await
            .ok()
            .and_then(|answer| capture::Connection::read(&answer));
            let frames = if row.version.contains('2') {
                ask(
                    &inner.link,
                    capture::CONTROL,
                    capture::request(
                        "capture_h2_frames",
                        &[("id", json!(row.connection)), ("since", json!(0))],
                    ),
                    ASK_PATIENCE,
                )
                .await
                .map(|answer| capture::read_frames(&answer))
                .unwrap_or_default()
            } else {
                Vec::new()
            };
            if mine != inner.epoch.get() {
                return;
            }
            let offset = local_offset();
            let siblings = kept
                .as_ref()
                .map(|kept| {
                    kept.http
                        .iter()
                        .map(|(method, status, url)| {
                            format!(
                                "{method} {} {url}",
                                status.map_or("…".to_owned(), |status| status.to_string())
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            inner.fill(&inner.siblings, siblings, "");
            let lines = frames
                .iter()
                .map(|frame| {
                    format!(
                        "{}  {} {}  {} {}  #{}  {} B{}",
                        capture::clock_local(frame.at_ms, offset),
                        frame.link,
                        if frame.up { "↑" } else { "↓" },
                        frame.kind,
                        frame.flags,
                        frame.stream,
                        frame.length,
                        frame
                            .error
                            .as_deref()
                            .map_or(String::new(), |e| format!("  {e}"))
                    )
                })
                .collect();
            inner.fill(&inner.frames, lines, inner.text("requests.frames.empty"));
            match kept {
                Some(kept) if !kept.chunks.is_empty() => {
                    let mut totals = inner.format(
                        "requests.connection.totals",
                        &[&size(kept.up_seen), &size(kept.down_seen)],
                    );
                    if kept.truncated {
                        totals.push('\n');
                        totals.push_str(inner.text("requests.connection.truncated"));
                    }
                    inner.totals.set_label(&totals);
                    let mut text = String::new();
                    for chunk in &kept.chunks {
                        text.push_str(&format!(
                            "{} {} {}\n{}\n",
                            if chunk.up { "↑" } else { "↓" },
                            capture::clock_local(chunk.at_ms, offset),
                            size(chunk.data.len() as u64),
                            capture::hex(&chunk.data, 4096)
                        ));
                        if text.len() > 200_000 {
                            break;
                        }
                    }
                    inner.raw.buffer().set_text(&text);
                }
                _ => {
                    inner.totals.set_label("");
                    inner
                        .raw
                        .buffer()
                        .set_text(inner.text("requests.connection_raw.empty"));
                }
            }
        });
    }
}
