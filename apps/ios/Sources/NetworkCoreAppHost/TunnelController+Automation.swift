import Foundation
import NetworkCoreBridge

extension TunnelController {
    /// 自动更新订阅 (清单 S5). Turning it on updates what is due at once.
    func setAutoUpdateSubscriptions(_ on: Bool) {
        guard on != autoUpdateSubscriptions else {
            return
        }
        autoUpdateSubscriptions = on
        UserDefaults.standard.set(on, forKey: AutomationSettings.autoUpdateKey)
        logApp(on ? String(localized: "已开启自动更新订阅") : String(localized: "已关闭自动更新订阅"))
        if on {
            Task { await refreshDueSubscriptions() }
        }
    }

    /// 启动后自动连接 (清单 S5).
    func setAutoConnect(_ on: Bool) {
        guard on != autoConnect else {
            return
        }
        autoConnect = on
        UserDefaults.standard.set(on, forKey: AutomationSettings.autoConnectKey)
    }

    /// 内核意外退出时自动恢复 (清单 S6).
    func setAutoRecover(_ on: Bool) {
        guard on != autoRecover else {
            return
        }
        autoRecover = on
        UserDefaults.standard.set(on, forKey: AutomationSettings.autoRecoverKey)
        recoveryAttempts = 0
    }

    /// Connects once per run of the app, after the saved configuration is loaded, when 启动后自动连接 is on. Called
    /// from the window's launch task, so a background launch of the app (a refresh the system asked for) never
    /// connects. Nothing happens without a saved node, or when the tunnel is up already (On Demand got there first).
    func connectOnLaunchIfWanted() {
        guard autoConnect, loaded, !launchConnectDone, !requiresExplicitVPNConnect else {
            return
        }
        launchConnectDone = true
        #if DEBUG
        if Self.isDemo {
            return
        }
        #endif
        guard profileState != .missing, !isConnected, connection == .disconnected else {
            return
        }
        logApp(String(localized: "启动后自动连接"))
        connect(automatic: true)
    }

    /// 内核意外退出时自动恢复 (清单 S6, macOS): the tunnel went from up to stopped with an error nobody asked for, so
    /// it is started again, at most `AutomationSettings.maxRecoveries` times in a row. A tunnel that stayed up for
    /// `AutomationSettings.stableSeconds` starts the count again; one the extension stopped on purpose after repeated
    /// failures (`AutoReconnect`) is not started again, and neither is one the user stopped (no error).
    func recoverAfterUnexpectedStop(stoppedOnPurpose: Bool) {
        if let upSince, Date().timeIntervalSince(upSince) >= AutomationSettings.stableSeconds {
            recoveryAttempts = 0
        }
        guard autoRecover, !stoppedOnPurpose, !requiresExplicitVPNConnect, connection == .disconnected,
              recoveryAttempts < AutomationSettings.maxRecoveries
        else {
            return
        }
        recoveryAttempts += 1
        logApp(
            String(localized: "内核意外退出，正在自动恢复（第 \(recoveryAttempts) 次）"),
            level: .warning
        )
        connect(automatic: true)
    }
}
