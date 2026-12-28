//! The phone link over loopback: pairing, the requests that pass, and who is refused.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use client_mcp::link::{
    is_local, join, Fingerprint, Identity, LinkBackend, PairCode, PairedPhone, Pairing, PhoneInfo,
    PhoneServer,
};
use client_mcp::{Access, Action, Backend, BackendError, DENIED};
use serde_json::json;

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PATIENCE: Duration = Duration::from_secs(20);

fn listener() -> TcpListener {
    TcpListener::bind((LOOPBACK, 0)).unwrap()
}

/// A listener below the ports the system hands out, so that a test running beside this one cannot be given
/// the port once it is closed.
fn kept_listener() -> TcpListener {
    let start = 30_000 + u16::try_from(std::process::id() % 1_000).unwrap();
    (start..start + 1_000)
        .find_map(|port| TcpListener::bind((LOOPBACK, port)).ok())
        .expect("a free port")
}

fn identity() -> Identity {
    Identity::generate().unwrap()
}

fn phone_info(port: u16) -> PhoneInfo {
    PhoneInfo {
        name: "phone".to_string(),
        port,
        addresses: Vec::new(),
    }
}

struct Phone {
    identity: Identity,
    server: PhoneServer,
    paired: Arc<Mutex<Vec<Fingerprint>>>,
    /// How many actions reached the gate.
    actions: Arc<AtomicUsize>,
}

/// A phone whose gate allows reading and denies actions, trusting `computers`.
fn phone(computers: Vec<Fingerprint>) -> Phone {
    phone_on(listener(), computers)
}

fn phone_on(listener: TcpListener, computers: Vec<Fingerprint>) -> Phone {
    let identity = identity();
    let paired = Arc::new(Mutex::new(computers));
    let actions = Arc::new(AtomicUsize::new(0));
    let (known, taken) = (Arc::clone(&paired), Arc::clone(&actions));
    let server = PhoneServer::start(
        listener,
        identity.clone(),
        "test",
        Box::new(move || known.lock().unwrap().clone()),
        Box::new(move |_, call, _| match call {
            "agent.access" => Ok(json!({ "read": true, "act": false, "content": "summary" })),
            "agent.act" => {
                taken.fetch_add(1, Ordering::SeqCst);
                Err(DENIED.to_string())
            }
            _ => Err("unexpected".to_string()),
        }),
    )
    .unwrap();
    Phone {
        identity,
        server,
        paired,
        actions,
    }
}

fn backend(computer: Identity, phone: &Phone, expected: Fingerprint) -> LinkBackend {
    let record = PairedPhone {
        name: "phone".to_string(),
        fingerprint: expected,
        addresses: vec![(LOOPBACK, phone.server.port()).into()],
    };
    LinkBackend::new(computer, "test", record)
}

#[test]
fn a_phone_that_reads_the_code_is_paired() {
    let computer = identity();
    let pairing = Pairing::new(listener(), computer.clone(), vec![LOOPBACK]).unwrap();
    let code: PairCode = pairing.code().to_string().parse().unwrap();
    assert!(code == *pairing.code());
    let phone_identity = identity();
    let waiting = thread::spawn(move || pairing.wait("computer", PATIENCE));
    let joined = join(&code, &phone_identity, &phone_info(4321)).unwrap();
    assert_eq!(joined.name, "computer");
    assert_eq!(joined.fingerprint, computer.fingerprint());
    let paired = waiting.join().unwrap().unwrap();
    assert_eq!(paired.fingerprint, phone_identity.fingerprint());
    assert_eq!(paired.addresses, vec![SocketAddr::from((LOOPBACK, 4321))]);
}

#[test]
fn callers_without_a_secret_neither_end_nor_delay_a_pairing() {
    let pairing = Pairing::new(listener(), identity(), vec![LOOPBACK]).unwrap();
    let code = pairing.code().clone();
    let waiting = thread::spawn(move || pairing.wait("computer", PATIENCE));
    // One after another, each until the computer closes it: one address holds only a few at once, and the
    // phone here shares its address with these.
    for _ in 0..8 {
        let mut noise = TcpStream::connect(code.addresses[0]).unwrap();
        noise.write_all(b"not TLS").unwrap();
        let _ = noise.read_to_end(&mut Vec::new());
    }
    let _silent = TcpStream::connect(code.addresses[0]).unwrap();
    join(&code, &identity(), &phone_info(1)).unwrap();
    assert!(waiting.join().unwrap().is_ok());
}

