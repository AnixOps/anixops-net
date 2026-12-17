import NetworkCoreBridge
import SwiftUI

/// 概览 of 组网 on the Mac (docs/mesh-ui.md, 桌面端): native grouped sections (X7), not a card of the app's overview:
/// the network with its join switch, the regions, the notices, and the members with the lowest latency. Every value
/// is the mesh page's own (`MeshModel` and the shared answers `MeshView.members`, `notices`), drawn in the Mac's
/// way; nothing is worked out here. Without a network the first section says so and offers 添加网络.
struct MacMeshOverview: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// Opens the add-network sheet of the page.
    let addNetwork: () -> Void
    /// Opens the edit-network sheet of the page (the range of an automatic address is set there).
    let editNetwork: () -> Void
    /// Goes to another page of 组网: 路径 from a notice, 成员 from the list of the members.
    let show: (MacMeshSection) -> Void
    @Environment(\.brand) private var brand

    /// The members by region, in the order the page lists them.
    private var groups: [MeshObject] {
        MeshObject(MeshView.members(status: model.status, groupBy: "region", filter: "all", sort: "latency", query: "", devices: []))
            .objects("groups")
    }

    /// The four members with the lowest measured latency, this Mac left out.
    private var fastest: [MeshObject] {
        let answer = MeshObject(MeshView.members(status: model.status, groupBy: "none", filter: "all", sort: "latency", query: "", devices: []))
        let rows = answer.objects("groups").flatMap { $0.objects("rows") }
        return Array(
            rows
                .filter { !$0.bool("self") && $0.string("state") != "unreachable" && $0.int("latencyMs") != nil }
                .sorted { ($0.int("latencyMs") ?? 0) < ($1.int("latencyMs") ?? 0) }
                .prefix(4)
        )
    }

    /// The notices of the page; the region ones are in 本机, under the region row.
    private var notices: [MeshObject] {
        model.notices.filter {
            !["mesh.notice.region_rejected", "mesh.notice.region_suggestion"].contains($0.string("id") ?? "")
        }
    }

    var body: some View {
        // Native grouped sections like the other pages (docs/mesh-ui.md, 概览; X2, X7): the network and its join
        // switch, the regions, the notices, the members with the lowest latency. No card of its own.
        GroupedForm(maxWidth: .infinity) {
            networkSection
            if model.network != nil, !groups.isEmpty {
                regionsSection
            }
            noticesSection
            if model.network != nil {
                membersSection
            }
        }
        .scrollContentBackground(.hidden)
        .meshPageMargins()
    }

    /// A notice about a path or a link between regions has its answer on 路径.
    private func pathsNotice(_ notice: MeshObject) -> Bool {
        let id = notice.string("id") ?? ""
        return id.hasPrefix("mesh.notice.path_") || id.hasPrefix("mesh.notice.detour_") || id == "mesh.notice.link_down"
    }

    // MARK: Network

    /// The network: its name and state with the join switch, then the members online, the encryption mode and this
    /// Mac as key-value rows. Without a network the section says so and offers 添加网络.
    @ViewBuilder
    private var networkSection: some View {
        if let network = model.network {
            let state = network.string("state")
            let entry = model.entry
            let online = entry.int("online") ?? 0
            let total = entry.int("total") ?? 0
            Section {
                HStack(alignment: .center, spacing: 8) {
                    MeshStateDot(state: state)
                    Text(network.string("name") ?? network.string("id") ?? "")
                        .font(.headline)
                        .foregroundStyle(brand.text)
                        .lineLimit(1)
                    Text(MeshText.state(state))
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    MeshJoinToggle(tunnel: tunnel, model: model)
                }
                .listRowBackground(brand.surface)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("section-hero")
                if state == "joined" || state == "partial" {
                    LabeledContent("成员") {
                        Text("\(online)/\(total) 台在线")
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-online")
                }
                if let security = MeshText.security(network.string("security")) {
                    LabeledContent("加密模式") {
                        Text(security)
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-security")
                }
                if let own = model.own, let name = own.string("name") {
                    LabeledContent("本机") {
                        ownLine(name: name, address: own.string("address"))
                            .foregroundStyle(brand.text2)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    }
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-own")
                }
            }
        } else {
            Section {
                HStack(alignment: .center, spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("未加入网络")
                            .font(.headline)
                            .foregroundStyle(brand.text)
                        Text("加入网络后显示成员与子网。")
                            .foregroundStyle(brand.text2)
                    }
                    Spacer(minLength: 8)
                    Button("添加网络", action: addNetwork)
                        .buttonStyle(.borderedProminent)
                        .accessibilityIdentifier("mesh-add")
                }
                .listRowBackground(brand.surface)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("section-hero")
            }
        }
    }

    /// The name and the address without its prefix length: par-mac · 10.144.144.5.
    /// The address is monospaced, as it is on every other page.
    private func ownLine(name: String, address: String?) -> Text {
        guard let address else {
            return Text(verbatim: name)
        }
        let host = address.split(separator: "/").first.map(String.init) ?? address
        return Text(verbatim: "\(name) · ") + Text(verbatim: host).monospaced()
    }

    // MARK: Regions

    private var regionsSection: some View {
        Section("地区") {
            ForEach(groups, id: \.id) { group in
                MacMeshRegionRow(model: model, group: group)
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("section-region-\(group.string("key") ?? group.id)")
            }
        }
    }

    // MARK: Notices

    /// The refused command and the notices as rows of one section: the icon's colour is the weight (a failure is
    /// red, the rest amber), a jump on the right where the answer is on another page.
    @ViewBuilder
    private var noticesSection: some View {
        if model.refusal != nil || !notices.isEmpty {
            Section {
                if let refusal = model.refusal {
                    MacMeshNoticeRow(
                        key: "refusal",
                        text: MeshText.failure(refusal.code),
                        detail: refusal.detail,
                        isFailure: true,
                        jump: nil,
                        dismiss: { model.clearRefusal() }
                    )
                    .listRowBackground(brand.surface)
                }
                ForEach(notices, id: \.id) { notice in
                    MacMeshNoticeRow(
                        key: notice.id,
                        text: MeshText.notice(notice),
                        detail: MeshText.noticeDetail(notice),
                        isFailure: (notice.string("key") ?? "").hasPrefix("failure:"),
                        jump: pathsNotice(notice)
                            ? MacMeshJump(title: "查看路径") { show(.paths) }
                            : notice.string("action") == "network_settings" ? MacMeshJump(title: "编辑网络") { editNetwork() } : nil,
                        dismiss: nil
                    )
                    .listRowBackground(brand.surface)
                }
            }
        }
    }

    // MARK: Members

    private var membersSection: some View {
        let rows = fastest
        let slowest = max(rows.compactMap { $0.int("latencyMs") }.max() ?? 1, 1)
        return Section {
            if rows.isEmpty {
                Text("暂无成员")
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
            } else {
                ForEach(rows, id: \.id) { row in
                    HStack(alignment: .center, spacing: 12) {
                        Text(row.string("name") ?? "")
                            .accessibilityIdentifier("row-member-\(row.id)")
                            .foregroundStyle(brand.text)
                            .lineLimit(1)
                            .frame(width: 112, alignment: .leading)
                        Text(MeshText.role(row.string("role")) ?? "")
                            .foregroundStyle(brand.text2)
                            .lineLimit(1)
                            .frame(width: 56, alignment: .leading)
                        MacMeshLatencyBar(fraction: Double(row.int("latencyMs") ?? 0) / Double(slowest))
                        (Text(verbatim: "\(row.int("latencyMs") ?? 0)").foregroundStyle(brand.text)
                            + Text(verbatim: " ms").foregroundStyle(brand.text2))
                            .monospacedDigit()
                            .lineLimit(1)
                            .frame(width: 64, alignment: .trailing)
                    }
                    .listRowBackground(brand.surface)
                }
            }
        } header: {
            // The section's action at the trailing end of its header (docs/ui-ux.md, 作用范围对应的位置).
            HStack(alignment: .center, spacing: 8) {
                Text("延迟最低的成员")
                Spacer(minLength: 8)
                MacMeshJumpButton(jump: MacMeshJump(title: "全部成员") { show(.members) })
            }
            .accessibilityIdentifier("section-members")
        }
    }
}

