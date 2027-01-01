#if os(iOS)
import NetworkCoreBridge
import NetworkCorePhoneLink
import SwiftUI
import UIKit

/// 设置 › 高级 › 外部工具访问 on the iPhone (docs/mcp-mobile.md): the switch, the paired computers, what they may do
/// and what they asked. The confirmations of a pairing and of an action are dialogs of their own
/// (PhoneLinkConfirmationView.swift). Secondary text is `brand.text2`: the system's grey of headers, footers and
/// subtitles is under 4.5:1.
struct PhoneLinkAccessView: View {
    @Environment(PhoneLinkController.self) private var link
    @Environment(\.brand) private var brand
    @State private var scanning = false
    @State private var connecting = false
    @State private var failure: String?
    @State private var removing: PhoneLinkComputer?
    /// The name of the computer just removed, said in place for eight seconds (actions D8).
    @State private var removed: String?
    @State private var showsAll = false
    /// The pairing's busy indicator: after 300 ms of waiting, then for at least 400 ms (motion M15).
    @State private var showsBusy = false
    @State private var busyShownAt: ContinuousClock.Instant?
    #if DEBUG
    @State private var demoLog = false
    #endif

    /// How a pairing code of `anixops-mcp pair` begins (`crates/client-mcp/src/link.rs`).
    private static let codePrefix = "anxpair1:"
    /// The computers shown before 显示全部（N） (density N26).
    private static let folded = 5
    /// As `GroupedForm`'s cap.
    fileprivate static let contentWidth: CGFloat = 720

    var body: some View {
        // TODO(kalijerry, remove once the element-less audit issue is located): `PhoneLinkAuditDiag` and
        // `auditDiagPart` in this page (PhoneLinkAuditDiag.swift, debug builds only).
        Form {
            if !PhoneLinkAuditDiag.cuts("enabledSection") { enabledSection }
            if !PhoneLinkAuditDiag.cuts("permissionSection") { permissionSection }
            if !PhoneLinkAuditDiag.cuts("computerSection") { computerSection }
            if !PhoneLinkAuditDiag.cuts("logRow") { logSection }
        }
        // The rows do not stretch across a wide window (density N22).
        .frame(maxWidth: Self.contentWidth)
        .frame(maxWidth: .infinity)
        .task(id: connecting) {
            await updateBusy()
        }
        .task(id: removed) {
            if removed != nil, (try? await Task.sleep(for: .seconds(8))) != nil {
                removed = nil
            }
        }
        #if DEBUG
        // Screenshots: `-AnixOpsDemoPhoneLink log` opens the access log.
        .navigationDestination(isPresented: $demoLog) {
            PhoneLinkLogView()
        }
        .task {
            if TunnelController.isDemo, UserDefaults.standard.string(forKey: "AnixOpsDemoPhoneLink") == "log" {
                demoLog = true
            }
        }
        #endif
        .sheet(isPresented: $scanning) {
            QRScannerSheet { code in
                pair(code)
            }
            .brandSheet()
        }
        // Not a system alert: its filled button is white on the dark theme's light accent (2.4:1).
        .background(PhoneLinkPairingPresenter(link: link) { confirm($0) })
        // Not a system alert: the audit reports an issue of it without an element, which nothing can register
        // (docs/ui-ux.md, iOS 无障碍审计门禁).
        .background(PhoneLinkDestructivePresenter(question: removalQuestion) { removing = nil })
    }

    private var removalQuestion: PhoneLinkDestructiveQuestion? {
        removing.map { computer in
            PhoneLinkDestructiveQuestion(
                identifier: "phonelink.removal",
                title: Text("移除电脑“\(computer.name)”？"),
                action: "移除"
            ) {
                removing = nil
                link.remove(computer.id)
                removed = computer.name
            }
        }
    }

    private var enabledSection: some View {
        Section {
            Toggle(isOn: Binding(get: { link.enabled }, set: { link.setEnabled($0) })) {
                Text("允许已配对的电脑访问")
            }
            .switchRowInset()
            .accessibilityIdentifier("settings.mcp.enabled")
            .auditDiagPart("enabledToggle")
        } footer: {
            VStack(alignment: .leading, spacing: 8) {
                // The identifiers serve the audit's Dynamic Type proofs (PhoneLinkAuditTests).
                Text("仅在应用处于前台且已连接时，接受同一局域网内已配对电脑的请求。")
                    .accessibilityIdentifier("settings.mcp.enabled.footer")
                if !PhoneLinkAuditDiag.cuts("status") {
                    status
                        .accessibilityIdentifier("settings.mcp.status")
                        .auditDiagPart("status")
                }
            }
            .foregroundStyle(brand.text2)
            .auditDiagPart("enabledFooter")
        }
        .listRowBackground(brand.surface)
    }

