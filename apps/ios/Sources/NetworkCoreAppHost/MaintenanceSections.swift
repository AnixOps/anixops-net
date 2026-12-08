import NetworkCoreBridge
import SwiftUI

/// 检查配置 (清单 P11, S8): checks the saved nodes, rules and DNS settings and lists what it found, each line with a
/// symbol and words (not colour alone).
struct ConfigCheckSection: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var result: ConfigCheck?

    var body: some View {
        SettingsSection(header: "配置") {
            Button("检查配置") {
                result = tunnel.checkConfiguration()
            }
            .accessibilityIdentifier("settings.validate")
            if let result {
                ForEach(result.items) { item in
                    Label {
                        Text(verbatim: item.message)
                            .textSelection(.enabled)
                    } icon: {
                        Image(systemName: Self.symbol(item.severity))
                            .foregroundStyle(color(item.severity))
                    }
                    .accessibilityID(item.id == result.items.first?.id ? "activity.config_check" : nil)
                }
            }
        } footer: {
            Text("检查节点、本地规则和 DNS 设置是否有效，不改动配置，也不需要连接。")
        }
    }

    private static func symbol(_ severity: ConfigCheck.Severity) -> String {
        switch severity {
        case .ok: return "checkmark.circle"
        case .warning: return "exclamationmark.triangle"
        case .failure: return "xmark.octagon"
        }
    }

    private func color(_ severity: ConfigCheck.Severity) -> Color {
        switch severity {
        case .ok: return brand.success
        case .warning: return brand.warning
        case .failure: return brand.danger
        }
    }
}

#if os(macOS)
/// 重启内核 (清单 S9) and 恢复网络设置 (S10) on the Mac. The second is offered where the tunnel sets the system proxy.
struct CoreMaintenanceSection: View {
    var tunnel: TunnelController
    @State private var confirmsRestart = false
    @State private var restoring = false
    @State private var restoreResult: String?

    var body: some View {
        SettingsSection(header: "内核") {
            Button("重启内核…") {
                confirmsRestart = true
            }
            .disabled(!tunnel.canRestartCore)
            .accessibilityIdentifier("settings.restart_core")
            if tunnel.takeover.usesSystemProxy {
                Button("恢复网络设置") {
                    restoring = true
                    Task {
                        restoreResult = await tunnel.restoreNetwork()
                        restoring = false
                    }
                }
                .disabled(restoring)
                .accessibilityIdentifier("settings.restore_network")
            }
        } footer: {
            Text("重启内核会断开并按已保存的配置重新连接。恢复网络设置会让内核重建对节点的连接并关闭现有连接，网络环境变化后连接异常时使用。")
        }
        .confirmationDialog("重启内核？", isPresented: $confirmsRestart, titleVisibility: .visible) {
            Button("重启") {
                Task {
                    await tunnel.restartCore()
                }
            }
        } message: {
            Text("进行中的连接会中断，随后自动重新连接。")
        }
        .alert(restoreResult ?? "", isPresented: Binding(get: { restoreResult != nil }, set: { if !$0 { restoreResult = nil } })) {
            Button("好", role: .cancel) {}
        }
    }
}
#endif
