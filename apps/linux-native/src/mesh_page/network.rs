//! 组网菜单和添加、编辑网络的入口。
use super::*;
use crate::mesh_own::{
    auto_address_of, auto_address_request, networks_request, saved_names, NetworkForm,
};

pub(super) struct NetworkMenu {
    pub(super) button: gtk::MenuButton,
    pub(super) progress: gtk::Label,
    loading: Cell<bool>,
}

impl NetworkMenu {
    pub(super) fn set_visible(&self, visible: bool) {
        self.button.set_visible(visible);
        if !visible {
            self.progress.set_visible(false);
        }
    }

    pub(super) fn new(words: Words) -> Self {
        let button = menu_button(&words.get("mesh.menu"), "mesh-more");
        let progress = gtk::Label::new(Some(&words.get("mesh.edit.loading")));
        progress.set_xalign(0.0);
        progress.set_wrap(true);
        progress.set_margin_start(ROW_MARGIN);
        progress.set_margin_end(ROW_MARGIN);
        progress.add_css_class("mesh-quiet");
        progress.set_visible(false);
        Self {
            button,
            progress,
            loading: Cell::new(false),
        }
    }
}

impl Inner {
    /// The menu of the network, and the button that adds one where there is none.
    pub(super) fn connect_network_menu(self: &Rc<Self>) {
        self.network_menu(false);
        self.add_button.connect_clicked({
            let page = Rc::downgrade(self);
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.open_add();
                }
            }
        });
    }

    pub(super) fn network_menu(self: &Rc<Self>, editable: bool) {
        let words = Words(self.language);
        let page = Rc::downgrade(self);
        let item = |label: String, destructive: bool, separated: bool, press: fn(&Rc<Inner>)| {
            let page = page.clone();
            MenuItem {
                label,
                destructive,
                separated,
                press: Rc::new(move || {
                    if let Some(page) = page.upgrade() {
                        press(&page);
                    }
                }),
            }
        };
        let mut items = vec![item(
            words.get("mesh.action.network_settings"),
            false,
            false,
            Inner::open_settings,
        )];
        if editable {
            items.push(item(
                words.get("mesh.network.edit"),
                false,
                false,
                Inner::open_edit,
            ));
        }
        items.push(item(
            words.get("mesh.network.add"),
            false,
            false,
            Inner::open_add,
        ));
        if self.managed.shown.get() {
            items.push(item(
                words.get("mesh.managed.title"),
                false,
                false,
                Inner::open_managed,
            ));
        }
        items.push(item(
            words.get("mesh.network.remove"),
            true,
            true,
            Inner::open_remove,
        ));
        fill_menu(&self.more.button, items);
    }

    /// The names of the networks that are saved are asked for first, so that the form can say a name is taken.
    pub(super) fn open_add(self: &Rc<Self>) {
        self.say(None);
        let page = Rc::downgrade(self);
        (self.send)(
            networks_request(),
            Box::new(move |outcome| {
                let Some(inner) = page.upgrade() else {
                    return;
                };
                let taken = saved_names(&outcome.answer);
                // Whether the kernel takes a blank address is asked before the form is drawn.
                let page = Rc::downgrade(&inner);
                (inner.send)(
                    auto_address_request(),
                    Box::new(move |answer| {
                        if let Some(page) = page.upgrade() {
                            let auto = auto_address_of(&answer.answer);
                            let dialog = mesh_dialogs::network(
                                page.language,
                                taken,
                                None,
                                auto,
                                page.submit(),
                            );
                            page.present(&dialog);
                        }
                    }),
                );
            }),
        );
    }

    pub(super) fn open_edit(self: &Rc<Self>) {
        if self.more.loading.get() || self.dialog_open.get() {
            return;
        }
        let Some(forms) = self.forms() else {
            return;
        };
        let Some(request) = forms.edit_form_request() else {
            return;
        };
        let target = forms.network_id;
        self.say(None);
        self.more.loading.set(true);
        self.more.button.set_sensitive(false);
        let spinner = gtk::Spinner::new();
        spinner.update_property(&[gtk::accessible::Property::Label(
            self.more.progress.label().as_str(),
        )]);
        let page = Rc::downgrade(self);
        let finish = mesh_dialogs::edit_progress(move |detailed| {
            if let Some(page) = page.upgrade() {
                if spinner.parent().is_none() {
                    spinner.start();
                    page.more.button.set_child(Some(&spinner));
                }
                page.more.progress.set_visible(detailed);
            }
        });
        let page = Rc::downgrade(self);
        (self.send)(
            request,
            Box::new(move |outcome| {
                finish(Box::new(move || {
                    if let Some(page) = page.upgrade() {
                        page.finish_edit_load(&target, outcome);
                    }
                }));
            }),
        );
    }

    fn finish_edit_load(self: &Rc<Self>, target: &str, outcome: Outcome) {
        self.more.loading.set(false);
        self.more.button.set_icon_name("view-more-symbolic");
        self.more.progress.set_visible(false);
        self.more.button.set_sensitive(true);
        let Some(forms) = self.forms().filter(|now| now.network_id == target) else {
            return self.say_refusal("edit_switched");
        };
        if let Some(code) = outcome.code {
            return self.say_refusal(match code.as_str() {
                "not_found" => "edit_switched",
                "edit_requires_update"
                | "edit_switched"
                | "edit_unencrypted"
                | "not_allowed"
                | "managed_owner_conflict" => &code,
                _ => "edit_load_failed",
            });
        }
        if !forms.can_edit() {
            return self.say_refusal("not_allowed");
        }
        let prefill = match NetworkForm::prefill(&outcome.answer, target) {
            Ok(prefill) => prefill,
            Err("edit_requires_update") => return self.say_refusal("edit_requires_update"),
            Err(_) => return self.say_refusal("edit_load_failed"),
        };
        let dialog =
            mesh_dialogs::network(self.language, vec![], Some(prefill), false, self.submit());
        self.present(&dialog);
    }
}
