import AppKit
import NetworkCoreBridge
import SwiftUI

// 代理 and 规则 of the main window (AnixOps Design `guidelines/macos-structure.md` X1-X5, X8, X9): every subscription
// is a native table of its nodes with the selected node in the inspector, the policy groups are a table of their own,
// and 规则 is three pages (我的规则, 规则集, DNS). Nothing here pushes a page.

/// 代理: the sidebar's choice among the subscriptions and the policy groups.
struct MacProxiesPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    var body: some View {
        switch MacProxiesItem.resolve(state.proxiesItem, in: tunnel.subscriptions) {
        case .policyGroups?:
            MacPolicyGroupsPage(tunnel: tunnel)
        case let .subscription(id)?:
            // A new identity per subscription, so one's selection and search do not carry over to the next.
            MacSubscriptionPage(tunnel: tunnel, state: state, groupID: id)
                .id(id)
        case nil:
            noSubscriptions
        }
    }

    /// No subscription: the one pasted node, or the way to import.
    @ViewBuilder
    private var noSubscriptions: some View {
        if let name = tunnel.nodeName {
            Form {
                Section {
                    LabeledContent("当前节点") {
                        Text(verbatim: name)
                            .textSelection(.enabled)
                    }
                    LabeledContent("协议", value: ProtocolBadge.spokenName(for: tunnel.outboundKind))
                } footer: {
                    Text("导入订阅链接后，每个订阅成为一个订阅组，支持测延迟、切换节点和更新。")
                }
            }
            .formStyle(.grouped)
        } else {
            BrandEmptyState(
                systemImage: "globe",
                title: "暂无节点",
                message: "粘贴订阅链接，或 ss://、vless://、trojan://、vmess://、hysteria2://、tuic:// 等链接和订阅内容，或导入 WireGuard 配置。"
            ) {
                Button("导入节点") {
                    state.importing = true
                }
                .buttonStyle(.borderedProminent)
                .padding(.top, 6)
            }
            .frame(maxWidth: 520) // empty-state
            .padding(.top, 80)
        }
    }
}

/// The node an edit or checkup sheet is open for.
private struct MacEditingNode: Identifiable {
    let groupID: String
    let node: NativeImportReport.Node

    var id: String {
        "\(groupID)\u{1F}\(node.id)"
    }
}

/// A node deletion waiting for the user's confirmation (actions.md D2, D7): the chosen nodes, and with them the nodes
/// that connect through them.
private struct MacNodeDeletion {
    let groupID: String
    let chosen: [NativeImportReport.Node]
    let removed: [NativeImportReport.Node]

    var title: LocalizedStringKey {
        if removed.count == 1, let node = removed.first {
            return "删除节点“\(node.displayName)”？"
        }
        return "删除 \(removed.count) 个节点？"
    }

    var names: String {
        let shown = removed.prefix(3).map(\.displayName).formatted(.list(type: .and))
        return removed.count > 3 ? "\(shown) …" : shown
    }

    var hasDependents: Bool {
        removed.count > chosen.count
    }
}

/// One node as a row of the table.
private struct MacNodeRow: Identifiable {
    let node: NativeImportReport.Node
    let latency: NodeLatency?
    let isCurrent: Bool

    var id: String { node.id }
    var name: String { node.displayName }
    var kind: String { ProtocolBadge.spokenName(for: node.protocol) }
    var address: String { "\(node.server):\(node.port)" }

    /// The sort key of the delay column: untested and failed nodes after the measured ones.
    var delay: Int {
        if case let .millis(value)? = latency {
            return value
        }
        return Int.max
    }
}

/// The orders the 排序 pop-up of the nodes offers.
private enum MacNodeSort: Hashable {
    case original
    case name
    case delay
}

/// The delay of a node or a policy group's current member: a grade dot and the number, trailing aligned; an empty cell
/// when there is nothing measured.
private struct MacDelayCell: View {
    let latency: NodeLatency?
    @Environment(\.brand) private var brand

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .trailing)
    }

    /// Green, amber or orange by the delay's grade (`LatencyGrade`: under 120 ms, under 250 ms, slower).
    private func gradeColor(_ milliseconds: Int) -> Color {
        switch LatencyGrade(milliseconds: UInt32(clamping: milliseconds)) {
        case .good:
            return brand.success
        case .fair:
            return brand.amberText
        case .poor:
            return brand.warning
        case .unknown:
            return brand.border
        }
    }

    @ViewBuilder
    private var content: some View {
        switch latency {
        case .none:
            // An untested node shows a dash, as the overview's table of 策略组 does, and says 未测试 to VoiceOver.
            Text(verbatim: "—")
                .foregroundStyle(.secondary)
                .accessibilityLabel("未测试")
        case .measuring:
            ProgressView()
                .controlSize(.small)
                .accessibilityLabel("正在测速")
        case let .millis(value):
            HStack(spacing: 5) {
                Circle()
                    .fill(gradeColor(value))
                    .frame(width: 6, height: 6)
                    .accessibilityHidden(true)
                Text(verbatim: "\(value)")
                    .monospacedDigit()
            }
        case .timeout:
            Text("超时")
                .foregroundStyle(.secondary)
        case .failed:
            Text("失败")
                .foregroundStyle(.secondary)
        case .unsupported:
            Text("不支持")
                .foregroundStyle(.secondary)
        }
    }
}

