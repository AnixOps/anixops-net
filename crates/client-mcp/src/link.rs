//! The encrypted link between `anixops-mcp` on a computer and the client on a paired phone (docs/mcp-mobile.md).
//!
//! TLS 1.3 with a self-signed certificate on each side, each side accepting exactly the certificate it paired
//! with: no certificate authority, no name, no plaintext. Inside the link go the frames and messages of
//! `client-ipc`, and only the requests of [`crate::agent::CALLS`]: the phone answers them with the same gate the
//! desktop core uses.
//!
//! - Pairing: the computer listens ([`Pairing`]) and shows a [`PairCode`]; the phone reads it and calls in
//!   ([`join`]). The code carries the computer's certificate fingerprint and a one-time secret.
//! - Afterwards the phone listens ([`PhoneServer`]) while the user keeps it on, and the computer calls in
//!   ([`LinkBackend`]).
//!
//! Every listener refuses a source that is not on a local network, so a port reachable from the internet by
//! mistake answers nobody there.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use client_ipc::{Connection, Message, Role};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring as provider, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, DistinguishedName,
    ServerConfig, ServerConnection, SignatureScheme, StreamOwned,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent::{self, Ask};
use crate::backend::BackendError;

/// The start of every pairing code, with the version of its format.
const CODE_PREFIX: &str = "anxpair1";
/// The request a phone makes to pair.
const PAIR: &str = "link.pair";
/// How long connecting and the handshake, greeting included, may stall.
const HANDSHAKE_PATIENCE: Duration = Duration::from_secs(10);
/// How long the phone keeps an idle link open.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// How many computers may be connected to the phone at once.
const MAX_LINKS: usize = 4;
/// How many wrong attempts end a pairing.
const MAX_ATTEMPTS: u32 = 5;

/// The SHA-256 of a certificate: how one side knows the other.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    fn of(certificate: &[u8]) -> Self {
        let digest = ring::digest::digest(&ring::digest::SHA256, certificate);
        let mut bytes = [0; 32];
        bytes.copy_from_slice(digest.as_ref());
        Self(bytes)
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Fingerprint({self})")
    }
}

impl FromStr for Fingerprint {
    type Err = io::Error;

    fn from_str(text: &str) -> io::Result<Self> {
        let bytes = URL_SAFE_NO_PAD
            .decode(text)
            .ok()
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
            .ok_or_else(|| invalid("not a certificate fingerprint"))?;
        Ok(Self(bytes))
    }
}

/// One side's certificate and private key. The platform that holds it keeps the key where only this user (on a
/// computer) or this app (on a phone) can read it.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    certificate: Vec<u8>,
    key: Vec<u8>,
}

impl Identity {
    pub fn generate() -> io::Result<Self> {
        let key = rcgen::KeyPair::generate().map_err(io::Error::other)?;
        let certificate = rcgen::CertificateParams::new(vec!["anixops".to_string()])
            .and_then(|params| params.self_signed(&key))
            .map_err(io::Error::other)?;
        Ok(Self {
            certificate: certificate.der().to_vec(),
            key: key.serialize_der(),
        })
    }

    /// An identity saved before: the certificate and the PKCS#8 key, both DER.
    pub fn from_der(certificate: Vec<u8>, key: Vec<u8>) -> Self {
        Self { certificate, key }
    }

    pub fn certificate_der(&self) -> &[u8] {
        &self.certificate
    }

    pub fn key_der(&self) -> &[u8] {
        &self.key
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.certificate)
    }

    fn chain(&self) -> Vec<CertificateDer<'static>> {
        vec![CertificateDer::from(self.certificate.clone())]
    }

    fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone()))
    }
}

/// What the computer shows for the phone to read.
#[derive(Clone, PartialEq, Eq)]
pub struct PairCode {
    pub computer: Fingerprint,
    secret: [u8; 16],
    /// Where the computer listens, in the order to try.
    pub addresses: Vec<SocketAddr>,
}

impl fmt::Display for PairCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let addresses: Vec<String> = self.addresses.iter().map(SocketAddr::to_string).collect();
        write!(
            formatter,
            "{CODE_PREFIX}:{}:{}:{}",
            self.computer,
            URL_SAFE_NO_PAD.encode(self.secret),
            addresses.join(",")
        )
    }
}

