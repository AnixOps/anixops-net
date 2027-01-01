import NetworkCoreBridge
import NetworkExtension
import SwiftUI

/// Byte counts and rates as the traffic card and the connection list show them.
enum TrafficFormat {
    /// The one byte formatter of the app: file style (1 KB is 1000 bytes, as Finder and Settings show), numbers
    /// always, so zero reads `0 bytes` and never `Zero KB`.
    static func bytes(_ value: UInt64) -> String {
        let formatter = ByteCountFormatter()
        formatter.countStyle = .file
        formatter.allowsNonnumericFormatting = false
        return formatter.string(fromByteCount: Int64(clamping: value))
    }

    /// The traffic of one connection: a dash for one that was refused or failed before moving anything, since
    /// `0 bytes` would claim a transfer.
    static func traffic(_ bytes: UInt64, of connection: RuntimeControl.Connection) -> String {
        if bytes == 0, connection.status == .rejected || connection.status == .failed {
            return "—"
        }
        return Self.bytes(bytes)
    }

    static func rate(_ value: UInt64) -> String {
        "\(bytes(value))/s"
    }
}

/// Home screen card while connected: upload and download speed, totals and open connections, refreshed every
/// second from the engine. Tapping it opens the connection list.
struct TrafficCard: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var traffic: RuntimeControl.Traffic?

    var body: some View {
        NavigationLink {
            ConnectionsView(tunnel: tunnel)
        } label: {
            BrandCard {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 16) {
                        speed("arrow.up", "上传", traffic?.uploadRate)
                        speed("arrow.down", "下载", traffic?.downloadRate)
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(brand.text2)
                    }
                    if let traffic {
                        Text("本次已用 ↑\(TrafficFormat.bytes(traffic.uploadTotal)) ↓\(TrafficFormat.bytes(traffic.downloadTotal)) · \(traffic.active) 个连接")
                            .font(.footnote.monospacedDigit())
                            .foregroundStyle(brand.text2)
                    } else {
                        Text("连接记录")
                            .font(.footnote)
                            .foregroundStyle(brand.text2)
                    }
                }
            }
        }
        .buttonStyle(.plain)
        .task(id: tunnel.connection) {
            await poll()
        }
    }

    private func speed(_ symbol: String, _ title: LocalizedStringKey, _ value: UInt64?) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .font(.footnote.weight(.bold))
                .foregroundStyle(brand.primary)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .font(.caption)
                    .foregroundStyle(brand.text2)
                Text(value.map(TrafficFormat.rate) ?? "–")
                    .font(.body.weight(.semibold).monospacedDigit())
                    .foregroundStyle(brand.text)
                    .contentTransition(.numericText())
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func poll() async {
        while !Task.isCancelled, tunnel.connection == .connected {
            if let data = await tunnel.control(.traffic), let next = RuntimeControl.decodeTraffic(data) {
                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) {
                    traffic = next
                }
            }
            try? await Task.sleep(for: .seconds(1))
        }
        traffic = nil
    }
}

/// Every connection the engine is carrying, and the last closed ones: where it went, which rule matched, through
/// which policy groups and node, and how much it moved. Rows show a status color, a local letter badge for the
/// site, protocol and policy tags; chips filter by route, failures or UDP, and a third view sums by host.
/// Refreshed every second while shown.
struct ConnectionsView: View {
    enum Page: Hashable {
        case active
        case closed
        case hosts
    }

    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var list = RuntimeControl.Connections()
    @State private var loaded = false
    @State private var page = Page.active
    @State private var filter = RequestFilter.all
    @State private var paused = false
    @State private var query = ""
    @State private var confirmingCloseAll = false
    /// Nil until read, or when the engine has no capture (older kernels).
    @State private var capture: PacketCapture.Status?

    /// `seed` opens the list on a value an activity card was tapped on (live-data L3): a route, a site, a policy, a
    /// rule or a state.
    init(tunnel: TunnelController, seed: RequestQuery? = nil) {
        self.tunnel = tunnel
        let start = Self.start(for: seed)
        _filter = State(initialValue: start.filter)
        _query = State(initialValue: start.text)
        _page = State(initialValue: start.page)
    }

