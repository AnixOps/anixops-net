//! The rows, the links to the daemon and the screenshot of the window.

use super::*;

/// Whether an error of the link is the core refusing the question (a core built without a mesh), and not the link
/// failing or the answer being slow.
pub(super) fn refused(problem: &str) -> bool {
    !["did not answer in time", "closed", "not connected"]
        .iter()
        .any(|transient| problem.contains(transient))
}

/// Asks the daemon about the mesh: its status (the demo snapshot replaces the answer to that one question, the
/// shared `view.mesh_*` questions are always the daemon's) and, for `whole`, what the page shows made of it.
pub(super) fn ask_mesh(
    link: &CoreLink,
    demo: bool,
    variant: Option<&'static str>,
    language: Language,
    query: &MeshQuery,
    whole: bool,
) -> MeshReply {
    let paired = if whole && !demo {
        match link.ask(
            mesh::Status::WITH_CAPABILITIES_COMMAND,
            json!({}),
            ASK_PATIENCE,
        ) {
            Ok(answer) => Some(answer),
            Err(problem)
                if problem.strip_prefix("unknown command ")
                    == Some(mesh::Status::WITH_CAPABILITIES_COMMAND) =>
            {
                None
            }
            Err(problem) if refused(&problem) => return MeshReply::Unavailable,
            Err(_) => return MeshReply::Failed,
        }
    } else {
        None
    };
    let (mut snapshot, capabilities) = if demo {
        (
            mesh::demo::status(language, variant),
            json!({ "capabilities": {
                "mesh": true,
                "mesh_features": [
                    "mesh_region_requests", "mesh_region_request_state", "mesh_path_bidirectional",
                ],
                "mesh_commands": [
                    "mesh_set_paths", "mesh_set_policy", "mesh_set_relay",
                    "mesh_set_host_mode", "mesh_advertise", "mesh_withdraw",
                    "mesh_set_bidirectional_waypoint",
                ],
            } }),
        )
    } else if let Some(paired) = paired {
        (paired["status"].clone(), paired["capabilities"].clone())
    } else {
        match link.ask(mesh::Status::COMMAND, mesh::Status::args(), ASK_PATIENCE) {
            Ok(answer) => (answer, Value::Null),
            // A core built without a mesh refuses the command; a slow or lost answer is asked for again.
            Err(problem) if refused(&problem) => return MeshReply::Unavailable,
            Err(_) => return MeshReply::Failed,
        }
    };
    // The shared layer's answer about bidirectional paths and the waypoint setting travels with the snapshot.
    mesh::bidirectional::attach(
        &mut snapshot,
        (!capabilities.is_null()).then_some(&capabilities),
    );
    let status = mesh::Status::read(&snapshot);
    if !status.available {
        return MeshReply::Unavailable;
    }
    if !whole {
        // The sidebar's dot follows the notices also while the page is not shown.
        let Ok(entry) = link.ask(
            mesh::Entry::COMMAND,
            mesh::Entry::args(&status.raw),
            ASK_PATIENCE,
        ) else {
            return MeshReply::Failed;
        };
        let attention = mesh::Entry::read(&entry).attention;
        return MeshReply::Status(Box::new(status), attention);
    }
    let ask = |command: &str, args: serde_json::Value| link.ask(command, args, ASK_PATIENCE);
    let (Ok(entry), Ok(notices)) = (
        ask(mesh::Entry::COMMAND, mesh::Entry::args(&status.raw)),
        ask(mesh::Notice::COMMAND, mesh::Entry::args(&status.raw)),
    ) else {
        return MeshReply::Failed;
    };
    // The members the core did not answer are an error with a retry (as the subnets and the paths are), not the list
    // that was shown before.
    // The named and the scanned devices stand in the list. A core that cannot answer (an older one), and the demo,
    // leave the list as it is.
    let scan = (!demo)
        .then(|| ask(mesh::Scan::COMMAND, json!({ "status": status.raw })).ok())
        .flatten()
        .map(|answer| mesh::Scan::read(&answer));
    let mut args = query.args(&status.raw);
    if let Some(scan) = &scan {
        scan.add_to(&mut args);
    }
    let members = ask(mesh::Members::COMMAND, args).ok().map(|answer| {
        let mut members = mesh::Members::read(&answer);
        members.scan = scan;
        members
    });
    let region = ask(
        MeshRegion::COMMAND,
        MeshRegion::args(&status.raw, &capabilities),
    )
    .ok()
    .map(|answer| {
        let mut region = MeshRegion::read(&answer);
        // An older daemon also supplies the region view and may infer actions from status alone.
        if capabilities.is_null() {
            region.can_request = false;
            region.can_withdraw = false;
        }
        region
    });
    // The segments of the subnets and the paths are asked for in the same round; a core that does not answer them
    // fails those segments (an error with a retry) rather than the whole page.
    let subnets = ask(
        mesh::Subnets::COMMAND,
        mesh::Subnets::args(&status.raw, &query.search),
    )
    .ok()
    .map(|answer| mesh::Subnets::read(&answer));
    let paths = ask(mesh::Paths::COMMAND, mesh::Entry::args(&status.raw))
        .ok()
        .map(|answer| mesh::Paths::read(&answer));
    let failed = mesh::Failed {
        members: members.is_none(),
        subnets: subnets.is_none(),
        paths: paths.is_none(),
    };
    MeshReply::Round(Box::new(MeshAnswers {
        entry: mesh::Entry::read(&entry),
        members: members.unwrap_or_else(|| mesh::Members::read(&json!({}))),
        notices: mesh::Notice::read(&notices),
        subnets,
        paths,
        region,
        failed,
        status,
    }))
}

