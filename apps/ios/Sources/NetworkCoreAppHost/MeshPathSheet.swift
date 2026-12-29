import NetworkCoreBridge
import SwiftUI

/// 添加自定义路径 on phones (docs/mesh-ui.md, 路径): target kind, target, waypoints in order, and the path it gives.
/// A path to a subnet names who advertises it. Kernel 0.5.
struct MeshPathSheet: View {
    let status: [String: Any]?
    /// `MeshModel.bidirectional`: whether the engine takes the 「双向」 option, and the notes that go with it.
    let bidirectional: MeshObject
    /// The edited path's bidirectional state, for the results per destination (the Mac's inspector).
    let state: MeshBidirectionalLines?
    let save: (MeshPaths.Draft) async -> Bool
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss
    /// The path being edited (the Mac's 编辑); nil for a new one.
    let editing: MeshPaths.Draft?
    /// The Mac's inspector edits the path in place: the same fields, without the sheet's frame and without closing.
    let inline: Bool
    @State private var isMember: Bool
    @State private var target: String
    @State private var via: [String]
    @State private var isBidirectional: Bool
    @State private var error: String?
    @State private var saving = false

    init(
        status: [String: Any]?,
        bidirectional: MeshObject = MeshObject(nil),
        state: MeshBidirectionalLines? = nil,
        editing: MeshPaths.Draft? = nil,
        inline: Bool = false,
        save: @escaping (MeshPaths.Draft) async -> Bool
    ) {
        self.status = status
        self.bidirectional = bidirectional
        self.state = state
        self.editing = editing
        self.inline = inline
        self.save = save
        _isMember = State(initialValue: editing?.isMember ?? true)
        _target = State(initialValue: editing?.target ?? "")
        _via = State(initialValue: editing?.via ?? [])
        _isBidirectional = State(initialValue: editing?.bidirectional ?? false)
    }

    /// Members other than this device, by id: name.
    private var members: [(id: String, name: String)] {
        (status?["members"] as? [[String: Any]] ?? []).compactMap { row in
            guard let id = row["id"] as? String else {
                return nil
            }
            return (id, row["name"] as? String ?? id)
        }
    }

    /// Subnets with a route, with who advertises them.
    private var subnets: [(cidr: String, advertiser: String?)] {
        let rows = MeshObject(MeshView.subnets(status: status, query: "")).objects("rows")
        return rows.filter { $0.string("state") != "refused" }.compactMap { row in
            row.string("cidr").map { ($0, row.string("advertiser")) }
        }
    }

    private func name(_ id: String) -> String {
        members.first { $0.id == id }?.name ?? id
    }

    /// Whether the fields differ from the ones the editor opened with.
    private var dirty: Bool {
        let initial = editing ?? MeshPaths.Draft(isMember: true, target: "", via: [])
        return isMember != initial.isMember || target != initial.target || via != initial.via
            || isBidirectional != initial.bidirectional
    }

    private var preview: String {
        let end = isMember ? name(target) : target
        return ([String(localized: "本机")] + via.map(name) + (end.isEmpty ? [] : [end])).joined(separator: " → ")
    }

    @ViewBuilder
    var body: some View {
        #if os(macOS)
        macBody
        #else
        phoneBody
        #endif
    }

