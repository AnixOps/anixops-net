import AppKit
import NetworkCoreBridge
import NetworkExtension
import SwiftUI

// SwiftUI entry point for the macOS app. Like the iOS app target it compiles the NetworkCoreApp sources and the
// shared host files (TunnelController, ImportView, brand views) directly, so it uses them without imports.
@main
struct NetworkCoreMacApp: App {
    @State private var tunnel = TunnelController()
    // Held, not observed: an `@StateObject` would re-evaluate the scene body on every change of the state (its
    // `metrics` is set while the first windows are shown). Views that show the state observe it themselves.
    @State private var state = MacAppState()
    @State private var updater = AppUpdater()

    // The app's own appearance choice goes to AppKit before any window exists, and the app declares no Touch Bar
    // (`MacAppDelegate`).
    @NSApplicationDelegateAdaptor(MacAppDelegate.self) private var appDelegate

    init() {
        EngineCapabilities.install()
        ClientHealthMonitor.shared.start()
        AppNotifications.install()
    }

    var body: some Scene {
        // One main window: a VPN client has a single connection, so a second one would only repeat it.
        Window("AnixOps Net", id: MacAppState.mainWindowID) {
            MacMainWindow(tunnel: tunnel, state: state, updater: updater)
        }
        // Wide enough for the request table beside its inspector without squeezing the table's columns. The root view
        // keeps 900 x 560 (macos-structure.md X10); the inspector gives way first when the window narrows.
        .defaultSize(width: 1240, height: 800)
        .windowResizability(.contentMinSize)
        .commands {
            MacCommands(tunnel: tunnel, state: state)
        }

        // The live cards alone, for a corner of the screen; shares the overview's sampler (MacAppState.dashboard).
        Window("仪表盘", id: MacAppState.dashboardWindowID) {
            MacDashboardWindow(tunnel: tunnel, state: state)
                .toggleStyle(.switch)
                .onAppear {
                    state.dashboard.startNetworkMonitor()
                }
        }
        .defaultSize(width: 760, height: 560)
        .keyboardShortcut(AppShortcut.dashboard.keyboardShortcut)

        // Its own window, opened by ⌘, and the app menu's 设置… (AnixOps Design macos-structure.md X6): tabs, not a
        // page of the main window. It gets the main window's appearance and models.
        Settings {
            MacSettingsWindow(tunnel: tunnel, state: state, updater: updater)
        }
        // The window takes the size of the selected tab: fixed width, the height of its content.
        .windowResizability(.contentSize)

        MenuBarExtra {
            MenuBarContent(tunnel: tunnel, state: state)
        } label: {
            MenuBarLabel(tunnel: tunnel, state: state, updater: updater)
        }
    }
}

/// The menu bar item's icon. Its own view, so `tunnel.connection` is read here and not by the scene's body, which
/// would then be evaluated again on each change of the connection.
private struct MenuBarLabel: View {
    var tunnel: TunnelController
    var state: MacAppState
    var updater: AppUpdater

    var body: some View {
        Image(systemName: tunnel.connection == .connected ? "network.badge.shield.half.filled" : "network")
            .accessibilityLabel("AnixOps Net")
            // The menu bar item is there even when no window is (a launch at login that restores none): the
            // app's own work starts from here too. Started once, whichever comes first.
            .task {
                state.startApp(tunnel, updater: updater)
            }
    }
}

/// The main window's content. The scene's body holds only this view, so the scene's type stays shallow: the modifier
/// chain below is split in two modifiers (look, work) instead of one tall nested type that the Swift runtime has to
/// resolve in one go while a restored window is being shown.
private struct MacMainWindow: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    var updater: AppUpdater

    var body: some View {
        MacRootView(tunnel: tunnel, state: state)
            .modifier(MacMainWindowLook(updater: updater))
            .modifier(MacMainWindowWork(tunnel: tunnel, state: state, updater: updater))
    }
}

/// What the main window looks like: the updater, the appearance, the switch style, the screenshot hooks.
private struct MacMainWindowLook: ViewModifier {
    var updater: AppUpdater
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system

