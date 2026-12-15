import NetworkCoreBridge
import SwiftUI

/// 添加网络 and 编辑网络 both use this form (docs/mesh-ui.md).
struct MeshNetworkSheet: View {
    /// Names of the saved networks; a new network may not reuse one.
    let taken: Set<String>
    let join: (MeshNetwork, String) async -> Bool
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss
    @State private var draft = MeshNetworkDraft()
    @State private var error: String?
    @State private var saving = false

    private let original: MeshNetworkDraft?
    private let edit: ((MeshNetworkDraft) async -> String?)?
    @State private var progressStarted: ContinuousClock.Instant?
    @State private var slowSave = false
    #if os(macOS)
    @FocusState private var peersFocused: Bool
    #else
    @State private var discarding = false
    #endif

    init(editing network: MeshNetworkDraft, save: @escaping (MeshNetworkDraft) async -> String?) {
        taken = []
        join = { _, _ in false }
        original = network
        edit = save
        _draft = State(initialValue: network)
    }

    init(taken: Set<String>, join: @escaping (MeshNetwork, String) async -> Bool) {
        self.taken = taken
        self.join = join
        original = nil
        edit = nil
    }

    var body: some View {
        Group {
            #if os(macOS)
            macBody
            #else
            phoneBody
            #endif
        }
        .onChange(of: draft) {
            if editing { error = nil }
        }
        .task(id: saving) { await updateProgress() }
    }

    private var editing: Bool { original != nil }
    private var dirty: Bool { original.map { draft.hasChanges(from: $0) } ?? false }
    private var problem: MeshNetworkDraft.Problem? { editing ? draft.editProblem : draft.problem }
    private var saveDisabled: Bool { saving || problem != nil || (editing && !dirty) }
    private var title: LocalizedStringKey {
        if let original { return "编辑网络“\(original.name)”" }
        return "添加网络"
    }
    private var confirmTitle: LocalizedStringKey { editing ? "保存" : "加入" }
    private var saveID: String { editing ? "mesh-edit-save" : "mesh-add-join" }

