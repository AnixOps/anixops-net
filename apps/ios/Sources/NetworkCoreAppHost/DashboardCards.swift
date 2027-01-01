import NetworkCoreBridge
import SwiftUI

extension DashboardCard {
    var title: String {
        switch self {
        case .speed:
            return String(localized: "实时流量")
        case .usage:
            return String(localized: "今日流量")
        case .network:
            return String(localized: "网络")
        case .groups:
            return String(localized: "策略组")
        case .topHosts:
            return String(localized: "流量去向")
        case .dns:
            return "DNS"
        case .exitIP:
            return String(localized: "出口 IP")
        case .events:
            return String(localized: "事件")
        case .latency:
            return String(localized: "链路时延")
        case .connections:
            return String(localized: "活跃连接")
        case .rules:
            return String(localized: "规则命中")
        case .recent:
            return String(localized: "最近连接")
        }
    }

    var systemImage: String {
        switch self {
        case .speed:
            return "waveform.path.ecg"
        case .usage:
            return "chart.bar"
        case .network:
            return "wifi"
        case .groups:
            return "point.3.connected.trianglepath.dotted"
        case .topHosts:
            return "list.number"
        case .dns:
            return "server.rack"
        case .exitIP:
            return "globe.asia.australia"
        case .events:
            return "clock.arrow.circlepath"
        case .latency:
            return "point.topleft.down.to.point.bottomright.curvepath"
        case .connections:
            return "arrow.left.arrow.right"
        case .rules:
            return "arrow.triangle.branch"
        case .recent:
            return "clock"
        }
    }
}

/// The id of the 上次连接 card: the demo (`-AnixOpsDemoSession last-session`) scrolls the home page to it.
let lastSessionAnchor = "home-last-session"
/// The id of the first card (吞吐): the demo scrolls to it so it sits fully below the top bar and the 上次连接 cards
/// below it are fully visible, with no card half-hidden under the bar (the geometry check measures every corner).
let lastSessionScrollAnchor = "home-last-session-scroll"
/// The name of the home page's scroll coordinate space, which the first card's position is measured in.
let homeScrollSpace = "home-scroll"
/// The name of the home page's content column, inside the scroll view: the demo measures the first card's position
/// in it, so scrolling the page (a reader's, or the parity walk's) does not move the measurement and is not undone.
let homeContentSpace = "home-content"
#if DEBUG
/// Where the first card (吞吐) is in the home scroll view, so the demo can scroll again when layout above it moves it.
struct LastSessionAnchorKey: PreferenceKey {
    static let defaultValue: CGFloat? = nil

    static func reduce(value: inout CGFloat?, nextValue: () -> CGFloat?) {
        value = nextValue() ?? value
    }
}
#endif

/// The dashboard cards in rows: wide cards alone, narrow cards in pairs of equal height.
struct DashboardGrid: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let layout: DashboardLayout
    /// Slots a row when the caller knows its width (the Mac window); otherwise by size class.
    var fixedColumns: Int?
    /// Opens the page that lists every policy group.
    let showProxies: () -> Void
    /// Opens the rules page; nil where the grid has no page to go to (the dashboard window).
    var showRules: (() -> Void)?
    /// Opens the policy groups where they are a segment of their own (iPhone, iPad); nil opens `showProxies`.
    var showGroups: (() -> Void)?
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// The request list a value was opened into (L3).
    @State private var requests: RequestQuery?

    /// Two slots a row on iPhone, four on a regular-width iPad window.
    private var columns: Int {
        fixedColumns ?? (sizeClass == .regular ? 4 : 2)
    }

    var body: some View {
        VStack(spacing: 12) {
            ForEach(layout.rows(columns: columns), id: \.self) { row in
                SpanRow(spacing: 12) {
                    ForEach(row) { card in
                        cardView(card)
                            .layoutValue(key: SlotSpan.self, value: DashboardLayout.span(of: card, columns: columns))
                    }
                }
            }
        }
        .navigationDestination(item: $requests) { query in
            ConnectionsView(tunnel: tunnel, seed: query)
        }
    }

    @ViewBuilder
    private func cardView(_ card: DashboardCard) -> some View {
        let open: (RequestQuery) -> Void = { requests = $0 }
        switch card {
        case .speed:
            #if DEBUG
            SpeedTile(tunnel: tunnel, model: model, open: open)
                .id(lastSessionScrollAnchor)
                .background(
                    GeometryReader { geometry in
                        Color.clear.preference(
                            key: LastSessionAnchorKey.self,
                            value: geometry.frame(in: .named(homeContentSpace)).minY
                        )
                    }
                )
            #else
            SpeedTile(tunnel: tunnel, model: model, open: open)
            #endif
        case .latency:
            LatencyTile(tunnel: tunnel, model: model, showProxies: showProxies)
        case .connections:
            ConnectionsTile(tunnel: tunnel, model: model, open: open)
        case .rules:
            RulesTile(tunnel: tunnel, model: model, open: open, showRules: showRules)
        case .usage:
            UsageTile(tunnel: tunnel, model: model)
        case .network:
            NetworkTile(model: model)
        case .groups:
            GroupsTile(tunnel: tunnel, model: model, showProxies: showGroups ?? showProxies)
        case .topHosts:
            TopHostsTile(tunnel: tunnel, model: model, open: open)
        case .dns:
            DnsTile(tunnel: tunnel)
        case .exitIP:
            ExitAddressTile(tunnel: tunnel, model: model)
        case .events:
            EventsTile(model: model)
        case .recent:
            RecentTile(tunnel: tunnel, model: model, open: open)
        }
    }
}