    func body(content: Content) -> some View {
        content
            .environment(updater)
            .preferredColorScheme(appearance.colorScheme)
            // The choice reaches AppKit as well (`MacAppAppearance`), here and not in the scene's body.
            .onChange(of: appearance) { _, new in
                MacAppAppearance.apply(new)
            }
            // SwiftUI's Toggle is a checkbox on macOS; every instant-effect setting in the window is a switch.
            .toggleStyle(.switch)
            // CI screenshots of the Settings window's tabs open it at launch (`-AnixOpsSettingsTab`).
            .modifier(MacSettingsLauncher())
            // CI screenshots wait until the window is key in an active app (`-AnixOpsReadyFile`).
            .screenshotReady()
            // The accessibility audit keeps the window inside a small CI display (`-AnixOpsFitScreen`).
            .fitsScreen()
    }
}

/// What the main window does: the sampler, the log of the connection, links, and the app's own work.
private struct MacMainWindowWork: ViewModifier {
    var tunnel: TunnelController
    var state: MacAppState
    var updater: AppUpdater

    func body(content: Content) -> some View {
        content
            .onAppear {
                state.dashboard.startNetworkMonitor()
            }
            // Logged once here, not by each window that shows the dashboard.
            .onChange(of: tunnel.connection) { previous, status in
                state.dashboard.tunnelChanged(from: previous, to: status, node: tunnel.nodeName)
            }
            .onChange(of: tunnel.message) { _, message in
                state.dashboard.messageShown(message)
            }
            // `anixops://` links from Shortcuts, other apps and web pages (`AppURLCommand`).
            .onOpenURL { url in
                Task {
                    if await tunnel.handle(url: url) == .openImport {
                        state.importing = true
                    }
                }
            }
            .task {
                #if DEBUG
                // Screenshots: made-up data instead of the saved configuration (`-AnixOpsDemo YES`).
                // `TunnelController.isDemo`, read directly: the sidebar's sections are not on the main actor.
                if UserDefaults.standard.bool(forKey: "AnixOpsDemo") {
                    tunnel.loadDemo()
                    // `-AnixOpsGeometry <name>`: writes the page's layout for the geometry check (MacGeometryDump.swift).
                    UIGeometryDump.startIfRequested()
                    return
                }
                #endif
                // Runs for the life of the app, not of this window (`MacAppState.startApp`).
                state.startApp(tunnel, updater: updater)
            }
    }
}

/// The Settings scene's content: the window gets the main window's appearance and models. Its own struct, so the scene's
/// body is `Settings { MacSettingsWindow(...) }` and not the tabs and their modifiers nested inside it.
private struct MacSettingsWindow: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    var updater: AppUpdater
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system

    var body: some View {
        MacSettingsView(tunnel: tunnel, state: state)
            .environment(updater)
            .preferredColorScheme(appearance.colorScheme)
            .onChange(of: appearance) { _, new in
                MacAppAppearance.apply(new)
            }
            .toggleStyle(.switch)
    }
}

/// Window-level state the menu commands and the menu bar item also change.
@MainActor
final class MacAppState: ObservableObject {
    static let mainWindowID = "main"
    static let dashboardWindowID = "dashboard"

    @Published var section: MacSection? = .home
    /// The page of 组网 the sidebar's child rows choose; 概览 is the one 组网 itself opens.
    @Published var meshSection = MacMeshSection.launch
    /// The child of 代理 the sidebar chose; nil is the first subscription, which 代理 itself opens.
    @Published var proxiesItem: MacProxiesItem?
    /// The child of 规则 the sidebar chose; 我的规则 is the one 规则 itself opens.
    @Published var rulesItem = MacRulesItem.mine
    /// The child of 扩展 the sidebar chose; 插件 is the one 扩展 itself opens.
    @Published var extensionsItem = MacExtensionsItem.plugins
    /// The plugin list, shared by the 插件 and HTTPS 解密 pages (the master switch governs the plugins).
    let plugins = PluginsModel()
    @Published var importing = false
    /// The command palette (⌘K) lies over the main window; the shortcut list (⌘/) is a sheet of it.
    @Published var showsPalette = false
    @Published var showsShortcuts = false
    /// A value tapped on the activity page: the request page opens filtered to it, and takes it once.
    @Published var requestSeed: RequestQuery?
    /// The one dashboard sampler every window shows (the overview page and the dashboard window).
    let dashboard = DashboardModel()

