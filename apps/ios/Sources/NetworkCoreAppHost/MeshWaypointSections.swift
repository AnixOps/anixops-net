#if os(macOS)
import NetworkCoreBridge
import SwiftUI

/// 作为双向途经点 on the Mac's 本机 page (docs/mesh-ui.md, 本机; kernel 0.6): the switch alone in its group, then the group
/// 授权 with 添加授权 at the right of its title. A grant is a verified member (named by the key the handshake proved) and
/// the one address or subnet it may reach through this device, the range in the address font; 移除授权 takes it back and
/// can be undone for eight seconds; more than five fold. iOS is an access node and has none of this. Every answer is
/// `MeshBidirectional.view`'s (`waypoint`), the page only draws it.
struct MeshWaypointSections: View {
    var tunnel: TunnelController
    var model: MeshModel
    @Environment(\.brand) private var brand
    @State private var showsAll = false
    @State private var adding = false

    /// How long the line that offers 撤销 stays.
    private static let undoSeconds = 8

    var body: some View {
        let waypoint = model.waypoint
        // Not offered (an access node, a network that does not run), or the engine lacks the command and nothing makes
        // the setting read-only: the page has no such group.
        Group {
            if let waypoint, waypoint.bool("offered"), model.bidirectional.bool("canSetWaypoint") || waypoint.string("note") != nil {
                switchSection(waypoint)
                grantsSection(waypoint)
            }
        }
        .sheet(isPresented: $adding) {
            MeshGrantSheet(members: waypoint?.objects("members") ?? []) { grant in
                if await model.addGrant(grant, tunnel: tunnel) {
                    return nil
                }
                return MeshText.failure(model.refusal?.code)
            }
            .meshSheetPalette()
        }
    }

    // MARK: Switch

    private func switchSection(_ waypoint: MeshObject) -> some View {
        let enabled = waypoint.bool("enabled")
        let blocker = waypoint.string("blocker")
        let canEdit = waypoint.bool("canEdit")
        // Turning it on is possible only when nothing blocks it; a setting that is on can always be turned off.
        let canSwitch = canEdit && (enabled || blocker == nil)
        let sentence = MeshText.waypointSentence(note: waypoint.string("note"), blocker: blocker, enabled: enabled)
        let isOn = Binding(
            get: { enabled },
            set: { (value: Bool) in
                Task {
                    await model.setWaypoint(enabled: value, tunnel: tunnel)
                }
            }
        )
        return Section {
            HStack(alignment: .center, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("作为双向途经点")
                        .fontWeight(.regular)
                    Text(sentence)
                        .font(.meshSecondary(.subheadline))
                        .foregroundStyle(brand.text2)
                        .accessibilityIdentifier("row-waypoint-note")
                }
                Spacer(minLength: 8)
                if canSwitch {
                    Toggle("", isOn: isOn)
                        .toggleStyle(.switch)
                        .accessibilityLabel("作为双向途经点")
                        .accessibilityIdentifier("mesh-waypoint")
                        .disabled(model.busy)
                } else {
                    // A switch that cannot be used reads as a fault: the state is written instead.
                    Text(enabled ? "已开启" : "未开启")
                        .foregroundStyle(brand.text2)
                        .accessibilityIdentifier("row-waypoint-state")
                }
            }
            .listRowBackground(brand.surface)
        }
    }

    // MARK: Grants

    @ViewBuilder
    private func grantsSection(_ waypoint: MeshObject) -> some View {
        let grants = waypoint.objects("grants")
        let canEdit = waypoint.bool("canEdit")
        if !grants.isEmpty || canEdit {
            let shown = showsAll ? grants.count : min(grants.count, MeshWaypoint.folded)
            Section {
                if let taken = model.removedGrant {
                    undoRow(taken)
                }
                if grants.isEmpty {
                    Text("暂无授权")
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                        .accessibilityIdentifier("row-waypoint-none")
                }
                ForEach(0..<shown, id: \.self) { place in
                    grantRow(grants[place], place: place, canEdit: canEdit)
                }
                if grants.count > MeshWaypoint.folded {
                    Button {
                        showsAll.toggle()
                    } label: {
                        if showsAll {
                            Text("收起")
                        } else {
                            Text("显示全部（\(grants.count)）")
                        }
                    }
                    .buttonStyle(.borderless)
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("mesh-waypoint-show-all")
                }
                if canEdit {
                    Text("关闭或收回授权后，相关连接将中断。")
                        .font(.meshSecondary(.subheadline))
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                        .accessibilityIdentifier("row-waypoint-revoke-note")
                }
            } header: {
                // The section's action sits at the trailing end of its header (docs/ui-ux.md, 作用范围对应的位置).
                HStack(alignment: .center) {
                    Text("授权")
                    Spacer(minLength: 8)
                    if canEdit {
                        Button {
                            adding = true
                        } label: {
                            Label("添加授权", systemImage: "plus")
                        }
                        .buttonStyle(.borderless)
                        .foregroundStyle(Color.accentColor)
                        .disabled(model.busy)
                        .accessibilityIdentifier("mesh-grant-add")
                    }
                }
            }
        }
    }

    /// One grant: the member and the range (monospaced) on one line, 移除授权 at the end.
    private func grantRow(_ grant: MeshObject, place: Int, canEdit: Bool) -> some View {
        let name = grant.string("name") ?? String(localized: "已授权的公钥（成员当前不在线）")
        let target = grant.string("target") ?? ""
        return HStack(alignment: .center, spacing: 8) {
            Text(name)
                .foregroundStyle(brand.text)
                .lineLimit(1)
                .truncationMode(.tail)
            Text(target)
                .monospaced()
                .foregroundStyle(brand.text2)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            if canEdit {
                Button("移除授权") {
                    Task {
                        await model.removeGrant(at: place, name: name, tunnel: tunnel)
                    }
                }
                .modifier(MeshActionButtons())
                .disabled(model.busy)
                .accessibilityIdentifier("mesh-grant-remove-\(place)")
            }
        }
        .listRowBackground(brand.surface)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(verbatim: "\(name) \(target)"))
        .accessibilityIdentifier("row-grant-\(place)")
    }

    /// 已移除 成员 的授权：目标。 and 撤销, for eight seconds (T0: taking a grant back is done, not asked about).
    private func undoRow(_ taken: (place: Int, grant: MeshWaypointGrant, name: String)) -> some View {
        LabeledContent {
            Button("撤销") {
                Task {
                    await model.undoGrantRemoval(tunnel: tunnel)
                }
            }
            .modifier(MeshActionButtons())
            .disabled(model.busy)
        } label: {
            Text("已移除 \(taken.name) 的授权：\(taken.grant.target)。")
                .foregroundStyle(brand.text2)
        }
        .listRowBackground(brand.surface)
        .accessibilityIdentifier("row-grant-undo")
        .task(id: "\(taken.place)|\(taken.grant.memberKey)|\(taken.grant.target)") {
            try? await Task.sleep(for: .seconds(Self.undoSeconds))
            if !Task.isCancelled {
                model.dismissGrantUndo()
            }
        }
    }
}

