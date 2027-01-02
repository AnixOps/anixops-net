import NetworkCoreBridge
import NetworkExtension
import SwiftUI

/// Home: the connect card answers "am I connected, and for how long"; the rows under it name the node, the routing
/// mode and the subscription; below them a dashboard of cards the user can reorder and hide. Once the connect card
/// scrolls away a compact switch takes its place in the navigation bar.
struct HomeView: View {
    var tunnel: TunnelController
    @Binding var tab: AppTab
    @Binding var importing: Bool
    @Binding var proxiesSegment: ProxiesSegment
    @Binding var rulesSegment: RulesSegment
    @Environment(\.brand) private var brand
    @State private var dashboard = DashboardModel()
    @AppStorage(DashboardLayout.storageKey) private var layoutStorage = ""
    @State private var heroVisible = true
    @State private var editing = false
    @State private var picking = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let scrollSpace = homeScrollSpace
    /// The height of the collapsed navigation bar, under which the connect card scrolls away.
    private static let barHeight: CGFloat = 44

    private var phase: ConnectPhase {
        ConnectPhase(status: tunnel.connection, hasNode: tunnel.canConnect)
    }

    #if DEBUG
    private var demoScrollsToLastSession: Bool {
        TunnelController.isDemo && TunnelController.demoLastSession && dashboard.lastSession != nil
            // Once the demo is connected (a UI test pressed the switch) the page stays where it is: the layout change
            // of connecting must not scroll the status line away from the switch that was just pressed.
            && !tunnel.isConnected
    }
    #endif

    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: 12) {
                        ConnectCard(tunnel: tunnel, phase: phase, importing: $importing)
                            .background(
                                GeometryReader { proxy in
                                    Color.clear.preference(
                                        key: HeroBottomKey.self,
                                        value: proxy.frame(in: .named(Self.scrollSpace)).maxY
                                    )
                                }
                            )
                        if let notice = tunnel.notice {
                            NoticeCard(notice: notice, perform: perform) {
                                tunnel.clearMessage()
                            }
                        }
                        // 节点, 分流模式 and 订阅 (清单 H7).
                        OverviewRows(tunnel: tunnel, phase: phase, picking: $picking, showSubscription: showNodes)
                        if tunnel.appMode != .debug {
                            CaptureRecordsCard(tunnel: tunnel)
                        }
                        // Network, profile, mode, node and exit as plain values (live-data L6).
                        ActivityContextLine(tunnel: tunnel, model: dashboard, showsTakeover: true)
                            .padding(.horizontal, 4)
                            .padding(.vertical, 4)
                        DashboardGrid(
                            tunnel: tunnel,
                            model: dashboard,
                            layout: DashboardLayout(storage: layoutStorage),
                            showProxies: showNodes,
                            showRules: showRules,
                            showGroups: showGroups
                        )
                    }
                    .coordinateSpace(name: homeContentSpace)
                    // The content column, inside the 16 pt gutter: the frame the geometry check measures (G3).
                    .uiGeometry(role: .pageContent, name: "home")
                    .padding(.horizontal, 16)
                    .padding(.top, 4)
                    .padding(.bottom, 24)
                }
                .coordinateSpace(name: Self.scrollSpace)
                #if DEBUG
                // `-AnixOpsDemoSession last-session`: the 上次连接 top hosts card (fifth) sits below the fold, so
                // the picture scrolls to the first card, so it sits just below the top bar and no card is half-hidden under
                // it (demo only; the real app never scrolls by itself). The scroll converges on layout instead of
                // waiting: scrolling to the anchor again is a no-op once it is there, and whenever the content above it
                // finishes layout or changes height the anchor's position changes, which scrolls again.
                .task(id: dashboard.lastSession?.endedAt) {
                    if demoScrollsToLastSession {
                        proxy.scrollTo(lastSessionScrollAnchor, anchor: .top)
                    }
                }
                .onPreferenceChange(LastSessionAnchorKey.self) { _ in
                    if demoScrollsToLastSession {
                        proxy.scrollTo(lastSessionScrollAnchor, anchor: .top)
                    }
                }
                #endif
            }
            .onPreferenceChange(HeroBottomKey.self) { bottom in
                // The card counts as gone once its bottom edge passes under the top bar.
                let visible = bottom > Self.barHeight + 12
                if visible != heroVisible {
                    withAnimation(reduceMotion ? nil : .easeInOut(duration: BrandMotion.standard)) {
                        heroVisible = visible
                    }
                }
            }
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("概览")
            .toolbar {
                homeToolbar
            }
            .brandBars(brand)
            .sheet(isPresented: $editing) {
                DashboardEditSheet(layoutStorage: $layoutStorage)
                    .brandSheet()
            }
            .sheet(isPresented: $picking) {
                NodePickerSheet(tunnel: tunnel, showProxies: showNodes, showGroups: showGroups)
                    .brandSheet()
            }
            .task(id: tunnel.connection) {
                #if DEBUG
                if TunnelController.isDemo, tunnel.connection == .connected {
                    dashboard.loadDemo()
                } else if TunnelController.demoLastSession, TunnelController.isDemo {
                    dashboard.loadDemoLastSession()
                }
                #endif
                await dashboard.poll(tunnel)
            }
            .task(id: tunnel.connection) {
                // The fixed sites and the direct path are timed when the tunnel comes up (清单 H8, H9).
                #if DEBUG
                if TunnelController.isDemo {
                    return
                }
                #endif
                guard tunnel.connection == .connected else {
                    // Off: the app's own traffic is direct, so the direct delay can be timed here.
                    await dashboard.probeDirect(tunnelConnected: false)
                    return
                }
                await dashboard.testSiteDelays(tunnel)
            }
            .onAppear {
                dashboard.startNetworkMonitor()
            }
            .onChange(of: tunnel.connection) { previous, status in
                dashboard.tunnelChanged(from: previous, to: status, node: tunnel.nodeName)
            }
            .onChange(of: tunnel.message) { _, message in
                dashboard.messageShown(message)
            }
        }
    }

    /// Where the subscriptions and nodes are: their own tab, or the exit in debug mode.
    private var nodesTab: AppTab {
        tunnel.appMode == .debug ? .exit : .proxies
    }

    private func perform(_ action: AppNotice.Action) {
        switch action {
        case .retry:
            tunnel.clearMessage()
            // Only ever connects: the tunnel may be back already (On Demand), and a toggle would then disconnect it.
            tunnel.connect()
        case .chooseNode:
            picking = true
        case let .refreshSubscription(groupID):
            tunnel.clearMessage()
            Task {
                await tunnel.refreshSubscription(groupID)
            }
        case let .resumeNode(node):
            tunnel.clearMessage()
            Task {
                await tunnel.resumeNode(node)
            }
        case .importNode:
            tunnel.clearMessage()
            importing = true
        }
    }

    @ToolbarContentBuilder
    private var homeToolbar: some ToolbarContent {
        if !heroVisible, phase != .unconfigured {
            ToolbarItem(placement: .topBarLeading) {
                CompactConnectButton(tunnel: tunnel, phase: phase)
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Button("编辑") {
                editing = true
            }
            .accessibilityLabel("编辑概览")
        }
        // Importing nodes is a proxy-mode action; debug mode imports them under Settings › Exit.
        if tunnel.appMode != .debug {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    importing = true
                } label: {
                    Image(systemName: "plus")
                }
                .accessibilityLabel("导入节点")
            }
        }
    }

    /// The nodes: their own tab, or the exit in debug mode.
    private func showNodes() {
        proxiesSegment = .nodes
        tab = nodesTab
    }

    private func showGroups() {
        proxiesSegment = .groups
        tab = nodesTab
    }

    private func showRules() {
        rulesSegment = .rules
        tab = .rules
    }
}

