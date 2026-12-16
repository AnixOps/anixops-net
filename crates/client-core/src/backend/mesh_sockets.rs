//! The socket binding of the engine for the mesh alone (Linux and Windows): who owns the process-wide socket
//! protector, and when the engine installs none.
//!
//! The protector ([`engine_embedded::protect`]) is one slot for the whole process: every socket any embedded engine
//! opens passes through it. The engine for the mesh alone pins its own peer sockets to the machine's physical
//! interface so that they never loop into its adapter. While a local proxy runs beside it (1.4 coexistence) that pin
//! must not exist: the proxy's engine lives in the same process, and its direct connections to a mesh member would be
//! pinned to the physical interface instead of following the routing table to the adapter. Starting or stopping the
//! adapter must not replace the socket binding policy of proxy connections (core `mesh-module.md`, 桌面本地代理与组网共存).
//! So beside a local proxy the engine installs no protector: its adapter never carries a default route, so its own
//! sockets follow the routing table correctly (the routes it carries are the joined networks' own subnets).
//!
//! A [`Binding`] is the engine's claim on the slot. It never clears a protector it did not install: every installer
//! in this client ([`Binding`], and the proxy's TUN device in `tun_helper`) goes through [`install`] / [`release`],
//! which hand out tokens, and a release only clears the slot while its token is still the current one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use engine_embedded::protect::{set_socket_protector, SocketProtector};

/// The token of the protector installed through [`install`]; 0 while none is (or a foreign one is).
static CURRENT: AtomicU64 = AtomicU64::new(0);
static NEXT: AtomicU64 = AtomicU64::new(1);

/// Held across the two steps of [`install`] and of [`release`] (the token and the slot), so that a pair of them from
/// two threads (the supervisor stopping the mesh engine, the proxy's TUN device opening) cannot interleave and leave
/// the slot without the protector the last installer put there.
static SLOT: Mutex<()> = Mutex::new(());

/// Installs `protector` as the process-wide one and returns the token that releases it.
pub(super) fn install(protector: Arc<dyn SocketProtector>) -> u64 {
    let _slot = SLOT.lock().unwrap_or_else(PoisonError::into_inner);
    let token = NEXT.fetch_add(1, Ordering::AcqRel);
    CURRENT.store(token, Ordering::Release);
    set_socket_protector(Some(protector));
    token
}

/// Removes the protector `token` installed. A protector another installer put in its place stays, and so does one
/// that was never this token's: answers whether the slot was cleared.
pub(super) fn release(token: u64) -> bool {
    let _slot = SLOT.lock().unwrap_or_else(PoisonError::into_inner);
    if CURRENT
        .compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        set_socket_protector(None);
        true
    } else {
        false
    }
}

/// The mesh engine's claim on the socket protector.
pub(super) struct Binding {
    protector: Arc<dyn SocketProtector>,
    token: Option<u64>,
}

impl Binding {
    /// Holds `protector` for the engine: installed unless a local proxy runs beside it (`beside_proxy`).
    pub(super) fn new(protector: Arc<dyn SocketProtector>, beside_proxy: bool) -> Self {
        let mut binding = Self {
            protector,
            token: None,
        };
        binding.set_beside_proxy(beside_proxy);
        binding
    }

    /// A local proxy came or went beside the running engine: the protector goes with it, and comes back (a new
    /// socket generation, so long-lived sockets are made again) when the proxy is gone.
    pub(super) fn set_beside_proxy(&mut self, beside_proxy: bool) {
        if beside_proxy {
            self.release();
        } else if self.token.is_none() {
            self.token = Some(install(self.protector.clone()));
        }
    }

    /// Whether this engine's protector is the one installed now.
    #[cfg(test)]
    pub(super) fn installed(&self) -> bool {
        self.token
            .is_some_and(|token| CURRENT.load(Ordering::Acquire) == token)
    }

    /// Gives the slot up, if it is still this engine's.
    pub(super) fn release(&mut self) {
        if let Some(token) = self.token.take() {
            release(token);
        }
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_embedded::protect::{protect_socket, socket_protector_installed, RawSocketHandle};
    use std::net::SocketAddr;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;

    /// The protector is process-wide: these tests run one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn counting(counter: &Arc<AtomicUsize>) -> Arc<dyn SocketProtector> {
        let counter = counter.clone();
        Arc::new(move |_: RawSocketHandle, _: SocketAddr| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    /// A member of the mesh's subnet (documentation range): not loopback, so it reaches the protector.
    fn member() -> SocketAddr {
        "192.0.2.10:443".parse().unwrap()
    }

    fn connect(counter: &Arc<AtomicUsize>) -> usize {
        let before = counter.load(Ordering::SeqCst);
        protect_socket(RawSocketHandle::default(), member()).unwrap();
        counter.load(Ordering::SeqCst) - before
    }

    #[test]
    fn beside_a_local_proxy_no_protector_is_installed() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let counter = Arc::new(AtomicUsize::new(0));
        let binding = Binding::new(counting(&counter), true);
        assert!(!binding.installed());
        assert!(!socket_protector_installed());
        // A proxied direct connection to a mesh member is not pinned to the physical interface.
        assert_eq!(connect(&counter), 0);
    }

    #[test]
    fn the_mesh_alone_pins_its_sockets_and_stop_releases_them() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let counter = Arc::new(AtomicUsize::new(0));
        let mut binding = Binding::new(counting(&counter), false);
        assert!(binding.installed());
        assert_eq!(connect(&counter), 1);
        binding.release();
        assert!(!socket_protector_installed());
        assert_eq!(connect(&counter), 0);
    }

    #[test]
    fn a_proxy_that_comes_and_goes_takes_the_protector_away_and_back() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let counter = Arc::new(AtomicUsize::new(0));
        let mut binding = Binding::new(counting(&counter), false);
        binding.set_beside_proxy(true);
        assert_eq!(connect(&counter), 0);
        binding.set_beside_proxy(false);
        assert_eq!(connect(&counter), 1);
        drop(binding);
        assert!(!socket_protector_installed());
    }

    #[test]
    fn stopping_never_clears_a_protector_the_engine_did_not_install() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let ours = Arc::new(AtomicUsize::new(0));
        let foreign = Arc::new(AtomicUsize::new(0));
        let mut binding = Binding::new(counting(&ours), false);
        // Another installer (the proxy's TUN device) replaces the slot.
        let foreign_token = install(counting(&foreign));
        binding.release();
        assert!(socket_protector_installed());
        assert_eq!(connect(&foreign), 1);
        assert_eq!(ours.load(Ordering::SeqCst), 0);
        // An engine that installed nothing (beside a proxy) leaves it alone too, on release and on drop.
        let mut beside = Binding::new(counting(&ours), true);
        beside.set_beside_proxy(true);
        drop(beside);
        assert!(socket_protector_installed());
        assert!(release(foreign_token));
        assert!(!socket_protector_installed());
    }

    #[test]
    fn concurrent_installs_and_releases_leave_the_last_installed_protector() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let counter = Arc::new(AtomicUsize::new(0));
        for _ in 0..200 {
            let first = install(counting(&counter));
            let racing = {
                let counter = counter.clone();
                std::thread::spawn(move || install(counting(&counter)))
            };
            let released = std::thread::spawn(move || release(first));
            let second = racing.join().unwrap();
            released.join().unwrap();
            // Whatever the order, the slot and the token agree: the protector of the last installed token is in
            // place, and releasing it clears the slot.
            assert_eq!(CURRENT.load(Ordering::Acquire), second);
            assert!(socket_protector_installed());
            release(second);
            assert!(!socket_protector_installed());
        }
    }
}
