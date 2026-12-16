import NetworkCoreBridge
import SwiftUI

// 路径 of 组网 on the Mac (docs/mesh-ui.md, 桌面 Mac 的侧栏子页): a grouped form. 默认选路 is one row with a segmented
// choice, 跨区链路 a table of the pairs of regions (link, state with its dot, border members, latency, loss; ten
// rows, then 显示全部) with the automatic detour as a row of the group, 自定义路径 a table of the paths the user
// added (five rows, then 显示全部) with 添加自定义路径 in the section's header. A selected path is edited in the window's
// inspector; 编辑 and 移除 are in the row's context menu, and Delete removes the selected path. The answers are the
// mesh page's own (`MeshView.paths`, `notices`); the rows only draw them. Colour shows status (the dot, the
// notice's icon); every font is the system's text style, so the rows have one height and the icons follow the text.

struct MacMeshPaths: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// Opens the sheet of a new path.
    let addPath: () -> Void
    @Environment(\.brand) private var brand
    @State private var selection: String?
    @State private var showsAllLinks = false
    @State private var showsAllPaths = false
    /// The target of the path removed last, for the line that offers 撤销.
    @State private var removedName: String?
    @State private var launched: Bool

    init(tunnel: TunnelController, model: MeshModel, addPath: @escaping () -> Void) {
        self.tunnel = tunnel
        self.model = model
        self.addPath = addPath
        // The CI screenshots open the editor of a path (`-AnixOpsMeshSelect`). The selection is part of the page's
        // first state, so the inspector is in the window's first layout: set from `onAppear` it opens after the window
        // exists, and the split view's toolbar (the sidebar's title-bar band) was then laid out in an order that
        // depended on timing; two launches of the same build drew that band in two different levels.
        let first = Self.launchSelection(model.status)
        _selection = State(initialValue: first)
        _launched = State(initialValue: first != nil)
    }

    /// The id of the custom path the screenshot launch names, nil without one or while the snapshot has none.
    private static func launchSelection(_ status: [String: Any]?) -> String? {
        guard let name = MacMeshLaunch.select else {
            return nil
        }
        return MeshObject(MeshView.paths(status: status)).objects("custom").first { $0.string("targetLabel") == name }?.string("id")
    }

    /// The selected path as the editor holds it; nil once it is gone from the snapshot.
    private var selected: MeshPaths.Draft? {
        // Device-managed or not saved here: nothing is edited, so an inspector that was open closes.
        guard canEditPaths, let selection, MeshObject(MeshView.paths(status: model.status)).string("note") == nil else {
            return nil
        }
        return MeshPaths.current(status: model.status).first { $0.id == selection }?.draft
    }

    /// Whether the engine runs `mesh_set_paths` (`capabilities.mesh_commands`); without it the paths are read-only.
    private var canEditPaths: Bool { model.region.bool("canEditPaths") }

    var body: some View {
        let answer = MeshObject(MeshView.paths(status: model.status))
        GroupedForm(maxWidth: .infinity) {
            refusal
            policy(answer)
            links(answer)
            custom(answer)
        }
        .scrollContentBackground(.hidden)
        .meshPageMargins()
        .inspector(isPresented: Binding(get: { selected != nil }, set: { if !$0 { selection = nil } })) {
            MacMeshInspector {
                if let selection, let draft = selected {
                    MeshPathSheet(
                        status: model.status,
                        bidirectional: model.bidirectional,
                        state: MeshBidirectionalLines.find(selection, in: model.bidirectional.objects("rows")),
                        editing: draft,
                        inline: true
                    ) { edited in
                        await model.editPath(selection, with: edited, tunnel: tunnel)
                    }
                    // The editor starts over when another path, or the saved one, is shown.
                    .labeledContentStyle(MacInspectorKeyValueStyle())
                    .id("\(selection)|\(draft.isMember)|\(draft.target)|\(draft.via.joined(separator: ","))|\(draft.bidirectional)")
                }
            }
        }
        .onAppear {
            guard !launched, answer.string("note") == nil, let name = MacMeshLaunch.select else {
                return
            }
            launched = true
            selection = answer.objects("custom").first { $0.string("targetLabel") == name }?.string("id")
        }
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

    @ViewBuilder
    private func policy(_ answer: MeshObject) -> some View {
        if let note = MeshText.pathsNote(answer.string("note")) {
            // Device-managed or not saved here: the value as plain text and the one note; nothing here changes.
            Section {
                LabeledContent("选路策略") {
                    Text(MeshText.policy(answer.string("policy")))
                }
                .listRowBackground(brand.surface)
                .accessibilityIdentifier("row-policy")
                Text(note)
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-managed-note")
            } header: {
                Text("默认选路")
            }
        } else {
            editablePolicy(answer)
        }
    }

    private func editablePolicy(_ answer: MeshObject) -> some View {
        Section("默认选路") {
            if !model.region.bool("canSetPolicy") {
                LabeledContent("选路策略", value: answer.string("policy") == "hops" ? String(localized: "跳数最低") : String(localized: "延迟最低"))
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-policy")
            } else {
            Picker("选路策略", selection: Binding(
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
            .pickerStyle(.segmented)
            .disabled(model.busy)
            .listRowBackground(brand.surface)
            .accessibilityIdentifier("row-policy")
            }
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
                if !links.isEmpty {
                    MacMeshLinks(links: links, showsAll: showsAllLinks)
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(brand.surface)
                }
                if links.count > MacMeshLinks.limit {
                    showAll($showsAllLinks, count: links.count, identifier: "mesh-links-show-all")
                }
                ForEach(detours, id: \.id) { notice in
                    detourRow(notice)
                        .listRowBackground(brand.surface)
                }
            }
        }
    }

    /// The automatic detour, as a row of the group: the icon in the text's font, centred on it.
    private func detourRow(_ notice: MeshObject) -> some View {
        Label {
            Text(MeshText.notice(notice))
                .foregroundStyle(brand.text)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(brand.warning)
        }
        .accessibilityIdentifier("row-detour-\(notice.id)")
    }

    // MARK: Custom paths

    @ViewBuilder
    private func custom(_ answer: MeshObject) -> some View {
        if answer.raw["custom"] is [Any] {
            let paths = answer.objects("custom")
            let managed = answer.string("note") != nil
            Section {
                if paths.isEmpty {
                    Text("暂无自定义路径")
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                        .accessibilityIdentifier("row-paths-empty")
                }
                if !paths.isEmpty {
                    MacMeshCustomPaths(
                        paths: paths,
                        bidirectional: model.bidirectional.objects("rows"),
                        showsAll: showsAllPaths,
                        busy: model.busy,
                        editable: canEditPaths && !managed,
                        readOnly: managed,
                        selection: $selection
                    ) { id in
                        remove(id, in: paths)
                    }
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(brand.surface)
                }
                if paths.count > MacMeshCustomPaths.limit {
                    showAll($showsAllPaths, count: paths.count, identifier: "mesh-paths-show-all")
                }
                if canEditPaths, !managed, model.removedPaths != nil {
                    LabeledContent {
                        Button("撤销") {
                            removedName = nil
                            Task {
                                await model.undoPathRemoval(tunnel: tunnel)
                            }
                        }
                        .modifier(MeshActionButtons())
                        .disabled(model.busy)
                    } label: {
                        removedLabel
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("row-path-undo")
                }
            } header: {
                // The section's action sits at the trailing end of its header (docs/ui-ux.md, 作用范围对应的位置).
                HStack(alignment: .center) {
                    Text("自定义路径")
                    Spacer(minLength: 8)
                    if canEditPaths && !managed {
                        Button {
                            addPath()
                        } label: {
                            Label("添加自定义路径", systemImage: "plus")
                        }
                        .buttonStyle(.borderless)
                        // A section header draws its content in secondary grey; the action keeps the system accent.
                        .foregroundStyle(Color.accentColor)
                        .disabled(model.busy)
                        .accessibilityIdentifier("mesh-path-add")
                    }
                }
            }
        }
    }

    /// 已移除路径“目标”。 names the path, as the removal's confirmation (D8).
    private var removedLabel: Text {
        if let removedName {
            return Text("已移除路径“\(removedName)”。")
        }
        return Text("已移除路径。")
    }

    /// The row under a folded table: 显示全部（N） and, once open, 收起.
    private func showAll(_ shown: Binding<Bool>, count: Int, identifier: String) -> some View {
        Button {
            shown.wrappedValue.toggle()
        } label: {
            if shown.wrappedValue {
                Text("收起")
            } else {
                Text("显示全部（\(count)）")
            }
        }
        .buttonStyle(.borderless)
        .listRowBackground(brand.surface)
        .accessibilityIdentifier(identifier)
    }

    /// Removes a path, which 撤销 takes back (D4); the row names it.
    private func remove(_ id: String, in paths: [MeshObject]) {
        removedName = paths.first { $0.string("id") == id }?.string("targetLabel")
        if selection == id {
            selection = nil
        }
        Task {
            await model.removePath(id, tunnel: tunnel)
        }
    }
}
