import Charts
import NetworkCoreBridge
import SwiftUI

// The views of the activity and request pages that iOS and macOS share (AnixOps Design `guidelines/live-data.md`).
// Each is the content of a card or a pane; the page puts it in its own card (`Tile` on iOS, `MacCard` on macOS).
// Live values change without animation; only the throughput chart slides, and not with Reduce Motion (L13).

// MARK: - Meaning colours (L4)

extension BrandPalette {
    /// Upload is `chart-3`, download `chart-2`; a route and a status keep their colour on every card, chart, chip
    /// and row. Colour never stands alone: each use has a word, an arrow or a symbol beside it (L5).
    var liveUpload: Color { chart3 }
    var liveDownload: Color { chart2 }
    var liveProxy: Color { chart1 }
    var liveDirect: Color { success }
    var liveRejected: Color { danger }
    var liveChanged: Color { warning }
    var liveEnded: Color { text3 }

    func liveColor(_ route: RuntimeControl.Connection.Route) -> Color {
        switch route {
        case .proxy:
            return liveProxy
        case .direct:
            return liveDirect
        case .reject:
            return liveRejected
        }
    }

    /// The status stripe (L19): success while active, label-3 once ended, danger when failed or rejected.
    func liveColor(_ status: RuntimeControl.Connection.Status) -> Color {
        switch status {
        case .active:
            return success
        case .done:
            return liveEnded
        case .failed, .rejected:
            return liveRejected
        }
    }

    func liveColor(_ kind: DashboardEventLog.Kind) -> Color {
        switch kind {
        case .connected:
            return success
        case .disconnected:
            return liveEnded
        case .network:
            return liveChanged
        case .error:
            return liveRejected
        }
    }

    /// A latency grade: success when quick, warning when slow, label-3 when not measured.
    func liveColor(_ grade: LatencyGrade) -> Color {
        switch grade {
        case .good:
            return success
        case .fair, .poor:
            return liveChanged
        case .unknown:
            return liveEnded
        }
    }
}

// MARK: - Clock

/// The "now" the live pages measure elapsed time against. The demo's screenshots are compared pixel by pixel, so
/// in a demo build it is the demo's fixed clock (`TunnelController.demoClock`); everywhere else it is the wall clock.
enum LiveClock {
    static var now: Date {
        #if DEBUG
        TunnelController.isDemo ? TunnelController.demoClock : Date()
        #else
        Date()
        #endif
    }

    /// `date`, a tick of a `TimelineView`, or the demo's fixed clock.
    static func at(_ date: Date) -> Date {
        #if DEBUG
        TunnelController.isDemo ? TunnelController.demoClock : date
        #else
        date
        #endif
    }
}

// MARK: - Words

/// The words of live data, looked up in the catalogue.
enum LiveText {
    /// 24-hour `HH:mm:ss`, whatever the system's clock setting: the table and the inspector show times alike.
    static let clock = Date.VerbatimFormatStyle(
        format: "\(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits):\(second: .twoDigits)",
        timeZone: .current,
        calendar: .current
    )

    static func route(_ route: RuntimeControl.Connection.Route) -> String {
        switch route {
        case .proxy:
            return String(localized: "policy.proxy")
        case .direct:
            return String(localized: "直连")
        case .reject:
            return String(localized: "拒绝")
        }
    }

    static func status(_ status: RuntimeControl.Connection.Status) -> String {
        switch status {
        case .active:
            return String(localized: "进行中")
        case .done:
            return String(localized: "已结束")
        case .failed:
            return String(localized: "出错")
        case .rejected:
            return String(localized: "已拦截")
        }
    }

    static func state(_ filter: RequestStateFilter) -> String {
        switch filter {
        case .all:
            return String(localized: "全部")
        case .active:
            return String(localized: "活跃")
        case .ended:
            return String(localized: "已结束")
        case .failed:
            return String(localized: "失败")
        }
    }

    static func kind(_ kind: RequestToken.Kind) -> String {
        switch kind {
        case .site:
            return String(localized: "站点")
        case .policy:
            return String(localized: "策略")
        case .route:
            return String(localized: "线路")
        case .rule:
            return String(localized: "规则")
        case .status:
            return String(localized: "状态")
        case .app:
            return String(localized: "应用")
        case .device:
            return String(localized: "设备")
        }
    }

    /// The words a person may type for a token's kind besides its English name.
    static var kindAliases: [RequestToken.Kind: [String]] {
        var aliases: [RequestToken.Kind: [String]] = [:]
        for kind in RequestToken.Kind.allCases {
            aliases[kind] = [Self.kind(kind)]
        }
        return aliases
    }

