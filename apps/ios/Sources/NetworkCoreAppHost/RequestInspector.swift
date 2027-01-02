import NetworkCoreBridge
import SwiftUI
#if os(macOS)
import AppKit
#endif

// The inspector of one connection, as the Mac shows it beside the list and the phone on a pushed page
// (AnixOps Design `guidelines/live-data.md` L22-L25). The pieces are the same on both; each page puts them in its own
// container. Values the platform cannot know are left out, never shown as unknown (L25).

/// One labelled value of the inspector.
struct InspectorFact: View {
    let title: LocalizedStringKey
    let value: String
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(title)
                .foregroundStyle(brand.text2)
            Spacer(minLength: 8)
            Text(verbatim: value)
                .foregroundStyle(brand.text)
                .multilineTextAlignment(.trailing)
                .textSelection(.enabled)
        }
        .font(.subheadline)
        .accessibilityElement(children: .combine)
        // The value is selectable text, so the combined element is not plain text to the audit: one role for it.
        .accessibilityAddTraits(.isStaticText)
    }
}

/// The chips under the host: route (with node), protocol, transport, and the status with its live duration.
struct InspectorChips: View {
    let connection: RuntimeControl.Connection
    @Environment(\.brand) private var brand

    var body: some View {
        #if os(macOS)
        // Whole badges: the row of all four when it fits, otherwise the status badge on a row of its own.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 6) {
                leadingChips
                statusChip
                Spacer(minLength: 0)
            }
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    leadingChips
                    Spacer(minLength: 0)
                }
                statusChip
            }
        }
        #else
        HStack(spacing: 6) {
            leadingChips
            statusChip
            Spacer(minLength: 0)
        }
        #endif
    }

    @ViewBuilder
    private var leadingChips: some View {
        RouteChip(route: connection.route, node: LiveText.node(of: connection))
        tag(connection.protocolLabel)
        // The engine reports TCP or UDP; a well-known port names the protocol above, the transport stays plain.
        tag(connection.network.uppercased())
    }

    private func tag(_ text: String) -> some View {
        Text(verbatim: text)
            .font(.caption.weight(.semibold))
            .foregroundStyle(brand.text2)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(brand.raised, in: RoundedRectangle(cornerRadius: BrandRadius.badge, style: .continuous))
            .accessibilityIdentifier("badge-tag")
    }

    @ViewBuilder
    private var statusChip: some View {
        if connection.isActive {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                statusLabel(LiveText.duration(connection.duration(now: LiveClock.at(context.date))))
            }
        } else {
            statusLabel(LiveText.duration(connection.duration(now: LiveClock.now)))
        }
    }

    private func statusLabel(_ duration: String) -> some View {
        HStack(spacing: 4) {
            Circle()
                .fill(brand.liveColor(connection.status))
                .frame(width: 6, height: 6)
                .accessibilityIdentifier("icon-status")
            Text(verbatim: "\(LiveText.status(connection.status)) · \(duration)")
                .monospacedDigit()
                #if os(macOS)
                .lineLimit(1)
                .fixedSize()
                #endif
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(brand.text)
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(brand.raised, in: RoundedRectangle(cornerRadius: BrandRadius.badge, style: .continuous))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
        .accessibilityIdentifier("badge-status")
    }
}

/// Who made the connection (L22): the application with its icon and process number, or the device on the shared
/// network. Nothing when the engine reports neither, as on the macOS and iOS tunnels; there is no "unknown" line.
struct InspectorIdentity: View {
    let connection: RuntimeControl.Connection
    @Environment(\.brand) private var brand

    var body: some View {
        if let app = connection.app {
            HStack(spacing: 6) {
                #if os(macOS)
                Image(nsImage: NSWorkspace.shared.icon(forFile: app.path))
                    .resizable()
                    .frame(width: 16, height: 16)
                    .accessibilityHidden(true)
                #endif
                Text(verbatim: app.name)
                    .foregroundStyle(brand.text)
                    .macGeometry(role: .text, name: "key", style: .subheadline)
                if let pid = connection.pid {
                    Text(verbatim: "PID \(pid)")
                        .monospacedDigit()
                        .foregroundStyle(brand.text2)
                        .macGeometry(role: .text, name: "value", style: .subheadline)
                }
                Spacer(minLength: 0)
            }
            .font(.subheadline)
            .lineLimit(1)
            .help(connection.processPath ?? "")
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isStaticText)
            .accessibilityIdentifier("inspector.identity")
        } else if let device = connection.lanDevice {
            HStack(spacing: 6) {
                Image(systemName: "laptopcomputer.and.iphone")
                    .foregroundStyle(brand.text2)
                    .accessibilityIdentifier("icon-device")
                Text(verbatim: device)
                    .foregroundStyle(brand.text)
                Spacer(minLength: 0)
            }
            .font(.subheadline)
            .lineLimit(1)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isStaticText)
            .accessibilityIdentifier("inspector.identity")
        }
    }
}

