import NetworkCoreBridge
import SwiftUI
import UniformTypeIdentifiers
import UserNotifications
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The plugin part of the "扩展" tab: Loon plugin import (file, clipboard or
/// address), the list, and the scripts those plugins name, each run only after the user allows it. The macOS
/// extensions page shows the same section.
struct PluginsSection: View {
    @Environment(\.brand) private var brand
    @Environment(\.scenePhase) private var scenePhase
    var tunnel: TunnelController
    @ObservedObject var model: PluginsModel
    @State private var importingFile = false
    @State private var enteringAddress = false
    @State private var address = ""
    @State private var pendingScript: MitmScriptReference?
    /// Per view session; a long list shows its first `collapsedCount` rows until the user asks for all of them.
    @State private var showsAllPlugins = false
    @State private var showsAllScripts = false

    /// How many plugins or scripts show before the rest fold behind "显示全部".
    static let collapsedCount = 5

    var body: some View {
        pluginSection
        if !model.scriptReferences.isEmpty {
            scriptSection
        }
    }

    private var pluginSection: some View {
        Section {
            // A prefix of the list, so the offsets of `onDelete` below still index the full array.
            ForEach(visible(model.library.plugins, showsAll: showsAllPlugins)) { plugin in
                PluginRow(plugin: plugin) { enabled in
                    Task { await model.setEnabled(enabled, for: plugin.id, tunnel: tunnel) }
                }
                .accessibilityID(plugin.id == model.library.plugins.first?.id ? "extensions.plugins" : nil)
                // macOS has no swipe to delete.
                .contextMenu {
                    Button("删除", role: .destructive) {
                        Task { await model.remove([plugin.id], tunnel: tunnel) }
                    }
                }
                .listRowBackground(brand.surface)
                if !plugin.redirects.isEmpty {
                    PluginRedirectToggle(tunnel: tunnel, model: model, plugin: plugin)
                        .listRowBackground(brand.surface)
                }
            }
            .onDelete { offsets in
                let ids = offsets.map { model.library.plugins[$0].id }
                Task { await model.remove(ids, tunnel: tunnel) }
            }
            foldRow(count: model.library.plugins.count, noun: .plugins, showsAll: $showsAllPlugins)

            Menu {
                Button {
                    importingFile = true
                } label: {
                    Label("从文件导入", systemImage: "doc")
                }
                Button {
                    Task { await model.importText(Self.clipboardText, name: nil, tunnel: tunnel) }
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
                Label(model.isDownloading ? "正在下载…" : "导入插件", systemImage: "plus")
            }
            .disabled(model.isDownloading)
            .accessibilityIdentifier("extensions.plugin_import")
            .listRowBackground(brand.surface)
        } header: {
            Text("插件")
                .brandChromeText()
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                // Within the 8 MB decryption budget but over the engine config this version takes.
                if tunnel.decryptionExceedsConfig(with: model.library) {
                    Text(TunnelController.decryptionExceedsConfigWarning)
                        .foregroundStyle(brand.warning)
                }
                Text(model.footer)
                    .brandChromeText()
            }
        }
        .pluginRedirectReview(model, tunnel: tunnel)
        .fileImporter(isPresented: $importingFile, allowedContentTypes: PluginsModel.contentTypes) { result in
            Task { await model.importFile(result, tunnel: tunnel) }
        }
        .alert("从网址导入插件", isPresented: $enteringAddress) {
            TextField("https://", text: $address)
                #if os(iOS)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                #endif
                .autocorrectionDisabled()
            Button("取消", role: .cancel) {}
            Button("导入") {
                Task { await model.importAddress(address, tunnel: tunnel) }
            }
        } message: {
            Text("只支持 https 地址。插件里的脚本不会自动运行，需要逐个允许。")
        }
        .task {
            #if DEBUG
            // The demo's made-up plugins (the Mac's plugin page does the same), so the list has a row.
            if TunnelController.isDemo {
                if model.library.plugins.isEmpty {
                    model.loadDemo()
                }
                return
            }
            #endif
            model.load()
        }
        .onAppear {
            // Coming back from the certificate page.
            model.refreshTrust()
        }
        .onChange(of: scenePhase) { _, phase in
            // Returning from Settings is when trust usually changes.
            if phase == .active {
                model.refreshTrust()
            }
        }
    }

    private var scriptSection: some View {
        Section {
            ForEach(visible(model.scriptReferences, showsAll: showsAllScripts), id: \.path) { reference in
                ScriptRow(reference: reference, allowed: model.scripts.scripts[reference.path]) {
                    pendingScript = reference
                }
                .disabled(model.isDownloading)
                #if os(iOS)
                .swipeActions {
                    if model.scripts.scripts[reference.path] != nil {
                        Button("撤销", role: .destructive) {
                            Task { await model.revoke(reference.path, tunnel: tunnel) }
                        }
                    }
                }
                #endif
                .contextMenu {
                    if model.scripts.scripts[reference.path] != nil {
                        Button("撤销", role: .destructive) {
                            Task { await model.revoke(reference.path, tunnel: tunnel) }
                        }
                    }
                }
                .listRowBackground(brand.surface)
            }
            foldRow(count: model.scriptReferences.count, noun: .scripts, showsAll: $showsAllScripts)
        } header: {
            Text("脚本")
                .brandChromeText()
        } footer: {
            Text("脚本在隧道内的 QuickJS 中运行，可以读取和修改所在插件 [MITM] 主机的请求和响应，不能自行联网。只运行允许时下载的那一份；\(Self.revokeHint)")
                .brandChromeText()
        }
        .confirmationDialog(
            "允许运行这个脚本？",
            isPresented: Binding(get: { pendingScript != nil }, set: { if !$0 { pendingScript = nil } }),
            titleVisibility: .visible,
            presenting: pendingScript
        ) { reference in
            Button("下载并允许") {
                Task { await model.allow(reference, tunnel: tunnel) }
            }
            Button("取消", role: .cancel) {}
        } message: { reference in
            Text("将从 \(reference.url?.absoluteString ?? reference.path) 下载。脚本可查看和改写解密后的流量，请只允许信任的来源；地址内容变更后需重新允许。")
        }
    }
}

extension PluginsSection {
    fileprivate enum FoldNoun {
        case plugins
        case scripts
    }

    /// The first `collapsedCount` rows, or all of them.
    fileprivate func visible<Row>(_ rows: [Row], showsAll: Bool) -> [Row] {
        showsAll ? rows : Array(rows.prefix(Self.collapsedCount))
    }

    /// The row that expands a folded list in place and folds it again; nothing for a short list.
    @ViewBuilder
    fileprivate func foldRow(count: Int, noun: FoldNoun, showsAll: Binding<Bool>) -> some View {
        if count > Self.collapsedCount {
            Button {
                showsAll.wrappedValue.toggle()
            } label: {
                if showsAll.wrappedValue {
                    Text("收起")
                } else {
                    switch noun {
                    case .plugins:
                        Text("显示全部 \(count) 个插件")
                    case .scripts:
                        Text("显示全部 \(count) 个脚本")
                    }
                }
            }
            .buttonStyle(.borderless)
            .listRowBackground(brand.surface)
        }
    }

    fileprivate static var clipboardText: String? {
        #if os(iOS)
        UIPasteboard.general.string
        #else
        NSPasteboard.general.string(forType: .string)
        #endif
    }

    fileprivate static var revokeHint: String {
        #if os(iOS)
        String(localized: "左滑撤销。")
        #else
        String(localized: "右键撤销。")
        #endif
    }
}

/// The HTTPS decryption master switch, its own row on the extensions page beside the certificate (it used to sit
/// inside the plugin list). The first-use confirmation is the root view's alert (`decryptionConsentAlert`), which
/// `setMasterEnabled` asks through `tunnel.requireDecryptionConsent()`, so it fires wherever the switch sits.
struct DecryptionToggle: View {
    var tunnel: TunnelController
    @ObservedObject var model: PluginsModel
    @Environment(\.brand) private var brand

    var body: some View {
        Toggle(isOn: Binding(
            get: { model.library.isEnabled },
            set: { enabled in Task { await model.setMasterEnabled(enabled, tunnel: tunnel) } }
        )) {
            Text("HTTPS 解密").uiGeometry(role: .text, name: "key", style: .body)
        }
        .toggleStyle(.switch)
        .switchRowInset()
        .listRowBackground(brand.surface)
    }
}

private struct ScriptRow: View {
    let reference: MitmScriptReference
    let allowed: MitmScript?
    let allow: () -> Void

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(reference.tag ?? reference.url?.lastPathComponent ?? reference.path)
                Text(detail)
                    .font(.footnote)
                    .brandSecondaryText()
                    .lineLimit(2)
            }
            Spacer()
            if allowed == nil, reference.url != nil {
                Button("允许", action: allow)
                    .buttonStyle(.bordered)
            }
        }
    }

    private var detail: String {
        if let allowed {
            return String(localized: "已允许 · \(String(allowed.sha256.prefix(12))) · \(allowed.allowedAt.formatted(date: .abbreviated, time: .omitted))")
        }
        if reference.url == nil {
            return String(localized: "不会运行：脚本地址不是 https")
        }
        return String(localized: "未允许，不会运行 · \(reference.url?.host() ?? "")")
    }
}

