import NetworkCoreBridge
import NetworkExtension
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
                .brandChromeText()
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

/// 内核状态 (清单 S7) and 重启内核 (S9) on both platforms; 恢复网络设置 (S10) on the Mac, where the tunnel sets the
/// system proxy. iOS has no system proxy to restore (`X-no-system-proxy`), so it has no such row.
struct CoreMaintenanceSection: View {
    var tunnel: TunnelController
    @State private var confirmsRestart = false
    #if os(macOS)
    @State private var restoring = false
    @State private var restoreResult: String?
    #endif

    var body: some View {
        SettingsSection(header: "内核") {
            GeoLabeledContent("内核状态") {
                Text(Self.statusText(tunnel.connection))
                    .accessibilityIdentifier("settings.core_status")
                    .brandChromeText()
            }
            // On the phone the label is marked as text like the row above: a button row with no marked child is
            // skipped, and the section's bottom padding (G7) would be measured to the row before it. On the Mac the
            // bordered button is the marked control (a row of its own kind, `form-row-button`), not a text row.
            Button {
                confirmsRestart = true
            } label: {
                Text("重启内核…").phoneGeometryText()
            }
            .geometryButton()
            .disabled(!tunnel.canRestartCore)
            .accessibilityIdentifier("settings.restart_core")
            #if os(macOS)
            if tunnel.takeover.usesSystemProxy {
                Button {
                    restoring = true
                    Task {
                        restoreResult = await tunnel.restoreNetwork()
                        restoring = false
                    }
                } label: {
                    Text("恢复网络设置").phoneGeometryText()
                }
                .geometryButton()
                .disabled(restoring)
                .accessibilityIdentifier("settings.restore_network")
            }
            #endif
        } footer: {
            #if os(macOS)
            Text("重启内核会断开并按已保存的配置重新连接。恢复网络设置会让内核重建对节点的连接并关闭现有连接，网络环境变化后连接异常时使用。")
            #else
            Text("重启内核会断开并按已保存的配置重新连接。")
                .brandChromeText()
            #endif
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
        #if os(macOS)
        .alert(restoreResult ?? "", isPresented: Binding(get: { restoreResult != nil }, set: { if !$0 { restoreResult = nil } })) {
            Button("好", role: .cancel) {}
        }
        #endif
    }

    /// What the engine in the tunnel is doing, in words.
    static func statusText(_ connection: NEVPNStatus) -> String {
        switch connection {
        case .connected:
            return String(localized: "运行中")
        case .connecting, .reasserting:
            return String(localized: "正在启动")
        case .disconnecting:
            return String(localized: "正在停止")
        default:
            return String(localized: "未运行")
        }
    }
}
