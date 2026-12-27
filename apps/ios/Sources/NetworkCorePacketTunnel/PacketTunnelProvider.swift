import Foundation
import NetworkCoreBridge
import NetworkExtension
import UserNotifications
import os
import Security

/// Packet tunnel backed by the embedded Rust runtime.
///
/// It re-reads platform facts and the runtime handshake on every start and fails closed when either is
/// unavailable. It never starts another process and never logs the tunnel profile.
final class PacketTunnelProvider: NEPacketTunnelProvider {
    /// The node key for this profile. A profile saved with a key version reads that version's key and no other: a
    /// key saved for a later profile that never made it into the system settings must not pair with this one. A
    /// profile from before key versions reads the fixed account the app updated in place, then the persistent
    /// reference: builds that deleted and re-added the item on every save left references that point at nothing,
    /// or at another item once the Keychain reused its row.
    private func nodeKey(for reference: Data, version: String?) throws -> String {
        if let value = startSecrets?.nodeKey(forVersion: version) {
            return value
        }
        if let version {
            guard let value = try NodeSecretStore.value(account: NodeSecretStore.versionedAccount(version)) else {
                throw NodeSecretStore.Failure(status: errSecItemNotFound)
            }
            return value
        }
        if let value = try NodeSecretStore.value(account: NodeSecretStore.tunnelProfileAccount) {
            return value
        }
        return try NodeSecretStore.password(for: reference)
    }

    /// The lifecycle queue owns mutations. Other readers may take a synchronized reference.
    private let activeSession = Locked<EmbeddedRuntimeSession?>(nil)
    var session: EmbeddedRuntimeSession? {
        get { activeSession.get() }
        set { activeSession.set(newValue) }
    }
    /// Owns the extension's packet flow across runtime starts and stops. Delivery runs off the lifecycle queue.
    private lazy var packetIngress = TunnelPacketIngress(
        queue: DispatchQueue(label: "networkcore.packet-tunnel.ingress", qos: .userInitiated, autoreleaseFrequency: .workItem)
    ) { [flow = packetFlow] reply in
        flow.readPackets { packets, _ in reply(packets) }
    }
    /// What the macOS app handed over at start (`TunnelStartSecrets`); nil on iOS, where the Keychain is shared.
    var startSecrets: TunnelStartSecrets?
    var startedAt: Date?
    /// What the running config was built from before the subscription and local rules went in, and the config the
    /// engine runs, so new local rules can be swapped in place (`reloadLocalRules`).
    var reloadBase: ReloadBase?
    var runningConfig: EmbeddedRuntimeConfig?

    struct ReloadBase {
        let config: EmbeddedRuntimeConfig
        let mode: ProxyMode
        let dns: DnsSettings?
        let redirects: [String]
        let blockQuic: Bool
        /// The license fields of each ANX outbound by its node's origin (`OutboundLicenses`), or nil without a
        /// license state.
        let anxLicense: OutboundLicenses?
        /// The node library (its Keychain value) this start read, or why it could not. New local rules are built on
        /// this copy, not on the Keychain as it is later: the app saves a new policy group pick there while the
        /// engine switches it in place, and a background subscription update saves new nodes without a restart;
        /// building on those would differ from the running config in more than the rule lines and turn every
        /// later rule edit into a restart.
        let nodeLibrary: Result<String?, Error>
    }
    var memoryPressure: DispatchSourceMemoryPressure?
    /// Recent events for the app's developer mode. Same rule as the system log: fixed reasons and codes only.
    let events = TunnelDiagnosticLog()
    /// Whether the running engine decrypts HTTPS, set by `makeRuntimeSession` (`TunnelAppMessage.httpsDecryption`).
    private var httpsDecryption = HttpsDecryptionState(status: .unused)
    /// Whether the running engine routes by the rules, set by `makeSession` (`TunnelAppMessage.routing`).
    var routingState = RoutingState(status: .unused)
    /// The rule sets the last routing section built left out (`NodeLibrary.RoutingBuild.droppedRuleSets`).
    var droppedRuleSets: [String] = []
    /// The joined mesh networks' outbounds with their secrets, read at start (`readMeshOutbounds(_:)`). The engine
    /// keeps them across rule swaps, and the app joins, leaves and saves networks in the running engine directly.
    private var meshOutbounds: [String: [String: JSONValue]] = [:]
    /// The joined networks the profile named at the last read of `meshOutbounds`, for `rejoinSavedMesh`.
    private var meshJoinedNetworks: [MeshNetwork] = []
    /// What this session did with the joined networks, for the app's mesh page (`TunnelMeshStatus.meshOutcome`): the
    /// networks `readMeshOutbounds` left out and the engine's refusal in `makeMeshedSession`. Set again at each start.
    private var meshOutcome = TunnelMeshOutcome()
    /// Reads `mesh_status` while the tunnel runs for the mesh alone and applies its routes (`watchMeshRoutes`).
    private var meshRoutesTimer: DispatchSourceTimer?
    /// What the extension confirmed of the mesh settings it keeps beside the system proxy (macOS 「仅系统代理」), and
    /// whether this session carries the mesh that way. Read by `meshStatusWithCapabilities`; main queue.
    private var meshLedger = MeshAdapterLedger()
    private var meshBesideProxy = false
    /// Hourly traffic by host and policy for the app's statistics page.
    private let trafficStats = TrafficStatsRecorder()
    /// Network changes in, script notifications out.
    let scriptEvents = ScriptEventRelay()
    /// Which notifications to post (`NotificationSettings`), from the profile and then from the app's messages.
    var notificationSettings = NotificationSettings()
    var pathObservation: NSKeyValueObservation?
    var lastPath: NWPath?
    /// Rebuilds the engine's connections when the physical network changes (`NetworkRecovery`).
    let physicalNetwork = PhysicalNetworkMonitor()
    /// When the device went to sleep, to decide on wake whether open connections are still worth keeping.
    private var sleptAt: Date?
    /// All settings writes and their lifecycle callbacks share the main queue with the mesh watcher.
    private let settingsWriter = TunnelSettingsWriter(queue: .main)
    /// The start whose stable connection resets the reconnect count; cleared when the tunnel stops.
    private let stableToken = Locked<UUID?>(nil)

    #if os(macOS)
    /// Pins the engine's sockets to the physical interface (see `BoundInterfaceMonitor`).
    private let boundInterface = BoundInterfaceMonitor()
    /// Set when this tunnel turned IPv4 forwarding on for the gateway mode, so stopping turns it back off.
    var turnedForwardingOn = false
    #endif

    override func startTunnel(options: [String: NSObject]?, completionHandler: @escaping (Error?) -> Void) {
        DispatchQueue.main.async { [weak self] in
            guard let self else {
                completionHandler(PacketTunnelFailure(reason: "tunnel provider was released"))
                return
            }
            guard let incarnation = self.settingsWriter.begin() else {
                completionHandler(PacketTunnelFailure(reason: "tunnel already started or starting"))
                return
            }
            self.start(incarnation, options: options) { [weak self] error in
                DispatchQueue.main.async {
                    guard let self, self.settingsWriter.isCurrent(incarnation) else {
                        completionHandler(PacketTunnelFailure(reason: "start cancelled"))
                        return
                    }
                    if error != nil {
                        self.settingsWriter.end()
                    }
                    completionHandler(error)
                }
            }
        }
    }

