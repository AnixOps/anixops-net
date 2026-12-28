#if os(iOS)
import NetworkCoreBridge
import NetworkCorePhoneLink
import SwiftUI
import UIKit

/// 设置 › 高级 › 外部工具访问 on the iPhone (docs/mcp-mobile.md): the switch, the paired computers, what they may do
/// and what they asked. The confirmation of an action is `PhoneLinkConfirmationPresenter`, not part of this page.
struct PhoneLinkAccessView: View {
    @Environment(PhoneLinkController.self) private var link
    @Environment(\.brand) private var brand
    @State private var scanning = false
    @State private var connecting = false
    @State private var failure: String?
    @State private var removing: PhoneLinkComputer?

    /// How a pairing code of `anixops-mcp pair` begins (`crates/client-mcp/src/link.rs`).
    private static let codePrefix = "anxpair1:"

    var body: some View {
        Form {
            enabledSection
            permissionSection
            computerSection
            logSection
        }
        .sheet(isPresented: $scanning) {
            QRScannerSheet { code in
                pair(code)
            }
            .brandSheet()
        }
        // Closed by its two buttons only, so the setter has nothing to do.
        .alert(
            Text("与电脑“\(link.pending?.name ?? "")”配对？"),
            isPresented: Binding(get: { link.pending != nil }, set: { _ in }),
            presenting: link.pending
        ) { computer in
            Button("配对") {
                confirm(computer)
            }
            Button("取消", role: .cancel) {
                link.cancelPairing()
            }
        } message: { computer in
            Text("指纹 \(Self.fingerprint(computer.id))。该电脑可按权限设置读取和操作，电脑上也须确认保存。")
        }
        .alert(
            Text("移除电脑“\(removing?.name ?? "")”？"),
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            presenting: removing
        ) { computer in
            Button("移除", role: .destructive) {
                link.remove(computer.id)
            }
            Button("取消", role: .cancel) {}
        }
    }

    private var enabledSection: some View {
        Section {
            Toggle(isOn: Binding(get: { link.enabled }, set: { link.setEnabled($0) })) {
                Text("允许已配对的电脑访问")
            }
            .switchRowInset()
            .accessibilityIdentifier("settings.mcp.enabled")
        } footer: {
            VStack(alignment: .leading, spacing: 8) {
                Text("仅在应用处于前台且已连接时，接受同一局域网内已配对电脑的请求。")
                status
            }
        }
        .listRowBackground(brand.surface)
    }

    /// Whether a computer can reach the phone now, and why not.
    private var status: Text {
        if let error = link.listenError {
            return Text("无法接受连接（\(error)）")
        }
        if !link.enabled {
            return Text("已关闭，电脑无法访问本机。")
        }
        if link.computers.isEmpty {
            return Text("尚未配对电脑。")
        }
        if let port = link.listeningPort {
            return Text("正在端口 \(String(port)) 接受连接。")
        }
        return Text("当前不接受请求。")
    }

    private var permissionSection: some View {
        Section {
            Toggle(isOn: access(\.read)) {
                Text("读取状态")
                Text("连接状态、节点、规则、日志和请求摘要，内容已脱敏。")
            }
            .switchRowInset()
            .accessibilityIdentifier("settings.mcp.read")
            Toggle(isOn: access(\.act)) {
                Text("执行操作")
                Text("每次操作均需在本机确认。须先打开读取状态。")
            }
            .switchRowInset()
            .disabled(!link.access.read)
            .accessibilityIdentifier("settings.mcp.act")
            Picker("请求内容", selection: access(\.content)) {
                Text("仅摘要").tag(AgentContentLevel.summary)
                Text("摘要和请求头").tag(AgentContentLevel.headers)
                Text("摘要、请求头和正文").tag(AgentContentLevel.bodies)
            }
            .disabled(!link.access.read)
            .accessibilityIdentifier("settings.mcp.content")
        } header: {
            Text("权限")
        }
        .listRowBackground(brand.surface)
    }

    /// One of the read and act switches or the content level; turning reading off turns actions off with it.
    private func access<Value>(_ field: WritableKeyPath<AgentAccess, Value>) -> Binding<Value> {
        Binding(
            get: { link.access[keyPath: field] },
            set: { value in
                var next = link.access
                next[keyPath: field] = value
                link.setAccess(next)
            }
        )
    }

    private var computerSection: some View {
        Section {
            if link.computers.isEmpty {
                Text("尚未配对电脑")
                    .foregroundStyle(brand.text2)
            }
            ForEach(link.computers) { computer in
                computerRow(computer)
            }
            Button {
                scan()
            } label: {
                Label("扫码配对", systemImage: "qrcode.viewfinder")
            }
            .disabled(connecting)
            .accessibilityIdentifier("settings.mcp.pair")
        } header: {
            Text("已配对的电脑")
        } footer: {
            VStack(alignment: .leading, spacing: 8) {
                if connecting {
                    Text("正在连接电脑…")
                } else {
                    Text("在电脑上运行 anixops-mcp pair 后扫描显示的二维码。两台设备须在同一局域网内。")
                }
                if let failure {
                    Text(failure)
                        .foregroundStyle(brand.danger)
                }
            }
        }
        .listRowBackground(brand.surface)
    }

