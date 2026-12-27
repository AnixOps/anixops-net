//! Sends the probes of [`super::packet`] to the hosts of one range. A host is online when it answers an echo or a
//! NetBIOS node status request; a TCP connection proves nothing (a gateway's TCP proxy accepts any of them). Names
//! come from NetBIOS and from the reverse DNS of the range's first host, the usual address of the LAN's router.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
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
/// How long one round of name questions is waited for; there are two rounds.
const DNS_WAIT: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(20);
const NETBIOS_PORT: u16 = 137;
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

/// Gives every datagram waiting on `socket` to `take`.
fn drain(socket: &UdpSocket, mut take: impl FnMut(SocketAddr, &[u8])) {
    let mut buffer = [0u8; 2048];
    // Windows reports an unreachable port as an error of a later receive: those are passed over, not for ever.
    let mut errors = 0;
    loop {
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

/// Probes `hosts`, telling `progress` how many have been probed; `resolver` is asked their names.
pub fn run(
    hosts: &[Ipv4Addr],
    resolver: Ipv4Addr,
    mut progress: impl FnMut(usize),
) -> Result<Answers, &'static str> {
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
    for (address, name) in reverse_names(&answers, resolver)? {
        // The router's name (from DHCP) keeps the device's own spelling; NetBIOS upper-cases it.
        answers.insert(address, Some(name));
    }
    Ok(answers)
}

fn reverse_names(
    online: &Answers,
    resolver: Ipv4Addr,
) -> Result<BTreeMap<Ipv4Addr, String>, &'static str> {
    let asked: Vec<Ipv4Addr> = online.keys().copied().collect();
    let mut names = BTreeMap::new();
    if asked.is_empty() {
        return Ok(names);
    }
    let socket = socket()?;
    for _ in 0..2 {
        for batch in asked.chunks(BATCH) {
            for address in batch {
                if !names.contains_key(address) {
                    // The identifier is the place in the list, which fits: a range has at most 1022 hosts.
                    let id = asked.partition_point(|known| known < address) as u16;
                    let _ = socket.send_to(&packet::ptr_query(id, *address), (resolver, DNS_PORT));
                }
            }
            thread::sleep(POLL);
            take_names(&socket, resolver, &asked, &mut names);
        }
        let until = Instant::now() + DNS_WAIT;
        while Instant::now() < until && names.len() < asked.len() {
            thread::sleep(POLL);
            take_names(&socket, resolver, &asked, &mut names);
        }
        // A resolver that names nothing is not asked again.
        if names.is_empty() {
            break;
        }
    }
    Ok(names)
}

fn take_names(
    socket: &UdpSocket,
    resolver: Ipv4Addr,
    asked: &[Ipv4Addr],
    names: &mut BTreeMap<Ipv4Addr, String>,
) {
    drain(socket, |from, datagram| {
        if from != SocketAddr::from((resolver, DNS_PORT)) || datagram.len() < 2 {
            return;
        }
        let id = u16::from_be_bytes([datagram[0], datagram[1]]);
        if let Some(address) = asked.get(usize::from(id)) {
            if let Some(name) = packet::ptr_name(id, *address, datagram) {
                names.insert(*address, name);
            }
        }
    });
}

/// The payload of this process's echo requests.
#[cfg(any(target_os = "linux", target_os = "android", windows))]
const PAYLOAD: &[u8; 16] = b"anixops-net-scan";

/// ICMP echo from a datagram socket, which needs no privilege where `net.ipv4.ping_group_range` allows it, else from
/// a raw one (the daemon has `CAP_NET_RAW`).
#[cfg(any(target_os = "linux", target_os = "android"))]
mod ping {
    use std::net::{IpAddr, Ipv4Addr, UdpSocket};
    use std::os::fd::{FromRawFd, OwnedFd};

    use super::{drain, packet, PAYLOAD};

    pub struct Pinger {
        socket: UdpSocket,
        sequence: u16,
    }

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
#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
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
