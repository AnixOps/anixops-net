use super::*;
use crate::mesh_own::NetworkForm;

#[test]
fn pending_edit_blocks_close_and_refusal_restores_the_dialog() {
    adw::init().unwrap();
    let words = Words(Language::English);
    let checked = Rc::new(Cell::new(false));
    let frame = Frame::new(
        words.0,
        "mesh-edit",
        &words.get("mesh.network.edit"),
        Some(&words.get("action.save")),
        &words.get("action.cancel"),
        820,
        Some(Rc::new({
            let checked = checked.clone();
            move || {
                checked.set(true);
                false
            }
        })),
    );
    let pending = Rc::new(RefCell::new(None));
    let submit: Submit = Rc::new({
        let pending = pending.clone();
        move |_, done| assert!(pending.borrow_mut().replace(done).is_none())
    });
    let answer = mesh::demo::answer("mesh_network_form");
    let (initial, _) = NetworkForm::prefill(&answer, "office").unwrap();
    let mut current = initial.clone();
    current.listen = "11011".into();
    let edit = Change::Edit {
        current,
        initial: Box::new(initial),
    };
    frame.send(words, &submit, edit.clone());
    frame.send(words, &submit, edit);
    assert!(!frame.close.is_sensitive());
    assert!(!frame.spinner.is_visible());
    frame.dialog.emit_by_name::<()>("close-attempt", &[]);
    assert!(!checked.get());
    let done = pending.borrow_mut().take().unwrap();
    done(Some("demo_change".into()));
    assert!(frame.close.is_sensitive());
    assert!(frame.page.is_sensitive());
    assert!(frame.errors.property::<bool>("visible"));
    assert_eq!(
        frame.error.label().as_str(),
        words.get("mesh.failure.demo_change")
    );
}