/// 路由判定: the rule that matched, with its place and rule set, then the policy groups down to the node and why that
/// node was chosen. The engine does not report the rules that did not match, so there are no lines for them. It
/// explains the decision and cannot change it; 转到测试服务器 sends the connection's destination elsewhere from now on
/// (`ConnectionRedirectSheet`).
struct RouteDecisionSection: View {
    var tunnel: TunnelController
    let connection: RuntimeControl.Connection
    @State private var hits: RuntimeControl.RuleHits?
    @State private var groups: [RuntimeControl.Groups.Group] = []
    @State private var redirecting = false
    @Environment(\.brand) private var brand

    var body: some View {
        let decision = RouteDecision(for: connection, hits: hits, groups: groups)
        VStack(alignment: .leading, spacing: 8) {
            if let trace = decision.trace {
                checkedLines(trace)
            }
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(verbatim: LiveText.rule(decision.rule))
                    .font(.headline)
                    .foregroundStyle(brand.text)
                    .textSelection(.enabled)
                Text("命中")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(brand.text2)
            }
            if let place = placeText(decision) {
                Text(verbatim: place)
                    .font(.footnote)
                    .foregroundStyle(brand.text2)
            }
            if let trace = decision.trace, !trace.groups.isEmpty {
                groupSteps(trace)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: "arrow.turn.down.right")
                        .font(.caption)
                        .foregroundStyle(brand.text2)
                        .accessibilityHidden(true)
                        .accessibilityIdentifier("icon-route-step")
                    Text(verbatim: path(decision))
                        .font(.subheadline)
                        .foregroundStyle(brand.text)
                        .textSelection(.enabled)
                }
                if let reason = reasonText(decision) {
                    Text(verbatim: reason)
                        .font(.footnote)
                        .foregroundStyle(brand.text2)
                }
            }
            redirectButton
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("inspector.routeDecision")
        .task(id: connection.id) {
            guard tunnel.connection == .connected else {
                return
            }
            hits = RuntimeControl.decode(RuntimeControl.RuleHits.self, from: await tunnel.control(.ruleHits))
            groups = RuntimeControl.decode(RuntimeControl.Groups.self, from: await tunnel.control(.groups))?.groups ?? []
        }
    }

    /// Nothing for a target a redirect cannot match.
    @ViewBuilder
    private var redirectButton: some View {
        if let match = ConnectionRedirectMatch(target: connection.target, network: connection.network) {
            Button("转到测试服务器") {
                redirecting = true
            }
            .buttonStyle(.bordered)
            #if os(iOS)
            // 44 pt for a finger (platforms.md P3).
            .controlSize(.large)
            #endif
            .geometryButton()
            .accessibilityIdentifier("connections.redirect")
            .sheet(isPresented: $redirecting) {
                ConnectionRedirectSheet(tunnel: tunnel, match: match)
                    .formSheetFrame()
                    .brandSheet()
                    .environment(\.brand, brand)
            }
        }
    }

    /// The rules tried before the match, as quiet lines with a cross, and how many more the engine did not keep or
    /// passed over by index. Nothing when the engine tried none (modes, the first rule).
    @ViewBuilder
    private func checkedLines(_ trace: ConnectionDetails.RouteTrace) -> some View {
        if trace.omitted > 0 || !trace.checked.isEmpty || trace.skippedByIndex > 0 {
            VStack(alignment: .leading, spacing: 3) {
                if trace.omitted > 0 {
                    Text("… 另有 \(trace.omitted) 条")
                        .foregroundStyle(brand.text2)
                }
                ForEach(trace.checked) { item in
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Image(systemName: "xmark")
                            .font(.caption2)
                            .accessibilityIdentifier("icon-rule-unmatched")
                        Text(verbatim: LiveText.rule(item.rule))
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if item.result == .skippedNoAddress {
                            Text("无地址，已跳过")
                        }
                    }
                    .foregroundStyle(brand.text2)
                }
                if trace.skippedByIndex > 0 {
                    Text("域名索引略过 \(trace.skippedByIndex) 条")
                        .foregroundStyle(brand.text2)
                }
            }
            .font(.caption)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("section-route-checked")
        }
    }

    /// The policy groups down to the outbound, each with the member it picked and why.
    @ViewBuilder
    private func groupSteps(_ trace: ConnectionDetails.RouteTrace) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(trace.groups) { step in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: "arrow.turn.down.right")
                        .font(.caption)
                        .foregroundStyle(brand.text2)
                        .accessibilityHidden(true)
                        .accessibilityIdentifier("icon-route-step")
                    Text(verbatim: "\(LiveText.policy(step.group)) › \(LiveText.policy(step.picked))")
                        .font(.subheadline)
                        .foregroundStyle(brand.text)
                        .textSelection(.enabled)
                    if let reason = step.reason {
                        Text(verbatim: LiveText.groupReason(reason))
                            .font(.footnote)
                            .foregroundStyle(brand.text2)
                    }
                }
            }
            if let outbound = trace.outbound, trace.groups.last?.picked != outbound {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: "arrow.turn.down.right")
                        .font(.caption)
                        .foregroundStyle(brand.text2)
                        .accessibilityHidden(true)
                        .accessibilityIdentifier("icon-route-step")
                    Text(verbatim: LiveText.policy(outbound))
                        .font(.subheadline)
                        .foregroundStyle(brand.text)
                }
            }
        }
    }

    /// The rule set and the place in the list: `Rule set media · No. 12`, or the final rule.
    private func placeText(_ decision: RouteDecision) -> String? {
        if decision.isFinal {
            return String(localized: "兜底规则")
        }
        var parts: [String] = []
        if let set = decision.ruleSet {
            parts.append(String(localized: "规则集 \(set)"))
        }
        if let position = decision.position {
            parts.append(String(localized: "第 \(position) 条"))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    /// The groups and the node, each once: `Proxy › jp-1`.
    private func path(_ decision: RouteDecision) -> String {
        var steps: [String] = []
        for step in decision.groups + [decision.outbound] where !steps.contains(step) {
            steps.append(LiveText.policy(step))
        }
        return steps.joined(separator: " › ")
    }

    private func reasonText(_ decision: RouteDecision) -> String? {
        switch decision.reason {
        case let .byLatency(milliseconds?):
            return String(localized: "按延迟选出 · \(milliseconds) ms")
        case .byLatency:
            return String(localized: "按延迟选出")
        case .selected:
            return String(localized: "手动选择")
        case .fallback:
            return String(localized: "故障转移")
        case nil:
            return nil
        }
    }
}

/// Upload and download of the connection, each with its arrow (L5).
struct InspectorThroughput: View {
    let connection: RuntimeControl.Connection

    var body: some View {
        VStack(spacing: 8) {
            InspectorThroughputRow(arrow: "▲", title: "上传", text: TrafficFormat.traffic(connection.upload, of: connection), isUpload: true)
            InspectorThroughputRow(arrow: "▼", title: "下载", text: TrafficFormat.traffic(connection.download, of: connection), isUpload: false)
            InspectorFact(title: "时长", value: LiveText.duration(connection.duration(now: LiveClock.now)))
        }
    }
}

private struct InspectorThroughputRow: View {
    let arrow: String
    let title: LocalizedStringKey
    let text: String
    let isUpload: Bool
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(spacing: 6) {
            Text(verbatim: arrow)
                .foregroundStyle(isUpload ? brand.liveUpload : brand.liveDownload)
            Text(title)
                .foregroundStyle(brand.text2)
            Spacer(minLength: 8)
            Text(verbatim: text)
                .font(.subheadline.monospacedDigit())
                .foregroundStyle(brand.text)
        }
        .font(.subheadline)
        .accessibilityElement(children: .combine)
    }
}

