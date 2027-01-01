import NetworkCoreBridge
import SwiftUI

/// Settings in groups: 通用 (the mode, appearance, Live Activity), 连接 (reconnecting, takeover, QUIC), then
/// notifications, privacy and diagnostics, external tool access and 高级, and About. Everything rarely used sits one
/// level down, so the first screen stays short for everyday use.
struct SettingsView: View {
    var tunnel: TunnelController
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @AppStorage(LiveActivityController.storageKey) private var liveActivity = true
    @State private var path: [SettingsSubpage] = SettingsSubpage.launch.map { [$0] } ?? []
    @Environment(\.brand) private var brand

    var body: some View {
        NavigationStack(path: $path) {
            Form {
                Section {
                    AppModeRows(tunnel: tunnel)
                    Picker("外观", selection: $appearance.normalized) {
                        ForEach(Appearance.choices) { option in
                            Text(option.label).tag(option)
                        }
                    }
                    .pickerStyle(.menu)
                    .accessibilityIdentifier("settings.appearance")
                    Toggle(isOn: $liveActivity) {
                        Text("锁定屏幕和灵动岛显示连接").uiGeometry(role: .text, name: "key", style: .body)
                    }
                    .switchRowInset()
                } header: {
                    Text("通用")
                        .brandChromeText()
                } footer: {
                    generalNotes
                }
                .listRowBackground(brand.surface)

                Section {
                    OnDemandRows(tunnel: tunnel)
                    ConnectOnLaunchRows(tunnel: tunnel)
                    NavigationLink(value: SettingsSubpage.takeover) {
                        LabeledContent("接管方式") {
                            Text(TakeoverSection.title(tunnel.takeover))
                                .brandChromeText()
                        }
                    }
                    .accessibilityIdentifier("settings.nav.takeover")
                    BlockQuicRows(tunnel: tunnel)
                } header: {
                    Text("连接")
                        .brandChromeText()
                } footer: {
                    connectionNotes
                }
                .listRowBackground(brand.surface)

                Section {
                    NavigationLink(value: SettingsSubpage.notifications) {
                        GeoLabel(title: "通知", systemImage: "bell")
                    }
                    NavigationLink(value: SettingsSubpage.privacy) {
                        GeoLabel(title: "隐私与诊断", systemImage: "hand.raised")
                    }
                    NavigationLink(value: SettingsSubpage.computers) {
                        GeoLabel(title: "外部工具访问", systemImage: "desktopcomputer")
                    }
                    .accessibilityIdentifier("settings.nav.computers")
                    NavigationLink(value: SettingsSubpage.advanced) {
                        GeoLabel(title: "高级", systemImage: "gearshape.2")
                    }
                    .accessibilityIdentifier("settings.tab.advanced")
                }
                .listRowBackground(brand.surface)

                AboutSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
            }
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("设置")
            .brandBars(brand)
            .navigationDestination(for: SettingsSubpage.self) { page in
                subpage(page)
                    .scrollContentBackground(.hidden)
                    .background(brand.bg.ignoresSafeArea())
                    .navigationTitle(page.title)
                    .brandBars(brand)
            }
        }
    }

    private var generalNotes: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(AppModeRows.footer(tunnel))
                .brandChromeText()
            // About the Live Activity switch.
            Text("连接后显示节点和已连接时长，可以直接断开。")
                .brandChromeText()
        }
    }

    private var connectionNotes: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(OnDemandRows.footer)
                .brandChromeText()
            Text(BlockQuicRows.footer)
                .brandChromeText()
        }
    }

    @ViewBuilder
    private func subpage(_ page: SettingsSubpage) -> some View {
        switch page {
        case .advanced:
            Form {
                AutomationSections(tunnel: tunnel, connectOnLaunch: false)
                CoreMaintenanceSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
                ConfigCheckSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
                VPNConfigurationSection(tunnel: tunnel)
            }
        case .takeover:
            Form {
                TakeoverSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
            }
        case .privacy:
            Form {
                PrivacySettingsSection(tunnel: tunnel)

                Section {
                    // Proxy mode reaches the usage history from the overview's usage card; debug mode has no
                    // overview, so it is here.
                    if tunnel.appMode == .debug {
                        NavigationLink {
                            TrafficStatsView(tunnel: tunnel)
                        } label: {
                            Text("流量统计")
                        }
                    }
                    NavigationLink {
                        AppLogView(tunnel: tunnel)
                    } label: {
                        Text("应用日志")
                    }
                    LogExportButton(tunnel: tunnel)
                } header: {
                    Text("诊断")
                        .brandChromeText()
                } footer: {
                    Text("将诊断信息保存为 .log 文件，经系统分享发送；地址、网址、账号和密钥已去除。")
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
            }
        case .notifications:
            Form {
                NotificationSettingsSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
            }
        case .computers:
            PhoneLinkAccessView()
        }
    }
}
