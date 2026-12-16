//! 添加自定义路径 and 编辑路径: the editor of a custom path (moved out of `mesh_dialogs.rs`, which is at the size
//! limit).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::{group, markup, note, radio_row, Frame, Submit};
use crate::mesh::{self, Words};
use crate::mesh_own::{self, Change, Forms, PathDraft, PathSlot};
use crate::Language;

/// What the editor of a path holds while it is open.
struct PathState {
    is_member: bool,
    target: String,
    via: Vec<String>,
    bidirectional: bool,
}

/// The editor of a path: everything it draws again when something changes.
struct Editor {
    words: Words,
    forms: Forms,
    state: RefCell<PathState>,
    /// Set while the editor puts a control right, so that this is not taken for the user's doing.
    filling: Cell<bool>,
    target: adw::ComboRow,
    advertiser: gtk::Label,
    waypoints: gtk::ListBox,
    add_waypoint: gtk::Button,
    preview: gtk::Label,
    /// 「双向」 and what to know before turning it on (or why the path cannot be changed).
    bidirectional: adw::SwitchRow,
    notes: gtk::Label,
}

impl Editor {
    fn draft(&self) -> PathDraft {
        let state = self.state.borrow();
        PathDraft {
            is_member: state.is_member,
            target: state.target.clone(),
            via: state.via.clone(),
            bidirectional: state.bidirectional,
        }
    }

    fn key(&self) -> String {
        let state = self.state.borrow();
        format!(
            "{}|{}|{}|{}",
            state.is_member,
            state.target,
            state.via.join(","),
            state.bidirectional
        )
    }

    /// The choices of the target box: the members, or the subnets that have a route.
    fn fill_targets(&self) {
        self.filling.set(true);
        let state = self.state.borrow();
        let (names, at): (Vec<String>, Option<usize>) = if state.is_member {
            (
                self.forms
                    .path_members
                    .iter()
                    .map(|member| member.name.clone())
                    .collect(),
                self.forms
                    .path_members
                    .iter()
                    .position(|member| member.id == state.target),
            )
        } else {
            (
                self.forms
                    .path_subnets
                    .iter()
                    .map(|subnet| subnet.display.clone())
                    .collect(),
                self.forms
                    .path_subnets
                    .iter()
                    .position(|subnet| subnet.cidr == state.target),
            )
        };
        drop(state);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.target.set_model(Some(&gtk::StringList::new(&refs)));
        self.target
            .set_selected(at.map_or(gtk::INVALID_LIST_POSITION, |at| at as u32));
        self.filling.set(false);
        self.show_advertiser();
    }

    /// A path to a subnet says who advertises it.
    fn show_advertiser(&self) {
        let state = self.state.borrow();
        let who = if state.is_member {
            None
        } else {
            self.forms
                .path_subnets
                .iter()
                .find(|subnet| subnet.cidr == state.target)
                .and_then(|subnet| subnet.advertiser.clone())
        };
        self.advertiser
            .set_label(&who.as_deref().map_or_else(String::new, |who| {
                self.words.fmt("mesh.path.advertiser", &[who])
            }));
        self.advertiser.set_visible(who.is_some());
        self.show_notes();
    }

    /// What the peer sees when 「双向」 is on (and for a target behind a bridge, what an external host sees), or that
    /// the engine cannot change a path that has it.
    fn show_notes(&self) {
        let state = self.state.borrow();
        let text = if !self.forms.can_bidirectional() {
            self.words.get("mesh.path.bidirectional_locked")
        } else if state.bidirectional {
            let bridge = !state.is_member
                && mesh::bidirectional::behind_bridge(&self.forms.raw, &state.target);
            mesh::bidirectional::explanation(&self.words, bridge)
        } else {
            String::new()
        };
        self.notes.set_label(&text);
        self.notes.set_visible(!text.is_empty());
    }

    fn update_preview(&self) {
        self.preview.set_label(&mesh_own::path_preview(
            &self.words,
            &self.draft(),
            &self.forms.path_members,
        ));
    }