    /// Serves the command-line tool for the life of the app, also while the window is closed.
    private var control: MacControlService?
    /// The app's own work (`startApp`), which outlives the main window.
    private let lifetime = AppLifetimeTasks()
    private var terminationObserver: NSObjectProtocol?

    /// Reads the saved configuration, then starts what runs for the life of the app rather than of the main window:
    /// the command-line service, the metrics endpoint, the relay of script notifications (the System Extension
    /// cannot post them) and the automatic subscription updates and update checks. SwiftUI cancels a window's
    /// `.task` when the window closes, and the app stays in the menu bar after that, so none of it runs there. Called
    /// from the main window and the menu bar item; it starts once. The screenshots' demo starts none of it.
    func startApp(_ tunnel: TunnelController, updater: AppUpdater) {
        #if DEBUG
        // `TunnelController.isDemo`, read directly: the sidebar's sections are not on the main actor.
        if UserDefaults.standard.bool(forKey: "AnixOpsDemo") {
            // The settings page shows the metrics switch once the service exists (S14); the demo creates it but
            // does not apply it, so nothing listens until the switch is turned on.
            if metrics == nil {
                metrics = MacMetricsService(tunnel: tunnel)
            }
            return
        }
        #endif
        lifetime.start("launch") { [weak self] in
            if !tunnel.loaded {
                await tunnel.load()
            }
            guard let self else {
                return
            }
            // 启动后自动连接 (S5): once per run, also when the app was opened at login with no window.
            tunnel.connectOnLaunchIfWanted()
            // The `anixops` command-line tool talks to this app (MacControlService).
            self.startControl(tunnel)
            // The loopback Prometheus endpoint, when turned on in Settings (MacMetricsService).
            self.startMetrics(tunnel)
            // One relay only: the engine's queue is emptied by each read.
            self.lifetime.start("script-notifications") {
                await tunnel.relayScriptNotifications()
            }
            // Subscription groups update on their own while the app runs; a Mac app stays open for long.
            // The 30-minute pick of the fastest node, when turned on (清单 S6).
            self.lifetime.start("auto-fastest") {
                while !Task.isCancelled {
                    await tunnel.runAutoFastestIfDue()
                    try? await Task.sleep(for: .seconds(60))
                }
            }
            self.lifetime.start("subscriptions-and-updates") {
                while !Task.isCancelled {
                    await tunnel.refreshDueSubscriptions()
                    // Once a day at most, and only in a build with an update feed (AppUpdater).
                    await updater.checkIfDue()
                    try? await Task.sleep(for: .seconds(15 * 60))
                }
            }
        }
    }

    func startControl(_ tunnel: TunnelController) {
        if control == nil {
            control = MacControlService(tunnel: tunnel)
        }
        control?.start()
    }

    /// The Prometheus endpoint; nil until the configuration is loaded.
    @Published private(set) var metrics: MacMetricsService?

    func startMetrics(_ tunnel: TunnelController) {
        if metrics == nil {
            metrics = MacMetricsService(tunnel: tunnel)
        }
        metrics?.apply()
    }

    init() {
        // The command-line socket goes with the app, so a stale file does not answer for it (`MacControlService.stop`).
        terminationObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.lifetime.cancelAll()
                self?.control?.stop()
            }
        }
        #if DEBUG
        // CI screenshots open a given page: `-AnixOpsSection proxies`.
        if let name = UserDefaults.standard.string(forKey: "AnixOpsSection"), let section = MacSection(rawValue: name) {
            self.section = section
        }
        // … and a child of 代理 or 规则: `-AnixOpsSubpage groups|mine|sets|dns|tools`.
        switch UserDefaults.standard.string(forKey: "AnixOpsSubpage") ?? "" {
        case "groups":
            proxiesItem = .policyGroups
        case "mine":
            rulesItem = .mine
        case "sets":
            rulesItem = .sets
        case "dns":
            rulesItem = .dns
        case "tools":
            rulesItem = .tools
        case "plugin":
            extensionsItem = .plugins
        case "mappings":
            extensionsItem = .mappings
        case "decryption", "trusted", "untrusted":
            extensionsItem = .decryption
        default:
            break
        }
        // … and the command palette over it: `-AnixOpsPalette YES`.
        showsPalette = UserDefaults.standard.bool(forKey: "AnixOpsPalette")
        // … or the import sheet: `-AnixOpsImport YES`.
        importing = UserDefaults.standard.bool(forKey: "AnixOpsImport")
        #endif
    }
}