    /// The chip, the search text and the page that show what `seed` asks for.
    static func start(for seed: RequestQuery?) -> (filter: RequestFilter, text: String, page: Page) {
        guard let seed else {
            return (.all, "", .active)
        }
        var filter = RequestFilter.all
        var text = ""
        var page = Page.active
        for token in seed.tokens {
            switch token.kind {
            case .route:
                switch token.value {
                case "direct":
                    filter = .direct
                case "reject":
                    filter = .reject
                    page = .closed
                default:
                    filter = .proxy
                }
            case .site, .policy, .rule, .app, .device:
                if text.isEmpty {
                    text = token.value
                }
            case .status:
                if token.value == "failed" {
                    filter = .failed
                    page = .closed
                }
            }
        }
        switch seed.state {
        case .all, .active:
            break
        case .ended:
            page = .closed
        case .failed:
            page = .closed
            if filter == .all {
                filter = .failed
            }
        }
        return (filter, text, page)
    }

    var body: some View {
        List {
            #if os(iOS)
            recordsSection
            #endif
            Section {
                if page == .hosts {
                    if hosts.isEmpty {
                        emptyRow
                    }
                    ForEach(hosts) { host in
                        Button {
                            query = host.host
                            page = .active
                        } label: {
                            HostRow(host: host)
                        }
                        .buttonStyle(.plain)
                        .listRowBackground(brand.surface)
                    }
                } else {
                    if shown.isEmpty {
                        emptyRow
                    }
                    ForEach(shown) { connection in
                        NavigationLink {
                            ConnectionDetail(connection: connection, tunnel: tunnel, captureSupported: capture != nil)
                        } label: {
                            ConnectionRow(connection: connection)
                        }
                        .accessibilityIdentifier("connections.row")
                        .listRowBackground(brand.surface)
                        .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 16))
                        #if os(iOS)
                        .swipeActions(edge: .trailing) {
                            if connection.isActive, tunnel.connection == .connected {
                                Button(role: .destructive) {
                                    Task {
                                        _ = await tunnel.control(.closeConnection(connection.id))
                                        await load()
                                    }
                                } label: {
                                    Label("断开", systemImage: "xmark.circle")
                                }
                                .accessibilityIdentifier("connections.close")
                            }
                        }
                        #endif
                        #if os(macOS)
                        .contextMenu {
                            if connection.isActive, tunnel.connection == .connected {
                                Button(role: .destructive) {
                                    Task {
                                        _ = await tunnel.control(.closeConnection(connection.id))
                                        await load()
                                    }
                                } label: {
                                    Label("断开", systemImage: "xmark.circle")
                                }
                            }
                        }
                        #endif
                    }
                }
            } header: {
                VStack(alignment: .leading, spacing: 4) {
                    SavedCaptureBanner(tunnel: tunnel)
                    if showingLast {
                        Text("隧道已断开，显示断开前的记录")
                            .brandChromeText()
                    }
                    Text(summary)
                        .monospacedDigit()
                        .brandChromeText()
                    if let capture, capture.enabled {
                        CaptureStatusLine(status: capture)
                    }
                }
            } footer: {
                Text("站点标识为本机按主机名生成的字母，不联网获取图标。上传、下载为该连接经隧道的字节数；目标域名只保存在内存中，下次连接或退出 App 时清空。")
                    .brandChromeText()
            }
        }
        .scrollContentBackground(.hidden)
        .accessibilityIdentifier("requests.list")
        // The view switch and the filter chips are page controls, so they sit in the bar under the navigation
        // title, edge to edge, and the list scrolls beneath them. They used to be the list's first row, which
        // put them in a rounded inset-grouped card that scrolled away with the rows.
        .topControlBar(brand) {
            controlBar
        }
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("请求")
        .inlineNavigationTitle()
        #if os(iOS)
        // The home page hides its bar; this page needs its own, with the search field in it.
        .toolbar(.visible, for: .navigationBar)
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("筛选域名、规则或节点"))
        #else
        .searchable(text: $query, prompt: Text("筛选域名、规则或节点"))
        #endif
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                Button {
                    paused.toggle()
                } label: {
                    Image(systemName: paused ? "play.fill" : "pause.fill")
                }
                .accessibilityLabel(paused ? "继续刷新" : "暂停刷新")
                // The destructive action is not a neighbour of pause: it sits in the "more" menu and is confirmed
                // (AnixOps Design, actions D1 and D2).
                Menu {
                    if tunnel.connection == .connected || tunnel.viewedCapture != nil {
                        CaptureMenuItems(tunnel: tunnel, status: capture) {
                            await load()
                        }
                        Divider()
                    }
                    Button(role: .destructive) {
                        confirmingCloseAll = true
                    } label: {
                        Label("断开全部连接", systemImage: "xmark.circle")
                    }
                    .disabled(list.active.isEmpty || tunnel.connection != .connected || tunnel.viewedCapture != nil)
                    .accessibilityIdentifier("connections.close_all")
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .accessibilityLabel("更多")
            }
        }
        .confirmationDialog("断开全部 \(list.active.count) 个连接？", isPresented: $confirmingCloseAll, titleVisibility: .visible) {
            Button("全部断开", role: .destructive) {
                Task {
                    _ = await tunnel.control(.closeAll)
                    await load()
                }
            }
        } message: {
            Text("App 会自动重新建立需要的连接。")
        }
        .task(id: ListSource(connection: tunnel.connection, viewed: tunnel.viewedCapture?.id)) {
            while !Task.isCancelled {
                if !paused {
                    await load()
                }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    #if os(iOS)
    /// Proxy mode reaches the capture records from here; debug mode has them on its request list.
    @ViewBuilder
    private var recordsSection: some View {
        if tunnel.appMode != .debug {
            Section {
                CaptureRecordsLink(tunnel: tunnel)
                    .listRowBackground(brand.surface)
            }
        }
    }
    #endif

    private var controlBar: some View {
        VStack(spacing: 10) {
            Picker("连接", selection: $page) {
                Text("活跃 \(list.active.count)").tag(Page.active)
                Text("已结束 \(list.closed.count)").tag(Page.closed)
                Text("按站点").tag(Page.hosts)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityIdentifier("requests.scope")
            filterChips
        }
        .padding(.horizontal, 16)
        .padding(.top, 4)
        .padding(.bottom, 8)
    }

    private var filterChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(RequestFilter.allCases) { chip in
                    let selected = filter == chip
                    Button {
                        filter = chip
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
                }
            }
            .padding(.vertical, 1)
            .padding(.horizontal, 16)
        }
        .padding(.horizontal, -16)
    }

    private var emptyRow: some View {
        Text(emptyText)
            .font(.subheadline)
            .foregroundStyle(brand.text2)
            .frame(maxWidth: .infinity)
            .multilineTextAlignment(.center)
            .padding(.vertical, 24)
            .listRowBackground(Color.clear)
    }

    static func title(_ filter: RequestFilter) -> String {
        switch filter {
        case .all:
            return String(localized: "全部")
        case .proxy:
            // Requests that went through the proxy policy, named as the rule policy is.
            return String(localized: "policy.proxy")
        case .direct:
            return String(localized: "直连")
        case .reject:
            return String(localized: "拒绝")
        case .failed:
            return String(localized: "出错")
        case .udp:
            return "UDP"
        }
    }

    private func passes(_ connection: RuntimeControl.Connection) -> Bool {
        filter.matches(connection) && connection.matches(query)
    }

    private var shown: [RuntimeControl.Connection] {
        let all = page == .closed ? list.closed : Array(list.active.reversed())
        return all.filter(passes)
    }

    private var hosts: [HostTraffic] {
        HostTraffic.summarize((list.active + list.closed).filter(passes))
    }

    private var summary: String {
        if page == .hosts {
            return String(localized: "\(hosts.count) 个站点")
        }
        let bytes = shown.reduce(UInt64(0)) { $0 &+ $1.upload &+ $1.download }
        let count = String(localized: "\(shown.count) 个请求 · \(TrafficFormat.bytes(bytes))")
        return paused ? count + String(localized: " · 已暂停刷新") : count
    }

    /// What the list reads from: the running tunnel, or a saved capture session.
    private struct ListSource: Equatable {
        let connection: NEVPNStatus
        let viewed: String?
    }

    /// The tunnel is off and the list is the one kept from before it stopped.
    private var showingLast: Bool {
        tunnel.connection != .connected && tunnel.viewedCapture == nil && tunnel.lastConnections != nil
    }

    private var emptyText: LocalizedStringKey {
        if tunnel.connection != .connected, !showingLast, tunnel.viewedCapture == nil {
            return "连接后显示经过隧道的每个连接。"
        }
        if !query.isEmpty || filter != .all {
            return "没有匹配的连接"
        }
        if !loaded {
            return "正在读取…"
        }
        switch page {
        case .active:
            return "暂无活跃连接"
        case .closed:
            return "暂无已结束的连接"
        case .hosts:
            return "暂无流量"
        }
    }

    private func load() async {
        #if DEBUG
        if TunnelController.isDemo {
            list = tunnel.lastConnections ?? list
            loaded = true
            return
        }
        #endif
        guard let data = await tunnel.control(.connections), let next = RuntimeControl.decodeConnections(data) else {
            if tunnel.connection != .connected, tunnel.viewedCapture == nil {
                // Keep showing what went through the tunnel before it stopped.
                list = tunnel.lastConnections ?? RuntimeControl.Connections()
                loaded = tunnel.lastConnections != nil
            }
            return
        }
        list = next
        loaded = true
        if tunnel.viewedCapture == nil {
            tunnel.remember(next)
        }
        let status = await tunnel.control(.captureStatus)
        capture = RuntimeControl.decode(PacketCapture.Status.self, from: status)
    }
}

