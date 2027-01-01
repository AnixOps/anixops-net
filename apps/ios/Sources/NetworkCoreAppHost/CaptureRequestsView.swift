import NetworkCoreBridge
import SwiftUI

/// Debug mode's request list (plan E5): one row per decrypted HTTP request, newest first. Quick filter chips and
/// the search box build one filter expression the engine parses (`CaptureFilter`), so a chip and the same words typed
/// do the same thing. Rows arrive a second at a time while capture is on; the connection list sits behind the
/// toolbar's "连接" button.
///
/// On the Mac and in a regular-width iPad window the requests are a sortable table beside an inspector that shows
/// the selected one; on an iPhone they are a list that opens each request on its own page.
struct CaptureRequestsView: View {
    var tunnel: TunnelController
    /// Pushed from 抓包记录 (iOS): a saved record gives the page its date as the title.
    var recordPage = false
    @Environment(\.brand) private var brand
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    @State private var selection: PacketCapture.RequestRow.ID?
    /// Newest first until a column header is clicked.
    @State private var sortOrder = [KeyPathComparator(\PacketCapture.RequestRow.startedAt, order: .reverse)]
    @State private var showsInspector = true
    @State private var log = CaptureRequestLog()
    @State private var query = ""
    @State private var chips: [CaptureQuickFilter] = []
    @State private var paused = false
    @State private var loaded = false
    /// Nil until read, or when the engine has no capture.
    @State private var capture: PacketCapture.Status?
    /// The engine did not understand the filter; the character it stopped at in the typed text, when known.
    @State private var invalidFilter: Int??
    /// The engine answers no `capture_requests` (a kernel before it).
    @State private var unsupported = false
    @State private var showsSessions = false
    /// A line under the summary after saving a session, or why it failed.
    @State private var notice: String?
    /// Captured connections no request row came from, by host (`CaptureCoverage`); empty while a filter is set.
    @State private var hostGroups: [CaptureHostGroup] = []
    /// The engine's per-domain decryption results (`mitm_hosts`), for why a listed domain gave no requests.
    @State private var decryptionResults: [String: RuntimeControl.MitmHosts.Host] = [:]
    @State private var showsHostGroups = false
    /// Whether the running tunnel really decrypts HTTPS; nil until asked, or from an older extension.
    @State private var decryption: HttpsDecryptionState?
    /// The enabled plugins, for which domains are decrypted; read when the list appears.
    @State private var pluginLibrary = MitmPluginLibrary()
    /// The app keeps saved sessions it can open while disconnected (`CaptureViewer`).
    @State private var hasSavedCaptures = false
    /// The running tunnel issues certificates from another root than the one in the Keychain now: it was generated
    /// or replaced after the tunnel started.
    @State private var rootOutdated = false

    private var filter: String {
        CaptureFilter.compose(chips: chips, text: query)
    }

    private struct LoadKey: Equatable {
        let connected: Bool
        let filter: String
        /// The saved session shown instead of live capture.
        let viewed: String?
    }

    /// Live capture of the running tunnel, or a saved session: something to read.
    private var readable: Bool {
        tunnel.connection == .connected || tunnel.viewedCapture != nil
    }

    /// A table with an inspector, or a list that pushes each request.
    private var usesTable: Bool {
        #if os(macOS)
        return true
        #else
        return sizeClass == .regular
        #endif
    }

    private var menuCommands: RequestListCommands {
        var toggleDetails: (() -> Void)?
        if usesTable {
            toggleDetails = { showsInspector.toggle() }
        }
        var commands = RequestListCommands(
            paused: paused,
            showsDetails: showsInspector,
            togglePause: { paused.toggle() },
            toggleDetails: toggleDetails
        )
        #if os(macOS)
        commands.quickFilters = CaptureQuickFilter.allCases.map { chip in
            RequestListCommands.QuickFilterCommand(
                id: chip.id,
                title: Self.title(chip),
                selected: chips.contains(chip),
                toggle: {
                    if chips.contains(chip) {
                        chips.removeAll { $0 == chip }
                    } else {
                        chips.append(chip)
                    }
                }
            )
        }
        commands.clearFilters = chips.isEmpty ? nil : { chips = [] }
        #endif
        return commands
    }

