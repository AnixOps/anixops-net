//! Replaying a request.

use super::*;

impl Inner {
    // ---- replay

    pub(super) fn open_replay(self: &Rc<Self>) {
        let (Some(row), Some(found)) = (
            self.selected.borrow().clone(),
            self.exchange.borrow().clone(),
        ) else {
            return;
        };
        let text = |id: &str| self.text(id);
        let entry = |name: &str, value: &str| {
            let entry = gtk::Entry::new();
            entry.set_text(value);
            entry.set_placeholder_text(Some(name));
            entry.update_property(&[gtk::accessible::Property::Label(name)]);
            entry
        };
        let area = |name: &str, value: &str, editable: bool| {
            let view = gtk::TextView::new();
            view.set_monospace(true);
            view.set_editable(editable);
            view.set_wrap_mode(gtk::WrapMode::WordChar);
            view.buffer().set_text(value);
            view.update_property(&[gtk::accessible::Property::Label(name)]);
            let scroller = gtk::ScrolledWindow::new();
            scroller.set_min_content_height(72);
            scroller.set_max_content_height(140);
            scroller.set_propagate_natural_height(true);
            scroller.add_css_class("card");
            scroller.set_child(Some(&view));
            (view, scroller)
        };
        let method = entry(text("requests.replay.method"), &found.method);
        let url = entry(text("requests.replay.url"), &found.url);
        let header_text: String = found
            .request
            .headers
            .iter()
            .map(|header| format!("{}: {}\n", header.name, header.value))
            .collect();
        let (headers, headers_box) = area(text("requests.replay.headers"), &header_text, true);
        let body_text = if capture::is_text(&found.request.body.bytes) {
            String::from_utf8_lossy(&found.request.body.bytes).into_owned()
        } else {
            String::new()
        };
        let (body, body_box) = area(text("requests.replay.body"), &body_text, true);
        let (result, result_box) = area(text("requests.tab.response"), "", false);
        let status = caption();
        status.set_selectable(true);
        let send = gtk::Button::with_label(text("requests.replay.send"));
        send.add_css_class("suggested-action");
        send.set_halign(gtk::Align::End);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.set_margin_top(12);
        column.set_margin_bottom(12);
        column.set_margin_start(12);
        column.set_margin_end(12);
        for widget in [
            method.upcast_ref::<gtk::Widget>(),
            url.upcast_ref(),
            headers_box.upcast_ref(),
            body_box.upcast_ref(),
            send.upcast_ref(),
            status.upcast_ref(),
            result_box.upcast_ref(),
        ] {
            column.append(widget);
        }
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_child(Some(&column));
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&scroller));
        let dialog = adw::Dialog::new();
        dialog.set_title(&self.format("requests.replay.title", &[&row.method]));
        dialog.set_content_width(560);
        dialog.set_content_height(560);
        dialog.set_child(Some(&view));
        let inner = Rc::clone(self);
        send.connect_clicked(move |send| {
            let lines: Vec<Value> = {
                let buffer = headers.buffer();
                let all = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                all.lines()
                    .filter_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        Some(json!([name.trim(), value.trim()]))
                    })
                    .collect()
            };
            let payload = {
                let buffer = body.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string()
            };
            let request = json!({
                "method": method.text().trim(),
                "url": url.text().trim(),
                "headers": lines,
                "body_base64": capture::encode_base64(payload.as_bytes()),
            });
            status.set_label(inner.text("requests.replay.sending"));
            send.set_sensitive(false);
            let inner = Rc::clone(&inner);
            let (status, result, send) = (status.clone(), result.clone(), send.clone());
            glib::spawn_future_local(async move {
                match ask(
                    &inner.link,
                    "replay_request",
                    json!({ "request": request }),
                    SLOW_PATIENCE,
                )
                .await
                {
                    Ok(answer) => {
                        let bytes = capture::decode_base64(
                            answer
                                .get("bodyBase64")
                                .and_then(Value::as_str)
                                .unwrap_or_default(),
                        );
                        let code = answer.get("status").and_then(Value::as_i64).unwrap_or(0);
                        let ms = answer.get("elapsedMs").and_then(Value::as_i64).unwrap_or(0);
                        status.set_label(&inner.format(
                            "requests.replay.result",
                            &[&code.to_string(), &capture::duration(ms)],
                        ));
                        result
                            .buffer()
                            .set_text(&capture::show(&bytes, Mode::Pretty));
                    }
                    Err(error) => {
                        status.set_label(&inner.format("requests.replay.failed", &[&error]));
                    }
                }
                send.set_sensitive(true);
            });
        });
        dialog.present(Some(&self.list));
    }
}