/// Where the connection went and when: target, redirect, start, end and the error, whichever the engine reports.
struct InspectorAddresses: View {
    let connection: RuntimeControl.Connection

    var body: some View {
        VStack(spacing: 8) {
            InspectorFact(title: "目标", value: connection.destination)
            // Known to the engine only when it resolved the target itself; left out otherwise (L25).
            if let ip = connection.details.remoteIP, !connection.destination.hasPrefix(ip) {
                InspectorFact(title: "远端地址", value: ip)
            }
            if let region = connection.details.remoteGeo?.label {
                InspectorFact(title: "地区", value: region)
            }
            if let source = connection.details.source, !source.isLocal, let address = source.address {
                InspectorFact(
                    title: "来源设备",
                    value: source.device.map { "\($0) · \(address)" } ?? address
                )
            }
            if let host = connection.host, !host.isEmpty, !connection.destination.hasPrefix(host) {
                InspectorFact(title: "主机名", value: host)
            }
            if let redirect = connection.redirect {
                InspectorFact(title: "重定向到", value: redirect.destination)
                InspectorFact(title: "重定向规则", value: redirect.rule)
                if let plugin = redirect.plugin {
                    InspectorFact(title: "重定向来源", value: String(localized: "插件“\(plugin)”"))
                }
            }
            InspectorFact(title: "开始", value: connection.startedAt.formatted(LiveText.clock))
            if let ended = connection.endedAt {
                InspectorFact(title: "结束", value: ended.formatted(LiveText.clock))
            }
            if let error = connection.error {
                InspectorFact(
                    title: "错误",
                    value: error == "rejected" ? String(localized: "被规则拒绝") : String(localized: "连接失败")
                )
            }
        }
    }
}