/// 添加授权: the member (only one whose key was verified) and the one address or subnet it may reach through this
/// device. Whether the grant is valid is `MeshWaypoint.checked`'s, and the engine's after it; the sheet shows why not.
struct MeshGrantSheet: View {
    /// `{ name, key }` of the members with a verified key.
    let members: [MeshObject]
    /// Sends the setting with the grant added; the reason it was refused, or nil.
    let save: (MeshWaypointGrant) async -> String?
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss
    @State private var key: String
    @State private var target = ""
    @State private var error: String?
    @State private var saving = false

    init(members: [MeshObject], save: @escaping (MeshWaypointGrant) async -> String?) {
        self.members = members
        self.save = save
        _key = State(initialValue: members.first?.string("key") ?? "")
    }

    var body: some View {
        MeshSheetFrame(
            title: "添加授权",
            confirm: "添加授权",
            confirmIdentifier: "mesh-grant-save",
            confirmDisabled: saving || members.isEmpty || target.trimmingCharacters(in: .whitespaces).isEmpty,
            dirty: !target.isEmpty,
            busy: saving,
            height: 360,
            onConfirm: submit
        ) {
            Section {
                Picker("成员", selection: $key) {
                    ForEach(members, id: \.id) { member in
                        Text(verbatim: member.string("name") ?? "").tag(member.string("key") ?? "")
                    }
                }
                .pickerStyle(.menu)
                .disabled(members.isEmpty)
                .accessibilityIdentifier("row-grant-member")
                TextField("目标范围", text: $target, prompt: Text("成员地址或子网，如 192.0.2.0/24"))
                    .monospaced()
                    .accessibilityIdentifier("row-grant-target")
                if members.isEmpty {
                    Text("暂无已验证身份的成员可选。成员须与本机直连或经中继完成握手后才会列出。")
                        .foregroundStyle(brand.text2)
                        .accessibilityIdentifier("row-grant-no-verified")
                }
            }
            .listRowBackground(brand.surface)
            if let error {
                Section {
                    Label {
                        Text(error)
                    } icon: {
                        Image(systemName: "exclamationmark.circle.fill")
                            .foregroundStyle(brand.danger)
                    }
                    .accessibilityIdentifier("row-grant-error")
                }
                .listRowBackground(brand.surface)
            }
        }
    }

    private func submit() {
        guard let grant = MeshWaypointSetting.grant(key: key, target: target) else {
            return
        }
        error = nil
        saving = true
        Task {
            let refused = await save(grant)
            saving = false
            if let refused {
                error = refused
            } else {
                dismiss()
            }
        }
    }
}
#endif