    /// Whether a computer can reach the phone now, and why not.
    private var status: Text {
        if let error = link.listenError {
            return Text("无法接受连接（\(error)）。关闭后重新打开访问开关。")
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
            // Every row of this section marks its text: the geometry check tells rows apart by their lines (G6) and
            // measures the section's ends by the first and last row that has text (G7).
            if !PhoneLinkAuditDiag.cuts("toggles") {
                Toggle(isOn: access(\.read)) {
                    // The identifiers of the texts below serve the audit's Dynamic Type proofs (PhoneLinkAuditTests).
                    Text("读取状态").accessibilityIdentifier("settings.mcp.read.title")
                        .uiGeometry(role: .text, name: "key", style: .body)
                    Text("连接状态、节点、规则、日志和请求摘要，内容已脱敏。")
                        .accessibilityIdentifier("settings.mcp.read.hint")
                        .foregroundStyle(brand.text2)
                        .uiGeometry(role: .text, name: "hint", style: .subheadline)
                }
                .switchRowInset()
                .accessibilityIdentifier("settings.mcp.read")
                .auditDiagPart("toggles")
                Toggle(isOn: access(\.act)) {
                    Text("执行操作").accessibilityIdentifier("settings.mcp.act.title")
                        .uiGeometry(role: .text, name: "key", style: .body)
                    Text("每次操作均需在本机确认。须先打开读取状态。")
                        .accessibilityIdentifier("settings.mcp.act.hint")
                        .foregroundStyle(brand.text2)
                        .uiGeometry(role: .text, name: "hint", style: .subheadline)
                }
                .switchRowInset()
                .disabled(!link.access.read)
                .accessibilityIdentifier("settings.mcp.act")
                .auditDiagPart("toggles")
            }
            if !PhoneLinkAuditDiag.cuts("picker") {
                Picker(selection: access(\.content)) {
                    Text("仅摘要").uiGeometry(role: .text, name: "key", style: .body)
                        .tag(AgentContentLevel.summary)
                    Text("摘要和请求头").uiGeometry(role: .text, name: "key", style: .body)
                        .tag(AgentContentLevel.headers)
                    Text("摘要、请求头和正文").uiGeometry(role: .text, name: "key", style: .body)
                        .tag(AgentContentLevel.bodies)
                } label: {
                    Text("请求内容").uiGeometry(role: .text, name: "key", style: .body)
                }
                // Exclusive levels as single-choice rows: the labels are too long for segments.
                .pickerStyle(.inline)
                .disabled(!link.access.read)
                .accessibilityIdentifier("settings.mcp.content")
                .auditDiagPart("picker")
            }
        } header: {
            Text("权限").accessibilityIdentifier("settings.mcp.permission.header")
                .foregroundStyle(brand.text2)
                .auditDiagPart("permissionHeader")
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
            if let removed {
                Text("已移除电脑“\(removed)”。")
                    .foregroundStyle(brand.text2)
            }
            if !PhoneLinkAuditDiag.cuts("computerRows") {
                ForEach(showsAll ? link.computers : Array(link.computers.prefix(Self.folded))) { computer in
                    computerRow(computer)
                }
            }
            if link.computers.count > Self.folded {
                Button {
                    showsAll.toggle()
                } label: {
                    if showsAll {
                        Text("收起")
                    } else {
                        Text("显示全部（\(link.computers.count)）")
                    }
                }
            }
            if !PhoneLinkAuditDiag.cuts("pair") {
                Button {
                    scan()
                } label: {
                    HStack {
                        Label("扫码配对", systemImage: "qrcode.viewfinder")
                        if showsBusy {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(connecting)
                .accessibilityIdentifier("settings.mcp.pair")
                .auditDiagPart("pair")
            }
        } header: {
            if !PhoneLinkAuditDiag.cuts("computersHeader") {
                Text("已配对的电脑").accessibilityIdentifier("settings.mcp.computers.header")
                    .foregroundStyle(brand.text2)
                    .auditDiagPart("computersHeader")
            }
        } footer: {
            if !PhoneLinkAuditDiag.cuts("computersFooter") {
                VStack(alignment: .leading, spacing: 8) {
                    // Here and not a row of its own: the only text of a row has the whole cell as its accessibility frame,
                    // which hardly grows with the text size. Beside the instruction below it keeps its own frame
                    // (PhoneLinkAuditTests).
                    if link.computers.isEmpty {
                        Text("尚未配对电脑")
                            .accessibilityIdentifier("settings.mcp.computers.empty")
                    }
                    if showsBusy {
                        Text("正在连接电脑…")
                    } else {
                        Text("在电脑上运行 anixops-mcp pair 后扫描显示的二维码。两台设备须在同一局域网内。")
                            .accessibilityIdentifier("settings.mcp.computers.footer")
                    }
                    if let failure {
                        Text(failure)
                            .foregroundStyle(brand.danger)
                    }
                }
                .foregroundStyle(brand.text2)
                .auditDiagPart("computersFooter")
            }
        }
        .listRowBackground(brand.surface)
    }

    private func computerRow(_ computer: PhoneLinkComputer) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: computer.name)
                    .accessibilityIdentifier("settings.mcp.computer.\(computer.id).name")
                Text("指纹 \(Self.fingerprint(computer.id))")
                    .accessibilityIdentifier("settings.mcp.computer.\(computer.id).fingerprint")
                    .font(.footnote.monospaced())
                    .foregroundStyle(brand.text2)
            }
            .auditDiagPart("computerTexts")
            Spacer()
            if !PhoneLinkAuditDiag.cuts("computerMenus") {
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
                .help(Text("电脑“\(computer.name)”的更多操作"))
                .auditDiagPart("computerMenus")
            }
        }
    }

    private var logSection: some View {
        Section {
            NavigationLink {
                PhoneLinkLogView()
            } label: {
                LabeledContent("访问记录") {
                    if !PhoneLinkAuditDiag.cuts("logCount") {
                        Text(verbatim: "\(link.log.entries.count)")
                            .monospacedDigit()
                            .foregroundStyle(brand.text2)
                            .auditDiagPart("logCount")
                    }
                }
            }
            .accessibilityIdentifier("settings.mcp.log")
            .auditDiagPart("logRow")
        }
        .listRowBackground(brand.surface)
    }

    /// The start of a certificate's fingerprint, enough to tell two computers of one name apart.
    static func fingerprint(_ id: String) -> String {
        String(id.prefix(12))
    }

    private func updateBusy() async {
        if connecting {
            do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
            busyShownAt = .now
            showsBusy = true
            return
        }
        guard showsBusy, let shownAt = busyShownAt else { return }
        let remaining = Duration.milliseconds(400) - (ContinuousClock.now - shownAt)
        if remaining > .zero {
            // A cancelled wait only ends the minimum early.
            try? await Task.sleep(for: remaining)
        }
        showsBusy = false
        busyShownAt = nil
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
            failure = String(localized: "该二维码不是 AnixOps Net 配对码。扫描 anixops-mcp pair 显示的二维码。")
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
            return String(localized: "配对失败（\(reason)）。重新扫描二维码。")
        case .notActive?:
            return String(localized: "应用须处于前台才能配对。")
        case let .keychain(status)?:
            return String(localized: "无法访问钥匙串（错误 \(String(status))）。重新启动应用后重试。")
        case .noPendingComputer?:
            return String(localized: "配对已过期，须重新扫描二维码。")
        case nil:
            return String(localized: "配对失败（\(error.localizedDescription)）。重新扫描二维码。")
        }
    }
}