/// Handles requests from the mesh page. Demo mode refuses changes and answers reads locally.
/// Otherwise the request runs on another thread, and the page receives the answer on this one.
/// When a change is answered, the window asks for the current network.
pub(super) fn mesh_sender(
    link: Arc<CoreLink>,
    state: &MeshState,
    sender: ComponentSender<Shell>,
) -> impl Fn(MeshRequest, Box<dyn FnOnce(Outcome)>) + 'static {
    let (demo, variant) = (state.demo, state.variant);
    move |request, answered| {
        if demo {
            let outcome = Outcome {
                code: request.changes.then(|| "demo_change".to_owned()),
                answer: if request.changes {
                    Value::Null
                } else {
                    mesh::demo::form_answer(request.command, variant)
                },
            };
            answered(outcome);
            return;
        }
        let changes = request.changes;
        if changes {
            sender.input(Show::MeshChanging);
        }
        let link = Arc::clone(&link);
        let task = gio::spawn_blocking(move || {
            match link.ask(request.command, request.args, PRESS_PATIENCE) {
                Ok(answer) => Outcome {
                    code: mesh::Status::refusal_code(&answer),
                    answer,
                },
                Err(_) => Outcome {
                    code: Some("other".to_owned()),
                    answer: Value::Null,
                },
            }
        });
        let sender = sender.clone();
        glib::spawn_future_local(async move {
            let outcome = task.await.unwrap_or_else(|_| Outcome {
                code: Some("other".to_owned()),
                answer: Value::Null,
            });
            let taken = outcome.code.is_none();
            answered(outcome);
            if changes {
                sender.input(Show::MeshChanged(taken));
            }
        });
    }
}

/// Starts looking for the daemon. The window answers what the daemon asks of this user's session (the
/// desktop's proxy settings); each change of the link comes back to the window as [`Show::Core`].
pub(super) fn link(socket: Option<String>, sender: &ComponentSender<Shell>) -> CoreLink {
    let desktop = Desktop::from_env();
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("anixops-net"));
    // The login entry is an autostart file of this user's session, which the window writes for the daemon.
    let session = LocalSession::new(
        desktop,
        client_session::autostart::autostart_dir(),
        executable,
    );
    // What the daemon tells the window without being asked: a notification, handed to the window's own thread.
    let notices = sender.input_sender().clone();
    let confirmations = sender.input_sender().clone();
    let end = WindowEnd::new(desktop, Box::new(session), move |name, payload| {
        if name == "notice" {
            let field = |key: &str| {
                payload
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let _ = notices.send(Show::Notice(field("title"), field("body")));
        }
    })
    // An AI tool's action waits for the user's answer here: asked on the window's own thread, which this thread
    // (the one that reads the daemon's channel) waits for, for a little longer than the dialog does.
    .with_confirm(move |action| {
        let (reply, answer) = std::sync::mpsc::channel();
        confirmations
            .send(Show::Confirm(action, reply))
            .map_err(|_| "the window is gone".to_owned())?;
        match answer.recv_timeout(Duration::from_secs(
            u64::from(crate::agent_confirm::PATIENCE_SECONDS) + 5,
        )) {
            Ok(answer) => answer,
            Err(_) => Ok(crate::agent_confirm::no_answer()),
        }
    });
    let mut options = LinkOptions::new(env!("CARGO_PKG_VERSION"));
    if let Some(socket) = socket {
        options.endpoint = socket;
    }
    let input = sender.input_sender().clone();
    CoreLink::start(options, Arc::new(end), move |state| {
        // The window is gone when this fails, and the link with it.
        let _ = input.send(Show::Core(state.clone()));
    })
}

