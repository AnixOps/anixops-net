import Network
import NetworkCoreBridge
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The extensions (debug mode's "改写" tab, proxy mode's 规则 › 扩展): the HTTPS decryption certificate wizard,
/// local Loon plugins and mappings.
struct ExtensionsView: View {
    @Environment(\.brand) private var brand
    var tunnel: TunnelController
    /// A segment of the 规则 tab, whose navigation stack and title it uses.
    var embedded = false
    /// Embedded, but pushed on another page's stack (抓包记录): it keeps its own title.
    var pushed = false
    @StateObject private var plugins = PluginsModel()

    var body: some View {
        NavigationContainer(embedded: embedded) {
            Form {
                Section {
                    DecryptionToggle(tunnel: tunnel, model: plugins)
                    NavigationLink {
                        CertificateView(tunnel: tunnel)
                    } label: {
                        GeoLabel(title: "HTTPS 解密证书", systemImage: "lock.shield")
                    }
                    .listRowBackground(brand.surface)
                } header: {
                    Text("HTTPS 解密")
                        .brandChromeText()
                } footer: {
                    Text("解密 HTTPS 需要先在本机生成并信任一张根证书。证书和私钥只保存在本机钥匙串。")
                        .brandChromeText()
                }

                DecryptHostsSection(tunnel: tunnel)
                PluginsSection(tunnel: tunnel, model: plugins)
                MappingsSection(tunnel: tunnel)
            }
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            // Debug mode calls the same page "改写" (the user's choice, 2026-11-14).
            .navigationTitle(title)
            .brandBars(brand)
        }
    }

    private var title: LocalizedStringKey {
        if embedded, !pushed {
            return "规则"
        }
        return tunnel.appMode == .debug ? "改写" : "扩展"
    }
}

/// Walks the user through generating the root, installing its profile and turning on full trust, and shows
/// which step the device is at.
struct CertificateView: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = CertificateModel()
    @State private var confirmingRegenerate = false

    var body: some View {
        Form {
            Section {
                HStack(spacing: 12) {
                    Image(systemName: model.state.symbol)
                        .font(.title2)
                        .foregroundStyle(model.state == .trusted ? brand.primary : brand.warning)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.state.title)
                            .font(.headline)
                        Text(model.state.detail)
                            .font(.footnote)
                            .brandSecondaryText()
                        if model.state == .notTrusted, let reason = model.failureReason {
                            Text("系统返回：\(reason)")
                                .font(.caption2)
                                .brandSecondaryText()
                                .textSelection(.enabled)
                        }
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("extensions.root_status")
                .listRowBackground(brand.surface)
            }

            Section {
                step(1, "生成根证书", done: model.authority != nil)
                step(2, "安装描述文件", done: model.state == .trusted, note: "在 Safari 中允许下载，然后到 设置 > 已下载描述文件 安装。")
                step(3, "开启完全信任", done: model.state == .trusted, note: "设置 > 通用 > 关于本机 > 证书信任设置，打开这张证书的开关。名称需与下方一致，旧证书的开关不算。")
            } header: {
                Text("步骤")
                    .brandChromeText()
            }

            Section {
                if model.authority == nil {
                    Button("生成根证书") {
                        generate()
                    }
                } else {
                    Button("安装描述文件") {
                        if let url = model.serveProfile() {
                            openURL(url)
                        }
                    }
                    .accessibilityIdentifier("extensions.root_trust")
                    Button("重新检测信任状态") {
                        model.refresh()
                    }
                }
            }

            if let authority = model.authority {
                Section {
                    LabeledContent("名称") {
                        Text(verbatim: authority.commonName).brandChromeText()
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text("SHA-256 指纹")
                        Text(authority.sha256Fingerprint)
                            .font(.caption2.monospaced())
                            .brandSecondaryText()
                            .textSelection(.enabled)
                    }
                    ShareLink(
                        item: CertificateFile(data: authority.certificateDER, name: authority.commonName),
                        preview: SharePreview("\(authority.commonName).cer")
                    ) {
                        Text("导出证书（.cer）")
                    }
                } header: {
                    Text("证书")
                        .brandChromeText()
                }

                Section {
                    Button("重新生成根证书", role: .destructive) {
                        confirmingRegenerate = true
                    }
                } footer: {
                    Text("重新生成后，已连接的隧道自动重新连接并改用新证书；新证书需重新安装并信任。请在 设置 > 通用 > VPN与设备管理 中删除旧描述文件。")
                        .brandChromeText()
                }
            }

            if let error = model.error {
                Section {
                    Text(error)
                        .font(.footnote)
                        .foregroundStyle(brand.danger)
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("HTTPS 解密证书")
        .confirmationDialog("重新生成根证书？", isPresented: $confirmingRegenerate, titleVisibility: .visible) {
            Button("重新生成", role: .destructive) {
                generate()
            }
        } message: {
            Text("已连接的隧道会自动重新连接并改用新证书。新证书需要重新安装并信任，之后请删除旧描述文件。")
        }
        .task {
            model.load()
        }
        .onChange(of: scenePhase) { _, phase in
            // Returning from Settings is when trust usually changes.
            if phase == .active {
                model.refresh()
            }
        }
    }

    /// Makes a new root; once saved, the tunnel moves to it (`TunnelController.rootCertificateChanged`): the
    /// extension reads the root only at start.
    private func generate() {
        guard model.generate() else {
            return
        }
        Task {
            await tunnel.rootCertificateChanged()
        }
    }

    // Title and note are catalogue keys: a String here would be shown as written, in Chinese, in every language.
    private func step(_ number: Int, _ title: LocalizedStringKey, done: Bool, note: LocalizedStringKey? = nil) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: done ? "checkmark.circle.fill" : "\(number).circle")
                .foregroundStyle(done ? brand.primary : brand.text3)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                if let note {
                    Text(note)
                        .font(.caption)
                        .brandSecondaryText()
                }
            }
        }
        .listRowBackground(brand.surface)
    }
}

