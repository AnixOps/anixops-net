//! 组网菜单和添加、编辑网络的入口。
use super::*;
use crate::mesh_own::{networks_request, saved_names, NetworkForm};

impl Inner {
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
        items.push(item(
            words.get("mesh.network.remove"),
            true,
            true,
            Inner::open_remove,
        ));
        fill_menu(&self.more, items);
    }

    /// The names of the networks that are saved are asked for first, so that the form can say a name is taken.
    pub(super) fn open_add(self: &Rc<Self>) {
        self.say(None);
        let page = Rc::downgrade(self);
        (self.send)(
            networks_request(),
            Box::new(move |outcome| {
                if let Some(page) = page.upgrade() {
                    let taken = saved_names(&outcome.answer);
                    let dialog = mesh_dialogs::network(page.language, taken, None, page.submit());
                    page.present(&dialog);
                }
            }),
        );
    }

    pub(super) fn open_edit(self: &Rc<Self>) {
        let Some(forms) = self.forms() else {
            return;
        };
        let Some(request) = forms.edit_form_request() else {
            return;
        };
        let target = forms.network_id;
        self.say(None);
        let page = Rc::downgrade(self);
        (self.send)(
            request,
            Box::new(move |outcome| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                if let Some(code) = outcome.code {
                    return page.say_refusal(&code);
                }
                if !page
                    .forms()
                    .is_some_and(|now| now.network_id == target && now.can_edit())
                {
                    return page.say_refusal("not_allowed");
                }
                let prefill = match NetworkForm::prefill(&outcome.answer, &target) {
                    Ok(prefill) => prefill,
                    Err(code) => return page.say_refusal(code),
                };
                let dialog =
                    mesh_dialogs::network(page.language, vec![], Some(prefill), page.submit());
                page.present(&dialog);
            }),
        );
    }
}