    var body: some View {
        Group {
            if usesTable {
                workbench
            } else {
                list
            }
        }
        .scrollContentBackground(.hidden)
        .topControlBar(brand) {
            // Beside an inspector the chips belong to the table's column, above its count (see `workbench`).
            if !usesTable {
                chipBar
            }
        }
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle(navigationName)
        .inlineNavigationTitle()
        // The Mac's field is on the table's column (`workbench`), not here: the inspector holds a navigation stack, and
        // a stack below `.searchable` takes the field for itself, so it never reached the window toolbar (the field
        // was missing in the 2a0ade4a run although the toolbar showed every other item).
        .modifier(PhoneRequestSearch(query: $query))
        .autocorrectionDisabled()
        // The menu bar's "暂停刷新" and "显示详情" act on the list that is on screen (keyboard.md K17).
        .focusedSceneValue(\.requestListCommands, menuCommands)
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                toolbarItems
            }
        }
        .navigationDestination(isPresented: $showsHostGroups) {
            CaptureHostGroupsView(
                tunnel: tunnel,
                groups: hostGroups,
                domains: decryptionDomains,
                results: decryptionResults
            ) { host in
                decrypt(host)
            }
        }
        .navigationDestination(isPresented: $showsSessions) {
            CaptureSessionsView(tunnel: tunnel) {
                log.reset()
                notice = nil
            }
        }
        #if DEBUG
        // Screenshots show the inspector with the newest request in it.
        .onChange(of: log.rows.count) { _, _ in
            if TunnelController.isDemo, selection == nil {
                selection = log.rows.last?.id
            }
        }
        #endif
        .task(id: LoadKey(connected: tunnel.connection == .connected, filter: filter, viewed: tunnel.viewedCapture?.id)) {
            // A new filter starts over; the short wait lets typing settle before asking the engine.
            try? await Task.sleep(for: .milliseconds(300))
            log.reset()
            invalidFilter = nil
            hostGroups = []
            pluginLibrary = MitmPluginLibrary.loadInspected()
            capture = nil
            if tunnel.connection == .connected {
                decryption = await tunnel.httpsDecryptionState()
                rootOutdated = decryption?.usesOtherRoot(than: TunnelController.currentMitmRootFingerprint()) ?? false
            } else {
                // Capture lives in the tunnel's engine and ends with it; the app shows its saved copy of the run
                // instead (`TunnelController.captureStopped`), or offers the saved sessions.
                decryption = nil
                rootOutdated = false
                hasSavedCaptures = await !tunnel.savedCaptures().isEmpty
            }
            while !Task.isCancelled {
                if !paused {
                    await load()
                }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    /// The table, its status lines above it and the inspector beside it.
    private var workbench: some View {
        VStack(alignment: .leading, spacing: 0) {
            #if !os(macOS)
            chipBar
            #endif
            #if os(iOS)
            if showsRecordsEntry {
                CaptureRecordsLink(tunnel: tunnel)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 8)
            }
            #endif
            statusLines
                .font(.footnote)
                .foregroundStyle(brand.text2)
                .padding(.horizontal, 16)
                .padding(.bottom, 6)
            if log.rows.isEmpty, !hostGroups.isEmpty {
                List {
                    Section {
                        emptyRow
                    }
                    hostGroupSection
                }
                .scrollContentBackground(.hidden)
            } else if log.rows.isEmpty {
                emptyRow
                    .frame(maxHeight: .infinity, alignment: .top)
            } else {
                CaptureRequestTable(rows: log.rows, selection: $selection, sortOrder: $sortOrder)
                    .accessibilityIdentifier("requests.table")
            }
        }
        #if os(macOS)
        // In the window toolbar like the connection list's field (MacRequestsPage). Applied before `.inspector` so the
        // inspector's navigation stack is not below it.
        .searchable(text: $query, placement: .toolbar, prompt: Text("搜索或表达式，如 status:4xx"))
        #endif
        .inspector(isPresented: $showsInspector) {
            NavigationStack {
                if let row = log.rows.first(where: { $0.id == selection }) {
                    CapturedRequestView(tunnel: tunnel, row: row)
                        .id(row.id)
                        // A container that holds the inspector's own controls: without it the identifier is the
                        // controls' too, and they are not found by theirs.
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("requests.inspector")
                } else {
                    ContentUnavailableView {
                        Label("选择一条请求", systemImage: "cursorarrow.click.2")
                    } description: {
                        Text("在列表里选一条，这里显示它的请求和响应，可以重放、映射和导出。")
                            .brandChromeText()
                    }
                }
            }
            #if os(macOS)
            // A navigation title in the inspector would replace the window's "请求".
            .environment(\.inspectorEmbedded, true)
            #endif
            #if os(macOS)
            .inspectorColumnWidth(min: 300, ideal: 340, max: 720)
            #else
            .inspectorColumnWidth(min: 320, ideal: 420, max: 720)
            #endif
        }
    }

    private var statusLines: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(summary)
                .monospacedDigit()
                .accessibilityIdentifier("requests.count")
                .brandChromeText()
            if let capture, tunnel.viewedCapture == nil {
                CaptureStatusLine(status: capture)
            }
            if let decryptionOffText {
                Text(decryptionOffText)
                    .foregroundStyle(brand.danger)
            }
            if !log.rows.isEmpty, !hostGroups.isEmpty {
                Button {
                    showsHostGroups = true
                } label: {
                    Text("另有 \(hostGroups.reduce(0) { $0 + $1.connections.count }) 个连接没有解密出请求，查看域名 ›")
                        .multilineTextAlignment(.leading)
                }
                .buttonStyle(.borderless)
            }
            if rootOutdated, tunnel.connection == .connected {
                Text("HTTPS 解密证书已更换，隧道仍在用旧证书签发。请断开再连接。")
                    .foregroundStyle(brand.danger)
            }
            SavedCaptureBanner(tunnel: tunnel)
            if let notice {
                Text(notice)
            }
            if let invalidFilter {
                Text(invalidText(invalidFilter))
                    .foregroundStyle(brand.danger)
            }
        }
    }

    private var navigationName: Text {
        #if os(iOS)
        if recordPage, let session = tunnel.viewedCapture {
            return Text(verbatim: CaptureRecordTitle.text(session.savedAt))
        }
        #endif
        return Text("请求")
    }

    #if os(iOS)
    /// Debug mode's request list is where capture records are reached from; not from a record's own page.
    private var showsRecordsEntry: Bool {
        tunnel.appMode == .debug && !recordPage
    }
    #endif

    /// The iPhone list: newest first, each row opening the request on its own page.
    private var list: some View {
        List {
            #if os(iOS)
            if showsRecordsEntry {
                Section {
                    CaptureRecordsLink(tunnel: tunnel)
                        .listRowBackground(brand.surface)
                }
            }
            #endif
            Section {
                if log.rows.isEmpty {
                    emptyRow
                }
                ForEach(log.rows.reversed()) { row in
                    NavigationLink {
                        CapturedRequestView(tunnel: tunnel, row: row)
                            // The request's page is the tablet's and the Mac's inspector.
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("requests.inspector")
                    } label: {
                        CaptureRequestRow(row: row)
                    }
                    .listRowBackground(brand.surface)
                }
            } header: {
                statusLines
            } footer: {
                Text("只列出 HTTPS 解密（MITM）后的请求和明文 HTTP 请求。搜索支持表达式，如 host:api.example.com status:>=400 -method:GET。")
                    .brandChromeText()
            }
            if log.rows.isEmpty {
                hostGroupSection
            }
        }
        // The phone's list is the request table of the tablet and the Mac (`workbench`).
        .accessibilityIdentifier("requests.table")
    }

    /// The captured connections without a request, by domain, while the list has no request to show.
    @ViewBuilder
    private var hostGroupSection: some View {
        if !hostGroups.isEmpty {
            Section {
                CaptureHostGroupRows(
                    tunnel: tunnel,
                    groups: hostGroups,
                    domains: decryptionDomains,
                    results: decryptionResults
                ) { host in
                    decrypt(host)
                }
            } header: {
                Text("抓到的连接 · \(hostGroups.count) 个域名或地址")
                    .brandChromeText()
            } footer: {
                Text("这些连接未解密，仅抓到加密的 TLS 数据，点进去可看原始字节。点“解密”将域名加入解密列表，隧道重新连接，新连接会被解密并列在上方。")
                    .brandChromeText()
            }
        }
    }

    private var decryptionDomains: DecryptionDomains {
        DecryptionDomains(mappings: tunnel.debugMappings, plugins: pluginLibrary)
    }

    /// Why the running tunnel does not decrypt HTTPS although domains are listed; nil when it does or nothing is
    /// listed.
    private var decryptionOffText: LocalizedStringKey? {
        guard tunnel.connection == .connected, let decryption, decryption.status == .off else {
            return nil
        }
        switch decryption.reason {
        case .noRoot:
            return "HTTPS 解密没有生效：隧道启动时找不到根证书。请在 改写 › HTTPS 解密证书 生成并信任，再重新连接。"
        case .rootUnavailable:
            return "HTTPS 解密没有生效：隧道读不到钥匙串里的根证书。请重新连接；仍不行就在 改写 › HTTPS 解密证书 重新生成。"
        case .tooLarge:
            return "HTTPS 解密未生效：已启用的插件和调试映射合计超出隧道配置上限。请停用部分插件或缩短映射内容后重新连接。"
        case .refused, .setupFailed, nil:
            return "HTTPS 解密没有生效：内核没有接受解密设置。请检查已启用的插件，开发者诊断的扩展事件里有原因。"
        }
    }

    /// Adds `host` to the decrypted-domain list; a running tunnel reconnects and capture carries on.
    private func decrypt(_ host: String) {
        let next: DebugMappings
        do {
            next = try tunnel.debugMappings.addingHost(host)
        } catch {
            notice = (error as? DebugMappingsError)?.message ?? String(localized: "无法保存映射")
            return
        }
        // Said once it is saved: the HTTPS decryption confirmation comes first, and cancelling it saves nothing.
        Task {
            if await tunnel.applyDebugMappings(next) {
                notice = String(localized: "已把 \(host) 加入解密列表，隧道正在重新连接；之后的新连接会列出请求。")
            }
        }
    }

    @ViewBuilder
    private var toolbarItems: some View {
        #if os(macOS)
        // The quick filters are a menu of checkmarks in the window toolbar, not a strip of chips that can run out of room.
        Menu {
            ForEach(CaptureQuickFilter.allCases) { chip in
                let selected = chips.contains(chip)
                Button {
                    if selected {
                        chips.removeAll { $0 == chip }
                    } else {
                        chips.append(chip)
                    }
                } label: {
                    if selected {
                        Label(Self.title(chip), systemImage: "checkmark")
                    } else {
                        Text(Self.title(chip))
                    }
                }
            }
            if !chips.isEmpty {
                Divider()
                Button("清除筛选") {
                    chips = []
                }
            }
        } label: {
            Label("筛选", systemImage: chips.isEmpty ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill")
        }
        .help("筛选")
        .accessibilityIdentifier("requests.quick_filter")
        #endif
        if usesTable {
            Button {
                showsInspector.toggle()
            } label: {
                Image(systemName: "sidebar.trailing")
            }
            .accessibilityLabel(showsInspector ? "隐藏详情" : "显示详情")
            .help(showsInspector ? "隐藏详情" : "显示详情")
        }
        Button {
            paused.toggle()
        } label: {
            Image(systemName: paused ? "play.fill" : "pause.fill")
        }
        .accessibilityLabel(paused ? "继续刷新" : "暂停刷新")
        .help(paused ? "继续刷新" : "暂停刷新")
        NavigationLink {
            ConnectionsView(tunnel: tunnel)
        } label: {
            Image(systemName: "point.3.connected.trianglepath.dotted")
        }
        .accessibilityLabel("全部连接")
        .help("全部连接")
        Menu {
            if readable {
                CaptureMenuItems(tunnel: tunnel, status: capture, keepsRecordShown: true) {
                    log.reset()
                    await load()
                }
                Divider()
            }
            if tunnel.connection == .connected, tunnel.viewedCapture == nil {
                Button {
                    Task {
                        await saveSession()
                    }
                } label: {
                    Label("保存当前抓包", systemImage: "lock.doc")
                }
                .disabled((capture?.connections ?? 0) == 0)
                .accessibilityIdentifier("activity.session_save")
            }
            Button {
                showsSessions = true
            } label: {
                Label("已保存的会话", systemImage: "clock.arrow.circlepath")
            }
        } label: {
            Image(systemName: "ellipsis.circle")
        }
        .accessibilityLabel("更多")
    }

    private var chipBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(CaptureQuickFilter.allCases) { chip in
                    let selected = chips.contains(chip)
                    Button {
                        if selected {
                            chips.removeAll { $0 == chip }
                        } else {
                            chips.append(chip)
                        }
                    } label: {
                        Text(Self.title(chip))
                            .font(.footnote.weight(.semibold))
                            .padding(.horizontal, 12)
                            .frame(minHeight: 32)
                            .foregroundStyle(selected ? brand.onPrimary : brand.text)
                            .background(selected ? brand.primary : brand.surface, in: Capsule())
                            .overlay(Capsule().strokeBorder(selected ? brand.primary : brand.border, lineWidth: 1))
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityHint(Text(verbatim: chip.expression))
                }
            }
            .padding(.vertical, 1)
            .padding(.horizontal, 16)
        }
        .padding(.top, 4)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("requests.quick_filter")
    }

    static func title(_ chip: CaptureQuickFilter) -> String {
        switch chip {
        case .errors:
            return String(localized: "出错")
        case .json:
            return "JSON"
        case .images:
            return String(localized: "图片")
        case .writes:
            return String(localized: "非 GET")
        case .http2:
            return "HTTP/2"
        case .large:
            return String(localized: "大于 100 KB")
        case .mapped:
            return String(localized: "本地应答")
        }
    }

    @ViewBuilder
    private var emptyRow: some View {
        VStack(spacing: 12) {
            Text(emptyText)
                .font(.subheadline)
                .foregroundStyle(brand.text2)
                .multilineTextAlignment(.center)
            if tunnel.connection == .connected, tunnel.viewedCapture == nil, let capture, !capture.enabled {
                Button {
                    Task {
                        await tunnel.setCaptureRecording(true)
                        await load()
                    }
                } label: {
                    Text("开始抓包")
                        .font(.headline)
                        .frame(minWidth: 160, minHeight: 44)
                }
                .buttonStyle(.brandPrimary)
            }
            // What is still missing before HTTPS requests can show up; hidden once nothing is.
            if tunnel.connection != .connected, tunnel.viewedCapture == nil, hasSavedCaptures {
                Button {
                    showsSessions = true
                } label: {
                    Text("查看已保存的抓包")
                        .font(.headline)
                        .frame(minWidth: 160, minHeight: 44)
                }
                .buttonStyle(.brandPrimary)
            }
            if tunnel.appMode == .debug, tunnel.viewedCapture == nil, filter.isEmpty, invalidFilter == nil {
                DebugSetupChecklist(tunnel: tunnel, capturing: capture?.enabled == true)
                    .padding(.top, 8)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 24)
        .listRowBackground(Color.clear)
    }

    private var emptyText: LocalizedStringKey {
        if !readable {
            return hasSavedCaptures
                ? "隧道没有连接。断开前抓到的内容已加密保存，可以打开查看和导出。"
                : "连接后，经过隧道的 HTTP 请求会逐条列在这里。"
        }
        if unsupported {
            return "当前内核不支持请求列表，请在右上角查看全部连接。"
        }
        if !loaded {
            return "正在读取…"
        }
        if tunnel.viewedCapture != nil, filter.isEmpty, hostGroups.isEmpty, invalidFilter == nil {
            return "这个会话里没有解密出的请求。"
        }
        if tunnel.viewedCapture == nil, let capture, !capture.enabled {
            return "抓包未开启。开始抓包后，新的请求会出现在这里。"
        }
        if !hostGroups.isEmpty {
            let count = hostGroups.reduce(0) { $0 + $1.connections.count }
            return "已抓到 \(count) 个连接，均未解密出请求。下方按域名列出这些连接。"
        }
        if invalidFilter != nil {
            return "表达式有误，改正后再筛选。"
        }
        if !filter.isEmpty {
            return "没有匹配的请求"
        }
        if tunnel.appMode == .debug {
            // The setup checklist under this line says what is missing for HTTPS.
            return "暂无请求"
        }
        #if os(iOS)
        // Proxy mode: 扩展 is a segment of the 规则 tab.
        return "暂无请求。HTTPS 请求需先在 规则 › 扩展 › HTTPS 解密证书 中安装并信任根证书，再为域名启用解密。"
        #else
        return "暂无请求。HTTPS 请求需先在 扩展 › HTTPS 解密证书 中安装并信任根证书，再为域名启用解密。"
        #endif
    }

    private var summary: String {
        let count = String(localized: "\(log.rows.count) 个请求")
        return paused ? count + String(localized: " · 已暂停刷新") : count
    }

    private func invalidText(_ at: Int?) -> String {
        if let at {
            return String(localized: "表达式第 \(at + 1) 个字符附近有误")
        }
        return String(localized: "表达式有误")
    }

    private func saveSession() async {
        if let session = await tunnel.saveLiveCapture() {
            notice = String(localized: "已加密保存：\(CaptureSessionsView.title(session))，7 天后自动删除")
        } else {
            notice = String(localized: "无法保存会话")
        }
    }

    private func load() async {
        guard readable else {
            loaded = false
            return
        }
        capture = RuntimeControl.decode(PacketCapture.Status.self, from: await tunnel.control(.captureStatus))
        // Read up to a few pages at once, so a burst of requests shows up without waiting a second per page.
        for _ in 0..<4 {
            let request = RuntimeControl.captureRequests(
                sinceSeq: log.nextSeq,
                sinceRev: log.nextRev,
                limit: CaptureRequestLog.pageSize,
                filter: filter
            )
            guard let data = await tunnel.control(request) else {
                return
            }
            guard let answer = RuntimeControl.decode(PacketCapture.RequestsAnswer.self, from: data) else {
                unsupported = true
                loaded = true
                return
            }
            unsupported = false
            loaded = true
            if let at = answer.invalidFilterAt {
                invalidFilter = .some(CaptureFilter.textPosition(of: at, chips: chips, text: query))
                return
            }
            invalidFilter = nil
            guard log.apply(answer) else {
                break
            }
        }
        await loadHostGroups()
    }

    /// The captured connections no row came from. Only without a filter: a filtered list leaves out rows on purpose.
    private func loadHostGroups() async {
        guard filter.isEmpty, invalidFilter == nil, let capture, capture.connections > 0,
              let list = RuntimeControl.decode(RuntimeControl.Connections.self, from: await tunnel.control(.connections))
        else {
            hostGroups = []
            return
        }
        let withRequests = Set(log.rows.map(\.connectionID))
        hostGroups = CaptureCoverage.hostsWithoutRequests(list.active + list.closed, withRequests: withRequests)
        let results = RuntimeControl.decode(RuntimeControl.MitmHosts.self, from: await tunnel.control(.mitmHosts))
        decryptionResults = Dictionary((results?.hosts ?? []).map { ($0.host, $0) }) { first, _ in first }
    }
}