/// The letter badge in place of a site icon, colored from the host name.
struct MonogramBadge: View {
    let host: String
    @Environment(\.brand) private var brand

    var body: some View {
        // AnixOps Design chart colors on the neutral fill, so the letters stay distinct but on-palette.
        let palette = [brand.chart1, brand.chart2, brand.chart3, brand.chart4, brand.amberText]
        let color = palette[HostMonogram.colorIndex(for: host, count: palette.count)]
        Text(HostMonogram.letter(for: host))
            .font(.subheadline.weight(.bold))
            .foregroundStyle(color)
            .frame(width: 32, height: 32)
            .background(brand.raised, in: Circle())
            .accessibilityHidden(true)
    }
}

/// One request on a phone, in two lines (live-data L21): the site and how long it lasted, then the route chip with its
/// node, the rule in label-3 and the bytes. A 3 pt stripe at the leading edge carries the status (L19).
private struct ConnectionRow: View {
    let connection: RuntimeControl.Connection
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Text(verbatim: connection.hostName)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 4)
                #if os(iOS)
                if connection.captured {
                    Image(systemName: "record.circle")
                        .font(.caption)
                        .foregroundStyle(brand.primary)
                        .accessibilityLabel("有抓包内容")
                }
                #endif
                Text(verbatim: LiveText.duration(connection.duration(now: LiveClock.now)))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
            HStack(spacing: 6) {
                RouteChip(route: connection.route, node: LiveText.node(of: connection))
                    .layoutPriority(1)
                if connection.status == .failed {
                    Text(verbatim: LiveText.status(.failed))
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(brand.liveRejected)
                }
                Text(verbatim: connection.rule)
                    .font(.caption)
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 4)
                Text(verbatim: TrafficFormat.traffic(connection.upload &+ connection.download, of: connection))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
        }
        .padding(.vertical, 8)
        .padding(.leading, 14)
        .frame(minHeight: 44)
        .background(alignment: .leading) {
            Rectangle()
                .fill(brand.liveColor(connection.status))
                .frame(width: 3)
                .accessibilityIdentifier("requests.row.stripe")
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(Text(verbatim: LiveText.status(connection.status)))
        .accessibilityIdentifier("row-request-\(connection.id)")
    }
}