    /// A token's value as the field shows it: routes and statuses by their words, `DIRECT` and `REJECT` by theirs.
    static func tokenValue(_ token: RequestToken) -> String {
        switch token.kind {
        case .route:
            switch token.value {
            case "proxy":
                return route(.proxy)
            case "direct":
                return route(.direct)
            default:
                return route(.reject)
            }
        case .status:
            switch token.value {
            case "active":
                return status(.active)
            case "done":
                return status(.done)
            case "failed":
                return status(.failed)
            default:
                return status(.rejected)
            }
        case .policy:
            return policy(token.value)
        case .site, .rule, .app, .device:
            return token.value
        }
    }

    /// A token as the field shows it, `Policy: Direct`.
    static func tokenLabel(_ token: RequestToken) -> String {
        String(localized: "\(kind(token.kind))：\(tokenValue(token))")
    }

    /// A policy by name; the two built-in outbounds by their words.
    static func policy(_ name: String) -> String {
        switch name {
        case "DIRECT":
            return String(localized: "直连")
        case "REJECT":
            return String(localized: "拒绝")
        default:
            return name
        }
    }

    /// Why a policy group picked its member, in words.
    static func groupReason(_ reason: ConnectionDetails.RouteTrace.Reason) -> String {
        switch reason {
        case .selected:
            return String(localized: "已选定")
        case .fastest:
            return String(localized: "按延迟选出")
        case .firstHealthy:
            return String(localized: "首个可用")
        case .balanced:
            return String(localized: "按连接均衡分配")
        case .subnet:
            return String(localized: "按当前网络选择")
        case .unavailable:
            return String(localized: "无可用成员，使用兜底")
        }
    }

    /// Why a probe has no delay, in words.
    static func failure(_ failure: PathLatency.Failure) -> String {
        switch failure {
        case .timeout:
            return String(localized: "超时")
        case .unreachable:
            return String(localized: "无法到达")
        case .notPermitted:
            return String(localized: "系统不允许无特权探测")
        case .unsupported:
            return String(localized: "此平台不支持")
        }
    }

    /// The tooltip of a probed hop: the address probed and its delay or the reason it has none; the DNS hop lists every
    /// server. Empty for a hop nothing was probed for.
    static func hopHelp(_ hop: LatencyPath.Hop) -> String {
        var lines: [String] = []
        for probe in hop.probes {
            let result: String
            if let milliseconds = probe.milliseconds {
                result = "\(milliseconds) ms"
            } else if let failure = probe.failure {
                result = Self.failure(failure)
            } else {
                continue
            }
            lines.append(probe.address.isEmpty ? result : String(localized: "\(probe.address)：\(result)"))
        }
        return lines.joined(separator: "\n")
    }

    static func hop(_ kind: LatencyPath.HopKind) -> String {
        switch kind {
        case .gateway:
            return String(localized: "网关")
        case .dns:
            return "DNS"
        case .node:
            return String(localized: "当前节点")
        }
    }

    /// A rule as the table and the inspector write it: the type, a space, the value (`DOMAIN-SUFFIX youtube.com`).
    static func rule(_ text: String) -> String {
        guard let comma = text.firstIndex(of: ",") else {
            return text
        }
        return String(text[..<comma]) + " " + String(text[text.index(after: comma)...])
    }

    static func duration(_ seconds: TimeInterval) -> String {
        if seconds < 1 {
            return String(localized: "不到 1 秒")
        }
        return Duration.seconds(seconds.rounded(.down))
            .formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow, maximumUnitCount: 2))
    }

    static func window(_ window: ThroughputWindow) -> String {
        switch window {
        case .minute:
            return String(localized: "1 分钟")
        case .tenMinutes:
            return String(localized: "10 分钟")
        case .hour:
            return String(localized: "1 小时")
        }
    }

    /// The node a proxied connection went through, for the route chip; direct and rejected connections have none.
    static func node(of connection: RuntimeControl.Connection) -> String? {
        connection.route == .proxy ? connection.outbound : nil
    }
}

// MARK: - Chip

