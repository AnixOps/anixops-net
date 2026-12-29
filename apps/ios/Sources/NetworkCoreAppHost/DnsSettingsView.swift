import NetworkCoreBridge
import SwiftUI

/// The rules page's link to the DNS settings, with what is set now.
struct DnsSection: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand

    var body: some View {
        Section {
            NavigationLink {
                DnsSettingsView(tunnel: tunnel)
            } label: {
                LabeledContent("DNS") {
                    Text(verbatim: summary).brandChromeText()
                }
            }
            .accessibilityIdentifier("rules.dns")
            .listRowBackground(brand.surface)
        }
    }

    private var summary: String {
        let dns = tunnel.dns
        if dns.isEmpty {
            return String(localized: "默认")
        }
        var text: String
        if let name = dns.effectiveDefault {
            text = dns.rules.isEmpty ? name : String(localized: "\(name) 等 \(dns.servers.count) 个")
        } else if !dns.hosts.isEmpty {
            text = String(localized: "\(dns.hosts.count) 条 Hosts")
        } else {
            return "Fake-IP"
        }
        if dns.fakeIP {
            text += " · Fake-IP"
        }
        return text
    }
}

/// DNS servers (UDP, TCP, DNS over TLS, HTTPS or QUIC, through the proxy or directly, or the system's), which ones
/// race to answer by default, the fallback, per-domain servers and local hosts. Saving reconnects a running tunnel.
struct DnsSettingsView: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var editing: ServerEdit?
    @State private var addingRule = false
    @State private var addingHost = false
    @State private var confirmingReset = false
    @State private var failure: String?
    #if os(macOS)
    @State private var serverSelection: Set<String> = []
    @State private var ruleSelection: Set<Int> = []
    @State private var hostSelection: Set<String> = []
    #endif

    private var dns: DnsSettings {
        tunnel.dns
    }

    var body: some View {
        // On the Mac the system's grouped form fills the page edge to edge, as the Settings window does.
        GroupedForm(maxWidth: .infinity) {
            sections
        }
        #if !os(macOS)
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        #endif
            .navigationTitle("DNS")
            .inlineNavigationTitle()
            .sheet(item: $editing) { edit in
            DnsServerSheet(edit: edit) { server in
                try save(server, replacing: edit.original?.name)
            }
            .formSheetFrame()
            .brandSheet()
        }
        .sheet(isPresented: $addingRule) {
            // The sheet checks the rule itself and stays open with the reason when it is refused, so what was typed is
            // not lost.
            DnsRuleSheet(servers: dns.servers.map(\.name)) { text, server in
                commit(try dns.addingRule(text, server: server))
            }
            .formSheetFrame()
            .brandSheet()
        }
        .sheet(isPresented: $addingHost) {
            DnsHostSheet { name, addresses in
                commit(try dns.settingHost(name, addresses: addresses))
            }
            .formSheetFrame()
            .brandSheet()
        }
        .confirmationDialog("清除所有 DNS 设置？", isPresented: $confirmingReset, titleVisibility: .visible) {
            Button("恢复默认", role: .destructive) {
                commit(DnsSettings())
            }
        }
        .alert("无法保存", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
            Button("好", role: .cancel) {}
        } message: {
            Text(failure ?? "")
        }
    }

    @ViewBuilder
    private var sections: some View {
        fakeIPSection
        serversSection
        if !dns.servers.isEmpty {
            rulesSection
        }
        hostsSection
        Section {
            if !dns.isEmpty {
                Button("恢复默认", role: .destructive) {
                    confirmingReset = true
                }
                .dnsRowBackground(brand.surface)
            }
        } footer: {
            Text("默认设置下所有查询经代理发往 1.1.1.1。")
                .brandChromeText()
        }
    }

    @ViewBuilder
    private var serversSection: some View {
        #if os(macOS)
        macServersSection
        #else
        touchServersSection
        #endif
    }

    @ViewBuilder
    private var rulesSection: some View {
        #if os(macOS)
        macRulesSection
        #else
        touchRulesSection
        #endif
    }

    @ViewBuilder
    private var hostsSection: some View {
        #if os(macOS)
        macHostsSection
        #else
        touchHostsSection
        #endif
    }

    private var touchServersSection: some View {
        Section {
            ForEach(dns.servers) { server in
                Button {
                    editing = ServerEdit(original: server)
                } label: {
                    serverRow(server)
                }
                .dnsRowBackground(brand.surface)
                #if os(iOS)
                .swipeActions(edge: .trailing) {
                    Button(role: .destructive) {
                        commit(dns.removingServer(server.name))
                    } label: {
                        Label("删除", systemImage: "trash")
                    }
                }
                #endif
                .contextMenu {
                    serverMenu(server)
                }
            }
            if dns.servers.count < DnsSettings.maxServers {
                Menu {
                    ForEach(DnsSettings.presets.filter { preset in !dns.servers.contains { $0.name == preset.server.name } }) { preset in
                        Button(preset.title) {
                            commit { try dns.saving(preset.server) }
                        }
                    }
                    Button("自定义…") {
                        editing = ServerEdit(original: nil)
                    }
                    .accessibilityIdentifier("rules.dns_custom")
                } label: {
                    Label("添加 DNS 服务器", systemImage: "plus")
                }
                .accessibilityIdentifier("rules.dns_preset")
                .dnsRowBackground(brand.surface)
            }
        } header: {
            Text("服务器")
                .brandChromeText()
        } footer: {
            Text("未命中规则的域名由默认服务器解析。长按服务器可设为默认、加入默认竞速（最多 4 个同时查询）或设为备用。")
                .brandChromeText()
        }
    }

    @ViewBuilder
    private func serverMenu(_ server: DnsSettings.Server) -> some View {
        let defaults = dns.effectiveDefaults
        if defaults != [server.name] {
            Button {
                commit { try dns.settingDefault(server.name) }
            } label: {
                Label("设为默认", systemImage: "checkmark.circle")
            }
        }
        if !defaults.contains(server.name), defaults.count < DnsSettings.maxRace {
            Button {
                commit { try dns.settingRacing(server.name, true) }
            } label: {
                Label("加入默认竞速", systemImage: "flag.2.crossed")
            }
        }
        if defaults.contains(server.name), defaults.count > 1 {
            Button {
                commit { try dns.settingRacing(server.name, false) }
            } label: {
                Label("退出默认竞速", systemImage: "flag.slash")
            }
        }
        if dns.fallbackServer == server.name {
            Button {
                commit { try dns.settingFallback(nil) }
            } label: {
                Label("取消备用", systemImage: "arrow.uturn.backward.circle")
            }
        } else {
            Button {
                commit { try dns.settingFallback(server.name) }
            } label: {
                Label("设为备用", systemImage: "arrow.uturn.forward.circle")
            }
        }
        Button(role: .destructive) {
            commit(dns.removingServer(server.name))
        } label: {
            Label("删除", systemImage: "trash")
        }
    }

    private func serverDetail(_ server: DnsSettings.Server) -> String {
        server.isSystem ? String(localized: "直连 · 本机网络的 DNS") : server.via == .direct ? String(localized: "直连 · \(server.url)") : String(localized: "经代理 · \(server.url)")
    }

    private func serverRow(_ server: DnsSettings.Server) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text(verbatim: server.name)
                    .foregroundStyle(brand.text)
                Text(verbatim: server.kind)
                    .font(.caption2.weight(.bold))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(brand.raised, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                    .foregroundStyle(brand.text2)
                Spacer(minLength: 4)
                if dns.effectiveDefaults.contains(server.name) {
                    Text("默认")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(brand.primary)
                }
                if dns.fallbackServer == server.name {
                    Text("备用")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(brand.text2)
                }
            }
            Text(server.isSystem ? String(localized: "直连 · 本机网络的 DNS") : server.via == .direct ? String(localized: "直连 · \(server.url)") : String(localized: "经代理 · \(server.url)"))
                .font(.caption)
                .foregroundStyle(brand.text2)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .padding(.vertical, 2)
    }

    private var touchRulesSection: some View {
        Section {
            ForEach(Array(dns.rules.enumerated()), id: \.offset) { index, rule in
                HStack(alignment: .firstTextBaseline) {
                    Text(verbatim: rule.summary)
                        .font(.footnote.monospaced())
                        .foregroundStyle(brand.text)
                        .lineLimit(2)
                    Spacer(minLength: 8)
                    Text(verbatim: rule.server)
                        .font(.footnote)
                        .foregroundStyle(brand.primary)
                }
                .dnsRowBackground(brand.surface)
                #if os(iOS)
                .swipeActions(edge: .trailing) {
                    Button(role: .destructive) {
                        var next = dns
                        next.rules.remove(at: index)
                        commit(next)
                    } label: {
                        Label("删除", systemImage: "trash")
                    }
                }
                #endif
                #if os(macOS)
                .contextMenu {
                    Button(role: .destructive) {
                        var next = dns
                        next.rules.remove(at: index)
                        commit(next)
                    } label: {
                        Label("删除", systemImage: "trash")
                    }
                }
                #endif
            }
            .onMove { from, to in
                var next = dns
                next.rules.move(fromOffsets: from, toOffset: to)
                commit(next)
            }
            if dns.rules.count < DnsSettings.maxRules {
                Button {
                    addingRule = true
                } label: {
                    Label("添加规则", systemImage: "plus")
                }
                .dnsRowBackground(brand.surface)
            }
        } header: {
            Text("按域名选择服务器")
                .brandChromeText()
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                Text("从上到下第一条命中的规则生效。RULE-SET 使用规则页的规则集，如 geosite-cn。")
                    .brandChromeText()
                if !dns.rules.isEmpty {
                    Text("已用 \(dns.ruleDomainCount) / \(DnsSettings.maxRuleDomains) 个域名、后缀和关键词")
                        .brandChromeText()
                }
                // Saved over the limit by an earlier version: the tunnel leaves the last rules out.
                if dns.ruleDomainCount > DnsSettings.maxRuleDomains {
                    Text("超出上限，排在后面的规则不会生效。请删除一些规则，较长的列表改用 RULE-SET 或 GEOSITE 规则集。")
                        .foregroundStyle(brand.warning)
                }
            }
        }
    }

    private var fakeIPSection: some View {
        Section {
            Toggle(
                "Fake-IP",
                isOn: Binding(
                    get: { dns.fakeIP },
                    set: { on in commit { try dns.settingFakeIP(on) } }
                )
            )
            .accessibilityIdentifier("rules.fake_ip")
            .dnsRowBackground(brand.surface)
        } footer: {
            Text("开启后，应用查询域名时立即获得 198.18.0.0/15（IPv6 为 fc00::/18）内的临时地址，连接时还原为域名并按规则分流；局域网、NTP、STUN、Apple 推送和联网检测等域名仍返回真实地址。更改后个别应用需重新打开。")
                .brandChromeText()
        }
    }

    private var touchHostsSection: some View {
        Section {
            ForEach(dns.hosts.keys.sorted(), id: \.self) { name in
                LabeledContent {
                    Text(verbatim: (dns.hosts[name] ?? []).joined(separator: ", "))
                        .font(.footnote.monospaced())
                        .lineLimit(2)
                        .brandChromeText()
                } label: {
                    Text(verbatim: name)
                }
                .dnsRowBackground(brand.surface)
                #if os(iOS)
                .swipeActions(edge: .trailing) {
                    Button(role: .destructive) {
                        var next = dns
                        next.hosts.removeValue(forKey: name)
                        commit(next)
                    } label: {
                        Label("删除", systemImage: "trash")
                    }
                }
                #endif
                #if os(macOS)
                .contextMenu {
                    Button(role: .destructive) {
                        var next = dns
                        next.hosts.removeValue(forKey: name)
                        commit(next)
                    } label: {
                        Label("删除", systemImage: "trash")
                    }
                }
                #endif
            }
            Button {
                addingHost = true
            } label: {
                Label("添加 Hosts", systemImage: "plus")
            }
            .dnsRowBackground(brand.surface)
        } header: {
            Text("Hosts")
                .brandChromeText()
        } footer: {
            Text("这些域名直接返回填写的地址，不查询服务器。*.example.com 匹配它的所有子域名。")
                .brandChromeText()
        }
    }

    #if os(macOS)
    // MARK: macOS lists
    // One row per entry in a bordered list with the system's + and − under it, as in System Settings.

    /// Row content height; the lists pin their minimum row height to it so rows never grow taller.
    private static let macRowHeight: CGFloat = 28
    /// Separator the bordered list draws under each row.
    private static let macRowSeparator: CGFloat = 1
    /// Top plus bottom inset of the bordered list's own frame.
    private static let macListInset: CGFloat = 8

    /// Every list sizes to its rows (at least one, for the empty placeholder) so none scrolls inside the form.
    private func listHeight(_ count: Int) -> CGFloat {
        CGFloat(max(count, 1)) * (Self.macRowHeight + Self.macRowSeparator) + Self.macListInset
    }

    /// The one-line secondary text an empty list shows, as System Settings does.
    private func emptyPlaceholder(_ isEmpty: Bool, _ text: LocalizedStringKey) -> some View {
        Text(text)
            .brandSecondaryText()
            .opacity(isEmpty ? 1 : 0)
            .accessibilityHidden(!isEmpty)
            .allowsHitTesting(false)
    }

    /// + and − under a list; `add` is the + control.
    private func listControls<Add: View>(canRemove: Bool, remove: @escaping () -> Void, @ViewBuilder add: () -> Add) -> some View {
        HStack(spacing: 2) {
            add()
            Button(action: remove) {
                Image(systemName: "minus")
                    .frame(width: 22, height: 22)
            }
            .buttonStyle(.borderless)
            .disabled(!canRemove)
            .help(Text("删除"))
            .accessibilityLabel("删除")
            Spacer()
        }
        .padding(.top, 6)
    }

    private var macServersSection: some View {
        Section {
            VStack(spacing: 0) {
                List(selection: $serverSelection) {
                    ForEach(dns.servers) { server in
                        HStack(spacing: 8) {
                            Text(verbatim: server.name)
                            Text(verbatim: server.kind)
                                .brandSecondaryText()
                            Spacer(minLength: 8)
                            if dns.effectiveDefaults.contains(server.name) {
                                Text("默认")
                                    .brandSecondaryText()
                            }
                            if dns.fallbackServer == server.name {
                                Text("备用")
                                    .brandSecondaryText()
                            }
                        }
                        .lineLimit(1)
                        .frame(height: Self.macRowHeight, alignment: .center)
                        .listRowInsets(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))
                        .help(Text(verbatim: serverDetail(server)))
                        .tag(server.name)
                    }
                }
                .listStyle(.bordered)
                .environment(\.defaultMinListRowHeight, Self.macRowHeight)
                .scrollDisabled(true)
                .contextMenu(forSelectionType: String.self) { names in
                    if names.count == 1, let name = names.first, let server = dns.servers.first(where: { $0.name == name }) {
                        serverMenu(server)
                    }
                } primaryAction: { names in
                    if names.count == 1, let name = names.first, let server = dns.servers.first(where: { $0.name == name }) {
                        editing = ServerEdit(original: server)
                    }
                }
                .onDeleteCommand {
                    removeServers(serverSelection)
                }
                .overlay { emptyPlaceholder(dns.servers.isEmpty, "没有条目") }
                .frame(height: listHeight(dns.servers.count))
                .accessibilityLabel("服务器")
                listControls(canRemove: !serverSelection.isEmpty, remove: { removeServers(serverSelection) }) {
                    Menu {
                        ForEach(DnsSettings.presets.filter { preset in !dns.servers.contains { $0.name == preset.server.name } }) { preset in
                            Button(preset.title) {
                                commit { try dns.saving(preset.server) }
                            }
                        }
                        Button("自定义…") {
                            editing = ServerEdit(original: nil)
                        }
                    } label: {
                        Image(systemName: "plus")
                            .frame(width: 22, height: 22)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .disabled(dns.servers.count >= DnsSettings.maxServers)
                    .help(Text("添加 DNS 服务器"))
                    .accessibilityLabel("添加 DNS 服务器")
                    .accessibilityIdentifier("rules.dns_preset")
                }
            }
        } header: {
            Text("服务器")
        } footer: {
            Text("未命中规则的域名由默认服务器解析。双击服务器编辑，右键菜单可设为默认、加入默认竞速（最多 4 个同时查询）或设为备用。")
        }
    }

    private var macRulesSection: some View {
        Section {
            VStack(spacing: 0) {
                List(selection: $ruleSelection) {
                    ForEach(Array(dns.rules.enumerated()), id: \.offset) { index, rule in
                        HStack(spacing: 8) {
                            Text(verbatim: rule.summary)
                                .monospaced()
                                .lineLimit(1)
                                .truncationMode(.tail)
                            Spacer(minLength: 8)
                            Text(verbatim: rule.server)
                                .brandSecondaryText()
                        }
                        .frame(height: Self.macRowHeight, alignment: .center)
                        .listRowInsets(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))
                        .help(Text(verbatim: rule.summary))
                        .tag(index)
                    }
                    .onMove { from, to in
                        var next = dns
                        next.rules.move(fromOffsets: from, toOffset: to)
                        ruleSelection = []
                        commit(next)
                    }
                }
                .listStyle(.bordered)
                .environment(\.defaultMinListRowHeight, Self.macRowHeight)
                .scrollDisabled(true)
                .contextMenu(forSelectionType: Int.self) { indices in
                    if !indices.isEmpty {
                        Button(role: .destructive) {
                            removeRules(indices)
                        } label: {
                            Label("删除", systemImage: "trash")
                        }
                    }
                }
                .onDeleteCommand {
                    removeRules(ruleSelection)
                }
                .overlay { emptyPlaceholder(dns.rules.isEmpty, "没有规则") }
                .frame(height: listHeight(dns.rules.count))
                .accessibilityLabel("按域名选择服务器")
                listControls(canRemove: !ruleSelection.isEmpty, remove: { removeRules(ruleSelection) }) {
                    Button {
                        addingRule = true
                    } label: {
                        Image(systemName: "plus")
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(.borderless)
                    .disabled(dns.rules.count >= DnsSettings.maxRules)
                    .help(Text("添加规则"))
                    .accessibilityLabel("添加规则")
                }
            }
        } header: {
            Text("按域名选择服务器")
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                Text("从上到下第一条命中的规则生效。RULE-SET 使用规则页的规则集，如 geosite-cn。")
                if !dns.rules.isEmpty {
                    Text("已用 \(dns.ruleDomainCount) / \(DnsSettings.maxRuleDomains) 个域名、后缀和关键词")
                }
                // Saved over the limit by an earlier version: the tunnel leaves the last rules out.
                if dns.ruleDomainCount > DnsSettings.maxRuleDomains {
                    Text("超出上限，排在后面的规则不会生效。请删除一些规则，较长的列表改用 RULE-SET 或 GEOSITE 规则集。")
                        .foregroundStyle(brand.warning)
                }
            }
        }
    }

    private var macHostsSection: some View {
        Section {
            VStack(spacing: 0) {
                List(selection: $hostSelection) {
                    ForEach(dns.hosts.keys.sorted(), id: \.self) { name in
                        HStack(spacing: 8) {
                            Text(verbatim: name)
                            Spacer(minLength: 8)
                            Text(verbatim: (dns.hosts[name] ?? []).joined(separator: ", "))
                                .monospacedDigit()
                                .brandSecondaryText()
                                .multilineTextAlignment(.trailing)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        .frame(height: Self.macRowHeight, alignment: .center)
                        .listRowInsets(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))
                        .tag(name)
                    }
                }
                .listStyle(.bordered)
                .environment(\.defaultMinListRowHeight, Self.macRowHeight)
                .scrollDisabled(true)
                .contextMenu(forSelectionType: String.self) { names in
                    if !names.isEmpty {
                        Button(role: .destructive) {
                            removeHosts(names)
                        } label: {
                            Label("删除", systemImage: "trash")
                        }
                    }
                }
                .onDeleteCommand {
                    removeHosts(hostSelection)
                }
                .overlay { emptyPlaceholder(dns.hosts.isEmpty, "没有条目") }
                .frame(height: listHeight(dns.hosts.count))
                .accessibilityLabel("Hosts")
                listControls(canRemove: !hostSelection.isEmpty, remove: { removeHosts(hostSelection) }) {
                    Button {
                        addingHost = true
                    } label: {
                        Image(systemName: "plus")
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(.borderless)
                    .help(Text("添加 Hosts"))
                    .accessibilityLabel("添加 Hosts")
                }
            }
        } header: {
            Text("Hosts")
        } footer: {
            Text("这些域名直接返回填写的地址，不查询服务器。*.example.com 匹配它的所有子域名。")
        }
    }

    private func removeServers(_ names: Set<String>) {
        var next = dns
        for name in names {
            next = next.removingServer(name)
        }
        serverSelection = []
        commit(next)
    }

    private func removeRules(_ indices: Set<Int>) {
        var next = dns
        next.rules = dns.rules.enumerated().filter { !indices.contains($0.offset) }.map(\.element)
        ruleSelection = []
        commit(next)
    }

    private func removeHosts(_ names: Set<String>) {
        var next = dns
        for name in names {
            next.hosts.removeValue(forKey: name)
        }
        hostSelection = []
        commit(next)
    }
    #endif

    private func save(_ server: DnsSettings.Server, replacing old: String?) throws {
        let next = try dns.saving(server, replacing: old)
        commit(next)
    }

    private func commit(_ next: DnsSettings) {
        Task {
            await tunnel.applyDns(next)
        }
    }

    /// Applies what `make` returns, or shows why it was refused.
    private func commit(_ make: () throws -> DnsSettings) {
        do {
            commit(try make())
        } catch let error as DnsSettingsError {
            failure = error.message
        } catch {
            failure = String(localized: "无法保存 DNS 设置")
        }
    }
}

