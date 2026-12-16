use super::tests::backend;
use super::*;

#[test]
fn the_winhttp_check_is_off_until_the_service_turns_it_on() {
    let (mut backend, dir) = backend("winhttp-off");
    assert_eq!(backend.winhttp_request(), None);
    let result = backend.restore_network_settings().unwrap();
    assert_eq!(result.code, Some("proxy.not_managed"));
    backend.watch_winhttp(Some(dir.join("old")));
    let (legacy, engine_running) = backend.winhttp_request().unwrap();
    assert_eq!(legacy, Some(dir.join("old")));
    assert!(!engine_running);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_reset_winhttp_proxy_is_told_once_a_window_is_there() {
    use winhttp_leftover::Outcome;

    let (mut backend, dir) = backend("winhttp-notice");
    let reset = Outcome::Reset {
        from: "127.0.0.1:7890".to_string(),
    };
    // At the service's start no window is connected: the notice waits for the first one.
    backend
        .winhttp_settled(Ok(Some(reset.clone())), true)
        .unwrap();
    assert!(backend.take_notices().is_empty());
    backend.session_arrived();
    let notices = backend.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].body.contains("127.0.0.1:7890"));
    assert!(backend.take_notices().is_empty());

    // With a window there, it is told at once; "restore network settings" answers for itself and tells nothing.
    backend
        .winhttp_settled(Ok(Some(reset.clone())), true)
        .unwrap();
    assert_eq!(backend.take_notices().len(), 1);
    backend.winhttp_settled(Ok(Some(reset)), false).unwrap();
    backend.winhttp_settled(Ok(None), true).unwrap();
    assert!(backend.winhttp_settled(Err("x".to_string()), true).is_err());
    assert!(backend.take_notices().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