/// The route as a chip: a dot in the route's colour, the word, and for a proxied connection its node.
struct RouteChip: View {
    let route: RuntimeControl.Connection.Route
    var node: String?
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(spacing: 4) {
            Circle()
                .fill(brand.liveColor(route))
                .frame(width: 6, height: 6)
                .accessibilityIdentifier("icon-route")
            Text(verbatim: LiveText.route(route))
                .fixedSize()
            if let node, !node.isEmpty {
                Text(verbatim: node)
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(brand.text)
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(brand.raised, in: RoundedRectangle(cornerRadius: BrandRadius.badge, style: .continuous))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
        .accessibilityIdentifier("badge-route")
    }
}

// MARK: - Throughput (L7)

/// Upload above the axis and download below it, on one time scale. A connect or a network change is marked on the
/// curve where it happened.
struct ThroughputChart: View {
    let samples: [ThroughputSample]
    let window: ThroughputWindow
    /// The peaks of the window: each half of the chart is scaled to its own, so a quiet upload stays visible beside
    /// a busy download.
    let uploadPeak: UInt64
    let downloadPeak: UInt64
    let markers: [DashboardEventLog.Event]
    var height: CGFloat = 120
    @Environment(\.brand) private var brand
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Whether the chart already had samples before this render. The first fill (empty to the first sample) must
    /// not animate: marks and gradients inserted inside an animated transaction can settle in a different final
    /// state on a loaded machine.
    @State private var hadSamples = false

    /// The slide between live updates: none with Reduce Motion, none for the first fill, and none in a demo build,
    /// whose data never changes after it loads.
    private var slideAnimation: Animation? {
        #if DEBUG
        if TunnelController.isDemo { return nil }
        #endif
        return (reduceMotion || !hadSamples) ? nil : .linear(duration: 1)
    }

    var body: some View {
        let end = samples.last?.date ?? LiveClock.now
        let start = end.addingTimeInterval(-window.seconds)
        Chart {
            uploadMarks
            downloadMarks
            zeroRule
            eventMarks
        }
        .chartXScale(domain: start...end)
        .chartYScale(domain: -1.1...1.1)
        .chartYAxis(.hidden)
        .chartXAxis {
            AxisMarks(values: .automatic(desiredCount: 4)) { _ in
                AxisGridLine()
                AxisValueLabel(format: window == .minute ? .dateTime.minute().second() : .dateTime.hour().minute())
            }
        }
        #if !os(macOS)
        .overlay(alignment: .topLeading) {
            peakLabel(uploadPeak)
        }
        .overlay(alignment: .bottomLeading) {
            peakLabel(downloadPeak)
                .padding(.bottom, 22)
        }
        #endif
        // The chart slides a second at a time once it has samples; with Reduce Motion, the first fill, or the demo
        // it redraws. `hadSamples` is updated after the render that first shows samples, so that render is unanimated.
        .animation(slideAnimation, value: samples.last?.date)
        .onChange(of: samples.last?.date, initial: true) { _, date in
            hadSamples = date != nil
        }
        .frame(height: height)
        .uiGeometry(role: .chart, name: "throughput-chart")
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel(Text("吞吐曲线"))
        .accessibilityValue(Text(summary))
    }

    private func peakLabel(_ bytes: UInt64) -> some View {
        Text("峰值 \(TrafficFormat.rate(bytes))")
            .font(.caption2.monospacedDigit())
            .foregroundStyle(brand.text2)
            .padding(.leading, 4)
    }

    private var summary: String {
        let up: String = TrafficFormat.rate(samples.last?.upload ?? 0)
        let down: String = TrafficFormat.rate(samples.last?.download ?? 0)
        return String(localized: "上传 \(up)，下载 \(down)")
    }

    /// On the Mac the card is the system's grouped background, so the fills fade out instead of into a brand surface.
    private var fadeColor: Color {
        #if os(macOS)
        return .clear
        #else
        return brand.surface
        #endif
    }

    private var uploadFill: LinearGradient {
        LinearGradient(colors: [brand.liveUpload, fadeColor], startPoint: .top, endPoint: .bottom)
    }

    private var downloadFill: LinearGradient {
        LinearGradient(colors: [brand.liveDownload, fadeColor], startPoint: .bottom, endPoint: .top)
    }

    private func up(_ sample: ThroughputSample) -> Double {
        Double(sample.upload) / Double(max(1, uploadPeak))
    }

    private func down(_ sample: ThroughputSample) -> Double {
        -Double(sample.download) / Double(max(1, downloadPeak))
    }

    /// Each half is a fill that fades into the card toward the axis, and a line on the curve.
    @ChartContentBuilder
    private var uploadMarks: some ChartContent {
        ForEach(samples, id: \.date) { (sample: ThroughputSample) in
            AreaMark(
                x: .value("t", sample.date),
                yStart: .value("zero", 0.0),
                yEnd: .value("up", up(sample)),
                series: .value("series", "up-fill")
            )
            .foregroundStyle(uploadFill)
            LineMark(
                x: .value("t", sample.date),
                y: .value("up", up(sample)),
                series: .value("series", "up-line")
            )
            .foregroundStyle(brand.liveUpload)
            .lineStyle(StrokeStyle(lineWidth: 1.5))
        }
    }

