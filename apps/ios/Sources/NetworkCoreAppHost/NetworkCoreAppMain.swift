import NetworkCoreBridge
import NetworkCorePhoneLink
import NetworkExtension
import SwiftUI
import UIKit

// SwiftUI entry point for the containing app. The app target compiles NetworkCoreApp sources directly,
// so this file refers to AppCoordinator without importing the NetworkCoreApp module.
@main
struct NetworkCoreAppMain: App {
    @State private var tunnel = TunnelController()
    /// AI tools on a paired computer; listens only while the app is not in the background.
    @State private var phoneLink = PhoneLinkController.forApp()
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @Environment(\.scenePhase) private var scenePhase

    init() {
        EngineCapabilities.install()
        ClientHealthMonitor.shared.start()
        AppNotifications.install()
    }

    var body: some Scene {
        WindowGroup {
            RootView(tunnel: tunnel)
                .environment(phoneLink)
                .background(BrandWindowTint())
                .background(PhoneLinkConfirmationPresenter(confirmations: phoneLink.confirmations))
                .preferredColorScheme(appearance.colorScheme)
                .task {
                    phoneLink.setPhase(PhoneLinkPhase(scenePhase))
                    #if DEBUG
                    // Screenshots: made-up data instead of the saved configuration (`-AnixOpsDemo YES`).
                    if TunnelController.isDemo {
                        tunnel.loadDemo()
                        // `-AnixOpsGeometry <name>`: writes the page's layout for the geometry check (UIGeometryDump.swift).
                        UIGeometryDump.startIfRequested()
                        // `-AnixOpsDemoPhoneLink`: paired computers, a pairing or a question (PhoneLinkDemo.swift).
                        await phoneLink.loadDemoState()
                        return
                    }
                    #endif
                    // Not in the demo above: without a host the phone never listens for a computer.
                    phoneLink.attach(host: tunnel)
                    // A background refresh may have launched the app and read everything already. `loaded` alone is not
                    // enough: a background launch before the first unlock could not read the subscription groups, and
                    // the front loads again so the groups appear (writes refuse to replace them until then).
                    if !tunnel.loaded || !tunnel.subscriptionsRead {
                        await tunnel.load()
                    }
                    await tunnel.refreshDueSubscriptions()
                    // 启动后自动连接 (S5), once the saved configuration is read.
                    tunnel.connectOnLaunchIfWanted()
                }
                .onChange(of: tunnel.connection) {
                    phoneLink.connectionChanged()
                }
                // The 30-minute pick of the fastest node, when turned on (清单 S6); it runs while the app is open.
                .task {
                    while !Task.isCancelled {
                        await tunnel.runAutoFastestIfDue()
                        try? await Task.sleep(for: .seconds(60))
                    }
                }
        }
        .onChange(of: scenePhase) { _, phase in
            phoneLink.setPhase(PhoneLinkPhase(phase))
            switch phase {
            case .active:
                Task {
                    // Settings, the widget, Control Center, the Live Activity or Shortcuts may have changed the VPN
                    // configuration while the app was in the background.
                    await tunnel.reloadProfile()
                    // A background update may have left the running tunnel on the nodes from before it.
                    tunnel.reconnectIfPending()
                    await tunnel.refreshDueSubscriptions()
                }
            case .background:
                tunnel.scheduleBackgroundRefresh()
            default:
                break
            }
        }
        // Subscription groups that are due update in the background too (`TunnelController.scheduleBackgroundRefresh`).
        // The system may launch the app for it without a window, so it reads the saved data itself first
        // (`refreshInBackground`), then ends a Live Activity the tunnel has left behind while the app was not running.
        .backgroundTask(.appRefresh(TunnelController.backgroundRefreshID)) {
            await tunnel.refreshInBackground()
            await LiveActivityController.sync(tunnel: tunnel)
        }
    }
}

/// The brand accent, set once for the whole scene: the UIKit window's `tintColor` (tab bar selection, links, list
/// icons and the other accent elements inherit it). It is not a SwiftUI `.tint(`, which would recolour the switches
/// too; a UISwitch's on-colour ignores `tintColor`, so switches stay the system green. The AccentColor asset alone
/// is not picked up by SwiftUI. Dynamic, so it follows the system and the in-app appearance override
/// (`ui_lint.py` U10: this is the one `tintColor =` in the app; the
/// window of a computer's confirmation uses it too).
struct BrandWindowTint: UIViewRepresentable {
    func makeUIView(context: Context) -> TintProbe { TintProbe() }
    func updateUIView(_ uiView: TintProbe, context: Context) {}

