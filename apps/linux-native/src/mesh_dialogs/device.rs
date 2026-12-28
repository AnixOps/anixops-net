//! 命名设备: the name this device keeps for an address behind an advertised subnet.

use std::rc::Rc;

use adw::prelude::*;

use super::{group, note, Done, Frame};
use crate::mesh::{self, Words};
use crate::Language;

/// Saves the name of the address the form is for, or removes it when empty, and calls `Done` when it knows.
pub type Save = Rc<dyn Fn(String, Done)>;

/// The longest name the field takes.
const LONGEST: i32 = 64;

/// The form: one field, which holds the current name, and what the name is kept for.
pub fn device(language: Language, address: &str, current: &str, save: Save) -> adw::Dialog {
    let words = Words(language);
    let name = adw::EntryRow::new();
    name.set_widget_name("mesh-device-name");
    name.set_title(&words.get("mesh.device.name_field"));
    name.set_text(current);
    name.connect_changed(|name| {
        let text = name.text();
        if text.chars().count() > LONGEST as usize {
            let cut: String = text.chars().take(LONGEST as usize).collect();
            name.set_text(&cut);
        }
    });
    let fields = group(None);
    fields.add(&name);
    let hint = group(None);
    hint.add(&note(&words.get("mesh.device.name_note")));

    let dirty: Rc<dyn Fn() -> bool> = Rc::new({
        let (name, current) = (name.clone(), current.to_owned());
        move || name.text().trim() != current
    });
    let frame = Frame::new(
        language,
        "mesh-device",
        &words.fmt("mesh.device.name_title", &[address]),
        Some(&words.get("action.save")),
        &words.get("action.cancel"),
        360,
        Some(dirty),
    );
    frame.fill(&[&fields, &hint]);
    if let Some(button) = &frame.primary {
        button.connect_clicked({
            let frame = frame.clone();
            move |_| {
                let typed = name.text().trim().to_owned();
                if typed.contains(',') {
                    frame.say(Some(&mesh::failure(&words, Some("invalid_argument"))));
                    return;
                }
                frame.say(None);
                frame.busy(true);
                let answered = frame.clone();
                save(
                    typed,
                    Box::new(move |code| answered.finish_send(words, code, false)),
                );
            }
        });
    }
    frame.dialog
}
