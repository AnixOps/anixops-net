import NetworkCoreBridge
import NetworkExtension
import SwiftUI

/// Home: the connect card answers "am I connected, through which node, in which mode"; below it a dashboard of
/// cards the user can reorder and hide. Once the connect card scrolls away a compact switch takes its place in
/// the top bar.
struct HomeView: View {
    var tunnel: TunnelController
    @Binding var tab: AppTab
    @Binding var importing: Bool
    @Environment(\.brand) private var brand
    @State private var dashboard = DashboardModel()
    @State private var mesh = MeshModel()
    @AppStorage(DashboardLayout.storageKey) private var layoutStorage = ""
    @State private var heroVisible = true
    @State private var editing = false
    @State private var picking = false
    /// The mesh page, pushed at launch for CI screenshots (`-AnixOpsMesh`, debug builds only).
    @State private var showsMesh = MeshPage.Segment.launch != nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The top bar's round buttons grow with Dynamic Type.
    @ScaledMetric(relativeTo: .body) private var headerButton: CGFloat = 40

    private static let scrollSpace = homeScrollSpace
    private static let headerHeight: CGFloat = 52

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
                        ConnectCard(tunnel: tunnel, phase: phase, importing: $importing, picking: $picking)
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
                        // 组网: only when the engine has the mesh module (docs/mesh-ui.md, 入口与导航).
                        if mesh.available {
                            MeshEntryCard(tunnel: tunnel, model: mesh)
                        }
                        // Network, profile, mode, node and exit as plain values (live-data L6).
                        ActivityContextLine(tunnel: tunnel, model: dashboard, showsTakeover: true)
                            .padding(.horizontal, 4)
                            .padding(.vertical, 4)
                        // 订阅概况 (清单 H7): what is left of the traffic, when it expires, and the update.
                        if tunnel.appMode != .debug, let group = tunnel.subscriptions.active {
                            SubscriptionCard(tunnel: tunnel, group: group)
                        }
                        DashboardGrid(
                            tunnel: tunnel,
                            model: dashboard,
                            layout: DashboardLayout(storage: layoutStorage),
                            showProxies: { tab = nodesTab },
                            showRules: { tab = .rules }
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
                let visible = bottom > Self.headerHeight + 12
                if visible != heroVisible {
                    withAnimation(reduceMotion ? nil : .easeInOut(duration: BrandMotion.standard)) {
                        heroVisible = visible
                    }
                }
            }
            .safeAreaInset(edge: .top, spacing: 0) {
                header
            }
            .background(brand.bg.ignoresSafeArea())
            .toolbar(.hidden, for: .navigationBar)
            .brandBars(brand)
            .navigationDestination(isPresented: $showsMesh) {
                MeshPage(tunnel: tunnel, model: mesh)
            }
            .sheet(isPresented: $editing) {
                DashboardEditSheet(layoutStorage: $layoutStorage)
                    .brandSheet()
            }
            .sheet(isPresented: $picking) {
                NodePickerSheet(tunnel: tunnel) {
                    tab = nodesTab
                }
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
            .task(id: tunnel.vpnConnection) {
                await mesh.poll(tunnel)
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

    private var header: some View {
        HStack(spacing: 8) {
            Wordmark()
            Spacer(minLength: 8)
            if !heroVisible, phase != .unconfigured {
                CompactConnectButton(tunnel: tunnel, phase: phase)
                    .transition(.opacity.combined(with: .scale(scale: 0.9)))
            }
            Button {
                editing = true
            } label: {
                Image(systemName: "square.grid.2x2")
                    .font(.body.weight(.semibold))
                    .foregroundStyle(brand.primary)
                    .frame(width: headerButton, height: headerButton)
                    .brandGlass(Circle(), fallback: brand.raised)
            }
            .accessibilityLabel("编辑活动")
            // Importing nodes is a proxy-mode action; debug mode imports them under Settings › Exit.
            if tunnel.appMode != .debug {
                importButton
            }
        }
        .frame(minHeight: Self.headerHeight)
        .padding(.horizontal, 16)
        .background(brand.bg)
        .overlay(alignment: .bottom) {
            Rectangle()
                .fill(brand.border)
                .frame(height: 1)
                .opacity(heroVisible ? 0 : 1)
        }
    }

    private var importButton: some View {
        Button {
            importing = true
        } label: {
            Image(systemName: "plus")
                .font(.body.weight(.semibold))
                .foregroundStyle(brand.primary)
                .frame(width: headerButton, height: headerButton)
                .brandGlass(Circle(), fallback: brand.raised)
        }
        .accessibilityLabel("导入节点")
    }
}

/// The active subscription on the home page: its name and update button over the usage, expiry and last update
/// that the subscription's rows on the proxies page show too.
private struct SubscriptionCard: View {
    var tunnel: TunnelController
    let group: SubscriptionGroup
    @Environment(\.brand) private var brand

    private var updating: Bool {
        tunnel.updatingGroups.contains(group.id)
    }

    var body: some View {
        BrandCard {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Text("订阅")
                        .font(.callout)
                        .foregroundStyle(brand.text2)
                    Text(verbatim: group.name)
                        .font(.headline)
                        .foregroundStyle(brand.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: 8)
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
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("overview.subscription")
    }
}

/// Where the connect card's bottom edge is in the scroll view, to know when it has scrolled away.
private struct HeroBottomKey: PreferenceKey {
    static let defaultValue: CGFloat = .greatestFiniteMagnitude

    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = nextValue()
    }
}

/// The hero card: the route-line connect button, status, elapsed time, current node and the mode switch.
private struct ConnectCard: View {
    var tunnel: TunnelController
    let phase: ConnectPhase
    @Binding var importing: Bool
    /// Opens the node picker.
    @Binding var picking: Bool
    @Environment(\.brand) private var brand
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    /// Side by side normally; at the accessibility text sizes the status goes under the button so the node name
    /// and elapsed time keep a full line.
    private var heroLayout: AnyLayout {
        typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
            : AnyLayout(HStackLayout(spacing: 16))
    }

    /// The rule mode needs a node list (subscription rules or the local rules); a single pasted node offers global
    /// and direct only.
    private var modes: [ProxyMode] {
        tunnel.library == nil ? [.global, .direct] : ProxyMode.allCases
    }

    /// The round connect switch. A property of its own keeps `body` small enough for the type checker.
    private var connectButton: some View {
        let ring: Color = phase == .on ? Brand.sky : Brand.lineRuleStrong
        let button = Button(action: tap) {
            RouteLineMark(phase: phase, size: 60)
                .frame(width: 92, height: 92)
                .background(Brand.lineFill, in: Circle())
                .overlay(Circle().strokeBorder(ring, lineWidth: 1.5))
                .contentShape(Circle())
        }
        return button
            .buttonStyle(PressableStyle())
            .disabled(phase == .disconnecting)
            .accessibilityLabel(phase.accessibilityLabel)
            .accessibilityIdentifier("connect-switch")
            // The activation point (where VoiceOver's double tap and the UI tests press) is the middle of the
            // circle; the interface offered a point at the frame's corner, outside the circle's hit shape.
            .accessibilityActivationPoint(UnitPoint.center)
            .sensoryFeedback(.success, trigger: phase) { _, new in new == .on }
            .sensoryFeedback(.impact(weight: .light), trigger: phase) { _, new in new == .connecting }
    }

    var body: some View {
        VStack(spacing: 14) {
            heroLayout {
                connectButton

                VStack(alignment: .leading, spacing: 3) {
                    Text(phase.title)
                        .font(BrandFont.title)
                        .contentTransition(.opacity)
                        .accessibilityIdentifier("overview.state")
                    subtitle
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(Brand.lineMuted)
                    if tunnel.runsDirectProfile {
                        // Debug mode without a node: nothing to pick here, the exit is in Settings.
                        Text("出口 · 直连")
                            .font(.footnote)
                            .foregroundStyle(Brand.line)
                            .frame(minHeight: 28)
                    } else if let name = tunnel.nodeName {
                        Button {
                            picking = true
                        } label: {
                            HStack(spacing: 4) {
                                Text(ProtocolBadge.abbreviation(for: tunnel.outboundKind))
                                    .font(.caption2.weight(.bold))
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 2)
                                    .background(Brand.lineFill2, in: RoundedRectangle(cornerRadius: BrandRadius.badge, style: .continuous))
                                Text(name)
                                    .lineLimit(1)
                                Image(systemName: "chevron.right")
                                    .font(.caption2.weight(.semibold))
                                    .accessibilityHidden(true)
                            }
                            .font(.footnote)
                            .foregroundStyle(Brand.line)
                            .frame(minHeight: 28)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text("当前节点 \(name)"))
                        .accessibilityHint(Text("选择其他节点"))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .animation(reduceMotion ? nil : .easeInOut(duration: BrandMotion.standard), value: phase)
            }

            // The direct profile has no rules or node to switch between.
            if phase != .unconfigured, !tunnel.runsDirectProfile {
                modePicker
            }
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

    private var modePicker: some View {
        HStack(spacing: 4) {
            ForEach(modes) { mode in
                let selected = tunnel.mode == mode
                Button {
                    Task {
                        await tunnel.setMode(mode)
                    }
                } label: {
                    Text(ProxyModeText.title(mode))
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        .frame(maxWidth: .infinity, minHeight: 34)
                        .foregroundStyle(selected ? Brand.slate : Brand.lineMuted)
                        .background(selected ? Brand.line : Color.clear, in: Capsule())
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(4)
        .background(Brand.lineFill, in: Capsule())
        .accessibilityElement(children: .contain)
        .accessibilityLabel("分流模式")
        .accessibilityIdentifier("overview.routing_mode")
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

    private func tap() {
        if phase == .unconfigured {
            importing = true
        } else {
            tunnel.toggle()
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
