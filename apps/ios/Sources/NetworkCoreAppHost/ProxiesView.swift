import NetworkCoreBridge
import SwiftUI

/// The segments of the proxies page: 节点 and 策略组.
enum ProxiesSegment: Hashable {
    case nodes
    case groups

    /// The segment at launch: `-AnixOpsSubpage groups` on the proxies page, or on the rules page, where the policy
    /// groups used to be (debug builds only).
    static var launch: ProxiesSegment {
        #if DEBUG
        let defaults = UserDefaults.standard
        let section = defaults.string(forKey: "AnixOpsSection")
        let groups = defaults.string(forKey: "AnixOpsSubpage") == "groups"
        return groups && (section == "proxies" || section == "rules") ? .groups : .nodes
        #else
        .nodes
        #endif
    }
}

/// Proxies: every subscription group with its nodes, traffic, expiry and update
/// settings, or the single saved node; delay tests and switching across groups. The policy groups are the second
/// segment.
struct ProxiesView: View {
    var tunnel: TunnelController
    @Binding var importing: Bool
    /// Pushed from another page (debug mode's exit settings) instead of being a tab's root.
    var embedded = false
    /// The segment chosen from outside (the overview's node picker); nil when the page keeps its own.
    var segment: Binding<ProxiesSegment>?
    @State private var ownSegment = ProxiesSegment.nodes
    @Environment(\.brand) private var brand
    @State private var testing = false
    @State private var collapsed: Set<String> = []
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var renaming: SubscriptionGroup?
    @State private var newName = ""
    @State private var deleting: SubscriptionGroup?
    @State private var query = ""
    @State private var protocolFilter: Set<String> = []
    @State private var fastestResult: String?
    /// What 检查配置 found, one line each, until the alert is dismissed.
    @State private var configCheckText: String?
    @AppStorage("proxies.sort") private var sort = NodeSort.original
    @State private var editing: EditingNode?
    @State private var checking: EditingNode?
    @State private var sharing: SharedNode?
    @State private var shareFailure: String?
    /// A node deletion that takes the nodes connecting through it along, until the user confirms.
    @State private var deletingNode: PendingNodeDeletion?