/// What the request list offers to the menu bar while it is on screen.
struct RequestListCommands {
    let paused: Bool
    let showsDetails: Bool
    /// nil on a page that has no pause (the proxies tables share the details command).
    let togglePause: (() -> Void)?
    /// nil where the list has no detail pane beside it (a narrow window, a phone).
    let toggleDetails: (() -> Void)?
    /// The request page of the Mac app only: its sources column and its table columns.
    var showsSources = false
    var toggleSources: (() -> Void)?
    var resetColumns: (() -> Void)?
    /// The debug request page of the Mac app: its quick filters, mirrored in the menu bar's 筛选 submenu.
    var quickFilters: [QuickFilterCommand] = []
    var clearFilters: (() -> Void)?

    struct QuickFilterCommand: Identifiable {
        let id: String
        let title: String
        let selected: Bool
        let toggle: () -> Void
    }
}

private struct RequestListCommandsKey: FocusedValueKey {
    typealias Value = RequestListCommands
}

extension FocusedValues {
    var requestListCommands: RequestListCommands? {
        get { self[RequestListCommandsKey.self] }
        set { self[RequestListCommandsKey.self] = newValue }
    }
}

/// One HTTP request: method and status, host and path, the response's kind, size and time.
struct CaptureRequestRow: View {
    let row: PacketCapture.RequestRow
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(row.method)
                        .font(.caption.weight(.bold))
                        .foregroundStyle(brand.primary)
                    Text(row.status.map { String($0) } ?? (row.inProgress ? "…" : "—"))
                        .font(.caption.weight(.semibold).monospacedDigit())
                        .foregroundStyle(statusColor)
                    Text(row.host)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(brand.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Text(verbatim: row.path)
                    .font(.footnote.monospaced())
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                    .truncationMode(.middle)
                HStack(spacing: 4) {
                    if let kind = row.kind {
                        tag(kind)
                    }
                    if row.isHTTP2 {
                        tag("H2")
                    }
                    if let stream = row.streamKind {
                        tag(row.messageCount > 0 ? "\(stream) \(row.messageCount)" : stream)
                    }
                    if row.note == "answered_locally" {
                        tag(String(localized: "本地应答"))
                    }
                    if row.rulesSkipped {
                        tag(String(localized: "改写未生效"))
                    }
                    if row.inProgress {
                        tag(String(localized: "进行中"))
                    }
                    Text(CaptureClock.time(row.startedAt))
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(brand.text2)
                }
            }
            Spacer(minLength: 4)
            VStack(alignment: .trailing, spacing: 3) {
                Text(TrafficFormat.bytes(row.responseSize))
                    .font(.footnote.weight(.semibold).monospacedDigit())
                    .foregroundStyle(brand.text)
                if let duration = row.duration {
                    Text("\(Int((duration * 1000).rounded())) ms")
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(brand.text2)
                }
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var statusColor: Color {
        guard let status = row.status else {
            return row.inProgress ? brand.text2 : brand.danger
        }
        if status >= 400 {
            return brand.danger
        }
        if status >= 300 {
            return brand.warning
        }
        return brand.success
    }

    private func tag(_ text: String) -> some View {
        Text(text)
            .font(.caption2.weight(.bold))
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .foregroundStyle(brand.text2)
            .background(brand.raised, in: RoundedRectangle(cornerRadius: BrandRadius.badge, style: .continuous))
    }
}

/// The request table of the Mac and of a wide iPad window: sortable columns, one selected row. Arrow keys move the
/// selection; the context menu copies the URL.
struct CaptureRequestTable: View {
    let rows: [PacketCapture.RequestRow]
    @Binding var selection: PacketCapture.RequestRow.ID?
    @Binding var sortOrder: [KeyPathComparator<PacketCapture.RequestRow>]
    @Environment(\.brand) private var brand
    #if os(macOS)
    /// The column choices, kept between launches; the type, size and time-taken columns start hidden so the table fits
    /// beside the inspector.
    @AppStorage("mac.table.captureRequests.columns.v1") private var storedColumns: Data?
    #endif