    private func computerRow(_ computer: PhoneLinkComputer) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: computer.name)
                Text("指纹 \(Self.fingerprint(computer.id))")
                    .font(.caption.monospaced())
                    .foregroundStyle(brand.text2)
            }
            Spacer()
            Menu {
                Button(role: .destructive) {
                    removing = computer
                } label: {
                    Label("移除电脑", systemImage: "trash")
                }
            } label: {
                Image(systemName: "ellipsis.circle")
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(Text("电脑“\(computer.name)”的更多操作"))
        }
    }

    private var logSection: some View {
        Section {
            NavigationLink {
                PhoneLinkLogView()
            } label: {
                LabeledContent("访问记录") {
                    Text(verbatim: "\(link.log.entries.count)")
                }
            }
            .accessibilityIdentifier("settings.mcp.log")
        }
        .listRowBackground(brand.surface)
    }

    /// The start of a certificate's fingerprint, enough to tell two computers of one name apart.
    private static func fingerprint(_ id: String) -> String {
        String(id.prefix(12))
    }

    private func scan() {
        #if DEBUG
        // Screenshots and UI tests: no camera prompt, and there is no computer to call.
        if TunnelController.isDemo {
            return
        }
        #endif
        failure = nil
        scanning = true
    }

    private func pair(_ text: String) {
        let code = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard code.hasPrefix(Self.codePrefix) else {
            failure = String(localized: "该二维码不是 AnixOps Net 配对码")
            return
        }
        guard !connecting else {
            return
        }
        connecting = true
        failure = nil
        Task {
            do {
                _ = try await link.pair(code: code, name: UIDevice.current.name)
            } catch {
                failure = Self.sentence(for: error)
            }
            connecting = false
        }
    }

    private func confirm(_ computer: PhoneLinkComputer) {
        do {
            try link.confirmPairing(computer.id)
        } catch {
            link.cancelPairing()
            failure = Self.sentence(for: error)
        }
    }

    /// What failed, in the app's language; the library's own English sentence stays as the detail.
    private static func sentence(for error: Error) -> String {
        switch error as? PhoneLinkError {
        case let .library(reason)?:
            return String(localized: "配对失败（\(reason)）")
        case .notActive?:
            return String(localized: "应用须处于前台才能配对。")
        case let .keychain(status)?:
            return String(localized: "无法访问钥匙串（错误 \(String(status))）")
        case .noPendingComputer?:
            return String(localized: "配对已过期，须重新扫描二维码。")
        case nil:
            return String(localized: "配对失败（\(error.localizedDescription)）")
        }
    }
}

/// The last requests of paired computers, the newest first. Kept on this phone only.
struct PhoneLinkLogView: View {
    @Environment(PhoneLinkController.self) private var link
    @Environment(\.brand) private var brand
    @State private var clearing = false

    var body: some View {
        Form {
            Section {
                if link.log.entries.isEmpty {
                    Text("暂无访问记录")
                        .foregroundStyle(brand.text2)
                }
                ForEach(link.log.entries.reversed()) { entry in
                    row(entry)
                }
            } footer: {
                Text("仅保存在此手机，最多 200 条。")
            }
            .listRowBackground(brand.surface)
        }
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("访问记录")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("清除记录") {
                    clearing = true
                }
                .disabled(link.log.entries.isEmpty)
            }
        }
        .alert("清除访问记录？", isPresented: $clearing) {
            Button("清除记录", role: .destructive) {
                link.clearLog()
            }
            Button("取消", role: .cancel) {}
        }
    }

    private func row(_ entry: AgentAccessLog.Entry) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("\(entry.computer ?? String(localized: "本机"))：\(Self.call(entry.call))")
            HStack {
                Text(Self.outcome(entry.outcome))
                Spacer()
                Text(entry.at, format: .dateTime.month().day().hour().minute().second())
                    .monospacedDigit()
            }
            .font(.caption)
            .foregroundStyle(brand.text2)
        }
        .accessibilityElement(children: .combine)
    }

    /// A request's name (`AgentAccessLog.Entry.call`); one without a name of its own is shown as the computer sent it.
    private static func call(_ call: String) -> String {
        switch call {
        case "status":
            return String(localized: "读取状态")
        case "nodes":
            return String(localized: "读取节点")
        case "logs":
            return String(localized: "读取日志")
        case "connect":
            return String(localized: "连接到当前节点")
        case "disconnect":
            return String(localized: "断开连接")
        case "set_mode":
            return String(localized: "切换分流模式")
        case "select_node":
            return String(localized: "切换节点")
        case "test_node_delays":
            return String(localized: "对全部节点测速")
        case "set_capture":
            return String(localized: "开启或停止抓包")
        case "clear_capture":
            return String(localized: "清空抓包")
        case "close_connection":
            return String(localized: "关闭连接")
        default:
            return String(localized: "请求 \(call)")
        }
    }

    private static func outcome(_ outcome: AgentAccessLog.Outcome) -> LocalizedStringKey {
        switch outcome {
        case .allowed:
            return "允许"
        case .granted:
            return "允许（15 分钟内）"
        case .denied:
            return "拒绝"
        case .noAnswer:
            return "超时"
        case .refused:
            return "未授权"
        }
    }
}
#endif
