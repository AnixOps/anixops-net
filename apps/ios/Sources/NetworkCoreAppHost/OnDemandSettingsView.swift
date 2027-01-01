import NetworkCoreBridge
import SwiftUI

/// Reconnecting by itself (VPN On Demand), with a row into the per Wi-Fi rules: two rows of the iPhone's 连接 group
/// and a section of the macOS Settings window's 连接 tab. Every change applies at once. These views alone own the
/// settings and save them; the rules page edits the same value through a binding, so there is never a second copy that
/// could overwrite the rules.
#if os(iOS)
struct OnDemandRows: View {
    var tunnel: TunnelController
    @State private var settings = OnDemandSettings()
    @State private var loaded = false

    static let footer: LocalizedStringKey = "意外退出后由系统自动重新连接；手动断开时会一并关闭，下次连接再打开。"

    var body: some View {
        Group {
            Toggle("自动重连", isOn: $settings.enabled)
                .switchRowInset()
            if settings.enabled {
                NavigationLink {
                    OnDemandWiFiRulesPage(settings: $settings)
                } label: {
                    LabeledContent("按网络连接") {
                        Text("\(settings.wifi.count) 条")
                            .brandChromeText()
                    }
                }
                .accessibilityIdentifier("settings.on_demand")
            }
        }
        .onAppear {
            guard !loaded else {
                return
            }
            settings = tunnel.onDemand
            loaded = true
        }
        .onChange(of: settings) { _, next in
            guard loaded else {
                return
            }
            Task { await tunnel.setOnDemand(next) }
        }
    }
}
#else
struct OnDemandSections: View {
    var tunnel: TunnelController
    @State private var settings = OnDemandSettings()
    @State private var loaded = false
    @State private var editingRules = false

    var body: some View {
        SettingsSection(header: "连接") {
            Toggle("自动重连", isOn: $settings.enabled)
                .switchRowInset()
            if settings.enabled {
                // The Settings window has no navigation to push to: the rules are edited in a sheet.
                LabeledContent("Wi-Fi 规则") {
                    HStack {
                        Text("\(settings.wifi.count) 条")
                            .brandSecondaryText()
                        Button("编辑…") {
                            editingRules = true
                        }
                        .buttonStyle(.bordered)
                    }
                }
                .accessibilityIdentifier("settings.on_demand")
            }
        } footer: {
            Text("意外退出后由系统自动重新连接；手动断开时会一并关闭，下次连接再打开。")
                .brandChromeText()
        }
        .sheet(isPresented: $editingRules) {
            NavigationStack {
                OnDemandWiFiRulesPage(settings: $settings)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                editingRules = false
                            }
                            .keyboardShortcut(.defaultAction)
                        }
                    }
            }
            .brandSheet()
            .formSheetFrame()
        }
        .onAppear {
            guard !loaded else {
                return
            }
            settings = tunnel.onDemand
            loaded = true
        }
        .onChange(of: settings) { _, next in
            guard loaded else {
                return
            }
            Task { await tunnel.setOnDemand(next) }
        }
    }
}
#endif

/// The words of the Wi-Fi rules' actions.
enum OnDemandText {
    static func label(_ action: OnDemandSettings.Action) -> String {
        switch action {
        case .connect:
            // "连接" alone is the noun "Connection" in the catalog; the action has its own key.
            return String(localized: "action.connect")
        case .disconnect:
            return String(localized: "断开")
        case .ignore:
            return String(localized: "保持不变")
        }
    }
}

