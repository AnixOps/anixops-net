import NetworkCoreBridge
import SwiftUI

/// 概览 of 组网 on the Mac (docs/mesh-ui.md, 桌面端): the network on the slate card of the app's overview, one card
/// per region beside it, the notices, and the members with the lowest latency. Every value is the mesh page's own
/// (`MeshModel` and the shared answers `MeshView.members`, `notices`), drawn in the Mac's way; nothing is worked
/// out here. Without a network the card says so and offers 添加网络.
struct MacMeshOverview: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// Opens the add-network sheet of the page.
    let addNetwork: () -> Void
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
        ScrollView {
            VStack(spacing: 14) {
                HStack(alignment: .top, spacing: 14) {
                    MacMeshHero(model: model, tunnel: tunnel, addNetwork: addNetwork)
                        .frame(maxHeight: .infinity)
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("section-hero")
                    if model.network != nil, !groups.isEmpty {
                        regionColumn
                            .frame(width: 300)
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
                if let refusal = model.refusal {
                    MacMeshNoticeCard(
                        key: "refusal",
                        text: MeshText.failure(refusal.code),
                        detail: refusal.detail,
                        isFailure: true,
                        jump: nil,
                        dismiss: { model.clearRefusal() }
                    )
                }
                ForEach(notices, id: \.id) { notice in
                    MacMeshNoticeCard(
                        key: notice.id,
                        text: MeshText.notice(notice),
                        detail: MeshText.noticeDetail(notice),
                        isFailure: (notice.string("key") ?? "").hasPrefix("failure:"),
                        jump: pathsNotice(notice) ? MacMeshJump(title: "查看路径") { show(.paths) } : nil,
                        dismiss: nil
                    )
                }
                if model.network != nil {
                    membersCard
                }
            }
            .padding(24)
            .frame(maxWidth: .infinity)
        }
    }

    /// A notice about a path or a link between regions has its answer on 路径.
    private func pathsNotice(_ notice: MeshObject) -> Bool {
        let id = notice.string("id") ?? ""
        return id.hasPrefix("mesh.notice.path_") || id.hasPrefix("mesh.notice.detour_") || id == "mesh.notice.link_down"
    }

    // MARK: Regions

    private var regionColumn: some View {
        VStack(spacing: 14) {
            ForEach(groups, id: \.id) { group in
                MacMeshRegionCard(model: model, group: group)
                    .accessibilityIdentifier("section-region-\(group.string("key") ?? group.id)")
            }
        }
    }

    // MARK: Members

    private var membersCard: some View {
        let rows = fastest
        let slowest = max(rows.compactMap { $0.int("latencyMs") }.max() ?? 1, 1)
        return VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .center, spacing: 8) {
                Text("延迟最低的成员")
                    .font(.headline)
                    .foregroundStyle(brand.text)
                Spacer(minLength: 8)
                MacMeshJumpButton(jump: MacMeshJump(title: "全部成员") { show(.members) })
            }
            if rows.isEmpty {
                Text("暂无成员")
                    .foregroundStyle(brand.text2)
            } else {
                Grid(alignment: .center, horizontalSpacing: 16, verticalSpacing: 14) {
                    ForEach(rows, id: \.id) { row in
                        GridRow {
                            Text(row.string("name") ?? "")
                                .accessibilityIdentifier("row-member-\(row.id)")
                                .foregroundStyle(brand.text)
                                .lineLimit(1)
                                .gridColumnAlignment(.leading)
                            Text(MeshText.role(row.string("role")) ?? "")
                                .foregroundStyle(brand.text2)
                                .lineLimit(1)
                                .gridColumnAlignment(.leading)
                            MacMeshLatencyBar(fraction: Double(row.int("latencyMs") ?? 0) / Double(slowest))
                            HStack(alignment: .firstTextBaseline, spacing: 3) {
                                Text(verbatim: "\(row.int("latencyMs") ?? 0)")
                                    .monospacedDigit()
                                    .foregroundStyle(brand.text)
                                Text(verbatim: "ms")
                                    .foregroundStyle(brand.text2)
                            }
                            .gridColumnAlignment(.trailing)
                        }
                    }
                }
            }
        }
        .meshCard(brand)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("section-members")
    }
}

