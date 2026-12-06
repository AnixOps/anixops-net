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
                MacNotice(text: message) {
                    tunnel.clearMessage()
                }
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
            if TunnelController.isDemo, tunnel.connection == .connected {
                dashboard.loadDemo()
            }
            #endif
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

    /// Two rows of four columns, the same four on each: what is connected, then what the network and the exit look
    /// like. Labels are `.secondary` footnotes over `.body` values, so the baselines of a row line up (G8).
    private var summary: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 0, verticalSpacing: 12) {
            GridRow {
                column("状态", index: 0) { statusValue }
                column("节点", index: 1) { nodeValue }
                column("模式", index: 2, combined: !modeIsPicker) { modeValue }
                column("吞吐", index: 3) { throughputValue }
            }
            GridRow {
                column("网络", index: 0) { Text(DashboardModel.name(of: dashboard.network.interface)) }
                column("DNS", index: 1) { dnsValue }
                column("出口 IP", index: 2) { exitValue }
                column("连接", index: 3) { connectionsValue }
            }
            if let group = tunnel.subscriptions.active {
                GridRow {
                    column("订阅", index: 0) { Text(verbatim: group.name) }
                    column("到期", index: 1) { expiryValue(group) }
                    column("上次更新", index: 2, combined: false) { updatedValue(group) }
                    Color.clear
                        .gridCellUnsizedAxes([.horizontal, .vertical])
                }
            }
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 12)
    }

    private func column<Value: View>(
        _ title: LocalizedStringKey,
        index: Int,
        combined: Bool = true,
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
    }

    @ViewBuilder
    private func expiryValue(_ group: SubscriptionGroup) -> some View {
        if let expire = group.userInfo?.expire {
            Text(expire, format: .dateTime.year().month().day())
                .foregroundStyle(expire < LiveClock.now ? brand.danger : Color.primary)
        } else {
            Text("长期有效")
        }
    }

    /// When the subscription was last fetched, with the update action beside it (the toolbar and the palette keep
    /// theirs).
    private func updatedValue(_ group: SubscriptionGroup) -> some View {
        HStack(spacing: 8) {
            Text(group.library.updatedAt, format: .relative(presentation: .named))
            if updating {
                ProgressView()
                    .controlSize(.small)
            } else if group.isUpdatable {
                Button("更新") {
                    updateSubscription()
                }
                .buttonStyle(.link)
            }
        }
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
                Label {
                    Text(verbatim: TrafficFormat.rate(traffic.downloadRate))
                } icon: {
                    Image(systemName: "arrow.down")
                }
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
                groupsPane
                    .frame(height: height)
                Divider()
                eventsPane
            }
        }
    }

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

    /// The subscription in use (X8): its name, the used share of its allowance and the expiry. Update sits in the
    /// toolbar, not here.
    private var statusBar: some View {
        MacStatusBar {
            if let group = tunnel.subscriptions.active {
                Text(verbatim: group.name)
                    .lineLimit(1)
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
            } else {
                Text("暂无订阅。导入后节点显示在“代理”页。")
            }
        }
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

/// A policy group as a table row.
private struct MacGroupRow: Identifiable {
    let id: String
    let current: String
    let latency: UInt32?

    var name: String { id }
    /// The delay column's sort key: groups without a reading after the measured ones.
    var delay: Int { latency.map(Int.init) ?? Int.max }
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
            Text("上次停止原因：\(tunnel.lastDisconnectError ?? String(localized: "无记录"))")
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
            Button("扩展日志…") {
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
                LabeledContent("自动更新", value: String(localized: "未配置"))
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
            EmptyView()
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
    let dismiss: () -> Void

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
            Button(action: dismiss) {
                Image(systemName: "xmark")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("关闭提示")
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

/// The extension's event log with the level and module filters, newest first.
private struct MacDiagnosticLogSheet: View {
    var tunnel: TunnelController
    @Environment(\.dismiss) private var dismiss
    @AppStorage(DiagnosticFilterKeys.minimum) private var minimum = DiagnosticLevel.info
    @AppStorage(DiagnosticFilterKeys.module) private var module = ""

    var body: some View {
        let events = (tunnel.diagnostics?.events ?? [])
            .filtered(minimum: minimum, modules: DiagnosticFilterKeys.modules(module))
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                DiagnosticFilterPickers(minimum: $minimum, module: $module)
                    .fixedSize()
                Spacer()
                Button("立即刷新") {
                    tunnel.refreshDiagnostics()
                }
                Button("完成") {
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
            }
            .padding(12)
            Divider()
            if events.isEmpty {
                Text(tunnel.diagnostics == nil ? "隧道未运行" : "没有符合条件的日志")
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(Array(events.reversed().enumerated()), id: \.offset) { _, event in
                    DiagnosticEventRow(event: event)
                }
            }
        }
        .frame(width: 640, height: 480)
    }
}
