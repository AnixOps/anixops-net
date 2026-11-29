import AppKit
import NetworkCoreBridge
import SwiftUI

extension RuntimeControl.Connection {
    /// Upload and download together, the key of the bytes column.
    var totalBytes: UInt64 {
        upload &+ download
    }

    /// How long the connection lasted or has lasted, the key of the duration column.
    var elapsed: TimeInterval {
        duration()
    }
}

/// 请求: what exactly happened to each connection (AnixOps Design `guidelines/live-data.md` L15-L25). A compact page
/// of three panes: the sources, the connections with their timeline, and the inspector of the selected one.
/// Sources are sites; the engine reports no application per connection, so there is no application grouping and no
/// source column, and no LAN devices.
struct MacRequestsPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @Environment(\.brand) private var brand
    @State private var list = RuntimeControl.Connections()
    @State private var loaded = false
    @State private var paused = false
    @State private var query = RequestQuery()
    @State private var selection: UInt64?
    @State private var selected: RuntimeControl.Connection?
    @State private var showsInspector = true
    /// nil: the sources show when there is room; true or false once the reader chose.
    @State private var sources: Bool?
    @State private var contentWidth: CGFloat = 1000
    @State private var sortOrder = [KeyPathComparator(\RuntimeControl.Connection.startedAt, order: .reverse)]
    @State private var columns = TableColumnCustomization<RuntimeControl.Connection>()
    @State private var shownTier: Int?
    @State private var tableWidth: CGFloat = 700
    /// The column choices, kept between launches.
    @AppStorage("requests.columnCustomization") private var storedColumns = Data()

    private var everything: [RuntimeControl.Connection] {
        list.active + list.closed
    }

    private var rows: [RuntimeControl.Connection] {
        everything.filter(query.matches).sorted(using: sortOrder)
    }

    private var inspected: RuntimeControl.Connection? {
        guard let selection else {
            return nil
        }
        return everything.first { $0.id == selection } ?? (selected?.id == selection ? selected : nil)
    }

    private var commands: RequestListCommands {
        RequestListCommands(
            paused: paused,
            showsDetails: showsInspector,
            togglePause: { paused.toggle() },
            toggleDetails: { showsInspector.toggle() }
        )
    }

    /// The table never scrolls sideways: stripe, time, host, policy and bytes always show, and the rule, the duration
    /// and the timeline join as the table's own width allows. What is hidden stays in the inspector.
    /// The narrowest the table is kept before the sources fold away (table, then inspector, then sources).
    private static let tableMinimum: CGFloat = 490
    private static let sourcesWidth: CGFloat = 180

    /// Whether the sources column shows: the reader's choice, otherwise whenever the table keeps its minimum.
    private var sourcesShown: Bool {
        sources ?? hasRoomForSources
    }

    private var hasRoomForSources: Bool {
        contentWidth - Self.sourcesWidth - 1 >= Self.tableMinimum
    }

    var body: some View {
        GeometryReader { geometry in
            HStack(spacing: 0) {
                if sourcesShown {
                    MacRequestSources(connections: everything, query: $query)
                        .frame(width: Self.sourcesWidth)
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("requests.sourceColumn")
                    Divider()
                }
                VStack(spacing: 0) {
                    filterBar
                    Divider()
                    table
                    Divider()
                    footer
                }
            }
            .onChange(of: geometry.size.width, initial: true) { _, width in
                contentWidth = width
            }
        }
        .background(brand.bg)
        // The inspector opens with a selection and stays closed without one; the toolbar button hides it.
        .inspector(isPresented: Binding(
            get: { showsInspector && inspected != nil },
            set: { showsInspector = $0 }
        )) {
            inspector
                .inspectorColumnWidth(min: 260, ideal: 300, max: 480)
        }
        .toolbar {
            ToolbarItemGroup {
                Button {
                    let show = !sourcesShown
                    sources = show
                    if show, !hasRoomForSources {
                        // No room for all three: the sources replace the inspector.
                        showsInspector = false
                    }
                } label: {
                    Image(systemName: "sidebar.leading")
                }
                .help(sourcesShown ? "隐藏来源" : "显示来源")
                .accessibilityLabel(sourcesShown ? "隐藏来源" : "显示来源")
                Button {
                    showsInspector.toggle()
                } label: {
                    Image(systemName: "sidebar.trailing")
                }
                .help(showsInspector ? "隐藏详情" : "显示详情")
                .accessibilityLabel(showsInspector ? "隐藏详情" : "显示详情")
                .disabled(inspected == nil)
                Menu {
                    Button("恢复默认") {
                        resetColumns()
                    }
                } label: {
                    Label("更多", systemImage: "ellipsis.circle")
                }
                .labelStyle(.iconOnly)
                .help("更多")
                .accessibilityIdentifier("requests.moreMenu")
                Button {
                    paused.toggle()
                } label: {
                    Image(systemName: paused ? "play.fill" : "pause.fill")
                }
                .help(paused ? "继续记录" : "暂停记录")
                .accessibilityLabel(paused ? "继续记录" : "暂停记录")
            }
        }
        .focusedSceneValue(\.requestListCommands, commands)
        .onAppear {
            if let saved = try? JSONDecoder().decode(TableColumnCustomization<RuntimeControl.Connection>.self, from: storedColumns) {
                columns = saved
            }
        }
        .onChange(of: columns) { _, value in
            storedColumns = (try? JSONEncoder().encode(value)) ?? Data()
        }
        .onAppear(perform: takeSeed)
        .onChange(of: state.requestSeed) { _, _ in
            takeSeed()
        }
        .onChange(of: selection) { _, id in
            selected = everything.first { $0.id == id }
        }
        .task(id: tunnel.connection) {
            while !Task.isCancelled {
                if !paused {
                    await load()
                }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    // MARK: Filter field and state (L16)

    private var filterBar: some View {
        HStack(spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: "line.3.horizontal.decrease")
                    .foregroundStyle(brand.text2)
                    .accessibilityHidden(true)
                ForEach(query.tokens) { token in
                    tokenChip(token)
                }
                TextField("搜索主机、规则或节点", text: $query.text)
                    .textFieldStyle(.plain)
                    .onSubmit {
                        query.commitText(aliases: LiveText.kindAliases)
                    }
                if !query.text.isEmpty {
                    Button {
                        query.text = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(brand.text2)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("清除搜索")
                }
            }
            .padding(.horizontal, 8)
            .frame(minHeight: 28)
            .background(brand.raised, in: RoundedRectangle(cornerRadius: BrandRadius.control, style: .continuous))
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("requests.filterField")
            Picker("状态", selection: $query.state) {
                ForEach(RequestStateFilter.allCases) { option in
                    Text(verbatim: LiveText.state(option)).tag(option)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            .accessibilityIdentifier("requests.scope")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    private func tokenChip(_ token: RequestToken) -> some View {
        HStack(spacing: 4) {
            Text(verbatim: LiveText.tokenLabel(token))
                .font(.caption.weight(.semibold))
                .foregroundStyle(brand.text)
                .lineLimit(1)
            Button {
                query.remove(token)
            } label: {
                Image(systemName: "xmark")
                    .font(.caption2.weight(.bold))
                    .foregroundStyle(brand.text2)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("移除筛选")
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(brand.surface, in: Capsule())
        .overlay(Capsule().strokeBorder(brand.border))
    }

    // MARK: Table (L17-L19)

    // The native table, so people can resize, reorder and hide columns (N17); the choice is remembered. The host is
    // the only flexible column (N9) and cannot be hidden. The rule, the duration and the timeline show as the
    // table's own width allows (L17): the thresholds are the sum of the minimum widths of the columns shown plus the
    // spacing between them, so nothing is squeezed past its minimum and the table never scrolls sideways.
    private static let columnSpacing: CGFloat = 14
    /// The inset table style's room around the columns: 8 pt of inset on each side and a 16 pt vertical scroller.
    private static let tableAllowance: CGFloat = 2 * 8 + 16
    /// Stripe, time, policy and bytes: fixed. The host takes what is left (at least `hostMinimum`).
    private static let coreFixed: [CGFloat] = [8, 64, 96, 72]
    private static let hostMinimum: CGFloat = 140
    /// The optional columns are fixed too, so the widths add up exactly and the table has nothing to scroll.
    private static let ruleWidth: CGFloat = 160
    private static let durationWidth: CGFloat = 64
    private static let timelineWidth: CGFloat = 96

    private static func threshold(adding fixed: [CGFloat]) -> CGFloat {
        let all = coreFixed + [hostMinimum] + fixed
        return all.reduce(0, +) + CGFloat(all.count) * columnSpacing + tableAllowance
    }

    private static let ruleFrom = threshold(adding: [ruleWidth])
    private static let durationFrom = threshold(adding: [ruleWidth, durationWidth])
    private static let timelineFrom = threshold(adding: [ruleWidth, durationWidth, timelineWidth])

    /// The host column's width: the band floor of the measured width, less the other visible columns, their spacing
    /// and the table's own allowance.
    private static func hostWidth(for width: CGFloat) -> CGFloat {
        let usable = CGFloat(Int(width / 80)) * 80
        let optional = [ruleWidth, durationWidth, timelineWidth].prefix(tier(for: width))
        let others = coreFixed + optional
        let count = CGFloat(others.count + 1)
        return max(hostMinimum, usable - others.reduce(0, +) - count * columnSpacing - tableAllowance)
    }

    /// How many of the optional columns fit, 0 to 3.
    private static func tier(for width: CGFloat) -> Int {
        [ruleFrom, durationFrom, timelineFrom].filter { width >= $0 }.count
    }

    private func applyTier(width: CGFloat) {
        let tier = Self.tier(for: width)
        guard tier != shownTier else {
            return
        }
        shownTier = tier
        columns[visibility: "rule"] = tier >= 1 ? .automatic : .hidden
        columns[visibility: "duration"] = tier >= 2 ? .automatic : .hidden
        columns[visibility: "timeline"] = tier >= 3 ? .automatic : .hidden
    }

    private func resetColumns() {
        columns = TableColumnCustomization<RuntimeControl.Connection>()
        shownTier = nil
        applyTier(width: tableWidth)
    }

    private var table: some View {
        GeometryReader { proxy in
            columnsTable(width: proxy.size.width)
                // The host's width is computed from the band floor of the measured width; a new identity per band
                // makes the table lay out again with it.
                .id(Int(proxy.size.width / 80))
                .onChange(of: proxy.size.width, initial: true) { _, width in
                    tableWidth = width
                    applyTier(width: width)
                }
        }
    }

    private func columnsTable(width: CGFloat) -> some View {
        let shown = rows
        let hostWidth = Self.hostWidth(for: width)
        let now = LiveClock.now
        let timeline = RequestTimeline(rows: shown, now: now)
        return Table(shown, selection: $selection, sortOrder: $sortOrder, columnCustomization: $columns) {
            TableColumn("") { connection in
                Rectangle()
                    .fill(brand.liveColor(connection.status))
                    .frame(width: 3)
                    .frame(maxHeight: .infinity)
                    .accessibilityLabel(Text(verbatim: LiveText.status(connection.status)))
                    .accessibilityIdentifier("requests.row.stripe")
            }
            .width(8)
            .customizationID("stripe")
            .disabledCustomizationBehavior(.all)
            TableColumn("时间", value: \.startedAt) { connection in
                Text(connection.startedAt, format: LiveText.clock)
                    .monospacedDigit()
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
            }
            .width(64)
            .customizationID("time")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("主机", value: \.hostName) { connection in
                Text(verbatim: connection.hostName)
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(connection.target)
                    .accessibilityIdentifier("row-request-\(connection.id)")
            }
            .width(hostWidth)
            .customizationID("host")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("规则", value: \.rule) { connection in
                Text(verbatim: LiveText.rule(connection.rule))
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(LiveText.rule(connection.rule))
            }
            .width(Self.ruleWidth)
            .customizationID("rule")
            .disabledCustomizationBehavior(.resize)
            TableColumn("策略") { connection in
                RouteChip(route: connection.route, node: LiveText.node(of: connection))
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("requests.cell.policy")
            }
            .width(96)
            .customizationID("policy")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("流量", value: \.totalBytes) { connection in
                Text(verbatim: TrafficFormat.traffic(connection.totalBytes, of: connection))
                    .monospacedDigit()
                    .foregroundStyle(brand.text)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .accessibilityIdentifier("requests.cell.bytes")
            }
            .width(72)
            .customizationID("bytes")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("时长", value: \.elapsed) { connection in
                Text(verbatim: LiveText.duration(connection.duration(now: now)))
                    .monospacedDigit()
                    .foregroundStyle(brand.text2)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(Self.durationWidth)
            .customizationID("duration")
            .disabledCustomizationBehavior(.resize)
            TableColumn("时间线") { connection in
                RequestTimelineBar(connection: connection, timeline: timeline, now: now)
            }
            .width(Self.timelineWidth)
            .customizationID("timeline")
            .disabledCustomizationBehavior(.resize)
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: UInt64.self) { ids in
            if let id = ids.first, let connection = everything.first(where: { $0.id == id }) {
                Button("复制为规则") {
                    Pasteboard.copy(RuleSuggestion.line(for: connection))
                }
                Divider()
                Button("只看这个站点") {
                    query.add(RequestToken(.site, connection.hostName))
                }
                Button("只看这个策略") {
                    query.add(RequestToken(.policy, RequestToken.policyKey(connection)))
                }
                Button("只看这条规则") {
                    query.add(RequestToken(.rule, connection.rule))
                }
                if let app = connection.app {
                    Button("只看这个应用") {
                        query.add(RequestToken(.app, app.name))
                    }
                }
            } else {
                Button("恢复默认") {
                    resetColumns()
                }
            }
        }
        .overlay {
            if shown.isEmpty {
                Text(emptyText)
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
            }
        }
        .accessibilityIdentifier("requests.table")
    }

    private var emptyText: LocalizedStringKey {
        if tunnel.connection != .connected, tunnel.lastConnections == nil {
            return "连接后显示经过隧道的每个连接。"
        }
        if !query.isEmpty {
            return "没有匹配的连接"
        }
        return loaded ? "暂无连接" : "正在读取…"
    }

    // MARK: Footer (L20)

    private var footer: some View {
        let totals = RequestTotals(shown: rows, of: everything.count)
        return HStack(spacing: 12) {
            Text("显示 \(totals.total) 条中的 \(totals.shown) 条 · 活跃 \(totals.active) · 合计 ▲ \(TrafficFormat.bytes(totals.upload)) ▼ \(TrafficFormat.bytes(totals.download))")
                .font(.footnote.monospacedDigit())
                .foregroundStyle(brand.text2)
                .lineLimit(1)
            Spacer(minLength: 8)
            if paused {
                Text("已暂停记录")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.liveChanged)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("requests.footer")
    }

    // MARK: Inspector (L22-L25)

    @ViewBuilder
    private var inspector: some View {
        if let connection = inspected {
            MacRequestInspector(tunnel: tunnel, connection: connection)
                .id(connection.id)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("requests.inspector")
        }
    }

    // MARK: Data

    private func takeSeed() {
        guard let seed = state.requestSeed else {
            return
        }
        query = seed
        state.requestSeed = nil
    }

    private func load() async {
        #if DEBUG
        if TunnelController.isDemo {
            list = tunnel.lastConnections ?? list
            if !loaded, selection == nil {
                // The screenshots show the inspector: the demo opens on its first active connection.
                selection = list.active.first?.id
            }
            loaded = true
            return
        }
        #endif
        guard let data = await tunnel.control(.connections), let next = RuntimeControl.decodeConnections(data) else {
            if tunnel.connection != .connected, tunnel.viewedCapture == nil {
                // Keep showing what went through the tunnel before it stopped.
                list = tunnel.lastConnections ?? RuntimeControl.Connections()
                loaded = tunnel.lastConnections != nil
            }
            return
        }
        list = next
        loaded = true
        if tunnel.viewedCapture == nil {
            tunnel.remember(next)
        }
    }
}

/// The timeline column (L18): each connection as a bar between its start and its end on the time range of the visible
/// rows. An active connection reaches the right edge at full opacity, an ended one is drawn at 60%, a failed one in
/// the failure colour. It shows overlap and long-lived connections; it carries no labels.
private struct RequestTimelineBar: View {
    let connection: RuntimeControl.Connection
    let timeline: RequestTimeline
    let now: Date
    @Environment(\.brand) private var brand

    var body: some View {
        let bar = timeline.bar(for: connection, now: now)
        let failed = connection.status == .failed || connection.status == .rejected
        let paint = failed ? brand.liveRejected : brand.liveColor(connection.route)
        GeometryReader { proxy in
            Capsule()
                .fill(paint)
                .frame(width: max(2, proxy.size.width * (bar.upper - bar.lower)), height: 6)
                .offset(x: proxy.size.width * bar.lower, y: (proxy.size.height - 6) / 2)
                .opacity(connection.isActive ? 1 : 0.6)
        }
        .frame(height: 14)
        .accessibilityLabel(Text(verbatim: LiveText.status(connection.status)))
        .accessibilityIdentifier("requests.row.timeline")
    }
}

/// The source column (L15): applications when the engine reports a process per connection, otherwise the sites, with
/// the devices of the shared network below. Choosing a row adds a filter token and keeps the search; choosing it again
/// removes the token.
private struct MacRequestSources: View {
    enum Grouping: Hashable {
        case apps
        case sites
    }

    let connections: [RuntimeControl.Connection]
    @Binding var query: RequestQuery
    @Environment(\.brand) private var brand
    @State private var grouping = Grouping.apps

    private var sites: [HostTraffic] {
        Array(HostTraffic.summarize(connections).sorted {
            $0.connections == $1.connections ? $0.host < $1.host : $0.connections > $1.connections
        }.prefix(200))
    }

    private var apps: [AppTraffic] {
        Array(AppTraffic.summarize(connections).prefix(200))
    }

    private var devices: [DeviceTraffic] {
        DeviceTraffic.summarize(connections)
    }

    private func chosen(_ kind: RequestToken.Kind) -> Set<String> {
        Set(query.tokens.filter { $0.kind == kind }.map(\.value))
    }

    /// Apps are the default whenever the engine reports a process; without one the list is the sites alone.
    private var shownGrouping: Grouping {
        apps.isEmpty ? .sites : grouping
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if apps.isEmpty {
                Text("站点")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.text2)
                    .padding(.horizontal, 12)
                    .padding(.top, 10)
                    .padding(.bottom, 6)
            } else {
                Picker("来源", selection: $grouping) {
                    Text("按应用").tag(Grouping.apps)
                    Text("按站点").tag(Grouping.sites)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .padding(.horizontal, 12)
                .padding(.top, 10)
                .padding(.bottom, 6)
                .accessibilityIdentifier("requests.sourceGrouping")
            }
            ScrollView {
                LazyVStack(spacing: 0) {
                    if !devices.isEmpty {
                        Text("本机")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(brand.text2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12)
                            .padding(.bottom, 4)
                            .accessibilityIdentifier("section-sources-local")
                    }
                    switch shownGrouping {
                    case .apps:
                        row(id: "all", title: Text("全部"), icon: nil, count: connections.count, isChosen: chosen(.app).isEmpty) {
                            query.tokens.removeAll { $0.kind == .app }
                        }
                        ForEach(apps) { item in
                            row(id: "app-\(item.app.name)", title: Text(verbatim: item.app.name), icon: item.app.path, count: item.connections, isChosen: chosen(.app).contains(item.app.name)) {
                                toggle(RequestToken(.app, item.app.name))
                            }
                        }
                    case .sites:
                        row(id: "all", title: Text("全部"), icon: nil, count: connections.count, isChosen: chosen(.site).isEmpty) {
                            query.tokens.removeAll { $0.kind == .site }
                        }
                        ForEach(sites) { site in
                            row(id: site.host, title: Text(verbatim: site.host), icon: nil, count: site.connections, isChosen: chosen(.site).contains(site.host)) {
                                toggle(RequestToken(.site, site.host))
                            }
                        }
                    }
                    if !devices.isEmpty {
                        Text("局域网设备")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(brand.text2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12)
                            .padding(.top, 12)
                            .padding(.bottom, 4)
                            .accessibilityIdentifier("section-sources-devices")
                        ForEach(devices) { device in
                            row(id: "device-\(device.name)", title: Text(verbatim: device.name), icon: nil, count: device.connections, isChosen: chosen(.device).contains(device.name)) {
                                toggle(RequestToken(.device, device.name))
                            }
                        }
                    }
                }
            }
        }
    }

    private func toggle(_ token: RequestToken) {
        if query.tokens.contains(token) {
            query.remove(token)
        } else {
            query.add(token)
        }
    }

    private func row(id: String, title: Text, icon: String?, count: Int, isChosen: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if let icon {
                    Image(nsImage: Self.icon(at: icon))
                        .resizable()
                        .frame(width: 16, height: 16)
                        .accessibilityHidden(true)
                }
                title
                    .font(.subheadline)
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 4)
                Text(verbatim: String(count))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 26)
            .background(isChosen ? brand.soft : Color.clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
        .accessibilityIdentifier("row-source-\(id)")
    }

    /// The application's own icon; the system's generic one for a path that is gone.
    private static func icon(at path: String) -> NSImage {
        NSWorkspace.shared.icon(forFile: path)
    }
}

/// The inspector pane (L22): host, chips, the route decision, throughput, addresses, then the actions. Copy as rule
/// is a secondary action; disconnect is in the menu and asks first. There is no primary action here.
private struct MacRequestInspector: View {
    var tunnel: TunnelController
    let connection: RuntimeControl.Connection
    @Environment(\.brand) private var brand
    @State private var copied = false
    @State private var confirmingDisconnect = false

    private var canDisconnect: Bool {
        connection.isActive && tunnel.connection == .connected && tunnel.viewedCapture == nil
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text(verbatim: connection.hostName)
                    .font(.headline)
                    .foregroundStyle(brand.text)
                    .textSelection(.enabled)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(connection.hostName)
                InspectorChips(connection: connection)
                InspectorIdentity(connection: connection)
                section("路由判定", id: "route") {
                    RouteDecisionSection(tunnel: tunnel, connection: connection)
                }
                section("流量", id: "throughput") {
                    InspectorThroughput(connection: connection)
                }
                section("地址", id: "addresses") {
                    InspectorAddresses(connection: connection)
                }
                HStack(spacing: 8) {
                    Button {
                        Pasteboard.copy(RuleSuggestion.line(for: connection))
                        copied = true
                    } label: {
                        Text(copied ? "已复制" : "复制为规则")
                    }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("inspector.copyAsRule")
                    Menu {
                        Button(role: .destructive) {
                            confirmingDisconnect = true
                        } label: {
                            Text("断开连接")
                        }
                        .disabled(!canDisconnect)
                        .accessibilityIdentifier("inspector.disconnect")
                    } label: {
                        Label("更多", systemImage: "ellipsis.circle")
                    }
                    .labelStyle(.iconOnly)
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .help("更多")
                    Spacer(minLength: 0)
                }
            }
            .padding(16)
        }
        .confirmationDialog(
            "断开 \(connection.hostName) 的连接？",
            isPresented: $confirmingDisconnect,
            titleVisibility: .visible
        ) {
            Button("断开", role: .destructive) {
                Task {
                    _ = await tunnel.control(.closeConnection(connection.id))
                }
            }
        }
    }

    private func section<Content: View>(
        _ title: LocalizedStringKey,
        id: String,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(brand.text2)
            content()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("section-inspector-\(id)")
    }
}