/// How many slots a card takes in its `SpanRow`.
private struct SlotSpan: LayoutValueKey {
    static let defaultValue = 1
}

/// One dashboard row: the cards share the width in proportion to their slots and all take the height of the
/// tallest, so a row of tiles lines up on both edges.
private struct SpanRow: Layout {
    var spacing: CGFloat

    private func widths(_ subviews: Subviews, total: CGFloat) -> [CGFloat] {
        let spans = subviews.map { CGFloat(max(1, $0[SlotSpan.self])) }
        let slots = spans.reduce(0, +)
        let free = max(0, total - spacing * CGFloat(max(0, subviews.count - 1)))
        return spans.map { slots > 0 ? free * $0 / slots : 0 }
    }

    private func height(_ subviews: Subviews, widths: [CGFloat]) -> CGFloat {
        zip(subviews, widths).map { subview, width in
            subview.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        }.max() ?? 0
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let total = proposal.width ?? 320
        return CGSize(width: total, height: height(subviews, widths: widths(subviews, total: total)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let widths = widths(subviews, total: bounds.width)
        var x = bounds.minX
        for (subview, width) in zip(subviews, widths) {
            subview.place(
                at: CGPoint(x: x, y: bounds.minY),
                anchor: .topLeading,
                proposal: ProposedViewSize(width: width, height: bounds.height)
            )
            x += width + spacing
        }
    }
}

/// One dashboard card: a small title row and its content on the surface color.
private struct Tile<Content: View, Trailing: View>: View {
    @Environment(\.brand) private var brand
    let card: DashboardCard
    @ViewBuilder var trailing: Trailing
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(card.title)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.text2)
                    .uiGeometry(role: .text, name: "tile-title", style: .footnote)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 4)
                trailing
            }
            content
        }
        .padding(14)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
        .uiGeometry(role: .section, name: "tile")
    }
}

extension Tile where Trailing == EmptyView {
    init(card: DashboardCard, @ViewBuilder content: () -> Content) {
        self.init(card: card, trailing: { EmptyView() }, content: content)
    }
}

/// The chevron that marks a card as a link to another screen.
private struct Disclosure: View {
    @Environment(\.brand) private var brand

    var body: some View {
        Image(systemName: "chevron.right")
            .font(.caption.weight(.semibold))
            .foregroundStyle(brand.text2)
            .accessibilityHidden(true)
    }
}

/// A short gray line for a card with nothing to show yet.
private struct TilePlaceholder: View {
    @Environment(\.brand) private var brand
    let text: LocalizedStringKey

