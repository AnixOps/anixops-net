import AppIntents
import Foundation
import NetworkCoreBridge
import NetworkExtension
import UserNotifications

/// The saved tunnel as the widgets and the Control Center switch see it: status, node name and protocol only.
/// Compiled into the app and the widget extension; it reads the system VPN configuration, never the node secret.
struct TunnelSnapshot {
    var status: NEVPNStatus
    var nodeName: String?
    var outboundKind: String?

    /// Shown in the widget gallery, where no real configuration is read.
    static let placeholder = TunnelSnapshot(status: .connected, nodeName: "Tokyo 01", outboundKind: "shadowsocks-2022")

    var isOn: Bool {
        status == .connected || status == .connecting || status == .reasserting
    }

    static func load() async -> TunnelSnapshot {
        guard let manager = try? await NETunnelProviderManager.loadAllFromPreferences().first else {
            return TunnelSnapshot(status: .invalid, nodeName: nil, outboundKind: nil)
        }
        let configuration = (manager.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
        let runtime = (configuration?[TunnelProfileKeys.runtimeConfig] as? Data).flatMap { try? EmbeddedRuntimeConfig.decoded(from: $0) }
        return TunnelSnapshot(
            status: manager.connection.status,
            nodeName: configuration?[TunnelProfileKeys.nodeName] as? String,
            outboundKind: runtime?.outboundKind
        )
    }
}

/// Starts or stops the saved tunnel from a widget button or the Control Center switch.
enum TunnelSwitch {
    enum Failure: Error, LocalizedError {
        case notConfigured
        case startFailed
        /// The tunnel was stopped, but On Demand could not be turned off and may start it again.
        case reconnectStillOn

        var errorDescription: String? {
            switch self {
            case .notConfigured:
                return String(localized: "请先在 App 里导入节点")
            case .startFailed:
                return String(localized: "无法启动隧道")
            case .reconnectStillOn:
                return String(localized: "隧道已停止，自动重连未能关闭，系统可能重新连接。如已重新连接，请在 App 内断开。")
            }
        }
    }

    static func set(on: Bool) async throws {
        let removal = on ? VPNConfigurationRemoval.pendingSystemConnect() : nil
        guard let manager = try await NETunnelProviderManager.loadAllFromPreferences().first,
              manager.protocolConfiguration != nil
        else {
            throw Failure.notConfigured
        }
        guard on else {
            // On Demand would start the tunnel again right away: a disconnect turns it off first.
            do {
                try await OnDemandDisconnect.run(
                    isEnabled: { manager.isOnDemandEnabled },
                    disable: { manager.isOnDemandEnabled = false },
                    save: { try await manager.saveToPreferences() },
                    reload: { try await manager.loadFromPreferences() },
                    stop: { manager.connection.stopVPNTunnel() }
                )
            } catch {
                await postReconnectStillOn(manager)
                throw Failure.reconnectStillOn
            }
            return
        }
        // The app's reconnect setting lives in the saved rules; a connect from here turns them on again.
        let resumed = manager.resumeOnDemand()
        if !manager.isEnabled || resumed {
            manager.isEnabled = true
            try await manager.saveToPreferences()
            try await manager.loadFromPreferences()
        }
        do {
            // The user's own start: it counts from one again, also after reconnecting stopped (`AutoReconnect`).
            try manager.connection.startVPNTunnel(options: AutoReconnect.userStart())
        } catch {
            throw Failure.startFailed
        }
        if let removal {
            VPNConfigurationRemoval.acceptSystemConnect(for: removal)
        }
    }

    /// A widget button and a Control Center switch show nothing of what an intent throws, so this is also a
    /// notification, under the same setting as the other connection notices.
    private static func postReconnectStillOn(_ manager: NETunnelProviderManager) async {
        let configuration = (manager.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
        let settings = NotificationSettings.fromProfileValue(configuration?[TunnelProfileKeys.notifications] as? Data)
        guard settings.connection else {
            return
        }
        let content = UNMutableNotificationContent()
        content.title = String(localized: "AnixOps Net 自动重连未关闭")
        content.body = Failure.reconnectStillOn.errorDescription ?? ""
        try? await UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: "reconnect-still-on", content: content, trigger: nil)
        )
    }
}

/// What Shortcuts and Siri show when an intent throws.
extension TunnelSwitch.Failure: CustomLocalizedStringResourceConvertible {
    var localizedStringResource: LocalizedStringResource {
        switch self {
        case .notConfigured:
            return LocalizedStringResource("请先在 App 里导入节点")
        case .startFailed:
            return LocalizedStringResource("无法启动隧道")
        case .reconnectStillOn:
            return LocalizedStringResource("隧道已停止，自动重连未能关闭，系统可能重新连接。如已重新连接，请在 App 内断开。")
        }
    }
}
