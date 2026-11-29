import AppKit
import NetworkCoreBridge
import SwiftUI

// The lists of the extensions page as native tables (macos-structure.md X3): plugins and Map Local / Map Remote
// mappings, each with its inspector (X4). The page owns the selection, the toolbar and the confirmations.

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

/// The plugins, with a switch each.
struct MacPluginsTable: View {
    var tunnel: TunnelController
    @ObservedObject var model: PluginsModel
    @Binding var selection: Set<UUID>
    /// Asks the page to confirm deleting these.
    let delete: (Set<UUID>) -> Void
    @State private var sortOrder: [KeyPathComparator<MacPluginRow>] = []

    private var rows: [MacPluginRow] {
        model.library.plugins.map(MacPluginRow.init).sorted(using: sortOrder)
    }

    var body: some View {
        Table(rows, selection: $selection, sortOrder: $sortOrder) {
            TableColumn("名称", value: \.name) { row in
                Text(verbatim: row.name)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(Text(verbatim: row.name))
            }
            TableColumn("来源", value: \.source) { row in
                Text(verbatim: row.source)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .width(min: 90, ideal: 160, max: 240)
            TableColumn("主机", value: \.hosts) { row in
                Text(verbatim: "\(row.hosts)")
                    .monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 50, ideal: 60, max: 90)
            TableColumn("脚本", value: \.scripts) { row in
                Text(verbatim: "\(row.scripts)")
                    .monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 50, ideal: 60, max: 90)
            TableColumn("启用") { row in
                Toggle("启用", isOn: Binding(
                    get: { row.plugin.isEnabled },
                    set: { enabled in
                        Task {
                            await model.setEnabled(enabled, for: row.id, tunnel: tunnel)
                        }
                    }
                ))
                .toggleStyle(.switch)
                .labelsHidden()
                .controlSize(.small)
                .accessibilityLabel(Text(verbatim: row.name))
            }
            .width(min: 56, ideal: 64, max: 80)
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: UUID.self) { ids in
            Button("删除…", role: .destructive) {
                delete(ids)
            }
            .disabled(ids.isEmpty)
        }
        .onDeleteCommand {
            delete(selection)
        }
        .overlay {
            if model.library.plugins.isEmpty {
                Text("还没有插件。用工具栏的“导入插件”添加。")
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
    let delete: (Set<UUID>) -> Void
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
                Toggle("启用", isOn: Binding(
                    get: { plugin.isEnabled },
                    set: { enabled in
                        Task {
                            await model.setEnabled(enabled, for: plugin.id, tunnel: tunnel)
                        }
                    }
                ))
                .toggleStyle(.switch)
                LabeledContent("名称") {
                    Text(verbatim: plugin.name)
                        .textSelection(.enabled)
                }
                LabeledContent("来源") {
                    if let url = plugin.sourceURL {
                        Text(verbatim: url.absoluteString)
                            .lineLimit(2)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    } else {
                        Text("本地")
                    }
                }
            }
            Section("内容") {
                LabeledContent("解密主机") {
                    Text(verbatim: "\(counts.hostnames)")
                        .monospacedDigit()
                }
                switch counts.source {
                case let .kernel(applied, unsupported):
                    LabeledContent("生效行数") {
                        Text(verbatim: "\(applied)")
                            .monospacedDigit()
                    }
                    if unsupported > 0 {
                        LabeledContent("不支持行数") {
                            Text(verbatim: "\(unsupported)")
                                .monospacedDigit()
                        }
                    }
                case let .sections(rewrites, rules):
                    LabeledContent("重写") {
                        Text(verbatim: "\(rewrites)")
                            .monospacedDigit()
                    }
                    if rules > 0 {
                        LabeledContent("分流规则") {
                            Text(verbatim: "\(rules)")
                                .monospacedDigit()
                        }
                    }
                }
                LabeledContent("脚本") {
                    Text(verbatim: "\(counts.scripts)")
                        .monospacedDigit()
                }
            }
            hostsSection(plugin)
            scriptsSection(plugin)
            Section {
                Button("删除插件…", role: .destructive) {
                    delete([plugin.id])
                }
            }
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
                }
                if hosts.count > Self.shownHosts {
                    Text("还有 \(hosts.count - Self.shownHosts) 个")
                        .foregroundStyle(.secondary)
                }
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
                Text("脚本在隧道内的 QuickJS 中运行，可以读取和修改所在插件 [MITM] 主机的请求和响应，不能自行联网。只运行允许时下载的那一份。")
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
            } else if reference.url != nil {
                Button("允许…") {
                    pendingScript = reference
                }
                .disabled(model.isDownloading)
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: reference.tag ?? reference.url?.lastPathComponent ?? reference.path)
                    .lineLimit(1)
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
    let edit: (DebugMappings.Entry) -> Void
    let delete: (Set<UUID>) -> Void

    private var mappings: DebugMappings { tunnel.debugMappings }

    var body: some View {
        Table(mappings.entries.map(MacMappingRow.init), selection: $selection) {
            TableColumn("类型") { row in
                Text(verbatim: row.entry.kind == .local ? "Map Local" : "Map Remote")
                    .lineLimit(1)
            }
            .width(min: 80, ideal: 100, max: 140)
            TableColumn("匹配") { row in
                Text(verbatim: row.entry.pattern)
                    .font(.body.monospaced())
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(Text(verbatim: row.entry.pattern))
            }
            TableColumn("目标") { row in
                Text(verbatim: MappingsView.result(row.entry))
                    .font(.body.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .width(min: 120, ideal: 220, max: 320)
            TableColumn("启用") { row in
                Toggle("启用", isOn: Binding(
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
                .labelsHidden()
                .controlSize(.small)
                .accessibilityLabel(Text(verbatim: row.entry.pattern))
            }
            .width(min: 56, ideal: 64, max: 80)
        }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .contextMenu(forSelectionType: UUID.self) { ids in
            if ids.count == 1, let id = ids.first, let entry = mappings.entries.first(where: { $0.id == id }) {
                Button("编辑…") {
                    edit(entry)
                }
            }
            Button("删除…", role: .destructive) {
                delete(ids)
            }
            .disabled(ids.isEmpty)
        } primaryAction: { ids in
            if ids.count == 1, let id = ids.first, let entry = mappings.entries.first(where: { $0.id == id }) {
                edit(entry)
            }
        }
        .onDeleteCommand {
            delete(selection)
        }
        .overlay {
            if mappings.entries.isEmpty {
                Text("还没有映射。可在请求详情中选择“映射到本地”或“映射到远程”，或用工具栏的“添加映射”。")
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityLabel("映射")
    }
}

/// The selected mapping, read-only; editing is the sheet (`MappingEditor`) the button opens.
struct MacMappingInspector: View {
    var tunnel: TunnelController
    let selection: Set<UUID>
    let edit: (DebugMappings.Entry) -> Void
    let delete: (Set<UUID>) -> Void

    var body: some View {
        if selection.count == 1, let entry = tunnel.debugMappings.entries.first(where: { selection.contains($0.id) }) {
            Form {
                Section {
                    LabeledContent("类型") {
                        Text(verbatim: entry.kind == .local ? "Map Local" : "Map Remote")
                    }
                    if !entry.name.isEmpty {
                        LabeledContent("名称") {
                            Text(verbatim: entry.name)
                        }
                    }
                    LabeledContent("匹配方式") {
                        switch entry.match {
                        case .url:
                            Text("此 URL")
                        case .prefix:
                            Text("以此开头")
                        case .regex:
                            Text("正则")
                        }
                    }
                    LabeledContent("匹配") {
                        Text(verbatim: entry.pattern)
                            .font(.body.monospaced())
                            .lineLimit(3)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    }
                    LabeledContent(entry.kind == .local ? "应答" : "目标") {
                        Text(verbatim: MappingsView.result(entry))
                            .font(.body.monospaced())
                            .lineLimit(3)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    }
                }
                Section {
                    Button("编辑…") {
                        edit(entry)
                    }
                    Button("删除映射…", role: .destructive) {
                        delete([entry.id])
                    }
                }
            }
            .formStyle(.grouped)
        } else {
            Text(selection.isEmpty ? "未选择映射" : "已选 \(selection.count) 条映射")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