/// The server a sheet edits; nil `original` adds one.
struct ServerEdit: Identifiable {
    let id = UUID()
    let original: DnsSettings.Server?
}

private struct DnsServerSheet: View {
    let edit: ServerEdit
    let save: (DnsSettings.Server) throws -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var name = ""
    @State private var url = ""
    @State private var serverName = ""
    @State private var via = DnsSettings.Via.proxy
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("名称", text: $name)
                        .plainTextEntry()
                    TextField("地址", text: $url, prompt: Text(verbatim: "https://1.1.1.1/dns-query"))
                        .plainTextEntry(url: true)
                        .accessibilityIdentifier("rules.custom_dns")
                    TextField("TLS 名称（可选）", text: $serverName, prompt: Text(verbatim: "cloudflare-dns.com"))
                        .plainTextEntry()
                } footer: {
                    Text("地址可写 1.1.1.1、udp://、tcp://、tls://（DoT）、https://（DoH）、quic://（DoQ）或 system（本机网络的 DNS）。IP 地址形式的 DoT/DoH/DoQ 需填写证书上的 TLS 名称。")
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
                Section {
                    Picker("线路", selection: $via) {
                        Text("经代理").tag(DnsSettings.Via.proxy)
                        Text("直连").tag(DnsSettings.Via.direct)
                    }
                    .pickerStyle(.segmented)
                } footer: {
                    Text("国内的 DNS 服务器建议直连。")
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
            .navigationTitle(edit.original == nil ? "添加 DNS 服务器" : "编辑 DNS 服务器")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") {
                        let trimmed = serverName.trimmingCharacters(in: .whitespaces)
                        let server = DnsSettings.Server(
                            name: name.trimmingCharacters(in: .whitespaces),
                            url: url.trimmingCharacters(in: .whitespaces),
                            serverName: trimmed.isEmpty ? nil : trimmed,
                            via: via
                        )
                        do {
                            try save(server)
                            dismiss()
                        } catch let error as DnsSettingsError {
                            failure = error.message
                        } catch {
                            failure = String(localized: "无法保存 DNS 设置")
                        }
                    }
                    .disabled(name.isEmpty || url.isEmpty)
                    .accessibilityIdentifier("rules.custom_dns_save")
                }
            }
            .onAppear {
                if let original = edit.original {
                    name = original.name
                    url = original.url
                    serverName = original.serverName ?? ""
                    via = original.via
                }
            }
        }
    }
}

