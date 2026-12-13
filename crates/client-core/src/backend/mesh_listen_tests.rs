use super::listen::{default_listen, port_is_free, v6_bind_is_free};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct ListenCase {
    enabled: bool,
    taken: Vec<u16>,
    busy: Vec<u16>,
    input: Value,
    expected: Value,
}

#[test]
fn shared_listen_defaults() {
    let cases: Vec<ListenCase> =
        serde_json::from_str(include_str!("../../fixtures/mesh-listen.json")).unwrap();
    for (index, case) in cases.into_iter().enumerate() {
        let free = |port| !case.busy.contains(&port);
        let actual = default_listen(case.input, case.enabled, &case.taken, free);
        assert_eq!(actual, case.expected, "fixture {}", index + 1);
        let reapplied = default_listen(actual, case.enabled, &case.taken, free);
        assert_eq!(reapplied, case.expected, "reapplying fixture {}", index + 1);
    }
}

#[test]
fn a_port_held_on_ipv6_only_is_not_free() {
    // Ignored when this device has no IPv6.
    let Ok(held) = std::net::TcpListener::bind(("::1", 0)) else {
        return;
    };
    let port = held.local_addr().unwrap().port();
    let wildcard = std::net::TcpListener::bind(("::", port));
    if wildcard.is_ok() {
        // The loopback listener did not conflict with the wildcard, so the check cannot see it either.
        return;
    }
    assert!(!port_is_free(port));
}

#[test]
fn a_missing_ipv6_is_not_a_busy_port() {
    let unavailable = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    assert!(v6_bind_is_free::<()>(Err(unavailable)));
    let busy = std::io::Error::from(std::io::ErrorKind::AddrInUse);
    assert!(!v6_bind_is_free::<()>(Err(busy)));
    assert!(v6_bind_is_free(Ok(())));
}