    #if os(iOS)
    private var phoneBody: some View {
        NavigationStack {
            Form {
                Section {
                    if let original {
                        LabeledContent("网络名称") { Text(verbatim: original.name) }
                    } else {
                        TextField("网络名称", text: $draft.name)
                            .plainTextEntry()
                            .accessibilityIdentifier("mesh-add-name")
                    }
                    SecureField("网络密钥", text: $draft.secret)
                        .accessibilityIdentifier(editing ? "mesh-edit-secret" : "mesh-add-secret")
                } footer: {
                    if editing { Text("留空保留原密钥。") }
                }
                .listRowBackground(brand.surface)
                Section {
                    TextField("对端地址", text: $draft.peers, prompt: Text(verbatim: "203.0.113.10:11010"), axis: .vertical)
                        .lineLimit(2...6)
                        .plainTextEntry(url: true)
                        .accessibilityIdentifier(editing ? "mesh-edit-peers" : "mesh-add-peers")
                } header: {
                    Text("对端地址")
                } footer: {
                    Text("每行一个地址，可带 tcp:// 或 udp://，默认端口 11010。")
                    if let peerNote { phoneError(peerNote) }
                }
                .listRowBackground(brand.surface)
                Section {
                    TextField("虚拟地址", text: $draft.address, prompt: Text(verbatim: "192.0.2.5/24"))
                        .plainTextEntry(url: true)
                        .accessibilityIdentifier(editing ? "mesh-edit-address" : "mesh-add-address")
                } footer: {
                    if let note = editing ? editAddressNote : addressNote { phoneError(note) }
                }
                .listRowBackground(brand.surface)
                Section {
                    securityPicker
                } header: {
                    Text("加密模式")
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        if let error = error ?? encryptionNote {
                            phoneError(error)
                        }
                        if draft.security == .standard {
                            Text("标准模式未启用前向保密。")
                        }
                        if editing { Text("保存后，已加入的网络将重新连接，现有连接可能中断。") }
                    }
                }
                .listRowBackground(brand.surface)
            }
            .disabled(editing && saving)
            .groupedFormStyle()
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Button {
                    if editing { submitEdit() } else { submit() }
                } label: {
                    HStack {
                        if progressStarted != nil {
                            ProgressView().controlSize(.small).accessibilityLabel("正在保存")
                        }
                        Text(slowSave ? "正在保存" : confirmTitle)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(BrandButtonStyle())
                .disabled(saveDisabled)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier(saveID)
                #if DEBUG
                .uiGeometry(role: .button, name: saveID)
                #endif
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(brand.bg)
            }
            .navigationTitle(title)
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        guard !editing || !saving else { return }
                        if dirty { discarding = true } else { dismiss() }
                    }
                    .keyboardShortcut(.cancelAction)
                    .disabled(editing && saving)
                    .accessibilityIdentifier(editing ? "mesh-edit-cancel" : "mesh-add-cancel")
                }
            }
        }
        .interactiveDismissDisabled(editing && (dirty || saving))
        .confirmationDialog("放弃更改？", isPresented: $discarding, titleVisibility: .visible) {
            Button("放弃", role: .destructive) { dismiss() }
            Button("继续编辑", role: .cancel) {}
        }
    }
    #endif

    private var peerNote: String? {
        guard editing, let problem else { return nil }
        switch problem {
        case .peers, .peer: return Self.text(problem)
        default: return nil
        }
    }

    private var editAddressNote: String? {
        guard let problem, problem == .address || problem == .addressMissing else { return nil }
        return Self.text(problem)
    }

    #if os(iOS)
    private func phoneError(_ note: String) -> some View {
        Label(note, systemImage: "exclamationmark.circle.fill")
            .foregroundStyle(brand.danger)
            .accessibilityIdentifier(editing ? "mesh-edit-error" : "row-add-error")
    }
    #endif

    private func updateProgress() async {
        guard editing, saving else { return }
        do {
            try await Task.sleep(for: .milliseconds(300))
            guard saving else { return }
            progressStarted = ContinuousClock.now
            try await Task.sleep(for: .milliseconds(1700))
            if saving { slowSave = true }
        } catch {}
    }

    private func submitEdit() {
        guard !saveDisabled, let edit else { return }
        let submitted = draft
        error = nil
        saving = true
        Task {
            let failure = await edit(submitted)
            if let progressStarted {
                try? await ContinuousClock().sleep(until: progressStarted.advanced(by: .milliseconds(400)))
            }
            progressStarted = nil
            slowSave = false
            saving = false
            if let failure { error = failure } else { dismiss() }
        }
    }

    #if os(macOS)
    /// The Mac's sheet (docs/mesh-ui.md): a grouped form with hints and validation alongside the fields.
    private var macBody: some View {
        MeshSheetFrame(
            title: title,
            confirm: confirmTitle,
            confirmIdentifier: saveID,
            confirmDisabled: saveDisabled,
            dirty: editing ? dirty : draft != MeshNetworkDraft(),
            busy: saving,
            editSave: editing ? .init(
                locked: $saving, showsProgress: progressStarted != nil, showsLabel: slowSave, error: error
            ) : nil,
            height: 560,
            onConfirm: { if editing { submitEdit() } else { submit() } }
        ) {
            Section {
                if !editing {
                    TextField("网络名称", text: $draft.name)
                        .plainTextEntry()
                        .accessibilityIdentifier("mesh-add-name")
                }
                if editing {
                    // Not focused at open: a focused secure field makes the system offer its Passwords menu over the
                    // sheet (the CI screenshot showed it covering the hint), and the peers are what an edit changes.
                    SecureField("网络密钥", text: $draft.secret)
                        .accessibilityIdentifier("mesh-edit-secret")
                    Text("留空保留原密钥。")
                        .foregroundStyle(brand.text2)
                } else {
                    SecureField("网络密钥", text: $draft.secret)
                        .accessibilityIdentifier("mesh-add-secret")
                }
            }
            .listRowBackground(brand.surface)
            Section {
                TextField("对端地址", text: $draft.peers, prompt: Text(verbatim: "203.0.113.10:11010"), axis: .vertical)
                    .lineLimit(2...6)
                    .multilineTextAlignment(.leading)
                    .plainTextEntry(url: true)
                    .focused($peersFocused)
                    .task { if editing { peersFocused = true } }
                    .accessibilityIdentifier(editing ? "mesh-edit-peers" : "mesh-add-peers")
                Text("每行一个地址，可带 tcp:// 或 udp://，默认端口 11010。")
                    .foregroundStyle(brand.text2)
                    .accessibilityIdentifier(editing ? "row-edit-peers-hint" : "row-add-peers-hint")
            }
            .listRowBackground(brand.surface)
            macAddressSection
            macValidation
        }
    }

    private var macAddressSection: some View {
        Section {
            if editing {
                TextField("虚拟地址", text: $draft.address, prompt: Text(verbatim: "192.0.2.5/24"))
                    .plainTextEntry(url: true)
                    .accessibilityIdentifier("mesh-edit-address")
            } else {
                TextField("虚拟地址", text: $draft.address, prompt: Text(verbatim: "192.0.2.5/24"))
                    .plainTextEntry(url: true)
                    .accessibilityIdentifier("mesh-add-address")
            }
            securityPicker
            if draft.security == .standard {
                Text("标准模式未启用前向保密。")
                    .foregroundStyle(brand.text2)
                    .accessibilityIdentifier(editing ? "row-edit-security-hint" : "row-add-security-hint")
            }
            if editing {
                Text("保存后，已加入的网络将重新连接，现有连接可能中断。")
                    .foregroundStyle(brand.text2)
            }
        }
        .listRowBackground(brand.surface)
    }

    @ViewBuilder
    private var macValidation: some View {
        if let error = editing ? fieldNote : error ?? fieldNote {
            Section {
                Label {
                    Text(error)
                } icon: {
                    Image(systemName: "exclamationmark.circle.fill")
                        .foregroundStyle(brand.danger)
                }
                .accessibilityIdentifier(editing ? "mesh-edit-error" : "row-add-error")
            }
            .listRowBackground(brand.surface)
        }
    }
    #endif

    /// The encryption mode: two choices and none selected until the user taps one (segmented, so that "nothing chosen"
    /// is the control's own empty state and not an option of its own).
    private var securityPicker: some View {
        Picker("加密模式", selection: $draft.security) {
            Text("前向保密").tag(Optional(MeshNetworkDraft.Security.forwardSecrecy))
            Text("标准").tag(Optional(MeshNetworkDraft.Security.standard))
        }
        .pickerStyle(.segmented)
        .accessibilityIdentifier(editing ? "mesh-edit-security" : "row-add-security")
    }

    /// The address problem, said under the field while 加入 is off: a typed address that is no address, or an empty one
    /// once the rest of the form is valid. Nothing for a field that is still to be filled in.
    private var addressNote: String? {
        guard let problem = draft.addressProblem, problem == .address || draft.problem == problem else {
            return nil
        }
        return Self.text(problem)
    }

    /// The missing encryption mode, said once everything before it is valid (the same rule as an empty address).
    private var encryptionNote: String? {
        problem == .encryptionMissing ? Self.text(.encryptionMissing) : nil
    }

    /// What the Mac's sheet says in its one error row.
    private var fieldNote: String? {
        (editing ? peerNote ?? editAddressNote : addressNote) ?? encryptionNote
    }

    private func submit() {
        if let problem = draft.problem {
            error = Self.text(problem)
            return
        }
        let name = draft.name.trimmingCharacters(in: .whitespaces)
        guard let network = draft.network(takenPorts: MeshListen.takenPorts(MeshNetworkLibrary.load(), except: name)) else {
            error = String(localized: "无法生成网络配置")
            return
        }
        guard !taken.contains(network.name) else {
            error = String(localized: "已存在同名网络。")
            return
        }
        error = nil
        saving = true
        Task {
            let joined = await join(network, draft.secret)
            saving = false
            if joined {
                dismiss()
            } else {
                error = String(localized: "无法把网络密钥保存到钥匙串")
            }
        }
    }

    static func text(_ problem: MeshNetworkDraft.Problem) -> String {
        switch problem {
        case .name:
            return String(localized: "网络名称须为 1–64 个字符，不含斜杠。")
        case .secret:
            return String(localized: "缺少网络密钥。")
        case .peers:
            return String(localized: "缺少对端地址。")
        case let .peer(line):
            return String(localized: "对端地址无效：\(line)")
        case .addressMissing:
            return String(localized: "须填写虚拟地址，格式如 192.0.2.5/24。")
        case .address:
            return String(localized: "虚拟地址无效，格式如 192.0.2.5/24。")
        case .encryptionMissing:
            return String(localized: "须选择加密模式。")
        }
    }
}