/// One host in the by-host view: its connection count, main outbound and bytes. Tapping it filters the list.
private struct HostRow: View {
    let host: HostTraffic
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(spacing: 12) {
            MonogramBadge(host: host.host)
            VStack(alignment: .leading, spacing: 2) {
                Text(host.host)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text("\(host.connections) 个连接 · \(host.outbound)")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            Text(TrafficFormat.bytes(host.bytes))
                .font(.footnote.monospacedDigit())
                .foregroundStyle(brand.text2)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityHint("显示这个主机的连接")
    }
}

/// One connection on its own page (live-data L22-L25): identity and chips, the route decision, throughput, addresses,
/// then the actions: copy as rule, and disconnect last.
private struct ConnectionDetail: View {
    let connection: RuntimeControl.Connection
    var tunnel: TunnelController
    /// The running engine can capture: offer the capture page, or say how to start capturing.
    let captureSupported: Bool
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss
    @State private var copied = false
    @State private var confirmingDisconnect = false

    private var canDisconnect: Bool {
        connection.isActive && tunnel.connection == .connected && tunnel.viewedCapture == nil
    }

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 10) {
                    Text(verbatim: connection.hostName)
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(brand.text)
                        .textSelection(.enabled)
                    InspectorChips(connection: connection)
                    InspectorIdentity(connection: connection)
                }
                .padding(.vertical, 4)
            }
            .listRowBackground(brand.surface)
            Section {
                RouteDecisionSection(tunnel: tunnel, connection: connection)
                    .accessibilityIdentifier("section-inspector-route")
            } header: {
                Text("路由判定")
                    .brandChromeText()
            }
            .listRowBackground(brand.surface)
            Section {
                InspectorThroughput(connection: connection)
                    .accessibilityIdentifier("section-inspector-throughput")
            } header: {
                Text("流量")
                    .brandChromeText()
            }
            .listRowBackground(brand.surface)
            Section {
                InspectorAddresses(connection: connection)
                    .accessibilityIdentifier("section-inspector-addresses")
            } header: {
                Text("地址")
                    .brandChromeText()
            }
            .listRowBackground(brand.surface)
            if connection.captured {
                Section {
                    NavigationLink {
                        CaptureDetailView(tunnel: tunnel, connection: connection)
                    } label: {
                        Label("抓包内容", systemImage: "doc.text.magnifyingglass")
                    }
                }
                .listRowBackground(brand.surface)
            } else if captureSupported {
                Section {
                    Text("此连接建立时未抓包。在请求列表右上角“更多”中开始抓包后，新连接可查看和导出内容。")
                        .font(.footnote)
                        .foregroundStyle(brand.text2)
                }
                .listRowBackground(brand.surface)
            }
            Section {
                Button {
                    Pasteboard.copy(RuleSuggestion.line(for: connection))
                    copied = true
                } label: {
                    Label(copied ? "已复制" : "复制为规则", systemImage: "doc.on.doc")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                .accessibilityIdentifier("inspector.copyAsRule")
                if canDisconnect {
                    Button(role: .destructive) {
                        confirmingDisconnect = true
                    } label: {
                        Text("断开连接")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("inspector.disconnect")
                }
            }
            .listRowBackground(Color.clear)
        }
        .accessibilityIdentifier("requests.detail")
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("连接详情")
        .inlineNavigationTitle()
        .confirmationDialog(
            "断开 \(connection.hostName) 的连接？",
            isPresented: $confirmingDisconnect,
            titleVisibility: .visible
        ) {
            Button("断开", role: .destructive) {
                Task {
                    _ = await tunnel.control(.closeConnection(connection.id))
                    dismiss()
                }
            }
        }
    }
}

extension View {
    /// Page controls pinned under the navigation bar. On iOS 26 and later they join the bar's scroll edge
    /// effect, so rows fade out under them like under the title; before that the bar has the page background.
    @ViewBuilder
    func topControlBar<Bar: View>(_ brand: BrandPalette, @ViewBuilder _ bar: () -> Bar) -> some View {
        #if compiler(>=6.2)
        if #available(iOS 26.0, macOS 26.0, *) {
            safeAreaBar(edge: .top, spacing: 0, content: bar)
        } else {
            safeAreaInset(edge: .top, spacing: 0) {
                bar().background(brand.bg)
            }
        }
        #else
        safeAreaInset(edge: .top, spacing: 0) {
            bar().background(brand.bg)
        }
        #endif
    }
}
