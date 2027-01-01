import AppKit
import NetworkCoreBridge
import Security
import SwiftUI

/// Extensions (macos-structure.md X1): 扩展 is a folder of the sidebar with three pages, 插件 and 映射 as tables with
/// their inspectors and HTTPS 解密 as a grouped form (the master switch, the root certificate, the domains, phone
/// debugging). A Mac trusts the root through the login keychain instead of a configuration profile.
struct MacExtensionsPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    var body: some View {
        switch state.extensionsItem {
        case .plugins:
            MacPluginsPage(tunnel: tunnel, plugins: state.plugins)
        case .mappings:
            MacMappingsPage(tunnel: tunnel)
        case .decryption:
            MacDecryptionPage(tunnel: tunnel, plugins: state.plugins)
        }
    }
}

/// Reads the plugin list once a page needs it; the demo has made-up plugins and reads nothing.
@MainActor
private func loadPlugins(_ plugins: PluginsModel) {
    #if DEBUG
    if TunnelController.isDemo {
        if plugins.library.plugins.isEmpty {
            plugins.loadDemo()
        }
        return
    }
    #endif
    plugins.load()
}

/// 插件: the plugins as a table, the selected one in the inspector.
private struct MacPluginsPage: View {
    var tunnel: TunnelController
    @ObservedObject var plugins: PluginsModel
    @AppStorage("mac.table.plugins.columns") private var columns: Data?
    @State private var selection: Set<UUID> = []
    @State private var showsInspector = true
    @State private var inspectorFits = true
    @State private var importingFile = false
    @State private var enteringAddress = false
    @State private var address = ""
    @State private var deleting: [MitmPlugin] = []
    @State private var feedback: MacFeedback?

    var body: some View {
        MacPluginsTable(tunnel: tunnel, model: plugins, selection: $selection, columns: $columns) { ids in
            deleting = plugins.library.plugins.filter { ids.contains($0.id) }
        }
        .accessibilityIdentifier("extensions.plugins")
        .macInspector(isPresented: $showsInspector, fits: $inspectorFits) {
            MacPluginInspector(tunnel: tunnel, model: plugins, selection: selection)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            statusBar
        }
        .macFeedback($feedback)
        .pluginRedirectReview(plugins, tunnel: tunnel)
        .toolbar {
            ToolbarItemGroup {
                Menu {
                    Button {
                        importingFile = true
                    } label: {
                        Label("从文件导入", systemImage: "doc")
                    }
                    Button {
                        Task {
                            await plugins.importText(NSPasteboard.general.string(forType: .string), name: nil, tunnel: tunnel)
                        }
                    } label: {
                        Label("从剪贴板导入", systemImage: "doc.on.clipboard")
                    }
                    Button {
                        address = ""
                        enteringAddress = true
                    } label: {
                        Label("从网址导入", systemImage: "link")
                    }
                } label: {
                    Label(plugins.isDownloading ? "正在下载…" : "导入插件…", systemImage: "plus")
                }
                .disabled(plugins.isDownloading)
                .accessibilityIdentifier("extensions.plugin_import")
                Menu {
                    Button("删除插件…", role: .destructive) {
                        deleting = plugins.library.plugins.filter { selection.contains($0.id) }
                    }
                    .disabled(selection.isEmpty)
                    Divider()
                    MacResetColumnsButton(stored: $columns)
                } label: {
                    Label("更多", systemImage: "ellipsis.circle")
                }
                MacInspectorToggle(shown: $showsInspector, fits: inspectorFits)
            }
        }
        .macDetailsCommand(shown: $showsInspector)
        .focusedSceneValue(
            \.macPageCommands,
            MacPageCommands(importPlugin: { importingFile = true }, resetColumns: { columns = nil })
        )
        .fileImporter(isPresented: $importingFile, allowedContentTypes: PluginsModel.contentTypes) { result in
            Task {
                await plugins.importFile(result, tunnel: tunnel)
            }
        }
        .alert("从网址导入插件", isPresented: $enteringAddress) {
            TextField("https://", text: $address)
                .autocorrectionDisabled()
            Button("取消", role: .cancel) {}
            Button("导入") {
                Task {
                    await plugins.importAddress(address, tunnel: tunnel)
                }
            }
        } message: {
            Text("只支持 https 地址。插件里的脚本不会自动运行，需要逐个允许。")
        }
        .confirmationDialog(
            deletionTitle,
            isPresented: Binding(get: { !deleting.isEmpty }, set: { if !$0 { deleting = [] } }),
            titleVisibility: .visible
        ) {
            Button("删除", role: .destructive) {
                remove(deleting)
            }
        } message: {
            Text("插件及其允许过的脚本不再生效。")
        }
        .task {
            loadPlugins(plugins)
            #if DEBUG
            if TunnelController.isDemo, UserDefaults.standard.string(forKey: "AnixOpsSubpage") == "plugin" {
                // Screenshots: the first plugin is selected, so the inspector shows it.
                selection = plugins.library.plugins.first.map { [$0.id] } ?? []
            }
            #endif
        }
    }