    private var phoneBody: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("目标类型", selection: $isMember) {
                        Text("成员").tag(true)
                        Text("子网").tag(false)
                    }
                    .pickerStyle(.segmented)
                    .onChange(of: isMember) {
                        target = ""
                    }
                    Picker("目标", selection: $target) {
                        Text("选择目标").tag("")
                        if isMember {
                            ForEach(members, id: \.id) { member in
                                Text(verbatim: member.name).tag(member.id)
                            }
                        } else {
                            ForEach(subnets, id: \.cidr) { subnet in
                                Text(verbatim: subnet.cidr).tag(subnet.cidr)
                            }
                        }
                    }
                    .onChange(of: target) {
                        via.removeAll { $0 == target }
                    }
                } footer: {
                    if !isMember, let advertiser = subnets.first(where: { $0.cidr == target })?.advertiser {
                        Text("由 \(advertiser) 通告")
                            .brandChromeText()
                    }
                }
                .listRowBackground(brand.surface)
                Section {
                    ForEach(Array(via.enumerated()), id: \.offset) { _, id in
                        Text(verbatim: name(id))
                    }
                    .onMove { from, to in
                        via.move(fromOffsets: from, toOffset: to)
                    }
                    .onDelete { offsets in
                        via.remove(atOffsets: offsets)
                    }
                    Menu {
                        ForEach(members.filter { $0.id != target }, id: \.id) { member in
                            Button {
                                via.append(member.id)
                            } label: {
                                Text(verbatim: member.name)
                            }
                        }
                    } label: {
                        MeshAddRowLabel("添加途经点")
                    }
                    .disabled(via.count >= MeshPaths.maxWaypoints)
                } header: {
                    Text("途经点")
                        .foregroundStyle(brand.text2)
                } footer: {
                    Text(verbatim: preview)
                        .foregroundStyle(brand.text2)
                }
                .listRowBackground(brand.surface)
                bidirectionalSection
                if let error {
                    Section {
                        Label(error, systemImage: "exclamationmark.circle.fill")
                            .foregroundStyle(brand.danger)
                    }
                    .listRowBackground(brand.surface)
                }
            }
            .groupedFormStyle()
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Button {
                    submit()
                } label: {
                    Text("保存")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(BrandButtonStyle())
                .disabled(saving)
                .accessibilityIdentifier("mesh-path-save")
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(brand.bg)
            }
            .navigationTitle("添加自定义路径")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
            }
        }
    }

    #if os(macOS)
    /// The Mac's editor (docs/mesh-ui.md, 路径): the target kind and the target, the waypoints as rows that move
    /// and go with buttons, the path they give as a row, an error as a row; 取消 and the default action 保存 at
    /// the trailing edge.
    @ViewBuilder
    private var macBody: some View {
        if inline {
            inlineBody
        } else {
            MeshSheetFrame(
                title: editing == nil ? "添加自定义路径" : "编辑路径",
                confirm: "保存",
                confirmIdentifier: "mesh-path-save",
                confirmDisabled: saving || target.isEmpty,
                dirty: dirty,
                busy: saving,
                height: 540,
                onConfirm: submit
            ) {
                fields
            }
        }
    }

    /// The editor of the inspector: the fields, and 保存 at the trailing edge once something changed.
    private var inlineBody: some View {
        VStack(spacing: 0) {
            Form {
                fields
            }
            .groupedFormStyle()
            .scrollContentBackground(.hidden)
            Divider()
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if saving {
                    ProgressView()
                        .controlSize(.small)
                        .accessibilityLabel("正在提交")
                }
                Button("保存", action: submit)
                    .buttonStyle(.borderedProminent)
                    .disabled(saving || !dirty || target.isEmpty)
                    .accessibilityIdentifier("mesh-path-save")
            }
            .padding(12)
        }
    }

    /// The fields of the editor, in the sheet and in the inspector.
    @ViewBuilder
    private var fields: some View {
        Section {
            Picker("目标类型", selection: $isMember) {
                Text("成员").tag(true)
                Text("子网").tag(false)
            }
            .pickerStyle(.segmented)
            .onChange(of: isMember) {
                target = ""
            }
            .accessibilityIdentifier("row-path-kind")
            Picker("目标", selection: $target) {
                Text("选择目标").tag("")
                if isMember {
                    ForEach(members, id: \.id) { member in
                        Text(verbatim: member.name).tag(member.id)
                    }
                } else {
                    ForEach(subnets, id: \.cidr) { subnet in
                        Text(verbatim: subnet.cidr).tag(subnet.cidr)
                    }
                }
            }
            .pickerStyle(.menu)
            .onChange(of: target) {
                via.removeAll { $0 == target }
            }
            .accessibilityIdentifier("row-path-target")
            if !isMember, let advertiser = subnets.first(where: { $0.cidr == target })?.advertiser {
                LabeledContent("通告者") {
                    Text(verbatim: advertiser)
                        .foregroundStyle(brand.text2)
                }
            }
        }
        .listRowBackground(brand.surface)
        Section {
            ForEach(Array(via.enumerated()), id: \.offset) { index, id in
                waypointRow(index: index, id: id)
            }
            Menu {
                ForEach(members.filter { $0.id != target }, id: \.id) { member in
                    Button {
                        via.append(member.id)
                    } label: {
                        Text(verbatim: member.name)
                    }
                }
            } label: {
                Label("添加途经点", systemImage: "plus")
            }
            // A text menu at the rows' left edge, not a bordered button with its own arrow (G5, G7).
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .disabled(via.count >= MeshPaths.maxWaypoints)
            .accessibilityIdentifier("row-path-add-waypoint")
            // The key over the value, the value at the left edge: the path is longer than a row's value column.
            VStack(alignment: .leading, spacing: BrandSpacing.xs) {
                Text("路径")
                Text(verbatim: preview)
                    .foregroundStyle(brand.text2)
                    .lineLimit(3)
                    .truncationMode(.middle)
                    .help(preview)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("row-path-preview")
        } header: {
            Text("途经点")
                .brandChromeText()
        }
        .listRowBackground(brand.surface)
        bidirectionalSection
        destinationResults
        if let error {
            Section {
                Label {
                    Text(error)
                } icon: {
                    Image(systemName: "exclamationmark.circle.fill")
                        .foregroundStyle(brand.danger)
                }
                .accessibilityIdentifier("row-path-error")
            }
            .listRowBackground(brand.surface)
        }
    }

/// A waypoint: its name, and borderless buttons that move it up or down or take it out.
private func waypointRow(index: Int, id: String) -> some View {
    LabeledContent {
        HStack(alignment: .center, spacing: 8) {
            Button {
                via.swapAt(index, index - 1)
            } label: {
                Image(systemName: "chevron.up")
            }
            .disabled(index == 0)
            .help("上移")
            .accessibilityLabel("上移")
            Button {
                via.swapAt(index, index + 1)
            } label: {
                Image(systemName: "chevron.down")
            }
            .disabled(index == via.count - 1)
            .help("下移")
            .accessibilityLabel("下移")
            Button {
                via.remove(at: index)
            } label: {
                Image(systemName: "minus.circle")
            }
            .help("移除")
            .accessibilityLabel("移除")
        }
        .buttonStyle(.borderless)
    } label: {
        Text(verbatim: name(id))
    }
    .accessibilityIdentifier("row-path-waypoint-\(index)")
    }
    #endif

    /// 双向: the switch (native, off by default) and, under it, what the peer sees and what happens to large packets
    /// (`MeshBidirectional.view`). A path that is already bidirectional on an engine without the feature keeps the
    /// option and says why it cannot be changed. Without the feature and without such a path nothing is shown.
    @ViewBuilder
    private var bidirectionalSection: some View {
        let canEdit = bidirectional.bool("canEdit")
        if canEdit || isBidirectional {
            let bridge = !isMember && MeshBidirectional.isBehindBridge(status: status, target: target)
            Section {
                if canEdit {
                    Toggle("双向", isOn: $isBidirectional)
                        #if os(macOS)
                        .toggleStyle(.switch)
                        #endif
                        .accessibilityIdentifier("row-path-bidirectional")
                } else {
                    Text(MeshText.bidirectional("mesh.path.bidirectional_locked"))
                        .foregroundStyle(brand.text2)
                        .accessibilityIdentifier("row-path-bidirectional-locked")
                }
            } footer: {
                // The explanation is shown whether or not the engine can change the option: source, bridge, reply, MTU.
                VStack(alignment: .leading, spacing: BrandSpacing.xs) {
                    Text(MeshText.bidirectional("mesh.path.bidirectional_source"))
                    if bridge {
                        Text(MeshText.bidirectional("mesh.path.bidirectional_bridge"))
                    }
                    Text(MeshText.bidirectional("mesh.path.bidirectional_reply"))
                    Text(MeshText.bidirectional("mesh.path.bidirectional_mtu"))
                }
                .foregroundStyle(brand.text2)
                .accessibilityIdentifier("row-path-bidirectional-notes")
            }
            .listRowBackground(brand.surface)
        }
    }

    /// The results per destination of a path confirmed per destination, with the reason and what becomes of new
    /// connections; the hint is the help text of the section.
    @ViewBuilder
    private var destinationResults: some View {
        if let state, !state.destinations.isEmpty {
            Section {
                ForEach(Array(state.destinations.enumerated()), id: \.offset) { _, line in
                    Text(line)
                        .foregroundStyle(brand.text2)
                }
            } header: {
                Text("双向")
                    .brandChromeText()
            }
            .listRowBackground(brand.surface)
            .accessibilityIdentifier("row-path-destinations")
        }
    }

    private func submit() {
        if target.isEmpty {
            error = String(localized: "选择目标。")
            return
        }
        if via.isEmpty {
            error = String(localized: "至少选择一个途经点。")
            return
        }
        error = nil
        saving = true
        Task {
            let saved = await save(MeshPaths.Draft(isMember: isMember, target: target, via: via, bidirectional: isBidirectional))
            saving = false
            if saved {
                if !inline {
                    dismiss()
                }
            } else {
                error = String(localized: "路径中的成员缺少虚拟地址。")
            }
        }
    }
}
