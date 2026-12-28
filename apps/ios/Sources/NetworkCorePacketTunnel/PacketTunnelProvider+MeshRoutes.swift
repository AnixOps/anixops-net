import Foundation
import NetworkCoreBridge
import NetworkExtension

/// Follows the engine's mesh scope while the tunnel runs: the mesh-only tunnel, and the mesh beside the macOS system
/// proxy (docs/architecture/mesh-client.md「桌面代理与组网共存」).
extension PacketTunnelProvider {
    /// How often a mesh-only tunnel reads the engine's routes, and the least time between two applications of them
    /// (mesh-status.md, R23: 2 s, at least 1 s apart).
    static let meshRoutesInterval: DispatchTimeInterval = .seconds(2)
    static let meshRoutesSpacing: TimeInterval = 1

    /// Reads `mesh_status` every `meshRoutesInterval` and, when `tunnel.routesVersion` changed, applies the routes and
    /// the internal domain names' DNS as the tunnel's network settings, at least `meshRoutesSpacing` apart.
    func watchMeshRoutes(
        _ session: EmbeddedRuntimeSession,
        incarnation: TunnelSettingsWriter.Incarnation,
        remoteAddress: String?,
        besideProxy: MeshBesideProxy? = nil
    ) {
        meshRoutesTimer?.cancel()
        var applied: MeshTunnel?
        var rejected: MeshTunnel?
        var appliedAt = Date.distantPast
        var retryAt = Date.distantPast
        var applying = false
        // The whole settings object for a mesh snapshot: beside the system proxy it keeps the proxy and takes only the
        // mesh's exact routes and DNS; alone it is the mesh-only tunnel.
        func settings(for tunnel: MeshTunnel) -> NEPacketTunnelNetworkSettings? {
            Self.networkSettings(
                MeshTunnel.interface(tunnel, base: besideProxy?.base ?? .proxy),
                remoteAddress: IPAddressText.tunnelRemoteAddress(for: remoteAddress),
                routesTraffic: besideProxy == nil,
                proxy: besideProxy?.proxy,
                matchDomains: tunnel.matchDomains,
                carriesMesh: besideProxy != nil
            )
        }
        // The inbound guard stands before the first mesh route is written, and is made when it is first needed.
        // Only macOS runs the mesh beside the system proxy; on iOS `besideProxy` is always nil and there is no guard.
        func inboundGuard(_ session: EmbeddedRuntimeSession) -> MeshInboundGuard? {
            #if os(macOS)
            if let existing = session.meshIngress.inboundGuard { return existing }
            guard let besideProxy,
                  let made = MeshInboundGuard(localAddresses: besideProxy.base.addresses, protectedPorts: [besideProxy.proxy.port])
            else { return nil }
            session.meshIngress.inboundGuard = made
            return made
            #else
            return nil
            #endif
        }
        func existingGuard(_ session: EmbeddedRuntimeSession) -> MeshInboundGuard? {
            #if os(macOS)
            return session.meshIngress.inboundGuard
            #else
            return nil
            #endif
        }
        // Refused ranges nothing carries yet: the settings that hold them in the tunnel (the guard drops what goes
        // there) in place of the ordinary route.
        func sealedSettings(_ unprotected: [String], confirmed: MeshTunnel?) -> NEPacketTunnelNetworkSettings? {
            guard let besideProxy, !unprotected.isEmpty else { return nil }
            var interface = MeshTunnel.interface(confirmed, base: besideProxy.base)
            interface.includedRoutes += unprotected
            return Self.networkSettings(
                interface,
                remoteAddress: IPAddressText.tunnelRemoteAddress(for: remoteAddress),
                routesTraffic: false,
                proxy: besideProxy.proxy,
                matchDomains: confirmed?.matchDomains ?? [],
                carriesMesh: true
            )
        }
        func step(_ session: EmbeddedRuntimeSession) -> MeshScope.Step {
            let status = session.control(RuntimeControl.meshStatus.request)
            guard besideProxy != nil else {
                guard let tunnel = MeshTunnel(status: status), tunnel != applied, tunnel != rejected else { return .none }
                return .apply(tunnel)
            }
            return MeshScope.step(
                MeshScope.snapshot(status: status), applied: applied, rejected: rejected,
                holds: applied != nil || meshLedger.state != .idle
            )
        }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + Self.meshRoutesInterval, repeating: Self.meshRoutesInterval)
        timer.setEventHandler { [weak self, weak session] in
            guard let self, let session, self.settingsWriter.isCurrent(incarnation), self.session === session,
                  !applying,
                  Date().timeIntervalSince(appliedAt) >= Self.meshRoutesSpacing,
                  Date() >= retryAt
            else {
                return
            }
            let tunnel: MeshTunnel
            var staged: MeshStaging.Candidate?
            switch step(session) {
            case .none:
                return
            case .remove:
                // The last network left: the proxy alone again, the guard's seal lifted.
                guard let besideProxy else { return }
                applying = true
                appliedAt = Date()
                self.submitSettings(besideProxy.proxyOnly, incarnation: incarnation) { [weak self, weak session] error in
                    guard let self, let session, self.settingsWriter.isCurrent(incarnation), self.session === session else {
                        return
                    }
                    applying = false
                    guard error == nil else {
                        retryAt = Date().addingTimeInterval(10)
                        self.events.record("mesh settings could not be removed")
                        return
                    }
                    applied = nil
                    rejected = nil
                    existingGuard(session)?.seal([])
                    self.meshLedger.cleared()
                    self.events.record("mesh settings removed: no network joined")
                }
                return
            case let .apply(next):
                tunnel = next
            case let .install(candidate):
                tunnel = candidate.tunnel
                staged = candidate
            }
            guard besideProxy == nil || inboundGuard(session) != nil else {
                // Without the guard no mesh route is written; the proxy keeps running.
                self.meshLedger.failedToStart(.firewallFailed)
                retryAt = Date().addingTimeInterval(MeshAdapterLedger.retryDelays[MeshAdapterLedger.retryDelays.count - 1])
                self.events.record("mesh beside system proxy: firewall_failed")
                return
            }
            guard let candidate = settings(for: tunnel) else {
                self.events.record("mesh routes skipped: invalid route")
                rejected = tunnel
                return
            }
            rejected = nil
            applying = true
            appliedAt = Date()
            if besideProxy != nil {
                self.meshLedger.begin(tunnel)
            }
            func alive() -> Bool {
                self.settingsWriter.isCurrent(incarnation) && self.session === session
            }
            func accepted(_ tunnel: MeshTunnel, written: MeshTunnel) {
                applying = false
                applied = tunnel
                if besideProxy != nil {
                    self.meshLedger.applied(written)
                    existingGuard(session)?.seal([])
                }
                self.events.record("mesh routes \(tunnel.routes.count), version \(tunnel.routesVersion)")
            }
            // The system refused the settings, or the engine the confirmation of a candidate.
            func refused() {
                guard let besideProxy else {
                    applying = false
                    self.events.record("mesh routes could not be applied")
                    return
                }
                // Refused beside the system proxy. The ranges nothing carries are sealed first, so they never go out
                // by the ordinary route; then what was confirmed is put back (the proxy alone for the first
                // candidate), the proxy keeps running, and the candidate is tried again after a pause.
                let before = self.meshLedger.confirmed
                let fault = MeshAdapterFault.settingsRefused(candidate: tunnel, confirmed: before)
                let rollback = self.meshLedger.refused(fault)
                retryAt = Date().addingTimeInterval(self.meshLedger.retryDelay)
                let unprotected = MeshScope.unprotected(candidate: tunnel, confirmed: before)
                existingGuard(session)?.seal(unprotected)
                self.events.record("mesh beside system proxy: \(fault.rawValue), \(unprotected.count) ranges sealed")
                let confirmed = self.meshLedger.confirmed
                let restore = rollback == .proxyOnly ? besideProxy.proxyOnly : confirmed.flatMap(settings(for:))
                guard let restore else {
                    applying = false
                    applied = nil
                    self.meshLedger.rollbackFailed(fault)
                    return
                }
                func put(_ next: NEPacketTunnelNetworkSettings, orElse fallback: NEPacketTunnelNetworkSettings?) {
                    self.submitSettings(next, incarnation: incarnation) { [weak self, weak session] failed in
                        guard let self, let session, self.settingsWriter.isCurrent(incarnation), self.session === session else {
                            return
                        }
                        if failed != nil, let fallback {
                            // The system takes no routes at all: the seal in the guard stays, the settings go back.
                            self.events.record("mesh beside system proxy: seal routes refused")
                            put(fallback, orElse: nil)
                            return
                        }
                        applying = false
                        if failed != nil {
                            applied = nil
                            self.meshLedger.rollbackFailed(fault)
                            self.events.record("mesh beside system proxy: rollback failed")
                        }
                    }
                }
                if let sealed = sealedSettings(unprotected, confirmed: confirmed) {
                    put(sealed, orElse: restore)
                } else {
                    put(restore, orElse: nil)
                }
            }
            // Writes the settings, unless the tunnel stopped meanwhile: then nothing follows.
            func write(_ done: @escaping (Error?) -> Void) {
                self.submitSettings(candidate, incarnation: incarnation) { error in
                    if alive() { done(error) }
                }
            }
            guard let staged else {
                write { error in
                    if error == nil {
                        accepted(tunnel, written: tunnel)
                    } else {
                        refused()
                    }
                }
                return
            }
            MeshStaging.install(staged, write: write, control: { session.control($0) }) { outcome in
                switch outcome {
                case .confirmed:
                    let status = session.control(RuntimeControl.meshStatus.request)
                    accepted(MeshStaging.applied(staged, status: status), written: tunnel)
                case .superseded:
                    // The next read gives the newer candidate or the confirmed scope, and writes it.
                    applying = false
                    applied = nil
                    self.events.record("mesh candidate \(staged.generation) superseded")
                case .writeFailed, .confirmRefused:
                    refused()
                }
            }
        }
        meshRoutesTimer = timer
        timer.resume()
    }
}
