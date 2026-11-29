import AppKit
import NetworkCoreBridge
import Security
import SwiftUI

/// Extensions: the HTTPS decryption root, phone debugging through this Mac and the same plugin and script section as on iOS. A Mac trusts the root
/// through the login keychain instead of a configuration profile.
struct MacExtensionsPage: View {
    /// The list under the settings: the plugins or the Map Local / Map Remote mappings.
    private enum Tab: Hashable {
        case plugins
        case mappings
    }

    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @StateObject private var certificate = MacCertificateModel()
    @StateObject private var plugins = PluginsModel()
    @State private var confirmingRegenerate = false
    @State private var importingRoot = false
    @State private var tab = Tab.plugins
    @State private var pluginSelection: Set<UUID> = []
    @State private var mappingSelection: Set<UUID> = []
    @State private var showsInspector = true
    @State private var inspectorFits = true
    @State private var importingFile = false
    @State private var enteringAddress = false
    @State private var address = ""
    @State private var deletingPlugins: [MitmPlugin] = []
    @State private var deletingMappings: [DebugMappings.Entry] = []
    @State private var editing: MappingDraft?
    @State private var exceedsConfig = false

    var body: some View {
        VSplitView {
            settings
                .frame(minHeight: 200, idealHeight: 340)
            list
                .frame(minHeight: 180)
        }
        .macInspector(isPresented: $showsInspector, fits: $inspectorFits) {
            Group {
                switch tab {
                case .plugins:
                    MacPluginInspector(tunnel: tunnel, model: plugins, selection: pluginSelection) { ids in
                        requestPluginDeletion(ids)
                    }
                case .mappings:
                    MacMappingInspector(tunnel: tunnel, selection: mappingSelection) { entry in
                        editing = MappingDraft(entry: entry, isNew: false)
                    } delete: { ids in
                        requestMappingDeletion(ids)
                    }
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            statusBar
        }
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker("列表", selection: $tab) {
                    Text("插件").tag(Tab.plugins)
                    Text("映射").tag(Tab.mappings)
                }
                .pickerStyle(.segmented)
            }
            ToolbarItemGroup {
                switch tab {
                case .plugins:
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
                        Label(plugins.isDownloading ? "正在下载…" : "导入插件", systemImage: "plus")
                    }
                    .disabled(plugins.isDownloading)
                case .mappings:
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
                        Label("添加映射", systemImage: "plus")
                    }
                    .disabled(tunnel.debugMappings.entries.count >= DebugMappings.maxEntries)
                }
                MacInspectorToggle(shown: $showsInspector, fits: inspectorFits)
            }
        }
        .macDetailsCommand(shown: $showsInspector)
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
            pluginDeletionTitle,
            isPresented: Binding(get: { !deletingPlugins.isEmpty }, set: { if !$0 { deletingPlugins = [] } }),
            titleVisibility: .visible
        ) {
            Button("删除", role: .destructive) {
                let ids = deletingPlugins.map(\.id)
                pluginSelection.subtract(ids)
                Task {
                    await plugins.remove(ids, tunnel: tunnel)
                }
            }
        } message: {
            Text("插件及其允许过的脚本不再生效。")
        }
        .confirmationDialog(
            mappingDeletionTitle,
            isPresented: Binding(get: { !deletingMappings.isEmpty }, set: { if !$0 { deletingMappings = [] } }),
            titleVisibility: .visible
        ) {
            Button("删除映射", role: .destructive) {
                var next = tunnel.debugMappings
                let ids = Set(deletingMappings.map(\.id))
                next.entries.removeAll { ids.contains($0.id) }
                mappingSelection.subtract(ids)
                Task {
                    await tunnel.applyDebugMappings(next)
                }
            }
        }
        .sheet(item: $editing) { draft in
            MappingEditor(draft: draft) { entry in
                let next = try tunnel.debugMappings.saving(entry)
                try tunnel.checkDebugMappingsBudget(next)
                // Asked while the sheet is still open, so the confirmation shows over it.
                guard await tunnel.allowsDecryption(of: next) else {
                    return false
                }
                await tunnel.applyDebugMappings(next)
                return true
            }
            .formSheetFrame()
            .brandSheet()
            .environment(\.brand, brand)
            .decryptionConsentAlert(tunnel, inSheet: true)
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
            #if DEBUG
            if TunnelController.isDemo {
                // Screenshots: made-up plugins, the first one selected so the inspector shows it.
                plugins.loadDemo()
                if UserDefaults.standard.string(forKey: "AnixOpsSubpage") == "plugin" {
                    pluginSelection = plugins.library.plugins.first.map { [$0.id] } ?? []
                }
                return
            }
            #endif
            plugins.load()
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

    // MARK: Lists

    private var list: some View {
        Group {
            switch tab {
            case .plugins:
                MacPluginsTable(tunnel: tunnel, model: plugins, selection: $pluginSelection) { ids in
                    requestPluginDeletion(ids)
                }
            case .mappings:
                MacMappingsTable(tunnel: tunnel, selection: $mappingSelection) { entry in
                    editing = MappingDraft(entry: entry, isNew: false)
                } delete: { ids in
                    requestMappingDeletion(ids)
                }
            }
        }
    }

    private var statusBar: some View {
        MacStatusBar {
            switch tab {
            case .plugins:
                let all = plugins.library.plugins
                if !pluginSelection.isEmpty {
                    Text("已选 \(pluginSelection.count) 项")
                    Text(verbatim: "·")
                }
                Text("共 \(all.count) 个插件，\(all.filter(\.isEnabled).count) 个已启用")
            case .mappings:
                let count = tunnel.debugMappings.entries.count
                if !mappingSelection.isEmpty {
                    Text("已选 \(mappingSelection.count) 项")
                    Text(verbatim: "·")
                }
                Text("共 \(count) 条映射，\(tunnel.debugMappings.active.count) 条已启用")
            }
        }
    }

    private func requestPluginDeletion(_ ids: Set<UUID>) {
        deletingPlugins = plugins.library.plugins.filter { ids.contains($0.id) }
    }

    private func requestMappingDeletion(_ ids: Set<UUID>) {
        deletingMappings = tunnel.debugMappings.entries.filter { ids.contains($0.id) }
    }

    private var pluginDeletionTitle: LocalizedStringKey {
        deletingPlugins.count == 1
            ? "删除插件“\(deletingPlugins[0].name)”？"
            : "删除 \(deletingPlugins.count) 个插件？"
    }

    private var mappingDeletionTitle: LocalizedStringKey {
        deletingMappings.count == 1
            ? "删除映射“\(MappingsView.title(deletingMappings[0]))”？"
            : "删除 \(deletingMappings.count) 条映射？"
    }

    // MARK: Settings

    /// What is not a list: the master switch, the certificate, the decrypted domains and phone debugging, as one
    /// grouped form that fills the width.
    private var settings: some View {
        Form {
            Section {
                DecryptionToggle(tunnel: tunnel, model: plugins)
            } header: {
                Text("HTTPS 解密")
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
            DecryptHostsSection(tunnel: tunnel)
            MacPhoneCaptureSection(tunnel: tunnel)
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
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
                    Text(certificate.state.detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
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
                } else if certificate.state != .trusted {
                    Button("信任证书…") {
                        certificate.trust()
                        plugins.refreshTrust()
                    }
                    .help("把根证书加入登录钥匙串并设为始终信任，系统会要求输入登录密码。")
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
