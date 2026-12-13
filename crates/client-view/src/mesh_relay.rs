//! Who is offered the switch 「为其他成员转发」 (`docs/architecture/mesh-client.md`, 为其他成员转发).
//!
//! The kernel lists `mesh_set_relay` for every embedded engine, phones included, and refuses it on an access
//! node. Whether the switch is shown is therefore decided from the platform and the status, not from the
//! capability alone: a desktop (the window says `platform: "desktop"`), a network that runs, and a full node.

use serde_json::Value;

/// The `platform` argument of `view.mesh_region` for Windows, Linux and macOS windows.
pub const DESKTOP: &str = "desktop";

/// `self.role` the kernel gives an access node (an endpoint); every other role is a full node.
const ACCESS_ROLE: &str = "client";

/// Whether the switch is offered for `status` on `platform`: a desktop, a joined (or partly joined) network and a
/// full node. A snapshot that does not say what role the device has is not offered it.
pub fn offered(status: &Value, platform: &str) -> bool {
    let joined = matches!(
        status
            .get("network")
            .and_then(|network| network.get("state"))
            .and_then(Value::as_str),
        Some("joined" | "partial")
    );
    let full_node = status
        .get("self")
        .and_then(|own| own.get("role"))
        .and_then(Value::as_str)
        .is_some_and(|role| role != ACCESS_ROLE);
    platform == DESKTOP && joined && full_node
}

/// `region` (the answer of `view.mesh_region`) with `canSetRelay` narrowed by [`offered`] when the window names its
/// `platform`. Without a platform the answer is the capability alone, as it was before windows named theirs.
pub fn narrow_region(mut region: Value, status: &Value, platform: Option<&str>) -> Value {
    if let (Some(platform), Some(flag)) = (platform, region.get_mut("canSetRelay")) {
        *flag = Value::Bool(flag.as_bool() == Some(true) && offered(status, platform));
    }
    region
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(state: &str, role: Option<&str>) -> Value {
        let mut own = json!({ "id": "s", "name": "device" });
        if let Some(role) = role {
            own["role"] = json!(role);
        }
        json!({ "network": { "state": state }, "self": own })
    }

    #[test]
    fn a_joined_full_node_on_a_desktop_is_offered_the_switch() {
        for role in ["server", "border", "gateway", "host"] {
            assert!(offered(&status("joined", Some(role)), DESKTOP), "{role}");
        }
        assert!(offered(&status("partial", Some("server")), DESKTOP));
    }

    #[test]
    fn a_phone_an_access_node_or_a_network_that_does_not_run_is_not() {
        assert!(!offered(&status("joined", Some("server")), "mobile"));
        assert!(!offered(&status("joined", Some("server")), ""));
        assert!(!offered(&status("joined", Some("client")), DESKTOP));
        assert!(!offered(&status("joined", None), DESKTOP));
        for state in ["not_joined", "joining", "failed", ""] {
            assert!(!offered(&status(state, Some("server")), DESKTOP), "{state}");
        }
        assert!(!offered(&json!({}), DESKTOP));
    }

    #[test]
    fn the_region_is_narrowed_only_when_the_window_names_its_platform() {
        let region = json!({ "canSetRelay": true, "canSetHostMode": true });
        let phone = status("joined", Some("client"));
        assert_eq!(narrow_region(region.clone(), &phone, None), region);
        let narrowed = narrow_region(region.clone(), &phone, Some(DESKTOP));
        assert_eq!(
            narrowed,
            json!({ "canSetRelay": false, "canSetHostMode": true })
        );
        let full = status("joined", Some("server"));
        assert_eq!(narrow_region(region.clone(), &full, Some(DESKTOP)), region);
        // An engine that does not list the command stays without the switch.
        let unlisted = json!({ "canSetRelay": false });
        assert_eq!(
            narrow_region(unlisted.clone(), &full, Some(DESKTOP)),
            unlisted
        );
    }
}