#[test]
fn wrong_secrets_stop_their_sender_without_ending_the_pairing() {
    let pairing = Pairing::new(listener(), identity(), vec![LOOPBACK]).unwrap();
    // The same computer and address with another pairing's secret.
    let other = Pairing::new(listener(), identity(), vec![LOOPBACK]).unwrap();
    let real = pairing.code().to_string();
    let other = other.code().to_string();
    let mut parts: Vec<&str> = real.splitn(4, ':').collect();
    parts[2] = other.split(':').nth(2).unwrap();
    let forged: PairCode = parts.join(":").parse().unwrap();
    let waiting = thread::spawn(move || pairing.wait("computer", Duration::from_secs(8)));
    for _ in 0..5 {
        assert!(join(&forged, &identity(), &phone_info(1)).is_err());
    }
    // Now not even the right secret is heard from this address, and the pairing runs its full time.
    thread::sleep(Duration::from_millis(500));
    let real: PairCode = real.parse().unwrap();
    assert!(join(&real, &identity(), &phone_info(1)).is_err());
    let error = waiting.join().unwrap().unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
}

#[test]
fn a_code_with_a_public_address_is_refused() {
    let pairing = Pairing::new(listener(), identity(), vec!["8.8.8.8".parse().unwrap()]).unwrap();
    assert!(pairing.code().to_string().parse::<PairCode>().is_err());
    assert!("anxpair1:x:y:127.0.0.1:1".parse::<PairCode>().is_err());
}

#[test]
fn a_paired_computer_asks_through_the_gate_until_removed() {
    let computer = identity();
    let phone = phone(vec![computer.fingerprint()]);
    let link = backend(computer.clone(), &phone, phone.identity.fingerprint());
    let access: Access = link.access().unwrap();
    assert!(access.read && !access.act);
    assert_eq!(link.act(&Action::Connect), Err(BackendError::Denied));
    assert_eq!(phone.actions.load(Ordering::SeqCst), 1);

    phone.paired.lock().unwrap().clear();
    phone.server.disconnect(computer.fingerprint());
    assert_eq!(link.access(), Err(BackendError::Unavailable));
    assert_eq!(link.act(&Action::Connect), Err(BackendError::Unavailable));
    assert_eq!(phone.actions.load(Ordering::SeqCst), 1);
}

#[test]
fn silent_connections_do_not_keep_a_paired_computer_out() {
    let computer = identity();
    let phone = phone(vec![computer.fingerprint()]);
    let address = (LOOPBACK, phone.server.port());
    // Fewer than the handshakes one address may hold, which is what the computer here shares with them.
    let _silent: Vec<TcpStream> = (0..3)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    let link = backend(computer, &phone, phone.identity.fingerprint());
    assert!(link.access().is_ok());
}

#[test]
fn the_wrong_certificate_on_either_side_is_refused() {
    let computer = identity();
    let phone = phone(vec![computer.fingerprint()]);
    let stranger = backend(identity(), &phone, phone.identity.fingerprint());
    assert_eq!(stranger.access(), Err(BackendError::Unavailable));
    let misled = backend(computer, &phone, identity().fingerprint());
    assert_eq!(misled.access(), Err(BackendError::Unavailable));
}

#[test]
fn a_stopped_phone_closes_its_port_and_plaintext_gets_nothing() {
    let phone = phone_on(kept_listener(), Vec::new());
    let address = (LOOPBACK, phone.server.port());
    let mut plain = TcpStream::connect(address).unwrap();
    plain.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer);
    // At most a TLS alert, never a message of the link.
    assert!(!answer.windows(5).any(|window| window == b"hello"));
    drop(phone.server);
    thread::sleep(Duration::from_millis(500));
    assert!(TcpStream::connect(address).is_err());
}

#[test]
fn only_local_sources_are_local() {
    for address in [
        "127.0.0.1",
        "192.168.1.2",
        "10.0.0.1",
        "100.100.0.1",
        "fd00::1",
        "fe80::1",
    ] {
        assert!(is_local(address.parse().unwrap()), "{address}");
    }
    for address in ["8.8.8.8", "100.128.0.1", "2001:db8::1", "::ffff:8.8.8.8"] {
        assert!(!is_local(address.parse().unwrap()), "{address}");
    }
}
