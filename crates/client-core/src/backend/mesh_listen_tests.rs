use super::default_listen;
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