    @ChartContentBuilder
    private var downloadMarks: some ChartContent {
        ForEach(samples, id: \.date) { (sample: ThroughputSample) in
            AreaMark(
                x: .value("t", sample.date),
                yStart: .value("zero", 0.0),
                yEnd: .value("down", down(sample)),
                series: .value("series", "down-fill")
            )
            .foregroundStyle(downloadFill)
            LineMark(
                x: .value("t", sample.date),
                y: .value("down", down(sample)),
                series: .value("series", "down-line")
            )
            .foregroundStyle(brand.liveDownload)
            .lineStyle(StrokeStyle(lineWidth: 1.5))
        }
    }

    @ChartContentBuilder
    private var zeroRule: some ChartContent {
        RuleMark(y: .value("zero", 0.0))
            .foregroundStyle(brand.border)
            .lineStyle(StrokeStyle(lineWidth: 0.5))
    }

    @ChartContentBuilder
    private var eventMarks: some ChartContent {
        ForEach(markers, id: \.id) { (event: DashboardEventLog.Event) in
            RuleMark(x: .value("event", event.date))
                .foregroundStyle(brand.liveChanged)
                .lineStyle(StrokeStyle(lineWidth: 1, dash: [3, 3]))
        }
    }
}

/// The current rates above the chart, then the chart with its window control: upload and download side by side in
/// large type with the peak of the window under each (L7).
struct ThroughputPanel: View {
    let history: ThroughputHistory
    let traffic: RuntimeControl.Traffic?
    let events: [DashboardEventLog.Event]
    var compact = false
    /// The chart carries the gate's identifier also when it is not compact (the Mac's activity page).
    var tagsChart = false
    @State private var window = ThroughputWindow.minute
    @Environment(\.brand) private var brand

    var body: some View {
        let samples = history.samples(window)
        let peak = history.peak(window)
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 24) {
                figure("▲", "上传", traffic?.uploadRate, peak.upload, brand.liveUpload)
                    .accessibilityID(compact ? "overview.upload" : nil)
                figure("▼", "下载", traffic?.downloadRate, peak.download, brand.liveDownload)
                    .accessibilityID(compact ? "overview.download" : nil)
            }
            Picker("时间范围", selection: $window) {
                ForEach(ThroughputWindow.allCases) { option in
                    Text(verbatim: LiveText.window(option)).tag(option)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            ThroughputChart(
                samples: samples,
                window: window,
                uploadPeak: peak.upload,
                downloadPeak: peak.download,
                markers: ThroughputHistory.markers(events, window: window, now: samples.last?.date ?? LiveClock.now),
                height: compact ? 130 : 170
            )
            .accessibilityID(compact || tagsChart ? "overview.traffic_chart" : nil)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("activity.card.throughput")
    }

    private func figure(
        _ arrow: String,
        _ title: LocalizedStringKey,
        _ current: UInt64?,
        _ peak: UInt64,
        _ swatch: Color
    ) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 4) {
                Text(verbatim: arrow)
                    .foregroundStyle(swatch)
                Text(title)
                    .foregroundStyle(brand.text2)
            }
            .font(.caption)
            Text(verbatim: current.map(TrafficFormat.rate) ?? "–")
                .font(Font.title.weight(.semibold).monospacedDigit())
                .foregroundStyle(brand.text)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
            Text("峰值 \(TrafficFormat.rate(peak))")
                .font(.caption.monospacedDigit())
                .foregroundStyle(brand.text2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Latency path (L8)

/// Device → gateway → DNS → node → target. Each measured hop takes its grade's colour and the slowest is marked with
/// its share; a hop the platform cannot measure is dashed and says so.
struct LatencyPathView: View {
    let path: LatencyPath
    /// Opens the node (L3).
    var openNode: (() -> Void)?
    /// Opens the DNS settings (L3); the gateway opens a popover of its own and the target, unmeasured, has no link.
    var openDNS: (() -> Void)?
    @Environment(\.brand) private var brand
    @State private var showsGateway = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 0) {
                station(dot: brand.border, title: Text("本机"), value: nil, emphasized: false, identifier: "activity.latency.hop.device")
                ForEach(path.hops) { hop in
                    link(for: hop)
                    hopStation(hop)
                }
                // The engine measures the node hop and nothing beyond it, so the last segment is dashed (L8).
                link(color: brand.liveEnded, dashed: true)
                station(dot: brand.liveEnded, title: Text("目标"), value: Text("无法测量"), emphasized: false, identifier: "activity.latency.hop.target")
            }
            if let total = path.total {
                Text("合计 \(total) ms")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("activity.card.latency")
    }

    private func link(for hop: LatencyPath.Hop) -> some View {
        link(color: hop.measurement == .unavailable ? brand.liveEnded : brand.liveColor(hop.grade), dashed: hop.measurement == .unavailable)
    }

    private func link(color: Color, dashed: Bool) -> some View {
        PathLine()
            .stroke(color, style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: dashed ? [4, 3] : []))
            .frame(minWidth: 12, maxWidth: .infinity)
            .frame(height: 10)
            .padding(.horizontal, 2)
            .accessibilityHidden(true)
    }

