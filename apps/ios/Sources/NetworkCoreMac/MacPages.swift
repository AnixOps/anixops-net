import AppKit
import NetworkCoreBridge
import NetworkExtension
import ServiceManagement
import SwiftUI

/// Overview (macos-structure.md X7): one row of key-value columns for the connection, the network and the exit, then
/// the policy groups and the recent events as native tables, and the subscription's allowance in the status bar.
/// No cards, no hero: system text styles and unstyled system controls only.
struct MacHomePage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @State private var groupSelection: Set<String> = []
    @State private var eventSelection: Set<UUID> = []
    @State private var groupSort = [KeyPathComparator(\MacGroupRow.name)]
    @State private var eventSort = [KeyPathComparator(\MacEventRow.date, order: .reverse)]
    @State private var testing = false
    @AppStorage("mac.table.overviewGroups.columns") private var groupColumns: Data?
    @AppStorage("mac.table.overviewEvents.columns") private var eventColumns: Data?
    @Environment(\.brand) private var brand

    /// Shared with the dashboard window, so both show one sampler's numbers.
    private var dashboard: DashboardModel { state.dashboard }

    private var updating: Bool {
        tunnel.subscriptions.active.map { tunnel.updatingGroups.contains($0.id) } ?? false
    }

    private var canUpdate: Bool {
        tunnel.subscriptions.active?.isUpdatable == true && !updating
    }

    var body: some View {
        VStack(spacing: 0) {
            if let message = tunnel.message {
                MacNotice(text: message, tunnel: tunnel)
                    .padding(12)
            }
            if tunnel.phase == .unconfigured {
                emptyState
            } else {
                summary
                Divider()
                tables
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            statusBar
        }
        .toolbar {
            ToolbarItemGroup {
                Button {
                    testLatency()
                } label: {
                    Label("测试延迟", systemImage: "speedometer")
                }
                .disabled(testing)
                Button {
                    updateSubscription()
                } label: {
                    Label("更新订阅", systemImage: "arrow.clockwise")
                }
                .disabled(!canUpdate)
                .accessibilityIdentifier("overview.subscription_update")
                Button {
                    lookUpExitIP()
                } label: {
                    Label("查询出口 IP", systemImage: "mappin.and.ellipse")
                }
                .help("按当前模式和规则发出一次请求，查询网站看到的出口地址")
                .disabled(!canLookUp)
                Menu {
                    MacResetColumnsButton(stored: Binding(
                        get: { groupColumns ?? eventColumns },
                        set: { _ in
                            groupColumns = nil
                            eventColumns = nil
                        }
                    ))
                } label: {
                    Label("更多", systemImage: "ellipsis.circle")
                }
            }
        }
        .focusedSceneValue(
            \.macPageCommands,
            MacPageCommands(
                testLatency: testing ? nil : { testLatency() },
                updateSubscription: canUpdate ? { updateSubscription() } : nil,
                lookUpExitIP: canLookUp ? { lookUpExitIP() } : nil,
                resetColumns: {
                    groupColumns = nil
                    eventColumns = nil
                }
            )
        )
        .task(id: tunnel.connection) {
            #if DEBUG
            if TunnelController.isDemo {
                if tunnel.connection == .connected {
                    dashboard.loadDemo()
                }
                return
            }
            #endif
            // The fixed sites and the direct path are timed when the tunnel comes up (清单 H8, H9); 重新测试 repeats it.
            guard tunnel.connection == .connected else {
                // Off: the app's own traffic is direct, so the direct delay can be timed here.
                await dashboard.probeDirect(tunnelConnected: false)
                return
            }
            await dashboard.testSiteDelays(tunnel)
        }
        .task {
            await dashboard.observe(tunnel)
        }
    }

    private func testLatency() {
        testing = true
        Task {
            await tunnel.testLatency()
            testing = false
        }
    }

    private var canLookUp: Bool {
        tunnel.isConnected && dashboard.exitLookup != .loading
    }

    private func lookUpExitIP() {
        Task {
            await dashboard.lookUpExitAddress()
        }
    }

    private func updateSubscription() {
        guard let group = tunnel.subscriptions.active else {
            return
        }
        Task {
            _ = await tunnel.refreshSubscription(group.id)
        }
    }

    /// No node yet: the system's empty state with the one action that fixes it.
    private var emptyState: some View {
        ContentUnavailableView {
            Label("暂无节点", systemImage: "network")
        } description: {
            Text("导入第一个节点后即可连接")
        } actions: {
            Button("导入节点") {
                state.importing = true
            }
            .buttonStyle(.borderedProminent)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: Summary

    /// The same eleven cells in rows of four columns; when four do not fit the width (each cell needs the width of its
    /// widest control) the cells reflow into two columns, then one, never into a sideways scroll. Labels are
    /// `.secondary` footnotes over `.body` values, so the baselines of a row line up (G8).
    private var summary: some View {
        ViewThatFits(in: .horizontal) {
            summaryFlow(columns: 4)
            summaryFlow(columns: 2)
            summaryFlow(columns: 1)
        }
        // The summary's own height does not set the window's minimum: one column of eleven cells is taller than the
        // screen of a small display, which pushed the window's content past its bottom (parity gate, macOS).
        .frame(minHeight: 0)
        .padding(.horizontal, 24)
        .padding(.vertical, 12)
    }

    private func summaryFlow(columns: Int) -> some View {
        MacHomeSummaryLayout(columns: columns) {
            ForEach(0..<11, id: \.self) { cell in
                summaryCell(cell, columns: columns)
            }
        }
    }

    /// What is connected, then what the network and the exit look like; the last cells hold the peak rate, the
    /// direct delay and the takeover mode.
    private func summaryCell(_ cell: Int, columns: Int) -> AnyView {
        let index = cell % columns
        switch cell {
        case 0: return AnyView(column("状态", index: index, id: "overview.state") { statusValue })
        case 1: return AnyView(column("节点", index: index) { nodeValue })
        case 2:
            return AnyView(column("模式", index: index, combined: !modeIsPicker, id: "overview.routing_mode") { modeValue })
        case 3: return AnyView(column("吞吐", index: index, combined: false) { throughputValue })
        case 4: return AnyView(column("网络", index: index) { Text(DashboardModel.name(of: dashboard.network.interface)) })
        case 5: return AnyView(column("DNS", index: index) { dnsValue })
        case 6: return AnyView(column("出口 IP", index: index, id: "overview.egress_ip") { exitValue })
        case 7: return AnyView(column("连接", index: index) { connectionsValue })
        case 8: return AnyView(column("峰值速率", index: index, id: "overview.traffic_peak") { peakValue })
        case 9: return AnyView(column("直连延迟", index: index, id: "overview.direct_probe") { directValue })
        default: return AnyView(column("接管方式", index: index, combined: false) { TakeoverMenu(tunnel: tunnel) })
        }
    }

    private func column<Value: View>(
        _ title: LocalizedStringKey,
        index: Int,
        combined: Bool = true,
        id: String? = nil,
        @ViewBuilder value: () -> Value
    ) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.callout)
                .foregroundStyle(.secondary)
            value()
                .font(.body)
                .lineLimit(1)
        }
        .padding(.leading, index == 0 ? 0 : 16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) {
            if index > 0 {
                Rectangle()
                    .fill(.separator)
                    .frame(width: 1)
            }
        }
        // A control is not merged into its title: a merged element has no role ("Unknown role" in the audit).
        .accessibilityElement(children: combined ? .combine : .contain)
        .accessibilityID(id)
    }

    /// The mode column holds a segmented control, unless the profile runs direct.
    private var modeIsPicker: Bool { !tunnel.runsDirectProfile }

    private var statusValue: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(tunnel.phase.dotColor)
                .frame(width: 8, height: 8)
                .accessibilityHidden(true)
            Text(tunnel.phase.title)
            if tunnel.phase == .on, let since = tunnel.connectedSince {
                TimelineView(.periodic(from: since, by: 1)) { context in
                    Text(ConnectElapsed.text(from: since, to: LiveClock.at(context.date)))
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                }
            } else if tunnel.phase == .on {
                Text("安全隧道已建立")
                    .foregroundStyle(.secondary)
            } else if tunnel.phase == .off {
                // What to do next: the reason the first connect is blocked, or how to connect.
                Text(tunnel.offHint ?? String(localized: "打开开关连接，或按 ⇧⌘C"))
                    .foregroundStyle(.secondary)
            }
        }
    }

    /// A pop-up button over the active subscription's nodes; with rules, the policy groups choose and the node is
    /// shown as text.
    @ViewBuilder
    private var nodeValue: some View {
        if let group = tunnel.subscriptions.active, !group.library.routesByRules, !group.library.nodes.isEmpty {
            Picker("节点", selection: Binding(
                get: { group.library.selectedID ?? "" },
                set: { id in
                    Task {
                        await tunnel.selectNode(id, inGroup: group.id)
                    }
                }
            )) {
                ForEach(group.library.nodes, id: \.id) { node in
                    Text(verbatim: node.displayName).tag(node.id)
                }
            }
            .pickerStyle(.menu)
            .labelsHidden()
            .fixedSize()
        } else if let name = tunnel.nodeName {
            Text(verbatim: name)
        } else {
            placeholder
        }
    }

    @ViewBuilder
    private var modeValue: some View {
        if tunnel.runsDirectProfile {
            Text("直连")
        } else {
            Picker("代理模式", selection: Binding(
                get: { tunnel.mode },
                set: { mode in
                    Task {
                        await tunnel.setMode(mode)
                    }
                }
            )) {
                if tunnel.library?.routing != nil {
                    Text("规则").tag(ProxyMode.rule)
                }
                Text("全局").tag(ProxyMode.global)
                Text("直连").tag(ProxyMode.direct)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            .disabled(tunnel.phase == .unconfigured)
        }
    }

    @ViewBuilder
    private var throughputValue: some View {
        if tunnel.isConnected, let traffic = dashboard.traffic {
            HStack(spacing: 12) {
                Label {
                    Text(verbatim: TrafficFormat.rate(traffic.uploadRate))
                } icon: {
                    Image(systemName: "arrow.up")
                }
                .accessibilityIdentifier("overview.upload")
                Label {
                    Text(verbatim: TrafficFormat.rate(traffic.downloadRate))
                } icon: {
                    Image(systemName: "arrow.down")
                }
                .accessibilityIdentifier("overview.download")
            }
            .monospacedDigit()
        } else {
            placeholder
        }
    }

    @ViewBuilder
    private var dnsValue: some View {
        let dns = tunnel.dns
        if let server = dns.servers.first(where: { $0.name == dns.effectiveDefault }) {
            Text(verbatim: server.name)
        } else {
            Text("系统 DNS")
        }
    }

    @ViewBuilder
    private var exitValue: some View {
        switch dashboard.exitLookup {
        case .idle:
            placeholder
        case .loading:
            Text("查询中…")
                .foregroundStyle(.secondary)
        case let .done(address):
            HStack(spacing: 8) {
                Text(verbatim: address.ip)
                    .font(.body.monospaced())
                    .textSelection(.enabled)
                if let region = address.region {
                    Text(Locale.current.localizedString(forRegionCode: region) ?? region)
                        .foregroundStyle(.secondary)
                }
            }
        case .failed:
            Text("查询失败")
                .foregroundStyle(.secondary)
        }
    }

    /// The highest speeds since the tunnel came up (清单 H6).
    @ViewBuilder
    private var peakValue: some View {
        if tunnel.isConnected, let peak = dashboard.peakRate {
            HStack(spacing: 12) {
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
            .monospacedDigit()
        } else {
            placeholder
        }
    }

    /// The delay of a site reached around the proxy (清单 H9).
    @ViewBuilder
    private var directValue: some View {
        if tunnel.isConnected {
            // The app's own traffic goes through the tunnel while it is up, so there is nothing direct to time.
            Text("不可用")
                .foregroundStyle(.secondary)
                .help("连接期间 App 自身的流量也经过隧道，无法测得直连延迟；断开后再测量。")
        } else if let text = DelayText.text(dashboard.directDelay) {
            Text(verbatim: text)
                .monospacedDigit()
        } else {
            placeholder
        }
    }

    @ViewBuilder
    private var connectionsValue: some View {
        if tunnel.isConnected, let traffic = dashboard.traffic {
            Text(verbatim: "\(traffic.active)")
                .monospacedDigit()
        } else {
            placeholder
        }
    }

    /// An absent value (density N13).
    private var placeholder: some View {
        Text(verbatim: "—")
            .foregroundStyle(.tertiary)
    }

    // MARK: Tables

    /// The policy groups take the height of their rows (capped so the events keep a few rows), the events the rest.
    private var tables: some View {
        GeometryReader { window in
            let groups = groupRows.count
            // The pane header, the table's header row and one row per group (the system's medium row, X11).
            let wanted = Self.paneHeader + Self.rowHeight * CGFloat(max(groups, 2) + 1)
            let reserved = Self.paneHeader + Self.rowHeight * (Self.minimumEventRows + 1)
            let height = min(wanted, max(Self.paneHeader + Self.rowHeight * 3, window.size.height - reserved))
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    groupsPane
                    Divider()
                    delayPane
                        .frame(width: Self.sidePaneWidth)
                }
                .frame(height: height)
                Divider()
                HStack(spacing: 0) {
                    eventsPane
                    Divider()
                    recentPane
                        .frame(width: Self.sidePaneWidth + 80)
                }
            }
        }
    }

    /// The width of the site delay list beside the policy groups.
    private static let sidePaneWidth: CGFloat = 280
    private static let rowHeight: CGFloat = 28
    private static let paneHeader: CGFloat = 36
    private static let minimumEventRows: CGFloat = 6

    private func header(_ title: LocalizedStringKey, count: Int) -> some View {
        HStack(spacing: 4) {
            Text(title)
                .font(.headline)
            Text(verbatim: "\(count)")
                .foregroundStyle(.secondary)
                .monospacedDigit()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 24)
        .padding(.top, 8)
        .padding(.bottom, 4)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var groupRows: [MacGroupRow] {
        dashboard.groups.map { group in
            MacGroupRow(
                id: group.id,
                current: group.now ?? "",
                latency: group.members.first { $0.name == group.now }?.latencyMs
            )
        }
        .sorted(using: groupSort)
    }

    private var groupsPane: some View {
        let rows = groupRows
        return VStack(spacing: 0) {
            header("策略组", count: rows.count)
            Table(rows, selection: $groupSelection, sortOrder: $groupSort, columnCustomization: macColumnCustomization($groupColumns)) {
                TableColumn("组", value: \MacGroupRow.name) { (row: MacGroupRow) in
                    TableCellContent {
                        Text(verbatim: row.name)
                            .lineLimit(1)
                    }
                }
                .width(min: 90, ideal: 150, max: 240)
                .customizationID("name")
                .disabledCustomizationBehavior(.visibility)
                TableColumn("当前节点", value: \MacGroupRow.current) { (row: MacGroupRow) in
                    TableCellContent {
                        if row.current.isEmpty {
                            Text(verbatim: "—")
                                .foregroundStyle(.secondary)
                        } else {
                            Text(verbatim: row.current)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                }
                .width(min: 100, ideal: 160, max: 300)
                .customizationID("current")
                TableColumn("延迟 ms", value: \MacGroupRow.delay) { (row: MacGroupRow) in
                    TableCellContent {
                        Group {
                            if let latency = row.latency {
                                Text(verbatim: "\(latency)")
                            } else {
                                Text(verbatim: "—")
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                    }
                }
                // The last column takes what is left, so no empty header cell follows it.
                .width(min: 70, ideal: 84)
                .customizationID("delay")
            }
            .macFirstColumnStretches()
            .tableStyle(.inset(alternatesRowBackgrounds: false))
            .contextMenu(forSelectionType: String.self) { ids in
                if ids.isEmpty {
                    MacResetColumnsButton(stored: $groupColumns)
                } else {
                    Button("在“代理”中查看") {
                        showGroups()
                    }
                }
            } primaryAction: { _ in
                showGroups()
            }
            .overlay {
                if rows.isEmpty {
                    Text(tunnel.isConnected ? "当前节点没有策略组" : "连接后显示各策略组当前选择")
                        .foregroundStyle(.secondary)
                }
            }
            .accessibilityLabel("策略组")
        }
    }

    private var siteRows: [MacSiteRow] {
        DashboardModel.delaySites.map { MacSiteRow(id: $0.id, latency: dashboard.siteDelays[$0.id]) }
    }

    /// 站点延迟 (清单 H8): the fixed sites timed through the node in use, with the button that times them again.
    private var delayPane: some View {
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                Text("站点延迟")
                    .font(.headline)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                Button("重新测试") {
                    Task {
                        await dashboard.testSiteDelays(tunnel)
                        await dashboard.probeDirect(tunnelConnected: tunnel.isConnected)
                    }
                }
                .controlSize(.small)
                .disabled(!tunnel.isConnected || dashboard.testingSites || tunnel.subscriptions.active == nil)
                .accessibilityIdentifier("overview.delay_retest")
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 4)
            Table(siteRows) {
                TableColumn("站点") { (row: MacSiteRow) in
                    TableCellContent {
                        Text(verbatim: row.id)
                            .lineLimit(1)
                    }
                }
                .width(min: 80, ideal: 120)
                TableColumn("延迟") { (row: MacSiteRow) in
                    TableCellContent {
                        Group {
                            if dashboard.testingSites, row.latency == nil {
                                Text("测试中…")
                                    .foregroundStyle(.secondary)
                            } else if let text = DelayText.text(row.latency), tunnel.isConnected {
                                Text(verbatim: text)
                            } else {
                                Text(verbatim: "—")
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                    }
                }
                .width(min: 70, ideal: 84)
            }
            .macFirstColumnStretches()
            .tableStyle(.inset(alternatesRowBackgrounds: false))
            .overlay {
                if !tunnel.isConnected {
                    Text("连接后测试常用站点的延迟")
                        .foregroundStyle(.secondary)
                }
            }
            .accessibilityLabel("站点延迟")
            .accessibilityIdentifier("overview.delay")
        }
    }

    /// 最近连接 (清单 H10): the newest connections with where each went.
    private var recentPane: some View {
        let rows = tunnel.isConnected ? dashboard.recent : []
        return VStack(spacing: 0) {
            header("最近连接", count: rows.count)
            Table(rows) {
                TableColumn("主机") { (row: RuntimeControl.Connection) in
                    TableCellContent {
                        Text(verbatim: row.hostName)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                .width(min: 100, ideal: 180)
                TableColumn("策略") { (row: RuntimeControl.Connection) in
                    TableCellContent {
                        Text(verbatim: LiveText.route(row.route))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                .width(min: 60, ideal: 80)
            }
            .macFirstColumnStretches()
            .tableStyle(.inset(alternatesRowBackgrounds: false))
            .overlay {
                if rows.isEmpty {
                    Text(tunnel.isConnected ? "暂无连接" : "连接后显示最近连接")
                        .foregroundStyle(.secondary)
                }
            }
            .accessibilityLabel("最近连接")
            .accessibilityIdentifier("overview.recent")
        }
    }

    private func showGroups() {
        // Debug mode keeps subscriptions and nodes under Exit.
        if tunnel.appMode == .debug {
            state.section = .exit
        } else {
            state.proxiesItem = .policyGroups
            state.section = .proxies
        }
    }

    private var eventRows: [MacEventRow] {
        dashboard.events.events
            .map { MacEventRow(id: $0.id, date: $0.date, text: $0.text) }
            .sorted(using: eventSort)
    }

    private var eventsPane: some View {
        let rows = eventRows
        return VStack(spacing: 0) {
            header("最近事件", count: rows.count)
            Table(rows, selection: $eventSelection, sortOrder: $eventSort, columnCustomization: macColumnCustomization($eventColumns)) {
                TableColumn("时间", value: \MacEventRow.date) { (row: MacEventRow) in
                    TableCellContent {
                        Text(row.date, format: LiveText.clock)
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                }
                .width(min: 70, ideal: 84, max: 110)
                .customizationID("time")
                TableColumn("事件", value: \MacEventRow.text) { (row: MacEventRow) in
                    TableCellContent {
                        Text(verbatim: row.text)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                // The last column takes what is left, so no empty header cell follows it.
                .width(min: 120, ideal: 240)
                .customizationID("event")
                .disabledCustomizationBehavior(.visibility)
            }
            .macFirstColumnStretches()
            .tableStyle(.inset(alternatesRowBackgrounds: false))
            .contextMenu(forSelectionType: UUID.self) { ids in
                if ids.isEmpty {
                    MacResetColumnsButton(stored: $eventColumns)
                } else {
                    Button("拷贝") {
                        copy(ids)
                    }
                }
            }
            .overlay {
                if rows.isEmpty {
                    Text("暂无事件")
                        .foregroundStyle(.secondary)
                }
            }
            .accessibilityLabel("最近事件")
        }
    }

    private func copy(_ ids: Set<UUID>) {
        let text = eventRows
            .filter { ids.contains($0.id) }
            .map { "\($0.date.formatted(LiveText.clock)) \($0.text)" }
            .joined(separator: "\n")
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    // MARK: Status bar

    /// The subscription in use (X8): its name, the used share of its allowance, the expiry (with 已过期 in words,
    /// not by colour alone), the node count, when it was last updated and a link to update it.
    private var statusBar: some View {
        MacStatusBar {
            if let group = tunnel.subscriptions.active {
                Text(verbatim: group.name)
                    .lineLimit(1)
                    .layoutPriority(-1)
                allowance(group)
                Text(verbatim: "·")
                if let expire = group.userInfo?.expire {
                    Text("到期")
                    Text(expire, format: .dateTime.year().month().day())
                        .foregroundStyle(expire < LiveClock.now ? brand.danger : Color.secondary)
                    if expire < LiveClock.now {
                        Text("已过期")
                    }
                } else {
                    Text("长期有效")
                }
                Text(verbatim: "·")
                Text("\(group.library.nodes.count) 个节点")
                Text(verbatim: "·")
                Text("更新于 \(AgeText.coarse(since: group.library.updatedAt))前")
                    .lineLimit(1)
                    .layoutPriority(-1)
                if updating {
                    ProgressView()
                        .controlSize(.small)
                } else if group.isUpdatable {
                    // The toolbar and the palette keep the same action under the same name.
                    Button("更新订阅") {
                        updateSubscription()
                    }
                    .buttonStyle(.link)
                    // The status bar draws its text secondary; a link keeps the accent colour so it reads as one.
                    .foregroundStyle(.tint)
                    .fixedSize()
                    .layoutPriority(1)
                }
            } else {
                Text("暂无订阅。导入后节点显示在“代理”页。")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("overview.subscription")
    }

    @ViewBuilder
    private func allowance(_ group: SubscriptionGroup) -> some View {
        let info = group.userInfo
        if let used = info?.used {
            if let total = info?.total, total > 0 {
                Text(verbatim: "\(Self.bytes(used)) / \(Self.bytes(total))")
                    .monospacedDigit()
                ProgressView(value: min(1, max(0, Double(used) / Double(total))))
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .frame(width: 120)
                    .accessibilityLabel("已用流量")
            } else {
                Text("已用 \(Self.bytes(used))")
                    .monospacedDigit()
            }
        } else {
            Text("订阅没有提供流量信息")
        }
    }

    private static func bytes(_ value: Int64) -> String {
        TrafficFormat.bytes(UInt64(max(0, value)))
    }
}

/// The summary cells in `columns` equal columns. Its ideal width is what the widest cell needs at its narrowest
/// (text truncates, a fixed-size control does not) times the columns, so `ViewThatFits` takes the most columns that fit.
private struct MacHomeSummaryLayout: Layout {
    var columns: Int
    private let rowSpacing: CGFloat = 12

    private func narrowest(_ subviews: Subviews) -> CGFloat {
        subviews.map { $0.sizeThatFits(ProposedViewSize(width: 0, height: nil)).width }.max() ?? 0
    }

    private func rowHeights(_ subviews: Subviews, columnWidth: CGFloat) -> [CGFloat] {
        stride(from: 0, to: subviews.count, by: columns).map { start in
            subviews[start..<min(start + columns, subviews.count)]
                .map { $0.sizeThatFits(ProposedViewSize(width: columnWidth, height: nil)).height }
                .max() ?? 0
        }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        // Never narrower than `columns` of the narrowest cell, and never infinite: the minimum probe (a proposal of
        // zero) must answer with the width these columns need, so `ViewThatFits` moves on to fewer columns, and a
        // zero-width probe must not wrap every cell to a letter a line (that height reached the window's minimum).
        let needed = narrowest(subviews) * CGFloat(columns)
        let offered = proposal.width.map { $0.isFinite ? $0 : needed } ?? needed
        let width = max(offered, needed)
        let heights = rowHeights(subviews, columnWidth: width / CGFloat(columns))
        return CGSize(width: width, height: heights.reduce(0, +) + rowSpacing * CGFloat(max(heights.count - 1, 0)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let columnWidth = bounds.width / CGFloat(columns)
        var y = bounds.minY
        for (row, height) in rowHeights(subviews, columnWidth: columnWidth).enumerated() {
            for column in 0..<columns where row * columns + column < subviews.count {
                subviews[row * columns + column].place(
                    at: CGPoint(x: bounds.minX + columnWidth * CGFloat(column), y: y),
                    anchor: .topLeading,
                    proposal: ProposedViewSize(width: columnWidth, height: height)
                )
            }
            y += height + rowSpacing
        }
    }
}

/// A policy group as a table row.
private struct MacGroupRow: Identifiable {
    let id: String
    let current: String
    let latency: UInt32?

    var name: String { id }
    /// The delay column's sort key: groups without a reading after the measured ones.
    var delay: Int { latency.map(Int.init) ?? Int.max }
}

/// A fixed site as a table row; `id` is its name.
private struct MacSiteRow: Identifiable {
    let id: String
    let latency: NodeLatency?
}

/// An overview event as a table row.
private struct MacEventRow: Identifiable {
    let id: UUID
    let date: Date
    let text: String
}

/// The dashboard on its own: every live card in a window that can stay open beside other apps while the main
/// window is closed or on another page. It reads the same `DashboardModel` as the overview, so the two never
/// poll the engine twice.
struct MacDashboardWindow: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let brand = BrandPalette.resolve(appearance: appearance, scheme: colorScheme)
        GeometryReader { window in
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 8) {
                        Circle()
                            .fill(tunnel.isConnected ? MacTileColor.green : MacTileColor.gray)
                            .frame(width: 8, height: 8)
                        Text(tunnel.phase.title)
                            .font(.headline)
                        if let name = tunnel.nodeName {
                            Text(verbatim: name)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    DashboardGrid(
                        tunnel: tunnel,
                        model: state.dashboard,
                        layout: DashboardLayout(storage: ""),
                        fixedColumns: window.size.width >= 720 ? 4 : 2,
                        showProxies: {
                            state.section = .proxies
                            openWindow(id: MacAppState.mainWindowID)
                        }
                    )
                }
                .padding(16)
            }
        }
        .background(brand.bg)
        .environment(\.brand, brand)
        .preferredColorScheme(appearance.colorScheme)
        .task {
            await state.dashboard.observe(tunnel)
        }
    }
}

/// A section whose kernel or platform support is still on the roadmap: says what will live here.
struct MacPlaceholderPage: View {
    let systemImage: String
    let title: LocalizedStringKey
    let message: LocalizedStringKey

    var body: some View {
        BrandEmptyState(systemImage: systemImage, title: title, message: message)
            .frame(maxWidth: 520) // empty-state
            .padding(.top, 80)
    }
}

/// Debug mode's 请求: the capture list fills the page; the tunnel's diagnostics wait in a toolbar menu. Proxy mode's
/// 活动 is `MacActivityDashboardPage` and its connection list is `MacRequestsPage`.
struct MacActivityPage: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var showsLog = false

    var body: some View {
        CaptureRequestsView(tunnel: tunnel)
            .toolbar {
                ToolbarItem {
                    MacDiagnosticsMenu(tunnel: tunnel, showsLog: $showsLog)
                }
            }
            .background(brand.bg)
            .onAppear {
                tunnel.refreshRuntimeStatus()
                tunnel.refreshLastDisconnectError()
                tunnel.refreshDiagnostics()
            }
            .diagnosticsLogSheet(tunnel: tunnel, isPresented: $showsLog)
    }
}

/// The tunnel's diagnostics in a toolbar menu: the runtime status, the last stop reason, copy, the extension log and
/// export. Shared by the debug capture list and the activity page.
struct MacDiagnosticsMenu: View {
    var tunnel: TunnelController
    @Binding var showsLog: Bool
    @State private var copied = false

    var body: some View {
        Menu {
            Text(tunnel.runtimeStatus ?? String(localized: "隧道未运行"))
                .accessibilityIdentifier("activity.session")
            if tunnel.outboundKind != nil {
                Text("出站协议：\(ProtocolBadge.spokenName(for: tunnel.outboundKind))")
            }
            Text("上次停止原因：\(tunnel.lastDisconnectError ?? String(localized: "无记录"))")
                .accessibilityIdentifier("activity.last_error")
            Divider()
            Button("立即刷新") {
                copied = false
                tunnel.refreshRuntimeStatus()
                tunnel.refreshLastDisconnectError()
                tunnel.refreshDiagnostics()
            }
            Button(copied ? "已复制" : "复制诊断信息") {
                copyDiagnostics()
            }
            Button("应用日志…") {
                tunnel.refreshDiagnostics()
                showsLog = true
            }
            Button("导出日志…") {
                exportLog()
            }
        } label: {
            Label("诊断", systemImage: "stethoscope")
        }
        .help("诊断")
        .accessibilityIdentifier("activity.diagnostics")
    }

    /// Asks the extension for its diagnostics, then copies the report once the answer is in.
    private func copyDiagnostics() {
        tunnel.refreshDiagnostics()
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(500))
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(currentReport().text, forType: .string)
            copied = true
        }
    }

    /// Saves the redacted report as a `.log` file where the user picks (`DiagnosticLogExport`).
    private func exportLog() {
        tunnel.refreshDiagnostics()
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(500))
            let power = [
                "thermal state: \(DiagnosticLogExport.describe(thermalState: ProcessInfo.processInfo.thermalState))",
                "low power mode: \(ProcessInfo.processInfo.isLowPowerModeEnabled)",
            ]
            let contents = DiagnosticLogExport.contents(report: currentReport(), power: power)
            let panel = NSSavePanel()
            panel.nameFieldStringValue = DiagnosticLogExport.fileName(at: Date())
            panel.canCreateDirectories = true
            guard panel.runModal() == .OK, let url = panel.url else {
                return
            }
            try? Data(contents.utf8).write(to: url, options: .atomic)
        }
    }

    private func currentReport() -> DeveloperReport {
        let info = Bundle.main.infoDictionary
        return DeveloperReport(
            appVersion: info?["CFBundleShortVersionString"] as? String ?? "unknown",
            appBuild: info?["CFBundleVersion"] as? String ?? "unknown",
            systemVersion: "macOS \(ProcessInfo.processInfo.operatingSystemVersionString)",
            connection: ConnectPhase.describe(tunnel.connection),
            outboundKind: tunnel.outboundKind,
            lastDisconnectError: tunnel.lastDisconnectError,
            diagnostics: tunnel.diagnostics,
            generatedAt: Date(),
            health: ClientHealthMonitor.shared.reportText
        )
    }
}

extension View {
    /// The extension's event log as a sheet.
    func diagnosticsLogSheet(tunnel: TunnelController, isPresented: Binding<Bool>) -> some View {
        sheet(isPresented: isPresented) {
            MacDiagnosticLogSheet(tunnel: tunnel)
                .brandSheet()
        }
    }
}

/// Debug mode's Exit (plan G2): whether captured traffic goes straight out or through a node. The subscriptions,
/// nodes and rules that proxy mode lists in the sidebar are children of 出口 there.
struct MacExitPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    var body: some View {
        Form {
            Section {
                DebugExitPicker(tunnel: tunnel)
            } footer: {
                Text(DebugExitPicker.footer(tunnel))
            }
            Section {
                Text("出口为“经过节点”时才用到订阅、节点和规则；直连时它们原样保留。")
                    .foregroundStyle(.secondary)
            } header: {
                Text("订阅、节点与规则")
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
    }
}

/// Settings > Command Line: how to put the bundled `anixops` tool on the PATH (docs/macos-cli.md). The app is
/// sandboxed and cannot write /usr/local/bin itself, so it shows the command to copy.
struct MacCommandLineSection: View {
    @State private var copied = false

    private var command: String {
        let tool = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/anixops").path
        return "sudo mkdir -p /usr/local/bin && sudo ln -sf '\(tool)' /usr/local/bin/anixops"
    }

    var body: some View {
        Section {
            HStack(alignment: .top) {
                Text(command)
                    .font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled)
                    .uiGeometry(role: .text, name: "command", style: .caption)
                Spacer()
                Button(copied ? "已复制" : "复制") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(command, forType: .string)
                    copied = true
                }
                .accessibilityIdentifier("settings.cli.copy")
            }
        } header: {
            Text("命令行")
        } footer: {
            // The explanation is the section's footer, where a grouped form puts it, not a row of its own.
            Text("在终端用 anixops 查看状态、连接、切换节点、测速和导入。运行下方命令后可用：")
                .uiGeometry(role: .text, name: "hint", style: .caption)
        }
    }
}

/// Settings > Advanced > External tool access (docs/mcp-desktop.md §4): whether AI tools on this Mac may read the
/// client's state through the bundled `anixops-mcp`, how much of a captured request they see, and the configuration
/// to give the AI tool. Off by default; the app's gate (`AgentGate`) reads the same settings for every request.
struct MacAgentAccessSection: View {
    @State private var access = AgentAccess.load()
    @State private var copied = false
    @State private var showsLog = false

    private var configuration: String {
        let tool = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/anixops-mcp").path
        return "{\n  \"mcpServers\": {\n    \"anixops-net\": {\n      \"command\": \"\(tool)\"\n    }\n  }\n}"
    }

    var body: some View {
        Section {
            Toggle("允许 AI 工具读取状态", isOn: $access.read)
                .accessibilityIdentifier("settings.mcp.read")
            if access.read {
                Toggle(isOn: $access.act) {
                    Text("允许 AI 工具执行操作")
                    Text("每次操作均需在本应用中确认。")
                }
                Picker("请求内容", selection: $access.content) {
                    Text("仅摘要").tag(AgentContentLevel.summary)
                    Text("摘要和请求头").tag(AgentContentLevel.headers)
                    Text("摘要、请求头和正文").tag(AgentContentLevel.bodies)
                }
                HStack(alignment: .top) {
                    Text(configuration)
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                        .uiGeometry(role: .text, name: "command", style: .caption)
                    Spacer()
                    Button(copied ? "已复制" : "复制") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(configuration, forType: .string)
                        copied = true
                    }
                }
                LabeledContent("访问记录") {
                    Button("查看") {
                        showsLog = true
                    }
                }
            }
        } header: {
            Text("外部工具访问")
        } footer: {
            Text("允许本机的 AI 工具读取连接状态、节点、规则和请求摘要。请求内容均已脱敏。")
        }
        .onChange(of: access) { _, new in
            if !new.read, new.act {
                access.act = false
                return
            }
            if !new.act {
                MacAgentConfirmation.shared.revokeAll()
            }
            new.save()
        }
        .sheet(isPresented: $showsLog) {
            MacAgentAccessLogView()
        }
    }
}

/// The last calls of AI tools (`AgentAccessLog`): time, request and outcome, newest first. Kept on this Mac only.
struct MacAgentAccessLogView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var log = AgentAccessLog.load()

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("访问记录")
                .font(.headline)
            if log.entries.isEmpty {
                Text("暂无访问记录")
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Table(Array(log.entries.reversed())) {
                    TableColumn("时间") { entry in
                        TableCellContent {
                            Text(entry.at, format: .dateTime.month().day().hour().minute().second())
                                .monospacedDigit()
                        }
                    }
                    TableColumn("请求") { entry in
                        TableCellContent {
                            Text(verbatim: entry.call)
                                .font(.system(.body, design: .monospaced))
                        }
                    }
                    TableColumn("结果") { entry in
                        TableCellContent {
                            Text(Self.outcome(entry.outcome))
                        }
                    }
                }
                .macFirstColumnStretches()
            }
            HStack {
                Text("仅保存在本机，最多 200 条。")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Button("清除记录") {
                    AgentAccessLog.clear()
                    log = AgentAccessLog()
                }
                .disabled(log.entries.isEmpty)
                Button("完成") {
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 520, height: 420)
    }

    private static func outcome(_ outcome: AgentAccessLog.Outcome) -> LocalizedStringKey {
        switch outcome {
        case .allowed:
            return "允许"
        case .granted:
            return "允许（15 分钟内）"
        case .denied:
            return "拒绝"
        case .noAnswer:
            return "超时"
        case .refused:
            return "未授权"
        }
    }
}

/// Settings > Prometheus metrics: the loopback endpoint (MacMetricsService), as on Windows and Linux.
struct MacMetricsSection: View {
    @ObservedObject var metrics: MacMetricsService
    @State private var enabled = UserDefaults.standard.bool(forKey: MacMetricsService.enabledKey)

    var body: some View {
        Section {
            Toggle("Prometheus 指标", isOn: $enabled)
                .accessibilityIdentifier("settings.metrics")
                .onChange(of: enabled) { _, on in
                    metrics.setEnabled(on)
                }
            if enabled {
                LabeledContent("地址") {
                    if let address = metrics.address {
                        Text("http://\(address)/metrics")
                            .font(.system(.caption, design: .monospaced))
                            .textSelection(.enabled)
                            .uiGeometry(role: .text, name: "value", style: .caption)
                    } else {
                        Text(metrics.failure ?? String(localized: "正在启动…"))
                            .foregroundStyle(.secondary)
                    }
                }
            }
        } header: {
            Text("指标")
        } footer: {
            Text("仅监听本机回环地址；连接时包含内核的连接、流量和节点健康指标。")
        }
    }
}

/// Settings > Software Update: check, download, verify and install a signed update (AppUpdater). Only the action
/// that applies to the current step is shown.
struct MacUpdateSection: View {
    @Environment(AppUpdater.self) private var updater
    @Environment(\.brand) private var brand

    var body: some View {
        Section {
            if updater.isEnabled {
                Toggle("自动检查更新", isOn: Binding(
                    get: { updater.automatic },
                    set: { updater.setAutomatic($0) }
                ))
                status
            } else {
                // One row: the version and the (off) check. The footer says why it is off.
                status
            }
        } header: {
            Text("软件更新")
        } footer: {
            if !updater.isEnabled {
                Text("这个版本没有配置更新源，请从发布页下载新版本。")
            }
        }
    }

    @ViewBuilder
    private var status: some View {
        switch updater.state {
        case .disabled:
            // A build without an update source still shows the row, with the check off, so the setting is not hidden.
            checkRow(detail: nil)
        case .idle:
            checkRow(detail: nil)
        case .checking:
            HStack {
                Text("正在检查更新…")
                Spacer()
                ProgressView()
                    .controlSize(.small)
            }
        case let .upToDate(date):
            checkRow(detail: String(localized: "已是最新版本") + " · " + date.formatted(date: .omitted, time: .shortened))
        case let .available(item):
            available(item)
            HStack {
                Spacer()
                Button("下载更新") {
                    Task { await updater.download() }
                }
                .buttonStyle(.borderedProminent)
            }
        case let .downloading(item, fraction):
            VStack(alignment: .leading, spacing: 6) {
                Text("正在下载 \(item.version)…")
                ProgressView(value: fraction)
            }
        case let .ready(item, _):
            available(item)
            Text("安装包已下载并通过签名校验。安装程序打开后 AnixOps Net 退出，完成后重新打开。")
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("安装并退出") {
                    updater.install()
                }
                .buttonStyle(.borderedProminent)
            }
        case let .failed(message):
            checkRow(detail: message, failed: true)
        }
    }

    private func checkRow(detail: String?, failed: Bool = false) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text("当前版本 \(updater.currentVersion)")
                if let detail {
                    Text(detail)
                        .font(.caption)
                        .foregroundStyle(failed ? brand.danger : .secondary)
                }
            }
            Spacer()
            Button("检查更新") {
                Task { await updater.check() }
            }
            .disabled(!updater.isEnabled)
            .accessibilityIdentifier("settings.update.check")
        }
    }

    @ViewBuilder
    private func available(_ item: UpdateItem) -> some View {
        LabeledContent("新版本", value: "\(item.version) (\(item.build))")
        if let notes = item.notes?.trimmingCharacters(in: .whitespacesAndNewlines), !notes.isEmpty {
            Text(notes)
                .font(.callout)
                .foregroundStyle(.secondary)
                .textSelection(.enabled)
        }
    }
}

/// A titled surface card in the current palette.
struct MacCard<Content: View>: View {
    @Environment(\.brand) private var brand
    let title: LocalizedStringKey
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.headline)
                .foregroundStyle(brand.text)
                .uiGeometry(role: .text, name: "title", style: .headline)
            content
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.border))
        .uiGeometry(role: .section, name: "card")
    }
}