private struct PluginRow: View {
    let plugin: MitmPlugin
    let setEnabled: (Bool) -> Void

    var body: some View {
        Toggle(isOn: Binding(get: { plugin.isEnabled }, set: setEnabled)) {
            VStack(alignment: .leading, spacing: 2) {
                Text(plugin.name)
                Text(Self.detail(plugin.counts))
                    .font(.footnote)
                    .brandSecondaryText()
                    .lineLimit(2)
            }
        }
        .toggleStyle(.switch)
    }

    /// Counted as the kernel imports the plugin (any format); plugins not inspected yet are counted by section.
    private static func detail(_ counts: MitmPluginCounts) -> String {
        var parts = [String(localized: "\(counts.hostnames) 个主机")]
        switch counts.source {
        case let .kernel(applied, unsupported):
            parts.append(String(localized: "\(applied) 行生效"))
            if unsupported > 0 {
                parts.append(String(localized: "\(unsupported) 行不支持"))
            }
            if counts.scripts > 0 {
                parts.append(String(localized: "\(counts.scripts) 个脚本"))
            }
        case let .sections(rewrites, rules):
            parts.append(String(localized: "\(rewrites) 条重写"))
            if counts.scripts > 0 {
                parts.append(String(localized: "\(counts.scripts) 个脚本"))
            }
            if rules > 0 {
                parts.append(String(localized: "\(rules) 条分流规则"))
            }
        }
        return parts.joined(separator: " · ")
    }
}