    final class TintProbe: UIView {
        override func didMoveToWindow() {
            super.didMoveToWindow()
            isUserInteractionEnabled = false
            window?.tintColor = UIColor { traits in
                UIColor(traits.userInterfaceStyle == .dark ? BrandPalette.dark.primary : BrandPalette.light.primary)
            }
        }
    }
}

/// The top-level sections of the iPhone and iPad app. Proxy mode: overview, proxies, mesh (only when the engine has
/// the module), rules (rules and extensions as two segments) and settings. In debug mode the requests take the place
/// of proxies and rules, which move into Settings › Exit, and the extensions are the "Rewrite" tab. Debug mode has no
/// overview, so its connect switch sits in a bar under every tab instead (`DebugConnectBar`).
enum AppTab: Hashable, CaseIterable, Identifiable {
    case home
    case requests
    case proxies
    /// 组网, in proxy mode when the engine has the mesh module (docs/mesh-ui.md, 入口与导航).
    case mesh
    case rules
    /// Debug mode's 改写; proxy mode has the extensions as a segment of 规则 (`RulesTabView`).
    case extensions
    /// Debug mode's exit (plan G2): direct or through a node, with the subscriptions, nodes and rules.
    case exit
    case settings

    /// Debug mode is the same on every platform (docs/debug-mode.md): Requests · Rewrite · Exit · Settings, opening
    /// on the requests.
    static func tabs(for mode: AppMode?, mesh: Bool) -> [AppTab] {
        if mode == .debug {
            return [.requests, .extensions, .exit, .settings]
        }
        return mesh ? [.home, .proxies, .mesh, .rules, .settings] : [.home, .proxies, .rules, .settings]
    }

    /// The tab the app opens on. CI screenshots open a given one: `-AnixOpsSection proxies` (debug builds only).
    static var launchTab: AppTab {
        #if DEBUG
        switch UserDefaults.standard.string(forKey: "AnixOpsSection") {
        case "requests":
            return .requests
        case "proxies":
            return .proxies
        case "mesh":
            return .mesh
        case "rules":
            // `rules:groups`: the policy groups moved from the rules to the proxies page.
            return ProxiesSegment.launch == .groups ? .proxies : .rules
        case "extensions":
            return .extensions
        case "exit":
            return .exit
        case "settings":
            return .settings
        default:
            // `-AnixOpsMesh` (screenshots, UI tests) opens the mesh page.
            return MeshPage.Segment.launch == nil ? .home : .mesh
        }
        #else
        return .home
        #endif
    }

    /// The tab to show when `tab` is asked for in a mode: proxy mode has the extensions inside 规则.
    static func shown(_ tab: AppTab, mode: AppMode?) -> AppTab {
        tab == .extensions && mode != .debug ? .rules : tab
    }

    /// The tab's name in a mode: the extensions are "Rewrite" in debug mode, where plugins and mappings rewrite traffic.
    func title(in mode: AppMode?) -> LocalizedStringKey {
        self == .extensions && mode == .debug ? "改写" : title
    }

    var id: Self {
        self
    }

    var title: LocalizedStringKey {
        switch self {
        case .home:
            return "概览"
        case .requests:
            return "请求"
        case .proxies:
            return "代理"
        case .mesh:
            return "组网"
        case .rules:
            return "规则"
        case .extensions:
            return "扩展"
        case .exit:
            return "出口"
        case .settings:
            return "设置"
        }
    }

    var systemImage: String {
        switch self {
        case .home:
            return "house"
        case .requests:
            return "list.bullet.rectangle"
        case .proxies:
            return "globe"
        case .mesh:
            return "point.3.connected.trianglepath.dotted"
        case .rules:
            return "arrow.triangle.branch"
        case .extensions:
            return "puzzlepiece.extension"
        case .exit:
            return "globe"
        case .settings:
            return "slider.horizontal.3"
        }
    }
}