    @ViewBuilder
    private func hopStation(_ hop: LatencyPath.Hop) -> some View {
        let isSlowest = path.slowest?.kind == hop.kind
        let swatch = hop.measurement == .unavailable ? brand.liveEnded : brand.liveColor(hop.grade)
        let content = station(
            dot: swatch,
            title: Text(verbatim: LiveText.hop(hop.kind)),
            value: valueText(hop),
            emphasized: isSlowest,
            share: isSlowest ? path.slowest?.share : nil,
            identifier: "activity.latency.hop.\(hop.kind.rawValue)"
        )
        .help(LiveText.hopHelp(hop))
        switch hop.kind {
        case .node:
            if let openNode {
                Button(action: openNode) {
                    content
                }
                .buttonStyle(.plain)
            } else {
                content
            }
        case .dns:
            if let openDNS {
                Button(action: openDNS) {
                    content
                }
                .buttonStyle(.plain)
            } else {
                content
            }
        case .gateway:
            Button {
                showsGateway = true
            } label: {
                content
            }
            .buttonStyle(.plain)
            .popover(isPresented: $showsGateway) {
                gatewayDetails(hop)
            }
        }
    }

    /// The gateway's address, its delay or the reason it has none, and when it was measured.
    private func gatewayDetails(_ hop: LatencyPath.Hop) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: LiveText.hop(.gateway))
                .font(.headline)
                .foregroundStyle(brand.text)
            if let probe = hop.probes.first {
                if !probe.address.isEmpty {
                    detailRow("地址", Text(verbatim: probe.address))
                }
                if let milliseconds = probe.milliseconds {
                    detailRow("延迟", Text(verbatim: "\(milliseconds) ms"))
                } else if let failure = probe.failure {
                    detailRow("无法测量", Text(verbatim: LiveText.failure(failure)))
                }
            } else {
                Text("网络没有提供网关地址")
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
            }
            if let measuredAt = path.measuredAt {
                detailRow("测量时间", Text(measuredAt, format: LiveText.clock))
            }
        }
        .padding(16)
        .frame(minWidth: 220, alignment: .leading)
        .accessibilityIdentifier("activity.latency.gatewayDetails")
    }

    private func detailRow(_ title: LocalizedStringKey, _ value: Text) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(title)
                .foregroundStyle(brand.text2)
            Spacer(minLength: 8)
            value
                .monospacedDigit()
                .foregroundStyle(brand.text)
        }
        .font(.subheadline)
    }

    private func valueText(_ hop: LatencyPath.Hop) -> Text {
        switch hop.measurement {
        case .unavailable:
            return Text("无法测量")
        case .pending:
            return Text(verbatim: "—")
        case let .milliseconds(value):
            return Text(verbatim: "\(value) ms")
        }
    }

    private func station(dot: Color, title: Text, value: Text?, emphasized: Bool, share: Int? = nil, identifier: String) -> some View {
        VStack(spacing: 3) {
            Circle()
                .fill(dot)
                .frame(width: emphasized ? 12 : 9, height: emphasized ? 12 : 9)
                .frame(height: 10)
                .accessibilityIdentifier("icon-hop")
            title
                .font(.caption.weight(emphasized ? .bold : .regular))
                .foregroundStyle(brand.text2)
                .lineLimit(1)
            if let value {
                value
                    .font(.caption.weight(.semibold).monospacedDigit())
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
            }
            if let share {
                Text("最慢 \(share)%")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(brand.liveChanged)
            }
        }
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
        .accessibilityIdentifier(identifier)
    }
}

private struct PathLine: Shape {
    func path(in rect: CGRect) -> Path {
        Path { path in
            path.move(to: CGPoint(x: rect.minX, y: rect.midY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.midY))
        }
    }
}

// MARK: - Active connections (L10)