@MainActor
final class PluginsModel: ObservableObject {
    /// Loon plugins usually end in `.plugin` or `.lpx`; any text file is accepted.
    static let contentTypes: [UTType] = [.plainText, .text, .data]

    @Published private(set) var library = MitmPluginLibrary()
    @Published private(set) var scripts = MitmScriptLibrary()
    /// Downloaded `[Map Local]` bodies; data, so fetched on import without asking.
    private var resources = MitmResourceLibrary()
    @Published private(set) var trustState = MitmTrustState.notGenerated
    @Published private(set) var note: String?
    @Published private(set) var isDownloading = false
    /// The redirect question waiting for its answer (`pluginRedirectReview(_:tunnel:)`).
    @Published var redirectReview: PluginRedirectReview?

    func load() {
        do {
            var loaded = try MitmPluginLibrary.load(from: MitmPluginLibrary.defaultURL)
            // Plugins imported before the kernel inspected them: inspect once and keep the result.
            if loaded.inspectMissing(MitmPluginInspector.inspect) {
                try? loaded.save(to: MitmPluginLibrary.defaultURL)
            }
            library = loaded
            scripts = try MitmScriptLibrary.load(from: MitmScriptLibrary.defaultURL)
            resources = (try? MitmResourceLibrary.load(from: MitmResourceLibrary.defaultURL)) ?? MitmResourceLibrary()
        } catch {
            note = String(localized: "读取插件列表失败")
        }
        refreshTrust()
    }

