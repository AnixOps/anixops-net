import SwiftUI

/// Settings section for what the app does by itself: connect when it opens (清单 S5), update subscriptions by their
/// interval (S5), pick the fastest node every 30 minutes (S6) and, on the Mac, start the tunnel again after it stopped unexpectedly (S6). An instant switch each, saved
/// when flipped (`AutomationSettings`). Used in the iOS settings and the macOS Settings window's 连接 tab.
struct AutomationSections: View {
    var tunnel: TunnelController
    /// False on iPhone and iPad, where 启动后自动连接 is a row of the 连接 group (`ConnectOnLaunchRows`).
    var connectOnLaunch = true
    #if os(iOS)
    @Environment(\.brand) private var brand
    #endif

    var body: some View {
        SettingsSection(header: "自动") {
            if connectOnLaunch {
                ConnectOnLaunchRows(tunnel: tunnel)
            }
            Toggle("自动更新订阅", isOn: Binding(
                get: { tunnel.autoUpdateSubscriptions },
                set: { tunnel.setAutoUpdateSubscriptions($0) }
            ))
            .switchRowInset()
            .accessibilityIdentifier("settings.auto_update_subscriptions")
            Toggle("每 30 分钟自动选择最快节点", isOn: Binding(
                get: { tunnel.autoFastest },
                set: { tunnel.setAutoFastest($0) }
            ))
            .switchRowInset()
            .accessibilityIdentifier("settings.auto_fastest")
            #if os(macOS)
            Toggle("内核意外退出时自动恢复", isOn: Binding(
                get: { tunnel.autoRecover },
                set: { tunnel.setAutoRecover($0) }
            ))
            .switchRowInset()
            .accessibilityIdentifier("settings.auto_recover")
            #endif
        } footer: {
            #if os(macOS)
            Text("订阅按各自的更新间隔更新；自动恢复最多连续重试 3 次，且只在 App 运行时有效。")
            #else
            Text("订阅按各自的更新间隔更新，可在代理页逐个调整。")
                .brandChromeText()
            #endif
        }
        #if os(iOS)
        .listRowBackground(brand.surface)
        #endif
    }
}

/// 启动后自动连接.
struct ConnectOnLaunchRows: View {
    var tunnel: TunnelController

    var body: some View {
        Toggle("启动后自动连接", isOn: Binding(
            get: { tunnel.autoConnect },
            set: { tunnel.setAutoConnect($0) }
        ))
        .toggleStyle(.switch)
        .switchRowInset()
        .accessibilityIdentifier("settings.auto_connect")
    }
}