    var body: some View {
        Text(text)
            .font(.subheadline)
            .foregroundStyle(brand.text2)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - Throughput

private struct SpeedTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let open: (RequestQuery) -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        Tile(card: .speed) {
            Button {
                open(RequestQuery())
            } label: {
                Text("全部请求")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.primary)
                    .frame(minHeight: 28)
            }
            .buttonStyle(.plain)
        } content: {
            if tunnel.connection == .connected {
                ThroughputPanel(
                    history: model.throughput,
                    traffic: model.traffic,
                    events: model.events.events,
                    compact: true
                )
                if let peak = model.peakRate {
                    HStack(spacing: 8) {
                        Text("峰值速率")
                            .foregroundStyle(brand.text2)
                        Spacer(minLength: 4)
                        Label {
                            Text(verbatim: TrafficFormat.rate(peak.upload))
                        } icon: {
                            Image(systemName: "arrow.up")
                        }
                        Label {
                            Text(verbatim: TrafficFormat.rate(peak.download))
                        } icon: {
                            Image(systemName: "arrow.down")
                        }
                    }
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text)
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("overview.traffic_peak")
                }
            } else {
                TilePlaceholder(text: "连接后显示实时速度")
            }
        }
    }
}

// MARK: - Latency path

private struct LatencyTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let showProxies: () -> Void
    @State private var showsDNS = false

    var body: some View {
        Tile(card: .latency) {
            if tunnel.connection == .connected {
                let current = LatencyPath.currentNode(nodeName: tunnel.nodeName, groups: model.groups)
                LatencyPathView(
                    path: LatencyPath(node: current.milliseconds, probe: model.pathProbe),
                    openNode: showProxies,
                    openDNS: { showsDNS = true }
                )
                SiteDelayList(tunnel: tunnel, model: model)
            } else {
                TilePlaceholder(text: "连接后显示链路时延")
            }
        }
        .sheet(isPresented: $showsDNS) {
            NavigationStack {
                DnsSettingsView(tunnel: tunnel)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                showsDNS = false
                            }
                        }
                    }
            }
        }
    }
}

/// 站点延迟 (清单 H8) and the direct delay beside it (H9): the fixed sites timed through the node in use, with the
/// button that times them again.
private struct SiteDelayList: View {
    var tunnel: TunnelController
    var model: DashboardModel
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("站点延迟")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.text2)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 4)
                Button("重新测试") {
                    Task {
                        await model.testSiteDelays(tunnel)
                        await model.probeDirect(tunnelConnected: tunnel.connection == .connected)
                    }
                }
                .font(.footnote.weight(.semibold))
                .frame(minHeight: 28)
                .disabled(model.testingSites || tunnel.subscriptions.active == nil)
                .accessibilityIdentifier("overview.delay_retest")
            }
            VStack(spacing: 0) {
                ForEach(DashboardModel.delaySites) { site in
                    row(site.id, result: model.siteDelays[site.id], testing: model.testingSites)
                }
            }
            // One container element: without it the identifier lands on every row.
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("overview.delay")
            if tunnel.connection == .connected {
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text("直连延迟")
                        Spacer(minLength: 4)
                        Text("不可用")
                    }
                    Text("连接期间 App 自身的流量也经过隧道，无法测得直连延迟；断开后再测量。")
                        .font(.caption2)
                }
                .font(.caption)
                .foregroundStyle(brand.text2)
                .frame(minHeight: 24)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("overview.direct_probe")
            } else if let direct = DelayText.text(model.directDelay) {
                HStack {
                    Text("直连延迟")
                    Spacer(minLength: 4)
                    Text(verbatim: direct)
                        .monospacedDigit()
                }
                .font(.caption)
                .foregroundStyle(brand.text2)
                .frame(minHeight: 24)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("overview.direct_probe")
            }
        }
    }

    private func row(_ name: String, result: NodeLatency?, testing: Bool) -> some View {
        HStack {
            Text(verbatim: name)
                .font(.caption)
                .foregroundStyle(brand.text)
            Spacer(minLength: 4)
            if testing, result == nil {
                Text("测试中…")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            } else {
                Text(verbatim: DelayText.text(result) ?? "—")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
        }
        .frame(minHeight: 24)
        .accessibilityElement(children: .combine)
    }
}

/// A delay result as a short text; nil before a result.
enum DelayText {
    static func text(_ result: NodeLatency?) -> String? {
        switch result {
        case .none, .measuring:
            return nil
        case let .millis(value):
            return "\(value) ms"
        case .timeout:
            return String(localized: "超时")
        case .failed:
            return String(localized: "失败")
        case .unsupported:
            return String(localized: "不支持")
        }
    }
}