/// Tabs on iPhone and in a narrow iPad window; a sidebar with the same sections on a regular-width iPad window.
struct RootView: View {
    var tunnel: TunnelController
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var tab = AppTab.launchTab
    @State private var proxiesSegment = ProxiesSegment.launch
    @State private var rulesSegment = RulesSegment.launch
    /// Shared by the tab bar (whether there is a 组网 tab, and its attention badge) and the mesh page.
    @State private var mesh = MeshModel()
    @State private var importing = false
    @AppStorage(OnboardingView.storageKey) private var onboardingDone = false
    @AppStorage(TermsConsent.storageKey) private var acceptedTerms = ""
    @AppStorage(LiveActivityController.storageKey) private var liveActivity = true
    @Environment(\.scenePhase) private var scenePhase

    /// First run only: after loading, with nothing imported and the welcome screen never closed.
    private var showsOnboarding: Binding<Bool> {
        Binding(
            get: {
                // Unread groups (Keychain locked) are not "nothing imported".
                tunnel.loaded && tunnel.subscriptionsRead && tunnel.appMode == .proxy && tunnel.hasNoNodes
                    && !onboardingDone && !needsTerms
            },
            set: { shown in
                if !shown {
                    onboardingDone = true
                }
            }
        )
    }

    /// Nothing else is usable until the user agreement is accepted (`TermsConsent`).
    private var needsTerms: Bool {
        TermsConsent.needsConsent(accepted: acceptedTerms)
    }

