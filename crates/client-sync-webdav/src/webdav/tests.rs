//! The WebDAV client against a server on the loopback address that answers from a script.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};

use super::*;

/// Answers one request per entry, then returns the requests: head lines, lower case.
fn server(answers: Vec<String>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/dav", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.to_ascii_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            // The client may hang up before all of a long answer is written.
            let _ = reader.get_mut().write_all(answer.as_bytes());
            requests.push(head);
        }
        requests
    });
    (address, handle)
}

fn answer(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn dav(address: &str) -> WebDav {
    WebDav::plaintext(address, Credentials::new("me", "app-password")).unwrap()
}

#[test]
fn only_plain_https_addresses_are_accepted() {
    let credentials = Credentials::new("me", "secret");
    for bad in [
        "http://dav.example/x",
        "http://127.0.0.1/x",
        "ftp://dav.example/x",
        "https://user:pw@dav.example/x",
        "https://dav.example/x?token=1",
        "https://dav.example/x#y",
        "not an address",
    ] {
        let made = WebDav::new(bad, credentials.clone());
        assert_eq!(made.err(), Some(StorageError::Address), "{bad}");
    }
    let dav = WebDav::new("https://dav.example/a%20b", credentials.clone()).unwrap();
    let url = dav.url(&RemotePath::vaults()).unwrap();
    assert_eq!(url.path(), "/a%20b/anixops-sync/vaults/");
    let printed = format!("{dav:?} {credentials:?}");
    assert!(!printed.contains("secret") && !printed.contains("dav.example"));
}

#[test]
fn requests_carry_the_conditions_and_statuses_are_told_apart() {
    let (address, requests) = server(vec![
        answer("405 Method Not Allowed", "", ""),
        answer("201 Created", "", ""),
        answer("412 Precondition Failed", "", ""),
        answer("200 OK", "ETag: W/\"weak\"\r\n", "abc"),
        answer("200 OK", "ETag: \"strong\"\r\n", "abc"),
        answer("401 Unauthorized", "", ""),
    ]);
    let dav = dav(&address);
    let file = RemotePath::vault_file("v1").unwrap();
    assert_eq!(dav.mkdir(&RemotePath::root()), Ok(()));
    assert_eq!(dav.put(&file, b"x", Condition::IfAbsent), Ok(()));
    let stale = dav.put(&file, b"x", Condition::IfMatch("\"1\""));
    assert_eq!(stale, Err(StorageError::Precondition));
    assert_eq!(dav.get(&file, 3).unwrap().etag, None);
    assert_eq!(
        dav.get(&file, 3).unwrap().etag.as_deref(),
        Some("\"strong\"")
    );
    assert_eq!(dav.get(&file, 3), Err(StorageError::Auth));
    let requests = requests.join().unwrap();
    assert!(requests[0].starts_with("mkcol /dav/anixops-sync/ "));
    assert!(requests[1].contains("if-none-match: *"));
    assert!(requests[1].contains("authorization: basic "));
    assert!(requests[2].contains("if-match: \"1\""));
}

#[test]
fn long_answers_stop_at_the_limit_and_redirects_are_not_followed() {
    let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
                   8\r\n12345678\r\n0\r\n\r\n";
    let (address, requests) = server(vec![
        answer("200 OK", "", "12345678"),
        chunked.to_string(),
        answer("302 Found", "Location: http://other.example/steal\r\n", ""),
    ]);
    let dav = dav(&address);
    let file = RemotePath::device("v1", "d1").unwrap();
    assert_eq!(dav.get(&file, 4), Err(StorageError::TooLarge));
    assert_eq!(dav.get(&file, 4), Err(StorageError::TooLarge));
    assert_eq!(dav.get(&file, 4), Err(StorageError::Redirect));
    assert_eq!(requests.join().unwrap().len(), 3);
}

/// The shapes of Nextcloud (relative, encoded) and others (absolute, another prefix, `D:`).
const LISTING: &str = r#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:">
 <D:response><D:href>/dav/a%20b/anixops-sync/vaults/</D:href>
  <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
 <D:response><D:href>/dav/a%20b/anixops-sync/vaults/abc123/</D:href>
  <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
 <D:response><D:href>https://elsewhere.example/x/vaults/def456</D:href>
  <D:propstat><D:prop><D:resourcetype><D:collection></D:collection></D:resourcetype></D:prop></D:propstat></D:response>
 <D:response><D:href>/dav/anixops-sync/vaults/../../etc</D:href></D:response>
 <D:response><D:href>/dav/anixops-sync/vaults/..</D:href></D:response>
 <D:response><D:href>/dav/anixops-sync/vaults/a%2F..%2Fb</D:href></D:response>
 <D:response><D:href>/dav/anixops-sync/vaults/a&amp;b</D:href></D:response>
 <D:response><D:href>/dav/anixops-sync/other/zzz</D:href></D:response>
</D:multistatus>"#;

#[test]
fn a_listing_yields_only_plain_names_below_the_directory() {
    let (address, requests) = server(vec![answer("207 Multi-Status", "", LISTING)]);
    let listed = dav(&address).list(&RemotePath::vaults(), 10).unwrap();
    let names: Vec<(&str, bool)> = listed.iter().map(|e| (e.name.as_str(), e.is_dir)).collect();
    assert_eq!(names, [("abc123", true), ("def456", true)]);
    let requests = requests.join().unwrap();
    assert!(requests[0].starts_with("propfind /dav/anixops-sync/vaults/ "));
    assert!(requests[0].contains("depth: 1"));
}

#[test]
fn hostile_or_cut_off_listings_are_errors() {
    let parse = |text: &str, max| propfind::entries(text.as_bytes(), "vaults", max);
    let cut = &LISTING[..LISTING.len() / 2];
    assert_eq!(parse(cut, 10), Err(StorageError::BadResponse));
    for bad in [
        "",
        "<html><body/></html>",
        "<!DOCTYPE m [<!ENTITY a \"aaaa\">]><multistatus/>",
        "<multistatus><response></multistatus>",
    ] {
        assert_eq!(parse(bad, 10), Err(StorageError::BadResponse), "{bad}");
    }
    assert_eq!(parse(LISTING, 1), Err(StorageError::TooManyEntries));
    assert_eq!(
        parse("<d:multistatus xmlns:d=\"DAV:\"/>", 10),
        Ok(Vec::new())
    );
}
