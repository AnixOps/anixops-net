//! The entry to 受管接入 on the mesh page: in the network's menu and beside 添加网络 where there is no network. It is
//! there only where the core answers for the managed device.

use std::time::{Duration, Instant};

use super::*;
use crate::mesh_dialogs::Ask;

/// Between two looks at whether the entry is there.
const EVERY: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Entry {
    pub(super) shown: Cell<bool>,
    asked: Cell<Option<Instant>>,
}

impl Inner {
    pub(super) fn connect_managed(self: &Rc<Self>) {
        let page = Rc::downgrade(self);
        self.managed_button.connect_clicked(move |_| {
            if let Some(page) = page.upgrade() {
                page.open_managed();
            }
        });
    }

    /// Looks again whether the entry is there. Nothing is asked for a demo, whose pictures do not depend on the
    /// service of the machine.
    pub(super) fn look_for_managed(self: &Rc<Self>, demo: bool) {
        let recent = self
            .managed
            .asked
            .get()
            .is_some_and(|at| at.elapsed() < EVERY);
        if demo || recent {
            return;
        }
        self.managed.asked.set(Some(Instant::now()));
        let page = Rc::downgrade(self);
        Ask::managed(Words(self.language), &self.send, move |shown| {
            let Some(page) = page.upgrade() else {
                return;
            };
            if page.managed.shown.replace(shown.is_some()) != shown.is_some() {
                let (editable, empty) = {
                    let state = page.state.borrow();
                    let shown = state.shown.as_ref();
                    (
                        shown.is_some_and(|page| page.forms.as_ref().is_some_and(Forms::can_edit)),
                        shown.is_some_and(|page| page.kind == PageKind::NoNetwork),
                    )
                };
                page.network_menu(editable);
                page.managed_button
                    .set_visible(page.managed.shown.get() && empty);
            }
        });
    }

    pub(super) fn open_managed(self: &Rc<Self>) {
        if self.dialog_open.get() {
            return;
        }
        self.say(None);
        let dialog = mesh_dialogs::managed(self.language, Rc::clone(&self.send));
        self.present(&dialog);
    }
}
