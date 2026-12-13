import Foundation
import NetworkCoreBridge
import NetworkCoreMeshC
import NetworkExtension

/// The removal row in Settings (`VPNConfigurationSection`).
enum VPNRemovalPhase: Equatable {
    case idle, removing, removed, failed
}

extension TunnelController {
    enum MeshConnectionDecision {
        case automatic
        case explicit
    }

    /// Pass the saved names to the shared decision, keeping the C strings alive for the duration of the call.
    static func meshConnectionDecision(joining name: String?) -> MeshConnectionDecision? {
        guard name?.utf8.contains(0) != true else { return nil }
        var strings: [CChar] = []
        var offsets: [Int] = []
        for network in MeshNetworkLibrary.load() where network.joined {
            guard !network.name.utf8.contains(0) else { return nil }
            offsets.append(strings.count)
            strings.append(contentsOf: network.name.utf8CString)
        }
        let decision = strings.withUnsafeBufferPointer { strings in
            let pointers = offsets.map { strings.baseAddress?.advanced(by: $0) }
            return pointers.withUnsafeBufferPointer { joined in
                if let name {
                    return name.withCString { anixops_mesh_connection($0, joined.baseAddress, joined.count) }
                }
                return anixops_mesh_connection(nil, joined.baseAddress, joined.count)
            }
        }
        switch decision {
        case 1: return .automatic
        case 2: return .explicit
        default: return nil
        }
    }

    /// This API returns all configurations created by the calling app, including older and duplicate entries.
    /// `report` hears each failure the removal goes on after (the step's name, then the error), so it is logged.
    static func removeSavedVPNConfigurations(
        report: @escaping (String, Error) -> Void, prepare: (Bool) async -> Void
    ) async throws -> [NETunnelProviderManager] {
        try await VPNConfigurationRemoval.removeAll(
            load: { try await NETunnelProviderManager.loadAllFromPreferences() },
            prepare: prepare,
            remove: { try await stopAndRemoveVPNConfiguration($0, report: report) },
            failed: { report(String(localized: "移除 VPN 配置失败"), $0) }
        )
    }

    private static func stopAndRemoveVPNConfiguration(
        _ manager: NETunnelProviderManager, report: (String, Error) -> Void
    ) async throws {
        do { try await manager.loadFromPreferences() } catch {
            report(String(localized: "移除前读取 VPN 配置失败"), error)
        }
        if manager.isOnDemandEnabled {
            manager.isOnDemandEnabled = false
            // Disable On Demand before stopping so the system does not immediately try another start.
            // Still attempt removal if the save fails. The final read checks whether the profile remains.
            do { try await manager.saveToPreferences() } catch {
                report(String(localized: "关闭自动重连失败"), error)
            }
        }
        let connection = manager.connection
        connection.stopVPNTunnel()
        let deadline = ContinuousClock.now + .seconds(5)
        while connection.status != .disconnected, connection.status != .invalid, ContinuousClock.now < deadline {
            do {
                try await Task.sleep(for: .milliseconds(100))
            } catch {
                break
            }
        }
        do { try await manager.loadFromPreferences() } catch {
            report(String(localized: "移除前读取 VPN 配置失败"), error)
        }
        try await manager.removeFromPreferences()
    }

    /// Removes the VPN configuration from Settings. The row follows `vpnRemoval`; a removal already running is not
    /// started twice. The demo has nothing to wait for, so it ends in `removed` at once.
    func startVPNConfigurationRemoval() {
        guard vpnRemoval != .removing else { return }
        #if DEBUG
        if Self.isDemo {
            _ = removeDemoVPNConfiguration()
            vpnRemoval = .removed
            return
        }
        #endif
        vpnRemoval = .removing
        Task {
            let removed = await removeVPNConfiguration()
            vpnRemoval = removed ? (profileState == .missing ? .removed : .idle) : .failed
        }
    }

