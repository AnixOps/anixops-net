use super::tests::backend;
use super::*;

#[test]
fn the_winhttp_check_is_off_until_the_service_turns_it_on() {
    let (mut backend, dir) = backend("winhttp-off");
    assert_eq!(backend.winhttp_request(), None);
    let result = backend.restore_network_settings(None).unwrap();
    assert_eq!(result.code, Some("proxy.not_managed"));
    backend.watch_winhttp(Some(dir.join("old")), Some(dir.join("new")));
    let (legacy, data, engine_running) = backend.winhttp_request().unwrap();
    assert_eq!(legacy, Some(dir.join("old")));
    assert_eq!(data, Some(dir.join("new")));
    assert!(!engine_running);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_restored_winhttp_proxy_is_told_once_a_window_is_there() {
    use winhttp_leftover::Outcome;

    let (mut backend, dir) = backend("winhttp-notice");
    let restored = Outcome::Restored {
        from: "127.0.0.1:7890".to_string(),
    };
    // At the service's start no window is connected: the notice waits for the first one.
    backend
        .winhttp_settled(Ok(Some(restored.clone())), true)
        .unwrap();
    assert!(backend.take_notices().is_empty());
    backend.session_arrived();
    let notices = backend.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].body.contains("127.0.0.1:7890"));
    // The notice says what was done and nothing it did not check.
    assert!(!notices[0].body.contains("games"));
    assert!(backend.take_notices().is_empty());

    // With a window there, it is told at once; "restore network settings" answers for itself and tells nothing.
    backend
        .winhttp_settled(Ok(Some(restored.clone())), true)
        .unwrap();
    assert_eq!(backend.take_notices().len(), 1);
    backend.winhttp_settled(Ok(Some(restored)), false).unwrap();
    backend.winhttp_settled(Ok(None), true).unwrap();
    assert!(backend.winhttp_settled(Err("x".to_string()), true).is_err());
    assert!(backend.take_notices().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn restoring_network_settings_answers_for_the_winhttp_look_it_was_given() {
    // `None` is what every platform but the Windows service passes: no WinHTTP look.
    let (mut backend, dir) = backend("winhttp-look");
    let result = backend.restore_network_settings(Some(Ok(None))).unwrap();
    assert_eq!(result.code, Some("proxy.not_managed"));
    // A look that could not be made is an error when there is nothing else to restore.
    let failed = Some(Err("the WinHTTP proxy could not be read: x".to_string()));
    assert!(backend.restore_network_settings(failed).is_err());
    let _ = std::fs::remove_dir_all(dir);
}
