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
    @State private var selection: Set<UInt64> = []
    /// The connections a menu is about to disconnect, waiting for the answer to the question.
    @State private var disconnecting: [RuntimeControl.Connection] = []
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

    /// The one selected connection; nil with none or several selected.
    private var inspected: RuntimeControl.Connection? {
        guard selection.count == 1, let id = selection.first else {
            return nil
        }
        return everything.first { $0.id == id } ?? (selected?.id == id ? selected : nil)
    }

    private var selectedRows: [RuntimeControl.Connection] {
        everything.filter { selection.contains($0.id) }
    }

    private var commands: RequestListCommands {
        RequestListCommands(
            paused: paused,
            showsDetails: showsInspector,
            togglePause: { paused.toggle() },
            toggleDetails: { showsInspector.toggle() },
            showsSources: sourcesShown,
            toggleSources: { toggleSources() },
            resetColumns: { resetColumns() }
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
            get: { showsInspector && !selection.isEmpty },
            set: { showsInspector = $0 }
        )) {
            inspector
                .inspectorColumnWidth(min: 260, ideal: 300, max: 480)
                .accessibilityElement(children: .contain)
                .accessibilityLabel("检查器")
        }
        .toolbar {
            ToolbarItemGroup {
                Picker("状态", selection: $query.state) {
                    ForEach(RequestStateFilter.allCases) { option in
                        Text(verbatim: LiveText.state(option)).tag(option)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .accessibilityIdentifier("requests.scope")
                Button {
                    toggleSources()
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
                .disabled(selection.isEmpty)
                Menu {
                    rowActions(for: selection)
                    Divider()
                    Button("断开全部连接", role: .destructive) {
                        disconnecting = everything.filter(canDisconnect)
                    }
                    .disabled(!everything.contains(where: canDisconnect))
                    .accessibilityIdentifier("connections.close_all")
                    Divider()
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
        // Search and its filter tokens live in the window toolbar (macos-structure X5, live-data L16).
        .searchable(text: $query.text, tokens: $query.tokens, placement: .toolbar, prompt: "搜索主机、规则或节点") { token in
            Text(verbatim: LiveText.tokenLabel(token))
        }
        .onSubmit(of: .search) {
            query.commitText(aliases: LiveText.kindAliases)
        }
        .confirmationDialog(
            disconnectTitle,
            isPresented: Binding(
                get: { !disconnecting.isEmpty },
                set: { if !$0 { disconnecting = [] } }
            ),
            titleVisibility: .visible
        ) {
            Button("断开", role: .destructive) {
                let targets = disconnecting
                disconnecting = []
                Task {
                    for connection in targets {
                        _ = await tunnel.control(.closeConnection(connection.id))
                    }
                }
            }
        }
        .focusedSceneValue(\.requestListCommands, commands)
        .onAppear {
            if !macTablesInDemo, let saved = try? JSONDecoder().decode(TableColumnCustomization<RuntimeControl.Connection>.self, from: storedColumns) {
                columns = saved
            }
        }
        .onChange(of: columns) { _, value in
            if macTablesInDemo { return }
            storedColumns = (try? JSONEncoder().encode(value)) ?? Data()
        }
        .onAppear(perform: takeSeed)
        .onChange(of: state.requestSeed) { _, _ in
            takeSeed()
        }
        .onChange(of: selection) { _, ids in
            selected = ids.count == 1 ? everything.first(where: { $0.id == ids.first }) : nil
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

    // MARK: Row actions (X9)

    private func canDisconnect(_ connection: RuntimeControl.Connection) -> Bool {
        connection.isActive && tunnel.connection == .connected && tunnel.viewedCapture == nil
    }

    private var disconnectTitle: LocalizedStringKey {
        if disconnecting.count == 1, let connection = disconnecting.first {
            return "断开 \(connection.hostName) 的连接？"
        }
        return "断开 \(disconnecting.count) 条连接？"
    }

    private func toggleSources() {
        let show = !sourcesShown
        sources = show
        if show, !hasRoomForSources {
            // No room for all three: the sources replace the inspector.
            showsInspector = false
        }
    }

    /// The actions of a row, the same in the row's context menu and the toolbar's menu; disconnecting comes last and asks
    /// first (E4). Rows are not deleted, so the Delete key has no action here.
    @ViewBuilder
    private func rowActions(for ids: Set<UInt64>) -> some View {
        let chosen = everything.filter { ids.contains($0.id) }
        Button("复制为规则") {
            Pasteboard.copy(RuleSuggestion.lines(for: chosen))
        }
        .disabled(chosen.isEmpty)
        if chosen.count == 1, let connection = chosen.first {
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
        }
        Divider()
        Button("断开连接", role: .destructive) {
            disconnecting = chosen.filter(canDisconnect)
        }
        .disabled(!chosen.contains(where: canDisconnect))
        .accessibilityIdentifier("connections.close")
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
                TableCellContent(identifier: "requests.row.stripe") {
                    Rectangle()
                        .fill(brand.liveColor(connection.status))
                        .frame(width: 3)
                        .frame(maxHeight: .infinity)
                        .accessibilityLabel(Text(verbatim: LiveText.status(connection.status)))
                        .accessibilityAddTraits(.isImage)
                }
            }
            .width(8)
            .customizationID("stripe")
            .disabledCustomizationBehavior(.all)
            TableColumn("时间", value: \.startedAt) { connection in
                TableCellContent {
                    Text(connection.startedAt, format: LiveText.clock)
                        .monospacedDigit()
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                }
            }
            .width(64)
            .customizationID("time")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("主机", value: \.hostName) { connection in
                TableCellContent(identifier: "row-request-\(connection.id)") {
                    Text(verbatim: connection.hostName)
                        .foregroundStyle(brand.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(connection.target)
                }
            }
            .width(hostWidth)
            .customizationID("host")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("规则", value: \.rule) { connection in
                TableCellContent {
                    Text(verbatim: LiveText.rule(connection.rule))
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .help(LiveText.rule(connection.rule))
                }
            }
            .width(Self.ruleWidth)
            .customizationID("rule")
            .disabledCustomizationBehavior(.resize)
            TableColumn("策略") { connection in
                TableCellContent(identifier: "requests.cell.policy") {
                    RouteChip(route: connection.route, node: LiveText.node(of: connection))
                        .accessibilityElement(children: .contain)
                }
            }
            .width(96)
            .customizationID("policy")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("流量", value: \.totalBytes) { connection in
                TableCellContent(identifier: "requests.cell.bytes") {
                    Text(verbatim: TrafficFormat.traffic(connection.totalBytes, of: connection))
                        .monospacedDigit()
                        .foregroundStyle(brand.text)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(72)
            .customizationID("bytes")
            .disabledCustomizationBehavior([.visibility, .resize])
            TableColumn("时长", value: \.elapsed) { connection in
                TableCellContent {
                    Text(verbatim: LiveText.duration(connection.duration(now: now)))
                        .monospacedDigit()
                        .foregroundStyle(brand.text2)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(Self.durationWidth)
            .customizationID("duration")
            .disabledCustomizationBehavior(.resize)
            TableColumn("时间线") { connection in
                TableCellContent {
                    RequestTimelineBar(connection: connection, timeline: timeline, now: now)
                }
            }
            .width(Self.timelineWidth)
            .customizationID("timeline")
            .disabledCustomizationBehavior(.resize)
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: UInt64.self) { ids in
            if ids.isEmpty {
                Button("恢复默认") {
                    resetColumns()
                }
            } else {
                rowActions(for: ids)
            }
        }
        // Rows 28 pt high (macos-structure X11).
        .environment(\.defaultMinListRowHeight, 28)
        .overlay {
            if shown.isEmpty {
                Text(emptyText)
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
            }
        }
        .accessibilityLabel("请求")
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
        let upload = TrafficFormat.bytes(totals.upload)
        let download = TrafficFormat.bytes(totals.download)
        return HStack(spacing: 12) {
            Group {
                if totals.shown == totals.total {
                    Text("已选 \(selection.count) 条 · 共 \(totals.shown) 条 · 合计 ▲ \(upload) ▼ \(download)")
                } else {
                    Text("已选 \(selection.count) 条 · 共 \(totals.shown) 条（全部 \(totals.total) 条） · 合计 ▲ \(upload) ▼ \(download)")
                }
            }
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
        } else if selection.count > 1 {
            MacRequestSelection(tunnel: tunnel, connections: selectedRows)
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
            if !loaded, selection.isEmpty, let first = list.active.first?.id {
                // The screenshots show the inspector: the demo opens on its first active connection.
                selection = [first]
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

/// The inspector with several rows selected: how many, and the actions that apply to all of them.
private struct MacRequestSelection: View {
    var tunnel: TunnelController
    let connections: [RuntimeControl.Connection]
    @State private var copied = false
    @State private var confirmingDisconnect = false

    private var disconnectable: [RuntimeControl.Connection] {
        connections.filter { $0.isActive && tunnel.connection == .connected && tunnel.viewedCapture == nil }
    }

    var body: some View {
        Form {
            Section {
                Text("已选 \(connections.count) 条")
                    .font(.headline)
            }
            Section {
                HStack(spacing: 8) {
                    Button {
                        Pasteboard.copy(RuleSuggestion.lines(for: connections))
                        copied = true
                    } label: {
                        Text(copied ? "已复制" : "复制为规则")
                    }
                    .accessibilityIdentifier("inspector.copyAsRule")
                    Menu {
                        Button(role: .destructive) {
                            confirmingDisconnect = true
                        } label: {
                            Text("断开连接")
                        }
                        .disabled(disconnectable.isEmpty)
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
        }
        .formStyle(.grouped)
        .confirmationDialog(
            "断开 \(disconnectable.count) 条连接？",
            isPresented: $confirmingDisconnect,
            titleVisibility: .visible
        ) {
            Button("断开", role: .destructive) {
                let targets = disconnectable
                Task {
                    for connection in targets {
                        _ = await tunnel.control(.closeConnection(connection.id))
                    }
                }
            }
        }
    }
}

/// The inspector pane (L22): host, chips, the route decision, throughput, addresses, then the actions. Copy as rule
/// is a secondary action; disconnect is in the menu and asks first. There is no primary action here.
private struct MacRequestInspector: View {
    var tunnel: TunnelController
    let connection: RuntimeControl.Connection
    @State private var copied = false
    @State private var confirmingDisconnect = false

    private var canDisconnect: Bool {
        connection.isActive && tunnel.connection == .connected && tunnel.viewedCapture == nil
    }

    var body: some View {
        Form {
            Section {
                Text(verbatim: connection.hostName)
                    .font(.headline)
                    .textSelection(.enabled)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(connection.hostName)
                    .uiGeometry(role: .text, name: "key", style: .headline)
                InspectorChips(connection: connection)
                InspectorIdentity(connection: connection)
            }
            section("路由判定", id: "route") {
                RouteDecisionSection(tunnel: tunnel, connection: connection)
            }
            section("流量", id: "throughput") {
                InspectorThroughput(connection: connection)
            }
            section("地址", id: "addresses") {
                InspectorAddresses(connection: connection)
            }
            Section {
                HStack(spacing: 8) {
                    Button {
                        Pasteboard.copy(RuleSuggestion.line(for: connection))
                        copied = true
                    } label: {
                        Text(copied ? "已复制" : "复制为规则")
                    }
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
        }
        .formStyle(.grouped)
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

    /// A system grouped section, the style of the proxies inspector.
    private func section<Content: View>(
        _ title: LocalizedStringKey,
        id: String,
        @ViewBuilder content: () -> Content
    ) -> some View {
        Section {
            content()
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("section-inspector-\(id)")
        } header: {
            Text(title)
        }
    }
}