    /// The trust state was read once when the tab opened, so trusting the root in Settings left the switch
    /// locked. Re-read it whenever the section shows again or the app comes back to the foreground.
    func refreshTrust() {
        trustState = (try? MitmCertificateStore.load())?.trustState() ?? .notGenerated
        if trustState == .trusted, note == Self.untrustedNote {
            note = nil
        }
    }

    private static var untrustedNote: String {
        String(localized: "证书尚未被信任，请先完成证书设置。")
    }

    /// Scripts named by the enabled plugins, without repeats.
    var scriptReferences: [MitmScriptReference] {
        var seen: Set<String> = []
        return library.plugins.filter(\.isEnabled).flatMap(\.scriptReferences).filter { seen.insert($0.path).inserted }
    }

    var footer: String {
        if let note {
            return note
        }
        switch trustState {
        case .trusted:
            return String(localized: "插件只解密自己 [MITM] 列出的主机，解密域名和映射另行生效；明文 HTTP 全部交给插件处理，仅支持 HTTP/1.1。使用前需先连接 VPN。")
        case .notTrusted, .notGenerated:
            return String(localized: "开启前请先在上面生成并信任 HTTPS 解密证书。")
        }
    }

    func setMasterEnabled(_ enabled: Bool, tunnel: TunnelController) async {
        // The first time, the HTTPS decryption terms are confirmed first (the root view's alert).
        if enabled, !(await tunnel.requireDecryptionConsent()) {
            return
        }
        if enabled {
            refreshTrust()
            guard trustState == .trusted else {
                note = Self.untrustedNote
                return
            }
        }
        var next = library
        next.isEnabled = enabled
        // Plugins enabled under the switch, with the debug mappings, must fit the engine's decryption budget.
        if enabled {
            do {
                try next.checkBudget(reserving: tunnel.debugMappings.pluginBytes)
            } catch {
                note = Self.describe(error)
                return
            }
        }
        await commit(next, tunnel: tunnel)
        if enabled {
            await fetchMissingResources(tunnel: tunnel)
        }
    }

    func setEnabled(_ enabled: Bool, for id: UUID, tunnel: TunnelController) async {
        // Rules that redirect traffic are shown first; the plugin turns on with the answer.
        if enabled, let plugin = library.plugins.first(where: { $0.id == id }), !plugin.redirects.isEmpty,
           !plugin.redirectsApproved
        {
            redirectReview = PluginRedirectReview(plugin: plugin, enabling: true)
            return
        }
        var next = library
        do {
            try next.setEnabled(enabled, for: id, reserving: tunnel.debugMappings.pluginBytes)
        } catch {
            note = Self.describe(error)
            return
        }
        await commit(next, tunnel: tunnel)
        if enabled {
            await fetchMissingResources(tunnel: tunnel)
        }
    }

    /// Allows the rules the user was shown, or not, and turns the plugin on when the question came from its switch.
    func answer(_ review: PluginRedirectReview, allow: Bool, tunnel: TunnelController) async {
        var next = library
        next.approveRedirects(allow ? review.rules.map(\.rule) : [], for: review.id)
        if review.enabling {
            do {
                try next.setEnabled(true, for: review.id, reserving: tunnel.debugMappings.pluginBytes)
            } catch {
                note = Self.describe(error)
                return
            }
        }
        await commit(next, tunnel: tunnel)
        if review.enabling {
            await fetchMissingResources(tunnel: tunnel)
        }
    }