/// The sidebar's sections. Settings is not one of them: it is its own window (`MacSettingsView`).
enum MacSection: String, CaseIterable, Identifiable, Hashable {
    case home
    case proxies
    /// 组网 (docs/mesh-ui.md), after 代理, on an engine that runs mesh networks (`MeshSupport`).
    case mesh
    case rules
    case extensions
    case activity
    /// 请求 (live-data.md L16-L25): the connection list with its inspector; in debug mode the capture list is
    /// `.activity`.
    case requests
    /// Debug mode's exit (plan G2): direct or through a node, with the subscriptions, nodes and rules.
    case exit

    var id: String { rawValue }

    /// The pages under the sidebar heading 观察 in proxy mode.
    static let observed: [MacSection] = [.activity, .requests]

    /// The sidebar for a mode. Debug mode is the same on every platform (docs/debug-mode.md): Requests · Rewrite ·
    /// Exit · Settings, opening on the requests, with proxies and rules under Exit.
    static func sections(for mode: AppMode?) -> [MacSection] {
        if mode == .debug {
            return [.activity, .extensions, .exit]
        }
        return [.home, .proxies] + (meshShown ? [.mesh] : []) + [.rules, .extensions, .activity, .requests]
    }

    /// The sections a window can be on in a mode: the sidebar's, and in debug mode also the proxies and the rules,
    /// which are folders under 出口 there.
    static func reachable(in mode: AppMode?) -> [MacSection] {
        sections(for: mode) + (mode == .debug ? [.proxies, .rules] : [])
    }

    /// Whether the sidebar has 组网: on an engine that runs mesh networks, and in the demo of debug builds (CI
    /// screenshots), which answers with a made-up network whatever the release gate says.
    private static var meshShown: Bool {
        #if DEBUG
        // `TunnelController.isDemo`, read directly: the sidebar's sections are not on the main actor.
        if UserDefaults.standard.bool(forKey: "AnixOpsDemo") {
            return true
        }
        #endif
        return MeshSupport.available
    }

    /// The section's name in a mode: in debug mode Activity is the requests and Extensions are "Rewrite".
    func title(in mode: AppMode?) -> LocalizedStringKey {
        guard mode == .debug else {
            return title
        }
        switch self {
        case .activity:
            return "请求"
        case .extensions:
            return "改写"
        default:
            return title
        }
    }

    var title: LocalizedStringKey {
        switch self {
        case .home:
            return "概览"
        case .proxies:
            return "代理"
        case .mesh:
            return "组网"
        case .rules:
            return "规则"
        case .extensions:
            return "扩展"
        case .activity:
            return "活动"
        case .requests:
            return "请求"
        case .exit:
            return "出口"
        }
    }

    var systemImage: String {
        switch self {
        case .home:
            return "house.fill"
        case .proxies:
            return "globe"
        case .mesh:
            return "point.3.connected.trianglepath.dotted"
        case .rules:
            return "arrow.triangle.branch"
        case .extensions:
            return "puzzlepiece.extension.fill"
        case .activity:
            return "waveform.path.ecg"
        case .requests:
            return "list.bullet.rectangle"
        case .exit:
            return "globe"
        }
    }
}

/// A child of 代理 in the sidebar: one row per subscription, then the policy groups (macos-structure.md X1).
enum MacProxiesItem: Hashable {
    case subscription(String)
    case policyGroups

    /// What the page shows for `item`: itself when it still exists, otherwise the active subscription (the first
    /// one when none is active); nil without subscriptions.
    static func resolve(_ item: MacProxiesItem?, in groups: SubscriptionGroups) -> MacProxiesItem? {
        switch item {
        case .policyGroups?:
            return .policyGroups
        case let .subscription(id)? where groups.group(id: id) != nil:
            return item
        default:
            return (groups.active ?? groups.groups.first).map { .subscription($0.id) }
        }
    }
}

/// A child of 规则 in the sidebar (macos-structure.md X1).
enum MacRulesItem: String, CaseIterable, Identifiable, Hashable {
    case mine
    case sets
    case dns
    case tools

    var id: String { rawValue }

