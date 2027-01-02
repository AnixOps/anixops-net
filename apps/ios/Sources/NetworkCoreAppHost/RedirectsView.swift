import NetworkCoreBridge
import SwiftUI

/// The rules page's link to the destination rewrites, with how many are on.
struct RedirectSection: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand

    var body: some View {
        Section {
            NavigationLink {
                RedirectsView(tunnel: tunnel)
            } label: {
                LabeledContent("流量重定向") {
                    Text(verbatim: summary).brandChromeText()
                }
            }
            .accessibilityIdentifier("extensions.redirects")
            .listRowBackground(brand.surface)
        }
    }

    /// The lines in effect, after the name of the environment in use.
    private var summary: String {
        let count = tunnel.environments.lines(standalone: tunnel.redirects).count
        let lines = count == 0 ? String(localized: "未开启") : String(localized: "\(count) 条")
        guard let name = tunnel.environments.activeEnvironment?.name else {
            return lines
        }
        return "\(name) · \(lines)"
    }
}

/// Destination rewrites: send an app's TCP and UDP traffic for one server to another address, such as a development
/// server, without changing the app. The test environments (`TestEnvironmentsSection`) come first, then the user's
/// own redirects. Saving reconnects a running tunnel.
struct RedirectsView: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var editing: RedirectEdit?
    @State private var failure: String?
    /// The plugins with the rules they add; read when the page shows.
    @State private var plugins = MitmPluginLibrary()
    @State private var environments = TestEnvironmentsModel()

    private var redirects: TrafficRedirects {
        tunnel.redirects
    }

    var body: some View {
        List {
            // Entries an earlier version saved without checking them fully: the engine would refuse them, so they
            // never reach the tunnel.
            if !redirects.invalidEntries.isEmpty {
                Section {
                    Text("有 \(redirects.invalidEntries.count) 条重定向不受支持，不会生效。请编辑或删除标出的条目。")
                        .font(.footnote)
                        .foregroundStyle(brand.warning)
                        .listRowBackground(brand.surface)
                }
            }
            TestEnvironmentsSection(tunnel: tunnel, model: environments)
            Section {
                ForEach(redirects.entries) { entry in
                    row(entry)
                }
                .onMove { from, to in
                    var next = redirects
                    next.entries.move(fromOffsets: from, toOffset: to)
                    commit(next)
                }
                if redirects.entries.count < TrafficRedirects.maxEntries {
                    Button {
                        editing = RedirectEdit(original: nil)
                    } label: {
                        Label("添加重定向", systemImage: "plus")
                    }
                    .accessibilityIdentifier("extensions.redirect_add")
                    .listRowBackground(brand.surface)
                }
            } footer: {
                Text("命中的 TCP 连接和 UDP 流改发到新地址，应用看到的仍是原地址。从上到下首条命中生效，域名仅匹配 TCP（按 TLS 名称或 HTTP Host）。")
                    .brandChromeText()
            }
            pluginSection
        }
        .task {
            plugins = MitmPluginLibrary.loadInspected()
        }
        .scrollContentBackground(.hidden)
        #if os(macOS)
        // On the iOS rules page the row that opens this page carries the identifier.
        .accessibilityIdentifier("extensions.redirects")
        #endif
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("流量重定向")
        .inlineNavigationTitle()
        .testEnvironmentDialogs(tunnel: tunnel, model: environments)
        .sheet(item: $editing) { edit in
            RedirectSheet(edit: edit) { source, ports, network, target in
                let next = try redirects.adding(
                    source: source,
                    ports: ports,
                    network: network,
                    target: target,
                    replacing: edit.original?.id
                )
                try tunnel.environments.checkRoom(standalone: next)
                commit(next)
            }
            .formSheetFrame()
            .brandSheet()
        }
        .alert("无法保存", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
            Button("好", role: .cancel) {}
        } message: {
            Text(failure ?? "")
        }
    }

    /// The allowed rules of enabled plugins, after the user's own: read only.
    @ViewBuilder
    private var pluginSection: some View {
        let rows = plugins.pluginRedirectRows(used: tunnel.environments.lines(standalone: redirects).count)
        if !rows.isEmpty {
            Section {
                ForEach(rows) { rule in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: "\(rule.match) → \(rule.to)")
                            .font(.footnote.monospaced())
                        Text("插件“\(rule.plugin)”")
                            .font(.footnote)
                            .foregroundStyle(brand.text2)
                        if rule.overLimit {
                            Text("超出 256 条上限，未生效")
                                .font(.footnote)
                                .foregroundStyle(brand.warning)
                        }
                    }
                    .accessibilityElement(children: .combine)
                    .listRowBackground(brand.surface)
                }
            } header: {
                Text("插件提供")
                    .brandChromeText()
            }
        }
    }

    private func row(_ entry: TrafficRedirects.Entry) -> some View {
        HStack {
            Button {
                editing = RedirectEdit(original: entry)
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 4) {
                        if !entry.isValid {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(brand.warning)
                                .accessibilityLabel(Text("无效，不会生效"))
                        }
                        Text(verbatim: entry.match)
                            .font(.footnote.monospaced())
                            .lineLimit(2)
                    }
                    Text(verbatim: "→ \(entry.target)")
                        .font(.footnote.monospaced())
                        .foregroundStyle(brand.text2)
                }
            }
            .buttonStyle(.plain)
            Spacer()
            Toggle("", isOn: Binding(
                get: { entry.enabled },
                set: { enabled in
                    var next = redirects
                    if let index = next.entries.firstIndex(where: { $0.id == entry.id }) {
                        next.entries[index].enabled = enabled
                        commit(next)
                    }
                }
            ))
            .toggleStyle(.switch)
            .accessibilityLabel("启用")
        }
        .listRowBackground(brand.surface)
        #if os(iOS)
        .swipeActions(edge: .trailing) {
            Button(role: .destructive) {
                removeEntry(entry)
            } label: {
                Label("删除", systemImage: "trash")
            }
        }
        #else
        .contextMenu {
            Button("编辑…") {
                editing = RedirectEdit(original: entry)
            }
            Divider()
            Button("删除", role: .destructive) {
                removeEntry(entry)
            }
        }
        #endif
    }

    private func removeEntry(_ entry: TrafficRedirects.Entry) {
        var next = redirects
        next.entries.removeAll { $0.id == entry.id }
        commit(next)
    }

    private func commit(_ next: TrafficRedirects) {
        Task {
            await tunnel.applyRedirects(next)
        }
    }
}