    #if DEBUG
    /// The demo's removal: the screenshot state of a client without a VPN configuration. It reads and writes no
    /// configuration, mesh network or key, so nothing of it outlives the process.
    func removeDemoVPNConfiguration() -> Bool {
        profileState = .missing
        connection = .invalid
        vpnConnection = .invalid
        meshOnly = false
        connectedSince = nil
        runtimeStatus = nil
        nodeName = nil
        return true
    }
    #endif

    func logRemovalFailure(_ step: String, _ error: Error) {
        logApp(step + Self.errorCode(error), level: .warning)
    }

    /// The configurations are verified gone: a key that stays behind is cleaned up by a later removal and is not a
    /// failed removal, so it is logged and the removal still counts as done.
    func removeCredentialsAfterRemoval() {
        do { try NodeSecretStore.removeTunnelProfileCredentials() } catch {
            logRemovalFailure(String(localized: "VPN 配置已移除，清理节点密钥失败"), error)
        }
    }

    /// Whether an automatic path may run now: false while a removal of the VPN configuration is pending.
    func mayRun(_ entry: VPNConfigurationEntry) -> Bool {
        VPNConfigurationAccess.mayStart(entry, removalPending: requiresExplicitVPNConnect)
    }

    /// Whether the path may write the VPN configuration now (create it, or change the one that exists).
    func canSaveProfile(_ entry: VPNConfigurationEntry) -> Bool {
        VPNConfigurationAccess.maySaveProfile(
            entry, removalPending: requiresExplicitVPNConnect, hasConfiguration: manager != nil
        )
    }

    /// The home screen's sentence for a stop: the tunnel stopped, or it stopped reconnecting by itself.
    static func stopNoticeText(_ stopped: AutoReconnect.Outcome?) -> String {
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
    static func stopNotificationBody(_ stopped: AutoReconnect.Outcome?) -> String {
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

    /// The app cannot load the runtime itself: this build ships it inside the extension, which re-checks
    /// the live handshake on every start.
    static func platformStatus(saved: Bool) -> IosPlatformStatus {
        IosPlatformFactsProbe.currentStatus(
            vpnConfiguration: saved ? .savedAndAuthorized : .notSaved,
            embeddedRuntime: .available
        )
    }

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

    /// Adds a line to the app's event log (`AppLogStore`). Lines name what happened, never an address, link or key.
    func logApp(_ text: String, level: DiagnosticLevel = .info, module: DiagnosticModule = .app) {
        appLog.record(text, level: level, module: module)
    }

    /// Empties the app's log and hides the tunnel's lines up to now.
    func clearAppLog() {
        appLog.clear()
    }

    /// 检查配置 (清单 P11, S8) of the saved configuration; see `ConfigCheck`.
    func checkConfiguration() -> ConfigCheck {
        let check = ConfigCheck.run(
            library: library,
            localRules: localRules,
            dns: dns,
            needsNode: !usesDirectExit
        )
        switch check.worst {
        case .ok:
            logApp(String(localized: "检查配置：没有发现问题"))
        case .warning:
            logApp(String(localized: "检查配置：有需要注意的项目"), level: .warning)
        case .failure:
            logApp(String(localized: "检查配置：发现无效的配置"), level: .error)
        }
        return check
    }

    /// 恢复网络设置 (清单 S10): the engine drops the sessions its outbounds keep and closes the open connections, so
    /// they are built again on the network as it is now. The system proxy is set by the tunnel while it runs and
    /// removed when it stops, so with no tunnel there is nothing to restore. Returns what to tell the user.
    func restoreNetwork() async -> String {
        guard connection == .connected else {
            return String(localized: "隧道未运行，系统代理只在连接时设置，没有需要恢复的网络设置。")
        }
        guard let data = await tunnelControl(.resetNetwork(closeConnections: true)) else {
            logApp(String(localized: "恢复网络设置失败：内核无响应"), level: .error)
            return String(localized: "内核无响应，请确认已连接。")
        }
        let closed = RuntimeControl.decode(NetworkResetAnswer.self, from: data)?.closed ?? 0
        logApp(String(localized: "已恢复网络设置，关闭 \(closed) 个连接"))
        return String(localized: "已恢复网络设置，关闭了 \(closed) 个连接。")
    }
}
