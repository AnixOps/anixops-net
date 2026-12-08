//! The gateway group of the Network tab: the switch, the three rows that show while it is on, the reason it cannot be
//! used, and the firewall warning with the command to copy. What it says is [`crate::settings_gateway`]'s.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::settings_gateway::{shown, Gateway, Shown};
use crate::settings_window::{group, note, push, row, section, switch, value_row};
use crate::Language;

pub struct GatewayGroup {
    pub section: gtk::Box,
    pub switch: gtk::Switch,
    router: gtk::Label,
    dns: gtk::Label,
    forwarding: gtk::Label,
    rows: [gtk::ListBoxRow; 3],
    reason: gtk::Label,
    ended: gtk::Label,
    firewall: gtk::Label,
    command: gtk::Label,
    copy: gtk::Button,
    copied: Rc<Cell<bool>>,
    language: Language,
}

impl GatewayGroup {
    pub fn new(language: Language) -> Self {
        let t = |id: &str| client_strings::text(language, id);
        let heading = t("gateway.title");
        let toggle = switch(t("settings.gateway"), "gateway");
        let toggle_row = row(heading, t("settings.gateway"), &toggle, false);
        toggle_row.set_activatable(true);
        toggle_row.connect_activate({
            let toggle = toggle.clone();
            move |_| toggle.set_active(!toggle.is_active())
        });
        let (router_row, router) = value_row(heading, t("gateway.router"), true);
        let (dns_row, dns) = value_row(heading, t("gateway.dns"), true);
        let (forwarding_row, forwarding) = value_row(heading, t("gateway.forwarding"), true);
        let box_group = group(
            heading,
            &[&toggle_row, &router_row, &dns_row, &forwarding_row],
        );
        let words = note(t("gateway.note"));
        let reason = note("");
        reason.set_visible(false);
        let ended = note("");
        ended.set_visible(false);
        let firewall = note("");
        firewall.set_visible(false);
        let command = gtk::Label::new(None);
        command.set_xalign(0.0);
        command.set_wrap(true);
        command.set_selectable(true);
        command.add_css_class("monospace");
        command.set_visible(false);
        let copy = push(t("gateway.copy"), t("gateway.copy"), "gateway-copy");
        copy.set_halign(gtk::Align::Start);
        copy.set_visible(false);
        let copied = Rc::new(Cell::new(false));
        copy.connect_clicked({
            let command = command.clone();
            let copied = Rc::clone(&copied);
            let note_label = firewall.clone();
            move |button| {
                button.clipboard().set_text(&command.text());
                copied.set(true);
                note_label.set_label(client_strings::text(language, "gateway.copied"));
            }
        });
        let outer = section(&box_group, Some(&words));
        outer.append(&reason);
        outer.append(&ended);
        outer.append(&firewall);
        outer.append(&command);
        outer.append(&copy);
        for shown_row in [&router_row, &dns_row, &forwarding_row] {
            shown_row.set_visible(false);
        }
        Self {
            section: outer,
            switch: toggle,
            router,
            dns,
            forwarding,
            rows: [router_row, dns_row, forwarding_row],
            reason,
            ended,
            firewall,
            command,
            copy,
            copied,
            language,
        }
    }

    /// Puts what the core says on the controls. Only a change is written to the switch (a GtkSwitch::set_active with
    /// the value it has ends a running toggle animation and swallows the click).
    pub fn apply(&self, gateway: &Gateway) {
        let page: Shown = shown(self.language, gateway);
        if self.switch.is_active() != page.on {
            self.switch.set_active(page.on);
        }
        self.switch.set_sensitive(page.sensitive);
        for row in &self.rows {
            row.set_visible(page.details);
        }
        let set = |label: &gtk::Label, words: &str| {
            if label.text() != words {
                label.set_label(words);
            }
        };
        set(&self.router, &page.router);
        set(&self.dns, &page.dns);
        set(&self.forwarding, &page.forwarding);
        set(&self.reason, &page.reason);
        self.reason.set_visible(!page.reason.is_empty());
        set(&self.ended, &page.ended);
        self.ended.set_visible(!page.ended.is_empty());
        let warn = !page.hint.is_empty();
        if !warn {
            self.copied.set(false);
        }
        if !self.copied.get() {
            set(&self.firewall, &page.firewall);
        }
        self.firewall.set_visible(warn);
        set(&self.command, &page.hint);
        self.command.set_visible(warn);
        self.copy.set_visible(warn);
    }
}
