//! Sends the probes of [`super::packet`] to the hosts of one range. A host is online when it answers an echo or a
//! NetBIOS node status request; a TCP connection proves nothing (a gateway's TCP proxy accepts any of them). Names
//! come from NetBIOS and from the reverse DNS of the range's first host, the usual address of the LAN's router. That
//! is asked over TCP: the proxy's engine takes every UDP packet to port 53 and sends it to its own upstream
//! resolver, which would tell that resolver which private addresses are in use.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

use super::packet;

/// Hosts probed at once, and how long until the next ones. The kernel carries at most 64 echoes through the mesh
/// at a time, each for up to 4 seconds; these two keep the scan under that.
const BATCH: usize = 15;
const INTERVAL: Duration = Duration::from_millis(1100);
/// Waited after the last batch: the longest an echo through the mesh takes.
const TAIL: Duration = Duration::from_millis(4500);
/// The most the echo and node status probes take (a /22 needs about 80 seconds).
const TOTAL: Duration = Duration::from_secs(100);
/// The name questions, all on one TCP connection: how long it may take to open, to give one answer and to give them
/// all, and the longest answer that is read.
const DNS_CONNECT: Duration = Duration::from_secs(3);
const DNS_READ: Duration = Duration::from_secs(2);
const DNS_TOTAL: Duration = Duration::from_secs(20);
const DNS_ANSWER: usize = 4096;
const POLL: Duration = Duration::from_millis(20);
const NETBIOS_PORT: u16 = 137;
/// Queries sent on one connection: dnsmasq, the usual router resolver, closes it after 100.
const DNS_PER_CONNECTION: usize = 90;
const DNS_PORT: u16 = 53;

/// The hosts that answered, each with the name it has, when one was learnt.
pub type Answers = BTreeMap<Ipv4Addr, Option<String>>;

/// The address packets to `target` leave from, `None` with no route to it.
pub fn source_for(target: Ipv4Addr) -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((target, NETBIOS_PORT)).ok()?;
    socket.local_addr().ok().map(|address| address.ip())
}

fn socket() -> Result<UdpSocket, &'static str> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|_| "failed")?;
    socket.set_nonblocking(true).map_err(|_| "failed")?;
    Ok(socket)
}

/// The most datagrams one [`drain`] takes, so that a flood cannot keep it from returning.
const PER_DRAIN: usize = 256;

/// Gives the datagrams waiting on `socket` to `take`, at most [`PER_DRAIN`] of them.
fn drain(socket: &UdpSocket, mut take: impl FnMut(SocketAddr, &[u8])) {
    let mut buffer = [0u8; 2048];
    // Windows reports an unreachable port as an error of a later receive: those are passed over, not for ever.
    let mut errors = 0;
    for _ in 0..PER_DRAIN {
        match socket.recv_from(&mut buffer) {
            Ok((length, from)) => take(from, &buffer[..length]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => return,
            Err(_) => {
                errors += 1;
                if errors > 64 {
                    return;
                }
            }
        }
    }
}

struct Listening<'a> {
    hosts: BTreeSet<Ipv4Addr>,
    pinger: ping::Pinger,
    netbios: &'a UdpSocket,
    answers: Answers,
}

impl Listening<'_> {
    /// Takes what arrives until `until`.
    fn until(&mut self, until: Instant) {
        loop {
            for address in self.pinger.replies() {
                if self.hosts.contains(&address) {
                    self.answers.entry(address).or_default();
                }
            }
            let (hosts, answers) = (&self.hosts, &mut self.answers);
            drain(self.netbios, |from, datagram| {
                let IpAddr::V4(address) = from.ip() else {
                    return;
                };
                if from.port() != NETBIOS_PORT || !hosts.contains(&address) {
                    return;
                }
                if let Some(name) = packet::node_status_name(datagram) {
                    let known = answers.entry(address).or_default();
                    if known.is_none() {
                        *known = name;
                    }
                }
            });
            if Instant::now() >= until {
                return;
            }
            thread::sleep(POLL);
        }
    }
}