impl FromStr for PairCode {
    type Err = io::Error;

    fn from_str(text: &str) -> io::Result<Self> {
        let not_a_code = || invalid("not a pairing code of AnixOps Net");
        let mut parts = text.trim().splitn(4, ':');
        if parts.next() != Some(CODE_PREFIX) {
            return Err(not_a_code());
        }
        let computer = parts.next().ok_or_else(not_a_code)?.parse()?;
        let secret = parts
            .next()
            .and_then(|text| URL_SAFE_NO_PAD.decode(text).ok())
            .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
            .ok_or_else(not_a_code)?;
        let addresses = parts
            .next()
            .ok_or_else(not_a_code)?
            .split(',')
            .map(|address| address.parse().map_err(|_| not_a_code()))
            .collect::<io::Result<Vec<SocketAddr>>>()?;
        Ok(Self {
            computer,
            secret,
            addresses,
        })
    }
}

/// Whether `address` is on this machine or a local network: loopback, private (RFC 1918), shared (100.64/10,
/// which mesh networks use too), link-local or IPv6 unique local.
pub fn is_local(address: IpAddr) -> bool {
    fn v4(address: Ipv4Addr) -> bool {
        let [first, second, ..] = address.octets();
        address.is_loopback()
            || address.is_private()
            || address.is_link_local()
            || (first == 100 && (64..128).contains(&second))
    }
    match address {
        IpAddr::V4(address) => v4(address),
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(mapped) => v4(mapped),
            None => {
                let first = address.segments()[0];
                address.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
            }
        },
    }
}

/// Accepts the one certificate with a fingerprint in `known` (any certificate when `known` is `None`, which
/// only pairing uses). The handshake signature is verified in both cases: the other side holds the key of the
/// certificate it shows.
#[derive(Debug)]
struct Pinned {
    known: Option<Vec<Fingerprint>>,
    provider: Arc<CryptoProvider>,
}

impl Pinned {
    fn check(&self, certificate: &CertificateDer<'_>) -> Result<(), rustls::Error> {
        match &self.known {
            Some(known) if !known.contains(&Fingerprint::of(certificate)) => Err(
                rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure),
            ),
            _ => Ok(()),
        }
    }

    fn signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            certificate,
            signed,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// TLS 1.3 is the only version configured, so this is never reached.
fn no_tls12() -> rustls::Error {
    rustls::Error::General("TLS 1.2 is not spoken on this link".to_string())
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.check(end_entity)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(message, certificate, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        self.check(end_entity)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(message, certificate, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

type ServerStream = StreamOwned<ServerConnection, TcpStream>;
type ClientStream = StreamOwned<ClientConnection, TcpStream>;

/// The listening side of a handshake: the stream and the fingerprint of the caller.
fn accept(
    socket: TcpStream,
    identity: &Identity,
    known: Option<Vec<Fingerprint>>,
) -> io::Result<(ServerStream, Fingerprint)> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(HANDSHAKE_PATIENCE))?;
    socket.set_write_timeout(Some(HANDSHAKE_PATIENCE))?;
    let provider = Arc::new(provider::default_provider());
    let verifier = Arc::new(Pinned {
        known,
        provider: Arc::clone(&provider),
    });
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_client_cert_verifier(verifier)
        .with_single_cert(identity.chain(), identity.private_key())
        .map_err(io::Error::other)?;
    let connection = ServerConnection::new(Arc::new(config)).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(connection, socket);
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock)?;
    }
    let caller = stream
        .conn
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|certificate| Fingerprint::of(certificate))
        .ok_or_else(|| invalid("the caller showed no certificate"))?;
    Ok((stream, caller))
}

/// The calling side: connects to `address` and accepts only the certificate `expected`.
fn call(
    address: SocketAddr,
    identity: &Identity,
    expected: Fingerprint,
) -> io::Result<ClientStream> {
    let socket = TcpStream::connect_timeout(&address, HANDSHAKE_PATIENCE)?;
    socket.set_read_timeout(Some(HANDSHAKE_PATIENCE))?;
    socket.set_write_timeout(Some(HANDSHAKE_PATIENCE))?;
    let provider = Arc::new(provider::default_provider());
    let verifier = Arc::new(Pinned {
        known: Some(vec![expected]),
        provider: Arc::clone(&provider),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(identity.chain(), identity.private_key())
        .map_err(io::Error::other)?;
    // The certificate is checked by fingerprint; the name is only what TLS requires to be there.
    let name = ServerName::try_from("anixops").map_err(io::Error::other)?;
    let connection = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(connection, socket);
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock)?;
    }
    Ok(stream)
}