    var title: LocalizedStringKey {
        switch self {
        case .mine:
            return "我的规则"
        case .sets:
            return "规则集"
        case .dns:
            return "DNS"
        case .tools:
            return "规则工具"
        }
    }

    /// The same words as `title`, as text.
    var name: String {
        switch self {
        case .mine:
            return String(localized: "我的规则")
        case .sets:
            return String(localized: "规则集")
        case .dns:
            return "DNS"
        case .tools:
            return String(localized: "规则工具")
        }
    }

    var systemImage: String {
        switch self {
        case .mine:
            return "text.alignleft"
        case .sets:
            return "tray.2"
        case .dns:
            return "network"
        case .tools:
            return "checkmark.shield"
        }
    }

    var sidebarIdentifier: String {
        "sidebar-rules-\(rawValue)"
    }
}

/// A child of 扩展 in the sidebar (macos-structure.md X1): the plugin list, the mappings and the HTTPS decryption
/// settings.
enum MacExtensionsItem: String, CaseIterable, Identifiable, Hashable {
    case plugins
    case mappings
    case decryption

    var id: String { rawValue }

    var title: LocalizedStringKey {
        switch self {
        case .plugins:
            return "插件"
        case .mappings:
            return "映射"
        case .decryption:
            return "HTTPS 解密"
        }
    }

    /// The same words as `title`, as text.
    var name: String {
        switch self {
        case .plugins:
            return String(localized: "插件")
        case .mappings:
            return String(localized: "映射")
        case .decryption:
            return String(localized: "HTTPS 解密")
        }
    }

    var systemImage: String {
        switch self {
        case .plugins:
            return "puzzlepiece"
        case .mappings:
            return "arrow.triangle.swap"
        case .decryption:
            return "lock.shield"
        }
    }

    var sidebarIdentifier: String {
        "sidebar-extensions-\(rawValue)"
    }
}

/// Glyph tile colors for the macOS client. They are the
/// generated `Brand.tile*` tokens: light chart colours, so the white glyph stays at least 3:1 in both themes.
enum MacTileColor {
    static let indigo = Brand.tileIndigo
    static let sky = Brand.tileSky
    static let green = Brand.tileGreen
    static let orange = Brand.tileOrange
    static let purple = Brand.tilePurple
    static let pink = Brand.tilePink
    static let teal = Brand.tileTeal
    static let gray = Brand.tileGray
    static let red = Brand.tileRed
}

extension TunnelController {
    var phase: ConnectPhase {
        ConnectPhase(status: connection, hasNode: canConnect)
    }

    var toggleTitle: LocalizedStringKey {
        // "连接" alone is the noun "Connection" in the catalog, so the verb has its own key.
        isConnected ? "断开" : "action.connect"
    }
}

/// The app menu additions: import, connect or disconnect, the pages, the command palette and the request list's own commands. Every shortcut comes from `AppShortcut`, which the
/// shortcut list also shows (AnixOps Design `guidelines/keyboard.md` K1, K9, K17).
struct MacCommands: Commands {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    /// Set by the request list while it is on screen (`CaptureRequestsView`).
    @FocusedValue(\.requestListCommands) private var requests
    /// Set by the proxies and rules pages (`MacPageCommands`).
    @FocusedValue(\.macPageCommands) private var page

    private var pauseTitle: LocalizedStringKey {
        requests?.paused == true ? "继续刷新" : "暂停刷新"
    }

    private var sourcesTitle: LocalizedStringKey {
        requests?.showsSources == true ? "隐藏来源" : "显示来源"
    }

