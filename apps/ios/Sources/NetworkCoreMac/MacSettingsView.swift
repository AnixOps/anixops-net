import AppKit
import NetworkCoreBridge
import ServiceManagement
import SwiftUI

/// The tabs of the Settings window (AnixOps Design macos-structure.md X6): an icon and a label each, one grouped
/// form per tab.
enum MacSettingsTab: String, CaseIterable, Identifiable, Hashable {
    case general
    case connection
    case appearance
    case notifications
    case privacy
    case advanced

    var id: String { rawValue }

    var title: LocalizedStringKey {
        switch self {
        case .general:
            "通用"
        case .connection:
            "连接"
        case .appearance:
            "外观"
        case .notifications:
            "通知"
        case .privacy:
            "隐私"
        case .advanced:
            "高级"
        }
    }

    var systemImage: String {
        switch self {
        case .general:
            "gearshape"
        case .connection:
            "network"
        case .appearance:
            "paintbrush"
        case .notifications:
            "bell"
        case .privacy:
            "hand.raised"
        case .advanced:
            "slider.horizontal.3"
        }
    }

    /// The tab the window opens on. CI screenshots open a given one: `-AnixOpsSettingsTab advanced` (debug builds
    /// only), together with the window itself (`MacSettingsLauncher`).
    static var launch: MacSettingsTab? {
        #if DEBUG
        UserDefaults.standard.string(forKey: "AnixOpsSettingsTab").flatMap(MacSettingsTab.init(rawValue:))
        #else
        nil
        #endif
    }
}

/// The Settings window, opened by ⌘, (the `Settings` scene) and by every command that goes to a setting. A tab bar
/// above one grouped form per tab; the width is fixed and the height follows the tab's content.
struct MacSettingsView: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @Environment(\.colorScheme) private var colorScheme
    @State private var tab = MacSettingsTab.launch ?? .general

    var body: some View {
        // The same palette as the main window (`MacRootView`), so both follow the appearance chosen here.
        let brand = BrandPalette.resolve(appearance: appearance, scheme: colorScheme)
        TabView(selection: $tab) {
            MacSettingsTabItem(tab: .general) { MacGeneralSettings(tunnel: tunnel) }
            MacSettingsTabItem(tab: .connection) { MacConnectionSettings(tunnel: tunnel) }
            MacSettingsTabItem(tab: .appearance) { MacAppearanceSettings() }
            MacSettingsTabItem(tab: .notifications) { MacNotificationSettings(tunnel: tunnel) }
            MacSettingsTabItem(tab: .privacy) { MacPrivacySettings(tunnel: tunnel) }
            MacSettingsTabItem(tab: .advanced) { MacAdvancedSettings(tunnel: tunnel, state: state) }
        }
        .frame(width: 620)
        // A failure of a setting is told where it was made; the main window shows it too, when it is open.
        .modifier(MacSettingsNoticeInset(tunnel: tunnel))
        .environment(\.brand, brand)
    }
}

/// One tab of the Settings window: its label and tag in one place, so the tab bar is six flat siblings of one type.
private struct MacSettingsTabItem<Content: View>: View {
    let tab: MacSettingsTab
    @ViewBuilder var content: Content

    var body: some View {
        content
            // The tab is addressable by `settings.tab.<name>`, as the phone's subpage rows are (parity gate `open`).
            .tabItem {
                Label(tab.title, systemImage: tab.systemImage)
                    .accessibilityIdentifier("settings.tab.\(tab.rawValue)")
            }
            .tag(tab)
    }
}

/// The notice above the tabs.
private struct MacSettingsNoticeInset: ViewModifier {
    var tunnel: TunnelController

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .top, spacing: 0) {
            if let message = tunnel.message {
                MacNotice(text: message) {
                    tunnel.clearMessage()
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 10)
            }
        }
    }
}

