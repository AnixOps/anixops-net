use serde_json::{json, Value};
use std::net::{Ipv4Addr, Ipv6Addr};

const DEFAULT_PORT: u16 = 11010;

/// Parse one peer per line into the profile's peer array.
pub fn peers(text: &str) -> Option<Value> {
    let peers = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(parse_peer)
        .collect::<Option<Vec<_>>>()?;
    (!peers.is_empty()).then_some(Value::Array(peers))
}

fn parse_peer(line: &str) -> Option<Value> {
    let (scheme, endpoint) = line.split_once("://").unwrap_or(("tcp", line));
    let transport = transport(scheme)?;
    let (server, port) = if let Some(bracketed) = endpoint.strip_prefix('[') {
        let (server, suffix) = bracketed.split_once(']')?;
        if !ipv6(server) {
            return None;
        }
        let port = if suffix.is_empty() {
            DEFAULT_PORT
        } else {
            port(suffix.strip_prefix(':')?)?
        };
        (server, port)
    } else {
        let (server, port) = match endpoint.split_once(':') {
            Some((server, text)) => (server, port(text)?),
            None => (endpoint, DEFAULT_PORT),
        };
        if !hostname(server) {
            return None;
        }
        (server, port)
    };
    Some(json!({"server": server, "port": port, "transport": transport}))
}

/// Format saved peers for the form, using profile defaults for absent fields.
pub fn peer_lines(peers: &Value) -> Option<String> {
    let lines = peers
        .as_array()?
        .iter()
        .map(peer_line)
        .collect::<Option<Vec<_>>>()?;
    Some(lines.join("\n"))
}

fn peer_line(peer: &Value) -> Option<String> {
    let server = peer.get("server")?.as_str()?;
    let transport = match peer.get("transport") {
        Some(value) => transport(value.as_str()?)?,
        None => "tcp",
    };
    let port = match peer.get("port") {
        Some(value) => u16::try_from(value.as_u64()?).ok()?,
        None => DEFAULT_PORT,
    };
    if port == 0 {
        return None;
    }
    if ipv6(server) {
        Some(format!("{transport}://[{server}]:{port}"))
    } else if hostname(server) {
        Some(format!("{transport}://{server}:{port}"))
    } else {
        None
    }
}

fn transport(scheme: &str) -> Option<&'static str> {
    ["tcp", "udp"]
        .into_iter()
        .find(|candidate| scheme.eq_ignore_ascii_case(candidate))
}

fn hostname(server: &str) -> bool {
    !server.is_empty()
        && server
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
}

fn ipv6(server: &str) -> bool {
    let host = match server.split_once('%') {
        Some((host, scope)) if decimal::<u32>(scope).is_some() => host,
        Some(_) => return false,
        None => server,
    };
    host.parse::<Ipv6Addr>().is_ok()
}

fn decimal<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

/// Parse a nonzero decimal port without signs or whitespace.
pub fn port(text: &str) -> Option<u16> {
    decimal(text).filter(|port| *port != 0)
}

/// Validate the virtual IPv4 address and return the trimmed form value.
pub fn address(text: &str) -> Option<&str> {
    let text = text.trim();
    let (ip, prefix) = text.split_once('/')?;
    ip.parse::<Ipv4Addr>().ok()?;
    (8..=30).contains(&decimal::<u8>(prefix)?).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers_use_profile_defaults_and_round_trip() {
        let lines = peer_lines(&json!([
            {"server": "example.test"},
            {"server": "2001:db8::1", "transport": "udp", "port": 443}
        ]))
        .unwrap();
        assert_eq!(lines, "tcp://example.test:11010\nudp://[2001:db8::1]:443");
        assert_eq!(
            peers(&lines),
            peers(" example.test\r\n\rUDP://[2001:db8::1]:443")
        );
    }

    #[test]
    fn scoped_peers_preserve_the_numeric_scope_in_both_directions() {
        for scope in ["0", "0003", "4294967295"] {
            let line = format!("udp://[2001:db8::1%{scope}]:11010");
            assert_eq!(peer_lines(&peers(&line).unwrap()), Some(line));
        }
        for scope in ["", "+1", "eth0", "4294967296", "3%4"] {
            let server = format!("2001:db8::1%{scope}");
            assert!(peers(&format!("[{server}]")).is_none());
            assert!(peer_lines(&json!([{"server": server}])).is_none());
        }
    }

    #[test]
    fn rejects_invalid_peers_and_addresses() {
        for text in [
            "\r\n",
            "example.test:0",
            "example.test:+1",
            "2001:db8::1",
            "[192.0.2.1]",
        ] {
            assert_eq!(peers(text), None, "{text}");
        }
        for text in [
            "192.0.2.010/24",
            "192.0.2.1/7",
            "192.0.2.1/31",
            "192.0.2.1/+8",
            "2001:db8::1/24",
        ] {
            assert_eq!(address(text), None, "{text}");
        }
        assert_eq!(address(" 192.0.2.1/8\n"), Some("192.0.2.1/8"));
        assert_eq!(address("192.0.2.1/30"), Some("192.0.2.1/30"));
    }
}
