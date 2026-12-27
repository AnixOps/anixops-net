//! 扫描子网 on a member's subnet and 命名 on a device behind it (docs/mesh-ui.md, 子网内的设备).

use serde_json::json;

use super::*;
use crate::mesh::{ChildShown, Scan};

/// A small flat button at the end of a child's line, named for a screen reader with what it acts on.
fn child_action(text: &str, name: &str, of: &str) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.set_widget_name(name);
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.update_property(&[gtk::accessible::Property::Label(&format!("{text} {of}"))]);
    button
}

/// The line under a subnet that says how its last scan stands.
fn note_row(text: &str) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&spacer(DOT));
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_hexpand(true);
    label.add_css_class("mesh-quiet");
    label.set_margin_top(6);
    label.set_margin_bottom(6);
    row.append(&label);
    let row = gtk::ListBoxRow::builder().child(&row).build();
    row.update_property(&[gtk::accessible::Property::Label(text)]);
    row
}

impl Inner {
    /// The line of a child of the member `owner`, with its action, and the note of a scan under it.
    pub(super) fn child_rows(
        self: &Rc<Self>,
        words: &Words,
        owner: &str,
        child: &ChildShown,
    ) -> Vec<gtk::ListBoxRow> {
        let mut actions = Vec::new();
        if let Some(scan) = child.scan.as_ref().filter(|scan| scan.offered) {
            let name = format!("mesh-scan-{owner}-{}", child.name);
            let button = child_action(&words.get("mesh.scan.action"), &name, &child.name);
            button.set_sensitive(!scan.busy);
            let (page, subnet) = (Rc::downgrade(self), child.name.clone());
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.scan_subnet(&subnet);
                }
            });
            actions.push(button);
        }
        if let Some(address) = &child.address {
            let name = format!("mesh-name-{owner}-{address}");
            let button = child_action(&words.get("mesh.device.name"), &name, &child.name);
            let current = if child.unnamed {
                String::new()
            } else {
                child.name.clone()
            };
            let (page, address) = (Rc::downgrade(self), address.clone());
            button.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.name_device(&address, &current);
                }
            });
            actions.push(button);
        }
        let mut rows = vec![child_row(child, &actions)];
        if let Some(note) = child.scan.as_ref().and_then(|scan| scan.note.as_deref()) {
            rows.push(note_row(note));
        }
        rows
    }

    /// Asks for a scan; how it stands comes with the next answers.
    fn scan_subnet(self: &Rc<Self>, subnet: &str) {
        self.say(None);
        let page = Rc::downgrade(self);
        (self.send)(
            Request {
                command: Scan::SCAN_COMMAND,
                args: json!({ "subnet": subnet }),
                changes: true,
            },
            Box::new(move |outcome| {
                if let (Some(page), Some(code)) = (page.upgrade(), outcome.code) {
                    page.say_refusal(&code);
                }
            }),
        );
    }

    /// 命名: the name kept on this device for an address; saved empty, it is removed.
    fn name_device(self: &Rc<Self>, address: &str, current: &str) {
        let page = Rc::downgrade(self);
        let target = address.to_owned();
        let save: mesh_dialogs::Save = Rc::new(move |name: String, done: Done| {
            let Some(page) = page.upgrade() else {
                return done(None);
            };
            let (command, args) = if name.is_empty() {
                ("remove_device", json!({ "address": target }))
            } else {
                ("save_device", json!({ "address": target, "name": name }))
            };
            (page.send)(
                Request {
                    command,
                    args,
                    changes: true,
                },
                Box::new(move |outcome| done(outcome.code)),
            );
        });
        self.present(&mesh_dialogs::device(self.language, address, current, save));
    }
}