    private func start(
        _ incarnation: TunnelSettingsWriter.Incarnation,
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        let user = AutoReconnect.isUserStart(options)
        var state = AutoReconnect.load()
        let decision = AutoReconnect.begin(&state, user: user, unit: Double.random(in: 0..<1))
        AutoReconnect.save(state)
        switch decision {
        case .refuse:
            refuseStart(incarnation, options: options, completionHandler: completionHandler)
        case let .attempt(attempt, delay):
            events.record("start \(attempt) of at most \(AutoReconnect.maxAttempts)\(user ? ", asked by the user" : "")")
            let counted = countedCompletion(completionHandler)
            guard delay > 0 else {
                launchTunnel(incarnation, options: options, completionHandler: counted)
                return
            }
            // The system starts a failed tunnel again at once; each start after the first waits longer.
            events.record("reconnecting in \(Int(delay.rounded())) s")
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
                guard let self else {
                    completionHandler(PacketTunnelFailure(reason: "tunnel provider was released"))
                    return
                }
                guard self.settingsWriter.isCurrent(incarnation) else {
                    // Stopped while waiting (the user disconnected): not a failure of the start.
                    self.events.record("reconnect cancelled while waiting")
                    completionHandler(TunnelSettingsWriter.Cancelled())
                    return
                }
                self.launchTunnel(incarnation, options: options, completionHandler: counted)
            }
        }
    }

    /// Counts the end of a start (`AutoReconnect`): a failure makes the next start wait longer, and the last one
    /// allowed, or one no retry can fix, turns reconnecting off before the system hears of it, so it does not start
    /// the tunnel again. A start that worked counts from one again once the tunnel stayed up `stableAfter`.
    private func countedCompletion(_ completionHandler: @escaping (Error?) -> Void) -> (Error?) -> Void {
        { [weak self] error in
            guard let error else {
                self?.watchStable()
                completionHandler(nil)
                return
            }
            if error is TunnelSettingsWriter.Cancelled {
                completionHandler(error)
                return
            }
            var state = AutoReconnect.load()
            let failure = error as? PacketTunnelFailure
            let outcome = AutoReconnect.failed(&state, fatal: failure?.fatal == true)
            AutoReconnect.save(state)
            guard case let .stopped(fatal) = outcome, let self else {
                completionHandler(error)
                return
            }
            let reason = failure?.reason ?? error.localizedDescription
            self.events.record(fatal
                ? "auto-reconnect stopped: cannot be fixed by retrying"
                : "auto-reconnect stopped after \(AutoReconnect.maxAttempts) failed starts")
            self.postReconnectStopped(fatal: fatal)
            self.turnOffOnDemand { _ in
                completionHandler(PacketTunnelFailure(
                    reason: AutoReconnect.stoppedReason(reason, fatal: fatal), fatal: fatal
                ))
            }
        }
    }

    /// A start while reconnecting is stopped. With On Demand already off it cannot be the system's own start: the user
    /// switched the VPN on in Settings or Control Center, so it goes ahead as theirs. Otherwise it fails, after
    /// turning On Demand off; when that is not possible here (the macOS System Extension), it fails only after
    /// `refusalHold`, so the system's restarts stay slow until the app turns it off.
    private func refuseStart(
        _ incarnation: TunnelSettingsWriter.Incarnation,
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        events.record("start refused: auto-reconnect stopped")
        ownManager { [weak self] manager in
            DispatchQueue.main.async {
                guard let self else {
                    completionHandler(PacketTunnelFailure(reason: "tunnel provider was released"))
                    return
                }
                guard self.settingsWriter.isCurrent(incarnation) else {
                    completionHandler(TunnelSettingsWriter.Cancelled())
                    return
                }
                if let manager, !manager.isOnDemandEnabled {
                    var state = AutoReconnect.load()
                    _ = AutoReconnect.begin(&state, user: true, unit: 0)
                    AutoReconnect.save(state)
                    self.events.record("start 1 of at most \(AutoReconnect.maxAttempts), from the system settings")
                    self.launchTunnel(incarnation, options: options, completionHandler: self.countedCompletion(completionHandler))
                    return
                }
                let refused = PacketTunnelFailure(
                    reason: AutoReconnect.stoppedReason("auto-reconnect is stopped; connect from the app", fatal: false)
                )
                self.turnOffOnDemand(manager: manager) { turnedOff in
                    guard !turnedOff else {
                        completionHandler(refused)
                        return
                    }
                    DispatchQueue.global().asyncAfter(deadline: .now() + AutoReconnect.refusalHold) {
                        completionHandler(refused)
                    }
                }
            }
        }
    }

    /// Resets the count once the tunnel that just started has stayed up `stableAfter`.
    private func watchStable() {
        let token = UUID()
        stableToken.set(token)
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + AutoReconnect.stableAfter) { [weak self] in
            guard let self, self.stableToken.get() == token else {
                return
            }
            var state = AutoReconnect.load()
            AutoReconnect.stable(&state)
            AutoReconnect.save(state)
            self.events.record("connection stable: reconnect count reset")
        }
    }

    /// This tunnel's own VPN configuration, or nil when the extension cannot read it (the macOS System Extension, a
    /// root process, has none). Answers within five seconds whatever the system does.
    private func ownManager(_ completion: @escaping (NETunnelProviderManager?) -> Void) {
        let once = Once(completion)
        DispatchQueue.global().asyncAfter(deadline: .now() + 5) {
            once.call(nil)
        }
        let bundle = Bundle.main.bundleIdentifier
        NETunnelProviderManager.loadAllFromPreferences { managers, _ in
            let own = managers?.first {
                ($0.protocolConfiguration as? NETunnelProviderProtocol)?.providerBundleIdentifier == bundle
            }
            once.call(own ?? (managers?.count == 1 ? managers?.first : nil))
        }
    }

    /// Turns On Demand off so the system stops starting the tunnel; the app turns it on again with the user's next
    /// connect. Answers whether it is off now.
    private func turnOffOnDemand(manager known: NETunnelProviderManager? = nil, _ completion: @escaping (Bool) -> Void) {
        let save: (NETunnelProviderManager?) -> Void = { [events] manager in
            guard let manager else {
                completion(false)
                return
            }
            guard manager.isOnDemandEnabled else {
                completion(true)
                return
            }
            let once = Once(completion)
            DispatchQueue.global().asyncAfter(deadline: .now() + 5) {
                once.call(false)
            }
            manager.isOnDemandEnabled = false
            manager.saveToPreferences { error in
                events.record(error == nil ? "auto-reconnect turned off" : "auto-reconnect could not be turned off")
                once.call(error == nil)
            }
        }
        if let known {
            save(known)
        } else {
            ownManager(save)
        }
    }

    /// Tells the user the tunnel stopped reconnecting by itself (iOS only, as `postStopNotification`).
    private func postReconnectStopped(fatal: Bool) {
        #if os(iOS)
        let settings = NotificationSettings.fromProfileValue(
            (protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration?[TunnelProfileKeys.notifications] as? Data
        )
        guard settings.connection else {
            return
        }
        let content = UNMutableNotificationContent()
        content.title = String(localized: "AnixOps Net 未能连接")
        content.body = fatal
            ? String(localized: "这个问题重试也无法解决，已停止自动重连。打开 App 查看原因。")
            : String(localized: "连续 5 次没有连上，已停止自动重连。打开 App 重试或换一个节点。")
        content.threadIdentifier = "connection"
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: "connection-stopped", content: content, trigger: nil)
        )
        #endif
    }

    /// The start itself, after any wait.
    private func launchTunnel(
        _ incarnation: TunnelSettingsWriter.Incarnation,
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        #if os(macOS)
        // A macOS packet tunnel's own sockets follow the routing table, so with the default route in the tunnel
        // the engine's connections would loop back into it. Pin them to the physical interface first.
        boundInterface.start(events: events) { [weak self] in
            guard let self, self.settingsWriter.isCurrent(incarnation) else {
                completionHandler(TunnelSettingsWriter.Cancelled())
                return
            }
            self.beginTunnel(incarnation, options: options, completionHandler: completionHandler)
        }
        #else
        beginTunnel(incarnation, options: options, completionHandler: completionHandler)
        #endif
    }

    private func beginTunnel(
        _ incarnation: TunnelSettingsWriter.Incarnation,
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        Self.log.notice("startTunnel")
        events.record("startTunnel")
        watchMemoryPressure()
        startSecrets = Self.resolveStartSecrets(options: options, events: events)
        // macOS: the copy kept from an earlier start, when the app passed nothing this time (On Demand, login,
        // System Settings); nil when it passed fresh values, and always nil on iOS, which keeps no copy.
        let keptCopy = TunnelStartSecrets(options: options) == nil ? startSecrets : nil
        let completionHandler: (Error?) -> Void = { [events] error in
            if let error = error {
                Self.log.error("startTunnel failed: \(error.localizedDescription, privacy: .public)")
                events.record("startTunnel failed: \(error.localizedDescription)")
            } else {
                Self.log.notice("startTunnel succeeded")
                events.record("startTunnel succeeded")
            }
            completionHandler(error)
        }
        let runtimeFact = NetworkCoreRuntimeFFI.embeddedRuntimeFact(
            reported: EmbeddedRuntimeSession.reportedHandshake(),
            initializationSucceeded: true
        )
        let status = IosPlatformFactsProbe.currentStatus(
            vpnConfiguration: .savedAndAuthorized,
            embeddedRuntime: runtimeFact
        )
        if !status.tunnel.available {
            completionHandler(PacketTunnelFailure(
                reason: status.tunnel.unavailableReason ?? "iOS tunnel is unavailable", fatal: true
            ))
            return
        }
        if !status.embeddedRuntime.available {
            completionHandler(
                PacketTunnelFailure(
                    reason: status.embeddedRuntime.unavailableReason ?? "iOS embedded runtime is unavailable", fatal: true
                )
            )
            return
        }
        if let tunnelProtocol = protocolConfiguration as? NETunnelProviderProtocol,
           tunnelProtocol.providerConfiguration?[TunnelProfileKeys.meshOnly] as? Bool == true
        {
            beginMeshOnly(tunnelProtocol, incarnation: incarnation, completionHandler: completionHandler)
            return
        }
        guard let tunnelProtocol = protocolConfiguration as? NETunnelProviderProtocol,
              let template = tunnelProtocol.providerConfiguration?[TunnelProfileKeys.runtimeConfig] as? Data
        else {
            completionHandler(PacketTunnelFailure(reason: "tunnel profile is missing", fatal: true))
            return
        }
        guard let keyReference = tunnelProtocol.passwordReference else {
            completionHandler(PacketTunnelFailure(reason: "tunnel profile has no node key; import the node again", fatal: true))
            return
        }
        var config: EmbeddedRuntimeConfig
        let interface: TunnelInterface
        do {
            let version = tunnelProtocol.providerConfiguration?[TunnelProfileKeys.nodeKeyVersion] as? String
            let secret = NodeSecret.fromKeychainValue(try nodeKey(for: keyReference, version: version))
            config = try EmbeddedRuntimeConfig.decoded(from: template).withSecret(secret)
            interface = try (tunnelProtocol.providerConfiguration?[TunnelProfileKeys.tunnelInterface] as? Data)
                .map(TunnelInterface.decoded(from:)) ?? .proxy
        } catch let failure as NodeSecretStore.Failure {
            // On macOS a copy handed over for an older profile says so, so the app knows to start the tunnel once
            // with options rather than report a Keychain problem.
            let version = tunnelProtocol.providerConfiguration?[TunnelProfileKeys.nodeKeyVersion] as? String
            completionHandler(PacketTunnelFailure(reason: TunnelStartSecrets.nodeKeyFailureReason(
                status: failure.status, handedOver: startSecrets, version: version
            )))
            return
        } catch {
            completionHandler(PacketTunnelFailure(reason: "tunnel profile is malformed", fatal: true))
            return
        }
        // The subscription's rules and groups go in whatever the mode, so the app can switch modes without a restart.
        let mode = ProxyMode.saved(in: tunnelProtocol.providerConfiguration)
        // Rules an earlier version saved over the engine's domain limit are left out (`withinDomainLimit()`): the
        // engine would refuse the whole config.
        let dnsLimit = DnsSettings.fromProfileValue(tunnelProtocol.providerConfiguration?[TunnelProfileKeys.dns] as? Data)?
            .withinDomainLimit()
        let dns = dnsLimit?.settings
        if let dropped = dnsLimit?.droppedRules, dropped > 0 {
            events.record("dns: \(dropped) rules skipped (over \(DnsSettings.maxRuleDomains) domains)")
        }
        // Lines an earlier version saved without checking them all are skipped (`TrafficRedirects.validLines`): the
        // engine would refuse the whole config for one of them.
        let savedRedirects = TrafficRedirects.lines(
            fromProfileValue: tunnelProtocol.providerConfiguration?[TunnelProfileKeys.redirects] as? Data
        )
        let redirects = TrafficRedirects.validLines(savedRedirects)
        if redirects.count < savedRedirects.count {
            events.record("redirects: \(savedRedirects.count - redirects.count) skipped (invalid)")
        }
        let localRules = LocalRules.fromProfileValue(
            tunnelProtocol.providerConfiguration?[TunnelProfileKeys.localRules] as? Data
        )
        applyNotificationSettings(NotificationSettings.fromProfileValue(
            tunnelProtocol.providerConfiguration?[TunnelProfileKeys.notifications] as? Data
        ))
        let blockQuic = tunnelProtocol.providerConfiguration?[TunnelProfileKeys.blockQuic] as? Bool == true
        let takeover = TrafficTakeover.saved(in: tunnelProtocol.providerConfiguration, macOS: Self.isMac)
        let gateway = GatewayMode.saved(in: tunnelProtocol.providerConfiguration, takeover: takeover, macOS: Self.isMac)
        let proxyExceptions = ProxyExceptions.fromProfileValue(
            tunnelProtocol.providerConfiguration?[TunnelProfileKeys.proxyExceptions] as? Data
        )
        let nodeLibrary = Result<String?, Error> {
            try startSecrets?.nodeLibrary ?? NodeSecretStore.value(account: NodeLibrary.keychainAccount)
        }
        meshOutbounds = readMeshOutbounds(
            tunnelProtocol.providerConfiguration?[TunnelProfileKeys.meshNetworks] as? Data,
            saved: tunnelProtocol.providerConfiguration?[TunnelProfileKeys.meshSavedNames] as? Data
        )
        let base = ReloadBase(
            config: config, mode: mode, dns: dns, redirects: redirects, blockQuic: blockQuic,
            anxLicense: anxLicenseFields(library: nodeLibrary), nodeLibrary: nodeLibrary
        )
        config = Self.assemble(
            base, routing: withSubscriptionRules(base.config, localRules: localRules, dns: dns, library: base.nodeLibrary)
        )
        events.record("mode \(mode.rawValue)")
        if !redirects.isEmpty {
            events.record("redirects \(redirects.count)")
        }
        if blockQuic {
            events.record("block quic")
        }
        if let dns {
            events.record("dns \(dns.servers.count) servers, \(dns.rules.count) rules, \(dns.hosts.count) hosts")
        }
        events.record("profile loaded, mtu \(interface.mtu), \(interface.addresses.count) addresses, \(interface.includedRoutes.count) routes, \(interface.dnsServers.count) dns servers")

        // A kept copy without the profile's HTTPS decryption payload would start with decryption silently off; fail
        // with the stale-copy reason instead, so the app starts the tunnel once more with options.
        if let reason = TunnelStartSecrets.mitmBundleFailureReason(
            profileValue: tunnelProtocol.providerConfiguration?[TunnelProfileKeys.mitmBundle] as? Data,
            keptCopy: keptCopy
        ) {
            events.record("https decryption payload missing from the kept start secrets")
            completionHandler(PacketTunnelFailure(reason: reason))
            return
        }
        // The same for a kept copy with an older MITM root than the profile names: the root was generated or
        // replaced while the tunnel was not running, and certificates from the old one must not be issued.
        let decrypts = MitmProfileBundle.referencesPayload(tunnelProtocol.providerConfiguration)
            || tunnelProtocol.providerConfiguration?[TunnelProfileKeys.mitmPlugins] != nil
        if let reason = TunnelStartSecrets.mitmRootFailureReason(
            profileFingerprint: tunnelProtocol.providerConfiguration?[TunnelProfileKeys.mitmRootFingerprint] as? String,
            decrypts: decrypts,
            keptCopy: keptCopy
        ) {
            events.record("root certificate in the kept start secrets is older than the profile")
            completionHandler(PacketTunnelFailure(reason: reason))
            return
        }

        // The engine compiles mesh in with no runtime switch: while the release gate is closed a profile with a mesh
        // outbound (hand-written or imported) is refused, not stripped.
        if let reason = EmbeddedRuntimeConfig.meshGateFailure(of: config) {
            events.record("mesh outbound refused: release gate closed")
            completionHandler(PacketTunnelFailure(reason: reason, fatal: true))
            return
        }

        let session: EmbeddedRuntimeSession
        do {
            let mitm = MitmProfileBundle.fromProfile(
                tunnelProtocol.providerConfiguration, chunks: startSecrets?.mitmBundleChunks
            )
            // The config the engine actually runs: without the rules when it could not take them, so a later
            // local-rules change restarts rather than swapping lines into an engine that has no rules.
            let started = try makeSession(
                config,
                mitmPlugins: mitm.plugins,
                mitmScripts: mitm.scripts,
                mitmResources: mitm.resources
            )
            session = started.0
            config = started.1
            events.record("runtime initialized")
        } catch let tooLarge as EngineBudget.TooLarge {
            completionHandler(PacketTunnelFailure(
                reason: "tunnel config is too large for the engine (\(tooLarge.bytes) of \(tooLarge.limit) bytes); remove DNS rules or redirects",
                fatal: true
            ))
            return
        } catch let failure as EmbeddedRuntimeSession.Failure {
            completionHandler(PacketTunnelFailure(
                reason: "embedded runtime rejected the tunnel profile (code \(failure.code))", fatal: true
            ))
            return
        } catch {
            completionHandler(PacketTunnelFailure(reason: "embedded runtime rejected the tunnel profile", fatal: true))
            return
        }

        let proxy = startSystemProxy(session, takeover: takeover, exceptions: proxyExceptions)
        // Without the listener (a whole-device WireGuard tunnel, or the port could not be bound) the system proxy
        // mode falls back to routing through the tunnel, so the connection still goes where the user expects.
        let routesTraffic = takeover.routesTraffic || proxy == nil
        if !takeover.routesTraffic, proxy == nil {
            events.record("system proxy mode unavailable: routing through the tunnel")
        }
        guard let settings = Self.networkSettings(
            interface,
            remoteAddress: IPAddressText.tunnelRemoteAddress(for: tunnelProtocol.serverAddress),
            routesTraffic: routesTraffic,
            proxy: proxy
        ) else {
            completionHandler(PacketTunnelFailure(reason: "tunnel profile has invalid interface addresses", fatal: true))
            return
        }
        let besideProxy = beginMeshBesideProxy(
            takeover: takeover, proxy: proxy, interface: interface, proxyOnly: settings
        )
        submitSettings(settings, incarnation: incarnation) { [weak self] error in
            guard let self = self else {
                completionHandler(PacketTunnelFailure(reason: "tunnel provider was released"))
                return
            }
            if let error = error {
                completionHandler(error)
                return
            }
            self.events.record("network settings applied")
            do {
                try session.start()
                self.attachIngress(to: session, incarnation: incarnation)
                self.startedAt = Date()
                self.enableConnectionDetails(session)
                self.reloadBase = base
                self.runningConfig = config
                self.trafficStats.start { [weak session] request in
                    session?.control(request)
                }
                let scheduled = self.scriptEvents.start { [weak session] request in
                    session?.control(request)
                }
                if scheduled > 0 {
                    self.events.record("\(scheduled) scheduled scripts")
                }
                self.watchNetworkPath(session)
                self.watchPhysicalNetwork(session)
                self.setUpCaptureStorage(session)
                self.rejoinSavedMesh(session)
                if gateway, routesTraffic {
                    self.enableGatewayForwarding()
                }
                if let besideProxy {
                    self.watchMeshRoutes(
                        session, incarnation: incarnation, remoteAddress: tunnelProtocol.serverAddress,
                        besideProxy: besideProxy
                    )
                }
                completionHandler(nil)
            } catch let failure as EmbeddedRuntimeSession.Failure {
                completionHandler(PacketTunnelFailure(reason: "embedded runtime could not start (code \(failure.code))"))
            } catch {
                completionHandler(PacketTunnelFailure(reason: "embedded runtime could not start"))
            }
        }
    }

    /// Starts the tunnel for the mesh alone (`TunnelProfileKeys.meshOnly`): the joined networks and nothing else, no
    /// node key, and only the networks the engine names routed into the tunnel (mesh-status.md, 只开组网). The routes
    /// follow the engine from then on (`watchMeshRoutes`).
    private func beginMeshOnly(
        _ tunnelProtocol: NETunnelProviderProtocol,
        incarnation: TunnelSettingsWriter.Incarnation,
        completionHandler: @escaping (Error?) -> Void
    ) {
        meshOutbounds = readMeshOutbounds(
            tunnelProtocol.providerConfiguration?[TunnelProfileKeys.meshNetworks] as? Data,
            saved: tunnelProtocol.providerConfiguration?[TunnelProfileKeys.meshSavedNames] as? Data
        )
        guard !meshOutbounds.isEmpty else {
            completionHandler(PacketTunnelFailure(reason: "no mesh network to join", fatal: true))
            return
        }
        events.record("mesh only, \(meshOutbounds.count) networks")
        let session: EmbeddedRuntimeSession
        do {
            let config = EmbeddedRuntimeConfig.meshOnly(meshOutbounds, profileID: Self.meshOnlyProfileID)
                .withMeshStateDir(
                    Self.meshStatePath(),
                    engineListsAutoAddress: MeshSupport.listsAutoAddress(capabilitiesAnswer: EngineCapabilities.answer())
                )
            if let reason = EmbeddedRuntimeConfig.meshGateFailure(of: config) {
                events.record("mesh outbound refused: release gate closed")
                completionHandler(PacketTunnelFailure(reason: reason, fatal: true))
                return
            }
            session = try EmbeddedRuntimeSession(config: EngineBudget.encoded(config), packetFlow: packetFlow)
            #if os(macOS)
            meshOutbounds.values.forEach(session.meshIngress.protect)
            #endif
        } catch let failure as EmbeddedRuntimeSession.Failure {
            completionHandler(PacketTunnelFailure(
                reason: "\(EmbeddedRuntimeConfig.meshRejectedReason) (code \(failure.code))", fatal: true
            ))
            return
        } catch {
            completionHandler(PacketTunnelFailure(reason: EmbeddedRuntimeConfig.meshRejectedReason, fatal: true))
            return
        }
        guard let settings = Self.networkSettings(
            MeshTunnel.interface(nil),
            remoteAddress: IPAddressText.tunnelRemoteAddress(for: tunnelProtocol.serverAddress)
        ) else {
            completionHandler(PacketTunnelFailure(reason: "tunnel profile has invalid interface addresses", fatal: true))
            return
        }
        submitSettings(settings, incarnation: incarnation) { [weak self] error in
            guard let self else {
                completionHandler(PacketTunnelFailure(reason: "tunnel provider was released"))
                return
            }
            if let error {
                completionHandler(error)
                return
            }
            do {
                try session.start()
            } catch let failure as EmbeddedRuntimeSession.Failure {
                completionHandler(PacketTunnelFailure(reason: "embedded runtime could not start (code \(failure.code))"))
                return
            } catch {
                completionHandler(PacketTunnelFailure(reason: "embedded runtime could not start"))
                return
            }
            self.attachIngress(to: session, incarnation: incarnation)
            self.startedAt = Date()
            self.enableConnectionDetails(session)
            self.watchNetworkPath(session)
            self.watchPhysicalNetwork(session)
            self.rejoinSavedMesh(session)
            self.watchMeshRoutes(session, incarnation: incarnation, remoteAddress: tunnelProtocol.serverAddress)
            completionHandler(nil)
        }
    }

    /// After every runtime start, sends `mesh_join` for each network the start config carries as joined. The engine's
    /// network registry belongs to the process, which can outlive a runtime (always on macOS), and remembers a
    /// network left while an engine ran; a network joined again while none ran would otherwise show `not_joined`
    /// with no routes. A network already running ignores the command. Only when the engine runs mesh; a refusal is
    /// logged and never fails the start. Runs off the start path.
    private func rejoinSavedMesh(_ session: EmbeddedRuntimeSession) {
        let commands = MeshNetworkLibrary.rejoinCommands(meshJoinedNetworks, outbounds: meshOutbounds)
        guard MeshSupport.enabled, !commands.isEmpty else { return }
        DispatchQueue.global(qos: .utility).async { [weak self, weak session] in
            guard let session,
                  MeshSupport.runsMesh(capabilitiesAnswer: session.control(MeshSupport.capabilitiesRequest))
            else { return }
            var refused = 0
            var answers: [(Data, Data?)] = []
            for command in commands {
                let answer = session.control(command.request)
                answers.append((command.request, answer))
                if MeshNetworkLibrary.rejoinRefused(answer: answer) {
                    refused += 1
                }
            }
            if refused > 0 {
                self?.events.record("mesh: \(refused) saved networks refused the rejoin")
            }
            // The page shows a refused rejoin as the network's failure too, as a refused live join.
            DispatchQueue.main.async { [weak self, weak session] in
                guard let self, let session, self.session === session else { return }
                for (request, answer) in answers {
                    self.meshOutcome.record(request: request, answer: answer)
                }
            }
        }
    }

    /// Prepares carrying the mesh beside the macOS system proxy (「仅系统代理」): returns what `watchMeshRoutes` needs, or
    /// nil when this start is not that mode. Whether any network is joined is not decided here: networks can be
    /// joined or left while the tunnel runs, so `watchMeshRoutes` follows the engine's snapshot and installs the
    /// inbound guard and the mesh settings when the first routes appear, and removes them when the last network leaves.
    private func beginMeshBesideProxy(
        takeover: TrafficTakeover,
        proxy: SystemProxyEndpoint?,
        interface: TunnelInterface,
        proxyOnly: NEPacketTunnelNetworkSettings
    ) -> MeshBesideProxy? {
        #if os(macOS)
        guard !takeover.routesTraffic, let proxy, MeshSupport.enabled else { return nil }
        meshLedger = MeshAdapterLedger()
        meshBesideProxy = true
        events.record("mesh beside system proxy, \(meshOutbounds.count) networks at start")
        return MeshBesideProxy(proxy: proxy, base: interface, proxyOnly: proxyOnly)
        #else
        return nil
        #endif
    }

    /// The runtime has already started. Authorize input only after that start succeeds.
    private func attachIngress(to session: EmbeddedRuntimeSession, incarnation: TunnelSettingsWriter.Incarnation) {
        self.session = session
        packetIngress.attach(incarnation: incarnation) { [weak session] packets in
            #if os(macOS)
            if let inboundGuard = session?.meshIngress.inboundGuard {
                // Sealed mesh ranges (their settings were refused) go nowhere: not to the engine, not out by the
                // ordinary route.
                let allowed = inboundGuard.sealedRanges == 0 ? packets : packets.filter(inboundGuard.allowsOutbound)
                allowed.forEach { inboundGuard.noteOutbound($0) }
                session?.inputPackets(allowed)
                return
            }
            #endif
            session?.inputPackets(packets)
        }
    }

    private func submitSettings(
        _ settings: NEPacketTunnelNetworkSettings,
        incarnation: TunnelSettingsWriter.Incarnation,
        completion: @escaping (Error?) -> Void
    ) {
        settingsWriter.submit(incarnation, apply: { [weak self] reply in
            guard let self else {
                reply(TunnelSettingsWriter.Cancelled())
                return
            }
            self.setTunnelNetworkSettings(settings, completionHandler: reply)
        }, completion: completion)
    }

    /// The profile id of a mesh-only config; nothing else reads it.
    static let meshOnlyProfileID = "mesh-only"

    /// How often a mesh-only tunnel reads the engine's routes, and the least time between two applications of them
    /// (mesh-status.md, R23: 2 s, at least 1 s apart).
    static let meshRoutesInterval: DispatchTimeInterval = .seconds(2)
    static let meshRoutesSpacing: TimeInterval = 1

    /// Reads `mesh_status` every `meshRoutesInterval` and, when `tunnel.routesVersion` changed, applies the routes and
    /// the internal domain names' DNS as the tunnel's network settings, at least `meshRoutesSpacing` apart.
    private func watchMeshRoutes(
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
            self.submitSettings(candidate, incarnation: incarnation) { [weak self, weak session] error in
                guard let self, let session, self.settingsWriter.isCurrent(incarnation), self.session === session else {
                    return
                }
                if error == nil {
                    applying = false
                    applied = tunnel
                    if besideProxy != nil {
                        self.meshLedger.applied(tunnel)
                        existingGuard(session)?.seal([])
                    }
                    self.events.record("mesh routes \(tunnel.routes.count), version \(tunnel.routesVersion)")
                    return
                }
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
        }
        meshRoutesTimer = timer
        timer.resume()
    }

    override func stopTunnel(with reason: NEProviderStopReason, completionHandler: @escaping () -> Void) {
        DispatchQueue.main.async { [weak self] in
            self?.stop(reason)
            completionHandler()
        }
    }

    private func stop(_ reason: NEProviderStopReason) {
        let stoppingSession = activeSession.exchange(nil)
        Self.log.notice("stopTunnel reason \(reason.rawValue, privacy: .public)")
        events.record("stopTunnel reason \(reason.rawValue)")
        settingsWriter.end()
        stableToken.set(nil)
        postStopNotification(reason)
        trafficStats.stop()
        scriptEvents.stop()
        pathObservation?.invalidate()
        pathObservation = nil
        lastPath = nil
        physicalNetwork.stop()
        meshRoutesTimer?.cancel()
        meshRoutesTimer = nil
        meshLedger = MeshAdapterLedger()
        meshBesideProxy = false
        // The recorder and script relay have drained their queues. Drain input before the final capture.
        packetIngress.detach()
        if let stoppingSession {
            saveCaptureOnStop(stoppingSession)
            stoppingSession.stop()
        }
        startedAt = nil
        sleptAt = nil
        reloadBase = nil
        runningConfig = nil
        #if os(macOS)
        boundInterface.stop()
        if turnedForwardingOn {
            turnedForwardingOn = false
            let restored = IPv4Forwarding.set(false)
            events.record("gateway: ip forwarding \(restored ? "off again" : "could not be turned off")")
        }
        #endif
        memoryPressure?.cancel()
        memoryPressure = nil
    }

    override func sleep(completionHandler: @escaping () -> Void) {
        DispatchQueue.main.async { [weak self] in
            defer { completionHandler() }
            guard let self, self.session != nil else { return }
            self.events.record("device sleep")
            self.sleptAt = Date()
            // Fewer timer wakes while the screen is off (iOS heat and battery).
            self.trafficStats.setSleeping(true)
            self.scriptEvents.setSleeping(true)
        }
    }

    /// Connections from before the sleep may point at a path that is gone (the NAT mapping expired, the device
    /// moved): pooled sessions are always dropped, open connections too after a long sleep.
    override func wake() {
        DispatchQueue.main.async { [weak self] in
            guard let self, let session = self.session else { return }
            let slept = self.sleptAt.map { Date().timeIntervalSince($0) } ?? 0
            self.sleptAt = nil
            self.events.record("device wake after \(Int(slept)) s")
            self.trafficStats.setSleeping(false)
            self.scriptEvents.setSleeping(false)
            self.resetEngine(NetworkRecovery.afterWake(sleptFor: slept), reason: "wake", session: session)
            self.scriptEvents.poll()
        }
    }

    /// Only fixed reasons and codes are logged, never the profile or keys.
    static let log = Logger(subsystem: "networkcore.packet-tunnel", category: "tunnel")

    /// Traffic statistics have their own queue. Messages touching the running profile or runtime are ordered
    /// with start, watcher updates, and stop on the lifecycle queue.
    override func handleAppMessage(_ messageData: Data, completionHandler: ((Data?) -> Void)?) {
        let message = TunnelAppMessage.decode(messageData)
        // While the release gate is closed the engine is asked for no mesh command but stopping.
        if case let .control(request) = message,
           let refusal = EmbeddedRuntimeConfig.meshGateControlRefusal(request)
        {
            completionHandler?(refusal)
            return
        }
        switch message {
        case .trafficStats:
            completionHandler?(trafficStats.snapshot())
        case .clearTrafficStats:
            completionHandler?(trafficStats.clear())
        default:
            DispatchQueue.main.async { [weak self] in
                guard let self else {
                    completionHandler?(nil)
                    return
                }
                self.replyToLifecycleMessage(message, completionHandler: completionHandler)
            }
        }
    }

    private func replyToLifecycleMessage(_ message: TunnelAppMessage, completionHandler: ((Data?) -> Void)?) {
        dispatchPrecondition(condition: .onQueue(.main))
        switch message {
        case .runtimeStatus:
            completionHandler?(session?.statusJSON())
        case let .control(request) where RuntimeControl.waitsForNetwork(request):
            // Off the main queue, which stop, the watchers and the other messages need. The closure keeps the
            // session until the answer is in.
            let current = session
            DispatchQueue.global(qos: .utility).async {
                completionHandler?(current?.control(request))
            }
        case let .control(request):
            // Rollback bypasses key deletion. Record the original app command for outcome tracking.
            let answer = session?.control(withMeshKeys(request))
            meshOutcome.record(request: request, answer: answer)
            completionHandler?(answer)
        case .meshStatusWithCapabilities:
            completionHandler?(meshStatusWithCapabilities())
        case .trafficStats, .clearTrafficStats:
            return
        case .httpsDecryption:
            completionHandler?(session == nil ? nil : httpsDecryption.encoded())
        case .routing:
            completionHandler?(session == nil ? nil : routingState.encoded())
        case let .notificationSettings(data):
            applyNotificationSettings(NotificationSettings.fromProfileValue(data))
            completionHandler?(Data("ok".utf8))
        case let .reloadLocalRules(value):
            completionHandler?(reloadLocalRules(value))
        case let .startSecrets(value):
            completionHandler?(keepStartSecrets(value))
        case .diagnostics:
            let diagnostics = TunnelDiagnostics(
                runtimeStatus: session?.statusJSON().flatMap { String(data: $0, encoding: .utf8) },
                memoryFootprintBytes: Self.memoryFootprint(),
                peakMemoryFootprintBytes: Self.peakMemoryFootprint(),
                memoryAvailableBytes: Self.memoryAvailable(),
                uptimeSeconds: startedAt.map { Date().timeIntervalSince($0) },
                handshake: EmbeddedRuntimeSession.reportedHandshake(),
                events: events.snapshot(),
                engineMetrics: RuntimeControl.decode(
                    RuntimeControl.Metrics.self,
                    from: session?.control(RuntimeControl.metrics(anonymous: true).request)
                )?.text
            )
            completionHandler?(try? diagnostics.encoded())
        }
    }

    private func meshStatusWithCapabilities() -> Data? {
        guard MeshSupport.enabled, let current = session,
              let status = current.control(RuntimeControl.meshStatus.request)
        else { return nil }
        let capabilities = MeshSupport.v04Enabled ? current.control(MeshSupport.capabilitiesRequest) : nil
        // A network the engine now runs is no longer refused.
        meshOutcome.settle(status: status)
        let outcome = meshOutcome.isClear ? nil : meshOutcome
        var reply = meshBesideProxy
            ? TunnelMeshStatus(
                status: MeshProxyCoexistence.status(status, ledger: meshLedger),
                capabilities: MeshProxyCoexistence.capabilities(capabilities, ledger: meshLedger),
                meshOutcome: outcome
            )
            : TunnelMeshStatus(status: status, capabilities: capabilities, meshOutcome: outcome)
        #if os(macOS)
        reply.automaticPorts = meshJoinedNetworks.reduce(into: [:]) { $0[$1.name] = $1.automaticPort }
        #endif
        return session === current ? (try? JSONEncoder().encode(reply)) : nil
    }

    /// Creates the runtime and returns it with the config it runs. When the config with the subscription's rules is
    /// over the engine's size budget (`EngineBudget`) or the engine refuses it, or there are none, the selected node
    /// runs alone (`EmbeddedRuntimeConfig.selectedNodeAlone()`); `routingState` says which, for the app.
    private func makeSession(
        _ config: EmbeddedRuntimeConfig,
        mitmPlugins: [String],
        mitmScripts: [String: String],
        mitmResources: [String: Data]
    ) throws -> (EmbeddedRuntimeSession, EmbeddedRuntimeConfig) {
        let resourceAssets = Self.resourceAssets(mitmResources)
        guard config.routing != nil else {
            routingState = RoutingState(status: .unused)
            let alone = config.selectedNodeAlone()
            let session = try makeMeshedSession(
                alone, mitmPlugins: mitmPlugins, mitmScripts: mitmScripts, resourceAssets: resourceAssets
            )
            return (session, alone)
        }
        do {
            // Measured without decryption first: the rules go before the plugins, which `makeRuntimeSession`
            // leaves out when only they do not fit.
            _ = try EngineBudget.encoded(config.withoutMitm())
            let session = try makeMeshedSession(
                config, mitmPlugins: mitmPlugins, mitmScripts: mitmScripts, resourceAssets: resourceAssets
            )
            routingState = RoutingState(status: .on, droppedRuleSets: droppedRuleSets)
            return (session, config)
        } catch let tooLarge as EngineBudget.TooLarge {
            events.record("subscription rules off: config too large (\(tooLarge.bytes) of \(tooLarge.limit) bytes)")
            routingState = RoutingState(status: .off, reason: .tooLarge, bytes: tooLarge.bytes)
        } catch let failure as EmbeddedRuntimeSession.Failure {
            events.record("subscription rules off: runtime refused them (code \(failure.code))")
            routingState = RoutingState(status: .off, reason: .refused)
        } catch {
            events.record("subscription rules off: runtime refused them")
            routingState = RoutingState(status: .off, reason: .refused)
        }
        let alone = config.selectedNodeAlone()
        let session = try makeMeshedSession(
            alone, mitmPlugins: mitmPlugins, mitmScripts: mitmScripts, resourceAssets: resourceAssets
        )
        return (session, alone)
    }

    /// Injects the extension's key and instance ID into `mesh_save_network`. A normal removal deletes the stored key.
    /// Requests without available key material pass through to the engine, which may refuse them.
    private func withMeshKeys(_ request: Data) -> Data {
        guard var object = (try? JSONSerialization.jsonObject(with: request)) as? [String: Any],
              let command = object["cmd"] as? String
        else {
            return request
        }
        if let rollback = RuntimeControl.unwrappedMeshRollback(object) { return rollback }
        if command == "mesh_remove_network", let name = object["network"] as? String {
            MeshKeyStore.removeKey(name)
            return request
        }
        #if os(macOS)
        if command == "mesh_save_network" { session?.meshIngress.protectSave(request) }
        #endif
        guard command == "mesh_save_network", MeshSupport.enabled,
              var config = object["config"] as? [String: Any],
              let name = (config["network"] as? [String: Any])?["name"] as? String,
              let key = try? MeshKeyStore.ensurePrivateKey(name),
              let instanceID = try? MeshKeyStore.ensureInstanceID()
        else {
            return request
        }
        var node = config["node"] as? [String: Any] ?? [:]
        node["private_key"] = key
        node["instance_id"] = instanceID
        config["node"] = node
        object["config"] = config
        // The engine can borrow an unescaped key directly from its JSON input.
        return (try? JSONSerialization.data(withJSONObject: object, options: [.withoutEscapingSlashes])) ?? request
    }

    /// The joined mesh networks the profile names (`TunnelProfileKeys.meshNetworks`) as `routing.outbounds` entries,
    /// each with its secret from the start secrets or the shared Keychain. A network without a readable secret is
    /// left out, and the diagnostics say how many.
    private func readMeshOutbounds(_ value: Data?, saved savedValue: Data?) -> [String: [String: JSONValue]] {
        if MeshSupport.enabled {
            // The app cannot reach the extension's key store: keys of networks it removed since are deleted here. A profile
            // without the list (an older app) prunes nothing.
            if let saved = MeshNetworkLibrary.savedNames(fromProfileValue: savedValue) {
                MeshKeyStore.prune(keeping: saved)
            }
        }
        let networks = MeshNetworkLibrary.gatedNetworks(fromProfileValue: value)
        meshJoinedNetworks = networks
        meshOutcome = TunnelMeshOutcome()
        guard !networks.isEmpty else {
            return [:]
        }
        let handed = startSecrets?.meshSecrets
        // The extension makes and keeps the keys itself (`MeshKeyStore`, extension-only storage). A key or the
        // instance id that cannot be read or is not valid leaves that network out: it is never replaced.
        var keyFailures: [String] = []
        let built = MeshNetworkLibrary.outbounds(networks, secret: { name in
            handed?[name] ?? MeshNetworkLibrary.secret(name)
        }, keys: { name in
            do {
                return (try MeshKeyStore.ensurePrivateKey(name), try MeshKeyStore.ensureInstanceID())
            } catch {
                keyFailures.append(name)
                return nil
            }
        })
        var outbounds = built.outbounds
        let missing = built.missing
        for name in keyFailures {
            outbounds.removeValue(forKey: MeshNetwork(name: name, config: "", joined: true).outboundKey)
        }
        meshOutcome.leftOut = keyFailures + missing
        if !keyFailures.isEmpty {
            events.record("mesh: \(keyFailures.count) networks without a usable key left out")
        }
        if !missing.isEmpty {
            events.record("mesh: \(missing.count) networks without a secret left out")
        }
        return outbounds
    }

    /// Creates the runtime for `config` with the joined mesh networks (`EmbeddedRuntimeConfig.withMesh`), or without
    /// them when the engine refuses them: mesh is an extra, as HTTPS decryption is. The running config the caller
    /// keeps is `config` alone, since the app changes mesh networks in the engine directly.
    private func makeMeshedSession(
        _ config: EmbeddedRuntimeConfig,
        mitmPlugins: [String],
        mitmScripts: [String: String],
        resourceAssets: [String: String]
    ) throws -> EmbeddedRuntimeSession {
        let meshed = config.withMesh(meshOutbounds)
        // Each attempt starts clear: a later start that takes the networks is not shown as refused.
        meshOutcome.rejectedCode = nil
        if meshed != config {
            do {
                let session = try makeRuntimeSession(
                    meshed, mitmPlugins: mitmPlugins, mitmScripts: mitmScripts, resourceAssets: resourceAssets
                )
                #if os(macOS)
                meshOutbounds.values.forEach(session.meshIngress.protect)
                #endif
                events.record("mesh on, \(meshOutbounds.count) networks")
                return session
            } catch let failure as EmbeddedRuntimeSession.Failure {
                events.record("mesh off: runtime refused it (code \(failure.code))")
                meshOutcome.rejectedCode = Int(failure.code)
            }
        } else if !meshOutbounds.isEmpty {
            events.record("mesh off: whole-device tunnel")
        }
        return try makeRuntimeSession(
            config, mitmPlugins: mitmPlugins, mitmScripts: mitmScripts, resourceAssets: resourceAssets
        )
    }

    /// Creates the runtime, decrypting HTTPS for the enabled plugins when the device root is in the Keychain and
    /// running the scripts the user allowed. HTTPS decryption is an extra: when the scripts are refused the tunnel
    /// retries without them, when the root is missing or the runtime refuses the plugins it starts without
    /// decryption, and the reason goes to the diagnostics.
    private func makeRuntimeSession(
        _ config: EmbeddedRuntimeConfig,
        mitmPlugins: [String],
        mitmScripts: [String: String],
        resourceAssets: [String: String]
    ) throws -> EmbeddedRuntimeSession {
        if !mitmPlugins.isEmpty {
            do {
                // Over the engine's plugin budget it would refuse the whole decryption section.
                try EngineBudget.checkDecryption(mitmPlugins)
                if let authority = try mitmAuthority() {
                    if !mitmScripts.isEmpty {
                        do {
                            let session = try EmbeddedRuntimeSession(
                                config: EngineBudget.encoded(config.withMitm(
                                    plugins: mitmPlugins,
                                    authority: authority,
                                    scriptAssets: try Self.scriptAssets(mitmScripts),
                                    resourceAssets: resourceAssets,
                                    scriptStorePath: try Self.scriptStoreURL().path
                                )),
                                packetFlow: packetFlow
                            )
                            events.record("https decryption on, \(mitmPlugins.count) plugins, \(mitmScripts.count) scripts")
                            httpsDecryption = HttpsDecryptionState(
                                status: .on, plugins: mitmPlugins.count, rootFingerprint: authority.sha256Fingerprint
                            )
                            return session
                        } catch let failure as EmbeddedRuntimeSession.Failure {
                            events.record("scripts off: runtime refused them (code \(failure.code))")
                        } catch let tooLarge as EngineBudget.TooLarge {
                            events.record("scripts off: config too large (\(tooLarge.bytes) of \(tooLarge.limit) bytes)")
                        } catch {
                            events.record("scripts off: could not write them")
                        }
                    }
                    let session = try EmbeddedRuntimeSession(
                        config: EngineBudget.encoded(config.withMitm(
                            plugins: mitmPlugins, authority: authority, resourceAssets: resourceAssets
                        )),
                        packetFlow: packetFlow
                    )
                    events.record("https decryption on, \(mitmPlugins.count) plugins")
                    httpsDecryption = HttpsDecryptionState(
                        status: .on, plugins: mitmPlugins.count, rootFingerprint: authority.sha256Fingerprint
                    )
                    return session
                }
                events.record("https decryption off: no root certificate")
                httpsDecryption = HttpsDecryptionState(status: .off, reason: .noRoot, plugins: mitmPlugins.count)
            } catch let failure as MitmCertificateStore.Failure {
                events.record("https decryption off: root certificate unavailable (keychain status \(failure.status))")
                httpsDecryption = HttpsDecryptionState(status: .off, reason: .rootUnavailable, plugins: mitmPlugins.count)
            } catch let tooLarge as EngineBudget.TooLarge {
                events.record("https decryption off: plugins too large (\(tooLarge.bytes) of \(tooLarge.limit) bytes)")
                httpsDecryption = HttpsDecryptionState(
                    status: .off, reason: .tooLarge, plugins: mitmPlugins.count, bytes: tooLarge.bytes
                )
            } catch let failure as EmbeddedRuntimeSession.Failure {
                events.record("https decryption off: runtime refused the plugins (code \(failure.code))")
                httpsDecryption = HttpsDecryptionState(status: .off, reason: .refused, plugins: mitmPlugins.count)
            } catch {
                events.record("https decryption off: setup failed")
                httpsDecryption = HttpsDecryptionState(status: .off, reason: .setupFailed, plugins: mitmPlugins.count)
            }
        } else {
            httpsDecryption = HttpsDecryptionState(status: .unused)
        }
        return try EmbeddedRuntimeSession(config: EngineBudget.encoded(config.withoutMitm()), packetFlow: packetFlow)
    }
}