private struct DnsRuleSheet: View {
    let servers: [String]
    /// Adds the rule, or throws why it was refused; the sheet closes only when it was added.
    let add: (String, String) throws -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var text = ""
    @State private var server = ""
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextEditor(text: $text)
                        .font(.footnote.monospaced())
                        .plainTextEntry()
                        .frame(minHeight: 120)
                } header: {
                    Text("域名")
                        .brandChromeText()
                } footer: {
                    Text(verbatim: "example.com\nDOMAIN,api.example.com\nDOMAIN-KEYWORD,example\nRULE-SET,geosite-cn")
                        .font(.caption.monospaced())
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
                Section {
                    Picker("服务器", selection: $server) {
                        ForEach(servers, id: \.self) { name in
                            Text(verbatim: name).tag(name)
                        }
                    }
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
            .navigationTitle("添加规则")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("添加") {
                        do {
                            try add(text, server)
                            dismiss()
                        } catch let error as DnsSettingsError {
                            failure = error.message
                        } catch {
                            failure = String(localized: "无法保存 DNS 设置")
                        }
                    }
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || server.isEmpty)
                }
            }
            .onAppear {
                server = servers.first ?? ""
            }
            .onChange(of: text) {
                failure = nil
            }
            .onChange(of: server) {
                failure = nil
            }
        }
    }
}

