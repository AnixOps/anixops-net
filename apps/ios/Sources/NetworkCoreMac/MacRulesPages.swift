import AppKit
import NetworkCoreBridge
import SwiftUI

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
        .macFirstColumnStretches()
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
        .macFirstColumnStretches()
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
