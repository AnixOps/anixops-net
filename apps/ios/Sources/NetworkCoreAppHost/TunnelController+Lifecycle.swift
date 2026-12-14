import Foundation
import NetworkCoreBridge
import NetworkExtension
import Observation
#if os(iOS)
import BackgroundTasks
import WidgetKit
#elseif os(macOS)
import AppKit
#endif

extension TunnelController {
    /// What the proxy's switch shows while the tunnel runs for the mesh alone: off, but while the VPN stops.
    static func proxyStatus(whileMeshOnly status: NEVPNStatus) -> NEVPNStatus {
        status == .invalid ? .invalid : .disconnected
    }

    /// Whether a saved mesh network is joined and this build's engine runs mesh networks.
    var meshJoined: Bool {
        MeshSupport.available && MeshNetworkLibrary.load().contains(where: \.joined)
    }

    /// Marks the profile as running for the mesh alone, or for the proxy too, and restarts a running tunnel with it
    /// when `restarting`; runs in `profileWrites`. False when the profile could not be saved.
    @discardableResult
    private func setMeshOnly(_ on: Bool, restarting: Bool) async -> Bool {
        do {
            _ = try await writeProfile { target in
                guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                    return false
                }
                var configuration = tunnelProtocol.providerConfiguration ?? [:]
                guard (configuration[TunnelProfileKeys.meshOnly] as? Bool == true) != on else {
                    return false
                }
                if on {
                    configuration[TunnelProfileKeys.meshOnly] = true
                } else {
                    configuration.removeValue(forKey: TunnelProfileKeys.meshOnly)
                }
                tunnelProtocol.providerConfiguration = configuration
                target.protocolConfiguration = tunnelProtocol
                return true
            }
        } catch {
            message = String(localized: "保存组网网络到 VPN 配置失败") + Self.errorCode(error)
            refresh()
            return false
        }
        refresh()
        if restarting {
            restart()
        }
        return true
    }

    /// Joining a network while the VPN is off starts it for the mesh alone; leaving the last joined network while it
    /// runs for the mesh alone stops it (docs/mesh-ui.md, 入口与导航: the VPN is up while either is on). The running
    /// engine takes joins and leaves itself (`MeshModel`); this only starts or stops the VPN around them.
    func meshJoinedChanged(joining request: (name: String, removalToken: UUID?)? = nil) async {
        await writing {
            guard let vpnRemovalToken, request == nil || request?.removalToken == vpnRemovalToken else { return }
            if vpnConnection == .disconnected || vpnConnection == .invalid {
                guard MeshSupport.available, let decision = Self.meshConnectionDecision(joining: request?.name) else {
                    return
                }
                guard manager != nil || subscriptionsRead else {
                    message = Self.subscriptionsUnreadText
                    return
                }
                guard VPNConfigurationRemoval.beginConnect(
                    automatic: (decision == .automatic ? VPNConfigurationEntry.automaticMeshJoin : .explicitMeshJoin).isAutomatic
                ) else { return }
                if manager == nil {
                    if let groups = subscriptions.withSelectedNode(unlessDirectExit: usesDirectExit) {
                        guard await saveActiveProfile(groups) else { return }
                        store(groups)
                    } else if !(await saveDirectProfile()) {
                        return
                    }
                }
                guard await setMeshOnly(true, restarting: false) else {
                    return
                }
                await start()
            } else if meshOnly, !meshJoined {
                // As the user's disconnect: On Demand would start it again.
                await disconnectNow()
            }
        }
    }

    /// Writes the joined mesh networks (`MeshNetworkLibrary`) into the profile for the next start, without a
    /// restart: the running engine already took the change (`mesh_save_network`, `mesh_join`, R23). On macOS the
    /// running extension gets their secrets with the start secrets. False when the profile could not be saved.
    func applyMeshNetworks() async -> Bool {
        await profileWrites.run { () async -> Bool in
            let value = MeshNetworkLibrary.gatedProfileValue(MeshNetworkLibrary.load())
            let names = MeshSupport.enabled ? MeshNetworkLibrary.savedNamesValue(MeshNetworkLibrary.load()) : nil
            do {
                _ = try await writeProfile { target in
                    // Without a profile the next import picks them up.
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    guard configuration[TunnelProfileKeys.meshNetworks] as? Data != value
                        || configuration[TunnelProfileKeys.meshSavedNames] as? Data != names
                    else {
                        return false
                    }
                    if let names {
                        configuration[TunnelProfileKeys.meshSavedNames] = names
                    } else {
                        configuration.removeValue(forKey: TunnelProfileKeys.meshSavedNames)
                    }
                    if let value {
                        configuration[TunnelProfileKeys.meshNetworks] = value
                    } else {
                        configuration.removeValue(forKey: TunnelProfileKeys.meshNetworks)
                    }
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = String(localized: "保存组网网络到 VPN 配置失败") + Self.errorCode(error)
                refresh()
                return false
            }
            refresh()
            handOverStartSecrets()
            return true
        }
    }

    /// Whether a tunnel is running or coming up, so there is a core to restart.
    var canRestartCore: Bool {
        switch connection {
        case .connected, .connecting, .reasserting:
            return true
        default:
            return false
        }
    }

    /// 重启内核 (清单 S9): stops the tunnel and starts it again on the saved configuration, in `profileWrites` so it
    /// follows the writes before it. Capture, if on, comes back with it (`restart()`).
    func restartCore() async {
        guard canRestartCore else {
            return
        }
        logApp(String(localized: "重启内核"))
        await profileWrites.run {
            restart()
        }
    }

    /// Connects unless the tunnel is up, coming up or still stopping: what "Retry" and `anixops://connect` ask for.
    /// Never a disconnect, unlike `toggle()`: a stop card's Retry tapped after On Demand reconnected leaves the
    /// tunnel up.
    func connect(automatic: Bool = false) {
        guard !isConnected, connection != .disconnecting else {
            return
        }
        toggle(automatic: automatic)
    }

    /// Connects, or disconnects while the tunnel is up, as the switch shows it now. The connect or disconnect runs in
    /// `profileWrites`, on the VPN configuration as saved when its turn comes.
    func toggle(automatic: Bool = false) {
        guard let vpnRemovalToken, !automatic || mayRun(.automaticConnect) else {
            return
        }
        let connects = !isConnected
        #if DEBUG
        if Self.isDemo {
            // The demo has no tunnel behind it: the switch flips the made-up state, so a UI test sees the app answer.
            connection = connects ? .connected : .disconnected
            vpnConnection = connection
            connectedSince = connects ? Self.demoClock.addingTimeInterval(-4521) : nil
            runtimeStatus = connects ? Self.demoRuntimeStatus : nil
            return
        }
        #endif
        logApp(connects ? String(localized: "请求连接") : String(localized: "请求断开"))
        Task {
            await writing {
                guard self.vpnRemovalToken == vpnRemovalToken else { return }
                if connects {
                    guard !isConnected, VPNConfigurationRemoval.beginConnect(automatic: automatic) else { return }
                    await connectNow()
                } else {
                    await disconnectNow()
                }
            }
        }
    }

    /// Starts the tunnel unless it is up already; runs in `profileWrites`.
    private func connectNow() async {
        if meshOnly, vpnConnection != .disconnected, vpnConnection != .invalid {
            // The VPN runs for the mesh: it goes on with the proxy added (R23).
            await setMeshOnly(false, restarting: true)
            return
        }
        if meshOnly {
            // A profile left marked while the VPN is down connects the proxy as usual.
            await setMeshOnly(false, restarting: false)
        }
        guard let manager else {
            if usesDirectExit {
                // Debug mode needs no node: save the direct profile, then connect.
                if await saveDirectProfile() {
                    await start()
                }
            } else if let groups = subscriptions.withSelectedNode() {
                // Nodes are imported but no VPN profile is saved yet (or it was removed in Settings): save the
                // profile for the selected node, then connect.
                await saveProfileAndStart(groups)
            } else {
                notice = AppNotice(text: String(localized: "请先导入节点"), actions: [.importNode])
            }
            return
        }
        guard manager.isEnabled else {
            // Turning on another VPN app in Settings disables this profile. The coordinator then reports the
            // tunnel as unavailable, and the button used to do nothing at all: re-enable the profile first, the
            // same way the widget and Shortcuts paths do.
            await enableAndStart()
            return
        }
        guard coordinator.canStartTunnel else {
            message = String(localized: "无法启动隧道")
            return
        }
        await start()
    }

    /// Stops the tunnel; runs in `profileWrites`. On Demand would start it again right away, so the user's
    /// disconnect turns it off first, whoever turned it on: the app, the widget, Control Center or Shortcuts. A
    /// restart the app had begun ends here too.
    private func disconnectNow() async {
        if !meshOnly, meshJoined {
            // The mesh stays on: the VPN goes on without the proxy (R23).
            await copyLiveCaptureBeforeStop()
            await setMeshOnly(true, restarting: true)
            return
        }
        restartAfterStop = false
        restartStartQueued = false
        resumeCapture = false
        // The tunnel seals its capture as it stops; a last copy now lets the app show all of it right away.
        await copyLiveCaptureBeforeStop()
        do {
            try await writeProfile { target in
                guard target.isOnDemandEnabled else {
                    return false
                }
                target.isOnDemandEnabled = false
                return true
            }
        } catch {
            message = String(localized: "无法关闭自动重连") + Self.errorCode(error)
        }
        manager?.connection.stopVPNTunnel()
    }

    /// Saves new reconnect and Wi-Fi settings and puts them in the VPN configuration. On Demand stays as it was: on
    /// while the user keeps the tunnel up, off after they disconnected.
    func setOnDemand(_ next: OnDemandSettings) async {
        guard next != onDemand else {
            return
        }
        onDemand = next
        next.save()
        await profileWrites.run {
            do {
                try await writeProfile { target in
                    next.apply(to: target, active: target.isOnDemandEnabled || isConnected)
                    return true
                }
            } catch {
                message = String(localized: "保存自动重连设置失败") + Self.errorCode(error)
            }
            refresh()
        }
    }

    /// Turns the profile on again, then starts it; runs in `profileWrites`.
    private func enableAndStart() async {
        do {
            try await writeProfile { target in
                target.isEnabled = true
                onDemand.apply(to: target, active: true)
                return true
            }
        } catch {
            message = String(localized: "无法启动隧道") + Self.errorCode(error)
            refresh()
            return
        }
        refresh()
        await start()
    }

    /// Saves the profile for the selected node, then starts it; runs in `profileWrites`.
    private func saveProfileAndStart(_ groups: SubscriptionGroups) async {
        guard await saveActiveProfile(groups) else {
            return
        }
        store(groups)
        guard manager != nil else {
            message = String(localized: "无法启动隧道")
            return
        }
        await start()
    }

    /// Starts the saved tunnel; runs in `profileWrites`.
    func start() async {
        #if os(macOS)
        // A newer build may carry a newer System Extension; activation replaces the running one first. When the user
        // still has to allow the extension, the tunnel starts by itself once they do.
        guard await activateSystemExtension(afterApproval: { [weak self] in
            guard let self else {
                return
            }
            Task {
                await self.startAfterApproval()
            }
        }) else {
            return
        }
        #endif
        await startNow()
    }

    #if os(macOS)
    /// The connect that waited for the user to allow the System Extension, in `profileWrites` like any other.
    private func startAfterApproval() async {
        await writing {
            guard mayRun(.systemExtensionApproval), manager != nil, !isConnected else {
                return
            }
            await startNow()
        }
    }
    #endif

    /// Starts the tunnel as saved now; runs in `profileWrites`.
    private func startNow() async {
        // The user wants the tunnel up: On Demand keeps it up from here, including after the extension crashes.
        if onDemand.rules != nil, manager?.isOnDemandEnabled == false {
            do {
                try await writeProfile { target in
                    guard !target.isOnDemandEnabled else {
                        return false
                    }
                    onDemand.apply(to: target, active: true)
                    return true
                }
            } catch {
                // Connecting still works; only the automatic reconnect is missing.
                message = String(localized: "无法开启自动重连") + Self.errorCode(error)
            }
        }
        guard let manager else {
            message = String(localized: "无法启动隧道")
            return
        }
        startTunnel(manager)
    }

    private func startTunnel(_ manager: NETunnelProviderManager) {
        userStartedAt = Date()
        do {
            try manager.connection.startVPNTunnel(options: Self.startOptions(for: manager))
            message = nil
        } catch {
            message = String(localized: "无法启动隧道")
        }
    }

    /// Shown while macOS waits for the user to allow the extension.
    static let systemExtensionApprovalText = String(
        localized: "请在“系统设置 › 通用 › 登录项与扩展 › 网络扩展”中允许 AnixOps Net，然后再连接"
    )

    /// On macOS the tunnel may be a System Extension, which runs as root and cannot read the user's Keychain, so
    /// the app hands over the node key, node library and MITM root at start (`TunnelStartSecrets`). iOS shares the
    /// Keychain with the extension and passes no secrets.
    /// Every start from the app is the user's own (`AutoReconnect.userStart`): it goes ahead even after reconnecting
    /// stopped, and counts failed starts from one again.
    static func startOptions(for manager: NETunnelProviderManager) -> [String: NSObject] {
        #if os(macOS)
        return AutoReconnect.userStart(TunnelStartSecrets.fromKeychain(nodeKeyVersion: nodeKeyVersion(of: manager)).options)
        #else
        return AutoReconnect.userStart()
        #endif
    }

    /// The node key version the saved profile names (`TunnelProfileKeys.nodeKeyVersion`); nil for a profile from
    /// before key versions.
    static func nodeKeyVersion(of manager: NETunnelProviderManager) -> String? {
        (manager.protocolConfiguration as? NETunnelProviderProtocol)?
            .providerConfiguration?[TunnelProfileKeys.nodeKeyVersion] as? String
    }

    /// macOS: hands the start secrets of the profile saved now to the running System Extension
    /// (`TunnelAppMessage.startSecrets`), which keeps them for the starts the system makes without options (On
    /// Demand, after a restart or a crash, at login, from System Settings). Without this, a profile saved again
    /// while the tunnel runs (a node picked by the rules, an import, a subscription update, new plugins) names a
    /// node key version the kept copy does not have, and the next such start fails, as a root process cannot read
    /// the Keychain. Called after every saved write, every change of the node library, a new MITM root or license,
    /// and when the tunnel comes up. Messages go out in call order, so the last one sent is the newest. While the
    /// tunnel is not running nothing can be sent: a start that then fails on the old copy is started again with
    /// options (`startAfterStaleCopy`). Nothing here is logged.
    func handOverStartSecrets() {
        #if os(macOS)
        #if DEBUG
        if Self.isDemo {
            return
        }
        #endif
        guard let manager, let session = manager.connection as? NETunnelProviderSession else {
            handedOverStartSecrets = nil
            return
        }
        switch manager.connection.status {
        case .connected, .reasserting:
            break
        case .connecting:
            // The start's own options carry the values; `refresh()` hands over once it is connected.
            return
        default:
            handedOverStartSecrets = nil
            return
        }
        let secrets = TunnelStartSecrets.fromKeychain(nodeKeyVersion: Self.nodeKeyVersion(of: manager))
        guard let data = secrets.encoded(), data != handedOverStartSecrets else {
            return
        }
        handedOverStartSecrets = data
        do {
            try session.sendProviderMessage(TunnelAppMessage.startSecrets(data).encoded) { [weak self] answer in
                guard !TunnelStartSecrets.handOverAccepted(answer) else {
                    return
                }
                // Not kept (an extension older than the message, or the write failed): try again next time.
                Task { @MainActor in
                    if self?.handedOverStartSecrets == data {
                        self?.handedOverStartSecrets = nil
                    }
                }
            }
        } catch {
            handedOverStartSecrets = nil
        }
        #endif
    }

    #if os(macOS)
    /// The system's record of why the tunnel last stopped, with its underlying errors; nil when there is none.
    func lastStopDescription() async -> String? {
        guard let connection = manager?.connection else {
            return nil
        }
        return await withCheckedContinuation { continuation in
            connection.fetchLastDisconnectError { error in
                continuation.resume(returning: error.map { Self.describe(disconnectError: $0 as NSError) })
            }
        }
    }

    /// When the app becomes active: a start the system made while the app was in the background may have failed on
    /// a stale copy of the start secrets (`startAfterStaleCopy`).
    func checkStaleStartSecrets() {
        Task {
            await writing {
                guard manager?.connection.status == .disconnected else {
                    return
                }
                _ = startAfterStaleCopy(failure: await lastStopDescription(), requiresOnDemand: true)
            }
        }
    }

    /// Starts the tunnel with options once more after a start failed because the System Extension's copy of the start
    /// secrets belongs to an older profile (`TunnelStartSecrets.staleCopyReason`): the profile was saved again while
    /// the tunnel was not running (a new node key version, a new HTTPS decryption payload after a plugin or debug
    /// mapping change, or a new MITM root), and the system then started it without the app. Once for each saved
    /// profile, so a start that fails again does not loop; `requiresOnDemand` (on launch and on becoming active)
    /// leaves a tunnel the user turned off alone. Runs in `profileWrites`. Returns whether it started the tunnel.
    func startAfterStaleCopy(failure: String?, requiresOnDemand: Bool) -> Bool {
        guard mayRun(.staleCopyRestart), let manager, manager.isEnabled, manager.connection.status == .disconnected,
              !requiresOnDemand || manager.isOnDemandEnabled
        else {
            return false
        }
        let configuration = (manager.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
        let profile = TunnelStartSecrets.staleCopyProfileStamp(
            nodeKeyVersion: Self.nodeKeyVersion(of: manager),
            mitmBundle: configuration?[TunnelProfileKeys.mitmBundle] as? Data,
            mitmRoot: configuration?[TunnelProfileKeys.mitmRootFingerprint] as? String
        )
        guard TunnelStartSecrets.retriesStaleCopy(
            failure: failure, profile: profile, retriedProfile: staleCopyRetriedProfile
        ) else {
            return false
        }
        staleCopyRetriedProfile = profile
        startTunnel(manager)
        return true
    }
    #endif

    /// Developer ID builds carry the tunnel as a System Extension, which macOS loads only after the app asks and the
    /// user allows it. Returns false, with the reason in `message`, when it is not active. While the user has not
    /// allowed it yet the request stays open: `allowPending` returns true anyway (saving a profile does not need
    /// the extension), and `afterApproval` runs once the user allows it. Builds whose tunnel is an app extension
    /// (iOS, Mac App Store) have nothing to activate.
    func activateSystemExtension(allowPending: Bool = false, afterApproval: (() -> Void)? = nil) async -> Bool {
        #if os(macOS)
        guard !systemExtensionActive, let identifier = Self.systemExtensionIdentifier() else {
            return true
        }
        if afterApproval != nil {
            afterSystemExtensionApproval = afterApproval
        }
        if systemExtensionPending {
            message = Self.systemExtensionApprovalText
            return allowPending
        }
        let outcome = await SystemExtensionActivation.run(identifier) { [weak self] late in
            self?.systemExtensionFinished(late)
        }
        if outcome == .needsApproval {
            systemExtensionPending = true
            message = Self.systemExtensionApprovalText
            return allowPending
        }
        return systemExtensionFinished(outcome)
        #else
        return true
        #endif
    }

    #if os(macOS)
    /// Records the activation's final outcome, with the reason in `message` when it failed, and starts the tunnel
    /// when a connect waited for the user's approval. Returns whether the extension is active.
    @discardableResult
    private func systemExtensionFinished(_ outcome: SystemExtensionActivation.Outcome) -> Bool {
        let waited = systemExtensionPending
        systemExtensionPending = false
        let next = afterSystemExtensionApproval
        afterSystemExtensionApproval = nil
        switch outcome {
        case .activated:
            systemExtensionActive = true
            if message == Self.systemExtensionApprovalText {
                message = nil
            }
            if waited {
                next?()
            }
            return true
        case .needsApproval:
            systemExtensionPending = true
            afterSystemExtensionApproval = next
            message = Self.systemExtensionApprovalText
        case .needsRestart:
            message = String(localized: "网络扩展将在重启 Mac 后生效")
        case .notInApplications:
            message = String(localized: "请先把 AnixOps Net 拖进“应用程序”文件夹，从那里打开后再连接")
        case let .failed(code):
            message = String(localized: "无法启用网络扩展") + " (\(code))"
        }
        return false
    }
    #endif
}