/// The grouped rows under the connect card: the node in use (opens the picker), the routing mode and the
/// subscription with its usage and update.
private struct OverviewRows: View {
    var tunnel: TunnelController
    let phase: ConnectPhase
    /// Opens the node picker.
    @Binding var picking: Bool
    let showSubscription: () -> Void
    @Environment(\.brand) private var brand

    /// The rule mode needs a node list (subscription rules or the local rules); a single pasted node offers global
    /// and direct only.
    private var modes: [ProxyMode] {
        tunnel.library == nil ? [.global, .direct] : ProxyMode.allCases
    }

    /// The direct profile (debug mode without a node) has no rules or node to switch between.
    private var showsMode: Bool {
        phase != .unconfigured && !tunnel.runsDirectProfile
    }

    private var subscription: SubscriptionGroup? {
        tunnel.appMode == .debug ? nil : tunnel.subscriptions.active
    }

    private var isEmpty: Bool {
        !tunnel.runsDirectProfile && tunnel.nodeName == nil && !showsMode && subscription == nil
    }

    var body: some View {
        if !isEmpty {
            BrandCard(padding: 0) {
                VStack(spacing: 0) {
                    nodeRow
                    if showsMode {
                        Divider().padding(.leading, 16)
                        modeRow
                    }
                    if let subscription {
                        Divider().padding(.leading, 16)
                        subscriptionRow(subscription)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var nodeRow: some View {
        if tunnel.runsDirectProfile {
            // Nothing to pick here, the exit is in Settings.
            row {
                Text("出口 · 直连")
                    .foregroundStyle(brand.text)
                Spacer(minLength: 0)
            }
        } else if let name = tunnel.nodeName {
            Button {
                picking = true
            } label: {
                row {
                    Text("节点")
                        .foregroundStyle(brand.text)
                    Spacer(minLength: 8)
                    Text(name)
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                    chevron
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("当前节点 \(name)"))
            .accessibilityHint(Text("选择其他节点"))
        }
    }

    private var chevron: some View {
        Image(systemName: "chevron.right")
            .font(.footnote.weight(.semibold))
            .foregroundStyle(brand.text2)
            .accessibilityHidden(true)
    }

    private var modeRow: some View {
        row {
            Text("分流模式")
                .foregroundStyle(brand.text)
                .accessibilityHidden(true)
            Spacer(minLength: 8)
            modePicker
        }
    }

    private var modePicker: some View {
        let selection = Binding<ProxyMode>(
            get: { tunnel.mode },
            set: { mode in
                Task {
                    await tunnel.setMode(mode)
                }
            }
        )
        return Picker("分流模式", selection: selection) {
            ForEach(modes) { mode in
                Text(ProxyModeText.title(mode)).tag(mode)
            }
        }
        .pickerStyle(.menu)
        .labelsHidden()
        .accessibilityIdentifier("overview.routing_mode")
    }

    private func subscriptionRow(_ group: SubscriptionGroup) -> some View {
        let updating = tunnel.updatingGroups.contains(group.id)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Button(action: showSubscription) {
                    HStack(spacing: 8) {
                        Text("订阅")
                            .foregroundStyle(brand.text)
                        Text(verbatim: group.name)
                            .foregroundStyle(brand.text2)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Spacer(minLength: 8)
                    }
                    .frame(minHeight: 28)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                Button("更新") {
                    Task {
                        _ = await tunnel.refreshSubscription(group.id)
                    }
                }
                .buttonStyle(.borderless)
                .font(.subheadline.weight(.semibold))
                .disabled(!group.isUpdatable || updating)
                .accessibilityLabel("更新订阅")
                .accessibilityIdentifier("overview.subscription_update")
            }
            SubscriptionGroupSummary(group: group, updating: updating)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("overview.subscription")
    }

    private func row<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        HStack(spacing: 8) {
            content()
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .frame(minHeight: 48)
    }
}

/// Where the connect card's bottom edge is in the scroll view, to know when it has scrolled away.
private struct HeroBottomKey: PreferenceKey {
    static let defaultValue: CGFloat = .greatestFiniteMagnitude

    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = nextValue()
    }
}

/// The hero card: the connection's state, how long it has run, and the connect switch.
private struct ConnectCard: View {
    var tunnel: TunnelController
    let phase: ConnectPhase
    @Binding var importing: Bool
    @Environment(\.brand) private var brand
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    /// Side by side normally; at the accessibility text sizes the switch goes under the status so the elapsed time
    /// keeps a full line.
    private var heroLayout: AnyLayout {
        typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
            : AnyLayout(HStackLayout(spacing: 16))
    }

    private var switchIsOn: Bool {
        phase == .on || phase == .connecting || phase == .reasserting
    }

    /// Without a node the switch opens the import page instead (docs/ui-ux.md, 入口不变量 3).
    private var switchBinding: Binding<Bool> {
        Binding(
            get: { switchIsOn },
            set: { on in
                if phase == .unconfigured {
                    importing = true
                } else if on != switchIsOn {
                    tunnel.toggle()
                }
            }
        )
    }

    /// A property of its own keeps `body` small enough for the type checker.
    private var connectSwitch: some View {
        let toggle = Toggle(isOn: switchBinding) {
            Text("连接")
        }
        return toggle
            .toggleStyle(.switch)
            .labelsHidden()
            // The card is dark in both appearances: the off track must show on it.
            .environment(\.colorScheme, .dark)
            .disabled(phase == .disconnecting)
            .accessibilityLabel(Text("连接"))
            .accessibilityIdentifier("connect-switch")
            .sensoryFeedback(.success, trigger: phase) { _, new in new == .on }
            .sensoryFeedback(.impact(weight: .light), trigger: phase) { _, new in new == .connecting }
    }

    private var status: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(phase.title)
                .font(BrandFont.title)
                .contentTransition(.opacity)
                .accessibilityIdentifier("overview.state")
            subtitle
                .font(.footnote.monospacedDigit())
                .foregroundStyle(Brand.lineMuted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .animation(reduceMotion ? nil : .easeInOut(duration: BrandMotion.standard), value: phase)
    }

    var body: some View {
        heroLayout {
            status
            connectSwitch
        }
        .foregroundStyle(Brand.line)
        .padding(16)
        .frame(maxWidth: .infinity)
        .background(brand.heroGradient, in: RoundedRectangle(cornerRadius: BrandRadius.hero, style: .continuous))
        .overlay(
            // AnixOps Design's dark highlight edge keeps the slate tile's edge on a black background.
            RoundedRectangle(cornerRadius: BrandRadius.hero, style: .continuous)
                .strokeBorder(Brand.lineEdge, lineWidth: 1)
        )
    }

    @ViewBuilder
    private var subtitle: some View {
        switch phase {
        case .on:
            if let since = tunnel.connectedSince {
                TimelineView(.periodic(from: since, by: 1)) { context in
                    Text(ConnectElapsed.text(from: since, to: context.date))
                }
            } else {
                Text(" ")
            }
        case .off:
            if let hint = tunnel.offHint {
                Text(hint)
            } else {
                Text("轻点连接")
            }
        case .unconfigured:
            Text("轻点导入第一个节点")
        case .connecting:
            Text("正在建立安全隧道")
        case .reasserting:
            Text("网络已切换，马上恢复")
        case .disconnecting:
            Text(" ")
        }
    }
}

/// The connect switch in the top bar while the hero card is scrolled away: the route-line mark and the elapsed
/// time or status.
private struct CompactConnectButton: View {
    var tunnel: TunnelController
    let phase: ConnectPhase
    @Environment(\.brand) private var brand

    var body: some View {
        Button {
            tunnel.toggle()
        } label: {
            HStack(spacing: 6) {
                RouteLineMark(phase: phase, size: 22)
                label
                    .font(.footnote.weight(.semibold).monospacedDigit())
                    .lineLimit(1)
            }
            .foregroundStyle(Brand.line)
            .padding(.leading, 8)
            .padding(.trailing, 12)
            .frame(height: 40)
            .background(brand.heroGradient, in: Capsule())
        }
        .buttonStyle(PressableStyle())
        .disabled(phase == .disconnecting)
        .accessibilityLabel(phase.accessibilityLabel)
        .accessibilityIdentifier("connect-switch")
    }

    @ViewBuilder
    private var label: some View {
        if phase == .on, let since = tunnel.connectedSince {
            TimelineView(.periodic(from: since, by: 1)) { context in
                Text(ConnectElapsed.text(from: since, to: context.date))
            }
        } else {
            Text(phase.title)
        }
    }
}

/// Shrinks slightly while pressed, without the default list highlight.
/// With Reduce Motion on it does not scale; the press still shows as a slight fade.
struct PressableStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.96 : 1)
            .opacity(configuration.isPressed && reduceMotion ? 0.8 : 1)
            .animation(reduceMotion ? nil : .spring(response: 0.25, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// An error or notice: what happened in one plain sentence, the buttons that fix it, and the raw error folded
/// under 技术详情. Developer mode has the full diagnostics.
private struct NoticeCard: View {
    @Environment(\.brand) private var brand
    let notice: AppNotice
    let perform: (AppNotice.Action) -> Void
    let dismiss: () -> Void

    var body: some View {
        BrandCard {
            VStack(alignment: .leading, spacing: 12) {
                HStack(alignment: .top, spacing: 12) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(brand.warning)
                        .accessibilityHidden(true)
                    Text(notice.text)
                        .font(.subheadline)
                        .foregroundStyle(brand.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("app-notice")
                    Button(action: dismiss) {
                        Image(systemName: "xmark")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(brand.text2)
                            .frame(width: 28, height: 28)
                            // A 44 pt target without moving the icon.
                            .padding(8)
                            .contentShape(Rectangle())
                    }
                    .padding(-8)
                    .accessibilityLabel("关闭提示")
                }
                if !notice.actions.isEmpty {
                    // Stacked when large text no longer fits the buttons side by side.
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) {
                            actionButtons
                        }
                        VStack(spacing: 8) {
                            actionButtons
                        }
                    }
                }
                if let detail = notice.detail {
                    DisclosureGroup {
                        Text(detail)
                            .font(.caption.monospaced())
                            .foregroundStyle(brand.text2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(10)
                            .background(brand.raised, in: RoundedRectangle(cornerRadius: BrandRadius.chip, style: .continuous))
                            .textSelection(.enabled)
                    } label: {
                        Text("技术详情")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(brand.text2)
                    }
                }
            }
        }
    }

    private var actionButtons: some View {
        ForEach(Array(notice.actions.enumerated()), id: \.offset) { index, action in
            actionButton(action, primary: index == 0)
        }
    }

    @ViewBuilder
    private func actionButton(_ action: AppNotice.Action, primary: Bool) -> some View {
        let button = Button {
            perform(action)
        } label: {
            Text(Self.title(action))
                .font(.subheadline.weight(.semibold))
                .fixedSize(horizontal: true, vertical: false)
                .frame(maxWidth: .infinity, minHeight: 36)
        }
        if primary {
            button.buttonStyle(.brandPrimaryCompact)
        } else {
            button.buttonStyle(.brandSecondaryCompact)
        }
    }

    private static func title(_ action: AppNotice.Action) -> LocalizedStringKey {
        switch action {
        case .retry:
            return "重试"
        case .chooseNode:
            return "换个节点"
        case .refreshSubscription:
            return "重新下载订阅"
        case .importNode:
            return "导入节点"
        case .resumeNode:
            return "重试"
        }
    }
}
