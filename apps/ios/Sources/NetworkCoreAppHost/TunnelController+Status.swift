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
    /// Reads the engine's per-node dial health: tells the user once when a node stopped because its server kept
    /// rejecting this client (expired subscription or wrong device time), and, only when the user turned the panel
    /// report on in Settings, hands the counts to the panel reporter. `network` is `wifi`, `cellular`, `ethernet`
    /// or `other`.
    func checkOutboundHealth(network: String) async {
        guard let health = RuntimeControl.decode(OutboundHealth.self, from: await control(.outboundHealth)) else {
            return
        }
        let stopped = health.stopped
        announcedStops.formIntersection(stopped.map(\.node))
        if let entry = stopped.first(where: { !announcedStops.contains($0.node) }) {
            announcedStops.insert(entry.node)
            let origin = subscriptions.origin(ofRuntimeNode: entry.node)
            let name = origin.map { $0.node.name.isEmpty ? $0.node.id : $0.node.name } ?? entry.node
            var actions: [AppNotice.Action] = [.resumeNode(entry.node)]
            if let group = origin?.group, group.url != nil {
                actions.append(.refreshSubscription(group.id))
            }
            notice = AppNotice(
                text: ClientReport.stoppedText(node: name, health: entry.health),
                detail: "fallback=\(entry.health.counts.fallback) skew=\(entry.health.clockSkewSecs.map(String.init) ?? "-")",
                actions: actions
            )
        }
        let store = ClientReportStore()
        guard store.isEnabled else {
            self.reporter?.retire()
            self.reporter = nil
            store.forgetIfDisabled()
            return
        }
        let reporter = self.reporter ?? ClientReporter(store: store)
        self.reporter = reporter
        reporter.offer(health, groups: subscriptions, network: network)
    }

    /// The panel report setting (off by default). Turning it on starts from the counts at the next look, so the
    /// time it was off is never reported; turning it off deletes the saved baseline. The stopped-node notice above
    /// stays either way: it is shown on this device only.
    func setPanelReport(enabled: Bool) {
        reporter?.retire()
        reporter = nil
        ClientReportStore().setEnabled(enabled)
    }

    /// Lets a stopped node dial again after the user fixed the time or the subscription.
    func resumeNode(_ node: String) async {
        announcedStops.remove(node)
        _ = await control(.resumeOutbound(node: node))
    }

    /// Sends a control request to the running engine (live traffic, the connection list). Nil while the tunnel is
    /// not connected, or when the engine refused the request. While a saved capture session is shown
    /// (`viewedCapture`), the requests that read capture and the connection list go to the app's capture viewer
    /// instead, connected or not.
    func control(_ command: RuntimeControl) async -> Data? {
        #if DEBUG
        if Self.isDemo {
            return Self.demoControl(command)
        }
        #endif
        if viewedCapture != nil, Self.readsCapture(command) {
            return await CaptureViewer.shared.control(command)
        }
        return await tunnelControl(command)
    }

    /// `control` sent to the running engine whatever the lists show.
    func tunnelControl(_ command: RuntimeControl) async -> Data? {
        #if DEBUG
        if Self.isDemo {
            return Self.demoControl(command)
        }
        #endif
        guard let session = manager?.connection as? NETunnelProviderSession, vpnConnection == .connected else {
            return nil
        }
        let answer: Data? = await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.control(command.request).encoded) { data in
                    continuation.resume(returning: data)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
        switch command {
        case .setCapture, .loadCapture:
            if let status = RuntimeControl.decode(PacketCapture.Status.self, from: answer) {
                captureOn = status.enabled
            } else if case .loadCapture = command {
                captureOn = false
            }
        default:
            break
        }
        return answer
    }

    /// Reads the mesh snapshot and capabilities together, from the VPN even when it runs only for mesh.
    func meshStatusWithCapabilities() async -> TunnelMeshStatus? {
        #if DEBUG
        if Self.isDemo {
            let capabilities = #"{"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests","mesh_region_request_state"],"mesh_commands":["mesh_set_paths","mesh_set_policy","mesh_set_relay","mesh_set_host_mode","mesh_advertise","mesh_withdraw"]}}"#
            return TunnelMeshStatus(status: Data(MeshDemo.status.utf8), capabilities: Data(capabilities.utf8))
        }
        #endif
        guard vpnConnection == .connected, let session = manager?.connection as? NETunnelProviderSession,
              session.status == .connected, let connectedDate = session.connectedDate
        else { return nil }
        let connection = TunnelMeshStatus.Connection(session: session, connectedDate: connectedDate)
        func send(_ message: TunnelAppMessage) async -> Data? {
            await withCheckedContinuation { continuation in
                do {
                    try session.sendProviderMessage(message.encoded) { data in
                        continuation.resume(returning: data)
                    }
                } catch {
                    continuation.resume(returning: nil)
                }
            }
        }
        func currentConnection() -> TunnelMeshStatus.Connection? {
            guard !Task.isCancelled, vpnConnection == .connected, let current = manager?.connection,
                  current.status == .connected, let currentDate = current.connectedDate
            else { return nil }
            return .init(session: current, connectedDate: currentDate)
        }

        let answer = await send(.meshStatusWithCapabilities)
        let current = currentConnection()
        if let paired = TunnelMeshStatus.decoded(from: answer, sentIn: connection, current: current) {
            return paired
        }
        // An older extension answers the new message with runtime status. Its legacy mesh read can still populate
        // the page, with no affirmative capabilities from that read or any earlier session.
        guard answer != nil, current == connection else { return nil }
        let status = await send(.control(RuntimeControl.meshStatus.request))
        guard currentConnection() == connection else { return nil }
        return status.map { TunnelMeshStatus(status: $0) }
    }

    /// A request from AI tools (`AgentGate.engineRequest`, docs/mcp-desktop.md) sent to the running engine as it is:
    /// never to the capture viewer or the demo data, and without the side effects `tunnelControl` keeps for the
    /// window's own requests (the gate lets through none that change anything). Nil while not connected, or when the
    /// extension gave no answer.
    func agentControl(_ request: Data) async -> Data? {
        guard let session = manager?.connection as? NETunnelProviderSession, connection == .connected else {
            return nil
        }
        return await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.control(request).encoded) { data in
                    continuation.resume(returning: data)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
    }

    /// The running extension's diagnostics, for AI tools' `logs`; nil while not connected.
    func agentDiagnostics() async -> TunnelDiagnostics? {
        guard let session = manager?.connection as? NETunnelProviderSession, connection == .connected else {
            return nil
        }
        return await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.diagnostics.encoded) { data in
                    continuation.resume(returning: data.flatMap { try? TunnelDiagnostics.decoded(from: $0) })
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
    }

    /// Whether the running tunnel decrypts HTTPS, as its extension set it up; nil while it is not running or from
    /// an extension older than the question.
    func httpsDecryptionState() async -> HttpsDecryptionState? {
        #if DEBUG
        if Self.isDemo {
            return HttpsDecryptionState(status: .on, plugins: 1)
        }
        #endif
        guard let session = manager?.connection as? NETunnelProviderSession, connection == .connected else {
            return nil
        }
        let answer: Data? = await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.httpsDecryption.encoded) { data in
                    continuation.resume(returning: data)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
        return HttpsDecryptionState.decoded(from: answer)
    }

    /// Whether the running tunnel routes by the rules, as its extension set it up; nil while it is not running or
    /// from an extension older than the question.
    func routingState() async -> RoutingState? {
        #if DEBUG
        if Self.isDemo {
            return nil
        }
        #endif
        guard let session = manager?.connection as? NETunnelProviderSession, connection == .connected else {
            return nil
        }
        let answer: Data? = await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.routing.encoded) { data in
                    continuation.resume(returning: data)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
        return RoutingState.decoded(from: answer)
    }

    /// Keeps `list` as the last connection list read from the running engine.
    func remember(_ list: RuntimeControl.Connections) {
        guard connection == .connected, list != lastConnections else {
            return
        }
        lastConnections = list
    }

    /// The extension's hourly traffic by host and policy (`clear` empties it first). Nil while the tunnel is not
    /// running, or when the extension is older than the statistics page. Each answer is also kept as
    /// `TrafficStatsCache`, which the statistics page shows while the tunnel is off.
    func trafficStats(clear: Bool = false) async -> TrafficStats? {
        guard let session = manager?.connection as? NETunnelProviderSession, isConnected else {
            return nil
        }
        let message: TunnelAppMessage = clear ? .clearTrafficStats : .trafficStats
        let data: Data? = await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(message.encoded) { data in
                    continuation.resume(returning: data)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
        guard let stats = data.flatMap({ try? TrafficStats.decoded(from: $0) }) else {
            return nil
        }
        TrafficStatsCache.store(stats)
        return stats
    }

    /// Asks the running extension for its sanitized runtime status.
    func refreshRuntimeStatus() {
        #if DEBUG
        if Self.isDemo {
            // The demo is connected without a tunnel; keep the made-up status so the page does not say it is not running.
            return
        }
        #endif
        guard let session = manager?.connection as? NETunnelProviderSession, connection == .connected else {
            runtimeStatus = nil
            return
        }
        do {
            try session.sendProviderMessage(TunnelAppMessage.runtimeStatus.encoded) { [weak self] data in
                let text = data.flatMap { String(data: $0, encoding: .utf8) }
                Task { @MainActor in
                    self?.runtimeStatus = text
                }
            }
        } catch {
            runtimeStatus = nil
        }
    }

    /// Asks the running extension for developer-mode diagnostics; clears them when it is not running.
    func refreshDiagnostics() {
        #if DEBUG
        if Self.isDemo {
            return
        }
        #endif
        guard let session = manager?.connection as? NETunnelProviderSession, isConnected else {
            diagnostics = nil
            return
        }
        do {
            try session.sendProviderMessage(TunnelAppMessage.diagnostics.encoded) { [weak self] data in
                let diagnostics = data.flatMap { try? TunnelDiagnostics.decoded(from: $0) }
                Task { @MainActor in
                    self?.diagnostics = diagnostics
                }
            }
        } catch {
            diagnostics = nil
        }
    }

    /// Reads the system's record of why the tunnel last stopped, for developer mode.
    func refreshLastDisconnectError() {
        manager?.connection.fetchLastDisconnectError { [weak self] error in
            let text = error.map { Self.describe(disconnectError: $0 as NSError) }
            Task { @MainActor in
                self?.lastDisconnectError = text
            }
        }
    }

    /// The saved profile's outbound protocol, without address or key.
    var outboundKind: String? {
        #if DEBUG
        if Self.isDemo {
            return "shadowsocks"
        }
        #endif
        let configuration = (manager?.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
        guard let data = configuration?[TunnelProfileKeys.runtimeConfig] as? Data else {
            return nil
        }
        return (try? EmbeddedRuntimeConfig.decoded(from: data))?.outboundKind
    }

    func refresh() {
        let saved = manager?.isEnabled == true && manager?.protocolConfiguration != nil
        coordinator.apply(Self.platformStatus(saved: saved))
        profileState = TunnelProfileState.of(
            hasConfiguration: manager?.protocolConfiguration != nil, isEnabled: manager?.isEnabled == true
        )
        let previous = connection
        meshOnly = (manager?.protocolConfiguration as? NETunnelProviderProtocol)?
            .providerConfiguration?[TunnelProfileKeys.meshOnly] as? Bool == true
        vpnConnection = manager?.connection.status ?? .invalid
        connection = meshOnly ? Self.proxyStatus(whileMeshOnly: vpnConnection) : vpnConnection
        connectedSince = connection == .connected ? manager?.connection.connectedDate : nil
        if isConnected, let notice, !notice.origin.applies(whileConnected: true) {
            // The tunnel is back (On Demand, the widget, Control Center): the stop card and its Retry are out of date.
            self.notice = nil
        }
        if connection == .connected || connection == .reasserting {
            if previous != .connected, previous != .reasserting {
                // Whatever the start was handed, the copy it keeps follows the profile saved now.
                handOverStartSecrets()
            }
        } else {
            handedOverStartSecrets = nil
        }
        if connection == .connected, previous != .connected {
            upSince = Date()
            lastConnections = nil
            captureConnected()
            // The first connection is when notifications start to matter (an unexpected stop, a failed update):
            // ask for permission now, once, if it was never asked (`AppNotifications.requestIfUndetermined`).
            Task {
                await AppNotifications.requestIfUndetermined()
            }
            if resumeCapture {
                resumeCapture = false
                Task {
                    _ = await control(.setCapture(true))
                }
            }
        }
        if connection != .connected {
            captureOn = false
            if previous == .connected {
                captureStopped()
            }
        }
        if connection == .disconnected, !restartAfterStop, !restartStartQueued {
            // A stop the app did not ask for (the user, the system, a failure): capture ends with the tunnel.
            resumeCapture = false
        }
        if restartAfterStop, connection == .disconnected {
            // The app stopped the tunnel on purpose (`restart()`): no error to show. It starts again once the writes
            // queued before are done, on the profile they saved.
            restartAfterStop = false
            restartStartQueued = true
            Task {
                await profileWrites.run {
                    startAfterRestart()
                }
            }
        } else if connection == .disconnected, previous != .disconnected, previous != .invalid {
            showLastDisconnectError(wasUp: previous == .connected || previous == .reasserting)
        }
        let configuration = (manager?.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
        let previousNode = nodeName
        nodeName = configuration?[TunnelProfileKeys.nodeName] as? String
        runsDirectProfile = (configuration?[TunnelProfileKeys.runtimeConfig] as? Data)
            .flatMap { try? EmbeddedRuntimeConfig.decoded(from: $0) }?
            .outboundKind == TunnelProfile.directOutboundType
        let previousMode = mode
        mode = ProxyMode.saved(in: configuration)
        if connection != previous || nodeName != previousNode || mode != previousMode {
            Self.reloadWidgets()
        }
    }

    /// The start that ends a restart; runs in `profileWrites`, so `manager` is the profile the writes before it saved.
    /// Nothing starts when the user disconnected meanwhile (`disconnectNow()`), or when On Demand has started the
    /// tunnel already.
    private func startAfterRestart() {
        guard restartStartQueued else {
            return
        }
        restartStartQueued = false
        guard let manager else {
            // The configuration was removed meanwhile.
            resumeCapture = false
            return
        }
        guard manager.connection.status == .disconnected else {
            // On Demand started it already; capture comes back once it is connected.
            return
        }
        userStartedAt = Date()
        do {
            try manager.connection.startVPNTunnel(options: Self.startOptions(for: manager))
        } catch {
            resumeCapture = false
            message = String(localized: "无法启动隧道，请重新连接。")
        }
    }

    /// The Home Screen widget and the Control Center switch read the VPN configuration themselves;
    /// this only tells them it changed.
    private static func reloadWidgets() {
        #if os(iOS)
        WidgetCenter.shared.reloadAllTimelines()
        if #available(iOS 18.0, *) {
            ControlCenter.shared.reloadAllControls()
        }
        #endif
    }

    /// Shows why the tunnel stopped, such as the extension's start failure, which iOS otherwise hides.
    private func showLastDisconnectError(wasUp: Bool) {
        let asked = Date()
        manager?.connection.fetchLastDisconnectError { [weak self] error in
            guard let error = error else {
                return
            }
            let text = Self.describe(disconnectError: error as NSError)
            // The extension stopped reconnecting by itself (`AutoReconnect`): nothing starts the tunnel again until
            // the user does.
            let stopped = AutoReconnect.stop(in: text)
            #if os(macOS)
            if stopped == nil, TunnelStartSecrets.isStaleCopyFailure(text) {
                Task { @MainActor in
                    await self?.recoverStaleCopy(text)
                }
                return
            }
            // The System Extension cannot post; on iOS the extension posts this itself.
            if AppNotifications.settings.connection {
                AppNotifications.post(
                    title: stopped == nil
                        ? String(localized: "AnixOps Net 已断开")
                        : String(localized: "AnixOps Net 未能连接"),
                    body: Self.stopNotificationBody(stopped),
                    thread: "connection",
                    id: "connection-stopped"
                )
            }
            #endif
            Task { @MainActor in
                guard let self else {
                    return
                }
                self.lastDisconnectError = text
                #if os(macOS)
                if wasUp {
                    // 内核意外退出时自动恢复 (S6): a stop with an error after the tunnel was up.
                    self.recoverAfterUnexpectedStop(stoppedOnPurpose: stopped != nil)
                }
                #endif
                if stopped != nil {
                    Task {
                        await self.turnOffReconnectAfterStop(since: asked)
                    }
                }
                // The answer can arrive after On Demand already brought the tunnel back: no stop card then.
                guard NoticeOrigin.tunnelStopped.applies(whileConnected: self.isConnected) else {
                    return
                }
                self.notice = AppNotice(
                    text: Self.stopNoticeText(stopped),
                    detail: text,
                    actions: [.retry, .chooseNode],
                    origin: .tunnelStopped
                )
            }
        }
    }

    /// The home screen's sentence for a stop: the tunnel stopped, or it stopped reconnecting by itself.
    private static func stopNoticeText(_ stopped: AutoReconnect.Outcome?) -> String {
        switch stopped {
        case .stopped(fatal: true):
            return String(localized: "连接失败：重试无法解决，已停止自动重连。请查看下方原因或更换节点。")
        case .stopped(fatal: false):
            return String(localized: "连续 5 次没有连上，已停止自动重连。可以重试，或换一个节点。")
        case .retry, nil:
            return String(localized: "连接已断开：节点无响应、被干扰，或网络已切换。请重试或更换节点。")
        }
    }

    #if os(macOS)
    private static func stopNotificationBody(_ stopped: AutoReconnect.Outcome?) -> String {
        switch stopped {
        case .stopped(fatal: true):
            return String(localized: "这个问题重试也无法解决，已停止自动重连。打开 App 查看原因。")
        case .stopped(fatal: false):
            return String(localized: "连续 5 次没有连上，已停止自动重连。打开 App 重试或换一个节点。")
        case .retry, nil:
            return String(localized: "节点无响应、被干扰，或网络已切换。请打开 App 重试或更换节点。")
        }
    }
    #endif

    /// Turns On Demand off after the extension stopped reconnecting, in case it could not do so itself (the macOS
    /// System Extension cannot): the system would otherwise keep starting a tunnel the extension refuses. The user's
    /// next connect turns it on again (`startNow`). Leaves it alone when the user started the tunnel after `since`.
    private func turnOffReconnectAfterStop(since: Date) async {
        await profileWrites.run {
            if let userStartedAt, userStartedAt >= since {
                return
            }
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
        }
    }

    #if os(macOS)
    /// A start failed because the System Extension's copy of the start secrets belongs to an older profile: starts
    /// the tunnel again with options (`startAfterStaleCopy`); when it already did for this profile, asks the user
    /// to connect from the app instead of blaming the node.
    private func recoverStaleCopy(_ text: String) async {
        let started = await writing {
            startAfterStaleCopy(failure: text, requiresOnDemand: false)
        }
        lastDisconnectError = text
        guard !started else {
            return
        }
        if AppNotifications.settings.connection {
            AppNotifications.post(
                title: String(localized: "AnixOps Net 已断开"),
                body: String(localized: "网络扩展保存的配置副本已过期。请打开 App 重新连接。"),
                thread: "connection",
                id: "connection-stopped"
            )
        }
        guard NoticeOrigin.tunnelStopped.applies(whileConnected: isConnected) else {
            return
        }
        notice = AppNotice(
            text: String(localized: "网络扩展保存的配置副本已过期，自动重连没有成功。请重新连接。"),
            detail: text,
            actions: [.retry],
            origin: .tunnelStopped
        )
    }
    #endif

    /// The error and its underlying errors, which carry the extension's fixed failure reason.
    nonisolated static func describe(disconnectError: NSError) -> String {
        // The extension's English reason for the mesh release gate is worded here, in the user's language.
        let reason = EmbeddedRuntimeConfig.isMeshGated(disconnectError.localizedDescription)
            ? String(localized: "此配置包含当前版本尚未开放的组网设置，请移除后再连接。")
            : disconnectError.localizedDescription
        var lines = [String(localized: "隧道已停止：\(reason)")]
        var underlying = disconnectError.userInfo[NSUnderlyingErrorKey] as? NSError
        while let error = underlying {
            lines.append("\(error.localizedDescription) (\(error.domain) \(error.code))")
            underlying = error.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return lines.joined(separator: "\n")
    }

    /// The app cannot load the runtime itself: this build ships it inside the extension, which re-checks
    /// the live handshake on every start.
    static func platformStatus(saved: Bool) -> IosPlatformStatus {
        IosPlatformFactsProbe.currentStatus(
            vpnConfiguration: saved ? .savedAndAuthorized : .notSaved,
            embeddedRuntime: .available
        )
    }

    static let profileID = NodeSecretStore.tunnelProfileAccount

    static func tunnelBundleIdentifier() -> String? {
        if let identifier = systemExtensionIdentifier() {
            return identifier
        }
        guard let plugins = Bundle.main.builtInPlugInsURL,
              let urls = try? FileManager.default.contentsOfDirectory(at: plugins, includingPropertiesForKeys: nil)
        else {
            return nil
        }
        for url in urls where url.pathExtension == "appex" {
            guard let bundle = Bundle(url: url),
                  let info = bundle.object(forInfoDictionaryKey: "NSExtension") as? [String: Any],
                  info["NSExtensionPointIdentifier"] as? String == "com.apple.networkextension.packet-tunnel"
            else {
                continue
            }
            return bundle.bundleIdentifier
        }
        return nil
    }

    /// The packet tunnel System Extension in `Contents/Library/SystemExtensions` of a Developer ID build, or nil.
    static func systemExtensionIdentifier() -> String? {
        #if os(macOS)
        let folder = Bundle.main.bundleURL.appendingPathComponent("Contents/Library/SystemExtensions", isDirectory: true)
        guard let urls = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil) else {
            return nil
        }
        for url in urls where url.pathExtension == "systemextension" {
            guard let bundle = Bundle(url: url),
                  let info = bundle.object(forInfoDictionaryKey: "NetworkExtension") as? [String: Any],
                  let providers = info["NEProviderClasses"] as? [String: Any],
                  providers["com.apple.networkextension.packet-tunnel"] != nil
            else {
                continue
            }
            return bundle.bundleIdentifier
        }
        return nil
        #else
        return nil
        #endif
    }

    /// Shown when a change to the subscription groups waits for them to be read: the Keychain cannot be read before
    /// the device is first unlocked after a restart.
    static let subscriptionsUnreadText = String(
        localized: "尚未读取已保存的订阅，请先输入锁屏密码，再重试。"
    )

    /// Shown for an `http://` subscription link: iOS and macOS refuse plain HTTP downloads (App Transport Security).
    static let plainHTTPSubscriptionText = String(
        localized: "只支持 HTTPS 订阅链接：系统不允许 App 用不加密的 http:// 下载订阅。请向服务商索取 https:// 链接。"
    )

    /// A download App Transport Security refused because it was not HTTPS (a group saved by an older version with an
    /// `http://` link).
    static func isPlainHTTPRefused(_ error: Error) -> Bool {
        (error as? URLError)?.code == .appTransportSecurityRequiresSecureConnection
    }

    static func describe(_ error: TunnelNodeImportError) -> String {
        switch error {
        case .unrecognized:
            return String(localized: "请粘贴节点链接、订阅内容或 WireGuard 配置")
        case let .native(failure):
            switch failure {
            case .unrecognized:
                return String(localized: "无法识别的节点链接或订阅格式")
            case .empty:
                return String(localized: "内容为空")
            case .tooLarge:
                return String(localized: "订阅内容过大")
            case let .noSupportedNode(protocols, _):
                // The locale's own list punctuation ("a、b" in Chinese, "a, b" in English).
                let names = Array(Set(protocols)).sorted().formatted(.list(type: .and))
                return names.isEmpty
                    ? String(localized: "没有可用的节点")
                    : String(localized: "没有可用的节点（暂不支持：\(names)）")
            case .unavailable:
                return String(localized: "导入组件不可用，请更新 App")
            }
        case let .shadowsocks(error):
            switch error {
            case .notShadowsocksLink, .malformed:
                return String(localized: "节点链接格式不正确")
            case .unsupportedMethod:
                return String(localized: "目前只支持 Shadowsocks-2022 加密方式")
            case .unsupportedPlugin:
                return String(localized: "暂不支持带插件的节点")
            }
        case let .vless(error):
            switch error {
            case .notVlessLink, .malformed:
                return String(localized: "节点链接格式不正确")
            case .invalidUUID:
                return String(localized: "VLESS 用户 ID 格式不正确")
            case .unsupportedSecurity:
                return String(localized: "目前只支持 REALITY 安全类型的 VLESS 节点")
            case .unsupportedTransport:
                return String(localized: "目前只支持 TCP 传输的 VLESS 节点")
            case .unsupportedFlow:
                return String(localized: "目前只支持 xtls-rprx-vision 流控或不使用流控")
            case .invalidRealitySettings:
                return String(localized: "REALITY 参数（sni、pbk、sid）不正确")
            }
        case let .wireguard(error):
            switch error {
            case .malformed:
                return String(localized: "WireGuard 配置格式不正确")
            case let .missingField(field):
                return String(localized: "WireGuard 配置缺少 \(field)")
            case .invalidKey:
                return String(localized: "WireGuard 密钥格式不正确")
            case .invalidAddress:
                return String(localized: "WireGuard 地址或 AllowedIPs 格式不正确")
            case .invalidEndpoint:
                return String(localized: "WireGuard Endpoint 格式不正确")
            case .unsupportedPeerCount:
                return String(localized: "目前只支持一个 Peer 的 WireGuard 配置")
            }
        }
    }
}