#[derive(Serialize, Deserialize)]
struct PairRequest {
    secret: String,
    /// The phone's name, as the computer lists it.
    name: String,
    /// The port the phone will listen on.
    port: u16,
    /// Further addresses of the phone (its mesh address), besides the one it calls from.
    #[serde(default)]
    addresses: Vec<IpAddr>,
}

#[derive(Serialize, Deserialize)]
struct PairAnswer {
    /// The computer's name, as the phone lists it.
    name: String,
}

/// What a phone tells the computer about itself when it pairs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneInfo {
    pub name: String,
    pub port: u16,
    pub addresses: Vec<IpAddr>,
}

/// A phone the computer has paired with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedPhone {
    pub name: String,
    pub fingerprint: Fingerprint,
    /// Where it listens, in the order to try.
    pub addresses: Vec<SocketAddr>,
}

/// A computer the phone has paired with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedComputer {
    pub name: String,
    pub fingerprint: Fingerprint,
}

/// The computer waiting for a phone to read its code.
pub struct Pairing {
    listener: TcpListener,
    identity: Identity,
    code: PairCode,
}

impl Pairing {
    /// `addresses` are the computer's local addresses the phone may reach it at; `listener` is bound already.
    pub fn new(
        listener: TcpListener,
        identity: Identity,
        addresses: Vec<IpAddr>,
    ) -> io::Result<Self> {
        let port = listener.local_addr()?.port();
        let mut secret = [0; 16];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| io::Error::other("no random numbers from the system"))?;
        let code = PairCode {
            computer: identity.fingerprint(),
            secret,
            addresses: addresses
                .into_iter()
                .map(|address| SocketAddr::new(address, port))
                .collect(),
        };
        Ok(Self {
            listener,
            identity,
            code,
        })
    }

    pub fn code(&self) -> &PairCode {
        &self.code
    }

    /// Waits until a phone presents the code's secret, for at most `patience`. The secret is good once: this
    /// consumes the pairing. After [`MAX_ATTEMPTS`] wrong attempts it gives up.
    pub fn wait(self, computer_name: &str, patience: Duration) -> io::Result<PairedPhone> {
        self.listener.set_nonblocking(true)?;
        let until = Instant::now() + patience;
        let mut wrong = 0;
        while Instant::now() < until {
            let (socket, from) = match self.listener.accept() {
                Ok(accepted) => accepted,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
                Err(error) => return Err(error),
            };
            if !is_local(from.ip()) {
                continue;
            }
            match self.pair(socket, from.ip(), computer_name) {
                Ok(phone) => return Ok(phone),
                Err(_) => wrong += 1,
            }
            if wrong >= MAX_ATTEMPTS {
                return Err(invalid("too many wrong pairing attempts"));
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no phone paired in time",
        ))
    }

    fn pair(&self, socket: TcpStream, from: IpAddr, name: &str) -> io::Result<PairedPhone> {
        let (stream, fingerprint) = accept(socket, &self.identity, None)?;
        let mut connection = Framed::new(stream);
        let Some(Message::Request(request)) = connection.receive()? else {
            return Err(invalid("not a pairing request"));
        };
        if request.command != PAIR {
            return Err(invalid("not a pairing request"));
        }
        let args: PairRequest =
            serde_json::from_value(request.args).map_err(|_| invalid("not a pairing request"))?;
        let secret = URL_SAFE_NO_PAD.decode(&args.secret).unwrap_or_default();
        if !same(&secret, &self.code.secret) {
            connection.send(&Message::answer(
                request.id,
                Err("This pairing code is not valid.".to_string()),
            ))?;
            return Err(invalid("wrong pairing secret"));
        }
        connection.send(&Message::answer(
            request.id,
            Ok(json!(PairAnswer {
                name: name.to_string()
            })),
        ))?;
        let addresses = std::iter::once(from)
            .chain(args.addresses.into_iter().filter(|other| *other != from))
            .filter(|address| is_local(*address))
            .map(|address| SocketAddr::new(address, args.port))
            .collect();
        Ok(PairedPhone {
            name: args.name,
            fingerprint,
            addresses,
        })
    }
}