/// Probes `hosts`, telling `progress` how many have been probed; the first of them is asked their names. `allow` is
/// asked before anything is sent to an address, and its refusal ends the scan.
pub fn run(
    hosts: &[Ipv4Addr],
    mut allow: impl FnMut(Ipv4Addr) -> Result<(), &'static str>,
    mut progress: impl FnMut(usize),
) -> Result<Answers, &'static str> {
    let resolver = *hosts.first().ok_or("failed")?;
    let pinger = ping::Pinger::open().ok_or("icmp_unavailable")?;
    let netbios = socket()?;
    let mut listening = Listening {
        hosts: hosts.iter().copied().collect(),
        pinger,
        netbios: &netbios,
        answers: Answers::new(),
    };
    let deadline = Instant::now() + TOTAL;
    let mut sent = 0;
    for batch in hosts.chunks(BATCH) {
        if Instant::now() >= deadline {
            break;
        }
        for (index, host) in batch.iter().enumerate() {
            allow(*host)?;
            listening.pinger.send(*host);
            let request = packet::node_status_request((sent + index) as u16);
            // A host with no route or a closed port is simply one that does not answer.
            let _ = netbios.send_to(&request, (*host, NETBIOS_PORT));
        }
        sent += batch.len();
        listening.until(Instant::now() + INTERVAL);
        progress(sent);
    }
    listening.until(Instant::now() + TAIL);
    let mut answers = listening.answers;
    for (address, name) in reverse_names(&answers, resolver, allow)? {
        // The router's name (from DHCP) keeps the device's own spelling; NetBIOS upper-cases it.
        answers.insert(address, Some(name));
    }
    Ok(answers)
}

/// The names `resolver` has for the hosts that answered; none when it takes no TCP connection. It stops at the first
/// answer that does not come.
fn reverse_names(
    online: &Answers,
    resolver: Ipv4Addr,
    mut allow: impl FnMut(Ipv4Addr) -> Result<(), &'static str>,
) -> Result<BTreeMap<Ipv4Addr, String>, &'static str> {
    let mut names = BTreeMap::new();
    if online.is_empty() {
        return Ok(names);
    }
    let server = SocketAddr::from((resolver, DNS_PORT));
    let deadline = Instant::now() + DNS_TOTAL;
    // The identifier is the place in the list, which fits: a range has at most 1022 hosts.
    let asked: Vec<(u16, Ipv4Addr)> = (0u16..).zip(online.keys().copied()).collect();
    for batch in asked.chunks(DNS_PER_CONNECTION) {
        if Instant::now() >= deadline {
            break;
        }
        allow(resolver)?;
        let Ok(mut stream) = TcpStream::connect_timeout(&server, DNS_CONNECT) else {
            break;
        };
        if stream.set_read_timeout(Some(DNS_READ)).is_err()
            || stream.set_write_timeout(Some(DNS_READ)).is_err()
        {
            break;
        }
        for &(id, address) in batch {
            if Instant::now() >= deadline {
                break;
            }
            allow(resolver)?;
            let query = packet::tcp_frame(&packet::ptr_query(id, address));
            if stream.write_all(&query).is_err() {
                return Ok(names);
            }
            let Some(answer) = packet::read_tcp_frame(&mut stream, DNS_ANSWER, deadline) else {
                return Ok(names);
            };
            if let Some(name) = packet::ptr_name(id, address, &answer) {
                names.insert(address, name);
            }
        }
    }
    Ok(names)
}

/// The payload of this process's echo requests.
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
))]
const PAYLOAD: &[u8; 16] = b"anixops-net-scan";

/// ICMP echo from a datagram socket, which needs no privilege on Apple systems and where Linux's
/// `net.ipv4.ping_group_range` allows it, else from a raw one (the Linux daemon has `CAP_NET_RAW`).
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
mod ping {
    use std::net::{IpAddr, Ipv4Addr, UdpSocket};
    use std::os::fd::{FromRawFd, OwnedFd};

    use super::{drain, packet, PAYLOAD};

    pub struct Pinger {
        socket: UdpSocket,
        sequence: u16,
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn open_socket(kind: libc::c_int) -> Option<UdpSocket> {
        let flags = libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
        // SAFETY: plain `socket(2)`; the descriptor is owned right below.
        let raw = unsafe { libc::socket(libc::AF_INET, kind | flags, libc::IPPROTO_ICMP) };
        if raw < 0 {
            return None;
        }
        // SAFETY: `raw` is a new open descriptor nothing else owns. `UdpSocket` only sends and receives datagrams
        // on it, which an ICMP socket does the same way.
        Some(UdpSocket::from(unsafe { OwnedFd::from_raw_fd(raw) }))
    }