/// The count of active connections, one stacked bar by route with its numbers, and the busiest sites.
struct ConnectionsSummary: View {
    let breakdown: RouteBreakdown
    /// Opens the request list filtered to a value (L3).
    var open: ((RequestQuery) -> Void)?
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Button {
                var query = RequestQuery()
                query.state = .active
                open?(query)
            } label: {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: String(breakdown.active))
                        .font(.title.weight(.semibold).monospacedDigit())
                        .foregroundStyle(brand.text)
                    Text("个活跃连接")
                        .font(.callout)
                        .foregroundStyle(brand.text2)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(open == nil)
            .accessibilityIdentifier("overview.connections.open")
            bar
            legend
            let sources = breakdown.topApps.isEmpty ? breakdown.topSites : breakdown.topApps
            if !sources.isEmpty {
                VStack(spacing: 0) {
                    ForEach(Array(sources.enumerated()), id: \.element.id) { index, site in
                        siteRow(site, isApp: !breakdown.topApps.isEmpty)
                            .overlay(alignment: .top) {
                                if index > 0 {
                                    Rectangle().fill(brand.border).frame(height: 1)
                                }
                            }
                    }
                }
                // Named for the parity gate only where the engine reports the programs.
                .accessibilityElement(children: .contain)
                .accessibilityID(breakdown.topApps.isEmpty ? nil : "overview.top_apps")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("activity.card.connections")
    }

    private var bar: some View {
        let total = max(1, breakdown.total)
        return GeometryReader { proxy in
            HStack(spacing: 0) {
                segment(.proxy, breakdown.proxy, total, proxy.size.width)
                segment(.direct, breakdown.direct, total, proxy.size.width)
                segment(.reject, breakdown.rejected, total, proxy.size.width)
                Spacer(minLength: 0)
            }
            .background(brand.raised)
            .clipShape(Capsule())
        }
        .frame(height: 8)
        .accessibilityHidden(true)
    }

    private func segment(_ route: RuntimeControl.Connection.Route, _ count: Int, _ total: Int, _ width: CGFloat) -> some View {
        Rectangle()
            .fill(brand.liveColor(route))
            .frame(width: width * CGFloat(count) / CGFloat(total))
    }

    private var legend: some View {
        HStack(spacing: 14) {
            legendItem(.proxy, breakdown.proxy)
            legendItem(.direct, breakdown.direct)
            legendItem(.reject, breakdown.rejected)
            Spacer(minLength: 0)
        }
        .font(.caption)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("overview.egress_split")
    }

