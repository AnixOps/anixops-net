import NetworkCoreBridge
import SwiftUI

// 路径 of 组网 on the Mac (docs/mesh-ui.md, 桌面 Mac 的侧栏子页): a grouped form. 默认选路 is one row with a pop-up,
// 跨区链路 one row per pair of regions (a status dot, the pair, the state in plain text) with the automatic detour
// as a row of the group, 自定义路径 one row per path (name, from → to, state) with 编辑 and 移除 in the row's menu
// and 添加路径 under the list. The answers are the mesh page's own (`MeshView.paths`, `notices`); the rows only draw
// them. Colour shows status (the dot, the notice's icon); every font is the system's text style, so the rows have
// one height and the icons follow the text.

struct MacMeshPaths: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// Opens the editor: on a new path (nil) or on the path of that id.
    let edit: (String?) -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        let answer = MeshObject(MeshView.paths(status: model.status))
        GroupedForm(maxWidth: .infinity) {
            refusal
            policy(answer)
            links(answer)
            custom(answer)
        }
        .scrollContentBackground(.hidden)
    }

    // MARK: Refusal

    @ViewBuilder
    private var refusal: some View {
        if let refusal = model.refusal {
            Section {
                MeshNoticeRow(text: MeshText.failure(refusal.code), detail: refusal.detail) {
                    model.clearRefusal()
                }
            }
        }
    }

    // MARK: Default policy

    private func policy(_ answer: MeshObject) -> some View {
        Section("默认选路") {
            Picker("路径策略", selection: Binding(
                get: { answer.string("policy") == "hops" ? "hops" : "latency" },
                set: { policy in
                    guard policy != answer.string("policy") else {
                        return
                    }
                    Task {
                        await model.setPolicy(policy, tunnel: tunnel)
                    }
                }
            )) {
                Text("延迟最低").tag("latency")
                Text("跳数最低").tag("hops")
            }
            .pickerStyle(.menu)
            .disabled(model.busy)
            .listRowBackground(brand.surface)
            .accessibilityIdentifier("row-policy")
        }
    }

    // MARK: Links between regions

    @ViewBuilder
    private func links(_ answer: MeshObject) -> some View {
        if answer.raw["links"] is [Any] {
            let links = answer.objects("links")
            let detours = model.notices.filter {
                let id = $0.string("id") ?? ""
                return id.hasPrefix("mesh.notice.detour_") || id == "mesh.notice.link_down"
            }
            Section("跨区链路") {
                if links.isEmpty {
                    Text("暂无跨区链路")
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                        .accessibilityIdentifier("row-links-empty")
                }
                ForEach(Array(links.enumerated()), id: \.offset) { _, link in
                    linkRow(link)
                        .listRowBackground(brand.surface)
                }
                ForEach(detours, id: \.id) { notice in
                    detourRow(notice)
                        .listRowBackground(brand.surface)
                }
            }
        }
    }

    /// A pair of regions: the dot and the pair on the left, the state in plain text on the right (直连, 已自动切换，
    /// 经某地区, 中断), then the border members, the loss and the latency.
    private func linkRow(_ link: MeshObject) -> some View {
        let pair = "\(MeshText.region(link.string("fromName"))) – \(MeshText.region(link.string("toName")))"
        let state = link.string("state")
        return LabeledContent {
            Text(verbatim: linkValue(link, state: state))
                .monospacedDigit()
                .foregroundStyle(brand.text2)
                .lineLimit(1)
                .truncationMode(.middle)
        } label: {
            HStack(alignment: .center, spacing: 8) {
                MeshStateDot(state: state == "down" ? "unreachable" : (state == "detour" ? "partial" : "online"))
                Text(verbatim: pair)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("row-link-\(link.string("from") ?? "")-\(link.string("to") ?? "")")
    }

    private func linkValue(_ link: MeshObject, state: String?) -> String {
        var parts: [String] = []
        switch state {
        case "detour":
            parts.append(String(localized: "已自动切换，经\(MeshText.region(link.string("viaName")))"))
        case "down":
            parts.append(String(localized: "中断"))
        default:
            parts.append(String(localized: "mesh.connection.direct"))
        }
        let borders = link.strings("borders")
        if !borders.isEmpty {
            parts.append(borders.formatted(.list(type: .and)))
        }
        if let loss = link.double("loss") {
            let percent = Int((loss * 100).rounded())
            parts.append(String(localized: "丢包 \(percent)%"))
        }
        if state != "down" {
            parts.append(MeshText.latency(link.int("latencyMs")))
        }
        return parts.joined(separator: " · ")
    }

    /// The automatic detour, as a row of the group: the icon in the text's font, centred on it.
    private func detourRow(_ notice: MeshObject) -> some View {
        Label {
            Text(MeshText.notice(notice))
                .foregroundStyle(brand.text)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
        } icon: {
            Image(systemName: "arrow.triangle.branch")
                .foregroundStyle(brand.warning)
        }
        .accessibilityIdentifier("row-detour-\(notice.id)")
    }

    // MARK: Custom paths

    @ViewBuilder
    private func custom(_ answer: MeshObject) -> some View {
        if answer.raw["custom"] is [Any] {
            let paths = answer.objects("custom")
            Section("自定义路径") {
                if paths.isEmpty {
                    Text("暂无自定义路径")
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                        .accessibilityIdentifier("row-paths-empty")
                }
                ForEach(Array(paths.enumerated()), id: \.offset) { _, path in
                    pathRow(path)
                        .listRowBackground(brand.surface)
                }
                if model.removedPaths != nil {
                    LabeledContent {
                        Button("撤销") {
                            Task {
                                await model.undoPathRemoval(tunnel: tunnel)
                            }
                        }
                        .modifier(MeshActionButtons())
                        .disabled(model.busy)
                    } label: {
                        Text("已移除路径。")
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-path-undo")
                }
                Button {
                    edit(nil)
                } label: {
                    Label("添加路径", systemImage: "plus")
                }
                .buttonStyle(.borderless)
                .disabled(model.busy)
                .listRowBackground(brand.surface)
                .accessibilityIdentifier("mesh-path-add")
            }
        }
    }

    /// A custom path: the dot and the target on the left, `本机 → 途经点 → 目标` and the state on the right, and the
    /// row's menu (编辑, 移除). The path's reason, when it fell back, follows the state.
    private func pathRow(_ path: MeshObject) -> some View {
        let id = path.string("id") ?? ""
        let state = path.string("state")
        let route = ([String(localized: "本机")] + path.strings("via") + [path.string("targetLabel") ?? ""])
            .joined(separator: " → ")
        let status = ([MeshCustomPathRow.stateText(path)] + MeshCustomPathRow.reasonParts(path)).joined(separator: " · ")
        return LabeledContent {
            HStack(alignment: .center, spacing: 12) {
                Text(verbatim: route)
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(verbatim: status)
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                Menu {
                    Button("编辑") {
                        edit(id)
                    }
                    Button("移除", role: .destructive) {
                        Task {
                            await model.removePath(id, tunnel: tunnel)
                        }
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .disabled(model.busy)
                .accessibilityLabel("更多")
                .accessibilityIdentifier("mesh-path-menu-\(id)")
            }
        } label: {
            HStack(alignment: .center, spacing: 8) {
                MeshStateDot(state: dot(state))
                Text(verbatim: path.string("targetLabel") ?? "")
            }
        }
        .accessibilityIdentifier("row-path-\(id)")
    }

    private func dot(_ state: String?) -> String {
        switch state {
        case "fallback", "first_hop_only":
            return "partial"
        case "pending":
            return "joining"
        default:
            return "online"
        }
    }
}