    /// As above; Apple's `socket(2)` takes no flags, so they are set afterwards.
    #[cfg(target_vendor = "apple")]
    fn open_socket(kind: libc::c_int) -> Option<UdpSocket> {
        // SAFETY: plain `socket(2)`; the descriptor is owned right below.
        let raw = unsafe { libc::socket(libc::AF_INET, kind, libc::IPPROTO_ICMP) };
        if raw < 0 {
            return None;
        }
        // SAFETY: `raw` is a new open descriptor nothing else owns; it carries datagrams, as above.
        let socket = UdpSocket::from(unsafe { OwnedFd::from_raw_fd(raw) });
        // SAFETY: `fcntl(2)` on the open descriptor, with no pointer.
        unsafe { libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC) };
        socket.set_nonblocking(true).ok()?;
        Some(socket)
    }

    impl Pinger {
        pub fn open() -> Option<Self> {
            let socket = open_socket(libc::SOCK_DGRAM).or_else(|| open_socket(libc::SOCK_RAW))?;
            Some(Self {
                socket,
                sequence: 0,
            })
        }

        pub fn send(&mut self, address: Ipv4Addr) {
            self.sequence = self.sequence.wrapping_add(1);
            let id = std::process::id() as u16;
            let request = packet::echo_request(id, self.sequence, PAYLOAD);
            let _ = self.socket.send_to(&request, (address, 0));
        }

        pub fn replies(&mut self) -> Vec<Ipv4Addr> {
            let mut replies = Vec::new();
            drain(&self.socket, |from, datagram| {
                if let IpAddr::V4(address) = from.ip() {
                    if packet::is_echo_reply(datagram, PAYLOAD) {
                        replies.push(address);
                    }
                }
            });
            replies
        }
    }
}

/// ICMP echo through the IP helper (`IcmpSendEcho`), one short-lived thread for each host since the call blocks.
#[cfg(windows)]
mod ping {
    use std::net::Ipv4Addr;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::thread;

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    };

    use super::PAYLOAD;

    const TIMEOUT_MS: u32 = 4000;

    /// The handle of an echo session, closed when dropped.
    struct Session(HANDLE);

    impl Session {
        fn open() -> Option<Self> {
            // SAFETY: no arguments.
            let handle = unsafe { IcmpCreateFile() };
            (handle as isize != -1 && !handle.is_null()).then(|| Self(handle))
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: the handle came from `IcmpCreateFile` and is closed once.
            unsafe { IcmpCloseHandle(self.0) };
        }
    }

    fn echo(address: Ipv4Addr) -> bool {
        let Some(session) = Session::open() else {
            return false;
        };
        // 8-byte aligned, with room for the reply, the data and the error information the call appends.
        let mut reply = [0u64; 64];
        let size = std::mem::size_of_val(&reply) as u32;
        // SAFETY: the buffers live for the call with the lengths passed.
        let count = unsafe {
            IcmpSendEcho(
                session.0,
                u32::from_ne_bytes(address.octets()),
                PAYLOAD.as_ptr().cast(),
                PAYLOAD.len() as u16,
                std::ptr::null(),
                reply.as_mut_ptr().cast(),
                size,
                TIMEOUT_MS,
            )
        };
        // `ICMP_ECHO_REPLY` starts with the replying address and the status; 0 is `IP_SUCCESS`.
        let head = reply[0].to_ne_bytes();
        count > 0 && head[..4] == address.octets() && head[4..] == [0; 4]
    }

    pub struct Pinger {
        sender: Sender<Ipv4Addr>,
        receiver: Receiver<Ipv4Addr>,
    }

    impl Pinger {
        pub fn open() -> Option<Self> {
            Session::open()?;
            let (sender, receiver) = channel();
            Some(Self { sender, receiver })
        }

        pub fn send(&mut self, address: Ipv4Addr) {
            let sender = self.sender.clone();
            let _ = thread::Builder::new()
                .stack_size(128 * 1024)
                .spawn(move || {
                    if echo(address) {
                        let _ = sender.send(address);
                    }
                });
        }

        pub fn replies(&mut self) -> Vec<Ipv4Addr> {
            self.receiver.try_iter().collect()
        }
    }
}

/// No scan on other systems.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
mod ping {
    use std::net::Ipv4Addr;

    /// Never made: [`Pinger::open`] has nothing to open.
    #[allow(dead_code)]
    pub struct Pinger;

    impl Pinger {
        pub fn open() -> Option<Self> {
            None
        }

        pub fn send(&mut self, _address: Ipv4Addr) {}

        pub fn replies(&mut self) -> Vec<Ipv4Addr> {
            Vec::new()
        }
    }
}