    /// The rows of the waypoints (a member each, with its place in the order), and the line of the path.
    fn rebuild(self: &Rc<Self>) {
        while let Some(row) = self.waypoints.first_child() {
            self.waypoints.remove(&row);
        }
        let (via, target) = {
            let state = self.state.borrow();
            (state.via.clone(), state.target.clone())
        };
        let choices: Vec<&mesh_own::PathMember> = self
            .forms
            .path_members
            .iter()
            .filter(|member| member.id != target)
            .collect();
        let names: Vec<&str> = choices.iter().map(|member| member.name.as_str()).collect();
        for (at, id) in via.iter().enumerate() {
            let row = adw::ComboRow::new();
            let title = format!("{} {}", self.words.get("mesh.path.waypoints"), at + 1);
            row.set_title(&markup(&title));
            row.set_widget_name(&format!("mesh-path-waypoint-{at}"));
            row.add_css_class("mesh-combo");
            row.set_model(Some(&gtk::StringList::new(&names)));
            row.set_selected(
                choices
                    .iter()
                    .position(|member| &member.id == id)
                    .map_or(gtk::INVALID_LIST_POSITION, |place| place as u32),
            );
            let ids: Vec<String> = choices.iter().map(|member| member.id.clone()).collect();
            row.connect_selected_notify({
                let editor = Rc::downgrade(self);
                move |row| {
                    let Some(editor) = editor.upgrade() else {
                        return;
                    };
                    if let Some(chosen) = ids.get(row.selected() as usize) {
                        let changed = {
                            let mut state = editor.state.borrow_mut();
                            match state.via.get_mut(at) {
                                Some(slot) if slot != chosen => {
                                    *slot = chosen.clone();
                                    true
                                }
                                _ => false,
                            }
                        };
                        if changed {
                            editor.update_preview();
                        }
                    }
                }
            });
            row.add_suffix(&self.tool(
                "go-up-symbolic",
                &self.words.get("mesh.path.up"),
                &format!("mesh-path-up-{at}"),
                at > 0,
                move |editor| editor.state.borrow_mut().via.swap(at, at - 1),
            ));
            row.add_suffix(&self.tool(
                "go-down-symbolic",
                &self.words.get("mesh.path.down"),
                &format!("mesh-path-down-{at}"),
                at + 1 < via.len(),
                move |editor| editor.state.borrow_mut().via.swap(at, at + 1),
            ));
            row.add_suffix(&self.tool(
                "list-remove-symbolic",
                &self.words.get("mesh.path.waypoint_remove"),
                &format!("mesh-path-remove-{at}"),
                true,
                move |editor| {
                    editor.state.borrow_mut().via.remove(at);
                },
            ));
            self.waypoints.append(&row);
        }
        self.waypoints.set_visible(!via.is_empty());
        let free = choices.iter().any(|member| !via.contains(&member.id));
        self.add_waypoint
            .set_sensitive(via.len() < mesh_own::MAX_WAYPOINTS && free);
        self.update_preview();
    }

    /// One icon button of a waypoint's row: a name for a screen reader and a tip (A9).
    fn tool(
        self: &Rc<Self>,
        icon: &str,
        name: &str,
        widget: &str,
        enabled: bool,
        press: impl Fn(&Editor) + 'static,
    ) -> gtk::Button {
        let button = gtk::Button::from_icon_name(icon);
        button.set_widget_name(widget);
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        button.set_sensitive(enabled);
        button.set_tooltip_text(Some(name));
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        let editor = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(editor) = editor.upgrade() {
                press(editor.as_ref());
                // The rows are made again after the signal has been handled: this button goes away with them.
                let editor = Rc::downgrade(&editor);
                glib::idle_add_local_once(move || {
                    if let Some(editor) = editor.upgrade() {
                        editor.rebuild();
                    }
                });
            }
        });
        button
    }
}

