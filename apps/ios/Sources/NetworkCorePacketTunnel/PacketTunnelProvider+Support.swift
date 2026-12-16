import Foundation
import NetworkCoreBridge
import NetworkExtension
import UserNotifications
import os
import Security

extension PacketTunnelProvider {
    /// The MITM root: the one the macOS app handed over, else the shared Keychain's.
    func mitmAuthority() throws -> MitmCertificateAuthority? {
        if let stored = startSecrets?.mitmAuthority {
            return try MitmCertificateStore.authority(fromStoredValue: stored)
        }
        return try MitmCertificateStore.load()
    }

    /// Where the extension keeps the last start secrets, in its own Application Support directory (macOS).
    private static func startSecretsURL() -> URL? {
        try? FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent(TunnelStartSecrets.fileName)
    }

    /// Keeps the start secrets the macOS app handed over after saving the profile again
    /// (`TunnelAppMessage.startSecrets`), for the next start without options. Only the kept copy changes: the
    /// running tunnel goes on with what it started with, so its node library still matches its outbound. Answers
    /// `ok` once the copy is written, else nil. iOS shares the Keychain and keeps no copy.
    func keepStartSecrets(_ value: Data) -> Data? {
        #if os(macOS)
        guard let secrets = TunnelStartSecrets.decoded(from: value), let url = Self.startSecretsURL() else {
            events.record("start secrets not kept: unreadable hand-over")
            return nil
        }
        do {
            try secrets.save(to: url)
        } catch {
            events.record("start secrets not kept: could not write them")
            return nil
        }
        events.record("start secrets updated by the app")
        return TunnelStartSecrets.handOverAnswer
        #else
        return nil
        #endif
    }

    /// On macOS the tunnel may run as a System Extension, a root process that cannot read the user's Keychain, so
    /// the app passes the Keychain values in the start options. They are kept in the extension's own container for
    /// starts without options (on demand, after sleep), and the app replaces that copy whenever it saves the profile
    /// again while the tunnel runs (`keepStartSecrets`). iOS shares the Keychain and never passes them.
    static func resolveStartSecrets(options: [String: NSObject]?, events: TunnelDiagnosticLog) -> TunnelStartSecrets? {
        #if os(macOS)
        let url = startSecretsURL()
        if let handed = TunnelStartSecrets(options: options) {
            if let url {
                do {
                    try handed.save(to: url)
                } catch {
                    events.record("start secrets not kept: could not write them")
                }
            }
            events.record("start secrets from the app")
            return handed
        }
        if let url, let kept = TunnelStartSecrets.load(from: url) {
            events.record("start secrets from the last start")
            return kept
        }
        return nil
        #else
        return nil
        #endif
    }

    /// Writes the allowed scripts where the runtime reads them (it pins each file by SHA-256 at start).
    static func scriptAssets(_ sources: [String: String]) throws -> [String: String] {
        let caches = try FileManager.default.url(for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        return try MitmScriptLibrary.writeAssets(sources, to: caches.appendingPathComponent("mitm-scripts", isDirectory: true))
    }

    /// Writes the downloaded `[Map Local]` bodies where the runtime reads them. Without them those lines answer
    /// nothing, so a failure only costs them.
    static func resourceAssets(_ data: [String: Data]) -> [String: String] {
        guard !data.isEmpty,
              let caches = try? FileManager.default.url(
                  for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true
              )
        else {
            return [:]
        }
        return (try? MitmResourceLibrary.writeAssets(
            data, to: caches.appendingPathComponent("mitm-resources", isDirectory: true)
        )) ?? [:]
    }

    /// `$persistentStore`, kept in the extension's own container across connections.
    static func scriptStoreURL() throws -> URL {
        try FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("mitm-script-store.json")
    }

    /// Records system memory pressure, the usual warning before iOS kills an extension over its memory limit.
    func watchMemoryPressure() {
        guard memoryPressure == nil else {
            return
        }
        let source = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .global())
        source.setEventHandler { [weak self, weak source] in
            guard let self = self, let source = source else {
                return
            }
            let level = source.data.contains(.critical) ? "critical" : "warning"
            let footprint = Self.memoryFootprint().map(DeveloperReport.megabytes) ?? "unknown"
            let available = Self.memoryAvailable().map(DeveloperReport.megabytes) ?? "unknown"
            Self.log.notice("memory pressure \(level, privacy: .public)")
            self.events.record("memory pressure \(level), footprint \(footprint), headroom \(available)")
        }
        source.resume()
        memoryPressure = source
    }