/// An error or notice with a dismiss button: on the overview, and over every other page (`MacRootView`).
struct MacNotice: View {
    @Environment(\.brand) private var brand
    let text: String
    let tunnel: TunnelController

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(brand.warning)
                .accessibilityHidden(true)
            Text(text)
                .font(.callout)
                .foregroundStyle(brand.text)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .accessibilityIdentifier("app-notice")
            HStack(spacing: 8) {
                Button(action: tunnel.clearMessage) {
                    Image(systemName: "xmark")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("关闭提示")
                .help("关闭提示")
                if tunnel.notice?.retryMeshStart == true {
                    Button("重试") {
                        tunnel.clearMessage()
                        if tunnel.meshOnly {
                            Task { await tunnel.meshJoinedChanged() }
                        } else {
                            tunnel.connect()
                        }
                    }
                    .buttonStyle(.bordered)
                    .fixedSize()
                    .accessibilityIdentifier("mesh-start-retry")
                }
            }
        }
        .padding(14)
        .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.warning))
    }
}

/// The hero's action pill on slate: solid near-white with slate text, or a translucent pill (dark fill-2).
struct MacHeroButtonStyle: ButtonStyle {
    let filled: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 6)
            .frame(minHeight: 32)
            .foregroundStyle(filled ? Brand.slate : Brand.line)
            .background(filled ? Brand.line : Brand.lineFill2, in: Capsule())
            .contentShape(Capsule())
            .opacity(configuration.isPressed ? 0.82 : 1)
    }
}

/// 应用日志 (清单 A17): the app's and the tunnel's events in one table, with the filters, copy and clear
/// (`AppLogView`).
private struct MacDiagnosticLogSheet: View {
    var tunnel: TunnelController
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            AppLogView(tunnel: tunnel)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("完成") {
                            dismiss()
                        }
                        .keyboardShortcut(.defaultAction)
                    }
                }
        }
        .frame(width: 720, height: 480)
    }
}