/// 通用: how the app is used, what it does at login, updates and the version.
private struct MacGeneralSettings: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var opensAtLogin = SMAppService.mainApp.status == .enabled
    @State private var loginError: String?

    var body: some View {
        Form {
            AppModeSection(tunnel: tunnel)

            Section("启动") {
                Toggle(isOn: $opensAtLogin) {
                    Text("登录 Mac 后打开 AnixOps Net").uiGeometry(role: .text, name: "key", style: .body)
                }
                    .accessibilityIdentifier("settings.start_after_login")
                    .onChange(of: opensAtLogin) { _, enabled in
                        // Also fires when a failed change is reverted below; only act on a real change.
                        if enabled != (SMAppService.mainApp.status == .enabled) {
                            setOpensAtLogin(enabled)
                        }
                    }
                if let loginError {
                    Text(loginError)
                        .font(.caption)
                        .foregroundStyle(brand.danger)
                }
            }

            MacUpdateSection()

            Section("关于") {
                GeoLabeledContent("版本") {
                    Text(Self.version).geometryValue()
                }
                GeoLabeledContent("用户协议") {
                    Link("查看", destination: TermsConsent.url)
                        .accessibilityIdentifier("settings.terms")
                }
                GeoLabeledContent("隐私政策") {
                    Link("查看", destination: PrivacyPolicy.url)
                }
            }
        }
        .settingsTabForm()
    }

    private func setOpensAtLogin(_ enabled: Bool) {
        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            loginError = nil
        } catch {
            loginError = String(localized: "无法更改登录项，请在 系统设置 > 通用 > 登录项 中调整。")
        }
        let actual = SMAppService.mainApp.status == .enabled
        if actual != opensAtLogin {
            opensAtLogin = actual
        }
    }

    private static var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "—"
        let build = info?["CFBundleVersion"] as? String ?? "—"
        return "\(short) (\(build))"
    }
}

/// 连接: what the app does by itself, reconnecting by itself, with the Wi-Fi rules edited in a sheet.
private struct MacConnectionSettings: View {
    var tunnel: TunnelController

    var body: some View {
        Form {
            AutomationSections(tunnel: tunnel)
            OnDemandSections(tunnel: tunnel)
        }
        .settingsTabForm()
    }
}

/// 外观: light, dark or the system's, one pop-up button.
private struct MacAppearanceSettings: View {
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system

    var body: some View {
        Form {
            Section {
                Picker("外观", selection: $appearance.normalized) {
                    ForEach(Appearance.choices) { option in
                        Text(option.label).tag(option)
                    }
                }
                .pickerStyle(.menu)
                .accessibilityIdentifier("settings.appearance")
            }
        }
        .settingsTabForm()
    }
}

private struct MacNotificationSettings: View {
    var tunnel: TunnelController

    var body: some View {
        Form {
            NotificationSettingsSection(tunnel: tunnel)
        }
        .settingsTabForm()
    }
}

/// 隐私: what is stored and sent, and the diagnostics (restart the core, restore the network, check the
/// configuration; 高级 is already at the height limit). Debug mode, which has no overview with its usage card, also
/// has the traffic statistics here, in a sheet.
private struct MacPrivacySettings: View {
    var tunnel: TunnelController
    @State private var showsStats = false

    var body: some View {
        Form {
            PrivacySettingsSection(tunnel: tunnel)
            CoreMaintenanceSection(tunnel: tunnel)
            ConfigCheckSection(tunnel: tunnel)

            if tunnel.appMode == .debug {
                Section("诊断") {
                    Button {
                        showsStats = true
                    } label: {
                        MacTileLabel(title: "流量统计", systemImage: "chart.bar", color: MacTileColor.teal)
                    }
                    .buttonStyle(.borderless)
                }
            }
        }
        .settingsTabForm()
        .sheet(isPresented: $showsStats) {
            NavigationStack {
                TrafficStatsView(tunnel: tunnel)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                showsStats = false
                            }
                            .keyboardShortcut(.defaultAction)
                        }
                    }
            }
            .brandSheet()
            .frame(minWidth: 520, minHeight: 520)
        }
    }
}

/// 高级: how traffic is taken over, the gateway, QUIC, the command line, access for AI tools and the metrics.
private struct MacAdvancedSettings: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    var body: some View {
        Form {
            TakeoverSection(tunnel: tunnel)
            MacGatewaySection(tunnel: tunnel)
            BlockQuicSection(tunnel: tunnel)
            MacCommandLineSection()
            MacAgentAccessSection()
            if let metrics = state.metrics {
                MacMetricsSection(metrics: metrics)
            }
        }
        .settingsTabForm()
    }
}

/// Opens the Settings window on a launch argument, for the CI screenshots of its tabs (debug builds only).
struct MacSettingsLauncher: ViewModifier {
    @Environment(\.openSettings) private var openSettings
    #if DEBUG
    @MainActor private static var opened = false
    #endif