/// One subscription: its nodes as a table, the selected node in the inspector, the actions in the toolbar and the
/// subscription's usage in the status bar.
private struct MacSubscriptionPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    let groupID: String
    @Environment(\.brand) private var brand
    @State private var selection: Set<String> = []
    @State private var sortOrder: [KeyPathComparator<MacNodeRow>] = []
    @AppStorage("mac.table.nodes.columns.v3") private var columns: Data?
    @State private var query = ""
    @State private var protocolFilter: Set<String> = []
    @State private var showsInspector = true
    @State private var inspectorFits = true
    @State private var testing = false
    @State private var updating = false
    @State private var renaming = false
    @State private var newName = ""
    @State private var deletingGroup = false
    @State private var deletion: MacNodeDeletion?
    @State private var editingNode: String?
    @State private var checking: MacEditingNode?
    @State private var notice: String?

    private var group: SubscriptionGroup? {
        tunnel.subscriptions.group(id: groupID)
    }

    var body: some View {
        if let group {
            page(group)
        }
    }

    // MARK: Page

    private func page(_ group: SubscriptionGroup) -> some View {
        let routed = isRouted(group)
        return table(group, routed: routed)
            .macInspector(isPresented: $showsInspector, fits: $inspectorFits) {
                inspector(group, routed: routed)
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                statusBar(group)
            }
            .searchable(text: $query, prompt: Text("筛选节点，/正则/ 匹配名称"))
            .navigationSubtitle(subtitle(group))
            .toolbar {
                ToolbarItemGroup {
                    Button {
                        testLatency()
                    } label: {
                        Label("测试延迟", systemImage: "speedometer")
                    }
                    .disabled(testing)
                    .accessibilityIdentifier("proxies.test")
                    Button {
                        pickFastest(group)
                    } label: {
                        Label("选择最快节点", systemImage: "bolt")
                    }
                    .disabled(testing || tunnel.pickingFastest || isRouted(group))
                    .accessibilityIdentifier("proxies.select_fastest")
                    ProtocolFilterMenu(
                        protocols: NodeProtocols.available(in: group.library.nodes),
                        selected: $protocolFilter
                    )
                    Button {
                        update(group)
                    } label: {
                        Label("更新订阅", systemImage: "arrow.clockwise")
                    }
                    .disabled(updating || !group.isUpdatable)
                    .accessibilityIdentifier("proxies.update_current")
                    groupMenu(group)
                    MacInspectorToggle(shown: $showsInspector, fits: inspectorFits)
                }
            }
            .macDetailsCommand(shown: $showsInspector)
            .focusedSceneValue(
                \.macPageCommands,
                MacPageCommands(
                    testLatency: testing ? nil : { testLatency() },
                    pickFastest: testing || tunnel.pickingFastest || isRouted(group) ? nil : { pickFastest(group) },
                    updateSubscription: updating || !group.isUpdatable ? nil : { update(group) },
                    resetColumns: { columns = nil },
                    restoreOrder: sortOrder.isEmpty ? nil : { sortOrder = [] }
                )
            )
            .onAppear {
                #if DEBUG
                // Screenshots: a node is selected, so the inspector shows it (`-AnixOpsDemo YES`).
                if TunnelController.isDemo, selection.isEmpty, let node = group.library.nodes.dropFirst().first {
                    selection = [node.id]
                }
                #endif
            }
            .onChange(of: selection) { _, chosen in
                if let editing = editingNode, chosen != [editing] {
                    editingNode = nil
                }
            }
            .alert("重命名订阅组", isPresented: $renaming) {
                TextField("名称", text: $newName)
                Button("取消", role: .cancel) {}
                Button("保存") {
                    tunnel.renameSubscription(group.id, to: newName)
                }
            }
            .confirmationDialog(
                "删除订阅组“\(group.name)”？",
                isPresented: $deletingGroup,
                titleVisibility: .visible
            ) {
                Button("删除", role: .destructive) {
                    Task {
                        await tunnel.deleteSubscription(group.id)
                    }
                }
            } message: {
                Text("会删除这个订阅组的全部节点。正在使用它时，会切换到下一个订阅组。")
            }
            .confirmationDialog(
                deletion?.title ?? "",
                isPresented: Binding(get: { deletion != nil }, set: { if !$0 { deletion = nil } }),
                titleVisibility: .visible
            ) {
                Button(deletionConfirmTitle, role: .destructive) {
                    if let pending = deletion {
                        perform(pending)
                    }
                }
            } message: {
                if deletion?.hasDependents == true {
                    Text("“\(deletion?.names ?? "")”经由这个节点连接，删除后无法使用，会一并删除。")
                } else {
                    Text(verbatim: deletion?.names ?? "")
                }
            }
            .sheet(item: $checking) { item in
                NodeCheckupSheet(node: item.node) { throughput in
                    await tunnel.checkup(item.node.id, inGroup: item.groupID, throughput: throughput)
                }
                .formSheetFrame()
                .brandSheet()
                .environment(\.brand, brand)
            }
            .alert(notice ?? "", isPresented: Binding(get: { notice != nil }, set: { if !$0 { notice = nil } })) {
                Button("好", role: .cancel) {}
            }
    }

    // MARK: Table

    private func isRouted(_ group: SubscriptionGroup) -> Bool {
        tunnel.subscriptions.activeID == group.id && group.library.routesByRules
    }

    private func rows(_ group: SubscriptionGroup, routed: Bool) -> [MacNodeRow] {
        let active = tunnel.subscriptions.activeID == group.id
        let nodes = NodeFilter(query, protocols: protocolFilter).apply(group.library.nodes)
        return nodes.map { node in
            MacNodeRow(
                node: node,
                latency: tunnel.latencies[TunnelController.latencyKey(group: group.id, node: node.id)],
                isCurrent: active && !routed && node.id == group.library.selectedID
            )
        }
        .sorted(using: sortOrder)
    }

    /// How the nodes are ordered, as the 排序 pop-up shows it; the column headers set the same order.
    private var sortChoice: Binding<MacNodeSort> {
        Binding(
            get: {
                guard let first = sortOrder.first else {
                    return .original
                }
                let key = first.keyPath as AnyKeyPath
                if key == (\MacNodeRow.name as AnyKeyPath) {
                    return .name
                }
                return key == (\MacNodeRow.delay as AnyKeyPath) ? .delay : .original
            },
            set: { choice in
                switch choice {
                case .original:
                    sortOrder = []
                case .name:
                    sortOrder = [KeyPathComparator(\MacNodeRow.name)]
                case .delay:
                    sortOrder = [KeyPathComparator(\MacNodeRow.delay)]
                }
            }
        )
    }

    private func table(_ group: SubscriptionGroup, routed: Bool) -> some View {
        Table(rows(group, routed: routed), selection: $selection, sortOrder: $sortOrder, columnCustomization: macColumnCustomization($columns)) {
            TableColumn("名称", value: \MacNodeRow.name) { (row: MacNodeRow) in
                TableCellContent {
                    HStack(spacing: 6) {
                        Image(systemName: "checkmark")
                            .font(.footnote.weight(.semibold))
                            .frame(width: 12)
                            .opacity(row.isCurrent ? 1 : 0)
                            .accessibilityLabel("当前节点")
                            .accessibilityHidden(!row.isCurrent)
                        Text(verbatim: row.name)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .layoutPriority(1)
                    }
                    .help(Text(verbatim: row.name))
                }
            }
            .width(min: 100, ideal: 140)
            .customizationID("name")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("类型", value: \MacNodeRow.kind) { (row: MacNodeRow) in
                TableCellContent {
                    Text(verbatim: row.kind)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .width(min: 80, ideal: 100, max: 140)
            .customizationID("kind")
            TableColumn("地址", value: \MacNodeRow.address) { (row: MacNodeRow) in
                TableCellContent {
                    Text(verbatim: row.address)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .width(min: 120, ideal: 180)
            .customizationID("address")
            TableColumn("延迟 ms", value: \MacNodeRow.delay) { (row: MacNodeRow) in
                TableCellContent {
                    MacDelayCell(latency: row.latency)
                }
            }
            // The last column takes what is left (no `max`), so no gap or trailing header divider follows it.
            .width(min: 60, ideal: 64)
            .customizationID("delay")
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: String.self) { ids in
            if ids.isEmpty {
                MacResetColumnsButton(stored: $columns)
            }
            menu(for: ids, in: group, routed: routed)
        } primaryAction: { ids in
            if ids.count == 1, let id = ids.first, !routed {
                setCurrent(id, in: group)
            }
        }
        .onDeleteCommand {
            requestDeletion(selection, in: group)
        }
        .accessibilityLabel("节点")
        .accessibilityIdentifier("proxies.list")
    }

    // MARK: Menus

    /// The context menu of the rows: the same actions as the inspector and the toolbar (X9).
    @ViewBuilder
    private func menu(for ids: Set<String>, in group: SubscriptionGroup, routed: Bool) -> some View {
        let nodes = group.library.nodes.filter { ids.contains($0.id) }
        if nodes.count == 1, let node = nodes.first {
            Button("设为当前") {
                setCurrent(node.id, in: group)
            }
            .disabled(routed || group.library.selectedID == node.id && tunnel.subscriptions.activeID == group.id)
            Button("测试延迟") {
                testLatency()
            }
            .disabled(testing)
            Button("选择最快节点") {
                pickFastest(group)
            }
            .disabled(testing || tunnel.pickingFastest || routed)
            Divider()
            Button("编辑…") {
                selection = [node.id]
                editingNode = node.id
                showsInspector = true
            }
            Button("节点体检…") {
                checking = MacEditingNode(groupID: group.id, node: node)
            }
            Button("复制分享链接") {
                share(node)
            }
            if group.library.removal(of: node.id) != nil {
                Divider()
                Button("删除节点…", role: .destructive) {
                    requestDeletion([node.id], in: group)
                }
            }
        } else if nodes.count > 1 {
            Button("测试延迟") {
                testLatency()
            }
            .disabled(testing)
            Divider()
            Button("删除 \(nodes.count) 个节点…", role: .destructive) {
                requestDeletion(ids, in: group)
            }
        } else {
            Button("测试延迟") {
                testLatency()
            }
            .disabled(testing)
            Button("更新订阅") {
                update(group)
            }
            .disabled(updating || !group.isUpdatable)
        }
    }

    /// The overflow menu of the subscription's own actions (X5); the destructive one is last, after a separator (D1).
    private func groupMenu(_ group: SubscriptionGroup) -> some View {
        Menu {
            Button {
                Task {
                    await tunnel.useSubscription(group.id)
                }
            } label: {
                Label("使用", systemImage: "checkmark.circle")
            }
            .disabled(tunnel.subscriptions.activeID == group.id || group.library.nodes.isEmpty)
            .accessibilityIdentifier("subscriptions.use")
            nodeActions(group)
            Button {
                update(group)
            } label: {
                Label("立即更新", systemImage: "arrow.clockwise")
            }
            .disabled(updating || !group.isUpdatable)
            .accessibilityIdentifier("subscriptions.update")
            // The same check as Settings › 隐私 › 检查配置 (清单 P11), where the nodes are.
            Button {
                notice = tunnel.checkConfiguration().items.map(\.message).joined(separator: "\n")
            } label: {
                Label("检查配置", systemImage: "checklist")
            }
            .accessibilityIdentifier("proxies.check_profile")
            if group.isUpdatable {
                Picker(selection: Binding(
                    get: { group.updateIntervalHours },
                    set: { tunnel.setUpdateInterval(group.id, hours: $0) }
                )) {
                    ForEach(UpdateInterval.choices(including: group.updateIntervalHours), id: \.self) { hours in
                        Text(UpdateInterval.label(hours)).tag(hours)
                    }
                } label: {
                    Label("自动更新", systemImage: "clock.arrow.circlepath")
                }
                .pickerStyle(.menu)
                .accessibilityIdentifier("subscriptions.interval")
            }
            Button {
                newName = group.name
                renaming = true
            } label: {
                Label("重命名", systemImage: "pencil")
            }
            .accessibilityIdentifier("subscriptions.rename")
            Divider()
            Picker(selection: sortChoice) {
                Text("订阅顺序").tag(MacNodeSort.original)
                Text("名称").tag(MacNodeSort.name)
                Text("延迟").tag(MacNodeSort.delay)
            } label: {
                Label("排序", systemImage: "arrow.up.arrow.down")
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("proxies.sort")
            Button {
                sortOrder = []
            } label: {
                Label("恢复订阅顺序", systemImage: "arrow.uturn.backward")
            }
            .disabled(sortOrder.isEmpty)
            MacResetColumnsButton(stored: $columns)
            Divider()
            nodeDeletion(group)
            Button(role: .destructive) {
                deletingGroup = true
            } label: {
                Label("删除订阅…", systemImage: "trash")
            }
            .accessibilityIdentifier("subscriptions.remove")
        } label: {
            Label("更多", systemImage: "ellipsis.circle")
                .labelStyle(.iconOnly)
        }
        .menuIndicator(.hidden)
        .help(Text("订阅组操作"))
        .accessibilityIdentifier("proxies.subscriptions")
    }

    /// The selected node's own actions in the 更多 menu (the inspector keeps only 设为当前).
    @ViewBuilder
    private func nodeActions(_ group: SubscriptionGroup) -> some View {
        let chosen = group.library.nodes.filter { selection.contains($0.id) }
        if chosen.count == 1, let node = chosen.first {
            Button("编辑…") {
                editingNode = node.id
                showsInspector = true
            }
            Button("节点体检…") {
                checking = MacEditingNode(groupID: group.id, node: node)
            }
            Button("复制分享链接") {
                share(node)
            }
            .accessibilityIdentifier("node.copy")
            Button("测试延迟") {
                testLatency()
            }
            .disabled(testing)
            .accessibilityIdentifier("proxies.test_one")
            Divider()
        }
    }

    /// 删除节点… of the selection, in the 更多 menu next to 删除订阅… (D1: the destructive items are last).
    @ViewBuilder
    private func nodeDeletion(_ group: SubscriptionGroup) -> some View {
        let chosen = group.library.nodes.filter { selection.contains($0.id) }
        if chosen.count == 1, let node = chosen.first {
            if group.library.removal(of: node.id) != nil {
                Button(role: .destructive) {
                    requestDeletion([node.id], in: group)
                } label: {
                    Label("删除节点…", systemImage: "trash")
                }
                .accessibilityIdentifier("node.remove")
            }
        } else if chosen.count > 1 {
            Button(role: .destructive) {
                requestDeletion(selection, in: group)
            } label: {
                Label("删除 \(chosen.count) 个节点…", systemImage: "trash")
            }
        }
    }

    // MARK: Actions

    private func setCurrent(_ id: String, in group: SubscriptionGroup) {
        Task {
            await tunnel.selectNode(id, inGroup: group.id)
        }
    }

    private func testLatency() {
        testing = true
        Task {
            await tunnel.testLatency()
            testing = false
        }
    }

    /// Tests the nodes the table shows (the search and the protocol filter narrow them), then switches to the fastest.
    private func pickFastest(_ group: SubscriptionGroup) {
        let ids: Set<String>? = NodeFilter(query, protocols: protocolFilter).isEmpty
            ? nil
            : Set(NodeFilter(query, protocols: protocolFilter).apply(group.library.nodes).map(\.id))
        testing = true
        Task {
            let outcome = await tunnel.pickFastest(inGroup: group.id, among: ids)
            testing = false
            notice = outcome.message
        }
    }

    private func update(_ group: SubscriptionGroup) {
        updating = true
        Task {
            _ = await tunnel.refreshSubscription(group.id)
            updating = false
        }
    }

    private func share(_ node: NativeImportReport.Node) {
        do {
            let link = try NativeNodeImporterFFI.shareLink(for: node)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(link, forType: .string)
            notice = String(localized: "已复制分享链接。链接含节点密码，请仅分享给可信任的人。")
        } catch let failure as NodeShareFailure {
            notice = failure.message
        } catch {
            notice = NodeShareFailure.unavailable.message
        }
    }

    /// Asks before deleting (D2): the chosen nodes that can go, with the nodes that connect through them.
    private func requestDeletion(_ ids: Set<String>, in group: SubscriptionGroup) {
        var library = group.library
        var chosen: [NativeImportReport.Node] = []
        var removed: [NativeImportReport.Node] = []
        for node in group.library.nodes where ids.contains(node.id) {
            guard library.node(id: node.id) != nil, let dependents = library.removal(of: node.id) else {
                continue
            }
            library = library.removingWithDependents(node.id)
            chosen.append(node)
            removed.append(node)
            removed.append(contentsOf: dependents)
        }
        guard !chosen.isEmpty else {
            if !ids.isEmpty {
                notice = String(localized: "这些节点无法删除：订阅的规则在用，或是最后一个节点。")
            }
            return
        }
        deletion = MacNodeDeletion(groupID: group.id, chosen: chosen, removed: removed)
    }

    private var deletionConfirmTitle: LocalizedStringKey {
        guard let pending = deletion, pending.hasDependents else { return "删除" }
        return "一并删除 \(pending.removed.count) 个节点"
    }

    private func perform(_ pending: MacNodeDeletion) {
        selection = []
        Task {
            for node in pending.chosen {
                await tunnel.deleteNode(node.id, inGroup: pending.groupID)
            }
        }
    }

    // MARK: Title, status bar

    private func subtitle(_ group: SubscriptionGroup) -> Text {
        if tunnel.updatingGroups.contains(group.id) {
            return Text("\(group.library.nodes.count) 个节点 · 正在更新")
        }
        return Text("\(group.library.nodes.count) 个节点 · 更新于 \(AgeText.coarse(since: group.library.updatedAt))前")
    }

    private func statusBar(_ group: SubscriptionGroup) -> some View {
        MacStatusBar {
            Text("已选 \(selection.count) 项")
            if let info = group.userInfo {
                if let used = info.used {
                    Text(verbatim: "·")
                    if let total = info.total, total > 0 {
                        Text("已用 \(SubscriptionGroupSummary.bytes(used)) / \(SubscriptionGroupSummary.bytes(total))")
                    } else {
                        Text("已用 \(SubscriptionGroupSummary.bytes(used))")
                    }
                }
                if let expire = info.expire {
                    Text(verbatim: "·")
                    Text("到期 \(expire, format: .dateTime.year().month().day())")
                }
            }
        }
    }

    // MARK: Inspector

    @ViewBuilder
    private func inspector(_ group: SubscriptionGroup, routed: Bool) -> some View {
        let chosen = group.library.nodes.filter { selection.contains($0.id) }
        if chosen.count == 1, let node = chosen.first {
            MacNodeInspector(
                node: node,
                group: group,
                latency: tunnel.latencies[TunnelController.latencyKey(group: group.id, node: node.id)],
                isCurrent: tunnel.subscriptions.activeID == group.id && !routed && group.library.selectedID == node.id,
                routed: routed,
                editing: Binding(
                    get: { editingNode == node.id },
                    set: { editingNode = $0 ? node.id : nil }
                ),
                setCurrent: { setCurrent(node.id, in: group) },
                save: { edited in
                    await tunnel.updateNode(edited, inGroup: group.id)
                }
            )
            .id(node.id)
        } else if chosen.count > 1 {
            Form {
                Section {
                    LabeledContent("已选", value: String(localized: "\(chosen.count) 个节点"))
                }
            }
            .formStyle(.grouped)
        } else {
            Form {
                Section {
                    SubscriptionGroupSummary(group: group, updating: tunnel.updatingGroups.contains(group.id))
                } header: {
                    Text(verbatim: group.name)
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        if tunnel.library?.routesByRules == true {
                            Text("按订阅规则分流，节点由策略组决定。可在“规则”页切换策略组或关闭规则。")
                        }
                        Text("延迟为经该节点请求 `http://www.gstatic.com/generate_204` 的耗时，5 秒无响应显示超时。")
                    }
                }
            }
            .formStyle(.grouped)
        }
    }
}

/// The selected node: its fields, 设为当前 and the policy groups that list it. Editing is in place; the other actions
/// are in the row's context menu and the 更多 menu.
private struct MacNodeInspector: View {
    let node: NativeImportReport.Node
    let group: SubscriptionGroup
    let latency: NodeLatency?
    let isCurrent: Bool
    let routed: Bool
    @Binding var editing: Bool
    let setCurrent: () -> Void
    let save: (NativeImportReport.Node) async -> Bool

    private var memberships: [NativeImportReport.Routing.Group] {
        (group.library.routing?.groups ?? []).filter { $0.members.contains(node.id) }
    }

    var body: some View {
        Form {
            if editing {
                MacNodeEditor(node: node, save: save) {
                    editing = false
                }
            } else {
                Section {
                    LabeledContent("名称") {
                        Text(verbatim: node.displayName)
                            .textSelection(.enabled)
                    }
                    LabeledContent("协议", value: ProtocolBadge.spokenName(for: node.protocol))
                    LabeledContent("地址") {
                        Text(verbatim: node.server)
                            .textSelection(.enabled)
                    }
                    LabeledContent("端口") {
                        Text(verbatim: String(node.port))
                            .monospacedDigit()
                    }
                    LabeledContent("延迟") {
                        latencyValue
                    }
                } footer: {
                    if routed {
                        Text("按订阅规则分流，节点由策略组决定。可在“规则”页切换策略组或关闭规则。")
                    } else if isCurrent {
                        Text("当前节点")
                    }
                }
                if !memberships.isEmpty {
                    Section("所属策略组") {
                        ForEach(memberships) { member in
                            Text(verbatim: member.id)
                        }
                    }
                }
                // The only action here; the rest are in the row's context menu and the toolbar's 更多 menu.
                Section {
                    Button("设为当前", action: setCurrent)
                        .disabled(isCurrent || routed)
                }
            }
        }
        .formStyle(.grouped)
        .accessibilityIdentifier("node-inspector")
    }

    @ViewBuilder
    private var latencyValue: some View {
        switch latency {
        case .none:
            Text(verbatim: "—")
                .foregroundStyle(.secondary)
        case .measuring:
            ProgressView()
                .controlSize(.small)
        case let .millis(value):
            Text("\(value) ms")
                .monospacedDigit()
        case .timeout:
            Text("超时")
        case .failed:
            Text("失败")
        case .unsupported:
            Text("不支持")
        }
    }
}

/// The edit fields of a node, in the inspector in place of its values: name, server and port; the credentials and the
/// transport keep the imported values.
private struct MacNodeEditor: View {
    let node: NativeImportReport.Node
    let save: (NativeImportReport.Node) async -> Bool
    let done: () -> Void
    @State private var name: String
    @State private var server: String
    @State private var port: String
    @State private var error: String?
    @State private var saving = false

    init(node: NativeImportReport.Node, save: @escaping (NativeImportReport.Node) async -> Bool, done: @escaping () -> Void) {
        self.node = node
        self.save = save
        self.done = done
        _name = State(initialValue: node.name)
        _server = State(initialValue: node.server)
        _port = State(initialValue: String(node.port))
    }

    var body: some View {
        Section {
            TextField("名称", text: $name)
                .accessibilityIdentifier("node.name")
            TextField("服务器", text: $server)
                .accessibilityIdentifier("node.server")
            TextField("端口", text: $port)
                .accessibilityIdentifier("node.port")
        } header: {
            Text(verbatim: ProtocolBadge.spokenName(for: node.protocol))
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                if let error {
                    Label(error, systemImage: "exclamationmark.circle.fill")
                }
                Text("密码、密钥和传输设置保持导入时的值。订阅更新后会恢复为订阅里的节点。")
            }
        }
        Section {
            Button("保存") {
                submit()
            }
            .buttonStyle(.borderedProminent)
            .keyboardShortcut(.defaultAction)
            .disabled(saving)
            .accessibilityIdentifier("action.save")
            Button("取消", action: done)
                .keyboardShortcut(.cancelAction)
        }
    }

    private func submit() {
        switch NodeEdit.apply(to: node, name: name, server: server, port: port) {
        case let .failure(failure):
            error = failure.message
        case let .success(edited):
            saving = true
            Task {
                let saved = await save(edited)
                saving = false
                if saved {
                    done()
                } else {
                    error = String(localized: "保存失败")
                }
            }
        }
    }
}

// MARK: - Policy groups

/// One policy group as a row of the table.
private struct MacPolicyRow: Identifiable {
    let group: NativeImportReport.Routing.Group
    /// The member the group uses now, as its name; nil for a group the engine picks for.
    let current: String?
    let latency: NodeLatency?

    var id: String { group.id }
    var name: String { group.id }
    var kind: String { group.isSelectable ? String(localized: "手动选择") : group.typeTitle }
    var currentName: String { current ?? "" }
    var delay: Int {
        if case let .millis(value)? = latency {
            return value
        }
        return Int.max
    }
}

/// 代理 › 策略组: the active subscription's policy groups; a manual group switches its node in the inspector, which
/// lists the candidates with a checkmark on the chosen one.
private struct MacPolicyGroupsPage: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var selection: Set<String> = []
    @State private var sortOrder: [KeyPathComparator<MacPolicyRow>] = []
    @AppStorage("mac.table.policyGroups.columns.v3") private var columns: Data?
    @State private var showsInspector = true
    @State private var inspectorFits = true
    @State private var testing = false
    /// Whether the running tunnel took the rules (`RoutingState`); nil while disconnected.
    @State private var routingState: RoutingState?

    var body: some View {
        Group {
            if let library = tunnel.library, let routing = library.routing {
                page(library, routing)
            } else {
                MacPlaceholderPage(
                    systemImage: "rectangle.3.group",
                    title: "策略组",
                    message: "导入带规则和策略组的订阅后，可在此按订阅规则分流并切换策略组。当前全部流量走所选节点。"
                )
            }
        }
        .task(id: tunnel.connection) {
            while !Task.isCancelled, tunnel.connection == .connected {
                routingState = await tunnel.routingState()
                try? await Task.sleep(for: .seconds(5))
            }
            routingState = nil
        }
    }

    private func name(of member: String, in library: NodeLibrary) -> String {
        switch member {
        case "DIRECT":
            return String(localized: "直连")
        case "REJECT":
            return String(localized: "拒绝")
        default:
            return library.displayName(ofMember: member)
        }
    }

    private func rows(_ library: NodeLibrary, _ routing: NativeImportReport.Routing) -> [MacPolicyRow] {
        let activeID = tunnel.subscriptions.activeID
        return routing.groups.map { group in
            let member = group.isSelectable ? library.selection(in: group) : nil
            var latency: NodeLatency?
            if let member, let activeID, library.node(id: member) != nil {
                latency = tunnel.latencies[TunnelController.latencyKey(group: activeID, node: member)]
            }
            return MacPolicyRow(group: group, current: member.map { name(of: $0, in: library) }, latency: latency)
        }
        .sorted(using: sortOrder)
    }

    /// The candidates of a manual group as a list: the group's member has a checkmark, as in System Settings.
    private func choices(_ group: NativeImportReport.Routing.Group, library: NodeLibrary) -> some View {
        let chosen = library.selection(in: group)
        return ForEach(group.members, id: \.self) { member in
            Button {
                Task {
                    await tunnel.selectMember(member, inGroup: group.id)
                }
            } label: {
                HStack {
                    Text(verbatim: name(of: member, in: library))
                    Spacer()
                    if member == chosen {
                        Image(systemName: "checkmark")
                            .fontWeight(.semibold)
                            .accessibilityHidden(true)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(member == chosen ? .isSelected : [])
        }
        .disabled(tunnel.mode != .rule)
    }

    private func page(_ library: NodeLibrary, _ routing: NativeImportReport.Routing) -> some View {
        Table(rows(library, routing), selection: $selection, sortOrder: $sortOrder, columnCustomization: macColumnCustomization($columns)) {
            TableColumn("组", value: \MacPolicyRow.name) { (row: MacPolicyRow) in
                TableCellContent {
                    Text(verbatim: row.name)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            .width(min: 100, ideal: 130)
            .customizationID("name")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("类型", value: \MacPolicyRow.kind) { (row: MacPolicyRow) in
                TableCellContent {
                    Text(verbatim: row.kind)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .width(min: 80, ideal: 100, max: 140)
            .customizationID("kind")
            TableColumn("当前节点", value: \MacPolicyRow.currentName) { (row: MacPolicyRow) in
                TableCellContent {
                    if row.group.isSelectable {
                        Text(verbatim: row.currentName)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    } else {
                        Text("\(row.group.displayMembers.count) 个成员")
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
            }
            .width(min: 120, ideal: 160)
            .customizationID("current")
            TableColumn("延迟 ms", value: \MacPolicyRow.delay) { (row: MacPolicyRow) in
                TableCellContent {
                    MacDelayCell(latency: row.latency)
                }
            }
            // The last column takes what is left (no `max`), so no gap or trailing header divider follows it.
            .width(min: 60, ideal: 64)
            .customizationID("delay")
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: String.self) { ids in
            if ids.isEmpty {
                MacResetColumnsButton(stored: $columns)
            }
            if ids.count == 1, let id = ids.first,
               let group = routing.groups.first(where: { $0.id == id }), group.isSelectable {
                Menu("切换节点") {
                    ForEach(group.members, id: \.self) { member in
                        Button(name(of: member, in: library)) {
                            Task {
                                await tunnel.selectMember(member, inGroup: group.id)
                            }
                        }
                    }
                }
                .disabled(tunnel.mode != .rule)
            }
            Button("测试延迟") {
                testLatency()
            }
            .disabled(testing)
        }
        .accessibilityLabel("策略组")
        .accessibilityIdentifier("proxies.groups")
        .macInspector(isPresented: $showsInspector, fits: $inspectorFits) {
            inspector(library, routing)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            MacStatusBar {
                Text("已选 \(selection.count) 项")
                Text(verbatim: "·")
                Text("\(routing.groups.count) 个策略组")
            }
        }
        .navigationSubtitle(Text("\(routing.groups.count) 个策略组"))
        .toolbar {
            ToolbarItemGroup {
                Picker("代理模式", selection: Binding(
                    get: { tunnel.mode },
                    set: { mode in
                        Task {
                            await tunnel.setMode(mode)
                        }
                    }
                )) {
                    Text("规则").tag(ProxyMode.rule)
                    Text("全局").tag(ProxyMode.global)
                    Text("直连").tag(ProxyMode.direct)
                }
                .pickerStyle(.menu)
                // The menu button shows the chosen item, so its own title is the label the audit asks for.
                .accessibilityLabel("代理模式")
                .accessibilityIdentifier("rules.routing_mode")
                Button {
                    testLatency()
                } label: {
                    Label("测试延迟", systemImage: "speedometer")
                }
                .disabled(testing)
                Menu {
                    MacResetColumnsButton(stored: $columns)
                } label: {
                    Label("更多", systemImage: "ellipsis.circle")
                        .labelStyle(.iconOnly)
                }
                .menuIndicator(.hidden)
                MacInspectorToggle(shown: $showsInspector, fits: inspectorFits)
            }
        }
        .macDetailsCommand(shown: $showsInspector)
        .focusedSceneValue(\.macPageCommands, MacPageCommands(testLatency: testing ? nil : { testLatency() }, resetColumns: { columns = nil }))
        .onAppear {
            #if DEBUG
            // Screenshots: the first group is selected, so the inspector lists its candidates.
            if TunnelController.isDemo, selection.isEmpty, let first = routing.groups.first {
                selection = [first.id]
            }
            #endif
        }
    }

    private func testLatency() {
        testing = true
        Task {
            await tunnel.testLatency()
            testing = false
        }
    }

    /// The candidates of the selected group; the group's own state when none is selected.
    @ViewBuilder
    private func inspector(_ library: NodeLibrary, _ routing: NativeImportReport.Routing) -> some View {
        if selection.count == 1, let id = selection.first, let group = routing.groups.first(where: { $0.id == id }) {
            Form {
                Section {
                    LabeledContent("类型", value: group.isSelectable ? String(localized: "手动选择") : group.typeTitle)
                    LabeledContent("成员", value: String(localized: "\(group.displayMembers.count) 个成员"))
                }
                Section {
                    if group.isSelectable {
                        choices(group, library: library)
                    } else {
                        ForEach(group.displayMembers, id: \.self) { member in
                            Text(verbatim: name(of: member, in: library))
                        }
                    }
                } header: {
                    Text("候选节点")
                } footer: {
                    if !group.isSelectable {
                        Text("自动选择和故障转移的组由内核按延迟和可用性挑选节点。")
                    }
                }
            }
            .formStyle(.grouped)
        } else {
            Form {
                Section {
                    Text(ProxyModeText.footer(tunnel.mode))
                        .foregroundStyle(.secondary)
                    // Why the running tunnel does not route by every rule (`RoutingState.notice`).
                    if tunnel.connection == .connected, let text = routingState?.notice {
                        Text(text)
                    }
                }
            }
            .formStyle(.grouped)
        }
    }
}

// MARK: - Rules

/// 规则: the sidebar's choice among 我的规则, 规则集, DNS and 规则工具, each full width.
struct MacRulesPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    var body: some View {
        switch state.rulesItem {
        case .mine:
            MacMyRulesPage(tunnel: tunnel)
        case .sets:
            MacRuleSetsPage(tunnel: tunnel)
        case .dns:
            DnsSettingsView(tunnel: tunnel)
        case .tools:
            MacRuleToolsPage(tunnel: tunnel)
        }
    }
}

/// 规则工具: the rule test while connected, the hit counts, then the GEOIP / IP-ASN data lists and the device names,
/// as grouped sections of one form (the shared views of the iOS page).
private struct MacRuleToolsPage: View {
    var tunnel: TunnelController

    var body: some View {
        Form {
            if tunnel.connection == .connected {
                RuleTestSection(tunnel: tunnel)
            }
            RuleHitsSection(tunnel: tunnel)
            DataListsSection(tunnel: tunnel)
            DeviceNamesSection(tunnel: tunnel)
        }
        .formStyle(.grouped)
        .navigationTitle("规则工具")
    }
}

/// One rule of the table: the user's own, or the subscription's.
private struct MacRuleRow: Identifiable {
    let id: String
    let mine: Bool
    let enabled: Bool
    let kind: String
    let value: String
    let policy: String

    var source: String { mine ? String(localized: "我的规则") : String(localized: "订阅") }

    /// A subscription rule line, `TYPE,value,policy[,option]`; `FINAL,policy` has no value.
    init(line: String, index: Int) {
        let fields = line.split(separator: ",", omittingEmptySubsequences: false).map {
            $0.trimmingCharacters(in: .whitespaces)
        }
        id = "subscription.\(index)"
        mine = false
        enabled = true
        kind = fields.first ?? ""
        if fields.count >= 3 {
            value = fields[1..<(fields.count - 1)].joined(separator: ",")
            policy = fields[fields.count - 1]
        } else {
            value = ""
            policy = fields.count == 2 ? fields[1] : ""
        }
    }

    init(rule: LocalRules.Rule) {
        id = "mine.\(rule.id.uuidString)"
        mine = true
        enabled = rule.enabled
        kind = rule.kind
        value = rule.value
        policy = rule.policy.rawValue
    }
}

/// 我的规则: the user's rules and the subscription's, one table in matching order; the rule text is edited in a sheet
/// from the toolbar.
private struct MacMyRulesPage: View {
    var tunnel: TunnelController
    @State private var selection: Set<String> = []
    @State private var sortOrder: [KeyPathComparator<MacRuleRow>] = []
    @AppStorage("mac.table.myRules.columns.v2") private var columns: Data?
    @State private var query = ""
    @State private var editing = false

    private var all: [MacRuleRow] {
        let mine: [MacRuleRow] = tunnel.localRules.rules.map { MacRuleRow(rule: $0) }
        let lines: [String] = tunnel.library?.routing?.rules ?? []
        var subscription: [MacRuleRow] = []
        for (offset, line) in lines.enumerated() {
            subscription.append(MacRuleRow(line: line, index: offset))
        }
        return mine + subscription
    }

    private var rows: [MacRuleRow] {
        let words = query.split(whereSeparator: \.isWhitespace)
        let shown = words.isEmpty ? all : all.filter { (row: MacRuleRow) -> Bool in
            let fields: [String] = [row.kind, row.value, row.policy]
            return words.allSatisfy { (word: Substring) -> Bool in
                fields.contains { (field: String) -> Bool in field.localizedCaseInsensitiveContains(word) }
            }
        }
        return shown.sorted(using: sortOrder)
    }

    var body: some View {
        Table(rows, selection: $selection, sortOrder: $sortOrder, columnCustomization: macColumnCustomization($columns)) {
            TableColumn("类型", value: \MacRuleRow.kind) { (row: MacRuleRow) in
                TableCellContent {
                    Text(verbatim: row.kind)
                        .foregroundStyle(row.enabled ? .primary : .secondary)
                        .lineLimit(1)
                }
            }
            .width(min: 80, ideal: 110)
            .customizationID("kind")
            TableColumn("内容", value: \MacRuleRow.value) { (row: MacRuleRow) in
                TableCellContent {
                    Text(verbatim: row.value)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                        // A rule without a value (FINAL) draws no text; the cell still says so.
                        .accessibilityLabel(row.value.isEmpty ? Text("无") : Text(verbatim: row.value))
                }
            }
            .width(min: 140, ideal: 200)
            .customizationID("value")
            TableColumn("策略", value: \MacRuleRow.policy) { (row: MacRuleRow) in
                TableCellContent {
                    Text(verbatim: row.policy)
                        .lineLimit(1)
                }
            }
            .width(min: 70, ideal: 90)
            .customizationID("policy")
            TableColumn("来源", value: \MacRuleRow.source) { (row: MacRuleRow) in
                TableCellContent {
                    Text(verbatim: row.source)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .width(min: 60, ideal: 80)
            .customizationID("source")
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: String.self) { ids in
            if ids.isEmpty {
                MacResetColumnsButton(stored: $columns)
            }
            if let row = rows.first(where: { ids.contains($0.id) }) {
                Button("复制") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(
                        [row.kind, row.value, row.policy].filter { !$0.isEmpty }.joined(separator: ","),
                        forType: .string
                    )
                }
            }
            if ids.contains(where: { $0.hasPrefix("mine.") }) {
                Button("编辑规则文本…") {
                    editing = true
                }
            }
        }
        .accessibilityLabel("规则")
        .safeAreaInset(edge: .bottom, spacing: 0) {
            MacStatusBar {
                Text("已选 \(selection.count) 项")
                Text(verbatim: "·")
                Text("\(all.count) 条规则")
            }
        }
        .searchable(text: $query, prompt: Text("筛选规则"))
        .navigationSubtitle(Text("\(tunnel.localRules.rules.count) 条规则"))
        .toolbar {
            ToolbarItem {
                Button {
                    editing = true
                } label: {
                    Label("编辑规则文本…", systemImage: "square.and.pencil")
                }
                .help(Text("编辑规则文本…"))
            }
            ToolbarItem {
                Menu {
                    MacResetColumnsButton(stored: $columns)
                } label: {
                    Label("更多", systemImage: "ellipsis.circle")
                        .labelStyle(.iconOnly)
                }
                .menuIndicator(.hidden)
            }
        }
        .focusedSceneValue(\.macPageCommands, MacPageCommands(editRules: { editing = true }, resetColumns: { columns = nil }))
        .sheet(isPresented: $editing) {
            NavigationStack {
                // Its own 完成 asks before dropping changes.
                RuleTextEditorView(tunnel: tunnel)
            }
            .frame(minWidth: 620, minHeight: 460)
            .brandSheet()
        }
    }
}

/// One rule set the subscription's rules name, as a row of the table.
private struct MacRuleSetRow: Identifiable {
    enum Note {
        case loaded
        case builtIn
        /// No source gives the set: the rules that name it are left out or never match.
        case missing
        case failed(String)
    }

    let name: String
    let url: String?
    /// Entries the engine loaded; nil before it reports.
    let entries: Int?
    let updatedAt: Date?
    let note: Note
    let skipped: Int
    let skippedSummary: String

    var id: String { name }
    var host: String { url.map(SubscriptionLink.displayHost) ?? "" }
    var entryCount: Int { entries ?? -1 }
    var updatedKey: Double { updatedAt?.timeIntervalSince1970 ?? 0 }
}

/// 规则集: the rule sets the active subscription's rules use, as a table with what the engine loaded; the selected
/// set in the inspector, 立即更新规则集 and 规则测试… in the toolbar.
private struct MacRuleSetsPage: View {
    var tunnel: TunnelController
    @State private var selection: Set<String> = []
    @State private var sortOrder: [KeyPathComparator<MacRuleSetRow>] = []
    @AppStorage("mac.table.ruleSets.columns.v2") private var columns: Data?
    @State private var showsInspector = true
    @State private var inspectorFits = true
    @State private var status: [String: RuntimeControl.RuleSets.Status] = [:]
    @State private var updating = false
    @State private var testingRoute = false
    @State private var editingData = false
    @Environment(\.brand) private var brand

    private var routing: NativeImportReport.Routing? {
        tunnel.library?.routing
    }

    private var rows: [MacRuleSetRow] {
        guard let routing else {
            return []
        }
        let names: [String] = RuleSetCatalog.referencedNames(in: routing.rules)
        let built: [MacRuleSetRow] = names.map { (name: String) -> MacRuleSetRow in
            let loaded = status[name]
            // The user's data lists replace the subscription's and the built-in set of their name.
            let added = tunnel.localRules.dataSources.first { $0.name == name }.map { EmbeddedRuntimeConfig.RuleSet(url: $0.url) }
            let source = added ?? routing.ruleSets?[name] ?? RuleSetCatalog.known[name]
            var note = MacRuleSetRow.Note.loaded
            if source == nil {
                note = RuleSetCatalog.builtIn.contains(name) ? .builtIn : .missing
            } else if let error = loaded?.lastError {
                note = .failed(error)
            }
            var entries = loaded?.entries
            var updatedAt = loaded?.updatedAt
            #if DEBUG
            // Screenshots: the demo engine reports nothing, so a loaded set gets fixed counts and ages off the demo clock.
            if TunnelController.isDemo, loaded == nil, case .loaded = note {
                let seed = name.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) % 9973 }
                entries = 120 + seed % 4800
                updatedAt = TunnelController.demoClock.addingTimeInterval(-Double(3600 * (2 + seed % 20)))
            }
            #endif
            return MacRuleSetRow(
                name: name,
                url: source?.url,
                entries: entries,
                updatedAt: updatedAt,
                note: note,
                skipped: loaded?.skippedCount ?? 0,
                skippedSummary: loaded?.skippedSummary ?? ""
            )
        }
        return built.sorted(using: sortOrder)
    }

    var body: some View {
        let shown = rows
        return table(shown)
            .accessibilityIdentifier("rules.rule_sets")
            .overlay {
                if shown.isEmpty {
                    MacPlaceholderPage(
                        systemImage: "tray.full",
                        title: "暂无规则集",
                        message: "订阅的规则使用规则集后，在此显示内核加载的状态。订阅无对应规则集时，GEOIP,CN 和 GEOSITE,cn 使用公开列表，由内核每天直连下载一次。"
                    )
                }
            }
            .macInspector(isPresented: $showsInspector, fits: $inspectorFits) {
                inspector(shown)
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                MacStatusBar {
                    Text("已选 \(selection.count) 项")
                    Text(verbatim: "·")
                    Text("\(routing?.rules.count ?? 0) 条规则")
                    Text(verbatim: "·")
                    Text("\(shown.count) 个规则集")
                }
            }
            .navigationSubtitle(Text("\(shown.count) 个规则集"))
            .toolbar {
                ToolbarItemGroup {
                    Button {
                        updateAll()
                    } label: {
                        Label("立即更新规则集", systemImage: "arrow.clockwise")
                    }
                    .disabled(updating || shown.isEmpty || tunnel.connection != .connected)
                    .accessibilityIdentifier("rules.rule_sets_update")
                    Button {
                        testingRoute = true
                    } label: {
                        Label("规则测试…", systemImage: "point.topleft.down.to.point.bottomright.curvepath")
                    }
                    .disabled(tunnel.connection != .connected)
                    Menu {
                        Button("GeoIP 数据与设备名…") {
                            editingData = true
                        }
                        Divider()
                        MacResetColumnsButton(stored: $columns)
                    } label: {
                        Label("更多", systemImage: "ellipsis.circle")
                            .labelStyle(.iconOnly)
                    }
                    .menuIndicator(.hidden)
                    MacInspectorToggle(shown: $showsInspector, fits: inspectorFits)
                }
            }
            .macDetailsCommand(shown: $showsInspector)
            .focusedSceneValue(\.macPageCommands, MacPageCommands(resetColumns: { columns = nil }))
            .task(id: tunnel.connection) {
                await load()
            }
            .onAppear {
                #if DEBUG
                // Screenshots: the first set is selected, so the inspector shows it (`-AnixOpsDemo YES`).
                if TunnelController.isDemo, selection.isEmpty, let first = shown.first {
                    selection = [first.id]
                }
                #endif
            }
            .sheet(isPresented: $testingRoute) {
                NavigationStack {
                    Form {
                        RuleTestSection(tunnel: tunnel)
                        RuleHitsSection(tunnel: tunnel)
                    }
                    .formStyle(.grouped)
                    .navigationTitle("规则测试")
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("完成") {
                                testingRoute = false
                            }
                        }
                    }
                }
                .frame(minWidth: 520, minHeight: 520)
                .brandSheet()
                .environment(\.brand, brand)
            }
            .sheet(isPresented: $editingData) {
                NavigationStack {
                    Form {
                        DataListsSection(tunnel: tunnel)
                        DeviceNamesSection(tunnel: tunnel)
                    }
                    .formStyle(.grouped)
                    .navigationTitle("GeoIP 数据与设备名")
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("完成") {
                                editingData = false
                            }
                        }
                    }
                }
                .frame(minWidth: 520, minHeight: 520)
                .brandSheet()
                .environment(\.brand, brand)
            }
    }

    private func table(_ shown: [MacRuleSetRow]) -> some View {
        Table(shown, selection: $selection, sortOrder: $sortOrder, columnCustomization: macColumnCustomization($columns)) {
            TableColumn("名称", value: \MacRuleSetRow.name) { (row: MacRuleSetRow) in
                TableCellContent {
                    Text(verbatim: row.name)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            .width(min: 80, ideal: 110)
            .customizationID("name")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("来源", value: \MacRuleSetRow.host) { (row: MacRuleSetRow) in
                TableCellContent {
                    Text(verbatim: row.host)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .width(min: 100, ideal: 140)
            .customizationID("source")
            TableColumn("条目", value: \MacRuleSetRow.entryCount) { (row: MacRuleSetRow) in
                TableCellContent {
                    Text(verbatim: row.entries.map { "\($0)" } ?? "")
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(min: 50, ideal: 56, max: 80)
            .customizationID("entries")
            TableColumn("更新于", value: \MacRuleSetRow.updatedKey) { (row: MacRuleSetRow) in
                TableCellContent {
                    updated(row)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .width(min: 72, ideal: 84)
            .customizationID("updated")
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: String.self) { ids in
            if ids.isEmpty {
                MacResetColumnsButton(stored: $columns)
            } else {
                Button("复制") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(
                        shown.filter { ids.contains($0.id) }.map(\.name).joined(separator: "\n"),
                        forType: .string
                    )
                }
            }
            Button("立即更新规则集") {
                updateAll()
            }
            .disabled(updating || tunnel.connection != .connected)
        }
        .accessibilityLabel("规则集")
    }

    @ViewBuilder
    private func updated(_ row: MacRuleSetRow) -> some View {
        switch row.note {
        case .builtIn:
            Text("内置")
        case .missing:
            Text("缺失")
        case .failed:
            Text("下载失败")
        case .loaded:
            if let date = row.updatedAt {
                Text("\(AgeText.coarse(since: date, now: LiveClock.now))前")
            } else {
                Text(verbatim: "")
            }
        }
    }

    // MARK: Inspector

    @ViewBuilder
    private func inspector(_ shown: [MacRuleSetRow]) -> some View {
        if selection.count == 1, let id = selection.first, let row = shown.first(where: { $0.id == id }) {
            Form {
                Section {
                    LabeledContent("名称") {
                        Text(verbatim: row.name)
                            .textSelection(.enabled)
                    }
                    if let url = row.url {
                        LabeledContent("来源") {
                            Text(verbatim: url)
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .textSelection(.enabled)
                        }
                    }
                    if let entries = row.entries {
                        LabeledContent("条目", value: "\(entries)")
                    }
                    if let date = row.updatedAt {
                        LabeledContent("更新于") {
                            Text("\(AgeText.coarse(since: date, now: LiveClock.now))前")
                        }
                    }
                    LabeledContent("状态") {
                        switch row.note {
                        case .loaded:
                            Text("已加载")
                        case .builtIn:
                            Text("内置")
                        case .missing:
                            Text("缺失")
                        case .failed:
                            Text("下载失败")
                        }
                    }
                } footer: {
                    note(row)
                }
            }
            .formStyle(.grouped)
            .id(row.id)
        } else {
            Form {
                Section {
                    Text("订阅无对应规则集时，GEOIP,CN 和 GEOSITE,cn 使用公开列表，由内核每天直连下载一次。")
                        .foregroundStyle(.secondary)
                }
                if let library = tunnel.library, let routing = library.routing {
                    if RuleSetCatalog.hasProcessRules(routing.rules) {
                        Section {
                            Label("订阅含 PROCESS-NAME 规则，iOS 和 macOS 不支持，规则不生效。", systemImage: "exclamationmark.triangle")
                        }
                    }
                    if RuleSetCatalog.hasRules(of: "CELLULAR-RADIO", in: routing.rules) {
                        Section {
                            Label("订阅含 CELLULAR-RADIO 规则，Mac 不支持，规则不生效。", systemImage: "exclamationmark.triangle")
                        }
                    }
                    if !library.routingWarnings.isEmpty {
                        Section {
                            ForEach(Array(library.routingWarnings.enumerated()), id: \.offset) { index, warning in
                                Text(verbatim: warning)
                                    .textSelection(.enabled)
                                    .accessibilityID(index == 0 ? "rules.import_warnings" : nil)
                            }
                        } header: {
                            Text("导入时跳过的规则")
                        } footer: {
                            Text("这些规则在导入订阅时没有导入，不会生效。")
                        }
                    }
                }
            }
            .formStyle(.grouped)
        }
    }

    /// What is wrong with, or special about, the selected set.
    @ViewBuilder
    private func note(_ row: MacRuleSetRow) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            switch row.note {
            case .builtIn:
                Text("内置：本机和局域网地址")
            case .missing:
                if row.name.hasPrefix("geoip-") || row.name.hasPrefix("asn-") {
                    Text("没有这份数据，相关规则不会命中。可以在“GeoIP 与 ASN 数据”里按 URL 添加列表。")
                } else {
                    Text("订阅没有提供这个规则集，已跳过相关规则")
                }
            case let .failed(error):
                Text("上次下载失败：\(error)")
            case .loaded:
                EmptyView()
            }
            if row.skipped > 0 {
                Text("列表里有 \(row.skipped) 条规则不支持，已跳过：\(row.skippedSummary)")
            }
        }
    }

    // MARK: Actions

    private func updateAll() {
        updating = true
        Task {
            _ = await tunnel.control(.updateRuleSets)
            // Downloads run in the engine; read the result back after a moment.
            try? await Task.sleep(for: .seconds(3))
            await load()
            updating = false
        }
    }

    private func load() async {
        guard let answer = RuntimeControl.decode(RuntimeControl.RuleSets.self, from: await tunnel.control(.ruleSets)) else {
            status = [:]
            return
        }
        status = Dictionary(answer.ruleSets.map { ($0.name, $0) }) { first, _ in first }
    }
}
