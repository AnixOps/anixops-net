//! 添加网络 and 编辑网络: one form, the same controls for both (the rules of what is valid are the shared layer's, by
//! [`crate::mesh_own::NetworkForm`]).

use super::*;
use crate::mesh_own::{self, NetworkForm};

/// 添加网络 (`prefill` is `None`) and 编辑网络 (the saved values, and whether the listening port is shown): name, secret,
/// peers, virtual address, range of an automatic address, listening port and encryption, the same controls for both;
/// the add form also has the switch 「内网域名」, on at first. The region is the network's to assign. `taken` are the names a
/// new network cannot have: the saved ones; an edit keeps the name it opened with.
pub fn network(
    language: Language,
    taken: Vec<String>,
    prefill: Option<(NetworkForm, bool)>,
    auto_address: bool,
    submit: Submit,
) -> adw::Dialog {
    let words = Words(language);
    let editing = prefill.is_some();
    // An edit takes the answer of its own form; the add form takes the one asked when it was opened.
    let auto_address = prefill
        .as_ref()
        .map_or(auto_address, |(saved, _)| saved.auto_address);

    let name = adw::EntryRow::new();
    name.set_widget_name("mesh-add-name");
    name.set_title(&markup(&words.get("mesh.add.name")));
    let secret = adw::PasswordEntryRow::new();
    secret.set_widget_name("mesh-add-secret");
    secret.set_title(&markup(&words.get("mesh.add.secret")));
    let identity = group(None);
    identity.add(&name);
    identity.add(&secret);

    let peers_group = group(Some(&words.get("mesh.add.peers")));
    peers_group.set_description(Some(&markup(&words.get("mesh.add.peers_hint"))));
    let (scroller, peers) = text_box("mesh-add-peers", &words.get("mesh.add.peers"), None);
    peers_group.add(&scroller);

    let address = adw::EntryRow::new();
    address.set_widget_name("mesh-add-address");
    address.set_title(&markup(&words.get("mesh.address")));
    // The note is a row of the same card, under the field: outside the card it read as a field of its own.
    let address_group = group(None);
    address_group.add(&address);
    let hint = adw::ActionRow::new();
    hint.set_widget_name("mesh-add-address-hint");
    let hint_id = client_view::mesh_address::address_hint(auto_address);
    hint.set_title(&markup(&words.get(hint_id)));
    hint.set_activatable(false);
    hint.set_selectable(false);
    hint.add_css_class("mesh-quiet");
    address_group.add(&hint);
    // A blank address is the automatic one, and the range is for it alone (`view.address_plan`): it has a note of its own.
    let range = adw::EntryRow::new();
    range.set_widget_name("mesh-add-range");
    range.set_title(&markup(&words.get("mesh.add.range")));
    range
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(
            words.get("mesh.add.range").as_str(),
        )]);
    address_group.add(&range);
    let range_hint = adw::ActionRow::new();
    range_hint.set_widget_name("mesh-add-range-hint");
    range_hint.set_title(&markup(&words.get("mesh.add.range_hint")));
    range_hint.set_activatable(false);
    range_hint.set_selectable(false);
    range_hint.add_css_class("mesh-quiet");
    address_group.add(&range_hint);
    // The range belongs to an automatic address: with none to give, there is nothing to say about it.
    range.set_visible(auto_address);
    range_hint.set_visible(auto_address);
    // The listening port (Linux only) is one more row of the same card, so the form keeps fitting the dialog: empty
    // keeps the core's default, which its title says.
    let listen = adw::EntryRow::new();
    listen.set_widget_name("mesh-add-listen");
    let port_label = words.get(if editing {
        "mesh.edit.listen"
    } else {
        "mesh.add.listen"
    });
    listen.set_title(&markup(&port_label));
    listen
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(port_label.as_str())]);
    listen.set_input_purpose(gtk::InputPurpose::Digits);
    address_group.add(&listen);

    // Internal domain names resolve by default for a network of one's own (1.4.0). Only the add form has the switch: a
    // saved network's is in its settings.
    let names = group(None);
    let dns = adw::SwitchRow::new();
    dns.set_widget_name("mesh-add-dns");
    dns.set_title(&markup(&words.get("mesh.add.dns")));
    dns.set_active(true);
    names.add(&dns);

    // Forward secrecy or the standard mode: two ways, one chosen by the user. Neither radio is active at first.
    let security = group(Some(&words.get("mesh.security")));
    let (secure_row, secure) = radio_row(
        &words.get("mesh.security.forward_secrecy"),
        "mesh-add-security-forward-secrecy",
        None,
    );
    let (standard_row, standard) = radio_row(
        &words.get("mesh.add.standard"),
        "mesh-add-security-standard",
        Some(&secure),
    );
    security.add(&secure_row);
    security.add(&standard_row);
    standard.connect_toggled({
        let security = security.clone();
        move |standard| {
            let note = standard
                .is_active()
                .then(|| markup(&words.get("mesh.add.standard_note")));
            security.set_description(note.as_deref());
        }
    });

    if let Some((saved, show_listen)) = prefill {
        identity.set_description(Some(&markup(&words.get("mesh.edit.keep_secret"))));
        address_group.set_description(Some(&markup(&words.get("mesh.edit.reconnect"))));
        name.set_text(&saved.name);
        name.set_editable(false);
        peers.buffer().set_text(&saved.peers);
        address.set_text(&saved.address);
        range.set_text(&saved.range);
        listen.set_text(&saved.listen);
        listen.set_visible(show_listen);
        standard.set_active(saved.standard == Some(true));
        secure.set_active(saved.standard == Some(false));
        crate::optical::centre_preference_rows(&[&identity, &address_group, &security]);
    }
    let form = {
        let (name, secret, address, range, dns, listen, peers, secure, standard) = (
            name.clone(),
            secret.clone(),
            address.clone(),
            range.clone(),
            dns.clone(),
            listen.clone(),
            peers.clone(),
            secure.clone(),
            standard.clone(),
        );
        move || NetworkForm {
            auto_address,
            name: name.text().to_string(),
            secret: secret.text().to_string(),
            peers: typed(&peers),
            address: address.text().to_string(),
            range: range.text().to_string(),
            dns: dns.is_active(),
            listen: listen.text().to_string(),
            standard: if standard.is_active() {
                Some(true)
            } else if secure.is_active() {
                Some(false)
            } else {
                None
            },
        }
    };
    let initial = form();
    let dirty: Rc<dyn Fn() -> bool> = {
        let form = form.clone();
        let initial = initial.clone();
        Rc::new(move || {
            let current = form();
            if editing {
                current.review(Some(&initial))["changed"] == true
            } else {
                current != initial
            }
        })
    };
    let (id, title, action, height) = if editing {
        (
            "mesh-edit",
            words.fmt("mesh.edit.title", &[&initial.name]),
            "action.save",
            820,
        )
    } else {
        ("mesh-add", words.get("mesh.network.add"), "mesh.join", -1)
    };
    let frame = Frame::new(
        language,
        id,
        &title,
        Some(&words.get(action)),
        &words.get("action.cancel"),
        // As high as its groups, like the settings: a guessed height left the second encryption choice under the
        // footer once the listening port row was added. The edit form scrolls, so it has a height of its own.
        height,
        Some(dirty.clone()),
    );
    if editing {
        frame.fill(&[&identity, &peers_group, &address_group, &security]);
    } else {
        frame.fill(&[&identity, &peers_group, &address_group, &names, &security]);
    }
    // The form joins only when the kernel takes it: the button stays off until every field is valid. The address and the
    // range are the fields that can be the last one wrong, so their problems are said at once, and so is the encryption
    // mode left unchosen; the others are said on pressing the button. An edit is saved only when it changes something.
    if let Some(button) = &frame.primary {
        let refresh: Rc<dyn Fn()> = Rc::new({
            let (button, form, frame) = (button.clone(), form.clone(), frame.clone());
            let initial = initial.clone();
            move || {
                if frame.saving.get() {
                    return;
                }
                let current = form();
                let review = current.review(editing.then_some(&initial));
                let problem = current.problem_with_review(editing, &review);
                button.set_sensitive(
                    problem.is_none() && review["changed"] == true && !frame.spinner.is_visible(),
                );
                match problem {
                    Some(problem) if editing => {
                        frame.say(Some(&NetworkForm::problem_text(&words, &problem)))
                    }
                    Some(
                        problem @ (mesh_own::FormProblem::Address
                        | mesh_own::FormProblem::AddressMissing
                        | mesh_own::FormProblem::Range
                        | mesh_own::FormProblem::RangeWithAddress
                        | mesh_own::FormProblem::AutoNeedsStandard
                        | mesh_own::FormProblem::EncryptionMissing),
                    ) => frame.say(Some(NetworkForm::problem_text(&words, &problem).as_str())),
                    _ => frame.say(None),
                }
            }
        });
        for entry in [
            name.upcast_ref::<gtk::Editable>(),
            secret.upcast_ref::<gtk::Editable>(),
            address.upcast_ref::<gtk::Editable>(),
            range.upcast_ref::<gtk::Editable>(),
            listen.upcast_ref::<gtk::Editable>(),
        ] {
            let refresh = refresh.clone();
            entry.connect_changed(move |_| refresh());
        }
        let again = refresh.clone();
        peers.buffer().connect_changed(move |_| again());
        for radio in [&secure, &standard] {
            let again = refresh.clone();
            radio.connect_toggled(move |_| again());
        }
        let again = refresh.clone();
        dns.connect_active_notify(move |_| again());
        refresh();
    }
    if let Some(button) = &frame.primary {
        button.connect_clicked({
            let frame = frame.clone();
            move |_| {
                if frame.saving.get() {
                    return;
                }
                let form = form();
                if let Some(problem) = form.problem_for(editing) {
                    frame.say(Some(NetworkForm::problem_text(&words, &problem).as_str()));
                    return;
                }
                if editing {
                    if !dirty() {
                        return;
                    }
                    return frame.send(
                        words,
                        &submit,
                        Change::Edit {
                            current: form,
                            initial: Box::new(initial.clone()),
                        },
                    );
                }
                if taken.iter().any(|known| known == form.trimmed_name()) {
                    frame.say(Some(words.get("mesh.add.taken").as_str()));
                    return;
                }
                match form.config() {
                    Some(config) => frame.send(words, &submit, Change::Save(config)),
                    None => frame.say(Some(words.get("mesh.add.failed").as_str())),
                }
            }
        });
    }
    frame.dialog
}