/// The last requests of paired computers, the newest first, grouped by day (density N28, N29). Kept on this phone
/// only. A card per day in a lazy stack, because an inset grouped list does not pin its section headers.
struct PhoneLinkLogView: View {
    private struct Day: Identifiable {
        let id: Date
        var entries: [AgentAccessLog.Entry]
    }

    @Environment(PhoneLinkController.self) private var link
    @Environment(\.brand) private var brand
    @State private var clearing = false
    @State private var folded: Set<Date> = []
    /// How many entries were just cleared, said in place for eight seconds (actions D8).
    @State private var cleared: Int?

    private var days: [Day] {
        var days: [Day] = []
        for entry in link.log.entries.reversed() {
            let day = Calendar.current.startOfDay(for: entry.at)
            if days.last?.id == day {
                days[days.count - 1].entries.append(entry)
            } else {
                days.append(Day(id: day, entries: [entry]))
            }
        }
        return days
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                if let cleared {
                    Text("已清除 \(cleared) 条访问记录。")
                        .foregroundStyle(brand.text2)
                        .padding(.vertical, 8)
                }
                if link.log.entries.isEmpty {
                    Text("暂无访问记录")
                        .accessibilityIdentifier("settings.mcp.log.empty")
                        .foregroundStyle(brand.text2)
                        .padding(.vertical, 8)
                }
                ForEach(days) { day in
                    Section {
                        if !folded.contains(day.id) {
                            card(day)
                        }
                    } header: {
                        header(day)
                    }
                }
                Text("仅保存在此手机，最多 200 条。")
                    .accessibilityIdentifier("settings.mcp.log.kept")
                    .font(.footnote)
                    .foregroundStyle(brand.text2)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
            }
            .padding(.horizontal, 16)
            .frame(maxWidth: PhoneLinkAccessView.contentWidth)
            .frame(maxWidth: .infinity)
        }
        .foregroundStyle(brand.text)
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
        // Not a system alert, as the removal of a computer.
        .background(PhoneLinkDestructivePresenter(question: clearingQuestion) { clearing = false })
        .task(id: cleared) {
            if cleared != nil, (try? await Task.sleep(for: .seconds(8))) != nil {
                cleared = nil
            }
        }
    }

    private var clearingQuestion: PhoneLinkDestructiveQuestion? {
        guard clearing else { return nil }
        let count = link.log.entries.count
        return PhoneLinkDestructiveQuestion(
            identifier: "phonelink.clear-log",
            title: Text("清除 \(count) 条访问记录？"),
            action: "清除记录"
        ) {
            clearing = false
            link.clearLog()
            cleared = count
        }
    }

    /// The day, its count and, while folded, how many of its requests were not allowed (N29, N33).
    private func header(_ day: Day) -> some View {
        let isFolded = folded.contains(day.id)
        let notAllowed = day.entries.filter { $0.outcome != .allowed && $0.outcome != .granted }.count
        return Button {
            if isFolded {
                folded.remove(day.id)
            } else {
                folded.insert(day.id)
            }
        } label: {
            HStack(spacing: 8) {
                Image(systemName: isFolded ? "chevron.right" : "chevron.down")
                    .accessibilityHidden(true)
                Text("\(day.id.formatted(.dateTime.year().month().day())) · \(day.entries.count) 条")
                Spacer()
                if isFolded, notAllowed > 0 {
                    Circle()
                        .fill(brand.text2)
                        .frame(width: 8, height: 8)
                        .accessibilityHidden(true)
                    Text("\(notAllowed) 条未允许")
                }
            }
            .font(.footnote.monospacedDigit())
            .foregroundStyle(brand.text2)
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .background(brand.bg)
        .accessibilityValue(isFolded ? Text("已折叠") : Text("已展开"))
    }

    /// A day's requests on one card, with a divider between rows.
    private func card(_ day: Day) -> some View {
        BrandCard(padding: 0) {
            VStack(spacing: 0) {
                ForEach(day.entries) { entry in
                    row(entry)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                        .uiGeometry(role: .row, name: "log-row")
                    if entry.id != day.entries.last?.id {
                        Divider()
                            .padding(.leading, 16)
                    }
                }
            }
        }
    }

    private func row(_ entry: AgentAccessLog.Entry) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("\(entry.computer ?? String(localized: "本机"))：\(Self.call(entry.call))")
                .uiGeometry(role: .text, name: "key", style: .body)
            HStack {
                Text(Self.outcome(entry.outcome))
                    .uiGeometry(role: .text, name: "outcome", style: .footnote)
                Spacer()
                Text(entry.at, format: .dateTime.hour().minute().second())
                    .monospacedDigit()
                    .uiGeometry(role: .text, name: "time", style: .footnote)
            }
            .font(.footnote)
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
