use serde_json::{json, Value};
use std::net::{Ipv4Addr, Ipv6Addr};

pub const DEFAULT_PORT: u16 = 11010;

/// A peer line read: `[tcp://|udp://]host[:port]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub server: String,
    pub port: u16,
    pub transport: &'static str,
}

fn parse_lines(text: &str) -> Result<Option<Value>, &str> {
    let mut rows = Vec::new();
    for line in text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let peer = read_peer(line).ok_or(line)?;
        rows.push(json!({"server": peer.server, "port": peer.port, "transport": peer.transport}));
    }
    Ok((!rows.is_empty()).then_some(Value::Array(rows)))
}

pub fn peers(text: &str) -> Option<Value> {
    parse_lines(text).ok().flatten()
}

/// A peer line: `[tcp://|udp://]host[:port]`, with IPv6 hosts in brackets. 添加和编辑使用同一套协议、地址、作用域及端口规则。
pub fn read_peer(line: &str) -> Option<Peer> {
    let line = line.trim();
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
    Some(Peer {
        server: server.to_owned(),
        port,
        transport,
    })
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

/// 比较打开表单时和当前的有效值。按固定顺序列出编辑时应提交的字段。
pub fn review(args: &Value) -> Value {
    let current = &args["current"];
    let initial = &args["initial"];
    let parsed = parse_lines(super::text(current, "peers"));
    let listen = super::text(current, "listen").trim();
    let next = port(listen);
    let previous = port(super::text(initial, "listen").trim());
    let port_changed = !listen.is_empty() && (next.is_none() || next != previous);
    let mut fields = Vec::new();
    if initial.is_object() {
        if parsed != parse_lines(super::text(initial, "peers")) {
            fields.push("peers");
        }
        if super::text(current, "address").trim() != super::text(initial, "address").trim() {
            fields.push("address");
        }
        if super::text(current, "range").trim() != super::text(initial, "range").trim() {
            fields.push("range");
        }
        if current["standard"] != initial["standard"] {
            fields.push("standard");
        }
        if port_changed {
            fields.push("listen");
        }
        if args["secretEntered"] == true {
            fields.push("secret");
        }
    }
    let write_port = initial.is_object() && port_changed;
    json!({
        "changed": !initial.is_object() || !fields.is_empty(),
        "fields": fields,
        "listen": next.filter(|_| write_port).map(|p| p.to_string()),
        "invalidPeer": parsed.as_ref().err(),
        // A blank address is the automatic one (`mesh_address::plan` says whether it may be).
        "invalidAddress": !super::text(current, "address").trim().is_empty()
            && address(super::text(current, "address")).is_none(),
        "invalidListen": !listen.is_empty() && next.is_none(),
        "peers": parsed.as_ref().ok().and_then(Option::as_ref),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_port_change_is_written() {
        let initial = json!({"listen":"11010","peers":"udp://[2001:db8::1%3]:11010"});
        let mut args = json!({"initial":initial, "current":initial});
        for value in ["", "  ", "11010", " 011010 "] {
            args["current"]["listen"] = json!(value);
            assert_eq!(review(&args)["changed"], false);
            args["secretEntered"] = json!(true);
            let answer = review(&args);
            assert_eq!(answer["changed"], true);
            assert_eq!(answer["fields"], json!(["secret"]));
            assert!(answer["listen"].is_null());
            args["secretEntered"] = json!(false);
        }
        args["current"]["listen"] = json!(" 012345 ");
        assert_eq!(review(&args)["listen"], "12345");
        args["current"]["listen"] = json!("65536");
        assert!(review(&args)["listen"].is_null());
        assert_eq!(review(&args)["changed"], true);
    }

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
    fn review_reports_invalid_address_and_listen() {
        let mut args = json!({"current": {"address": "192.0.2.5/24", "listen": ""}, "initial": {}});
        assert_eq!(review(&args)["invalidAddress"], false);
        assert_eq!(review(&args)["invalidListen"], false);
        args["current"]["address"] = json!("192.0.2.5/31");
        args["current"]["listen"] = json!("0");
        assert_eq!(review(&args)["invalidAddress"], true);
        assert_eq!(review(&args)["invalidListen"], true);
        args["current"]["address"] = json!("");
        assert_eq!(review(&args)["invalidAddress"], false);
        args["current"]["address"] = json!("192.0.2");
        assert_eq!(review(&args)["invalidAddress"], true);
    }

    #[test]
    fn a_changed_range_is_a_field_and_a_blank_one_equals_a_missing_one() {
        let initial = json!({"address": "", "range": "10.9.0.0/24"});
        let mut args = json!({"current": initial.clone(), "initial": initial});
        assert_eq!(review(&args)["fields"], json!([]));
        args["current"]["range"] = json!(" 10.9.0.0/24 ");
        assert_eq!(review(&args)["fields"], json!([]));
        args["current"]["range"] = json!("10.10.0.0/24");
        assert_eq!(review(&args)["fields"], json!(["range"]));
        args["current"]["address"] = json!("10.9.0.5/24");
        assert_eq!(review(&args)["fields"], json!(["address", "range"]));
        args["initial"] = json!({"address": ""});
        args["current"] = json!({"address": ""});
        assert_eq!(review(&args)["fields"], json!([]));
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
