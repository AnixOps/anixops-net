//! The WebDAV client against a server on the loopback address that answers from a script.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::{ServerConfig, ServerConnection, StreamOwned};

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
        answer("403 Forbidden", "", ""),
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
    assert_eq!(dav.get(&file, 3), Err(StorageError::Forbidden));
    assert!(!StorageError::Forbidden.to_string().contains("password"));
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
}

/// A listing of `vaults/` with these hrefs, each with an optional status of the whole entry.
fn listing(entries: &[(&str, &str)]) -> Result<Vec<String>, StorageError> {
    let responses: String = entries
        .iter()
        .map(|(href, status)| {
            let status = match *status {
                "" => String::new(),
                status => format!("<status>HTTP/1.1 {status}</status>"),
            };
            format!("<response><href>{href}</href>{status}</response>")
        })
        .collect();
    let body = format!("<multistatus xmlns=\"DAV:\">{responses}</multistatus>");
    let entries = propfind::entries(body.as_bytes(), "vaults", 10)?;
    Ok(entries.into_iter().map(|entry| entry.name).collect())
}

#[test]
fn a_listing_without_the_directory_itself_is_not_empty() {
    let bad = Err(StorageError::BadResponse);
    assert_eq!(listing(&[]), bad);
    assert_eq!(listing(&[("/dav/anixops-sync/vaults/abc", "")]), bad);
    assert_eq!(listing(&[("/dav/elsewhere/", "")]), bad);
    assert_eq!(
        listing(&[("/dav/anixops-sync/vaults/", "403 Forbidden")]),
        bad
    );
    let none: Vec<String> = Vec::new();
    for itself in ["/dav/anixops-sync/vaults", "vaults/", "./", "."] {
        assert_eq!(listing(&[(itself, "")]), Ok(none.clone()), "{itself}");
    }
    assert_eq!(listing(&[("/x/vaults/", "200 OK")]), Ok(none));
    // Relative references to the children.
    let relative = listing(&[("./", ""), ("abc/", ""), ("./def", "")]);
    assert_eq!(relative, Ok(vec!["abc".to_string(), "def".to_string()]));
}

/// A TLS configuration with a certificate for the loopback address from an authority of its own, and that
/// authority's certificate.
fn own_authority() -> (Arc<ServerConfig>, Vec<u8>) {
    let authority_key = KeyPair::generate().unwrap();
    let mut authority = CertificateParams::new(Vec::<String>::new()).unwrap();
    authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let root = authority
        .self_signed(&authority_key)
        .unwrap()
        .der()
        .to_vec();
    let issuer = Issuer::new(authority, authority_key);
    let key = KeyPair::generate().unwrap();
    let names = vec!["127.0.0.1".to_string()];
    let leaf = CertificateParams::new(names)
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    (Arc::new(config), root)
}

#[test]
fn an_untrusted_certificate_is_told_apart_and_a_given_authority_is_trusted() {
    let (config, root) = own_authority();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("https://{}/dav", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let (socket, _) = listener.accept().unwrap();
            let connection = ServerConnection::new(config.clone()).unwrap();
            let mut stream = StreamOwned::new(connection, socket);
            let mut head = [0; 4096];
            // The first client gives up during the handshake.
            if stream.read(&mut head).is_ok() {
                let _ = stream.write_all(answer("201 Created", "", "").as_bytes());
                let _ = stream.flush();
            }
        }
    });
    let mkdir = |roots: &[Vec<u8>]| {
        let credentials = Credentials::new("me", "app-password");
        let dav = WebDav::https(builder().no_proxy(), &address, credentials, roots).unwrap();
        dav.mkdir(&RemotePath::root())
    };
    assert_eq!(mkdir(&[]), Err(StorageError::Certificate));
    assert_eq!(mkdir(&[b"not a certificate".to_vec(), root]), Ok(()));
    server.join().unwrap();
}