    /// The redirect switch of one plugin: turning it on asks with the rules shown, turning it off is at once.
    func setRedirectsAllowed(_ allowed: Bool, for id: UUID, tunnel: TunnelController) async {
        if allowed {
            redirectReview = library.plugins.first { $0.id == id }.map {
                PluginRedirectReview(plugin: $0, enabling: false)
            }
            return
        }
        var next = library
        next.approveRedirects([], for: id)
        await commit(next, tunnel: tunnel)
    }

    func remove(_ ids: [UUID], tunnel: TunnelController) async {
        var next = library
        ids.forEach { next.remove($0) }
        await commit(next, tunnel: tunnel)
    }

    func importFile(_ result: Result<URL, Error>, tunnel: TunnelController) async {
        guard case let .success(url) = result else {
            note = String(localized: "没有读取到文件")
            return
        }
        let scoped = url.startAccessingSecurityScopedResource()
        defer {
            if scoped {
                url.stopAccessingSecurityScopedResource()
            }
        }
        guard let data = try? Data(contentsOf: url), data.count <= MitmPlugin.maxBytes,
              let text = String(data: data, encoding: .utf8)
        else {
            note = String(localized: "文件不是 UTF-8 文本或超过 8 MB")
            return
        }
        await importText(text, name: url.deletingPathExtension().lastPathComponent, tunnel: tunnel)
    }

    func importText(_ text: String?, name: String?, sourceURL: URL? = nil, tunnel: TunnelController) async {
        guard let text else {
            note = String(localized: "剪贴板里没有文本")
            return
        }
        var next = library
        let imported: MitmPlugin
        do {
            let plugin = try MitmPlugin(
                text: text,
                fallbackName: name ?? String(localized: "未命名插件"),
                sourceURL: sourceURL,
                inspection: MitmPluginInspector.inspect(text)
            )
            try next.add(plugin, reserving: tunnel.debugMappings.pluginBytes)
            imported = plugin
        } catch {
            note = Self.describe(error)
            return
        }
        await commit(next, tunnel: tunnel)
        await fetchMissingResources(tunnel: tunnel)
        // An import is on already, without its redirects until the user allows them.
        if !imported.redirects.isEmpty, library.plugins.contains(where: { $0.id == imported.id }) {
            redirectReview = PluginRedirectReview(plugin: imported, enabling: false)
        }
    }

    /// Downloads the `[Map Local]` bodies the enabled plugins name and does not have yet. A body that fails to
    /// download leaves its line answering nothing; the note says so.
    func fetchMissingResources(tunnel: TunnelController) async {
        var next = resources
        var fetched = false
        for reference in library.activeDataReferences where next.items[reference.path] == nil {
            guard let url = reference.url,
                  let data = await download(url, maxBytes: MitmResourceLibrary.maxBytes, kind: String(localized: "插件数据"))
            else {
                continue
            }
            next.store(data, for: reference.path)
            fetched = true
        }
        if fetched {
            await commit(library, resources: next, tunnel: tunnel)
        }
    }

    /// Downloads a plugin the user typed the address of. Its scripts are listed but not fetched.
    func importAddress(_ address: String, tunnel: TunnelController) async {
        guard let url = URL(string: address.trimmingCharacters(in: .whitespacesAndNewlines)),
              url.scheme?.lowercased() == "https", url.host() != nil
        else {
            note = String(localized: "请输入 https 开头的插件地址")
            return
        }
        guard let data = await download(url, maxBytes: MitmPlugin.maxBytes, kind: String(localized: "插件")) else {
            return
        }
        guard let text = String(data: data, encoding: .utf8) else {
            note = String(localized: "插件不是 UTF-8 文本")
            return
        }
        await importText(text, name: url.deletingPathExtension().lastPathComponent, sourceURL: url, tunnel: tunnel)
    }

