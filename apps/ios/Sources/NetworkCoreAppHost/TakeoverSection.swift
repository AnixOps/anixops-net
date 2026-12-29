import NetworkCoreBridge
import SwiftUI

/// Settings: how the tunnel takes over traffic, the tunnel interface, the system proxy or both, and what the system
/// proxy leaves alone. A change restarts a running tunnel.
struct TakeoverSection: View {
    var tunnel: TunnelController
    @State private var editingExceptions = false

    var body: some View {
        Group {
            settingsSection
            #if os(iOS)
            // On the phone the exceptions are a group of their own: a segmented control and a row with a label and a
            // value are not rows of one kind, and a group holds rows of one kind (alignment G6, G7).
            if tunnel.takeover.usesSystemProxy {
                Section {
                    Button {
                        editingExceptions = true
                    } label: {
                        LabeledContent("跳过代理的地址") {
                            Text(exceptionsSummary)
                                .brandChromeText()
                        }
                    }
                    .buttonStyle(.borderless)
                }
            }
            #endif
        }
        .sheet(isPresented: $editingExceptions) {
            ProxyExceptionsEditor(exceptions: tunnel.proxyExceptions) { exceptions in
                Task {
                    await tunnel.setProxyExceptions(exceptions)
                }
            }
            .brandSheet()
            #if os(macOS)
            .formSheetFrame()
            #endif
        }
    }

    private var settingsSection: some View {
        SettingsSection(header: "接管方式") {
            Picker(
                "接管方式",
                selection: Self.selection(tunnel)
            ) {
                ForEach(TrafficTakeover.choices(macOS: TunnelController.isMac)) { choice in
                    Text(Self.title(choice)).tag(choice)
                }
            }
            // iOS: an instant choice of a few is a segmented control; macOS: a pop-up button (macos-structure.md X6).
            #if os(macOS)
            .pickerStyle(.menu)
            // The pop-up is a control with a label of its own: the row is measured by its extent (G7).
            .geometryButton(name: "takeover-picker")
            #else
            .pickerStyle(.segmented)
            // A control with labels of its own: the row is measured by the control's extent (G7), as a button row is.
            .uiGeometry(role: .button, name: "takeover-picker")
            #endif
            .accessibilityIdentifier("settings.tun")
            // Marked text, so the check sees a row with a key and a value, not a row of the picker's kind (alignment G6).
            GeoLabeledContent("系统代理") {
                Text(systemProxyStatus)
                    .geometryValue()
                    .brandSecondaryText()
                    #if os(macOS)
                    // The id sits on the status text itself: a merged container has no role on macOS ("Unknown role" in the audit).
                    .accessibilityIdentifier("settings.system_proxy_status")
                    #endif
            }
            #if os(iOS)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("settings.system_proxy_status")
            #endif
            #if os(macOS)
            if tunnel.takeover.usesSystemProxy {
                // The Settings window has no navigation to push to: the list is edited in a sheet, as the Wi-Fi rules are.
                // Marked key, value and button, so the section's last row is measured by its content (G7). Centred
                // explicitly: a `LabeledContent` aligns on the first text baseline, which puts the text above the
                // row's centre next to the bordered button (G8), as on the extensions page's 解密域名 row.
                HStack(alignment: .center, spacing: 8) {
                    Text("跳过代理的地址")
                        .uiGeometry(role: .text, name: "key", style: .body)
                    Spacer(minLength: 8)
                    Text(exceptionsSummary)
                        .geometryValue()
                        .brandSecondaryText()
                    Button("编辑…") {
                        editingExceptions = true
                    }
                    .buttonStyle(.bordered)
                    .geometryButton()
                }
            }
            #endif
        } footer: {
            Text(Self.explanation(tunnel.takeover))
                .brandChromeText()
        }
    }

    /// 已设置 only while the tunnel is up and the mode sets the system proxy; the system takes the proxy back with the tunnel.
    private var systemProxyStatus: String {
        tunnel.takeover.usesSystemProxy && tunnel.connection == .connected
            ? String(localized: "已设置")
            : String(localized: "未设置")
    }

    private var exceptionsSummary: String {
        tunnel.proxyExceptions.isDefault
            ? String(localized: "默认")
            : String(localized: "\(tunnel.proxyExceptions.entries.count) 项")
    }