    var body: some View {
        let brand = BrandPalette.resolve(appearance: appearance, scheme: colorScheme)
        Group {
            if needsTerms {
                TermsConsentView {
                    acceptedTerms = TermsConsent.version
                }
            } else if tunnel.loaded, tunnel.appMode == nil {
                ModeChoiceView { mode in
                    Task {
                        await tunnel.setAppMode(mode)
                    }
                }
            } else if sizeClass == .regular {
                splitView(brand)
            } else {
                tabView
            }
        }
        .environment(\.brand, brand)
        // Every way of starting HTTPS decryption asks here first (`TunnelController.requireDecryptionConsent()`).
        .decryptionConsentAlert(tunnel)
        .sheet(isPresented: $importing) {
            ImportView(tunnel: tunnel)
                .brandSheet()
                .environment(\.brand, brand)
        }
        // `anixops://` links from Shortcuts, other apps and web pages (`AppURLCommand`).
        .onOpenURL { url in
            guard !needsTerms else {
                return
            }
            Task {
                // Someone who arrives through a link (a subscription, usually) uses the proxy client: they are not
                // asked which mode they want (plan A4). A link that launched the app arrives before the saved mode
                // was read, so the check waits for `load()`: a nil mode before then is not "never picked", and
                // setting one would replace a saved debug mode.
                let loaded = await tunnel.awaitLoaded()
                var isCommand = false
                if case .success = AppURLCommand.parse(url) {
                    isCommand = true
                }
                if let mode = AppMode.forLinkArrival(current: tunnel.appMode, loaded: loaded, isCommand: isCommand) {
                    await tunnel.setAppMode(mode)
                }
                if await tunnel.handle(url: url) == .openImport {
                    importing = true
                }
            }
        }
        .onChange(of: tunnel.appMode, initial: true) { _, mode in
            // Each mode opens on its first tab: the overview, or the requests in debug mode. Before the mode has
            // been read there is nothing to check against: resetting then would drop a tab only debug mode has.
            guard mode != nil else {
                return
            }
            let wanted = AppTab.shown(tab, mode: mode)
            // The mesh tab is kept here: whether it exists is only known once the engine has answered.
            let tabs = AppTab.tabs(for: mode, mesh: true)
            if tabs.contains(wanted) {
                tab = wanted
            } else if let first = tabs.first {
                tab = first
            }
        }
        .modifier(MeshTabStatus(tunnel: tunnel, mesh: mesh, tab: $tab))
        .onChange(of: tunnel.loaded && tunnel.subscriptionsRead) { _, loaded in
            // Someone who already has nodes never needs the welcome screen, even after deleting them all later.
            if loaded, !tunnel.hasNoNodes {
                onboardingDone = true
            }
        }
        .onChange(of: activityInputs, initial: true) { _, _ in
            LiveActivityController.sync(
                enabled: liveActivity,
                connection: tunnel.connection,
                nodeName: tunnel.nodeName,
                outboundKind: tunnel.outboundKind,
                connectedSince: tunnel.connectedSince
            )
        }
        .fullScreenCover(isPresented: showsOnboarding) {
            OnboardingView {
                onboardingDone = true
                // The import sheet opens once the cover has gone.
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(450))
                    importing = true
                }
            } later: {
                onboardingDone = true
            }
            .environment(\.brand, brand)
        }
    }

    /// What the Live Activity shows, plus the foreground state, since iOS only starts one from the open app.
    private var activityInputs: ActivityInputs {
        ActivityInputs(
            enabled: liveActivity,
            active: scenePhase == .active,
            connection: tunnel.connection,
            nodeName: tunnel.nodeName,
            connectedSince: tunnel.connectedSince
        )
    }

    private var tabs: [AppTab] {
        // `tab == .mesh` before the engine has answered: only a launch argument gets there (screenshots, UI tests).
        AppTab.tabs(for: tunnel.appMode, mesh: mesh.available || tab == .mesh)
    }

    /// The mesh tab's badge while the mesh has something to say (the entry's `attention`).
    private func badge(_ section: AppTab) -> Text? {
        guard section == .mesh, mesh.entry.bool("attention") else {
            return nil
        }
        return Text(verbatim: "!")
    }

    private struct ActivityInputs: Equatable {
        let enabled: Bool
        let active: Bool
        let connection: NEVPNStatus
        let nodeName: String?
        let connectedSince: Date?
    }

    private var tabView: some View {
        TabView(selection: $tab) {
            ForEach(tabs) { section in
                content(section)
                    .debugConnectBar(tunnel, section: section)
                    .tabItem { Label(section.title(in: tunnel.appMode), systemImage: section.systemImage) }
                    .badge(badge(section))
                    .tag(section)
            }
        }
    }

    private func splitView(_ brand: BrandPalette) -> some View {
        NavigationSplitView {
            List(selection: Binding<AppTab?>(get: { tab }, set: { tab = $0 ?? tab })) {
                ForEach(tabs) { section in
                    Label(section.title(in: tunnel.appMode), systemImage: section.systemImage)
                        .badge(badge(section))
                        .tag(section)
                }
            }
            .navigationTitle(Text(verbatim: "AnixOps Net"))
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
        } detail: {
            content(tab)
                .debugConnectBar(tunnel, section: tab)
                .id(tab)
        }
        .navigationSplitViewStyle(.balanced)
        #if os(iOS)
        // `.id(tab)` above drops a pushed record page without popping it.
        .onChange(of: tab) {
            if tunnel.recordPageOpen {
                tunnel.leaveRecordPage()
            }
        }
        #endif
    }

    @ViewBuilder
    private func content(_ section: AppTab) -> some View {
        switch section {
        case .home:
            HomeView(
                tunnel: tunnel,
                tab: $tab,
                importing: $importing,
                proxiesSegment: $proxiesSegment,
                rulesSegment: $rulesSegment
            )
        case .requests:
            NavigationStack {
                CaptureRequestsView(tunnel: tunnel)
            }
        case .proxies:
            ProxiesView(tunnel: tunnel, importing: $importing, segment: $proxiesSegment)
        case .mesh:
            NavigationStack {
                MeshPage(tunnel: tunnel, model: mesh)
            }
        case .rules:
            RulesTabView(tunnel: tunnel, segment: $rulesSegment)
        case .extensions:
            ExtensionsView(tunnel: tunnel)
        case .exit:
            NavigationStack {
                ExitSettingsView(tunnel: tunnel)
            }
        case .settings:
            SettingsView(tunnel: tunnel)
        }
    }
}

/// Keeps the mesh status current for the tab bar (whether there is a 组网 tab, and its badge), and leaves that tab
/// when the engine turns out to have no mesh module. The mesh page reads the status itself while it is shown.
private struct MeshTabStatus: ViewModifier {
    var tunnel: TunnelController
    var mesh: MeshModel
    @Binding var tab: AppTab
    @Environment(\.scenePhase) private var scenePhase

    private struct PollKey: Equatable {
        let status: NEVPNStatus
        let polls: Bool
    }

    private var key: PollKey {
        let wanted = tab != .mesh || !mesh.available
        return PollKey(status: tunnel.vpnConnection, polls: scenePhase == .active && wanted && tunnel.appMode != .debug)
    }

    func body(content: Content) -> some View {
        content
            .onChange(of: mesh.available) { _, available in
                if !available, tab == .mesh {
                    tab = .home
                }
            }
            .task(id: key) {
                if key.polls {
                    await mesh.poll(tunnel)
                }
            }
    }
}

extension View {
    /// Navigation and tab bars keep the system material: AnixOps Design's frosted bars over `bg`, in both themes.
    func brandBars(_ brand: BrandPalette) -> some View {
        self
    }
}