// MARK: - Active connections

private struct ConnectionsTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let open: (RequestQuery) -> Void

    var body: some View {
        Tile(card: .connections) {
            if tunnel.connection == .connected {
                ConnectionsSummary(breakdown: model.routes, open: open)
            } else {
                TilePlaceholder(text: "连接后显示活跃连接")
            }
        }
    }
}

/// 最近连接 (清单 H10): the newest connections with where each went.
private struct RecentTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let open: (RequestQuery) -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        Tile(card: .recent) {
            if tunnel.connection != .connected {
                TilePlaceholder(text: "连接后显示最近连接")
            } else if model.recent.isEmpty {
                TilePlaceholder(text: "暂无连接")
            } else {
                VStack(spacing: 0) {
                    ForEach(model.recent.prefix(5)) { connection in
                        Button {
                            var query = RequestQuery()
                            query.add(RequestToken(.site, connection.hostName))
                            open(query)
                        } label: {
                            HStack {
                                Text(verbatim: connection.hostName)
                                    .font(.callout)
                                    .foregroundStyle(brand.text)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                Spacer(minLength: 4)
                                Text(verbatim: LiveText.route(connection.route))
                                    .font(.callout)
                                    .foregroundStyle(brand.text2)
                            }
                            .frame(minHeight: 28)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityElement(children: .combine)
                    }
                }
                // One container element: without it the identifier lands on every row.
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("overview.recent")
            }
        }
    }
}

// MARK: - Rule hits

private struct RulesTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let open: (RequestQuery) -> Void
    var showRules: (() -> Void)?
    @Environment(\.brand) private var brand

    var body: some View {
        Tile(card: .rules) {
            if let showRules {
                Button {
                    showRules()
                } label: {
                    Text("规则")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(brand.primary)
                        .frame(minHeight: 28)
                }
                .buttonStyle(.plain)
            }
        } content: {
            if tunnel.connection == .connected {
                RuleHitsView(summary: model.ruleHits, open: open)
            } else {
                TilePlaceholder(text: "连接后显示规则命中")
            }
        }
    }
}

// MARK: - Today's traffic

private struct UsageTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    @State private var period = TrafficRibbon.Period.today
    @Environment(\.brand) private var brand

    var body: some View {
        Tile(card: .usage) {
            NavigationLink {
                TrafficStatsView(tunnel: tunnel)
            } label: {
                HStack(spacing: 4) {
                    Text("流量统计")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(brand.primary)
                    Disclosure()
                }
                .frame(minHeight: 28)
            }
            .buttonStyle(.plain)
        } content: {
            if tunnel.connection != .connected, let last = model.lastSession {
                lastSession(last)
            }
            if model.stats == nil {
                if tunnel.connection == .connected || model.lastSession == nil {
                    TilePlaceholder(text: "连接后开始统计")
                }
            } else {
                Picker("时间范围", selection: $period) {
                    Text("今天").tag(TrafficRibbon.Period.today)
                    Text("7 天").tag(TrafficRibbon.Period.week)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                TrafficRibbonView(ribbon: TrafficRibbon.make(model.stats, period: period, now: LiveClock.now))
            }
        }
    }

    /// The connection that just ended, while the tunnel is off: its total, the split and how long it lasted.
    private func lastSession(_ last: LastSessionSummary) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("上次连接")
                .font(.caption)
                .foregroundStyle(brand.text2)
            Text(TrafficFormat.bytes(last.total))
                .font(.title3.weight(.semibold).monospacedDigit())
                .foregroundStyle(brand.text)
            Text("↑\(TrafficFormat.bytes(last.upload)) ↓\(TrafficFormat.bytes(last.download))")
                .font(.caption.monospacedDigit())
                .foregroundStyle(brand.text2)
            if let start = last.startedAt {
                Text("时长 \(ConnectElapsed.text(from: start, to: last.endedAt))")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("activity.card.lastSession")
        .id(lastSessionAnchor)
    }
}

// MARK: - Network

private struct NetworkTile: View {
    var model: DashboardModel
    @Environment(\.brand) private var brand

    private var symbol: String {
        switch model.network.interface {
        case .wifi:
            return "wifi"
        case .cellular:
            return "antenna.radiowaves.left.and.right"
        case .wired:
            return "cable.connector"
        case .other:
            return "network"
        case .none:
            return "wifi.slash"
        }
    }