/// One row of the sidebar: the section's icon and name.
/// The mesh row also returns its dot of attention, hidden until a notice stands.
pub(super) fn row(section: &Section, name: &str) -> (gtk::ListBoxRow, Option<gtk::Image>) {
    let icon = gtk::Image::from_icon_name(section.icon);
    // The 16 px symbolic icon of the macOS-like sidebar.
    icon.set_pixel_size(16);
    // The name beside it says what the row is; the icon adds nothing for a screen reader.
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&icon);
    // The name's glyphs are centred in the row, as the icon is.
    let centred = crate::optical::OpticalBox::new(&label, &label);
    // The mesh row's dot follows the name; every other row's name fills the row.
    centred.set_hexpand(section.id != sections::MESH);
    line.append(&centred);
    // The dot says that there is something to read on the page; the row's description says it in words, so that
    // it is not left to the colour.
    let dot = (section.id == sections::MESH).then(|| {
        let dot = gtk::Image::from_icon_name("media-record-symbolic");
        dot.set_pixel_size(8);
        dot.set_valign(gtk::Align::Center);
        dot.add_css_class("warning");
        dot.set_accessible_role(gtk::AccessibleRole::Presentation);
        dot.set_widget_name("nav-mesh-attention");
        dot.set_visible(false);
        line.append(&dot);
        dot
    });
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row.set_widget_name(&format!("nav-{}", section.id));
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    (row, dot)
}

/// Renames a row made by [`row`]: a section can be called differently in another mode.
pub(super) fn retitle(row: &gtk::ListBoxRow, name: &str) {
    let label = row
        .child()
        .and_then(|line| line.first_child())
        .and_then(|icon| icon.next_sibling())
        .and_then(|centred| centred.first_child())
        .and_downcast::<gtk::Label>();
    if let Some(label) = label.filter(|label| label.text() != name) {
        label.set_text(name);
        row.update_property(&[gtk::accessible::Property::Label(name)]);
    }
}

/// The list a section's row is in, and the row's place in that list.
pub(super) fn place(index: usize) -> (bool, i32) {
    let footer = sections::ALL[index].footer;
    let before = sections::ALL[..index]
        .iter()
        .filter(|section| sections::is_shown(section) && section.footer == footer)
        .count();
    (footer, before as i32)
}

/// The section behind a row of one of the two lists.
pub(super) fn section_at(footer: bool, row: i32) -> Option<usize> {
    sections::ALL
        .iter()
        .enumerate()
        .filter(|(_, section)| sections::is_shown(section) && section.footer == footer)
        .nth(usize::try_from(row).ok()?)
        .map(|(index, _)| index)
}

/// Draws the window into `file` and then destroys it. A window that has no size yet is waited for, up
/// to `deadline`, and then given `SETTLE` again so the page it shows has laid out before it is drawn.
///
/// `waiting` is set while the page the picture is of still waits for what it shows (the mesh page's answers from
/// the daemon): the picture waits for it too, up to `deadline`, and then gives the page `SETTLE` to lay out.
pub(super) fn shoot(
    window: adw::ApplicationWindow,
    file: PathBuf,
    meta: Meta,
    deadline: Instant,
    waiting: Arc<AtomicBool>,
) {
    if waiting.load(Ordering::SeqCst) && Instant::now() < deadline {
        glib::timeout_add_local_once(SIZE_POLL, move || {
            if waiting.load(Ordering::SeqCst) {
                shoot(window, file, meta, deadline, waiting);
            } else {
                glib::timeout_add_local_once(SETTLE, move || {
                    shoot(window, file, meta, deadline, waiting);
                });
            }
        });
        return;
    }
    if !has_size(&window) && Instant::now() < deadline {
        glib::timeout_add_local_once(SIZE_POLL, move || {
            if has_size(&window) {
                glib::timeout_add_local_once(SETTLE, move || {
                    shoot(window, file, meta, deadline, waiting);
                });
            } else {
                shoot(window, file, meta, deadline, waiting);
            }
        });
        return;
    }
    draw_after_paint(window, file, meta, deadline);
}