/// A jump to another page of 组网: the words and what happens.
struct MacMeshJump {
    let title: LocalizedStringKey
    let run: () -> Void
}

/// 查看路径 › and 全部成员 ›: a text button with a chevron at the text's size.
private struct MacMeshJumpButton: View {
    let jump: MacMeshJump
    @Environment(\.brand) private var brand

    var body: some View {
        Button(action: jump.run) {
            HStack(alignment: .center, spacing: 4) {
                Text(jump.title)
                Image(systemName: "chevron.right")
                    .font(.body.weight(.semibold))
                    .accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(brand.primary)
    }
}

extension View {
    /// A rounded card on the surface colour with the same padding on every side, the gap between its rows.
    fileprivate func meshCard(_ brand: BrandPalette) -> some View {
        padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.border))
            .uiGeometry(role: .section, name: "card")
    }
}

// MARK: - Hero

/// The network on the slate card: the mark, the name with its state, the join switch, and under them the members
/// online, the encryption mode and this Mac. The switch is the mesh page's own (`MeshJoinToggle`).
private struct MacMeshHero: View {
    var model: MeshModel
    var tunnel: TunnelController
    let addNetwork: () -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let network = model.network {
                joined(network)
            } else {
                empty
            }
        }
        .foregroundStyle(Brand.line)
        .padding(20)
        .frame(maxWidth: .infinity, minHeight: 180, alignment: .leading)
        .background(brand.heroGradient, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous)
                .strokeBorder(Brand.lineEdge, lineWidth: 1)
        )
        .uiGeometry(role: .section, name: "hero")
    }

    private func mark(joined: Bool) -> some View {
        Image(systemName: "point.3.connected.trianglepath.dotted")
            .font(.largeTitle.weight(.semibold))
            .frame(width: 68, height: 68)
            .background(Brand.lineFill, in: Circle())
            .overlay(Circle().strokeBorder(joined ? Brand.sky : Brand.lineRuleStrong, lineWidth: 1.5))
            .accessibilityHidden(true)
    }

    @ViewBuilder
    private func joined(_ network: MeshObject) -> some View {
        let state = network.string("state")
        let entry = model.entry
        let online = entry.int("online") ?? 0
        let total = entry.int("total") ?? 0
        HStack(alignment: .center, spacing: 16) {
            mark(joined: state == "joined" || state == "partial")
            VStack(alignment: .leading, spacing: 4) {
                Text(network.string("name") ?? network.string("id") ?? "")
                    .font(.title.weight(.bold))
                    .lineLimit(1)
                HStack(alignment: .center, spacing: 6) {
                    MeshStateDot(state: state)
                    Text(MeshText.state(state))
                        .font(.callout)
                        .foregroundStyle(Brand.lineMuted)
                }
            }
            Spacer(minLength: 8)
            // The hero is slate in both themes, so the switch always draws in the dark appearance.
            MeshJoinToggle(tunnel: tunnel, model: model)
                .environment(\.colorScheme, .dark)
        }
        Spacer(minLength: 0)
        HStack(alignment: .center, spacing: 10) {
            if state == "joined" || state == "partial" {
                MacMeshHeroTag(
                    kind: "online",
                    text: String(localized: "\(online)/\(total) 台在线"),
                    emphasized: true
                )
            }
            if let security = MeshText.security(network.string("security")) {
                MacMeshHeroTag(kind: "security", text: security, emphasized: false)
            }
            if let own = model.own, let name = own.string("name") {
                MacMeshHeroTag(kind: "own", text: ownLine(name: name, address: own.string("address")), emphasized: false)
            }
            Spacer(minLength: 0)
        }
    }

    /// The name and the address without its prefix length: par-phone · 10.144.144.5.
    private func ownLine(name: String, address: String?) -> String {
        guard let address else {
            return name
        }
        return "\(name) · \(address.split(separator: "/").first.map(String.init) ?? address)"
    }

    @ViewBuilder
    private var empty: some View {
        HStack(alignment: .center, spacing: 16) {
            mark(joined: false)
            VStack(alignment: .leading, spacing: 4) {
                Text("未加入网络")
                    .font(.title.weight(.bold))
                Text("加入网络后显示成员与子网。")
                    .font(.callout)
                    .foregroundStyle(Brand.lineMuted)
            }
            Spacer(minLength: 8)
        }
        Spacer(minLength: 0)
        HStack {
            Button(action: addNetwork) {
                Text("添加网络")
                    .font(.body.weight(.semibold))
                    .padding(.horizontal, 10)
            }
            .buttonStyle(MacHeroButtonStyle(filled: true))
            .accessibilityIdentifier("mesh-add")
            Spacer(minLength: 0)
        }
    }
}