private struct DnsHostSheet: View {
    /// Sets the host, or throws why it was refused; the sheet closes only when it was set.
    let add: (String, String) throws -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var name = ""
    @State private var addresses = ""
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("域名", text: $name, prompt: Text(verbatim: "nas.lan"))
                        .plainTextEntry(url: true)
                    TextField("IP 地址", text: $addresses, prompt: Text(verbatim: "192.168.1.10"))
                        .plainTextEntry()
                } footer: {
                    Text("多个地址用逗号或空格分隔，最多 8 个。")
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
            .navigationTitle("添加 Hosts")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("添加") {
                        do {
                            try add(name, addresses)
                            dismiss()
                        } catch let error as DnsSettingsError {
                            failure = error.message
                        } catch {
                            failure = String(localized: "无法保存 DNS 设置")
                        }
                    }
                    .disabled(name.isEmpty || addresses.isEmpty)
                }
            }
            .onChange(of: name) {
                failure = nil
            }
            .onChange(of: addresses) {
                failure = nil
            }
        }
    }
}

private extension View {
    /// The brand's row colour on iOS; the Mac's grouped form keeps the system's.
    @ViewBuilder
    func dnsRowBackground(_ color: Color) -> some View {
        #if os(macOS)
        self
        #else
        listRowBackground(color)
        #endif
    }
}