    var body: some View {
        Tile(card: .network) {
            Label {
                Text(DashboardModel.name(of: model.network.interface))
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(brand.text)
            } icon: {
                Image(systemName: symbol)
                    .foregroundStyle(model.network.interface == .none ? brand.warning : brand.primary)
            }
            if model.network.isConstrained {
                Text("低数据模式")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            } else if model.network.isExpensive {
                Text("按流量计费的网络")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            }
            Text("本次切换 \(model.network.switches) 次")
                .font(.caption)
                .foregroundStyle(brand.text2)
        }
    }
}

// MARK: - Groups

private struct GroupsTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    let showProxies: () -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        Tile(card: .groups) {
            Button {
                showProxies()
            } label: {
                Text("全部")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.primary)
                    .frame(minHeight: 28)
            }
            .buttonStyle(.plain)
        } content: {
            if tunnel.connection != .connected {
                TilePlaceholder(text: "连接后显示各策略组当前选择")
            } else if model.groups.isEmpty {
                TilePlaceholder(text: "当前节点没有策略组")
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(model.groups.prefix(4).enumerated()), id: \.element.id) { index, group in
                        row(group)
                            .overlay(alignment: .top) {
                                if index > 0 {
                                    Rectangle().fill(brand.border).frame(height: 1)
                                }
                            }
                    }
                }
            }
        }
    }

    private func row(_ group: RuntimeControl.Groups.Group) -> some View {
        let latency = group.members.first { $0.name == group.now }?.latencyMs
        return HStack(spacing: 10) {
            Text(group.id)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(brand.text)
                .lineLimit(1)
            Spacer(minLength: 8)
            Text(group.now ?? "–")
                .font(.subheadline)
                .foregroundStyle(brand.text2)
                .lineLimit(1)
            Text(latency.map { "\($0) ms" } ?? "–")
                .font(.footnote.weight(.semibold).monospacedDigit())
                .foregroundStyle(LatencyColor.color(latency, brand))
                .frame(minWidth: 52, alignment: .trailing)
        }
        .frame(minHeight: 40)
        .accessibilityElement(children: .combine)
    }
}

/// Green under 120 ms, amber under 250 ms, orange above; gray when unknown.
enum LatencyColor {
    static func color(_ milliseconds: UInt32?, _ brand: BrandPalette) -> Color {
        guard let milliseconds else {
            return brand.text2
        }
        if milliseconds < 120 {
            return brand.primary
        }
        return milliseconds < 250 ? brand.amberText : brand.warning
    }
}

// MARK: - Traffic destinations

/// Where today's traffic went, by site or by policy, from the tunnel's hourly statistics.
private struct TopHostsTile: View {
    enum Grouping: Hashable {
        case sites
        case policies
        /// Only where the engine reports the process of a connection (L10).
        case apps
    }

    var tunnel: TunnelController
    var model: DashboardModel
    let open: (RequestQuery) -> Void
    @State private var grouping = Grouping.sites
    @Environment(\.brand) private var brand

    private var rows: [TrafficStats.Share] {
        if grouping == .apps {
            return model.topApps.map { TrafficStats.Share(name: $0.app.name, bytes: $0.bytes) }
        }
        guard let stats = model.stats else {
            return []
        }
        let hours = stats.hours(since: Calendar.current.startOfDay(for: LiveClock.now))
        switch grouping {
        case .sites:
            return TrafficStats.hosts(hours, limit: 5)
        case .policies:
            return TrafficStats.policies(hours, limit: 5)
        case .apps:
            return []
        }
    }

    var body: some View {
        Tile(card: .topHosts) {
            Button {
                open(RequestQuery())
            } label: {
                Text("全部请求")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.primary)
                    .frame(minHeight: 28)
            }
            .buttonStyle(.plain)
        } content: {
            if tunnel.connection != .connected, let last = model.lastSession, !last.topHosts.isEmpty {
                lastSessionHosts(last.topHosts)
            } else if model.stats == nil {
                TilePlaceholder(text: "连接后按站点统计流量")
            } else {
                Picker("分组", selection: $grouping) {
                    if !model.topApps.isEmpty {
                        Text("按应用").tag(Grouping.apps)
                    }
                    Text("按站点").tag(Grouping.sites)
                    Text("按策略").tag(Grouping.policies)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                if rows.isEmpty {
                    TilePlaceholder(text: "暂无流量")
                } else {
                    bars(rows)
                    if grouping == .apps {
                        Text("按当前和最近的连接统计")
                            .font(.footnote)
                            .foregroundStyle(brand.text2)
                    }
                }
            }
        }
    }

