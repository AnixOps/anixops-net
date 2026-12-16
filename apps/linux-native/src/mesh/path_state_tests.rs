use super::*;

fn shown(language: Language, state: &str, reason: Option<&str>) -> CustomShown {
    let answer = json!({
        "policy": "latency",
        "links": null,
        "custom": [{
            "id": "p-1",
            "targetKind": "subnet",
            "target": "192.168.20.0/24",
            "targetLabel": "192.168.20.0/24",
            "via": ["sha-host"],
            "state": state,
            "reason": reason,
            "unreachable": "sha-host",
        }],
    });
    let mut paths = paths_shown(&Words(language), &Paths::read(&answer));
    paths.custom.remove(0)
}

#[test]
fn a_first_hop_only_path_says_which_waypoint_does_not_forward() {
    let path = shown(Language::Chinese, "first_hop_only", Some("unsupported"));
    assert_eq!(path.state, "仅保证第一跳");
    assert_eq!(path.state_tone, Tone::Warning);
    assert_eq!(path.problem.as_deref(), Some("sha-host 不支持按此路径转发"));
    let relay = shown(Language::English, "first_hop_only", Some("not_relay"));
    assert_eq!(relay.state, "First hop only guaranteed");
    assert_eq!(
        relay.problem.as_deref(),
        Some("sha-host does not forward on this path")
    );
}

#[test]
fn a_pending_path_is_not_called_active() {
    let path = shown(Language::Chinese, "pending", None);
    assert_eq!(path.state, "待确认");
    assert_eq!(path.state_tone, Tone::Neutral);
    assert_eq!(path.problem, None);
}

#[test]
fn a_fallen_back_path_says_why() {
    let plain = shown(Language::English, "fallback", None);
    assert_eq!(plain.state, "Fallen back");
    assert_eq!(plain.state_tone, Tone::Warning);
    assert_eq!(plain.problem.as_deref(), Some("sha-host unreachable"));
    let limit = shown(Language::English, "fallback", Some("hop_limit"));
    assert_eq!(limit.problem.as_deref(), Some("Hop limit exceeded"));
    let echo = shown(Language::English, "fallback", Some("no_echo"));
    assert_eq!(
        echo.problem.as_deref(),
        Some("No probe response from sha-host")
    );
    let timeout = shown(Language::English, "fallback", Some("pending_timeout"));
    assert_eq!(
        timeout.problem.as_deref(),
        Some("Confirmation with sha-host timed out")
    );
    let other = shown(Language::English, "fallback", Some("unreachable"));
    assert_eq!(other.problem.as_deref(), Some("sha-host unreachable"));
}

#[test]
fn an_active_path_is_active_and_has_no_problem() {
    let path = shown(Language::Chinese, "active", None);
    assert_eq!(path.state, "生效");
    assert_eq!(path.state_tone, Tone::Good);
    assert_eq!(path.problem, None);
}