    private func legendItem(_ route: RuntimeControl.Connection.Route, _ count: Int) -> some View {
        Button {
            var query = RequestQuery()
            query.add(RequestToken(.route, RequestToken.routeKey(route)))
            open?(query)
        } label: {
            HStack(spacing: 4) {
                Circle()
                    .fill(brand.liveColor(route))
                    .frame(width: 7, height: 7)
                    .accessibilityIdentifier("icon-legend")
                Text(verbatim: LiveText.route(route))
                    .foregroundStyle(brand.text2)
                Text(verbatim: String(count))
                    .font(.caption.weight(.semibold).monospacedDigit())
                    .foregroundStyle(brand.text)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(open == nil)
        .accessibilityElement(children: .combine)
    }

    private func siteRow(_ site: RouteBreakdown.Site, isApp: Bool) -> some View {
        Button {
            var query = RequestQuery()
            query.add(RequestToken(isApp ? .app : .site, site.host))
            open?(query)
        } label: {
            HStack(spacing: 10) {
                MonogramBadge(host: site.host)
                    .scaleEffect(0.75)
                    .frame(width: 26, height: 26)
                Text(verbatim: site.host)
                    .font(.subheadline)
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                Text(verbatim: String(site.connections))
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(brand.text2)
            }
            .frame(minHeight: 36)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(open == nil)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(isApp ? "row-app-\(site.host)" : "row-site-\(site.host)")
    }
}

// MARK: - Today's traffic (L9)

/// One row of hour (or day) cells for proxied bytes and one for direct, opacity by volume, with the total and the
/// split written under them.
struct TrafficRibbonView: View {
    let ribbon: TrafficRibbon
    @Environment(\.brand) private var brand

    private static let labelWidth: CGFloat = 40

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            row(.proxy)
            row(.direct)
            axis
            Text("合计 \(TrafficFormat.bytes(ribbon.total)) · 代理 \(TrafficFormat.bytes(ribbon.proxyTotal)) · 直连 \(TrafficFormat.bytes(ribbon.directTotal))")
                .font(.footnote.monospacedDigit())
                .foregroundStyle(brand.text2)
                .padding(.top, 2)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("activity.card.traffic")
    }

    private func row(_ route: RuntimeControl.Connection.Route) -> some View {
        HStack(spacing: 6) {
            Text(verbatim: LiveText.route(route))
                .font(.caption)
                .foregroundStyle(brand.text2)
                .lineLimit(1)
                .frame(width: Self.labelWidth, alignment: .leading)
            HStack(spacing: 2) {
                ForEach(ribbon.cells) { cell in
                    cellView(route == .proxy ? cell.proxy : cell.direct, base: brand.liveColor(route))
                }
            }
        }
    }

    private func cellView(_ bytes: UInt64, base: Color) -> some View {
        let strength = ribbon.intensity(bytes)
        return RoundedRectangle(cornerRadius: 2, style: .continuous)
            .fill(bytes == 0 ? brand.raised : base)
            .frame(maxWidth: .infinity)
            .frame(height: 16)
            .opacity(bytes == 0 ? 1 : 0.2 + 0.8 * strength)
    }

    @ViewBuilder
    private var axis: some View {
        HStack(spacing: 0) {
            Spacer().frame(width: Self.labelWidth + 6)
            switch ribbon.period {
            case .today:
                Text(verbatim: "0")
                Spacer()
                Text(verbatim: "12")
                Spacer()
                Text(verbatim: "24")
            case .week:
                if let first = ribbon.cells.first, let last = ribbon.cells.last {
                    Text(first.start, format: .dateTime.month().day())
                    Spacer()
                    Text(last.start, format: .dateTime.month().day())
                }
            }
        }
        .font(.caption2.monospacedDigit())
        .foregroundStyle(brand.text2)
        .accessibilityHidden(true)
    }
}

// MARK: - Rule hits (L11)

/// The five rules with the most hits, each with its route and a bar, then the share that fell through to the final
/// rule. A high final share is a signal, not an error, so it is not coloured as one.
struct RuleHitsView: View {
    let summary: RuleHitSummary?
    var open: ((RequestQuery) -> Void)?
    @Environment(\.brand) private var brand

    var body: some View {
        content
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("activity.card.ruleHits")
    }

    @ViewBuilder
    private var content: some View {
        if let summary, !summary.rows.isEmpty || summary.finalHits > 0 {
            VStack(alignment: .leading, spacing: 10) {
                let peak = Double(max(1, summary.rows.first?.hits ?? 1))
                ForEach(summary.rows) { row in
                    Button {
                        var query = RequestQuery()
                        query.add(RequestToken(.rule, row.rule))
                        open?(query)
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 8) {
                                RouteChip(route: row.route, node: nil)
                                Text(verbatim: row.rule)
                                    .font(.subheadline)
                                    .foregroundStyle(brand.text)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                                    .help(row.rule)
                                Spacer(minLength: 8)
                                Text(verbatim: String(row.hits))
                                    .font(.footnote.monospacedDigit())
                                    .foregroundStyle(brand.text2)
                            }
                            meter(Double(row.hits) / peak, fill: brand.liveColor(row.route))
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(open == nil)
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("row-rule-\(row.index)")
                }
                if let percent = summary.finalPercent {
                    Button {
                        var query = RequestQuery()
                        query.add(RequestToken(.rule, "FINAL"))
                        open?(query)
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text("兜底规则")
                                    .font(.subheadline)
                                    .foregroundStyle(brand.text)
                                Spacer(minLength: 8)
                                Text("占 \(percent)%")
                                    .font(.footnote.monospacedDigit())
                                    .foregroundStyle(brand.text2)
                            }
                            meter(Double(percent) / 100, fill: brand.text3)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(open == nil)
                    .accessibilityElement(children: .combine)
                }
                Text("自规则载入起累计")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            }
        } else {
            Text("暂无命中")
                .font(.subheadline)
                .foregroundStyle(brand.text2)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func meter(_ fraction: Double, fill: Color) -> some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(brand.raised)
                Capsule()
                    .fill(fill)
                    .frame(width: max(4, proxy.size.width * min(1, max(0, fraction))))
            }
        }
        .frame(height: 6)
        .accessibilityHidden(true)
    }
}

// MARK: - Events (L12)

/// The three latest events on one line, newest first, each with a dot in its meaning colour.
struct EventsLine: View {
    let events: [DashboardEventLog.Event]
    @Environment(\.brand) private var brand