/// Equality that takes the same time wherever the two differ.
fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0, |differs, (a, b)| differs | (a ^ b))
            == 0
}

/// The phone's side of pairing: calls the computer named by `code` and presents its secret.
pub fn join(code: &PairCode, identity: &Identity, phone: &PhoneInfo) -> io::Result<PairedComputer> {
    let mut last = invalid("the code names no address");
    for address in &code.addresses {
        let stream = match call(*address, identity, code.computer) {
            Ok(stream) => stream,
            Err(error) => {
                last = error;
                continue;
            }
        };
        let mut connection = Framed::new(stream);
        connection.send(&Message::request(
            1,
            PAIR,
            json!(PairRequest {
                secret: URL_SAFE_NO_PAD.encode(code.secret),
                name: phone.name.clone(),
                port: phone.port,
                addresses: phone.addresses.clone(),
            }),
        ))?;
        let Some(Message::Response(response)) = connection.receive()? else {
            return Err(invalid("the computer did not answer"));
        };
        let answer: PairAnswer = serde_json::from_value(response.into_result().map_err(invalid)?)
            .map_err(|_| invalid("cannot read the computer's answer"))?;
        return Ok(PairedComputer {
            name: answer.name,
            fingerprint: code.computer,
        });
    }
    Err(last)
}

/// `client-ipc` messages over one stream, read and written in turn (a TLS stream cannot be split, and this
/// link carries one request at a time).
struct Framed<S>(S);

impl<S: Read + Write> Framed<S> {
    fn new(stream: S) -> Self {
        Self(stream)
    }

    fn send(&mut self, message: &Message) -> io::Result<()> {
        Connection::new(io::empty(), &mut self.0).send(message)
    }

    fn receive(&mut self) -> io::Result<Option<Message>> {
        Connection::new(&mut self.0, io::sink()).receive()
    }

    fn greet(&mut self, role: Role, version: &str, expected: Role) -> io::Result<()> {
        self.send(&Message::Hello(client_ipc::Hello {
            protocol: client_ipc::PROTOCOL,
            role,
            version: version.to_string(),
        }))?;
        match self.receive()? {
            Some(Message::Hello(hello))
                if hello.protocol == client_ipc::PROTOCOL && hello.role == expected =>
            {
                Ok(())
            }
            _ => Err(invalid(
                "the other side does not speak this version of the link",
            )),
        }
    }
}

/// Answers one request of a paired computer: the phone client's gate for AI tools.
pub type Gate = dyn Fn(&str, Value) -> Result<Value, String> + Send + Sync;
/// The fingerprints of the computers paired now. Asked at each connection and each request, so removing a
/// computer cuts it off at once.
pub type Paired = dyn Fn() -> Vec<Fingerprint> + Send + Sync;

struct Shared {
    identity: Identity,
    version: String,
    paired: Box<Paired>,
    gate: Box<Gate>,
    stopped: AtomicBool,
    /// The open links, by number, so that stopping can close them.
    links: Mutex<Vec<(u64, TcpStream)>>,
    next: AtomicU64,
}

/// The phone listening for its paired computers, until dropped.
pub struct PhoneServer {
    shared: Arc<Shared>,
    address: SocketAddr,
}

impl PhoneServer {
    pub fn start(
        listener: TcpListener,
        identity: Identity,
        version: impl Into<String>,
        paired: Box<Paired>,
        gate: Box<Gate>,
    ) -> io::Result<Self> {
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            identity,
            version: version.into(),
            paired,
            gate,
            stopped: AtomicBool::new(false),
            links: Mutex::new(Vec::new()),
            next: AtomicU64::new(0),
        });
        let listening = Arc::clone(&shared);
        thread::Builder::new()
            .name("mcp-link".to_string())
            .spawn(move || listen(listener, listening))?;
        Ok(Self { shared, address })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }
}

impl Drop for PhoneServer {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        for (_, link) in lock(&self.shared.links).drain(..) {
            let _ = link.shutdown(std::net::Shutdown::Both);
        }
        // Wakes the listening thread, which then sees the flag and closes the port.
        let mut wake = self.address;
        if wake.ip().is_unspecified() {
            wake.set_ip(match wake.ip() {
                IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
                IpAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
            });
        }
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(1));
    }
}