    private var detailsTitle: LocalizedStringKey {
        requests?.showsDetails == true ? "隐藏详情" : "显示详情"
    }

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("导入节点…") {
                state.importing = true
            }
            .keyboardShortcut(AppShortcut.importNodes.keyboardShortcut)
        }
        CommandGroup(before: .sidebar) {
            OpenPaletteButton(state: state)
                .keyboardShortcut(AppShortcut.palette.keyboardShortcut)
            Divider()
            Button(pauseTitle) {
                requests?.togglePause?()
            }
            .keyboardShortcut(AppShortcut.pauseRequests.keyboardShortcut)
            .disabled(requests?.togglePause == nil)
            Button(detailsTitle) {
                requests?.toggleDetails?()
            }
            .keyboardShortcut(AppShortcut.requestDetails.keyboardShortcut)
            .disabled(requests?.toggleDetails == nil)
            Button(sourcesTitle) {
                requests?.toggleSources?()
            }
            .keyboardShortcut(AppShortcut.requestSources.keyboardShortcut)
            .disabled(requests?.toggleSources == nil)
            Button("恢复默认列") {
                requests?.resetColumns?()
            }
            .keyboardShortcut(AppShortcut.requestColumns.keyboardShortcut)
            .disabled(requests?.resetColumns == nil)
            // The debug request page's toolbar 筛选 menu, as a submenu; enabled only on that page.
            Menu("筛选") {
                ForEach(requests?.quickFilters ?? []) { filter in
                    Button {
                        filter.toggle()
                    } label: {
                        if filter.selected {
                            Label(filter.title, systemImage: "checkmark")
                        } else {
                            Text(verbatim: filter.title)
                        }
                    }
                }
                Divider()
                Button("清除筛选") {
                    requests?.clearFilters?()
                }
                .keyboardShortcut(AppShortcut.clearFilters.keyboardShortcut)
                .disabled(requests?.clearFilters == nil)
            }
            .disabled(requests?.quickFilters.isEmpty ?? true)
            Divider()
            Button("测试延迟") {
                page?.testLatency?()
            }
            .keyboardShortcut(AppShortcut.testLatency.keyboardShortcut)
            .disabled(page?.testLatency == nil)
            Button("选择最快节点") {
                page?.pickFastest?()
            }
            .keyboardShortcut(AppShortcut.pickFastest.keyboardShortcut)
            .disabled(page?.pickFastest == nil)
            Button("更新订阅") {
                page?.updateSubscription?()
            }
            .keyboardShortcut(AppShortcut.updateSubscription.keyboardShortcut)
            .disabled(page?.updateSubscription == nil)
            Button("编辑规则文本…") {
                page?.editRules?()
            }
            .keyboardShortcut(AppShortcut.editRules.keyboardShortcut)
            .disabled(page?.editRules == nil)
            Button("查询出口 IP") {
                page?.lookUpExitIP?()
            }
            .keyboardShortcut(AppShortcut.lookUpExitIP.keyboardShortcut)
            .disabled(page?.lookUpExitIP == nil)
            Button("导入插件…") {
                page?.importPlugin?()
            }
            .keyboardShortcut(AppShortcut.importPlugin.keyboardShortcut)
            .disabled(page?.importPlugin == nil)
            Button("添加映射…") {
                page?.addMapping?()
            }
            .keyboardShortcut(AppShortcut.addMapping.keyboardShortcut)
            .disabled(page?.addMapping == nil)
            Button("恢复默认列") {
                page?.resetColumns?()
            }
            .disabled(page?.resetColumns == nil)
            Button("恢复订阅顺序") {
                page?.restoreOrder?()
            }
            .disabled(page?.restoreOrder == nil)
            Divider()
        }
        CommandMenu("前往") {
            let sections = MacSection.sections(for: tunnel.appMode)
            ForEach(Array(sections.enumerated()), id: \.element) { index, section in
                if let shortcut = AppShortcut.page(index) {
                    OpenSectionButton(state: state, section: section, title: section.title(in: tunnel.appMode))
                        .keyboardShortcut(shortcut.keyboardShortcut)
                }
            }
        }
        CommandMenu("连接") {
            Button(tunnel.toggleTitle) {
                tunnel.toggle()
            }
            .keyboardShortcut(AppShortcut.toggle.keyboardShortcut)
            .disabled(tunnel.phase == .unconfigured || tunnel.phase == .disconnecting)
        }
        CommandGroup(replacing: .help) {
            Button("键盘快捷键") {
                state.showsShortcuts = true
            }
            .keyboardShortcut(AppShortcut.shortcuts.keyboardShortcut)
        }
    }
}

/// Opens the command palette over the main window, bringing the window back if it was closed.
private struct OpenPaletteButton: View {
    @Environment(\.openWindow) private var openWindow
    @ObservedObject var state: MacAppState

    var body: some View {
        Button("命令面板…") {
            openWindow(id: MacAppState.mainWindowID)
            NSApp.activate(ignoringOtherApps: true)
            state.showsPalette.toggle()
        }
    }
}