    /// The busiest hosts of the connection that just ended, shown while the tunnel is off. A row opens the request page
    /// filtered to its site only while the list kept from before the tunnel stopped is still there (live-data L3: a
    /// value links only where there is something to open); after the app restarts the summary is all that is left.
    private func lastSessionHosts(_ hosts: [HostTraffic]) -> some View {
        let peak = Double(max(1, hosts.first?.bytes ?? 1))
        let opens = tunnel.lastConnections != nil
        return VStack(alignment: .leading, spacing: 10) {
            Text("上次连接")
                .font(.caption)
                .foregroundStyle(brand.text2)
            ForEach(hosts) { host in
                if opens {
                    Button {
                        var query = RequestQuery()
                        query.add(RequestToken(.site, host.host))
                        open(query)
                    } label: {
                        lastSessionHostRow(host, peak: peak)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .combine)
                } else {
                    // Nothing to open: plain row, same layout, no disabled styling or button trait.
                    lastSessionHostRow(host, peak: peak)
                        .accessibilityElement(children: .combine)
                }
            }
        }
        // One container element: without it the identifier lands on every row.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("activity.card.lastSessionHosts")
    }

    private func lastSessionHostRow(_ host: HostTraffic, peak: Double) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Text(verbatim: host.host)
                    .font(.subheadline)
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                Text(TrafficFormat.bytes(host.bytes))
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule().fill(brand.raised)
                    Capsule()
                        .fill(brand.text3)
                        .frame(width: max(4, proxy.size.width * Double(host.bytes) / peak))
                }
            }
            .frame(height: 6)
            .accessibilityHidden(true)
        }
    }

    private func bars(_ rows: [TrafficStats.Share]) -> some View {
        let peak = Double(max(1, rows.first?.bytes ?? 1))
        return VStack(spacing: 10) {
            ForEach(rows) { row in
                Button {
                    open(query(for: row))
                } label: {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 8) {
                            Text(verbatim: name(of: row))
                                .font(.subheadline)
                                .foregroundStyle(brand.text)
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Spacer(minLength: 8)
                            Text(TrafficFormat.bytes(row.bytes))
                                .font(.footnote.monospacedDigit())
                                .foregroundStyle(brand.text2)
                        }
                        GeometryReader { proxy in
                            ZStack(alignment: .leading) {
                                Capsule().fill(brand.raised)
                                Capsule()
                                    .fill(fill(for: row))
                                    .frame(width: max(4, proxy.size.width * Double(row.bytes) / peak))
                            }
                        }
                        .frame(height: 6)
                        .accessibilityHidden(true)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(isPlaceholder(row))
                .accessibilityElement(children: .combine)
            }
        }
        // One container element: without it the identifier lands on every row.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("overview.top_traffic")
    }

    private func isPlaceholder(_ row: TrafficStats.Share) -> Bool {
        row.name == TrafficStats.otherHosts || row.name == TrafficStats.noHostName
    }

    private func name(of row: TrafficStats.Share) -> String {
        switch row.name {
        case TrafficStats.otherHosts:
            return String(localized: "其他主机")
        case TrafficStats.noHostName:
            return String(localized: "无主机名")
        default:
            return LiveText.policy(row.name)
        }
    }

    /// A policy bar takes its route's colour; a site bar is neutral, since a site may use several routes.
    private func fill(for row: TrafficStats.Share) -> Color {
        guard grouping == .policies else {
            return brand.text3
        }
        return brand.liveColor(RuleHitSummary.route(ofTarget: row.name))
    }

    private func query(for row: TrafficStats.Share) -> RequestQuery {
        var query = RequestQuery()
        switch grouping {
        case .sites:
            query.add(RequestToken(.site, row.name))
        case .policies:
            query.add(RequestToken(.policy, row.name))
        case .apps:
            query.add(RequestToken(.app, row.name))
        }
        return query
    }
}