/// 添加自定义路径 and 编辑路径: the kind of target, the target, the waypoints in order (up to six) and the path they
/// make, this device first. A path to a subnet says who advertises it. `editing` is the path that is changed, or
/// `None` for a new one.
pub fn path(
    language: Language,
    forms: &Forms,
    editing: Option<&PathSlot>,
    submit: Submit,
) -> adw::Dialog {
    let words = Words(language);
    let replaced = editing.map(|slot| slot.id.clone());
    let (member_row, member_check) = radio_row(
        &words.get("mesh.view.members"),
        "mesh-path-kind-member",
        None,
    );
    let (subnet_row, subnet_check) = radio_row(
        &words.get("mesh.view.subnets"),
        "mesh-path-kind-subnet",
        Some(&member_check),
    );
    let is_member = editing.is_none_or(|slot| slot.draft.is_member);
    if is_member {
        member_check.set_active(true);
    } else {
        subnet_check.set_active(true);
    }
    let target = adw::ComboRow::new();
    target.set_widget_name("mesh-path-target");
    target.add_css_class("mesh-combo");
    target.set_title(&markup(&words.get("mesh.column.target")));
    let advertiser = note("");
    advertiser.set_widget_name("mesh-path-advertiser");
    advertiser.set_visible(false);
    let waypoints = gtk::ListBox::new();
    waypoints.set_selection_mode(gtk::SelectionMode::None);
    waypoints.add_css_class("boxed-list");
    waypoints.set_widget_name("mesh-path-waypoints");
    let add_waypoint = gtk::Button::with_label(&words.get("mesh.path.waypoint_add"));
    add_waypoint.set_widget_name("mesh-path-add-waypoint");
    add_waypoint.set_halign(gtk::Align::Start);
    let preview = gtk::Label::new(None);
    preview.set_widget_name("mesh-path-preview");
    preview.set_xalign(0.0);
    preview.set_wrap(true);
    preview.set_selectable(true);
    // 「双向」 is offered when the engine takes it; a path that has it on an engine that does not keeps it, shown and fixed.
    let on = editing.is_some_and(|slot| slot.draft.bidirectional);
    let can_bidirectional = forms.can_bidirectional();
    let bidirectional = adw::SwitchRow::new();
    bidirectional.set_widget_name("mesh-path-bidirectional");
    bidirectional.add_css_class("mesh-switch-row");
    bidirectional.set_use_markup(false);
    bidirectional.set_title(&words.get("mesh.path.bidirectional"));
    bidirectional.set_active(on);
    bidirectional.set_sensitive(can_bidirectional);
    let notes = note("");
    notes.set_widget_name("mesh-path-bidirectional-note");
    notes.set_visible(false);

    let editor = Rc::new(Editor {
        words,
        forms: forms.clone(),
        state: RefCell::new(PathState {
            is_member,
            target: editing
                .map(|slot| slot.draft.target.clone())
                .unwrap_or_default(),
            via: editing
                .map(|slot| slot.draft.via.clone())
                .unwrap_or_default(),
            bidirectional: on,
        }),
        filling: Cell::new(false),
        target: target.clone(),
        advertiser: advertiser.clone(),
        waypoints: waypoints.clone(),
        add_waypoint: add_waypoint.clone(),
        preview: preview.clone(),
        bidirectional: bidirectional.clone(),
        notes: notes.clone(),
    });

    let kind = group(Some(&words.get("mesh.path.target_kind")));
    kind.add(&member_row);
    kind.add(&subnet_row);
    let choose = group(None);
    choose.add(&target);
    choose.add(&advertiser);
    let via = group(Some(&words.get("mesh.path.waypoints")));
    via.add(&waypoints);
    via.add(&add_waypoint);
    let options = group(None);
    options.add(&bidirectional);
    options.add(&notes);
    options.set_visible(can_bidirectional || on);
    let made = group(Some(&words.get("mesh.path.preview")));
    made.add(&preview);

    let initial = editor.key();
    let dirty: Rc<dyn Fn() -> bool> = {
        let editor = Rc::clone(&editor);
        Rc::new(move || editor.key() != initial)
    };
    let frame = Frame::new(
        language,
        "mesh-path",
        &words.get(if editing.is_some() {
            "mesh.path.edit"
        } else {
            "mesh.path.add"
        }),
        Some(&words.get("action.save")),
        &words.get("action.cancel"),
        760,
        Some(dirty),
    );
    frame.fill(&[&kind, &choose, &via, &options, &made]);

    editor.fill_targets();
    editor.rebuild();

    // The kind of target changed: another list to choose from.
    for (check, member) in [(&member_check, true), (&subnet_check, false)] {
        check.connect_toggled({
            let editor = Rc::downgrade(&editor);
            move |check| {
                let Some(editor) = editor.upgrade() else {
                    return;
                };
                if !check.is_active()
                    || editor.filling.get()
                    || editor.state.borrow().is_member == member
                {
                    return;
                }
                {
                    let mut state = editor.state.borrow_mut();
                    state.is_member = member;
                    state.target.clear();
                }
                editor.fill_targets();
                editor.rebuild();
            }
        });
    }
    bidirectional.connect_active_notify({
        let editor = Rc::downgrade(&editor);
        move |row| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            editor.state.borrow_mut().bidirectional = row.is_active();
            editor.show_notes();
        }
    });
    target.connect_selected_notify({
        let editor = Rc::downgrade(&editor);
        move |row| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            if editor.filling.get() {
                return;
            }
            let at = row.selected() as usize;
            let chosen = {
                let state = editor.state.borrow();
                if state.is_member {
                    editor
                        .forms
                        .path_members
                        .get(at)
                        .map(|member| member.id.clone())
                } else {
                    editor
                        .forms
                        .path_subnets
                        .get(at)
                        .map(|subnet| subnet.cidr.clone())
                }
            };
            if let Some(chosen) = chosen {
                {
                    let mut state = editor.state.borrow_mut();
                    // The target is not a waypoint of its own path.
                    state.via.retain(|id| *id != chosen);
                    state.target = chosen;
                }
                editor.show_advertiser();
                editor.rebuild();
            }
        }
    });
    add_waypoint.connect_clicked({
        let editor = Rc::downgrade(&editor);
        move |_| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            let free = {
                let state = editor.state.borrow();
                editor
                    .forms
                    .path_members
                    .iter()
                    .find(|member| member.id != state.target && !state.via.contains(&member.id))
                    .map(|member| member.id.clone())
            };
            if let Some(free) = free {
                if editor.state.borrow().via.len() < mesh_own::MAX_WAYPOINTS {
                    editor.state.borrow_mut().via.push(free);
                    editor.rebuild();
                }
            }
        }
    });
    if let Some(button) = &frame.primary {
        button.connect_clicked({
            let frame = frame.clone();
            let editor = Rc::clone(&editor);
            move |_| {
                let draft = editor.draft();
                if let Some(problem) = mesh_own::path_problem(&draft) {
                    frame.say(Some(mesh_own::path_problem_text(&words, problem).as_str()));
                    return;
                }
                frame.send(
                    words,
                    &submit,
                    Change::Paths {
                        remove: replaced.clone(),
                        add: Some(draft),
                    },
                );
            }
        });
    }
    frame.dialog
}
