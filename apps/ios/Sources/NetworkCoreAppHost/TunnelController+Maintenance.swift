import Foundation
import NetworkCoreBridge

extension TunnelController {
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
