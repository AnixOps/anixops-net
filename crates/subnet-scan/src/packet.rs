//! The bytes of the three probes: ICMP echo, NetBIOS node status (RFC 1002) and reverse DNS (RFC 1035, over TCP).
//! No sockets here; [`super::probe`] sends and receives them.

use std::io::{ErrorKind, Read};
use std::net::Ipv4Addr;
use std::time::Instant;

const DNS_HEADER: usize = 12;
const TYPE_PTR: u16 = 12;
const TYPE_NBSTAT: u16 = 0x21;
const CLASS_IN: u16 = 1;

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]))
}

/// The Internet checksum (RFC 1071) of `data`.
#[cfg_attr(windows, allow(dead_code))]
fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    for pair in data.chunks(2) {
        let low = pair.get(1).copied().unwrap_or(0);
        sum += u32::from(u16::from_be_bytes([pair[0], low]));
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// An ICMPv4 echo request.
#[cfg_attr(windows, allow(dead_code))]
pub fn echo_request(id: u16, sequence: u16, payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![8, 0, 0, 0];
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(&sequence.to_be_bytes());
    packet.extend_from_slice(payload);
    let sum = checksum(&packet);
    packet[2..4].copy_from_slice(&sum.to_be_bytes());
    packet
}

/// Whether `datagram` is an echo reply that carries `payload`. A raw socket gives the IPv4 header with it, a
/// datagram socket does not. The identifier is not compared: a datagram socket's is the system's own.
#[cfg_attr(windows, allow(dead_code))]
pub fn is_echo_reply(datagram: &[u8], payload: &[u8]) -> bool {
    let start = match datagram.first() {
        Some(first) if first >> 4 == 4 => usize::from(first & 0x0f) * 4,
        _ => 0,
    };
    datagram
        .get(start..)
        .is_some_and(|icmp| icmp.len() >= 8 && icmp[0] == 0 && &icmp[8..] == payload)
}

/// A NetBIOS node status request for `*`, the question every NetBIOS host answers with its own names.
pub fn node_status_request(id: u16) -> Vec<u8> {
    let mut packet = Vec::with_capacity(50);
    packet.extend_from_slice(&id.to_be_bytes());
    // No flags, one question.
    packet.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    // The name `*` padded with zeros to 16 bytes, each half byte written as a letter from `A`.
    let mut name = [0u8; 16];
    name[0] = b'*';
    packet.push(32);
    for byte in name {
        packet.push(b'A' + (byte >> 4));
        packet.push(b'A' + (byte & 0x0f));
    }
    packet.push(0);
    packet.extend_from_slice(&TYPE_NBSTAT.to_be_bytes());
    packet.extend_from_slice(&CLASS_IN.to_be_bytes());
    packet
}

/// The computer name in a node status response: the first unique name of the workstation service (suffix 0).
/// `None` when the datagram is no node status response; `Some(None)` when it is one without a readable name (a
/// name in a local code page is not guessed at).
pub fn node_status_name(datagram: &[u8]) -> Option<Option<String>> {
    let flags = word(datagram, 2)?;
    if flags & 0x8000 == 0 || flags & 0x000f != 0 || word(datagram, 6)? == 0 {
        return None;
    }
    let mut at = DNS_HEADER;
    for _ in 0..word(datagram, 4)? {
        at = skip_name(datagram, at)? + 4;
    }
    at = skip_name(datagram, at)?;
    if word(datagram, at)? != TYPE_NBSTAT {
        return None;
    }
    // Type, class, time to live, length.
    at += 10;
    let count = usize::from(*datagram.get(at)?);
    at += 1;
    for index in 0..count {
        let entry = datagram.get(at + index * 18..at + index * 18 + 18)?;
        let group = entry[16] & 0x80 != 0;
        if entry[15] == 0 && !group {
            let name = std::str::from_utf8(&entry[..15]).ok();
            return Some(name.and_then(clean_name));
        }
    }
    Some(None)
}

fn reverse_name(address: Ipv4Addr) -> [String; 6] {
    let [a, b, c, d] = address.octets();
    [
        d.to_string(),
        c.to_string(),
        b.to_string(),
        a.to_string(),
        "in-addr".to_string(),
        "arpa".to_string(),
    ]
}

/// A PTR query for `address`.
pub fn ptr_query(id: u16, address: Ipv4Addr) -> Vec<u8> {
    let mut packet = Vec::with_capacity(48);
    packet.extend_from_slice(&id.to_be_bytes());
    // Recursion desired, one question.
    packet.extend_from_slice(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in reverse_name(address) {
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&TYPE_PTR.to_be_bytes());
    packet.extend_from_slice(&CLASS_IN.to_be_bytes());
    packet
}

/// `message` as DNS over TCP carries it: its length in two bytes, then itself (RFC 1035, 4.2.2). The queries made
/// here are far shorter than the 65535 bytes the length can say.
pub fn tcp_frame(message: &[u8]) -> Vec<u8> {
    let mut frame = (message.len() as u16).to_be_bytes().to_vec();
    frame.extend_from_slice(message);
    frame
}

/// The next message of a DNS over TCP stream, `None` when the stream ends or fails first, when the message is longer
/// than `longest` bytes, or when `deadline` passes.
pub fn read_tcp_frame(
    stream: &mut impl Read,
    longest: usize,
    deadline: Instant,
) -> Option<Vec<u8>> {
    let mut length = [0u8; 2];
    fill(stream, &mut length, deadline)?;
    let length = usize::from(u16::from_be_bytes(length));
    if length > longest {
        return None;
    }
    let mut message = vec![0; length];
    fill(stream, &mut message, deadline)?;
    Some(message)
}

/// `Read::read_exact` that also gives up at `deadline`, however slowly the bytes arrive.
fn fill(stream: &mut impl Read, buffer: &mut [u8], deadline: Instant) -> Option<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        if Instant::now() >= deadline {
            return None;
        }
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => return None,
            Ok(length) => filled += length,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(())
}

/// The host name a response to [`ptr_query`] with the same `id` and `address` gives.
pub fn ptr_name(id: u16, address: Ipv4Addr, datagram: &[u8]) -> Option<String> {
    let flags = word(datagram, 2)?;
    if word(datagram, 0)? != id
        || flags & 0x8000 == 0
        || flags & 0x000f != 0
        || word(datagram, 4)? != 1
    {
        return None;
    }
    let (question, mut at) = read_name(datagram, DNS_HEADER)?;
    if !question
        .join(".")
        .eq_ignore_ascii_case(&reverse_name(address).join("."))
    {
        return None;
    }
    at += 4;
    for _ in 0..word(datagram, 6)? {
        at = skip_name(datagram, at)?;
        let kind = word(datagram, at)?;
        let length = usize::from(word(datagram, at + 8)?);
        at += 10;
        if kind == TYPE_PTR {
            let (labels, _) = read_name(datagram, at)?;
            let full = labels.join(".");
            return if full.chars().count() <= 64 {
                clean_name(&full)
            } else {
                labels.first().and_then(|label| clean_name(label))
            };
        }
        at += length;
    }
    None
}

/// The position after the name that starts at `at`.
fn skip_name(data: &[u8], mut at: usize) -> Option<usize> {
    loop {
        match *data.get(at)? {
            0 => return Some(at + 1),
            length if length & 0xc0 == 0xc0 => return Some(at + 2),
            length => at += 1 + usize::from(length),
        }
    }
}

/// The labels of the name at `at`, compression followed, and the position after it. A label that is not UTF-8
/// or a loop of pointers gives `None`.
fn read_name(data: &[u8], mut at: usize) -> Option<(Vec<String>, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    let mut jumps = 0;
    loop {
        match *data.get(at)? {
            0 => return Some((labels, end.unwrap_or(at + 1))),
            length if length & 0xc0 == 0xc0 => {
                jumps += 1;
                if jumps > 16 {
                    return None;
                }
                end.get_or_insert(at + 2);
                at = usize::from(word(data, at)? & 0x3fff);
            }
            length => {
                let label = data.get(at + 1..at + 1 + usize::from(length))?;
                labels.push(std::str::from_utf8(label).ok()?.to_string());
                if labels.len() > 127 {
                    return None;
                }
                at += 1 + usize::from(length);
            }
        }
    }
}

/// Characters that are not seen but change how a name reads: zero width ones and those that set the direction.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// A name a device reported, as it may be stored and shown.
fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !invisible(*c)).collect();
    let name = name.trim_matches(|c: char| c == '\0' || c == '.' || c.is_whitespace());
    let name = name.trim();
    // What the named-device store takes (`desktop_dns::devices::normalized_name`), so a found name can be saved.
    let valid = !name.is_empty()
        && name.chars().count() <= 64
        && !name.contains(',')
        && !name.chars().any(char::is_control);
    valid.then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_echo_reply_is_known_by_its_payload() {
        let request = echo_request(7, 1, b"abc");
        assert_eq!(request[0], 8);
        assert_eq!(checksum(&request), 0);
        let mut reply = request.clone();
        reply[0] = 0;
        assert!(is_echo_reply(&reply, b"abc"));
        assert!(!is_echo_reply(&reply, b"abd"));
        assert!(!is_echo_reply(&request, b"abc"));
        let mut with_header = vec![0x45; 20];
        with_header.extend_from_slice(&reply);
        assert!(is_echo_reply(&with_header, b"abc"));
        assert!(!is_echo_reply(&[0x45], b"abc"));
    }

    fn node_status(names: &[(&[u8], u8, u8)]) -> Vec<u8> {
        let request = node_status_request(9);
        let mut packet = vec![0, 9, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        packet.extend_from_slice(&request[12..46]);
        packet.extend_from_slice(&[0, 0x21, 0, 1, 0, 0, 0, 0, 0, 0]);
        packet.push(names.len() as u8);
        for (name, suffix, flags) in names {
            let mut field = [b' '; 15];
            field[..name.len()].copy_from_slice(name);
            packet.extend_from_slice(&field);
            packet.extend_from_slice(&[*suffix, *flags, 0]);
        }
        packet
    }

    #[test]
    fn the_node_status_gives_the_computer_name() {
        let request = node_status_request(9);
        assert_eq!(request.len(), 50);
        assert_eq!(&request[13..17], b"CKAA");
        assert_eq!(node_status_name(&request), None);
        let answer = node_status(&[
            (b"WORKGROUP", 0, 0x80),
            (b"FILESERVER", 0x20, 0),
            (b"OFFICE-PC", 0, 0),
        ]);
        assert_eq!(node_status_name(&answer), Some(Some("OFFICE-PC".into())));
        assert_eq!(node_status_name(&node_status(&[])), Some(None));
        assert_eq!(
            node_status_name(&node_status(&[(&[0xd6, 0xd0], 0, 0)])),
            Some(None)
        );
        assert_eq!(node_status_name(&answer[..60]), None);
    }

    #[test]
    fn dns_over_tcp_is_framed_by_length() {
        let later = Instant::now() + std::time::Duration::from_secs(60);
        assert_eq!(tcp_frame(b"abc"), b"\x00\x03abc");
        let mut two = tcp_frame(b"abc");
        two.extend_from_slice(&tcp_frame(b"de"));
        let mut stream = two.as_slice();
        assert_eq!(
            read_tcp_frame(&mut stream, 16, later),
            Some(b"abc".to_vec())
        );
        assert_eq!(read_tcp_frame(&mut stream, 16, later), Some(b"de".to_vec()));
        assert_eq!(read_tcp_frame(&mut stream, 16, later), None);
        // Cut short, too long, and too late.
        assert_eq!(read_tcp_frame(&mut &two[..4], 16, later), None);
        assert_eq!(read_tcp_frame(&mut two.as_slice(), 2, later), None);
        assert_eq!(
            read_tcp_frame(&mut two.as_slice(), 16, Instant::now()),
            None
        );
    }

    #[test]
    fn a_reported_name_loses_what_cannot_be_seen() {
        assert_eq!(
            clean_name("\u{202e}na\u{200b}s\u{2066}\u{feff}."),
            Some("nas".to_string())
        );
        assert_eq!(clean_name("\u{200f}\u{2069}"), None);
    }

    #[test]
    fn a_ptr_answer_is_read_through_compression() {
        let address = Ipv4Addr::new(192, 168, 1, 20);
        let query = ptr_query(5, address);
        assert_eq!(ptr_name(5, address, &query), None);
        let mut answer = query.clone();
        answer[2] = 0x81;
        answer[3] = 0x80;
        answer[7] = 1;
        answer.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 60, 0, 9]);
        answer.extend_from_slice(b"\x03nas\x03lan\x00");
        assert_eq!(ptr_name(5, address, &answer), Some("nas.lan".into()));
        assert_eq!(ptr_name(6, address, &answer), None);
        assert_eq!(ptr_name(5, Ipv4Addr::new(192, 168, 1, 21), &answer), None);
        // NXDOMAIN, and a pointer that points at itself.
        let mut missing = answer.clone();
        missing[3] = 0x83;
        assert_eq!(ptr_name(5, address, &missing), None);
        let at = query.len() + 12;
        let mut looping = answer[..at].to_vec();
        looping.extend_from_slice(&[0xc0, at as u8]);
        assert_eq!(ptr_name(5, address, &looping), None);
    }
}