/// A jump to another page of 组网: the words and what happens.
struct MacMeshJump {
    let title: LocalizedStringKey
    let run: () -> Void
}

/// 查看路径 and 全部成员: a borderless text button in the system accent.
private struct MacMeshJumpButton: View {
    let jump: MacMeshJump

    var body: some View {
        Button(action: jump.run) {
            Text(jump.title)
        }
        .buttonStyle(.borderless)
    }
}

// MARK: - Regions

/// One region: its name, local, reachable (through which border member) or unreachable, and on the right the
/// members here or the latency there. Unreachable is red text, not a red row.
private struct MacMeshRegionRow: View {
    var model: MeshModel
    let group: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
        let summary = group.object("summary")
        let state = summary?.string("state")
        HStack(alignment: .center, spacing: 8) {
            Text(model.regionName(group.string("key")))
                .foregroundStyle(brand.text)
                .lineLimit(1)
            Text(subtitle(summary: summary, state: state))
                .foregroundStyle(brand.text2)
                .lineLimit(1)
            Spacer(minLength: 8)
            trailing(summary: summary, state: state)
        }
        .accessibilityElement(children: .combine)
    }

    private func subtitle(summary: MeshObject?, state: String?) -> String {
        guard let summary else {
            return String(localized: "本地")
        }
        switch state {
        case "down":
            return String(localized: "跨区链路中断")
        case "detour":
            if let via = summary.string("viaName") {
                return String(localized: "已绕行 · 经 \(MeshText.region(via))")
            }
            return MeshText.regionLinkState(state)
        default:
            if let border = summary.object("exitBorder")?.string("name") {
                return String(localized: "可达 · 经 \(border)")
            }
            return MeshText.regionLinkState(state)
        }
    }

    @ViewBuilder
    private func trailing(summary: MeshObject?, state: String?) -> some View {
        if summary == nil {
            let count = group.int("count") ?? 0
            Text("\(count) 台")
                .monospacedDigit()
                .foregroundStyle(brand.text)
        } else if state == "down" {
            Text("不可达")
                .foregroundStyle(brand.danger)
        } else if let latency = summary?.int("latencyMs") {
            (Text(verbatim: "\(latency)").foregroundStyle(brand.text)
                + Text(verbatim: " ms").foregroundStyle(brand.text2))
                .monospacedDigit()
        }
    }
}