/// Says why there is no picture and makes the run fail.
fn shot_failed(file: &std::path::Path, problem: &str) {
    eprintln!(
        "anixops-net: no screenshot at {}: {problem}",
        file.display()
    );
    FAILED.store(true, Ordering::SeqCst);
}

/// Draws the picture from the window's frame clock, right after GTK has laid out and painted the window: a window
/// that is asked to paint again and is drawn into a file in the handler of that paint is always one that has its
/// allocation, which a picture taken at a timer's whim may not have. If no paint comes before `deadline` the
/// picture is not taken and the run fails with that reason.
fn draw_after_paint(window: adw::ApplicationWindow, file: PathBuf, meta: Meta, deadline: Instant) {
    let Some(clock) = window.frame_clock() else {
        shot_failed(&file, "the window has no frame clock");
        window.destroy();
        return;
    };
    let finished = std::rc::Rc::new(std::cell::Cell::new(false));
    let handler: std::rc::Rc<std::cell::RefCell<Option<glib::SignalHandlerId>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let id = clock.connect_after_paint({
        let (window, file) = (window.clone(), file.clone());
        let (finished, handler) = (finished.clone(), handler.clone());
        move |clock| {
            if finished.replace(true) {
                return;
            }
            if let Some(id) = handler.borrow_mut().take() {
                clock.disconnect(id);
            }
            if let Err(problem) = draw(&window, &file, meta) {
                shot_failed(&file, &problem);
            }
            // The picture is done and the application ends with it: a settings window that is destroyed under its
            // parent does not always end the run, so the run is ended here.
            if let Some(application) = gio::Application::default() {
                application.quit();
            }
            // Not `close`: with a dialog over the window, that closes the dialog and leaves the window
            // open.
            window.destroy();
        }
    });
    *handler.borrow_mut() = Some(id);
    // Nothing is waited for in a loop: one timer for the deadline, and the paint that is asked for now.
    let patience = deadline
        .saturating_duration_since(Instant::now())
        .max(PAINT_PATIENCE);
    glib::timeout_add_local_once(patience, {
        let (window, file) = (window.clone(), file.clone());
        move || {
            if finished.replace(true) {
                return;
            }
            if let Some(id) = handler.borrow_mut().take() {
                if let Some(clock) = window.frame_clock() {
                    clock.disconnect(id);
                }
            }
            shot_failed(&file, "the window was not painted before the deadline");
            window.destroy();
        }
    });
    window.queue_draw();
}

/// The window has a size and is on the screen: a window that is not mapped yet has nothing to draw, which a
/// picture taken then reports as 「the window drew nothing」.
fn has_size(window: &adw::ApplicationWindow) -> bool {
    window.width() > 0 && window.height() > 0 && window.is_mapped()
}

/// Draws the window as it is now into a PNG file, with the window's own renderer, and writes the layout of
/// its widgets next to it (`<name>.layout.json`).
fn draw(window: &adw::ApplicationWindow, file: &std::path::Path, meta: Meta) -> Result<(), String> {
    let (width, height) = (window.width(), window.height());
    if width <= 0 || height <= 0 {
        return Err("the window has no size yet".to_owned());
    }
    let snapshot = gtk::Snapshot::new();
    // One file pixel per device pixel: on a display scaled by two the picture has twice the pixels.
    let scale = window.scale_factor().max(1) as f32;
    snapshot.scale(scale, scale);
    // At the paintable's own size, which is the window with its decoration around the `width` x `height` of
    // its content: any other size scales the picture.
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let (full_width, full_height) =
        match (paintable.intrinsic_width(), paintable.intrinsic_height()) {
            (w, h) if w > 0 && h > 0 => (f64::from(w), f64::from(h)),
            _ => (f64::from(width), f64::from(height)),
        };
    paintable.snapshot(&snapshot, full_width, full_height);
    let node = snapshot.to_node().ok_or("the window drew nothing")?;
    let renderer = window.renderer().ok_or("the window has no renderer")?;
    let texture = renderer.render_texture(node, None);
    if let Some(folder) = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    texture
        .save_to_png(file)
        .map_err(|error| error.to_string())?;
    layout_dump::write(window, file, meta, (full_width, full_height))
}