    private var statusBar: some View {
        MacStatusBar {
            let all = plugins.library.plugins
            if !selection.isEmpty {
                Text("已选 \(selection.count) 项")
                Text(verbatim: "·")
            }
            Text("共 \(all.count) 个插件，\(all.filter(\.isEnabled).count) 个已启用")
        }
    }

    private var deletionTitle: LocalizedStringKey {
        deleting.count == 1 ? "删除插件“\(deleting[0].name)”？" : "删除 \(deleting.count) 个插件？"
    }

    /// Deletes, then says so by name; 撤销 imports the same texts again.
    private func remove(_ removed: [MitmPlugin]) {
        selection.subtract(removed.map(\.id))
        Task {
            await plugins.remove(removed.map(\.id), tunnel: tunnel)
            let text = removed.count == 1
                ? String(localized: "已删除“\(removed[0].name)”")
                : String(localized: "已删除 \(removed.count) 项")
            feedback = MacFeedback(text: text) {
                Task {
                    for plugin in removed {
                        await plugins.importText(plugin.text, name: plugin.name, sourceURL: plugin.sourceURL, tunnel: tunnel)
                    }
                }
            }
        }
    }
}

/// 映射: the Map Local and Map Remote entries as a table, the selected one edited in the inspector, a new one in a
/// sheet.
private struct MacMappingsPage: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @AppStorage("mac.table.mappings.columns") private var columns: Data?
    @State private var selection: Set<UUID> = []
    @State private var showsInspector = true
    @State private var inspectorFits = true
    @State private var deleting: [DebugMappings.Entry] = []
    @State private var editing: MappingDraft?
    @State private var feedback: MacFeedback?
    @State private var showingRedirects = false

    private var mappings: DebugMappings { tunnel.debugMappings }

    var body: some View {
        MacMappingsTable(tunnel: tunnel, selection: $selection, columns: $columns) { ids in
            request(ids)
        }
        .accessibilityIdentifier("extensions.mappings")
        .macInspector(isPresented: $showsInspector, fits: $inspectorFits) {
            MacMappingInspector(tunnel: tunnel, selection: selection, save: { try await save($0) }) { ids in
                request(ids)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            MacStatusBar {
                if !selection.isEmpty {
                    Text("已选 \(selection.count) 项")
                    Text(verbatim: "·")
                }
                Text("共 \(mappings.entries.count) 条映射，\(mappings.active.count) 条已启用")
            }
        }
        .macFeedback($feedback)
        .toolbar {
            ToolbarItemGroup {
                Menu {
                    Button {
                        editing = MappingDraft(entry: .init(kind: .local, pattern: "https://"), isNew: true)
                    } label: {
                        Label("Map Local（本地应答）", systemImage: "doc.text")
                    }
                    Button {
                        editing = MappingDraft(entry: .init(kind: .remote, pattern: "https://", target: "https://"), isNew: true)
                    } label: {
                        Label("Map Remote（转到其他地址）", systemImage: "arrow.uturn.right")
                    }
                } label: {
                    Label("添加映射…", systemImage: "plus")
                }
                .disabled(mappings.entries.count >= DebugMappings.maxEntries)
                .accessibilityIdentifier("extensions.mapping_add")
                Button {
                    showingRedirects = true
                } label: {
                    Label("流量重定向…", systemImage: "arrow.triangle.turn.up.right.diamond")
                }
                .help("把对某个地址的连接改发到另一个地址")
                .accessibilityIdentifier("extensions.redirects_open")
                Menu {
                    MacResetColumnsButton(stored: $columns)
                } label: {
                    Label("更多", systemImage: "ellipsis.circle")
                }
                MacInspectorToggle(shown: $showsInspector, fits: inspectorFits)
            }
        }
        .macDetailsCommand(shown: $showsInspector)
        .focusedSceneValue(
            \.macPageCommands,
            MacPageCommands(
                addMapping: { editing = MappingDraft(entry: .init(kind: .local, pattern: "https://"), isNew: true) },
                resetColumns: { columns = nil }
            )
        )
        .confirmationDialog(
            deletionTitle,
            isPresented: Binding(get: { !deleting.isEmpty }, set: { if !$0 { deleting = [] } }),
            titleVisibility: .visible
        ) {
            Button("删除映射", role: .destructive) {
                remove(deleting)
            }
        }
        .sheet(isPresented: $showingRedirects) {
            NavigationStack {
                RedirectsView(tunnel: tunnel)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                showingRedirects = false
                            }
                            .keyboardShortcut(.defaultAction)
                        }
                    }
            }
            .formSheetFrame()
            .brandSheet()
            .environment(\.brand, brand)
        }
        .sheet(item: $editing) { draft in
            MappingEditor(draft: draft) { entry in
                try await save(entry)
            }
            .formSheetFrame()
            .brandSheet()
            .environment(\.brand, brand)
            .decryptionConsentAlert(tunnel, inSheet: true)
        }
        .task {
            #if DEBUG
            if TunnelController.isDemo, UserDefaults.standard.string(forKey: "AnixOpsSubpage") == "mappings" {
                // Screenshots: the first mapping is selected, so the inspector shows its editor.
                selection = tunnel.debugMappings.entries.first.map { [$0.id] } ?? []
            }
            #endif
        }
    }

    private func request(_ ids: Set<UUID>) {
        deleting = mappings.entries.filter { ids.contains($0.id) }
    }

    private var deletionTitle: LocalizedStringKey {
        deleting.count == 1
            ? "删除映射“\(MappingsView.title(deleting[0]))”？"
            : "删除 \(deleting.count) 条映射？"
    }

    /// Checks and applies the mappings with `entry` saved; false when the decryption confirmation was cancelled.
    private func save(_ entry: DebugMappings.Entry) async throws -> Bool {
        let next = try mappings.saving(entry)
        try tunnel.checkDebugMappingsBudget(next)
        // Asked while the sheet, if there is one, is still open, so the confirmation shows over it.
        guard await tunnel.allowsDecryption(of: next) else {
            return false
        }
        await tunnel.applyDebugMappings(next)
        return true
    }

    /// Deletes, then says so by name; 撤销 puts the earlier list back.
    private func remove(_ removed: [DebugMappings.Entry]) {
        let previous = mappings
        var next = mappings
        let ids = Set(removed.map(\.id))
        next.entries.removeAll { ids.contains($0.id) }
        selection.subtract(ids)
        Task {
            await tunnel.applyDebugMappings(next)
            let text = removed.count == 1
                ? String(localized: "已删除“\(MappingsView.title(removed[0]))”")
                : String(localized: "已删除 \(removed.count) 项")
            feedback = MacFeedback(text: text) {
                Task {
                    await tunnel.applyDebugMappings(previous)
                }
            }
        }
    }
}