    /// The extension's physical memory footprint, the figure iOS compares against the extension memory limit.
    static func memoryFootprint() -> UInt64? {
        vmInfo()?.phys_footprint
    }

    /// The highest footprint since the extension started: a spike past the limit ends the session even when the
    /// current footprint looks small.
    static func peakMemoryFootprint() -> UInt64? {
        // The ledger field is a signed int64_t, unlike phys_footprint.
        guard let peak = vmInfo()?.ledger_phys_footprint_peak, peak >= 0 else {
            return nil
        }
        return UInt64(peak)
    }

    /// How far the extension is from its memory limit (iOS only; nil elsewhere).
    static func memoryAvailable() -> UInt64? {
        #if os(iOS) && !targetEnvironment(macCatalyst)
            return UInt64(os_proc_available_memory())
        #else
            return nil
        #endif
    }

    private static func vmInfo() -> task_vm_info_data_t? {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return result == KERN_SUCCESS ? info : nil
    }

    /// Gateway mode: other devices route through this Mac, which needs IPv4 forwarding. Turned on here when the
    /// system lets the extension (and off again on stop); otherwise the app shows the user the command to run.
    func enableGatewayForwarding() {
        #if os(macOS)
        switch IPv4Forwarding.isOn() {
        case true?:
            events.record("gateway: ip forwarding already on")
        default:
            if IPv4Forwarding.set(true) {
                turnedForwardingOn = true
                events.record("gateway: ip forwarding on")
            } else {
                events.record("gateway: ip forwarding is off and the extension may not turn it on (errno \(errno))")
            }
        }
        #endif
    }

    /// Where the system proxy points and what it leaves alone.
    struct SystemProxyEndpoint {
        let port: UInt16
        let exceptions: ProxyExceptions
    }

    /// What the extension needs to carry the mesh beside the system proxy: the proxy to keep in every settings
    /// object, the interface's own addresses and MTU, and the settings that restore the proxy alone.
    struct MeshBesideProxy {
        let proxy: SystemProxyEndpoint
        let base: TunnelInterface
        let proxyOnly: NEPacketTunnelNetworkSettings
    }

    static var isMac: Bool {
        #if os(macOS)
        true
        #else
        false
        #endif
    }

    /// Starts the engine's `127.0.0.1` listener when the takeover mode registers a system proxy. It runs before
    /// the interface settings, which carry its port, and stops with the session. Nil when the mode has no proxy or
    /// the engine refused it; the tunnel then runs without one.
    func startSystemProxy(
        _ session: EmbeddedRuntimeSession,
        takeover: TrafficTakeover,
        exceptions: ProxyExceptions
    ) -> SystemProxyEndpoint? {
        guard takeover.usesSystemProxy else {
            events.record("takeover \(takeover.rawValue)")
            return nil
        }
        let request = RuntimeControl.startSystemProxy(port: RuntimeControl.systemProxyPort).request
        guard let answer = RuntimeControl.decode(RuntimeControl.SystemProxy.self, from: session.control(request)),
              answer.running, let port = answer.port
        else {
            events.record("takeover \(takeover.rawValue): system proxy off, the engine refused it")
            return nil
        }
        events.record("takeover \(takeover.rawValue): system proxy on port \(port), \(exceptions.entries.count) exceptions")
        return SystemProxyEndpoint(port: port, exceptions: exceptions)
    }