    var body: some View {
        NavigationContainer(embedded: embedded) {
            page
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("代理")
            .toolbar {
                if shownSegment == .nodes, !tunnel.subscriptions.groups.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            testing = true
                            Task {
                                await tunnel.testLatency()
                                testing = false
                            }
                        } label: {
                            Image(systemName: "speedometer")
                        }
                        .disabled(testing)
                        .accessibilityLabel("测试延迟")
                        .accessibilityIdentifier("proxies.test")
                    }
                }
                if shownSegment == .nodes, let current = tunnel.subscriptions.active {
                    ToolbarItem(placement: .topBarLeading) {
                        Button {
                            Task {
                                await tunnel.refreshSubscription(current.id)
                            }
                        } label: {
                            Image(systemName: "arrow.clockwise")
                        }
                        .disabled(!current.isUpdatable || tunnel.updatingGroups.contains(current.id))
                        // The same name and icon as 立即更新 in the subscription's menu.
                        .accessibilityLabel("立即更新")
                        .accessibilityIdentifier("proxies.update_current")
                    }
                }
                if shownSegment == .nodes, !tunnel.subscriptions.groups.isEmpty {
                    ToolbarItem(placement: .topBarLeading) {
                        Menu {
                            // A submenu of its own: the control of the choice is a button the gate can find and press.
                            Menu {
                                Picker("排序", selection: $sort) {
                                    Text("订阅顺序").tag(NodeSort.original)
                                    Text("按名称").tag(NodeSort.name)
                                    Text("按延迟").tag(NodeSort.latency)
                                }
                            } label: {
                                Label("排序", systemImage: "arrow.up.arrow.down")
                            }
                            .accessibilityIdentifier("proxies.sort")
                            ProtocolFilterMenu(protocols: availableProtocols, selected: $protocolFilter)
                            Divider()
                            Button {
                                pickFastest()
                            } label: {
                                Label("选择最快节点", systemImage: "bolt")
                            }
                            .disabled(tunnel.pickingFastest || testing || fastestGroup == nil)
                            .accessibilityIdentifier("proxies.select_fastest")
                            // The same check as 设置 › 高级 › 检查配置 (清单 P11), where the list of nodes is.
                            Button {
                                configCheckText = tunnel.checkConfiguration().items.map(\.message).joined(separator: "\n")
                            } label: {
                                Label("检查配置", systemImage: "checklist")
                            }
                            .accessibilityIdentifier("proxies.check_profile")
                        } label: {
                            Image(systemName: "arrow.up.arrow.down")
                        }
                        .accessibilityLabel("排序与筛选")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        importing = true
                    } label: {
                        Image(systemName: "plus")
                    }
                    .accessibilityLabel("导入节点")
                    .accessibilityIdentifier("proxies.import")
                }
            }
            .brandBars(brand)
            .alert("重命名订阅组", isPresented: Binding(
                get: { renaming != nil },
                set: { if !$0 { renaming = nil } }
            )) {
                TextField("名称", text: $newName)
                Button("取消", role: .cancel) {
                    renaming = nil
                }
                Button("保存") {
                    if let group = renaming {
                        tunnel.renameSubscription(group.id, to: newName)
                    }
                    renaming = nil
                }
            }
            .alert(fastestResult ?? "", isPresented: Binding(get: { fastestResult != nil }, set: { if !$0 { fastestResult = nil } })) {
                Button("好", role: .cancel) {}
            }
            .alert("检查配置", isPresented: Binding(get: { configCheckText != nil }, set: { if !$0 { configCheckText = nil } })) {
                Button("好", role: .cancel) {}
            } message: {
                Text(verbatim: configCheckText ?? "")
            }
            .sheet(item: $sharing) { item in
                QRShareSheet(title: item.title, link: item.link)
                    .brandSheet()
                    .environment(\.brand, brand)
            }
            .alert("无法分享", isPresented: Binding(get: { shareFailure != nil }, set: { if !$0 { shareFailure = nil } })) {
                Button("好", role: .cancel) {}
            } message: {
                Text(shareFailure ?? "")
            }
            .sheet(item: $editing) { item in
                NodeEditSheet(node: item.node) { edited in
                    await tunnel.updateNode(edited, inGroup: item.groupID)
                }
                .brandSheet()
                .environment(\.brand, brand)
            }
            .sheet(item: $checking) { item in
                NodeCheckupSheet(node: item.node) { throughput in
                    await tunnel.checkup(item.node.id, inGroup: item.groupID, throughput: throughput)
                }
                .brandSheet()
                .environment(\.brand, brand)
            }
            .confirmationDialog(
                "删除订阅组“\(deleting?.name ?? "")”？",
                isPresented: Binding(
                    get: { deleting != nil },
                    set: { if !$0 { deleting = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("删除", role: .destructive) {
                    if let group = deleting {
                        Task {
                            await tunnel.deleteSubscription(group.id)
                        }
                    }
                    deleting = nil
                }
            } message: {
                Text("会删除这个订阅组的全部节点。正在使用它时，会切换到下一个订阅组。")
            }
            .confirmationDialog(
                "删除节点“\(deletingNode?.node.displayName ?? "")”？",
                isPresented: Binding(
                    get: { deletingNode != nil },
                    set: { if !$0 { deletingNode = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("一并删除 \((deletingNode?.dependents.count ?? 0) + 1) 个节点", role: .destructive) {
                    if let pending = deletingNode {
                        Task {
                            await tunnel.deleteNode(pending.node.id, inGroup: pending.groupID)
                        }
                    }
                    deletingNode = nil
                }
            } message: {
                Text("“\(deletingNode?.dependentNames ?? "")”经由这个节点连接，删除后无法使用，会一并删除。")
            }
        }
    }

    private var selectedSegment: Binding<ProxiesSegment> {
        segment ?? $ownSegment
    }

    /// Without a node there is nothing to segment: the page is the import prompt.
    private var hasPage: Bool {
        !tunnel.subscriptions.groups.isEmpty || tunnel.nodeName != nil
    }

    private var shownSegment: ProxiesSegment {
        hasPage ? selectedSegment.wrappedValue : .nodes
    }

    @ViewBuilder
    private var page: some View {
        if hasPage {
            content.topControlBar(brand) {
                segmentPicker.background(brand.bg)
            }
        } else {
            empty
        }
    }

    @ViewBuilder
    private var content: some View {
        if shownSegment == .groups {
            PolicyGroupsList(tunnel: tunnel)
        } else if !tunnel.subscriptions.groups.isEmpty {
            groupList
        } else if let name = tunnel.nodeName {
            singleNode(name)
        }
    }

    private var segmentPicker: some View {
        Picker("视图", selection: selectedSegment) {
            Text("节点").tag(ProxiesSegment.nodes)
            Text("策略组").tag(ProxiesSegment.groups)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .uiGeometry(role: .other, name: "segment-proxies")
    }

    private var groupList: some View {
        List {
            if tunnel.subscriptions.activeID == nil, let name = tunnel.nodeName {
                Section {
                    singleNodeRow(name)
                        .listRowBackground(brand.surface)
                } header: {
                    Text("当前节点")
                        .brandChromeText()
                }
            }
            ForEach(tunnel.subscriptions.groups) { group in
                let nodes = shownNodes(group)
                if filter.isEmpty || !nodes.isEmpty {
                    groupSection(group, nodes: nodes)
                }
            }
            Section {
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    if tunnel.library?.routesByRules == true {
                        Text("按订阅规则分流，节点由策略组决定。可在“策略组”中切换成员，或在“规则”页关闭规则。")
                            .brandChromeText()
                    }
                    Text("下拉更新全部订阅。延迟为经该节点访问 `http://www.gstatic.com/generate_204` 的耗时，超过 5 秒显示超时。")
                        .brandChromeText()
                }
            }
        }
        .scrollContentBackground(.hidden)
        .accessibilityIdentifier("proxies.list")
        .searchable(text: $query, prompt: Text("筛选节点，/正则/ 匹配名称"))
        .refreshable {
            await tunnel.refreshAllSubscriptions()
        }
    }

    @ViewBuilder
    private func groupSection(_ group: SubscriptionGroup, nodes: [NativeImportReport.Node]) -> some View {
        let isActive = tunnel.subscriptions.activeID == group.id
        let routed = isActive && group.library.routesByRules
        Section {
            SubscriptionGroupSummary(group: group, updating: tunnel.updatingGroups.contains(group.id))
                .listRowBackground(brand.surface)
            if !collapsed.contains(group.id) || !filter.isEmpty {
                ForEach(nodes) { node in
                    HStack(spacing: 4) {
                        Button {
                            guard !routed else {
                                return
                            }
                            Task {
                                await tunnel.selectNode(node.id, inGroup: group.id)
                            }
                        } label: {
                            row(
                                node,
                                latency: tunnel.latencies[TunnelController.latencyKey(group: group.id, node: node.id)],
                                selected: isActive && !routed && node.id == group.library.selectedID
                            )
                        }
                        .buttonStyle(.plain)
                        // Not `.disabled`: nodes the rules pick stay editable from the menu and swipe actions.
                        .opacity(routed ? 0.6 : 1)
                        // The node's actions open where the button is tapped, not only on a long press.
                        // The gate's identifiers sit on the first node of the subscription in use, so they stay unique.
                        let named = isActive && node.id == nodes.first?.id
                        Menu {
                            nodeMenu(node, in: group, named: named)
                        } label: {
                            Image(systemName: "ellipsis")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(brand.text2)
                                .frame(width: 32, height: 32)
                                .contentShape(Rectangle())
                        }
                        .menuOrder(.fixed)
                        .accessibilityLabel(Text("\(node.displayName) 的操作"))
                        .accessibilityID(named ? "proxies.node_menu" : nil)
                    }
                    .listRowBackground(brand.surface)
                    .contextMenu {
                        nodeMenu(node, in: group)
                    }
                    #if os(iOS)
                    .swipeActions(edge: .trailing) {
                        Button {
                            editing = EditingNode(groupID: group.id, node: node)
                        } label: {
                            Label("编辑", systemImage: "pencil")
                        }
                    }
                    #endif
                }
            }
        } header: {
            HStack(spacing: 8) {
                Button {
                    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) {
                        if collapsed.contains(group.id) {
                            collapsed.remove(group.id)
                        } else {
                            collapsed.insert(group.id)
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: collapsed.contains(group.id) ? "chevron.right" : "chevron.down")
                            .font(.caption.weight(.semibold))
                        Text(verbatim: group.name)
                            .lineLimit(1)
                        if isActive {
                            Text("使用中")
                                .font(.caption2.weight(.semibold))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(brand.soft, in: Capsule())
                        }
                    }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(collapsed.contains(group.id) ? "展开 \(group.name)" : "收起 \(group.name)")
                Spacer()
                groupMenu(group)
            }
        }
    }

    private var filter: NodeFilter {
        NodeFilter(query, protocols: protocolFilter)
    }

    /// The protocols of every subscription's nodes, for the protocol filter.
    private var availableProtocols: [String] {
        NodeProtocols.available(in: tunnel.subscriptions.groups.flatMap(\.library.nodes))
    }

    /// The subscription 选择最快节点 works on: the active one, or the only one.
    private var fastestGroup: SubscriptionGroup? {
        let groups = tunnel.subscriptions.groups
        return groups.first { $0.id == tunnel.subscriptions.activeID } ?? (groups.count == 1 ? groups.first : nil)
    }

    /// Tests the nodes the list shows for the active subscription (the protocol filter and the search narrow
    /// them), then switches to the fastest.
    private func pickFastest() {
        guard let group = fastestGroup else {
            return
        }
        let ids = filter.isEmpty ? nil : Set(shownNodes(group).map(\.id))
        testing = true
        Task {
            let outcome = await tunnel.pickFastest(inGroup: group.id, among: ids)
            testing = false
            fastestResult = outcome.message
        }
    }

    /// A group's nodes in the chosen order, narrowed by the search box.
    private func shownNodes(_ group: SubscriptionGroup) -> [NativeImportReport.Node] {
        let sorted = sort.sorted(group.library.nodes) { node in
            if case let .millis(value)? = tunnel.latencies[TunnelController.latencyKey(group: group.id, node: node.id)] {
                return value
            }
            return nil
        }
        return filter.apply(sorted)
    }

    @ViewBuilder
    private func nodeMenu(_ node: NativeImportReport.Node, in group: SubscriptionGroup, named: Bool = false) -> some View {
        Button {
            Task {
                await tunnel.testLatency(groupID: group.id, nodeIDs: [node.id])
            }
        } label: {
            Label("测试延迟", systemImage: "speedometer")
        }
        .disabled(tunnel.latencies[TunnelController.latencyKey(group: group.id, node: node.id)] == .measuring)
        .accessibilityID(named ? "proxies.test_one" : nil)
        Button {
            editing = EditingNode(groupID: group.id, node: node)
        } label: {
            Label("编辑", systemImage: "pencil")
        }
        Button {
            checking = EditingNode(groupID: group.id, node: node)
        } label: {
            Label("节点体检", systemImage: "stethoscope")
        }
        Button {
            share(node)
        } label: {
            Label("分享节点", systemImage: "qrcode")
        }
        if let dependents = group.library.removal(of: node.id) {
            Button(role: .destructive) {
                if dependents.isEmpty {
                    Task {
                        await tunnel.deleteNode(node.id, inGroup: group.id)
                    }
                } else {
                    deletingNode = PendingNodeDeletion(groupID: group.id, node: node, dependents: dependents)
                }
            } label: {
                Label("删除节点", systemImage: "trash")
            }
            .accessibilityIdentifier("node.remove")
        }
    }

    private func share(_ node: NativeImportReport.Node) {
        do {
            sharing = SharedNode(title: node.displayName, link: try NativeNodeImporterFFI.shareLink(for: node))
        } catch let failure as NodeShareFailure {
            shareFailure = failure.message
        } catch {
            shareFailure = NodeShareFailure.unavailable.message
        }
    }

    private func groupMenu(_ group: SubscriptionGroup) -> some View {
        SubscriptionGroupMenu(tunnel: tunnel, group: group, named: tunnel.subscriptions.activeID == group.id) {
            newName = group.name
            renaming = group
        } delete: {
            deleting = group
        }
    }

    private func row(_ node: NativeImportReport.Node, latency result: NodeLatency?, selected: Bool) -> some View {
        HStack(spacing: 12) {
            ProtocolBadge(outboundKind: node.protocol)
            VStack(alignment: .leading, spacing: 2) {
                Text(node.name.isEmpty ? ImportPreview.mask(node.server) : node.name)
                    .font(.body.weight(selected ? .semibold : .regular))
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                Text(ProtocolBadge.spokenName(for: node.protocol))
                    .font(.footnote)
                    .foregroundStyle(brand.text2)
            }
            Spacer()
            NodeLatencyText(result: result)
            if selected {
                Circle()
                    .fill(Brand.amber)
                    .frame(width: 8, height: 8)
                    .accessibilityLabel("当前节点")
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }

    private func singleNode(_ name: String) -> some View {
        List {
            Section {
                singleNodeRow(name)
                    .listRowBackground(brand.surface)
            } header: {
                Text("节点")
                    .brandChromeText()
            } footer: {
                Text("导入订阅链接后，每个订阅成为一个订阅组，支持测延迟、切换节点和更新。")
                    .brandChromeText()
            }
        }
        .scrollContentBackground(.hidden)
    }

    private func singleNodeRow(_ name: String) -> some View {
        HStack(spacing: 12) {
            ProtocolBadge(outboundKind: tunnel.outboundKind)
            VStack(alignment: .leading, spacing: 2) {
                Text(name)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(brand.text)
                Text(ProtocolBadge.spokenName(for: tunnel.outboundKind))
                    .font(.footnote)
                    .foregroundStyle(brand.text2)
            }
            Spacer()
            Circle()
                .fill(Brand.amber)
                .frame(width: 8, height: 8)
                .accessibilityLabel("当前节点")
        }
        .padding(.vertical, 4)
    }

    private var empty: some View {
        ScrollView {
            BrandEmptyState(
                systemImage: "globe",
                title: "暂无节点",
                message: "粘贴订阅链接，或 ss://、vless://、trojan://、vmess://、hysteria2://、tuic:// 等链接和订阅内容，或导入 WireGuard 配置。"
            ) {
                Button {
                    importing = true
                } label: {
                    Text("导入节点")
                        .font(.body.weight(.semibold))
                        .padding(.horizontal, 24)
                        .frame(height: 44)
                }
                .buttonStyle(.brandPrimary)
                .padding(.top, 6)
            }
            .padding(.top, 80)
        }
    }
}


/// The node an edit sheet is open for.
/// A node's share link on the QR code sheet.
private struct SharedNode: Identifiable {
    let id = UUID()
    let title: String
    let link: String
}

private struct EditingNode: Identifiable {
    let groupID: String
    let node: NativeImportReport.Node

    var id: String {
        "\(groupID)\u{1F}\(node.id)"
    }
}