/// Brings the main window forward on a section; reopens it if the user closed it.
private struct OpenSectionButton: View {
    @Environment(\.openWindow) private var openWindow
    @ObservedObject var state: MacAppState
    let section: MacSection
    let title: LocalizedStringKey

    var body: some View {
        Button(title) {
            state.section = section
            openWindow(id: MacAppState.mainWindowID)
            NSApp.activate(ignoringOtherApps: true)
        }
    }
}

/// The menu bar item: the status, one connect switch, the proxy mode and a way back to the window.
private struct MenuBarContent: View {
    @Environment(\.openWindow) private var openWindow
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    var body: some View {
        Text(tunnel.phase.title)
        if tunnel.appMode == .debug {
            Text(tunnel.debugExitSummary)
        } else if let name = tunnel.nodeName {
            Text(name)
        }
        // A connect from here may fail while the window is closed: say so here too.
        if let message = tunnel.message {
            Text(message)
            Button("打开 AnixOps Net 查看") {
                showWindow()
            }
        }
        Divider()
        if tunnel.phase == .unconfigured {
            Button("导入节点…") {
                state.importing = true
                showWindow()
            }
        } else {
            Button(tunnel.toggleTitle) {
                tunnel.toggle()
            }
            .disabled(tunnel.phase == .disconnecting)
            if !tunnel.runsDirectProfile {
                modePicker
            }
        }
        Divider()
        Button("打开 AnixOps Net") {
            showWindow()
        }
        Button("打开仪表盘") {
            openWindow(id: MacAppState.dashboardWindowID)
            NSApp.activate(ignoringOtherApps: true)
        }
        Button("退出 AnixOps Net") {
            NSApp.terminate(nil)
        }
    }

    private var modePicker: some View {
        Picker("代理模式", selection: Binding(
            get: { tunnel.mode },
            set: { mode in
                Task {
                    await tunnel.setMode(mode)
                }
            }
        )) {
            if tunnel.library != nil {
                Text("规则").tag(ProxyMode.rule)
            }
            Text("全局").tag(ProxyMode.global)
            Text("直连").tag(ProxyMode.direct)
        }
        .pickerStyle(.inline)
    }

    private func showWindow() {
        openWindow(id: MacAppState.mainWindowID)
        NSApp.activate(ignoringOtherApps: true)
    }
}

/// The appearance picked in Settings, applied to the whole app at the AppKit level. `.preferredColorScheme` only
/// reaches the window once SwiftUI has built it, so AppKit's materials (title bar, sidebar, toolbar) could draw
/// their first pass in the system appearance and then again in the app's. `NSApplication.appearance` is inherited
/// by every window, including ones opened later; `nil` follows the system.
@MainActor
enum MacAppAppearance {
    /// The stored choice, read from the defaults directly (the `-appearance dark` launch argument of the screenshots
    /// is in the same domain); `@AppStorage` is not read outside a scene's body.
    static var stored: Appearance {
        Appearance(rawValue: UserDefaults.standard.string(forKey: Appearance.storageKey) ?? "") ?? .system
    }

    static func apply(_ appearance: Appearance) {
        let target: NSAppearance?
        switch appearance.normalized {
        case .system:
            target = nil
        case .light:
            target = NSAppearance(named: .aqua)
        case .dark, .oled:
            target = NSAppearance(named: .darkAqua)
        }
        // Not assigned again when unchanged: setting it makes every window redraw.
        if NSApplication.shared.appearance?.name != target?.name {
            NSApplication.shared.appearance = target
        }
    }
}

/// Applies the stored appearance in `applicationWillFinishLaunching`: after AppKit has finished its own launch (the
/// AccentColor asset applies from there; set from `App.init` the accent came out system blue in every picture) and
/// before the first window is created, so the title bar, the sidebar and the toolbar do their first material pass in
/// the app's appearance, not in the system's and then again in the app's.
///
/// It also keeps the app free of Touch Bar content: no item of its own, and no automatic "Customize Touch Bar…" menu item
/// that would make the system build one for the window (the accessibility audit found an empty Touch Bar on every page).
final class MacAppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        NSApplication.shared.isAutomaticCustomizeTouchBarMenuItemEnabled = false
        MainActor.assumeIsolated {
            MacAppAppearance.apply(MacAppAppearance.stored)
        }
    }
}