    /// The system HTTP and HTTPS proxy for `proxy`, for every domain (`matchDomains = [""]`), leaving plain host
    /// names and the exceptions alone.
    static func proxySettings(_ proxy: SystemProxyEndpoint) -> NEProxySettings {
        let settings = NEProxySettings()
        let server = NEProxyServer(address: "127.0.0.1", port: Int(proxy.port))
        settings.httpEnabled = true
        settings.httpServer = server
        settings.httpsEnabled = true
        settings.httpsServer = server
        settings.excludeSimpleHostnames = true
        settings.exceptionList = proxy.exceptions.entries
        settings.matchDomains = [""]
        return settings
    }

    /// Interface settings from the saved profile. The provider's own sockets (to the proxy server or the
    /// WireGuard endpoint) are never routed into the tunnel by the system. Returns nil for an address or route
    /// that does not parse.
    ///
    /// Without `routesTraffic` (the macOS system proxy mode) the interface takes no routes and no DNS: only the
    /// system proxy, when there is one, sends traffic to the engine. With `carriesMesh` the interface takes the
    /// routes and the DNS it is given anyway: the caller passes only the mesh's exact routes and the mesh DNS server
    /// (`MeshTunnel.interface`), with `matchDomains` limiting the resolver to the mesh's suffixes.
    static func networkSettings(
        _ interface: TunnelInterface,
        remoteAddress: String,
        routesTraffic: Bool = true,
        proxy: SystemProxyEndpoint? = nil,
        matchDomains: [String] = [""],
        carriesMesh: Bool = false
    ) -> NEPacketTunnelNetworkSettings? {
        let addresses = interface.addresses.map(CIDR.parse)
        let routes = interface.includedRoutes.map(CIDR.parse)
        guard addresses.allSatisfy({ $0 != nil }), routes.allSatisfy({ $0 != nil }) else {
            return nil
        }
        let v4Addresses = addresses.compactMap { $0 }.filter { !$0.isIPv6 }
        let v6Addresses = addresses.compactMap { $0 }.filter { $0.isIPv6 }
        let keepsRoutes = routesTraffic || carriesMesh
        let v4Routes = keepsRoutes ? routes.compactMap { $0 }.filter { !$0.isIPv6 } : []
        let v6Routes = keepsRoutes ? routes.compactMap { $0 }.filter { $0.isIPv6 } : []

        let settings = NEPacketTunnelNetworkSettings(tunnelRemoteAddress: remoteAddress)
        if !v4Addresses.isEmpty {
            let ipv4 = NEIPv4Settings(
                addresses: v4Addresses.map(\.address),
                subnetMasks: v4Addresses.compactMap(\.ipv4SubnetMask)
            )
            ipv4.includedRoutes = v4Routes.map { route in
                route.isDefaultRoute
                    ? NEIPv4Route.default()
                    : NEIPv4Route(destinationAddress: route.address, subnetMask: route.ipv4SubnetMask ?? "255.255.255.255")
            }
            settings.ipv4Settings = ipv4
        }
        if !v6Addresses.isEmpty {
            let ipv6 = NEIPv6Settings(
                addresses: v6Addresses.map(\.address),
                networkPrefixLengths: v6Addresses.map { NSNumber(value: $0.prefixLength) }
            )
            ipv6.includedRoutes = v6Routes.map { route in
                route.isDefaultRoute
                    ? NEIPv6Route.default()
                    : NEIPv6Route(destinationAddress: route.address, networkPrefixLength: NSNumber(value: route.prefixLength))
            }
            settings.ipv6Settings = ipv6
        }
        if keepsRoutes, !interface.dnsServers.isEmpty {
            let dns = NEDNSSettings(servers: interface.dnsServers)
            dns.matchDomains = matchDomains
            settings.dnsSettings = dns
        }
        if let proxy {
            settings.proxySettings = proxySettings(proxy)
        }
        settings.mtu = NSNumber(value: interface.mtu)
        return settings
    }
}