    func body(content: Content) -> some View {
        #if DEBUG
        // Not from inside the scene's first graph update: CI run 47964347628 crashed 2.3 s after launch with a stack
        // overflow (`.task { openSettings() }` → showSettingsWindow → makeKeyAndOrderFront → updateScenePhase →
        // 7 × AppGraph.graphDidChange ↔ AppDelegate.scenesDidChange → Settings.body), the Settings.body recursion
        // of #419. So wait until the main window is key, then open on the next main run-loop turn, once per launch.
        content.task {
            guard MacSettingsTab.launch != nil, !Self.opened else { return }
            if NSApp.keyWindow == nil {
                for await _ in NotificationCenter.default.notifications(named: NSWindow.didBecomeKeyNotification) {
                    break
                }
            }
            guard !Self.opened else { return }
            Self.opened = true
            DispatchQueue.main.async { openSettings() }
        }
        #else
        content
        #endif
    }
}

extension View {
    /// A tab's grouped form at its content's height, so the window follows the tab as a system Settings window does;
    /// a tab taller than `SettingsTabHeight.limit` points scrolls.
    func settingsTabForm() -> some View {
        modifier(SettingsTabHeight())
    }
}

/// The content height of a tab's form, measured on the form laid out at its ideal height.
private struct SettingsTabHeightKey: PreferenceKey {
    static let defaultValue: CGFloat = 0

    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

/// Takes the scroller (and so its gutter) away from the scroll views around the tab. `.scrollIndicators(.hidden)` only
/// hides the knob: with a mouse attached (a legacy scroller, 15 to 17 points) the gutter is still reserved when the
/// tab is taller than the window and scrolls, and the form's right inset would be 17 points wider than its left.
private struct NoScrollerGutter: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        DispatchQueue.main.async { Self.apply(from: view) }
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        DispatchQueue.main.async { Self.apply(from: view) }
    }

    private static func apply(from view: NSView) {
        var current: NSView? = view
        while let next = current {
            if let scroll = next as? NSScrollView {
                if scroll.hasVerticalScroller || scroll.scrollerStyle != .overlay {
                    scroll.scrollerStyle = .overlay
                    scroll.hasVerticalScroller = false
                    scroll.tile()
                }
            }
            current = next.superview
        }
    }
}

private struct SettingsTabHeight: ViewModifier {
    /// The tallest a tab gets; a taller one scrolls. The window is the tab and the tab bar (about 90 points), and it
    /// has to fit the display it is on, under the menu bar and above the Dock: on a Mac with a tall display this is
    /// the usual 700, on a small one (a 1024 × 768 or a 13-inch 1280 × 800 display) the window stays whole, so every
    /// control that is not scrolled out is within reach.
    static var limit: CGFloat {
        let display = NSScreen.main?.visibleFrame.height ?? 1000
        return min(700, max(420, display - 100))
    }

    /// The window grows downward from where it opened (centred at the first, shorter height): moved up when it then
    /// reaches below the display's visible area (the Dock), so the controls at its foot can be reached.
    private static func keepWindowOnDisplay() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
            guard let window = NSApp.windows.first(where: { $0.identifier?.rawValue == "com_apple_SwiftUI_Settings_window" }),
                  let visible = window.screen?.visibleFrame else { return }
            var frame = window.frame
            if frame.minY < visible.minY, frame.height <= visible.height {
                frame.origin.y = visible.minY
                window.setFrame(frame, display: true, animate: false)
            }
        }
    }

    /// Until the first measurement: about a tab of a few sections, never 0.
    @State private var measured: CGFloat = 420

    func body(content: Content) -> some View {
        ScrollView {
            content
                .formStyle(.grouped)
                .scrollDisabled(true)
                // The form's own scroller (it does not scroll here) would take 15 points of the form's right inset.
                .scrollIndicators(.hidden)
                .fixedSize(horizontal: false, vertical: true)
                .background(NoScrollerGutter())
                .background {
                    GeometryReader { proxy in
                        Color.clear.preference(key: SettingsTabHeightKey.self, value: proxy.size.height)
                    }
                }
        }
        .scrollBounceBehavior(.basedOnSize)
        .scrollIndicators(.hidden)
        .onPreferenceChange(SettingsTabHeightKey.self) { height in
            if height > 0 {
                measured = height
                Self.keepWindowOnDisplay()
            }
        }
        .frame(height: min(measured, Self.limit))
    }
}