// MARK: - DNS

private struct DnsTile: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand

    var body: some View {
        let dns = tunnel.dns
        let server = dns.servers.first { $0.name == dns.effectiveDefault }
        Tile(card: .dns) {
            if let server {
                Text(server.name)
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                Text(server.kind)
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            } else {
                Text("系统 DNS")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(brand.text)
            }
            if !dns.rules.isEmpty {
                Text("\(dns.rules.count) 条分流规则")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            }
        }
    }
}

// MARK: - Exit address

private struct ExitAddressTile: View {
    var tunnel: TunnelController
    var model: DashboardModel
    @Environment(\.brand) private var brand

    var body: some View {
        Button {
            Task {
                await model.lookUpExitAddress()
            }
        } label: {
            Tile(card: .exitIP) {
                switch model.exitLookup {
                case .idle:
                    Text("轻点查询")
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(brand.primary)
                case .loading:
                    Text("查询中…")
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(brand.text2)
                case let .done(address):
                    Text(address.ip)
                        .font(.subheadline.weight(.semibold).monospacedDigit())
                        .foregroundStyle(brand.text)
                        .lineLimit(2)
                        .minimumScaleFactor(0.7)
                        .textSelection(.enabled)
                    if let region = address.region {
                        Text(Locale.current.localizedString(forRegionCode: region) ?? region)
                            .font(.caption)
                            .foregroundStyle(brand.text2)
                    }
                case .failed:
                    Text("查询失败，轻点重试")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(brand.warning)
                }
                Text("点按时查询，按当前模式和规则发出")
                    .font(.caption2)
                    .foregroundStyle(brand.text2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .buttonStyle(.plain)
        .disabled(model.exitLookup == .loading)
        .accessibilityIdentifier("overview.egress_ip")
    }
}

// MARK: - Events

private struct EventsTile: View {
    var model: DashboardModel
    @Environment(\.brand) private var brand

    var body: some View {
        Tile(card: .events) {
            NavigationLink {
                AllEventsView(model: model)
            } label: {
                HStack(spacing: 4) {
                    Text("全部事件")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(brand.primary)
                    Disclosure()
                }
                .frame(minHeight: 28)
            }
            .buttonStyle(.plain)
        } content: {
            EventsLine(events: model.events.events)
        }
    }
}

/// `hh:mm:ss` since the tunnel connected.
enum ConnectElapsed {
    /// How long the demo has been connected (`TunnelController.loadDemo`); read here without the main actor.
    static let demoSeconds = 4521

    static func text(from start: Date, to now: Date) -> String {
        var seconds = max(0, Int(now.timeIntervalSince(start)))
        #if DEBUG
        // The demo's clock stands still, so screenshots taken a second apart are the same picture.
        if UserDefaults.standard.bool(forKey: "AnixOpsDemo") {
            seconds = demoSeconds
        }
        #endif
        return String(format: "%02d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
    }
}

// MARK: - Edit sheet

#if os(iOS)
/// Shows, hides and reorders the dashboard cards.
struct DashboardEditSheet: View {
    @Binding var layoutStorage: String
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand

    private var layout: DashboardLayout {
        DashboardLayout(storage: layoutStorage)
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(layout.order) { card in
                        Toggle(isOn: shown(card)) {
                            Label(card.title, systemImage: card.systemImage)
                        }
                        .listRowBackground(brand.surface)
                    }
                    .onMove { offsets, destination in
                        var next = layout
                        next.move(fromOffsets: offsets, toOffset: destination)
                        layoutStorage = next.storage
                    }
                } footer: {
                    Text("拖动右侧把手调整顺序，关闭的卡片不在概览页显示。")
                        .brandChromeText()
                }
                Section {
                    Button("恢复默认") {
                        layoutStorage = ""
                    }
                    .listRowBackground(brand.surface)
                }
            }
            .environment(\.editMode, .constant(.active))
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("编辑概览")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") {
                        dismiss()
                    }
                }
            }
        }
    }

    private func shown(_ card: DashboardCard) -> Binding<Bool> {
        Binding {
            layout.isShown(card)
        } set: { shown in
            var next = layout
            next.setShown(card, shown)
            layoutStorage = next.storage
        }
    }
}
#endif