    /// The one binding of the takeover mode: the settings picker and the overview menu both switch through it, so a
    /// change restarts a running tunnel the same way from either.
    static func selection(_ tunnel: TunnelController) -> Binding<TrafficTakeover> {
        Binding(
            get: { tunnel.takeover },
            set: { next in
                Task {
                    await tunnel.setTakeover(next)
                }
            }
        )
    }

    static func title(_ takeover: TrafficTakeover) -> String {
        switch takeover {
        case .tunnelAndProxy:
            String(localized: "VPN + 系统代理")
        case .tunnel:
            String(localized: "仅 VPN")
        case .systemProxy:
            String(localized: "仅系统代理")
        }
    }

    /// What the mode does and what it costs, including the restart.
    static func explanation(_ takeover: TrafficTakeover) -> String {
        let restart = String(localized: "切换时如果已连接，会自动重连一次。")
        switch takeover {
        case .tunnelAndProxy:
            return String(localized: "VPN 接管全部流量，并将系统 HTTP / HTTPS 代理指向本机。") + restart
        case .tunnel:
            return String(localized: "仅用 VPN 接管全部流量，不设置系统代理。") + restart
        case .systemProxy:
            return String(localized: "仅设置系统 HTTP / HTTPS 代理，不创建默认路由；不遵守代理设置的 App 和 UDP 流量直接出去。") + restart
        }
    }
}

/// 接管方式 on the overview: the settings picker's choice as a compact pop-up menu, bound to the same state.
/// What the current mode does, including the reconnect on a switch, is its hint and tooltip.
struct TakeoverMenu: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand

    var body: some View {
        Menu {
            Picker("接管方式", selection: TakeoverSection.selection(tunnel)) {
                ForEach(TrafficTakeover.choices(macOS: TunnelController.isMac)) { choice in
                    Text(TakeoverSection.title(choice)).tag(choice)
                }
            }
            .pickerStyle(.inline)
            .labelsHidden()
        } label: {
            Text(TakeoverSection.title(tunnel.takeover))
                .lineLimit(1)
        }
        .menuStyle(.button)
        #if os(macOS)
        .buttonStyle(.bordered)
        .controlSize(.small)
        .fixedSize()
        #else
        .foregroundStyle(brand.primary)
        #endif
        .accessibilityLabel("接管方式")
        .accessibilityValue(TakeoverSection.title(tunnel.takeover))
        .accessibilityHint(TakeoverSection.explanation(tunnel.takeover))
        .accessibilityIdentifier("overview.tun")
        .help(TakeoverSection.explanation(tunnel.takeover))
    }
}

/// Edits the system proxy's exceptions as text, one entry per line; lines that do not parse are named and kept
/// out of the saved list.
struct ProxyExceptionsEditor: View {
    let exceptions: ProxyExceptions
    let save: (ProxyExceptions) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var text = ""
    @State private var rejected: [Int] = []

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextEditor(text: $text)
                        .font(.body.monospaced())
                        .plainTextEntry()
                        .frame(minHeight: 220)
                        .onChange(of: text) { _, value in
                            rejected = ProxyExceptions.parse(value).rejected
                        }
                } footer: {
                    Text("每行一项：域名、通配符（*.local）、IP 或网段（192.168.0.0/16）。这些地址不走系统代理。")
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
                if !rejected.isEmpty {
                    // The locale's list format, not a Chinese separator in every language.
                    let numbers: [String] = rejected.map { String($0) }
                    let lines = numbers.formatted(.list(type: .and))
                    Text(String(localized: "第 \(lines) 行不是域名、通配符或网段，保存时会去掉。"))
                        .foregroundStyle(brand.danger)
                        .listRowBackground(brand.surface)
                }
                Section {
                    Button("填入默认列表") {
                        text = ProxyExceptions().text
                    }
                    .buttonStyle(.borderless)
                    .disabled(text == ProxyExceptions().text)
                }
                .listRowBackground(brand.surface)
            }
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("跳过代理的地址")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") {
                        save(ProxyExceptions.parse(text).exceptions)
                        dismiss()
                    }
                }
            }
            .onAppear {
                text = exceptions.text
                rejected = []
            }
        }
    }
}
