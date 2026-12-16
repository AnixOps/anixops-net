//! 添加授权: the form that grants a verified member one address or subnet through this device.

use std::rc::Rc;

use adw::prelude::*;

use super::{group, note, Frame, Submit};
use crate::mesh::{self, Words};
use crate::mesh_own::{new_grant, waypoint_setting, Change, WaypointShown};
use crate::Language;

/// The form of a grant: the member (only one whose key was verified), the address or subnet it may reach, and what
/// the setting does. The whole setting is sent with the grant added; the core says why a grant is not taken.
pub fn grant(language: Language, waypoint: &WaypointShown, submit: Submit) -> adw::Dialog {
    let words = Words(language);
    let members = waypoint.members.clone();
    let member = adw::ComboRow::new();
    member.set_widget_name("mesh-grant-member");
    member.add_css_class("mesh-combo");
    member.set_title(&words.get("mesh.waypoint.member"));
    let names: Vec<&str> = members.iter().map(|member| member.name.as_str()).collect();
    member.set_model(Some(&gtk::StringList::new(&names)));
    let target = adw::EntryRow::new();
    target.set_widget_name("mesh-grant-target");
    target.set_title(&words.get("mesh.waypoint.target"));
    let fields = group(None);
    fields.add(&member);
    fields.add(&target);
    let hint = group(None);
    hint.add(&note(&words.get("mesh.waypoint.target_hint")));
    let empty = group(None);
    empty.add(&note(&words.get("mesh.waypoint.no_verified")));
    empty.set_visible(members.is_empty());

    let dirty: Rc<dyn Fn() -> bool> = Rc::new({
        let target = target.clone();
        move || !target.text().trim().is_empty()
    });
    let frame = Frame::new(
        language,
        "mesh-grant",
        &words.get("mesh.waypoint.grant_add"),
        Some(&words.get("mesh.waypoint.grant_add")),
        &words.get("action.cancel"),
        420,
        Some(dirty),
    );
    frame.fill(&[&fields, &hint, &empty]);
    if members.is_empty() {
        if let Some(button) = &frame.primary {
            button.set_sensitive(false);
        }
    }
    if let Some(button) = &frame.primary {
        let enabled = waypoint.enabled;
        let existing = waypoint.grants.clone();
        button.connect_clicked({
            let frame = frame.clone();
            move |_| {
                let chosen = members.get(member.selected() as usize);
                match new_grant(chosen, target.text().as_str()) {
                    Some(added) => {
                        let mut grants = existing.clone();
                        grants.push(added);
                        frame.send(
                            words,
                            &submit,
                            Change::Waypoint(waypoint_setting(enabled, &grants)),
                        );
                    }
                    None => frame.say(Some(
                        mesh::failure(&words, Some("invalid_argument")).as_str(),
                    )),
                }
            }
        });
    }
    frame.dialog
}