/// HTTPS 解密: the master switch, the root certificate, the decrypted domains (a sheet, never a pushed page) and phone
/// debugging, as a grouped form that fills the width.
private struct MacDecryptionPage: View {
    var tunnel: TunnelController
    @ObservedObject var plugins: PluginsModel
    @Environment(\.brand) private var brand
    @StateObject private var certificate = MacCertificateModel()
    @State private var confirmingRegenerate = false
    @State private var importingRoot = false
    @State private var managingHosts = false
    @State private var exceedsConfig = false

    var body: some View {
        Form {
            Section {
                DecryptionToggle(tunnel: tunnel, model: plugins)
            } footer: {
                VStack(alignment: .leading, spacing: 4) {
                    if exceedsConfig {
                        Text(TunnelController.decryptionExceedsConfigWarning)
                            .foregroundStyle(brand.warning)
                    }
                    Text(plugins.footer)
                }
            }
            certificateSection
            hostsSection
            MacPhoneCaptureSection(tunnel: tunnel)
        }
        .formStyle(.grouped)
        .sheet(isPresented: $managingHosts) {
            NavigationStack {
                DecryptHostsView(tunnel: tunnel)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("完成") {
                                managingHosts = false
                            }
                        }
                    }
            }
            .formSheetFrame()
            .brandSheet()
            .environment(\.brand, brand)
        }
        .confirmationDialog("重新生成根证书？", isPresented: $confirmingRegenerate, titleVisibility: .visible) {
            Button("重新生成", role: .destructive) {
                if certificate.generate() {
                    rootChanged()
                }
                plugins.refreshTrust()
            }
        } message: {
            Text("已连接的隧道自动重新连接并改用新证书。系统要求输入登录密码，撤销这台 Mac 对旧证书的信任；新证书需重新加入钥匙串并信任，其他设备上的旧证书需分别删除。")
        }
        .sheet(isPresented: $importingRoot) {
            MacImportRootSheet { certificatePEM, privateKeyPEM in
                let refused = certificate.importRoot(certificatePEM: certificatePEM, privateKeyPEM: privateKeyPEM)
                if refused == nil {
                    rootChanged()
                }
                plugins.refreshTrust()
                return refused
            }
            .brandSheet()
        }
        .task {
            certificate.load()
            loadPlugins(plugins)
        }
        .task(id: plugins.library) {
            exceedsConfig = tunnel.decryptionExceedsConfig(with: plugins.library)
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            // Coming back from Keychain Access is when trust usually changes.
            certificate.refresh()
            plugins.refreshTrust()
        }
    }

    /// The list of decrypted domains opens in a sheet; the row says how many there are.
    private var hostsSection: some View {
        Section {
            // Centred explicitly: a `LabeledContent` aligns its label and content on the first text baseline, which put
            // the small bordered button 2 pt above the row's centre.
            HStack(alignment: .center, spacing: 8) {
                GeoLabel(title: "解密域名", systemImage: "globe")
                Spacer(minLength: 8)
                Text(hostsSummary)
                    .foregroundStyle(.secondary)
                    .geometryValue()
                Button("管理…") {
                    managingHosts = true
                }
                .geometryButton()
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("extensions.decrypt_hosts")
        } footer: {
            Text("仅解密此处、插件和映射中所列域名，其余 HTTPS 原样转发。")
        }
    }

    private var hostsSummary: String {
        let mappings = tunnel.debugMappings
        let decrypted = mappings.hosts.count
        let excluded = mappings.excludedHosts.count
        if decrypted == 0, excluded == 0 {
            return String(localized: "未添加")
        }
        return excluded == 0
            ? String(localized: "\(decrypted) 个域名")
            : String(localized: "\(decrypted) 个域名，\(excluded) 个排除")
    }

    /// A new root was saved: the tunnel moves to it first (`TunnelController.rootCertificateChanged`), so it never
    /// keeps issuing from a root that is no longer trusted, then this Mac stops trusting the root it replaced.
    private func rootChanged() {
        Task {
            await tunnel.rootCertificateChanged()
            certificate.revokeReplacedRoots()
            plugins.refreshTrust()
        }
    }

    @ViewBuilder
    private var certificateSection: some View {
        Section {
            HStack(spacing: 12) {
                Image(systemName: certificate.state.symbol)
                    .font(.title2)
                    .foregroundStyle(certificate.state == .trusted ? brand.primary : brand.warning)
                VStack(alignment: .leading, spacing: 2) {
                    Text(certificate.state.title)
                        .font(.headline)
                        .uiGeometry(role: .text, name: "key", style: .headline)
                        // The id sits on the status text itself: a merged container has no role ("Unknown role" in the audit).
                        .accessibilityIdentifier("extensions.root_status")
                    Text(certificate.state.detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .uiGeometry(role: .text, name: "note", style: .footnote)
                    if certificate.state == .notTrusted, let reason = certificate.failureReason {
                        Text("系统返回：\(reason)")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                    }
                }
                Spacer(minLength: 8)
                if certificate.authority == nil {
                    Button("生成根证书") {
                        if certificate.generate() {
                            rootChanged()
                        }
                        plugins.refreshTrust()
                    }
                    .geometryButton()
                } else if certificate.state != .trusted {
                    Button("信任证书…") {
                        certificate.trust()
                        plugins.refreshTrust()
                    }
                    .geometryButton()
                    .help("把根证书加入登录钥匙串并设为始终信任，系统会要求输入登录密码。")
                    .accessibilityIdentifier("extensions.root_trust")
                } else {
                    Button("移除信任…") {
                        certificate.removeTrust()
                        plugins.refreshTrust()
                    }
                    .geometryButton()
                    .help("撤销这台 Mac 对根证书的信任并从登录钥匙串删除，系统会要求输入登录密码；根证书本身保留，之后可以再次信任。")
                    .accessibilityIdentifier("extensions.root_remove")
                }
            }

            if let authority = certificate.authority {
                LabeledContent("名称", value: authority.commonName)
                VStack(alignment: .leading, spacing: 4) {
                    Text("SHA-256 指纹")
                    Text(authority.sha256Fingerprint)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("extensions.custom_root_fingerprint")
                }
                HStack {
                    Button("在“钥匙串访问”中打开") {
                        certificate.openInKeychainAccess()
                    }
                    ShareLink(
                        item: CertificateFile(data: authority.certificateDER, name: authority.commonName),
                        preview: SharePreview("\(authority.commonName).cer")
                    ) {
                        Text("导出证书（.cer）")
                    }
                    Spacer()
                    Button("重新检测") {
                        certificate.refresh()
                        plugins.refreshTrust()
                    }
                    Button("重新生成…", role: .destructive) {
                        confirmingRegenerate = true
                    }
                }
            }

            Button("使用自定义根证书…") {
                importingRoot = true
            }
            .geometryButton()
            .accessibilityIdentifier("extensions.custom_root_import")
            .help("替换为团队已有的 CA，各设备信任同一根证书。")

            if let error = certificate.error {
                Text(error)
                    .font(.footnote)
                    .foregroundStyle(brand.danger)
                    .textSelection(.enabled)
            }
        } header: {
            Text("HTTPS 解密证书")
        } footer: {
            Text("证书和私钥只保存在本机钥匙串；重新生成或更换根证书后，已连接的隧道自动重新连接，这台 Mac 撤销对旧证书的信任，其他设备需改装新证书。若“信任证书”未成功，在“钥匙串访问”中将该证书设为“始终信任”；Firefox 使用独立证书列表，需另行导入。")
        }
    }
}

/// The root certificate on a Mac: generated into the shared keychain group (the app hands it to the tunnel
/// extension at start), then added to the login keychain with user trust settings so Safari and Chrome accept it.
@MainActor
final class MacCertificateModel: ObservableObject {
    @Published private(set) var authority: MitmCertificateAuthority?
    @Published private(set) var state = MitmTrustState.notGenerated
    @Published private(set) var failureReason: String?
    @Published private(set) var error: String?
    /// Roots a new one replaced, until `revokeReplacedRoots()` takes this Mac's trust in them back (after the
    /// tunnel moved to the new root).
    private var replacedRoots: [MitmCertificateAuthority] = []

    func load() {
        #if DEBUG
        if TunnelController.isDemo, MitmTrustState.demoRoot != nil {
            authority = try? MitmCertificateAuthority.generate()
            refresh()
            return
        }
        #endif
        do {
            authority = try MitmCertificateStore.load()
            error = nil
        } catch {
            self.error = String(localized: "读取证书失败（\(Self.describe(error))）")
        }
        refresh()
    }

    /// Makes and saves a new root; returns whether it did. The one it replaced waits in `replacedRoots`.
    @discardableResult
    func generate() -> Bool {
        let previous = authority
        do {
            let created = try MitmCertificateAuthority.generate()
            try MitmCertificateStore.save(created)
            authority = created
            error = nil
        } catch {
            self.error = String(localized: "生成证书失败（\(Self.describe(error))）")
            refresh()
            return false
        }
        if let previous {
            replacedRoots.append(previous)
        }
        refresh()
        return true
    }

    /// Replaces the root with the user's own CA (`MitmCertificateAuthority.importing`). Returns the reason it was
    /// refused, or nil once it is saved.
    func importRoot(certificatePEM: String, privateKeyPEM: String) -> String? {
        let imported: MitmCertificateAuthority
        do {
            imported = try MitmCertificateAuthority.importing(certificatePEM: certificatePEM, privateKeyPEM: privateKeyPEM)
        } catch let failure as MitmCertificateAuthority.ImportFailure {
            return Self.describe(failure)
        } catch {
            return Self.describe(error)
        }
        let previous = authority
        do {
            try MitmCertificateStore.save(imported)
        } catch {
            return String(localized: "保存证书失败（\(Self.describe(error))）")
        }
        authority = imported
        self.error = nil
        if let previous {
            replacedRoots.append(previous)
        }
        refresh()
        return nil
    }

    /// Takes this Mac's trust in every replaced root back, trust setting first and then the login keychain item
    /// (`MitmRootRevocation`): deleting only the item would leave the old root trusted. macOS asks for the login
    /// password; when the trust stays, the page says where to remove it by hand.
    func revokeReplacedRoots() {
        let roots = replacedRoots
        replacedRoots = []
        var problems: [String] = []
        for root in roots {
            let store = MitmRootRevocation.SystemTrustStore { _ in root.evaluateTrust().state == .trusted }
            guard let outcome = MitmRootRevocation.revoke(
                previous: root.certificateDER, current: authority?.certificateDER, store: store
            ) else {
                continue
            }
            if let problem = Self.describe(outcome, name: root.commonName) {
                problems.append(problem)
            }
        }
        if !problems.isEmpty {
            error = problems.joined(separator: "\n")
        }
        refresh()
    }

    /// 移除信任 (清单 E1): takes this Mac's trust in the current root back, trust setting first and then the login
    /// keychain item, the same steps as for a replaced root. The root itself stays with the app, so it can be trusted
    /// again. macOS asks for the login password; when the trust stays, the page says where to remove it by hand.
    func removeTrust() {
        guard let authority else {
            return
        }
        let store = MitmRootRevocation.SystemTrustStore { _ in authority.evaluateTrust().state == .trusted }
        error = nil
        if let outcome = MitmRootRevocation.revoke(previous: authority.certificateDER, current: nil, store: store) {
            error = Self.describeRemoval(outcome)
        }
        refresh()
    }

    private static func describeRemoval(_ outcome: MitmRootRevocation.Outcome) -> String? {
        switch outcome {
        case .revoked:
            return nil
        case .cancelled:
            return String(localized: "已取消，这台 Mac 仍信任根证书。")
        case let .failed(status):
            let code = "OSStatus \(status)"
            return String(localized: "无法撤销对根证书的信任（\(code)）。请在“钥匙串访问”中把它的信任改回“使用系统默认”。")
        case .stillTrusted:
            return String(localized: "根证书仍受这台 Mac 信任，信任设置不在当前用户名下，App 无权更改。请在“钥匙串访问”的“系统”钥匙串中删除它。")
        case let .itemKept(status):
            let code = "OSStatus \(status)"
            return String(localized: "已撤销对根证书的信任，但没能把它从登录钥匙串删除（\(code)），可以在“钥匙串访问”中手动删除。")
        }
    }

    private static func describe(_ outcome: MitmRootRevocation.Outcome, name: String) -> String? {
        switch outcome {
        case .revoked:
            return nil
        case .cancelled:
            return String(localized: "已取消。旧证书“\(name)”仍受这台 Mac 信任：在“钥匙串访问”中找到它，删除它或把信任改回“使用系统默认”。")
        case let .failed(status):
            let code = "OSStatus \(status)"
            return String(localized: "无法撤销对旧证书“\(name)”的信任（\(code)）。请在“钥匙串访问”中删除这张证书。")
        case .stillTrusted:
            return String(localized: "旧证书“\(name)”仍受这台 Mac 信任，信任设置不在当前用户名下，App 无权更改。请在“钥匙串访问”的“系统”钥匙串中删除它。")
        case let .itemKept(status):
            let code = "OSStatus \(status)"
            return String(localized: "已撤销对旧证书“\(name)”的信任，但没能把它从钥匙串删除（\(code)），可以在“钥匙串访问”中手动删除。")
        }
    }

    func refresh() {
        let evaluation = authority?.evaluateTrust()
        state = evaluation?.state ?? .notGenerated
        failureReason = evaluation?.failureReason
        #if DEBUG
        if TunnelController.isDemo, authority != nil, let demo = MitmTrustState.demoRoot {
            state = demo
            failureReason = nil
        }
        #endif
    }

    /// Adds the root to the login keychain and marks it always trusted for this user. macOS asks for the login
    /// password itself; when it refuses, the page points to Keychain Access instead.
    func trust() {
        guard let authority, let certificate = SecCertificateCreateWithData(nil, authority.certificateDER as CFData) else {
            return
        }
        let added = SecItemAdd(Self.query(certificate) as CFDictionary, nil)
        guard added == errSecSuccess || added == errSecDuplicateItem else {
            error = String(localized: "无法把证书加入钥匙串（OSStatus \(added)），请用“钥匙串访问”手动信任。")
            return
        }
        let trusted = SecTrustSettingsSetTrustSettings(certificate, .user, nil)
        if trusted == errSecSuccess {
            error = nil
        } else if trusted == errSecAuthFailed || trusted == errAuthorizationCanceled {
            error = String(localized: "已取消。证书已加入钥匙串，但尚未设为始终信任。")
        } else {
            error = String(localized: "无法设置信任（OSStatus \(trusted)），请用“钥匙串访问”手动信任。")
        }
        refresh()
    }

    /// Hands a copy of the certificate to Keychain Access, which imports it and shows it for the trust setting.
    func openInKeychainAccess() {
        guard let authority else {
            return
        }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(authority.commonName).cer")
        do {
            try authority.certificateDER.write(to: url, options: .atomic)
        } catch {
            self.error = String(localized: "无法导出证书文件")
            return
        }
        if !NSWorkspace.shared.open(url) {
            error = String(localized: "无法打开“钥匙串访问”，请导出证书后双击打开。")
        }
    }

    /// The certificate in the login keychain, where trust evaluation finds the anchor (not the data protection
    /// keychain that holds the private key).
    private static func query(_ certificate: SecCertificate) -> [String: Any] {
        [
            kSecClass as String: kSecClassCertificate,
            kSecValueRef as String: certificate,
        ]
    }

    private static func describe(_ failure: MitmCertificateAuthority.ImportFailure) -> String {
        switch failure {
        case .notCertificate:
            return String(localized: "没有读到证书，请粘贴以 BEGIN CERTIFICATE 开头的 PEM 文本。")
        case .notCertificateAuthority:
            return String(localized: "这张证书不是 CA 证书，不能用来签发其他证书。")
        case .unsupportedKey:
            return String(localized: "私钥需要是 P-256（prime256v1）的 PEM 私钥，以 BEGIN PRIVATE KEY 或 BEGIN EC PRIVATE KEY 开头。")
        case .keyMismatch:
            return String(localized: "私钥和证书不是一对。")
        }
    }

    private static func describe(_ error: Error) -> String {
        if let failure = error as? MitmCertificateStore.Failure {
            return "OSStatus \(failure.status)"
        }
        return String(describing: error)
    }
}

/// Pasting a team CA: the PEM certificate and its P-256 private key, checked before anything is replaced.
private struct MacImportRootSheet: View {
    /// Saves the pair; returns why it was refused, or nil on success.
    var save: (String, String) -> String?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var certificatePEM = ""
    @State private var privateKeyPEM = ""
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("使用自定义根证书")
                .font(.headline)
            Text("粘贴 PEM 格式的 CA 证书和它的私钥。私钥需为 P-256（prime256v1）密钥，只保存在本机钥匙串；替换后已连接的隧道自动重新连接，这台 Mac 撤销对旧证书的信任（需要登录密码）。")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Text("CA 证书")
            editor($certificatePEM, label: "CA 证书")
            Text("私钥")
            editor($privateKeyPEM, label: "私钥")
            if let failure {
                Text(failure)
                    .font(.footnote)
                    .foregroundStyle(brand.danger)
                    .textSelection(.enabled)
            }
            HStack {
                Spacer()
                Button("取消", role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                Button("替换根证书") {
                    if let reason = save(certificatePEM, privateKeyPEM) {
                        failure = reason
                    } else {
                        dismiss()
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(certificatePEM.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    || privateKeyPEM.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 520)
    }

    private func editor(_ text: Binding<String>, label: LocalizedStringKey) -> some View {
        TextEditor(text: text)
            .font(.system(.caption, design: .monospaced))
            .autocorrectionDisabled()
            .frame(height: 110)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(.quaternary))
            .accessibilityLabel(label)
    }
}