/// Removes this app's VPN configurations from the operating system.
struct VPNConfigurationSection: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    /// What the removal has reached; the controller owns it, so a rebuilt page shows the same row.
    private var phase: VPNRemovalPhase { tunnel.vpnRemoval }
    /// The busy indicator follows `phase` with a delay (docs/ui-ux.md, M15): not before 300 ms, then at least 400 ms.
    @State private var showsBusy = false
    @State private var busyShownAt: ContinuousClock.Instant?
    @State private var confirmsRemoval = false

    var body: some View {
        Section {
            GeoLabeledContent("VPN 配置") {
                // The busy row also holds for the 400 ms minimum after the removal ended.
                switch phase == .removing || showsBusy ? VPNRemovalPhase.removing : phase {
                case .idle, .failed:
                    actions
                case .removing:
                    // Visible text next to the spinner (M16); until the delay has passed the row stays empty.
                    HStack(spacing: 6) {
                        if showsBusy {
                            ProgressView()
                                .controlSize(.small)
                            Text("正在移除 VPN 配置")
                                .geometryValue()
                                .brandSecondaryText()
                        }
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("正在移除 VPN 配置")
                    .accessibilityIdentifier("settings.remove_vpn_configuration.removing")
                case .removed:
                    Text("已从系统移除")
                        .geometryValue()
                        .brandSecondaryText()
                        .accessibilityIdentifier("settings.remove_vpn_configuration.removed")
                }
            }
            #if os(iOS)
            .listRowBackground(brand.surface)
            #endif
        } footer: {
            switch phase {
            case .idle, .removing:
                Text("从系统中移除此应用的 VPN 配置，并断开连接。")
                    .brandChromeText()
            case .failed:
                Text("VPN 配置移除失败，请重试。自动连接已暂停，手动连接后恢复。")
                    .foregroundStyle(brand.danger)
                    .accessibilityIdentifier("settings.remove_vpn_configuration.failed")
            case .removed:
                EmptyView()
            }
        }
        .alert("移除 VPN 配置？", isPresented: $confirmsRemoval) {
            Button("取消", role: .cancel) {}
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("settings.remove_vpn_configuration.cancel")
            Button("移除", role: .destructive, action: removeConfiguration)
                .accessibilityIdentifier("settings.remove_vpn_configuration.confirm")
        } message: {
            Text("移除后将断开 VPN 并退出已加入的组网网络，组网需手动重新加入。应用设置、订阅、节点列表、组网网络和密钥会保留，仅存于 VPN 配置的节点需重新导入。")
        }
        .task(id: phase == .removing) {
            await updateBusy(removing: phase == .removing)
        }
    }

    private var removalActionTitle: LocalizedStringKey {
        phase == .failed ? "重试移除 VPN 配置" : "移除 VPN 配置"
    }

    private var actions: some View {
        Menu {
            Button(removalActionTitle, role: .destructive) {
                confirmsRemoval = true
            }
            .accessibilityIdentifier("settings.remove_vpn_configuration")
        } label: {
            Label("更多", systemImage: "ellipsis.circle")
                .labelStyle(.iconOnly)
                #if os(iOS)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
                #endif
        }
        #if os(macOS)
        .menuStyle(.borderlessButton)
        .help("更多")
        #endif
        .accessibilityIdentifier("settings.vpn_configuration_actions")
    }

    /// The indicator appears after 300 ms of waiting and, once shown, stays for at least 400 ms. A removal that ends
    /// sooner never flashes it.
    private func updateBusy(removing: Bool) async {
        if removing {
            do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
            busyShownAt = .now
            showsBusy = true
            return
        }
        guard showsBusy, let shownAt = busyShownAt else { return }
        let remaining = Duration.milliseconds(400) - (ContinuousClock.now - shownAt)
        if remaining > .zero {
            // A cancelled wait only ends the minimum early: the indicator must not stay once the removal is over.
            try? await Task.sleep(for: remaining)
        }
        showsBusy = false
        busyShownAt = nil
    }

    private func removeConfiguration() {
        tunnel.startVPNConfigurationRemoval()
    }
}

/// The per Wi-Fi rules, one tap below the connection switch. Edits the owner's settings through a binding; the owner
/// saves every change.
struct OnDemandWiFiRulesPage: View {
    @Binding var settings: OnDemandSettings
    @State private var newSSID = ""
    @Environment(\.brand) private var brand

    var body: some View {
        Form {
            Section {
                ForEach($settings.wifi) { $rule in
                    Picker(rule.ssid, selection: $rule.action) {
                        actionChoices
                    }
                    .pickerStyle(.menu)
                    #if os(macOS)
                    .contextMenu {
                        Button("删除 \(rule.ssid)", role: .destructive) {
                            settings.removeRule(ssid: rule.ssid)
                        }
                    }
                    #endif
                }
                #if os(iOS)
                .onDelete { offsets in
                    settings.wifi.remove(atOffsets: offsets)
                }
                #endif
                HStack {
                    TextField("Wi-Fi 名称", text: $newSSID)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()
                        .onSubmit(addRule)
                    Button("添加", action: addRule)
                        .buttonStyle(.bordered)
                        .disabled(!canAdd)
                        .accessibilityIdentifier("settings.on_demand_add")
                }
                Picker("其他 Wi-Fi", selection: $settings.otherWiFi) {
                    actionChoices
                }
                #if os(iOS)
                Picker("蜂窝网络", selection: $settings.cellular) {
                    actionChoices
                }
                #endif
            } footer: {
                Text("加入网络时由系统立即执行，无需打开 App。设为“断开”的网络下，手动连接也会被断开。")
                    .brandChromeText()
            }
            #if os(iOS)
            .listRowBackground(brand.surface)
            #endif
        }
        .navigationTitle("Wi-Fi 规则")
        #if os(iOS)
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        .brandBars(brand)
        #else
        .formStyle(.grouped)
        #endif
    }

    @ViewBuilder
    private var actionChoices: some View {
        ForEach(OnDemandSettings.Action.allCases) { action in
            Text(OnDemandText.label(action)).tag(action)
        }
    }

    private var canAdd: Bool {
        let name = newSSID.trimmingCharacters(in: .whitespacesAndNewlines)
        return !name.isEmpty && name.utf8.count <= OnDemandSettings.maxSSIDBytes
            && settings.wifi.count < OnDemandSettings.maxWiFiRules
    }

    private func addRule() {
        guard canAdd else {
            return
        }
        // A newly named network is usually a trusted one (home, office): it starts as "disconnect".
        settings.setRule(ssid: newSSID, action: .disconnect)
        newSSID = ""
    }
}
