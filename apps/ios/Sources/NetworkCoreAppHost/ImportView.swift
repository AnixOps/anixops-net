import SwiftUI
import UniformTypeIdentifiers

/// The import sheet: paste or pick a file, check the parsed node, then save it.
struct ImportView: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss

    private enum Step {
        case input
        case preview(ImportPreview)
        case done(String)
    }

    @State private var step = Step.input
    @State private var text = ""
    @State private var error: String?
    @State private var saving = false
    /// The import reconnected the running tunnel on what it imported (`TunnelController.importReconnected`).
    @State private var reconnecting = false
    @State private var pickingFile = false
    @State private var scanning = false

    /// CI screenshots open this sheet with `-AnixOpsImport YES` (mac-screenshots.sh). macOS makes the empty editor
    /// first responder, and its caret fades in and out, so the picture differed from run to run (mac-import-*:
    /// 26 px). There the editor is not shown at all (only its placeholder), so nothing can take focus.
    private static var shownForScreenshot: Bool {
        #if DEBUG && os(macOS)
        UserDefaults.standard.bool(forKey: "AnixOpsImport")
        #else
        false
        #endif
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                progressBar
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                switch step {
                case .input:
                    input
                case let .preview(preview):
                    previewStep(preview)
                case let .done(name):
                    DoneStep(name: name, note: tunnel.message, reconnecting: reconnecting) {
                        dismiss()
                    } again: {
                        text = ""
                        step = .input
                    }
                }
            }
            .background(brand.bg.ignoresSafeArea())
            .onAppear {
                // Opened by an `anixops://import` link: show its preview, which the user still confirms.
                if let link = tunnel.takePendingImportLink() {
                    text = link
                    recognize()
                }
            }
            .navigationTitle(title)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(isDone ? "完成" : "取消") {
                        dismiss()
                    }
                }
            }
            .fileImporter(isPresented: $pickingFile, allowedContentTypes: [.plainText, .data]) { result in
                readFile(result)
            }
            #if os(iOS)
            .fullScreenCover(isPresented: $scanning) {
                QRScannerSheet { scanned in
                    text = scanned
                    recognize()
                }
            }
            #endif
        }
        #if os(macOS)
        // A macOS sheet takes the size its content asks for: as tall as the current step, so no empty band is left
        // under the last button.
        .frame(width: 480)
        .fixedSize(horizontal: false, vertical: true)
        #endif
    }

    private var title: String {
        switch step {
        case .input:
            return String(localized: "导入")
        case .preview:
            return String(localized: "确认导入")
        case .done:
            return String(localized: "完成")
        }
    }

    private var isDone: Bool {
        if case .done = step {
            return true
        }
        return false
    }

    private var stepIndex: Int {
        switch step {
        case .input:
            return 0
        case .preview:
            return 1
        case .done:
            return 2
        }
    }

    private var progressBar: some View {
        HStack(spacing: 6) {
            ForEach(0..<3) { index in
                Capsule()
                    .fill(index <= stepIndex ? brand.primary : brand.border)
                    .frame(height: 4)
            }
        }
        .animation(.easeInOut(duration: 0.22), value: stepIndex)
        // A progress indicator to the audit, not a shape without a role.
        .accessibilityRepresentation {
            ProgressView(value: Double(stepIndex + 1), total: 3)
                .accessibilityLabel("第 \(stepIndex + 1) 步，共 3 步")
        }
    }

    private var input: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                PasteButton(payloadType: String.self) { strings in
                    guard let pasted = strings.first else {
                        return
                    }
                    Task { @MainActor in
                        text = pasted
                        recognize()
                    }
                }
                .buttonBorderShape(.capsule)
                .frame(maxWidth: .infinity, alignment: .leading)

                #if os(iOS)
                Button {
                    scanning = true
                } label: {
                    Label("扫描二维码", systemImage: "qrcode.viewfinder")
                        .font(.body.weight(.medium))
                }
                #endif

                Button {
                    pickingFile = true
                } label: {
                    Label("从文件导入", systemImage: "doc")
                        .font(.body.weight(.medium))
                }

                VStack(alignment: .leading, spacing: 8) {
                    Text("或手动输入")
                        .font(.footnote)
                        .foregroundStyle(brand.text2)
                        .uiGeometry(role: .text, name: "caption", style: .footnote)
                    ZStack(alignment: .topLeading) {
                        if text.isEmpty {
                            Text("节点链接 · 订阅内容 · WireGuard 配置")
                                .font(.footnote.monospaced())
                                .foregroundStyle(brand.text2)
                                .padding(.horizontal, 13)
                                .padding(.vertical, 16)
                                .uiGeometry(role: .text, name: "placeholder", style: .footnote)
                                .accessibilityHidden(true)
                        }
                        if Self.shownForScreenshot {
                            // A disabled TextEditor still became first responder on macOS and drew its caret.
                            Color.clear
                        } else {
                            TextEditor(text: $text)
                                .font(.footnote.monospaced())
                                #if os(iOS)
                                .textInputAutocapitalization(.never)
                                #endif
                                .autocorrectionDisabled()
                                .scrollContentBackground(.hidden)
                                .padding(8)
                                .accessibilityLabel("节点链接或配置")
                                .accessibilityIdentifier("proxies.import.link")
                        }
                    }
                    .frame(height: 140)
                    .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.border))
                    .uiGeometry(role: .section, name: "editor")
                }

                if let error = error {
                    Label(error, systemImage: "exclamationmark.circle.fill")
                        .font(.subheadline)
                        .foregroundStyle(brand.danger)
                }

                Text("支持订阅链接、常见格式的订阅内容，Trojan、VMess、VLESS、Shadowsocks、Hysteria2、TUIC 链接，以及单个 Peer 的 WireGuard 配置。")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
                    .uiGeometry(role: .text, name: "hint", style: .caption)

                Button(action: recognize) {
                    Text("识别")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .frame(height: 44)
                }
                .buttonStyle(.brandPrimary)
                .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(16)
        }
    }

    private func previewStep(_ preview: ImportPreview) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                BrandCard {
                    HStack(spacing: 12) {
                        ProtocolBadge(outboundKind: preview.outboundKind)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(preview.name)
                                .font(.headline)
                                .foregroundStyle(brand.text)
                            Text(preview.maskedServer)
                                .font(.footnote.monospaced())
                                .foregroundStyle(brand.text2)
                            Text(
                                preview.outboundKind == ImportPreview.subscriptionKind
                                    ? String(localized: "订阅链接，导入时下载全部节点")
                                    : preview.outboundKind
                            )
                                .font(.caption)
                                .foregroundStyle(brand.text2)
                        }
                    }
                }

                if let current = tunnel.nodeName {
                    Label("将替换当前节点“\(current)”", systemImage: "arrow.triangle.2.circlepath")
                        .font(.subheadline)
                        .foregroundStyle(brand.text2)
                }

                Text("密码和密钥只保存在钥匙串里，界面和诊断信息都不会显示。")
                    .font(.caption)
                    .foregroundStyle(brand.text2)

                if let error = error {
                    Label(error, systemImage: "exclamationmark.circle.fill")
                        .font(.subheadline)
                        .foregroundStyle(brand.danger)
                }

                Button {
                    save(preview)
                } label: {
                    Group {
                        if saving {
                            ProgressView()
                        } else {
                            Text("导入")
                        }
                    }
                    .font(.body.weight(.semibold))
                    .frame(maxWidth: .infinity)
                    .frame(height: 44)
                }
                .buttonStyle(.brandPrimary)
                .disabled(saving)

                Button("返回修改") {
                    error = nil
                    step = .input
                }
                .frame(maxWidth: .infinity)
            }
            .padding(16)
        }
    }

    private func recognize() {
        switch tunnel.preview(text) {
        case let .success(preview):
            error = nil
            withAnimation(.easeInOut(duration: 0.22)) {
                step = .preview(preview)
            }
        case let .failure(failure):
            error = failure.message
        }
    }

    private func save(_ preview: ImportPreview) {
        saving = true
        Task {
            let saved = await tunnel.importLink(text)
            saving = false
            if saved {
                error = nil
                reconnecting = tunnel.importReconnected
                text = ""
                withAnimation(.easeInOut(duration: 0.22)) {
                    step = .done(preview.name)
                }
            } else {
                error = tunnel.message ?? String(localized: "导入失败")
                tunnel.clearMessage()
            }
        }
    }

    private func readFile(_ result: Result<URL, Error>) {
        guard case let .success(url) = result else {
            error = String(localized: "无法读取文件")
            return
        }
        let scoped = url.startAccessingSecurityScopedResource()
        defer {
            if scoped {
                url.stopAccessingSecurityScopedResource()
            }
        }
        // Subscription files stay well under the importer's 4 MiB limit.
        guard let data = try? Data(contentsOf: url), data.count <= 4 * 1024 * 1024,
              let contents = String(data: data, encoding: .utf8)
        else {
            error = String(localized: "文件不是可识别的文本配置")
            return
        }
        text = contents
        recognize()
    }
}

