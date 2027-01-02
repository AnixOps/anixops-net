import AppKit
import NetworkCoreBridge
import SwiftUI

// The lists of the extensions pages as native tables (macos-structure.md X3): plugins and Map Local / Map Remote
// mappings, each with its inspector (X4). Their column layouts are remembered per table (density N17). The page owns
// the selection, the toolbar and the confirmations.

/// A plugin as a table row.
struct MacPluginRow: Identifiable {
    let plugin: MitmPlugin

    var id: UUID { plugin.id }
    var name: String { plugin.name }
    /// Where it came from: the host it was downloaded from, or "本地" for a file or the clipboard.
    var source: String { plugin.sourceURL?.host() ?? String(localized: "本地") }
    var hosts: Int { plugin.counts.hostnames }
    var scripts: Int { plugin.counts.scripts }
}

/// What a delete tells the reader afterwards (actions D8), with 撤销 where the deletion can be taken back (D4): a bar
/// above the page that goes by itself.
struct MacFeedback: Identifiable {
    let id = UUID()
    let text: String
    var undo: (() -> Void)?
}

extension View {
    func macFeedback(_ feedback: Binding<MacFeedback?>) -> some View {
        safeAreaInset(edge: .top, spacing: 0) {
            if let item = feedback.wrappedValue {
                VStack(spacing: 0) {
                    HStack(spacing: 12) {
                        Text(verbatim: item.text)
                            .lineLimit(1)
                        Spacer(minLength: 8)
                        if let undo = item.undo {
                            Button("撤销") {
                                undo()
                                feedback.wrappedValue = nil
                            }
                        }
                    }
                    .font(.callout)
                    .padding(.horizontal, 24)
                    .padding(.vertical, 8)
                    Divider()
                }
                .background(.bar)
                .accessibilityElement(children: .contain)
            }
        }
        .task(id: feedback.wrappedValue?.id) {
            guard feedback.wrappedValue != nil else {
                return
            }
            try? await Task.sleep(for: .seconds(8))
            if !Task.isCancelled {
                feedback.wrappedValue = nil
            }
        }
    }
}

/// The plugins, with a switch each.
struct MacPluginsTable: View {
    var tunnel: TunnelController
    @ObservedObject var model: PluginsModel
    @Binding var selection: Set<UUID>
    @Binding var columns: Data?
    /// Asks the page to confirm deleting these.
    let delete: (Set<UUID>) -> Void
    @State private var sortOrder: [KeyPathComparator<MacPluginRow>] = []

    private var rows: [MacPluginRow] {
        model.library.plugins.map(MacPluginRow.init).sorted(using: sortOrder)
    }