/// A pill at the foot of the hero: filled with the accent for the members online, translucent for the rest.
private struct MacMeshHeroTag: View {
    let kind: String
    let text: String
    let emphasized: Bool
    @Environment(\.brand) private var brand

    var body: some View {
        Text(text)
            .font(.callout.weight(.medium))
            .lineLimit(1)
            .foregroundStyle(emphasized ? Brand.onTile : Brand.line)
            .padding(.horizontal, 12)
            .frame(height: 30)
            .background(emphasized ? brand.primary : Brand.lineFill2, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .accessibilityIdentifier("badge-\(kind)")
    }
}

// MARK: - Regions

/// One region: its name, local, reachable (through which border member) or unreachable, and on the right the
/// members here or the latency there. Unreachable is red text, not a red card.
private struct MacMeshRegionCard: View {
    var model: MeshModel
    let group: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
        let summary = group.object("summary")
        let state = summary?.string("state")
        HStack(alignment: .center, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(model.regionName(group.string("key")))
                    .font(.headline)
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                Text(subtitle(summary: summary, state: state))
                    .font(.callout)
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            trailing(summary: summary, state: state)
        }
        .meshCard(brand)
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
                .font(.title3.weight(.semibold).monospacedDigit())
                .foregroundStyle(brand.text)
        } else if state == "down" {
            Text("不可达")
                .font(.title3.weight(.semibold))
                .foregroundStyle(brand.danger)
        } else if let latency = summary?.int("latencyMs") {
            HStack(alignment: .firstTextBaseline, spacing: 3) {
                Text(verbatim: "\(latency)")
                    .font(.title3.weight(.semibold).monospacedDigit())
                    .foregroundStyle(brand.text)
                Text(verbatim: "ms")
                    .font(.title3)
                    .foregroundStyle(brand.text2)
            }
        }
    }
}

// MARK: - Notices

/// A notice as a rounded card: the icon's colour is the weight (a failure is red, the rest amber), a jump on the
/// right where the answer is on another page. The icon is centred on the whole text block.
private struct MacMeshNoticeCard: View {
    /// The notice's key, for the identifiers.
    let key: String
    let text: String
    let detail: String?
    let isFailure: Bool
    let jump: MacMeshJump?
    let dismiss: (() -> Void)?
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: isFailure ? "xmark.octagon.fill" : "exclamationmark.triangle.fill")
                .font(.body)
                .foregroundStyle(isFailure ? brand.danger : brand.warning)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 8) {
                Text(text)
                    .foregroundStyle(brand.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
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
                        .font(.body)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("关闭提示")
            }
        }
        .meshCard(brand)
        .accessibilityIdentifier("mesh-notice")
    }
}

// MARK: - Latency bar

/// The latency as a bar against the slowest of the members shown.
private struct MacMeshLatencyBar: View {
    let fraction: Double
    @Environment(\.brand) private var brand

    var body: some View {
        GeometryReader { bar in
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(brand.raised)
                Capsule()
                    .fill(brand.primary)
                    .frame(width: max(6, bar.size.width * min(max(fraction, 0), 1)))
            }
        }
        .frame(height: 6)
        .frame(maxWidth: .infinity)
        .accessibilityHidden(true)
    }
}