/// The entry a sheet edits; nil `original` adds one.
struct RedirectEdit: Identifiable {
    let id = UUID()
    let original: TrafficRedirects.Entry?
}

/// The editor of one redirect, the user's own or an environment's.
struct RedirectSheet: View {
    let edit: RedirectEdit
    let save: (String, String, TrafficRedirects.Network, String) throws -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var source = ""
    @State private var ports = ""
    @State private var network = TrafficRedirects.Network.any
    @State private var target = ""
    @State private var failure: String?
    @State private var discarding = false
    /// The fields as the sheet opened, to tell whether anything was edited.
    @State private var opened: [String] = ["", "", TrafficRedirects.Network.any.rawValue, ""]

    /// Something was edited: 取消 asks before it closes the sheet (actions.md C4).
    private var dirty: Bool {
        [source, ports, network.rawValue, target] != opened
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("原地址", text: $source, prompt: Text(verbatim: "203.0.113.10"))
                        .plainTextEntry(url: true)
                    TextField("端口（可选）", text: $ports, prompt: Text(verbatim: "7000-7100"))
                        .plainTextEntry()
                    Picker("协议", selection: $network) {
                        Text("全部").tag(TrafficRedirects.Network.any)
                        Text(verbatim: "TCP").tag(TrafficRedirects.Network.tcp)
                        Text(verbatim: "UDP").tag(TrafficRedirects.Network.udp)
                    }
                    .pickerStyle(.segmented)
                } header: {
                    Text("匹配")
                        .brandChromeText()
                } footer: {
                    Text("原地址可写 IP、网段（203.0.113.0/24）或域名（含子域名），也可以直接写一条规则，例如 DOMAIN,login.example.com。")
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
                Section {
                    TextField("新地址", text: $target, prompt: Text(verbatim: "10.8.0.5:7000"))
                        .plainTextEntry(url: true)
                } header: {
                    Text("改发到")
                        .brandChromeText()
                } footer: {
                    Text("IP 或域名，可带 :端口；不写端口沿用原端口。IPv6 带端口写 [地址]:端口。")
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
                if let failure {
                    Text(failure)
                        .foregroundStyle(brand.danger)
                        .listRowBackground(brand.surface)
                }
            }
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle(edit.original == nil ? "添加重定向" : "编辑重定向")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        if dirty {
                            discarding = true
                        } else {
                            dismiss()
                        }
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") {
                        do {
                            try save(source, ports, network, target)
                            dismiss()
                        } catch let error as TrafficRedirectsError {
                            failure = error.message
                        } catch {
                            failure = String(localized: "无法保存重定向")
                        }
                    }
                    .disabled(target.isEmpty)
                }
            }
            .onAppear {
                guard let original = edit.original else {
                    return
                }
                target = original.target
                if let fields = TrafficRedirects.fields(of: original) {
                    source = fields.source
                    ports = fields.ports
                    network = fields.network
                } else {
                    source = original.match
                }
                opened = [source, ports, network.rawValue, target]
            }
            .interactiveDismissDisabled(dirty)
            .confirmationDialog("放弃更改？", isPresented: $discarding, titleVisibility: .visible) {
                Button("放弃", role: .destructive) { dismiss() }
                Button("继续编辑", role: .cancel) {}
            }
        }
    }
}