// MARK: - Notices

/// A notice as a row: the icon's colour is the weight (a failure is red, the rest amber), a jump on the right where
/// the answer is on another page. The icon is centred on the whole text block.
private struct MacMeshNoticeRow: View {
    /// The notice's key, for the identifiers.
    let key: String
    let text: String
    let detail: String?
    let isFailure: Bool
    let jump: MacMeshJump?
    let dismiss: (() -> Void)?
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            Image(systemName: isFailure ? "xmark.octagon.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(isFailure ? brand.danger : brand.warning)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 8) {
                Text(text)
                    .foregroundStyle(brand.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    // Marked so the geometry dump counts its lines: a two-line notice (title and reason) is a row of
                    // another kind than a one-line notice, not a one-line row that is too tall (G6).
                    .uiGeometry(role: .text, name: "notice", style: .body)
                    .textSelection(.enabled)
                if let detail {
                    DisclosureGroup {
                        Text(detail)
                            .monospaced()
                            .foregroundStyle(brand.text2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .textSelection(.enabled)
                    } label: {
                        Text("技术详情")
                            .foregroundStyle(brand.text2)
                    }
                }
            }
            if let jump {
                MacMeshJumpButton(jump: jump)
            }
            if let dismiss {
                Button(action: dismiss) {
                    Image(systemName: "xmark")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("关闭提示")
            }
        }
        .accessibilityIdentifier("mesh-notice")
    }
}

// MARK: - Latency bar

/// The latency as a bar against the slowest of the members shown, in the system accent.
private struct MacMeshLatencyBar: View {
    let fraction: Double
    @Environment(\.brand) private var brand

    var body: some View {
        GeometryReader { bar in
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(brand.raised)
                Capsule()
                    .fill(Color.accentColor)
                    .frame(width: max(6, bar.size.width * min(max(fraction, 0), 1)))
            }
        }
        .frame(height: 6)
        .frame(maxWidth: .infinity)
        .accessibilityHidden(true)
    }
}