fn listen(listener: TcpListener, shared: Arc<Shared>) {
    for socket in listener.incoming() {
        if shared.stopped.load(Ordering::SeqCst) {
            return;
        }
        let Ok(socket) = socket else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        if !socket.peer_addr().is_ok_and(|from| is_local(from.ip())) {
            continue;
        }
        let number = shared.next.fetch_add(1, Ordering::Relaxed);
        {
            let mut links = lock(&shared.links);
            let Ok(handle) = socket.try_clone() else {
                continue;
            };
            if links.len() >= MAX_LINKS {
                continue;
            }
            links.push((number, handle));
        }
        let serving = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("mcp-link-peer".to_string())
            .spawn(move || {
                // A refused or broken link just closes: there is nobody to tell.
                let _ = serve(socket, &serving);
                lock(&serving.links).retain(|(other, _)| *other != number);
            });
        if spawned.is_err() {
            lock(&shared.links).retain(|(other, _)| *other != number);
        }
    }
}

fn serve(socket: TcpStream, shared: &Shared) -> io::Result<()> {
    let (stream, caller) = accept(socket, &shared.identity, Some((shared.paired)()))?;
    let mut connection = Framed::new(stream);
    connection.greet(Role::Core, &shared.version, Role::Agent)?;
    connection.0.sock.set_read_timeout(Some(IDLE))?;
    while let Some(message) = connection.receive()? {
        let Message::Request(request) = message else {
            return Err(invalid("not a request"));
        };
        if shared.stopped.load(Ordering::SeqCst) || !(shared.paired)().contains(&caller) {
            return Ok(());
        }
        let answer = if agent::CALLS.contains(&request.command.as_str()) {
            (shared.gate)(&request.command, request.args)
        } else {
            Err(format!(
                "{} is not a request of an AI tool",
                request.command
            ))
        };
        connection.send(&Message::answer(request.id, answer))?;
    }
    Ok(())
}

/// A paired phone as a [`crate::Backend`], for `anixops-mcp` on the computer. One link is kept open and made
/// again when the phone closed it.
pub struct LinkBackend {
    identity: Identity,
    version: String,
    phone: PairedPhone,
    link: Mutex<Option<Framed<ClientStream>>>,
    next: AtomicU64,
}

impl LinkBackend {
    pub fn new(identity: Identity, version: impl Into<String>, phone: PairedPhone) -> Self {
        Self {
            identity,
            version: version.into(),
            phone,
            link: Mutex::new(None),
            next: AtomicU64::new(1),
        }
    }

    fn connect(&self) -> Result<Framed<ClientStream>, BackendError> {
        for address in &self.phone.addresses {
            let Ok(stream) = call(*address, &self.identity, self.phone.fingerprint) else {
                continue;
            };
            let mut connection = Framed::new(stream);
            if connection
                .greet(Role::Agent, &self.version, Role::Core)
                .is_ok()
            {
                return Ok(connection);
            }
        }
        Err(BackendError::Unavailable)
    }

    fn exchange(
        &self,
        connection: &mut Framed<ClientStream>,
        command: &str,
        args: Value,
        patience: Duration,
    ) -> io::Result<Result<Value, String>> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        connection.0.sock.set_read_timeout(Some(patience))?;
        connection.send(&Message::request(id, command, args))?;
        match connection.receive()? {
            Some(Message::Response(response)) if response.id == id => Ok(response.into_result()),
            _ => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the phone closed the link",
            )),
        }
    }
}

impl Ask for LinkBackend {
    fn ask_value(
        &self,
        command: &str,
        args: Value,
        patience: Duration,
        tries: u32,
    ) -> Result<Value, BackendError> {
        let mut kept = lock(&self.link);
        for _ in 0..tries {
            let mut connection = match kept.take() {
                Some(connection) => connection,
                None => self.connect()?,
            };
            match self.exchange(&mut connection, command, args.clone(), patience) {
                Ok(answer) => {
                    *kept = Some(connection);
                    return answer.map_err(agent::error_from_core);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(BackendError::Failed(
                        "The phone did not answer in time.".to_string(),
                    ))
                }
                // The link broke since the last request: ask again on a new one.
                Err(_) => {}
            }
        }
        Err(BackendError::Unavailable)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
