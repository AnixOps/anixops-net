//! What the page does with its forms: settings, region, networks, paths.

use super::*;

impl Inner {
    /// What the forms work from, as of the last drawing.
    pub(super) fn forms(&self) -> Option<Forms> {
        self.state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.forms.clone())
    }

    /// Says why a change was refused, under the header, or says nothing.
    pub(super) fn say(&self, text: Option<&str>) {
        self.change_error.set_label(text.unwrap_or_default());
        self.change_error.set_visible(text.is_some());
    }

    /// Says the refusal with this code.
    pub(super) fn say_refusal(&self, code: &str) {
        let words = Words(self.language);
        self.say(Some(mesh::failure(&words, Some(code)).as_str()));
    }

    /// What the forms call to send a change.
    pub(super) fn submit(self: &Rc<Self>) -> Submit {
        let page = Rc::downgrade(self);
        Rc::new(move |change: Change, done: Done| match page.upgrade() {
            Some(page) => page.send_change(change, done),
            None => done(None),
        })
    }

    /// Works out the command of a change and sends it; `done` is told the code of why it was refused, or nothing.
    fn send_change(&self, change: Change, done: Done) {
        let forms = self.forms().unwrap_or_default();
        match change.request(&forms) {
            Ok(request) => (self.send)(request, Box::new(move |outcome| done(outcome.code))),
            Err(code) => done(Some(code.to_owned())),
        }
    }

    /// Shows a form over the page, one at a time.
    pub(super) fn present(self: &Rc<Self>, dialog: &impl IsA<adw::Dialog>) {
        if self.dialog_open.replace(true) {
            return;
        }
        let page = Rc::downgrade(self);
        dialog.connect_closed(move |_| {
            if let Some(page) = page.upgrade() {
                page.dialog_open.set(false);
            }
        });
        let resting = self.dialog_resting.replace(false);
        if resting {
            mesh_dialogs::rest_focus(dialog.upcast_ref());
        }
        dialog.present(Some(&self.root));
        if resting {
            mesh_dialogs::rest_focus(dialog.upcast_ref());
        }
    }

    pub(super) fn open_settings(self: &Rc<Self>) {
        let Some(settings) = self.forms().and_then(|forms| forms.settings) else {
            return;
        };
        self.say(None);
        let dialog = mesh_dialogs::settings(self.language, &settings, self.submit());
        self.present(&dialog);
    }

    fn open_region(self: &Rc<Self>) {
        let Some(forms) = self.forms() else {
            return;
        };
        if forms.targets.is_empty() {
            return;
        }
        let preselected = self
            .state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.own.as_ref())
            .and_then(|own| own.region.as_ref())
            .and_then(|region| region.preselected.clone());
        self.say(None);
        let dialog = mesh_dialogs::region(
            self.language,
            &forms.targets,
            preselected.as_deref(),
            self.submit(),
        );
        self.present(&dialog);
    }

    fn open_path(self: &Rc<Self>, id: Option<&str>) {
        let Some(forms) = self.forms().filter(Forms::custom_paths_supported) else {
            return;
        };
        let slot = id.and_then(|id| forms.paths.iter().find(|slot| slot.id == id).cloned());
        if id.is_some() && slot.is_none() {
            return;
        }
        self.say(None);
        let dialog = mesh_dialogs::path(self.language, &forms, slot.as_ref(), self.submit());
        self.present(&dialog);
    }

    /// The setting 「作为双向途经点」 as it is drawn now.
    fn waypoint(&self) -> Option<WaypointShown> {
        self.state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.own.as_ref())
            .and_then(|own| own.waypoint.clone())
    }

    /// The form that grants a verified member one range through this device.
    fn open_grant(self: &Rc<Self>) {
        let Some(waypoint) = self.waypoint().filter(|waypoint| waypoint.can_edit) else {
            return;
        };
        self.say(None);
        let dialog = mesh_dialogs::grant(self.language, &waypoint, self.submit());
        self.present(&dialog);
    }

    pub(super) fn open_remove(self: &Rc<Self>) {
        let Some(name) = self.forms().map(|forms| forms.network_name) else {
            return;
        };
        self.say(None);
        let page = Rc::downgrade(self);
        let removed_name = name.clone();
        let removed: Rc<dyn Fn(Option<String>)> = Rc::new(move |code| {
            let Some(page) = page.upgrade() else {
                return;
            };
            match code {
                None => {
                    let words = Words(page.language);
                    let text = words.fmt("mesh.network.removed", &[removed_name.as_str()]);
                    page.show_banner(&text, None);
                }
                // The question has closed by now, so the refusal is said on the page.
                Some(code) => page.say_refusal(&code),
            }
        });
        let alert = mesh_dialogs::remove(self.language, &name, self.submit(), removed);
        self.present(&alert);
    }

    /// Takes a custom path out at once; the banner that says so has the button that puts it back.
    fn remove_path(self: &Rc<Self>, id: &str) {
        let Some(forms) = self.forms() else {
            return;
        };
        let Some(slot) = forms.paths.iter().find(|slot| slot.id == id).cloned() else {
            return;
        };
        let target = self
            .state
            .borrow()
            .shown
            .as_ref()
            .and_then(|shown| shown.paths.as_ref())
            .and_then(|paths| paths.custom.iter().find(|path| path.id == id))
            .map(|path| path.target.clone())
            .unwrap_or_else(|| slot.draft.target.clone());
        self.say(None);
        let page = Rc::downgrade(self);
        self.send_change(
            Change::Paths {
                remove: Some(id.to_owned()),
                add: None,
            },
            Box::new(move |code| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                if let Some(code) = code {
                    page.say_refusal(&code);
                    return;
                }
                let words = Words(page.language);
                let undo: Rc<dyn Fn()> = {
                    let page = Rc::downgrade(&page);
                    let draft = slot.draft.clone();
                    Rc::new(move || {
                        if let Some(page) = page.upgrade() {
                            page.restore_path(draft.clone());
                        }
                    })
                };
                page.show_banner(
                    &words.fmt("mesh.path.removed", &[target.as_str()]),
                    Some((words.get("mesh.path.undo"), undo)),
                );
            }),
        );
    }

    /// Puts back the path that was taken out.
    fn restore_path(self: &Rc<Self>, draft: PathDraft) {
        self.hide_banner();
        self.say(None);
        let page = Rc::downgrade(self);
        self.send_change(
            Change::Paths {
                remove: None,
                add: Some(draft),
            },
            Box::new(move |code| {
                if let (Some(code), Some(page)) = (code, page.upgrade()) {
                    page.say_refusal(&code);
                }
            }),
        );
    }

    /// Says what was done, for a few seconds, with the button that undoes it where there is one.
    fn show_banner(self: &Rc<Self>, text: &str, action: Option<(String, Rc<dyn Fn()>)>) {
        let generation = self.banner_generation.get().wrapping_add(1);
        self.banner_generation.set(generation);
        self.banner.set_title(text);
        match action {
            Some((label, press)) => {
                self.banner.set_button_label(Some(label.as_str()));
                *self.banner_action.borrow_mut() = Some(press);
            }
            None => {
                self.banner.set_button_label(None);
                *self.banner_action.borrow_mut() = None;
            }
        }
        self.banner.set_revealed(true);
        let page = Rc::downgrade(self);
        glib::timeout_add_local_once(BANNER_FOR, move || {
            if let Some(page) = page.upgrade() {
                if page.banner_generation.get() == generation {
                    page.banner.set_revealed(false);
                }
            }
        });
    }

    fn hide_banner(&self) {
        self.banner_generation
            .set(self.banner_generation.get().wrapping_add(1));
        self.banner.set_revealed(false);
    }

    /// While the segment of this device shows, the domain, the address and the region are its identity and its
    /// region, so the header does not say them twice.
    pub(super) fn sync_facts(&self) {
        let own = self.view.get() == "own";
        for fact in [&self.domain, &self.address, &self.region] {
            fact.row.set_visible(!own && !fact.value.label().is_empty());
        }
    }

    /// What the custom paths ask of the page.
    pub(super) fn editing(self: &Rc<Self>) -> mesh_paths_page::Editing {
        let page = Rc::downgrade(self);
        mesh_paths_page::Editing {
            all: self.custom_all.get(),
            toggle_all: {
                let page = page.clone();
                Rc::new(move || {
                    if let Some(page) = page.upgrade() {
                        page.toggle_custom_all();
                    }
                })
            },
            add: {
                let page = page.clone();
                Rc::new(move || {
                    if let Some(page) = page.upgrade() {
                        page.open_path(None);
                    }
                })
            },
            edit: {
                let page = page.clone();
                Rc::new(move |id: &str| {
                    if let Some(page) = page.upgrade() {
                        page.open_path(Some(id));
                    }
                })
            },
            remove: {
                let page = page.clone();
                Rc::new(move |id: &str| {
                    if let Some(page) = page.upgrade() {
                        page.remove_path(id);
                    }
                })
            },
        }
    }

    /// Shows all the custom paths, or folds them again. The segment is drawn again once the signal has been handled
    /// (the button goes away with it), and the focus goes back to the button.
    fn toggle_custom_all(self: &Rc<Self>) {
        self.custom_all.set(!self.custom_all.get());
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            page.draw_paths();
            if let Some(button) = find_named(&page.paths, "mesh-paths-custom-all") {
                let _ = button.grab_focus();
            }
        });
    }

    /// What the segment of this device asks of the page.
    pub(super) fn act(self: &Rc<Self>) -> Act {
        let page = Rc::downgrade(self);
        Rc::new(move |what, widget| {
            if let Some(page) = page.upgrade() {
                page.do_own(what, widget);
            }
        })
    }

    /// The name of the control of the segment that has the focus, when there is one.
    fn focused_own(&self) -> Option<String> {
        let root = self.own.root()?;
        let focus = gtk::prelude::RootExt::focus(&root)?;
        let name = focus.widget_name().to_string();
        (focus.is_ancestor(&self.own) && name.starts_with("mesh-")).then_some(name)
    }

    /// Draws the segment of this device again when what it says has changed. The control that had the focus has it
    /// again.
    pub(super) fn draw_own(self: &Rc<Self>) {
        let own = match self.state.borrow().shown.as_ref() {
            Some(shown) => shown.own.clone(),
            None => return,
        };
        if self.own_drawn.borrow().as_ref() == Some(&own) {
            return;
        }
        let focused = self
            .own_focus
            .borrow_mut()
            .take()
            .or_else(|| self.focused_own());
        clear(&self.own);
        let words = Words(self.language);
        match &own {
            Some(own) => self.own.append(&mesh_own_page::build(
                &words,
                own,
                &self.act(),
                self.grants_all.get(),
            )),
            None => {
                let none = quiet(words.get("mesh.own.none").as_str());
                none.set_widget_name("mesh-own-none");
                none.set_wrap(true);
                none.set_ellipsize(gtk::pango::EllipsizeMode::None);
                none.set_margin_top(24);
                none.set_margin_bottom(24);
                self.own.append(&none);
            }
        }
        *self.own_drawn.borrow_mut() = Some(own);
        if let Some(name) = focused {
            let page = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(page) = page.upgrade() {
                    if let Some(widget) = find_named(&page.own, &name) {
                        let _ = widget.grab_focus();
                    }
                }
            });
        }
    }

    /// A control of the segment of this device asked for something. A form is opened; anything else is sent, and the
    /// control waits for the answer. A refusal puts the segment back as the core says it is (a switch goes back).
    fn do_own(self: &Rc<Self>, what: Do, widget: gtk::Widget) {
        // A grant that is taken back is not asked about: it is done, and said with the way back (T0), as a path is.
        let mut taken: Option<(usize, GrantShown)> = None;
        let change = match what {
            Do::RequestRegion => {
                self.open_region();
                return;
            }
            Do::WithdrawRegion => Change::WithdrawRegion,
            Do::Relay(on) => Change::Relay(on),
            Do::HostMode(on) => Change::HostMode(on),
            Do::Advertise(cidr) => Change::Advertise(cidr),
            Do::Withdraw(cidr) => Change::Withdraw(cidr),
            Do::Waypoint(on) => {
                let Some(waypoint) = self.waypoint() else {
                    return;
                };
                Change::Waypoint(waypoint_setting(on, &waypoint.grants))
            }
            Do::GrantRemove(place) => {
                let Some(waypoint) = self.waypoint() else {
                    return;
                };
                let mut grants = waypoint.grants.clone();
                if place >= grants.len() {
                    return;
                }
                taken = Some((place, grants.remove(place)));
                Change::Waypoint(waypoint_setting(waypoint.enabled, &grants))
            }
            Do::ToggleGrants => {
                self.toggle_grants();
                return;
            }
            Do::GrantAdd => {
                self.open_grant();
                return;
            }
        };
        let role = match &change {
            Change::Relay(on) => Some((true, *on)),
            Change::HostMode(on) => Some((false, *on)),
            _ => None,
        };
        self.say(None);
        let name = widget.widget_name().to_string();
        if name.starts_with("mesh-") {
            *self.own_focus.borrow_mut() = Some(name);
        }
        widget.set_sensitive(false);
        let page = Rc::downgrade(self);
        self.send_change(
            change,
            Box::new(move |code| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                widget.set_sensitive(true);
                match code {
                    None => {
                        if let Some((relay, on)) = role {
                            page.keep_role(relay, on);
                        }
                        if let Some((place, grant)) = taken {
                            page.say_grant_removed(place, grant);
                        }
                        page.own_focus.borrow_mut().take();
                        if widget.is_mapped() {
                            let _ = widget.grab_focus();
                        }
                    }
                    Some(code) => {
                        page.say_refusal(&code);
                        let again = Rc::clone(&page);
                        mesh_own_page::later(move || {
                            *again.own_drawn.borrow_mut() = None;
                            again.draw_own();
                        });
                    }
                }
            }),
        );
    }

    /// Shows all the grants, or folds them again. The segment is drawn again, and the focus goes back to the button.
    fn toggle_grants(self: &Rc<Self>) {
        self.grants_all.set(!self.grants_all.get());
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            *page.own_drawn.borrow_mut() = None;
            page.draw_own();
            if let Some(button) = find_named(&page.own, "mesh-own-waypoint-grants-all") {
                let _ = button.grab_focus();
            }
        });
    }

    /// Says which grant was taken back, with the button that puts it back.
    fn say_grant_removed(self: &Rc<Self>, place: usize, grant: GrantShown) {
        let words = Words(self.language);
        let text = words.fmt(
            "mesh.waypoint.grant_removed",
            &[grant.name.as_str(), grant.target.as_str()],
        );
        let undo: Rc<dyn Fn()> = {
            let page = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(page) = page.upgrade() {
                    page.restore_grant(place, grant.clone());
                }
            })
        };
        self.show_banner(&text, Some((words.get("mesh.path.undo"), undo)));
    }

    /// Puts back the grant that was taken out, at its place in the list as it is now.
    fn restore_grant(self: &Rc<Self>, place: usize, grant: GrantShown) {
        self.hide_banner();
        let Some(waypoint) = self.waypoint() else {
            return;
        };
        self.say(None);
        let grants = grants_with(&waypoint.grants, &grant, place);
        let page = Rc::downgrade(self);
        self.send_change(
            Change::Waypoint(waypoint_setting(waypoint.enabled, &grants)),
            Box::new(move |code| {
                if let (Some(code), Some(page)) = (code, page.upgrade()) {
                    page.say_refusal(&code);
                }
            }),
        );
    }

    /// A role the core took is what the segment now shows, so that the next round of answers does not draw it again.
    fn keep_role(&self, relay: bool, on: bool) {
        if let Some(Some(own)) = self.own_drawn.borrow_mut().as_mut() {
            if let Some(roles) = own.roles.as_mut() {
                if relay {
                    roles.relay = Some(on);
                } else {
                    roles.host_mode = Some(on);
                }
            }
        }
    }

    /// Scrolls the segment to the part a screenshot asked for (`--mesh-scroll`), once the page has it. The page is laid out
    /// a moment after it is drawn, so the scroll is set again for a short while.
    pub(super) fn scroll_pending(self: &Rc<Self>) {
        let Some(name) = self.scroll_wanted.borrow().clone() else {
            return;
        };
        if find_named(&self.own, &name).is_none() {
            return;
        }
        self.scroll_wanted.borrow_mut().take();
        self.scroll_to(name, 0);
    }

    fn scroll_to(self: &Rc<Self>, name: String, round: u32) {
        let page = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(100), move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            let adjustment = page.scroller.vadjustment();
            let top = find_named(&page.own, &name)
                .and_then(|part| part.compute_bounds(&page.scroller))
                .map(|bounds| f64::from(bounds.y()));
            let reach = (adjustment.upper() - adjustment.page_size()).max(0.0);
            if let Some(top) = top {
                adjustment.set_value((adjustment.value() + top - 8.0).clamp(0.0, reach));
            }
            if round < 8 {
                page.scroll_to(name, round + 1);
            }
        });
    }

    /// Opens the form `--mesh-dialog` asked for, once the page has what it needs.
    pub(super) fn open_requested(self: &Rc<Self>) {
        let Some(wanted) = self.dialog_wanted.get() else {
            return;
        };
        let Some(forms) = self.forms() else {
            return;
        };
        let ready = match wanted {
            "settings" => forms.settings.is_some(),
            "edit" => forms.can_edit(),
            "region" => !forms.targets.is_empty(),
            "path-edit" => !forms.paths.is_empty(),
            "grant" => self.waypoint().is_some_and(|waypoint| waypoint.can_edit),
            _ => true,
        };
        if !ready || self.dialog_open.get() {
            return;
        }
        self.dialog_wanted.set(None);
        self.dialog_resting.set(true);
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else {
                return;
            };
            match wanted {
                "settings" => page.open_settings(),
                "add" => page.open_add(),
                "edit" => page.open_edit(),
                "region" => page.open_region(),
                "grant" => page.open_grant(),
                "remove" => page.open_remove(),
                "managed" => page.open_managed(),
                _ => {
                    let first = page
                        .forms()
                        .and_then(|forms| forms.paths.first().map(|slot| slot.id.clone()));
                    page.open_path(first.as_deref());
                }
            }
        });
    }
}