    /// Column widths. The Mac's fit the table beside an open inspector with one flexible column (the path); the
    /// host is fixed there.
    private enum Widths {
        static let time: (min: CGFloat?, ideal: CGFloat?, max: CGFloat?) = {
            #if os(macOS)
            return (min: 68, ideal: 68, max: 76)
            #else
            return (min: 64, ideal: 72, max: 96)
            #endif
        }()
        static let method: (min: CGFloat?, ideal: CGFloat?, max: CGFloat?) = {
            #if os(macOS)
            return (min: 44, ideal: 48, max: 64)
            #else
            return (min: 44, ideal: 56, max: 80)
            #endif
        }()
        static let status: (min: CGFloat?, ideal: CGFloat?, max: CGFloat?) = {
            #if os(macOS)
            return (min: 36, ideal: 40, max: 56)
            #else
            return (min: 40, ideal: 48, max: 64)
            #endif
        }()
        static let host: (min: CGFloat?, ideal: CGFloat?, max: CGFloat?) = {
            #if os(macOS)
            return (min: 90, ideal: 90, max: 90)
            #else
            return (min: 100, ideal: 180, max: nil)
            #endif
        }()
        static let path: (min: CGFloat?, ideal: CGFloat?, max: CGFloat?) = {
            #if os(macOS)
            return (min: 70, ideal: 110, max: nil)
            #else
            return (min: 120, ideal: 260, max: nil)
            #endif
        }()
    }