    var body: some View {
        Table(rows, selection: $selection, sortOrder: $sortOrder, columnCustomization: macColumnCustomization($columns)) {
            TableColumn("名称", value: \MacPluginRow.name) { (row: MacPluginRow) in
                TableCellContent {
                    Text(verbatim: row.name)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .help(Text(verbatim: row.name))
                }
            }
            .width(min: 100, ideal: 140)
            .customizationID("name")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("来源", value: \MacPluginRow.source) { (row: MacPluginRow) in
                TableCellContent {
                    Text(verbatim: row.source)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .width(min: 90, ideal: 120, max: 200)
            .customizationID("source")
            TableColumn("主机", value: \MacPluginRow.hosts) { (row: MacPluginRow) in
                TableCellContent {
                    Text(verbatim: "\(row.hosts)")
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(min: 40, ideal: 48, max: 60)
            .customizationID("hosts")
            TableColumn("脚本", value: \MacPluginRow.scripts) { (row: MacPluginRow) in
                TableCellContent {
                    Text(verbatim: "\(row.scripts)")
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(min: 40, ideal: 48, max: 60)
            .customizationID("scripts")
            TableColumn("启用") { (row: MacPluginRow) in
                TableCellContent(label: "启用") {
                    Toggle("", isOn: Binding(
                        get: { row.plugin.isEnabled },
                        set: { enabled in
                            Task {
                                await model.setEnabled(enabled, for: row.id, tunnel: tunnel)
                            }
                        }
                    ))
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .accessibilityLabel(Text(verbatim: row.name))
                    .frame(maxWidth: .infinity, alignment: .center)
                }
            }
            .width(52)
            .customizationID("enabled")
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: UUID.self) { ids in
            if ids.isEmpty {
                MacResetColumnsButton(stored: $columns)
            } else {
                Button("删除…", role: .destructive) {
                    delete(ids)
                }
            }
        }
        .onDeleteCommand {
            delete(selection)
        }
        .overlay {
            if model.library.plugins.isEmpty {
                Text("没有插件。用工具栏的“导入插件…”添加。")
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityLabel("插件")
    }
}

/// The selected plugin: its switch, where it came from, what it changes and the scripts it runs, each allowed only
/// after the user agrees.
struct MacPluginInspector: View {
    var tunnel: TunnelController
    @ObservedObject var model: PluginsModel
    let selection: Set<UUID>
    @State private var pendingScript: MitmScriptReference?

    private static let shownHosts = 30

    var body: some View {
        if selection.count == 1, let plugin = model.library.plugins.first(where: { selection.contains($0.id) }) {
            details(plugin)
        } else {
            Text(selection.isEmpty ? "未选择插件" : "已选 \(selection.count) 个插件")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func details(_ plugin: MitmPlugin) -> some View {
        let counts = plugin.counts
        return Form {
            Section {
                Toggle(isOn: Binding(
                    get: { plugin.isEnabled },
                    set: { enabled in
                        Task {
                            await model.setEnabled(enabled, for: plugin.id, tunnel: tunnel)
                        }
                    }
                )) {
                    Text("启用").uiGeometry(role: .text, name: "key", style: .body)
                }
                .toggleStyle(.switch)
                GeoLabeledContent("名称") {
                    Text(verbatim: plugin.name)
                        .geometryValue()
                        .textSelection(.enabled)
                }
                GeoLabeledContent("来源") {
                    if let url = plugin.sourceURL {
                        Text(verbatim: url.absoluteString)
                            .geometryValue()
                            .lineLimit(2)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    } else {
                        Text("本地")
                            .geometryValue()
                    }
                }
            }
            Section("内容") {
                GeoLabeledContent("解密主机") {
                    Text(verbatim: "\(counts.hostnames)")
                        .monospacedDigit()
                        .geometryValue()
                }
                switch counts.source {
                case let .kernel(applied, unsupported):
                    GeoLabeledContent("生效行数") {
                        Text(verbatim: "\(applied)")
                            .monospacedDigit()
                            .geometryValue()
                    }
                    if unsupported > 0 {
                        GeoLabeledContent("不支持行数") {
                            Text(verbatim: "\(unsupported)")
                                .monospacedDigit()
                                .geometryValue()
                        }
                    }
                case let .sections(rewrites, rules):
                    GeoLabeledContent("重写") {
                        Text(verbatim: "\(rewrites)")
                            .monospacedDigit()
                            .geometryValue()
                    }
                    if rules > 0 {
                        GeoLabeledContent("分流规则") {
                            Text(verbatim: "\(rules)")
                                .monospacedDigit()
                                .geometryValue()
                        }
                    }
                }
                GeoLabeledContent("脚本") {
                    Text(verbatim: "\(counts.scripts)")
                        .monospacedDigit()
                        .geometryValue()
                }
            }
            hostsSection(plugin)
            redirectsSection(plugin)
            scriptsSection(plugin)
        }
        .formStyle(.grouped)
        .confirmationDialog(
            "允许运行这个脚本？",
            isPresented: Binding(get: { pendingScript != nil }, set: { if !$0 { pendingScript = nil } }),
            titleVisibility: .visible,
            presenting: pendingScript
        ) { reference in
            Button("下载并允许") {
                Task {
                    await model.allow(reference, tunnel: tunnel)
                }
            }
        } message: { reference in
            Text("将从 \(reference.url?.absoluteString ?? reference.path) 下载。脚本可查看和改写解密后的流量，请只允许信任的来源；地址内容变更后需重新允许。")
        }
    }

    @ViewBuilder
    private func hostsSection(_ plugin: MitmPlugin) -> some View {
        let hosts = plugin.decryptedHostnames
        if !hosts.isEmpty {
            Section("解密的主机") {
                ForEach(hosts.prefix(Self.shownHosts), id: \.self) { host in
                    Text(verbatim: host)
                        .font(.body.monospaced())
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                        .uiGeometry(role: .text, name: "value", style: .body)
                }
                if hosts.count > Self.shownHosts {
                    Text("还有 \(hosts.count - Self.shownHosts) 个")
                        .foregroundStyle(.secondary)
                        .uiGeometry(role: .text, name: "value", style: .body)
                }
            }
        }
    }

    @ViewBuilder
    private func redirectsSection(_ plugin: MitmPlugin) -> some View {
        if !plugin.redirects.isEmpty {
            Section("重定向的流量") {
                // The redirect question lists every rule; the inspector folds a long list as it does the hosts.
                ForEach(plugin.redirects.prefix(Self.shownHosts), id: \.line) { rule in
                    Text(verbatim: "\(rule.match) -> \(rule.to)")
                        .font(.footnote.monospaced())
                        .textSelection(.enabled)
                        .uiGeometry(role: .text, name: "value", style: .footnote)
                }
                if plugin.redirects.count > Self.shownHosts {
                    Text("还有 \(plugin.redirects.count - Self.shownHosts) 个")
                        .foregroundStyle(.secondary)
                        .uiGeometry(role: .text, name: "value", style: .body)
                }
                PluginRedirectToggle(tunnel: tunnel, model: model, plugin: plugin)
            }
        }
    }

    @ViewBuilder
    private func scriptsSection(_ plugin: MitmPlugin) -> some View {
        let references = plugin.scriptReferences
        if !references.isEmpty {
            Section {
                ForEach(references, id: \.path) { reference in
                    scriptRow(reference)
                }
            } header: {
                Text("脚本")
            } footer: {
                Text("脚本可读取和修改本插件 [MITM] 主机的请求和响应，只运行允许时下载的那一份。")
            }
        }
    }

    private func scriptRow(_ reference: MitmScriptReference) -> some View {
        let allowed = model.scripts.scripts[reference.path]
        return LabeledContent {
            if allowed != nil {
                Button("撤销", role: .destructive) {
                    Task {
                        await model.revoke(reference.path, tunnel: tunnel)
                    }
                }
                .geometryButton()
            } else if reference.url != nil {
                Button("允许…") {
                    pendingScript = reference
                }
                .disabled(model.isDownloading)
                .geometryButton()
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: reference.tag ?? reference.url?.lastPathComponent ?? reference.path)
                    .lineLimit(1)
                    .uiGeometry(role: .text, name: "key", style: .body)
                Group {
                    if let allowed {
                        Text("已允许 · \(String(allowed.sha256.prefix(12)))")
                    } else if reference.url == nil {
                        Text("不会运行：脚本地址不是 https")
                    } else {
                        Text("未允许，不会运行")
                    }
                }
                .font(.footnote)
                .foregroundStyle(.secondary)
                .uiGeometry(role: .text, name: "note", style: .footnote)
            }
        }
    }
}

/// A Map Local or Map Remote entry as a table row.
struct MacMappingRow: Identifiable {
    let entry: DebugMappings.Entry

    var id: UUID { entry.id }
}

/// The mappings in the order they apply (the first match wins, so the table is not sortable), with a switch each.
struct MacMappingsTable: View {
    var tunnel: TunnelController
    @Binding var selection: Set<UUID>
    @Binding var columns: Data?
    let delete: (Set<UUID>) -> Void

    private var mappings: DebugMappings { tunnel.debugMappings }

    // Only the match column stays flexible in the demo, so the target column's width, and where its text is cut, does
    // not depend on how the sidebar's animation split the slack (see `macColumnWidths`).
    private static let kindWidths = macColumnWidths(min: 80, ideal: 96, max: 140)
    private static let targetWidths = macColumnWidths(min: 110, ideal: 150, max: 240)

    private var rows: [MacMappingRow] {
        mappings.entries.map { MacMappingRow(entry: $0) }
    }

    var body: some View {
        Table(rows, selection: $selection, columnCustomization: macColumnCustomization($columns)) {
            TableColumn("匹配") { (row: MacMappingRow) in
                TableCellContent {
                    Text(verbatim: row.entry.pattern)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(Text(verbatim: row.entry.pattern))
                }
            }
            .width(min: 120, ideal: 170)
            .customizationID("pattern")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("类型") { (row: MacMappingRow) in
                TableCellContent {
                    Text(verbatim: row.entry.kind == .local ? "Map Local" : "Map Remote")
                        .lineLimit(1)
                }
            }
            .width(min: Self.kindWidths.min, ideal: Self.kindWidths.ideal, max: Self.kindWidths.max)
            .customizationID("kind")
            TableColumn("目标") { (row: MacMappingRow) in
                TableCellContent {
                    Text(verbatim: MappingsView.result(row.entry))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(Text(verbatim: MappingsView.result(row.entry)))
                }
            }
            .width(min: Self.targetWidths.min, ideal: Self.targetWidths.ideal, max: Self.targetWidths.max)
            .customizationID("target")
            TableColumn("启用") { (row: MacMappingRow) in
                TableCellContent(label: "启用") {
                    Toggle("", isOn: Binding(
                        get: { row.entry.enabled },
                        set: { enabled in
                            var next = mappings
                            if let index = next.entries.firstIndex(where: { $0.id == row.id }) {
                                next.entries[index].enabled = enabled
                                Task {
                                    await tunnel.applyDebugMappings(next)
                                }
                            }
                        }
                    ))
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .accessibilityLabel("启用")
                    .accessibilityHint(Text(verbatim: row.entry.pattern))
                    .frame(maxWidth: .infinity, alignment: .center)
                }
            }
            .width(52)
            .customizationID("enabled")
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: UUID.self) { ids in
            if ids.isEmpty {
                MacResetColumnsButton(stored: $columns)
            } else {
                Button("删除…", role: .destructive) {
                    delete(ids)
                }
            }
        }
        .onDeleteCommand {
            delete(selection)
        }
        .overlay {
            if mappings.entries.isEmpty {
                Text("没有映射。可在请求详情中选择“映射到本地”或“映射到远程”，或用工具栏的“添加映射…”。")
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityLabel("映射")
    }
}

/// What the mapping inspector edits: the entry, and its response headers and body as the text the fields hold.
struct MacMappingDraft: Equatable {
    var entry: DebugMappings.Entry
    var headerText: String
    var bodyText: String
    /// The body is not UTF-8 text: it is kept as it is and not shown for editing.
    let binaryBody: Bool

    init(_ entry: DebugMappings.Entry) {
        self.entry = entry
        headerText = entry.headers.map { "\($0.name): \($0.value)" }.joined(separator: "\n")
        let text = entry.bodyText
        bodyText = text ?? ""
        binaryBody = text == nil && !entry.body.isEmpty
    }

    /// The entry the fields describe, trimmed; nil with the reason when a header line has no colon.
    func built() -> Result<DebugMappings.Entry, DebugMappingsError> {
        var next = entry
        next.pattern = next.pattern.trimmingCharacters(in: .whitespacesAndNewlines)
        next.target = next.target.trimmingCharacters(in: .whitespacesAndNewlines)
        if next.kind == .local {
            var headers: [DebugMappings.Header] = []
            for line in headerText.split(whereSeparator: \.isNewline) {
                let text = line.trimmingCharacters(in: .whitespaces)
                guard !text.isEmpty else {
                    continue
                }
                guard let colon = text.firstIndex(of: ":") else {
                    return .failure(.invalidHeader)
                }
                headers.append(.init(
                    name: text[..<colon].trimmingCharacters(in: .whitespaces),
                    value: text[text.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                ))
            }
            next.headers = headers
            if !binaryBody {
                next.body = Data(bodyText.utf8)
            }
        }
        return .success(next)
    }
}

/// The selected mapping, edited in place (X4): the same fields as the sheet that makes a new one, applied with 应用
/// because saving restarts a running tunnel.
struct MacMappingInspector: View {
    var tunnel: TunnelController
    let selection: Set<UUID>
    /// Saves the entry; false when the decryption confirmation was cancelled.
    let save: @MainActor (DebugMappings.Entry) async throws -> Bool
    let delete: (Set<UUID>) -> Void

    var body: some View {
        if selection.count == 1, let entry = tunnel.debugMappings.entries.first(where: { selection.contains($0.id) }) {
            MacMappingFields(entry: entry, save: save, delete: delete)
                .id(entry.id)
        } else {
            Text(selection.isEmpty ? "未选择映射" : "已选 \(selection.count) 条映射")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

private struct MacMappingFields: View {
    let entry: DebugMappings.Entry
    let save: @MainActor (DebugMappings.Entry) async throws -> Bool
    let delete: (Set<UUID>) -> Void
    @State private var draft: MacMappingDraft
    @State private var failure: String?
    @State private var saving = false

    init(
        entry: DebugMappings.Entry,
        save: @escaping @MainActor (DebugMappings.Entry) async throws -> Bool,
        delete: @escaping (Set<UUID>) -> Void
    ) {
        self.entry = entry
        self.save = save
        self.delete = delete
        _draft = State(initialValue: MacMappingDraft(entry))
    }

    private var changed: Bool {
        draft != MacMappingDraft(entry)
    }

    var body: some View {
        Form {
            Section {
                // Centred explicitly: the form's own label-and-control layout aligns them on the first text baseline,
                // which put the whole row's content 2.5 pt above its centre.
                HStack(alignment: .center, spacing: 8) {
                    Text("类型").uiGeometry(role: .text, name: "key", style: .body)
                    Spacer(minLength: 8)
                    Picker("类型", selection: $draft.entry.kind) {
                        Text("Map Local").tag(DebugMappings.Kind.local)
                        Text("Map Remote").tag(DebugMappings.Kind.remote)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    .geometryButton(name: "segmented")
                }
                TextField("名称（可选）", text: $draft.entry.name)
                    .uiGeometry(role: .text, name: "value", style: .body)
            }
            Section("匹配请求") {
                // The section's header ("匹配请求") already says what the three choices are for; a label of its own did
                // not fit beside the control and sat above it, which made this row twice as tall as its neighbours.
                Picker("匹配方式", selection: $draft.entry.match) {
                    Text("此 URL").tag(DebugMappings.Match.url)
                    Text("以此开头").tag(DebugMappings.Match.prefix)
                    Text("正则").tag(DebugMappings.Match.regex)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .geometryButton(name: "segmented")
                TextField(draft.entry.match == .regex ? "正则表达式" : "URL", text: $draft.entry.pattern, axis: .vertical)
                    .font(.body.monospaced())
                    .autocorrectionDisabled()
                    .uiGeometry(role: .text, name: "value", style: .body)
            }
            if draft.entry.kind == .local {
                Section("响应") {
                    TextField("状态码", value: $draft.entry.status, format: .number.grouping(.never))
                        .monospacedDigit()
                        .uiGeometry(role: .text, name: "value", style: .body)
                    TextField("响应头", text: $draft.headerText, prompt: Text(verbatim: "Content-Type: application/json"), axis: .vertical)
                        .font(.body.monospaced())
                        .lineLimit(2...6)
                        .autocorrectionDisabled()
                        .uiGeometry(role: .text, name: "value", style: .body)
                }
                Section("响应体") {
                    if draft.binaryBody {
                        LabeledContent("响应体", value: String(localized: "二进制内容 · \(TrafficFormat.bytes(UInt64(draft.entry.body.count)))"))
                    } else {
                        TextEditor(text: $draft.bodyText)
                            .font(.body.monospaced())
                            .frame(minHeight: 120)
                            .autocorrectionDisabled()
                            .accessibilityLabel("响应体")
                    }
                }
            } else {
                Section("转到") {
                    TextField("目标 URL", text: $draft.entry.target, axis: .vertical)
                        .font(.body.monospaced())
                        .autocorrectionDisabled()
                        .uiGeometry(role: .text, name: "value", style: .body)
                }
            }
            if let failure {
                Section {
                    Text(failure)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
            }
            Section {
                HStack {
                    Spacer()
                    Button("还原") {
                        draft = MacMappingDraft(entry)
                        failure = nil
                    }
                    .disabled(!changed || saving)
                    Button("应用") {
                        apply()
                    }
                    .disabled(!changed || saving)
                }
            }
            Section {
                Button("删除映射…", role: .destructive) {
                    delete([entry.id])
                }
            }
        }
        .formStyle(.grouped)
    }

    private func apply() {
        let built: DebugMappings.Entry
        switch draft.built() {
        case let .success(entry):
            built = entry
        case let .failure(error):
            failure = error.message
            return
        }
        saving = true
        Task { @MainActor in
            defer {
                saving = false
            }
            do {
                if try await save(built) {
                    failure = nil
                }
            } catch let error as DebugMappingsError {
                failure = error.message
            } catch {
                failure = String(localized: "无法保存映射")
            }
        }
    }
}