    /// Downloads the script the user just agreed to and pins that copy.
    func allow(_ reference: MitmScriptReference, tunnel: TunnelController) async {
        guard let url = reference.url else {
            note = String(localized: "脚本地址不是 https，无法下载")
            return
        }
        guard let data = await download(url, maxBytes: MitmScript.maxBytes, kind: String(localized: "脚本")) else {
            return
        }
        var next = scripts
        do {
            next.allow(try MitmScript(path: reference.path, url: url, data: data))
            _ = try next.sources(for: library.activeScriptReferences)
        } catch {
            note = Self.describe(error)
            return
        }
        await commit(library, scripts: next, tunnel: tunnel)
        // Scripts report through notifications (sign-in results and the like); the tunnel shows them.
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
    }

    func revoke(_ path: String, tunnel: TunnelController) async {
        var next = scripts
        next.revoke(path)
        await commit(library, scripts: next, tunnel: tunnel)
    }

    private func download(_ url: URL, maxBytes: Int, kind: String) async -> Data? {
        isDownloading = true
        defer { isDownloading = false }
        do {
            return try await MitmDownload.fetch(url, maxBytes: maxBytes)
        } catch MitmDownload.Failure.tooLarge {
            note = String(localized: "\(kind)超过 \(maxBytes / 1024) KB")
        } catch MitmDownload.Failure.notHTTPS {
            note = String(localized: "\(kind)地址不是 https，或被重定向到非 https 地址")
        } catch let MitmDownload.Failure.status(code) {
            note = String(localized: "下载\(kind)失败（HTTP \(code)）")
        } catch {
            note = String(localized: "下载\(kind)失败，请检查网络和地址")
        }
        return nil
    }

    /// Saves the lists, then hands the enabled plugins and their allowed scripts to the tunnel profile.
    private func commit(
        _ next: MitmPluginLibrary,
        scripts nextScripts: MitmScriptLibrary? = nil,
        resources nextResources: MitmResourceLibrary? = nil,
        tunnel: TunnelController
    ) async {
        let nextScripts = nextScripts ?? scripts
        var nextResources = nextResources ?? resources
        nextResources.keep(only: next.allDataPaths)
        let sources: [String: String]
        do {
            sources = try nextScripts.sources(for: next.activeScriptReferences)
        } catch {
            note = Self.describe(error)
            return
        }
        do {
            try next.save(to: MitmPluginLibrary.defaultURL)
            try nextScripts.save(to: MitmScriptLibrary.defaultURL)
            try nextResources.save(to: MitmResourceLibrary.defaultURL)
        } catch {
            note = String(localized: "保存插件列表失败")
            return
        }
        library = next
        scripts = nextScripts
        resources = nextResources
        let changed = await tunnel.applyMitmPlugins(
            next.activeTexts,
            scripts: sources,
            resources: nextResources.data(for: next.activeDataReferences.map(\.path))
        )
        note = changed && tunnel.isConnected ? String(localized: "已保存，隧道正在重新连接。") : nil
    }

    private static func describe(_ error: Error) -> String {
        switch error {
        case MitmPluginError.empty:
            return String(localized: "插件内容为空")
        case MitmPluginError.tooLarge:
            return String(localized: "插件超过 8 MB")
        case MitmPluginError.nothingToApply:
            return String(localized: "没有找到可用的重写、脚本或 [MITM] 主机")
        case MitmPluginError.libraryFull:
            return String(localized: "启用的插件和调试映射合计超过 8 MB，请先停用一些插件或减少映射响应体")
        case MitmScriptError.tooLarge:
            return String(localized: "脚本超过 4 MB")
        case MitmScriptError.notText, MitmScriptError.notHTTPS:
            return String(localized: "下载到的内容不是脚本文本")
        case MitmScriptError.libraryFull:
            return String(localized: "已允许的脚本合计超过 8 MB，请先撤销一些脚本或停用插件")
        default:
            return String(localized: "导入失败")
        }
    }
}