    private var columns: Binding<TableColumnCustomization<PacketCapture.RequestRow>> {
        #if os(macOS)
        return Binding(
            get: {
                if let data = storedColumns, let saved = try? JSONDecoder().decode(TableColumnCustomization<PacketCapture.RequestRow>.self, from: data) {
                    return saved
                }
                var initial = TableColumnCustomization<PacketCapture.RequestRow>()
                for id in ["type", "size", "duration"] {
                    initial[visibility: id] = .hidden
                }
                return initial
            },
            set: { storedColumns = try? JSONEncoder().encode($0) }
        )
        #else
        return .constant(TableColumnCustomization<PacketCapture.RequestRow>())
        #endif
    }

    var body: some View {
        Table(rows.sorted(using: sortOrder), selection: $selection, sortOrder: $sortOrder, columnCustomization: columns) {
            TableColumn("时间", value: \.startedAt) { row in
                TableCellContent {
                    Text(CaptureClock.time(row.startedAt))
                        .monospacedDigit()
                        .foregroundStyle(brand.text2)
                }
            }
            .width(min: Widths.time.min, ideal: Widths.time.ideal, max: Widths.time.max)
            .customizationID("time")
            TableColumn("方法", value: \.method) { row in
                TableCellContent {
                    Text(row.method)
                        .font(.body.monospaced().weight(.semibold))
                        .foregroundStyle(brand.primary)
                }
            }
            .width(min: Widths.method.min, ideal: Widths.method.ideal, max: Widths.method.max)
            .customizationID("method")
            TableColumn("状态", value: \.sortStatus) { row in
                TableCellContent {
                    Text(statusText(row))
                        .fontWeight(.semibold)
                        .monospacedDigit()
                        .foregroundStyle(statusColor(row))
                }
            }
            .width(min: Widths.status.min, ideal: Widths.status.ideal, max: Widths.status.max)
            .customizationID("status")
            TableColumn("主机", value: \.host) { row in
                TableCellContent {
                    Text(row.host)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .width(min: Widths.host.min, ideal: Widths.host.ideal, max: Widths.host.max)
            .customizationID("host")
            TableColumn("路径", value: \.path) { row in
                TableCellContent {
                    Text(verbatim: row.path)
                        .font(.body.monospaced())
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .width(min: Widths.path.min, ideal: Widths.path.ideal, max: Widths.path.max)
            .customizationID("path")
            TableColumn("类型") { row in
                TableCellContent {
                    Text(typeText(row))
                        .foregroundStyle(brand.text2)
                }
            }
            .width(min: 48, ideal: 80, max: 140)
            .customizationID("type")
            TableColumn("大小", value: \.responseSize) { row in
                TableCellContent {
                    Text(row.responseSize > 0 ? TrafficFormat.bytes(row.responseSize) : "")
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(min: 56, ideal: 72, max: 96)
            .customizationID("size")
            TableColumn("耗时", value: \.sortDuration) { row in
                TableCellContent {
                    Text(row.duration.map { "\(Int(($0 * 1000).rounded())) ms" } ?? "")
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(min: 56, ideal: 68, max: 96)
            .customizationID("duration")
        }
        .accessibilityLabel("请求")
        #if os(macOS)
        // No stripes: the empty area below the rows stays plain like the other Mac tables.
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        #endif
        .contextMenu(forSelectionType: PacketCapture.RequestRow.ID.self) { selected in
            if let row = rows.first(where: { selected.contains($0.id) }) {
                Button {
                    Pasteboard.copy(row.url)
                } label: {
                    Label("拷贝网址", systemImage: "doc.on.doc")
                }
            }
        }
    }

    /// HTTP/2, the kind of body and a local answer, in one short line.
    private func typeText(_ row: PacketCapture.RequestRow) -> String {
        var parts: [String] = []
        if row.isHTTP2 {
            parts.append("H2")
        }
        if let kind = row.kind {
            parts.append(kind)
        }
        if let stream = row.streamKind {
            parts.append(row.messageCount > 0 ? "\(stream) \(row.messageCount)" : stream)
        }
        if row.note == "answered_locally" {
            parts.append(String(localized: "本地应答"))
        }
        if row.rulesSkipped {
            parts.append(String(localized: "改写未生效"))
        }
        return parts.joined(separator: " · ")
    }

    private func statusText(_ row: PacketCapture.RequestRow) -> String {
        if let status = row.status {
            return String(status)
        }
        return row.inProgress || (row.endedAt == nil && row.note == nil) ? "…" : String(localized: "失败")
    }

    /// Green 2xx, amber 3xx, red 4xx/5xx or no response, gray while waiting.
    private func statusColor(_ row: PacketCapture.RequestRow) -> Color {
        guard let status = row.status else {
            if row.note == "answered_locally" || row.inProgress || (row.endedAt == nil && row.note == nil) {
                return brand.text2
            }
            return brand.danger
        }
        if status >= 400 {
            return brand.danger
        }
        if status >= 300 {
            return brand.warning
        }
        return brand.success
    }
}

/// Request times as `14:03:27` whatever the system's clock setting: a 12-hour time with its "下午" does not fit the
/// table's time column and lines up badly down a list.
enum CaptureClock {
    static func time(_ date: Date) -> String {
        date.formatted(Date.VerbatimFormatStyle(
            format: "\(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits):\(second: .twoDigits)",
            timeZone: .current,
            calendar: .current
        ))
    }
}

extension PacketCapture.RequestRow {
    /// The status column's order: answered requests by code, then the ones without a status.
    var sortStatus: Int {
        status ?? Int.max
    }

    /// The duration column's order: finished requests by time taken, then the ones still waiting.
    var sortDuration: TimeInterval {
        duration ?? .greatestFiniteMagnitude
    }
}


/// The request search field on iOS. On macOS the field sits on the table's column instead (see `workbench`).
private struct PhoneRequestSearch: ViewModifier {
    @Binding var query: String

    func body(content: Content) -> some View {
        #if os(macOS)
        content
        #else
        content.searchable(text: $query, prompt: Text("搜索或表达式，如 status:4xx"))
        #endif
    }
}
