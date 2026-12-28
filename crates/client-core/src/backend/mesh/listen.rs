//! The default listening port of a saved network: the choice of a free port and the defaults of a full node
//! (moved out of `mesh.rs` unchanged; `with_listen_defaults` stays there).

use serde_json::{json, Map, Value};

use super::{
    mesh_only, with_default_policy, SavedNetwork, FIRST_LISTEN_PORT, LISTENS_BY_DEFAULT,
};

/// `EAFNOSUPPORT`: the address family (IPv6) is not available on this device.
#[cfg(target_os = "linux")]
const NO_ADDRESS_FAMILY: i32 = 97;
#[cfg(any(target_os = "macos", target_os = "ios"))]
const NO_ADDRESS_FAMILY: i32 = 47;
#[cfg(windows)]
const NO_ADDRESS_FAMILY: i32 = 10047;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios", windows)))]
const NO_ADDRESS_FAMILY: i32 = -1;

/// Whether a bind to the IPv6 wildcard address left the port free. A device without IPv6 (`EAFNOSUPPORT`,
/// `EADDRNOTAVAIL`) cannot have another program on its IPv6 port, so that failure is ignored.
pub(super) fn v6_bind_is_free<T>(bound: std::io::Result<T>) -> bool {
    match bound {
        Ok(_) => true,
        Err(error) => {
            error.kind() == std::io::ErrorKind::AddrNotAvailable
                || error.raw_os_error() == Some(NO_ADDRESS_FAMILY)
        }
    }
}

/// Whether TCP and UDP port `port` can be bound on this device now, as the engine binds a listening entry: on the
/// IPv4 wildcard address and, where the device has IPv6, on the IPv6 wildcard address (a program that holds the
/// port on IPv6 only still counts).
pub(super) fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
        && std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok()
        && v6_bind_is_free(std::net::TcpListener::bind(("::", port)))
        && v6_bind_is_free(std::net::UdpSocket::bind(("::", port)))
}

/// The ports the other joined networks than `name` listen on.
pub(super) fn taken_ports(networks: &[SavedNetwork], name: &str) -> Vec<u16> {
    mesh_only::joined_listen_ports(networks)
        .into_iter()
        .filter(|(network, _)| network != name)
        .flat_map(|(_, ports)| ports)
        .collect()
}

/// `config` with the defaults of a full node when this device is one (`enabled`, [`LISTENS_BY_DEFAULT`]):
///
/// - Migration: the earlier add-network form wrote `node.role: "access"` and never let the user choose a role, so an
///   `access` role with no `node.listen` is not a choice: the role becomes `full`
///   and the rest applies. An `access` role next to a `node.listen` (even an empty one) is left alone.
/// - `node.role: "full"` written out when there is none, so that the kernel's platform default never decides.
/// - `node.relay: false` when there is no `relay` key: a desktop does not carry other members' traffic by default;
///   direct paths come from listening and hole punching. An explicit `relay` (true or false) stays.
/// - A default `node.listen` (TCP and UDP on one port) when the configuration says nothing about listening, so that
///   members can reach the device directly instead of through a relay. The port is the first from 11010 up that is
///   not in `taken` (the other joined networks' ports) and that `free` accepts (not held by another program).
///
/// What is left alone: a `node.listen` that is there, an empty one included (the user wants no listening), and an
/// explicit role other than `full`, an access node, which the kernel refuses a listening port (it gets no relay
/// default either). The port is chosen once; the caller saves the answer, so that it stays, and applying the function
/// again changes nothing.
pub(super) fn default_listen(
    mut config: Value,
    enabled: bool,
    taken: &[u16],
    mut free: impl FnMut(u16) -> bool,
) -> Value {
    if !enabled {
        return config;
    }
    let Some(root) = config.as_object_mut() else {
        return config;
    };
    let node = root
        .entry("node")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(node) = node.as_object_mut() else {
        return config;
    };
    if node.get("role").is_some_and(|role| role == "access") && !node.contains_key("listen") {
        node.remove("role");
    }
    if node.get("role").is_some_and(|role| role != "full") {
        return config;
    }
    node.insert("role".to_string(), Value::String("full".to_string()));
    node.entry("relay").or_insert(Value::Bool(false));
    if node.contains_key("listen") {
        return config;
    }
    let Some(port) =
        (FIRST_LISTEN_PORT..=u16::MAX).find(|port| !taken.contains(port) && free(*port))
    else {
        return config;
    };
    node.insert(
        "listen".to_string(),
        json!([
            { "transport": "tcp", "port": port },
            { "transport": "udp", "port": port },
        ]),
    );
    config
}

/// `config` with the defaults of a saved network on this device: the listening port ([`default_listen`]), the other
/// joined networks of `networks` being `name`'s neighbours, and the path policy.
pub(super) fn with_default_listen(config: Value, networks: &[SavedNetwork], name: &str) -> Value {
    with_default_policy(default_listen(
        config,
        LISTENS_BY_DEFAULT,
        &taken_ports(networks, name),
        port_is_free,
    ))
}