/// The confirmation asked the first time HTTPS decryption starts (`DecryptionConsent`, TERMS.md section 4), for every
/// way of starting it (`TunnelController.requireDecryptionConsent()`). The root view carries it (`RootView`,
/// `MacRootView`); an editor sheet carries it too (`inSheet`), because an alert cannot show behind a sheet.
private struct DecryptionConsentAlert: ViewModifier {
    var tunnel: TunnelController
    var inSheet: Bool
    @State private var id = UUID()

    private var presented: Bool {
        guard tunnel.asksDecryptionConsent else {
            return false
        }
        return inSheet ? tunnel.decryptionConsentSheets.last == id : tunnel.decryptionConsentSheets.isEmpty
    }

    func body(content: Content) -> some View {
        content
            .onAppear {
                if inSheet {
                    tunnel.addDecryptionConsentSheet(id)
                }
            }
            .onDisappear {
                if inSheet {
                    tunnel.removeDecryptionConsentSheet(id)
                }
            }
            .alert(
                "开启 HTTPS 解密前请确认",
                isPresented: Binding(
                    get: { presented },
                    set: { shown in
                        // The buttons answer. Any other way the alert goes away counts as cancelling; it runs after
                        // the button's own answer, which then wins (`answerDecryptionConsent` takes only the first).
                        if !shown {
                            Task { @MainActor in
                                tunnel.answerDecryptionConsent(false)
                            }
                        }
                    }
                )
            ) {
                Button("取消", role: .cancel) {
                    tunnel.answerDecryptionConsent(false)
                }
                Button("我确认，开启") {
                    tunnel.answerDecryptionConsent(true)
                }
                .accessibilityIdentifier("extensions.decrypt_consent")
            } message: {
                Text("只解密本人设备上的流量，或有权调试的应用、设备和网络的流量；不抓取、不解密他人的流量；解密后的内容可能含有密码和个人信息，只保存在本机，导出或分享前请先脱敏。详见用户协议第 4 节。")
            }
    }
}

extension View {
    /// Shows the HTTPS decryption confirmation when an action asks for it (`DecryptionConsentAlert`).
    func decryptionConsentAlert(_ tunnel: TunnelController, inSheet: Bool = false) -> some View {
        modifier(DecryptionConsentAlert(tunnel: tunnel, inSheet: inSheet))
    }
}

#if DEBUG
/// Demo data for screenshots (`-AnixOpsDemo YES`): three made-up plugins, read from and written to nothing.
extension PluginsModel {
    func loadDemo() {
        var next = MitmPluginLibrary()
        let texts: [(name: String, text: String, url: String?)] = [
            (
                "Web Cleaner",
                """
                #!name=Web Cleaner
                [Rewrite]
                ^https://ads\\.example\\.com/ reject
                ^https://api\\.example\\.com/v1/banner reject-dict
                [Script]
                http-response ^https://api\\.example\\.com/v1/feed script-path=https://scripts.example.com/feed.js, tag=feed
                [MITM]
                hostname = api.example.com, ads.example.com
                """,
                "https://plugins.example.com/clean.plugin"
            ),
            (
                "Header Tidy",
                """
                #!name=Header Tidy
                [Rewrite]
                ^https://news\\.example\\.org/ header-del User-Agent
                [MITM]
                hostname = news.example.org
                """,
                nil
            ),
            (
                "Video Ad Block",
                """
                #!name=Video Ad Block
                [Rewrite]
                ^https://video\\.example\\.net/ad reject
                [MITM]
                hostname = video.example.net
                """,
                "https://plugins.example.com/video.plugin"
            ),
        ]
        for item in texts {
            if let plugin = try? MitmPlugin(text: item.text, fallbackName: item.name, sourceURL: item.url.flatMap(URL.init(string:))) {
                try? next.add(plugin)
            }
        }
        if let last = next.plugins.last {
            try? next.setEnabled(false, for: last.id)
        }
        next.isEnabled = true
        library = next
        scripts = MitmScriptLibrary()
    }
}
#endif
