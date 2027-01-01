import NetworkCoreBridge
import SwiftUI

/// 活动: is the network healthy and where does the traffic go (AnixOps Design `guidelines/live-data.md` L6-L14). A
/// comfortable page of cards under a context line. The cards stay where they are: the page never reorders them.
struct MacActivityDashboardPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @Environment(\.brand) private var brand
    @State private var period = TrafficRibbon.Period.today
    @State private var showsEvents = false
    @State private var showsLog = false
    @State private var showsDNS = false
    @State private var showsStats = false

    private var model: DashboardModel { state.dashboard }
    private var connected: Bool { tunnel.connection == .connected }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                // The context values sit in the first card like every other group of the page.
                ActivityContextLine(tunnel: tunnel, model: model)
                    .padding(16)
                    .macCardBackground()
                MacLiveCard(title: "实时流量") {
                    quietButton("全部请求") {
                        open(RequestQuery())
                    }
                } content: {
                    if connected {
                        ThroughputPanel(
                            history: model.throughput,
                            traffic: model.traffic,
                            events: model.events.events,
                            tagsChart: true
                        )
                    } else {
                        placeholder("连接后显示实时速度")
                    }
                }
                HStack(alignment: .top, spacing: 16) { // equal heights: cards fill the row
                    MacLiveCard(title: "链路时延") {
                        if connected {
                            let current = LatencyPath.currentNode(nodeName: tunnel.nodeName, groups: model.groups)
                            LatencyPathView(
                                path: LatencyPath(node: current.milliseconds, probe: model.pathProbe),
                                openNode: { state.section = .proxies },
                                openDNS: { showsDNS = true }
                            )
                        } else {
                            placeholder("连接后显示链路时延")
                        }
                    }
                    MacLiveCard(title: "活跃连接") {
                        quietButton("全部请求") {
                            open(RequestQuery())
                        }
                    } content: {
                        if connected {
                            ConnectionsSummary(breakdown: model.routes, open: open)
                        } else {
                            placeholder("连接后显示活跃连接")
                        }
                    }
                }
                HStack(alignment: .top, spacing: 16) { // equal heights: cards fill the row
                    MacLiveCard(title: "今日流量") {
                        HStack(spacing: 12) {
                            quietButton("流量统计") {
                                showsStats = true
                            }
                            Picker("时间范围", selection: $period) {
                                Text("今天").tag(TrafficRibbon.Period.today)
                                Text("7 天").tag(TrafficRibbon.Period.week)
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                            .fixedSize()
                        }
                    } content: {
                        if model.stats == nil {
                            placeholder("连接后开始统计")
                        } else {
                            TrafficRibbonView(ribbon: TrafficRibbon.make(model.stats, period: period, now: LiveClock.now))
                        }
                    }
                    MacLiveCard(title: "规则命中") {
                        quietButton("规则") {
                            state.section = .rules
                        }
                    } content: {
                        if connected {
                            RuleHitsView(summary: model.ruleHits, open: open)
                        } else {
                            placeholder("连接后显示规则命中")
                        }
                    }
                }
                MacLiveCard(title: "流量去向") {
                    quietButton("全部请求") {
                        open(RequestQuery())
                    }
                } content: {
                    topTraffic
                }
                MacLiveCard(title: "事件") {
                    quietButton("全部事件") {
                        showsEvents = true
                    }
                } content: {
                    EventsLine(events: model.events.events)
                }
            }
            .padding(24)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .toolbar {
            ToolbarItem {
                MacDiagnosticsMenu(tunnel: tunnel, showsLog: $showsLog)
            }
        }
        .diagnosticsLogSheet(tunnel: tunnel, isPresented: $showsLog)
        .sheet(isPresented: $showsEvents) {
            NavigationStack {
                AllEventsView(model: model)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                showsEvents = false
                            }
                        }
                    }
            }
            .frame(minWidth: 460, minHeight: 360)
            .brandSheet()
        }
        .sheet(isPresented: $showsStats) {
            NavigationStack {
                TrafficStatsView(tunnel: tunnel)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                showsStats = false
                            }
                        }
                    }
            }
            .brandSheet()
            .frame(minWidth: 520, minHeight: 520)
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
            .frame(minWidth: 520, minHeight: 520)
            .brandSheet()
        }
        .onAppear {
            tunnel.refreshRuntimeStatus()
            tunnel.refreshLastDisconnectError()
            tunnel.refreshDiagnostics()
        }
        .task(id: tunnel.connection) {
            #if DEBUG
            if TunnelController.isDemo, tunnel.connection == .connected {
                model.loadDemo()
            }
            #endif
        }
        .task {
            await model.observe(tunnel)
        }
    }

    /// Where today's traffic went, by site (清单 H10): the busiest hosts from the tunnel's hourly statistics.
    private var topTrafficRows: [TrafficStats.Share] {
        guard let stats = model.stats else {
            return []
        }
        return TrafficStats.hosts(stats.hours(since: Calendar.current.startOfDay(for: LiveClock.now)), limit: 5)
    }

    private var topTraffic: some View {
        let rows = topTrafficRows
        return VStack(alignment: .leading, spacing: 8) {
            if rows.isEmpty {
                placeholder("暂无流量")
            }
            ForEach(rows) { row in
                HStack(spacing: 8) {
                    Text(verbatim: Self.name(of: row))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: 8)
                    Text(TrafficFormat.bytes(row.bytes))
                        .monospacedDigit()
                        .foregroundStyle(brand.text2)
                }
            }
        }
        // One container element: without it the identifier lands on every row.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("overview.top_traffic")
    }

    private static func name(of row: TrafficStats.Share) -> String {
        switch row.name {
        case TrafficStats.otherHosts:
            return String(localized: "其他主机")
        case TrafficStats.noHostName:
            return String(localized: "无主机名")
        default:
            return row.name
        }
    }

    /// A value was tapped: the request page opens filtered to it (L3).
    private func open(_ query: RequestQuery) {
        state.requestSeed = query
        state.section = .requests
    }

    private func placeholder(_ text: LocalizedStringKey) -> some View {
        Text(text)
            .font(.subheadline)
            .foregroundStyle(brand.text2)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func quietButton(_ title: LocalizedStringKey, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(.link)
            .font(.caption)
    }
}

/// A titled card of the activity page; its quiet action sits at the right of the title row (scope S3).
private struct MacLiveCard<Trailing: View, Content: View>: View {
    @Environment(\.brand) private var brand
    let title: LocalizedStringKey
    @ViewBuilder var trailing: Trailing
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text(title)
                    .font(.headline)
                    .foregroundStyle(brand.text)
                    .uiGeometry(role: .text, name: "title", style: .headline)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                trailing
            }
            content
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .macCardBackground()
        .uiGeometry(role: .section, name: "card")
    }
}

private extension View {
    /// The system's grouped-content background, the one the grouped forms of the other Mac pages use.
    func macCardBackground() -> some View {
        background(Color(nsColor: .quaternarySystemFill), in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(Color(nsColor: .separatorColor)))
    }
}

extension MacLiveCard where Trailing == EmptyView {
    init(title: LocalizedStringKey, @ViewBuilder content: () -> Content) {
        self.init(title: title, trailing: { EmptyView() }, content: content)
    }
}