/// The success screen: the brand mark draws its route line, then the user goes back to connect.
private struct DoneStep: View {
    @Environment(\.brand) private var brand
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let name: String
    /// What the user still has to do before connecting, such as allowing the macOS network extension.
    let note: String?
    /// The tunnel was connected and reconnects on the imported node: nothing left to connect.
    let reconnecting: Bool
    let connect: () -> Void
    let again: () -> Void
    @State private var drawn: CGFloat = 0

    var body: some View {
        VStack(spacing: 16) {
            Spacer()
            BrandMark(size: 120, drawn: drawn)
            Text("导入完成")
                .font(.title2.weight(.bold))
                .foregroundStyle(brand.text)
            Group {
                if reconnecting {
                    Text("“\(name)”已设为当前节点，正在重新连接。")
                } else {
                    Text("“\(name)”已设为当前节点。")
                }
            }
            .font(.subheadline)
            .foregroundStyle(brand.text2)
            .multilineTextAlignment(.center)
            if let note {
                Label(note, systemImage: "info.circle")
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
                    .multilineTextAlignment(.leading)
            }
            Spacer()
            Button(action: connect) {
                Text(reconnecting ? LocalizedStringKey("完成") : LocalizedStringKey("去连接"))
                    .font(.body.weight(.semibold))
                    .frame(maxWidth: .infinity)
                    .frame(height: 44)
            }
            .buttonStyle(.brandPrimary)
            Button("继续导入", action: again)
        }
        .padding(24)
        #if os(macOS)
        // The sheet fits its content on macOS (ImportView), where the spacers alone would collapse.
        .frame(minHeight: 400)
        #endif
        .sensoryFeedback(.success, trigger: drawn) { _, new in new == 1 }
        .onAppear {
            if reduceMotion {
                drawn = 1
            } else {
                withAnimation(.easeOut(duration: 0.9)) {
                    drawn = 1
                }
            }
        }
    }
}