@MainActor
final class CertificateModel: ObservableObject {
    @Published private(set) var authority: MitmCertificateAuthority?
    @Published private(set) var state = MitmTrustState.notGenerated
    @Published private(set) var failureReason: String?
    @Published private(set) var error: String?
    private let server = ProfileServer()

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

    /// Makes and saves a new root; returns whether it did.
    @discardableResult
    func generate() -> Bool {
        defer {
            refresh()
        }
        do {
            let created = try MitmCertificateAuthority.generate()
            try MitmCertificateStore.save(created)
            authority = created
            error = nil
            return true
        } catch {
            self.error = String(localized: "生成证书失败（\(Self.describe(error))）")
            return false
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

    /// Serves the profile on loopback and returns the URL for Safari, which hands it to Settings.
    func serveProfile() -> URL? {
        guard let authority else {
            return nil
        }
        do {
            return try server.serve(authority.configurationProfile(), contentType: MitmCertificateAuthority.profileContentType)
        } catch {
            self.error = String(localized: "无法提供描述文件（\(Self.describe(error))）")
            return nil
        }
    }

    private static func describe(_ error: Error) -> String {
        if let failure = error as? MitmCertificateStore.Failure {
            return "OSStatus \(failure.status)"
        }
        return String(describing: error)
    }
}

/// A one-file HTTP server on 127.0.0.1. Safari downloads the profile from it while the app keeps running in a
/// background task; the listener stops after `lifetime`.
final class ProfileServer {
    static let lifetime: TimeInterval = 120

    private var listener: NWListener?
    private var generation = 0
    private var backgroundTask = UIBackgroundTaskIdentifier.invalid
    private let queue = DispatchQueue(label: "networkcore.profile-server")

    @MainActor
    func serve(_ body: Data, contentType: String) throws -> URL {
        stop()
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
        let listener = try NWListener(using: parameters)
        let response = Self.response(body: body, contentType: contentType)
        listener.newConnectionHandler = { [queue] connection in
            connection.start(queue: queue)
            connection.receive(minimumIncompleteLength: 1, maximumLength: 16_384) { _, _, _, _ in
                connection.send(content: response, completion: .contentProcessed { _ in
                    connection.cancel()
                })
            }
        }
        let ready = DispatchSemaphore(value: 0)
        listener.stateUpdateHandler = { state in
            switch state {
            case .ready, .failed, .cancelled:
                ready.signal()
            default:
                break
            }
        }
        listener.start(queue: queue)
        _ = ready.wait(timeout: .now() + 2)
        guard let port = listener.port else {
            listener.cancel()
            throw URLError(.cannotConnectToHost)
        }
        self.listener = listener
        generation += 1
        let served = generation
        backgroundTask = UIApplication.shared.beginBackgroundTask { [weak self] in
            Task { @MainActor in self?.stop() }
        }
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(Self.lifetime))
            if self?.generation == served {
                self?.stop()
            }
        }
        return URL(string: "http://127.0.0.1:\(port.rawValue)/networkcore-ca.mobileconfig")!
    }

    @MainActor
    func stop() {
        listener?.cancel()
        listener = nil
        if backgroundTask != .invalid {
            UIApplication.shared.endBackgroundTask(backgroundTask)
            backgroundTask = .invalid
        }
    }

    private static func response(body: Data, contentType: String) -> Data {
        var head = "HTTP/1.1 200 OK\r\n"
        head += "Content-Type: \(contentType)\r\n"
        head += "Content-Disposition: attachment; filename=\"networkcore-ca.mobileconfig\"\r\n"
        head += "Content-Length: \(body.count)\r\n"
        head += "Cache-Control: no-store\r\n"
        head += "Connection: close\r\n\r\n"
        return Data(head.utf8) + body
    }
}
