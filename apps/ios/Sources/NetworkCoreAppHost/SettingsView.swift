import NetworkCoreBridge
import SwiftUI

/// Settings: the mode (proxy or debugging); appearance, reconnecting, notifications and the About section that
/// unlocks developer mode. Everything rarely used sits one level down, under 高级 and 隐私与诊断, so the first screen
/// stays short for everyday use.
struct SettingsView: View {
    var tunnel: TunnelController
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @AppStorage(LiveActivityController.storageKey) private var liveActivity = true
    @State private var path: [SettingsSubpage] = SettingsSubpage.launch.map { [$0] } ?? []
    @Environment(\.brand) private var brand

    var body: some View {
        NavigationStack(path: $path) {
            Form {
                AppModeSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)

                Section {
                    Picker("外观", selection: $appearance.normalized) {
                        ForEach(Appearance.choices) { option in
                            Text(option.label).tag(option)
                        }
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("settings.appearance")
                    .listRowBackground(brand.surface)
                } header: {
                    Text("外观")
                        .brandChromeText()
                }

                // Its own group: the footer is about the Live Activity, not the appearance, and a segmented control
                // is not a row of the same kind as a switch row.
                Section {
                    Toggle(isOn: $liveActivity) {
                        Text("锁定屏幕和灵动岛显示连接").uiGeometry(role: .text, name: "key", style: .body)
                    }
                    .switchRowInset()
                    .listRowBackground(brand.surface)
                } footer: {
                    Text("连接后显示节点和已连接时长，可以直接断开。")
                        .brandChromeText()
                }

                AutomationSections(tunnel: tunnel)

                OnDemandSections(tunnel: tunnel)

                Section {
                    NavigationLink(value: SettingsSubpage.notifications) {
                        GeoLabel(title: "通知", systemImage: "bell")
                    }
                    .listRowBackground(brand.surface)
                }

                Section {
                    NavigationLink(value: SettingsSubpage.privacy) {
                        GeoLabel(title: "隐私与诊断", systemImage: "hand.raised")
                    }
                    .listRowBackground(brand.surface)
                    NavigationLink(value: SettingsSubpage.advanced) {
                        GeoLabel(title: "高级", systemImage: "gearshape.2")
                    }
                    .accessibilityIdentifier("settings.tab.advanced")
                    .listRowBackground(brand.surface)
                }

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

    @ViewBuilder
    private func subpage(_ page: SettingsSubpage) -> some View {
        switch page {
        case .advanced:
            Form {
                TakeoverSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
                BlockQuicSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
                CoreMaintenanceSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
                ConfigCheckSection(tunnel: tunnel)
                    .listRowBackground(brand.surface)
                Section {
                    NavigationLink(value: SettingsSubpage.computers) {
                        GeoLabel(title: "外部工具访问", systemImage: "desktopcomputer")
                    }
                    .accessibilityIdentifier("settings.nav.computers")
                    .listRowBackground(brand.surface)
                }
                VPNConfigurationSection(tunnel: tunnel)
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