    var body: some View {
        let latest = Array(events.prefix(3))
        Group {
            if latest.isEmpty {
                Text("暂无事件")
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 18) {
                        ForEach(latest) { event in
                            item(event)
                        }
                        Spacer(minLength: 0)
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(latest) { event in
                            item(event)
                        }
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("activity.events")
    }

    private func item(_ event: DashboardEventLog.Event) -> some View {
        HStack(spacing: 6) {
            Circle()
                .fill(brand.liveColor(event.kind))
                .frame(width: 8, height: 8)
                .accessibilityIdentifier("icon-event")
            Text(verbatim: event.text)
                .font(.subheadline)
                .foregroundStyle(brand.text)
                .lineLimit(1)
            Text(event.date, format: .dateTime.hour().minute())
                .font(.caption.monospacedDigit())
                .foregroundStyle(brand.text2)
        }
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityElement(children: .combine)
    }
}

/// Every event kept, newest first.
struct AllEventsView: View {
    var model: DashboardModel
    @Environment(\.brand) private var brand

    var body: some View {
        List {
            if model.events.events.isEmpty {
                Text("暂无事件")
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
            }
            ForEach(model.events.events) { event in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Circle()
                        .fill(brand.liveColor(event.kind))
                        .frame(width: 8, height: 8)
                        .accessibilityHidden(true)
                    Text(verbatim: event.text)
                        .foregroundStyle(brand.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(event.date, format: .dateTime.month().day().hour().minute())
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(brand.text2)
                }
                .accessibilityElement(children: .combine)
                .listRowBackground(brand.surface)
            }
        }
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("全部事件")
        .inlineNavigationTitle()
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("清空") {
                    model.clearEvents()
                }
                .disabled(model.events.events.isEmpty)
            }
        }
    }
}

// MARK: - Context line (L6)

/// Network, profile, outbound mode, current node and exit address as plain values: a callout label over a headline
/// value, no cards.
struct ActivityContextLine: View {
    var tunnel: TunnelController
    var model: DashboardModel
    /// The iOS home shows 接管方式 as a cell of this grid; the Mac pages have their own takeover row.
    var showsTakeover = false
    @Environment(\.brand) private var brand

    var body: some View {
        let current = LatencyPath.currentNode(nodeName: tunnel.nodeName, groups: model.groups)
        contextLayout {
            contextItem("网络", DashboardModel.name(of: model.network.interface))
            if let profile = tunnel.subscriptions.active?.name, !profile.isEmpty {
                contextItem("配置", profile)
            }
            contextItem("出站模式", ProxyModeText.title(tunnel.mode))
            if let node = current.node, !node.isEmpty {
                contextItem("节点", nodeText(group: current.group, node: node))
            }
            exitItem
            if showsTakeover {
                takeoverItem
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("activity.context")
    }

    /// The Mac's window is wide enough for one row of equal columns; the phone's items wrap in an adaptive grid.
    @ViewBuilder
    private func contextLayout<Items: View>(@ViewBuilder _ items: () -> Items) -> some View {
        #if os(macOS)
        HStack(alignment: .top, spacing: 16) {
            items()
        }
        #else
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 130), spacing: 16, alignment: .topLeading)], alignment: .leading, spacing: 12) {
            items()
        }
        #endif
    }

    private func nodeText(group: String?, node: String) -> String {
        if let group, group != node {
            return "\(group) › \(node)"
        }
        return node
    }

    private func contextItem(_ title: LocalizedStringKey, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.callout)
                .foregroundStyle(brand.text2)
            Text(verbatim: value)
                .font(.headline)
                .foregroundStyle(brand.text)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    /// 接管方式 as a label-over-value cell; the value is the takeover menu, tinted like the other tappable values.
    private var takeoverItem: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("接管方式")
                .font(.callout)
                .foregroundStyle(brand.text2)
            TakeoverMenu(tunnel: tunnel)
                .font(.headline)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The exit address is looked up on request: the lookup is a request that follows the current mode and rules.
    @ViewBuilder
    private var exitItem: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("出口")
                .font(.callout)
                .foregroundStyle(brand.text2)
            switch model.exitLookup {
            case .idle:
                Button("查询") {
                    Task {
                        await model.lookUpExitAddress()
                    }
                }
                #if os(macOS)
                .buttonStyle(.link)
                .font(.headline)
                #else
                .buttonStyle(.plain)
                .font(.headline)
                .foregroundStyle(brand.primary)
                #endif
            case .loading:
                Text("查询中…")
                    .font(.headline)
                    .foregroundStyle(brand.text2)
            case let .done(address):
                HStack(spacing: 6) {
                    Text(verbatim: address.ip)
                        .font(.headline.monospacedDigit())
                        .foregroundStyle(brand.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                    if let region = address.region {
                        Text(verbatim: Locale.current.localizedString(forRegionCode: region) ?? region)
                            .font(.callout)
                            .foregroundStyle(brand.text2)
                    }
                }
            case .failed:
                Button("重试") {
                    Task {
                        await model.lookUpExitAddress()
                    }
                }
                #if os(macOS)
                .buttonStyle(.link)
                .font(.headline)
                #else
                .buttonStyle(.plain)
                .font(.headline)
                .foregroundStyle(brand.primary)
                #endif
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .disabled(tunnel.connection != .connected)
    }
}
