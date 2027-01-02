import Accessibility
import NetworkCoreBridge
import Observation
import SwiftUI

/// What a deletion did, said at the foot of the page, with its undo where there is one.
struct TestEnvironmentNotice: Identifiable {
    let id = UUID()
    let text: String
    var undo: (() -> Void)?
}

/// What the test environments section of the redirects page holds: the open dialog, what the engine counted and the
/// connection tests.
@MainActor
@Observable
final class TestEnvironmentsModel {
    enum Naming: Equatable {
        case new
        case rename(UUID)
    }

    var isNaming = false
    /// What the name dialog names; kept after it closes, which is before its button's action runs.
    var naming = Naming.new
    var name = ""
    var editing: RedirectEdit?
    var removingEnvironment: TestEnvironment?
    var notice: TestEnvironmentNotice?
    /// Changes still being saved; the section's controls wait for them.
    var saving = 0
    var failure: String?
    /// The saved file is there and cannot be read: said in place of an empty list.
    var unreadable = false
    var showsAllEntries = false
    /// The engine's `redirects` rows; nil without a running tunnel that counts.
    var counted: [RuntimeControl.RedirectCounts.Line]?
    var probing: Set<UUID> = []
    /// The tests that have run long enough to say so, with when they first said it.
    var probingShown: [UUID: ContinuousClock.Instant] = [:]
    /// The tests that finished, by entry id; nil for one that got no answer.
    var probes: [UUID: RuntimeControl.ProbeAnswer?] = [:]
    /// Counts `clearProbes`, so that a test started before it says nothing.
    private var probeGeneration = 0

    func clearProbes() {
        probeGeneration += 1
        probing = []
        probingShown = [:]
        probes = [:]
    }

    /// Saves a change to the environments, then says `notice`; shows why when it is refused.
    func change(
        _ tunnel: TunnelController, reconnect: Bool = false, notice done: TestEnvironmentNotice? = nil,
        _ change: @escaping (TestEnvironments) throws -> TestEnvironments
    ) {
        clearProbes()
        saving += 1
        Task {
            defer { saving -= 1 }
            do {
                try await tunnel.changeEnvironments(reconnect: reconnect, change)
                if let done {
                    notice = done
                }
            } catch {
                failure = TunnelController.redirectFailureText(error)
            }
        }
    }

    /// Removes at once and offers to put the entry back.
    func remove(_ entry: TrafficRedirects.Entry, from environment: TestEnvironment, tunnel: TunnelController) {
        let index = environment.entries.firstIndex { $0.id == entry.id } ?? environment.entries.count
        let name = "\(entry.match) → \(entry.target)"
        let done = TestEnvironmentNotice(text: String(localized: "已删除“\(name)”")) { [weak self] in
            self?.notice = nil
            self?.change(tunnel) { try $0.restoring(entry, at: index, in: environment.id) }
        }
        change(tunnel, notice: done) { try $0.removing(entry.id, from: environment.id) }
    }

    func probe(_ entry: TrafficRedirects.Entry, direct: Bool, tunnel: TunnelController) {
        guard let target = entry.probeTarget else {
            return
        }
        probing.insert(entry.id)
        probes[entry.id] = nil
        let generation = probeGeneration
        Task {
            // 正在测试 shows only after 300 ms and then stays at least 400 ms (motion.md M15).
            let showing = Task {
                try? await Task.sleep(for: .milliseconds(300))
                if !Task.isCancelled, generation == probeGeneration {
                    probingShown[entry.id] = .now
                }
            }
            let answer = await tunnel.control(.probeTarget(host: target.host, port: target.port, direct: direct))
            showing.cancel()
            if let since = probingShown[entry.id] {
                try? await Task.sleep(until: since + .milliseconds(400), clock: .continuous)
            }
            guard generation == probeGeneration else {
                return
            }
            let decoded = RuntimeControl.decode(RuntimeControl.ProbeAnswer.self, from: answer)
            probes.updateValue(decoded, forKey: entry.id)
            probing.remove(entry.id)
            probingShown[entry.id] = nil
        }
    }
}

/// 测试环境: the one in use, its direct switch, its redirects with what the engine counted for them and their
/// connection tests. Its dialogs are on the page (`testEnvironmentDialogs`).
struct TestEnvironmentsSection: View {
    var tunnel: TunnelController
    @Bindable var model: TestEnvironmentsModel
    @Environment(\.brand) private var brand

    /// How many entries show before the rest fold behind "显示全部".
    private static let collapsedCount = 5

    var body: some View {
        Section {
            if model.unreadable {
                Label("无法读取测试环境。请重新打开应用后重试。", systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(brand.danger)
                    .listRowBackground(brand.surface)
            } else {
                picker
            }
            if let active = tunnel.environments.activeEnvironment {
                directToggle(active)
                Button("重命名环境") {
                    model.name = active.name
                    model.naming = .rename(active.id)
                    model.isNaming = true
                }
                .disabled(model.saving > 0)
                .listRowBackground(brand.surface)
                Button("删除环境", role: .destructive) {
                    model.removingEnvironment = active
                }
                .disabled(model.saving > 0)
                .listRowBackground(brand.surface)
            }
            if !model.unreadable {
                Button("新建环境") {
                    model.name = ""
                    model.naming = .new
                    model.isNaming = true
                }
                .disabled(model.saving > 0)
                .accessibilityIdentifier("environments.new")
                .listRowBackground(brand.surface)
            }
        } header: {
            Text("测试环境")
                .brandChromeText()
        } footer: {
            Text("切换环境会断开现有连接。")
                .brandChromeText()
        }
        if let active = tunnel.environments.activeEnvironment {
            Section {
                entries(active)
                if active.entries.count < TrafficRedirects.maxEntries {
                    Button {
                        model.editing = RedirectEdit(original: nil)
                    } label: {
                        Label("向环境添加重定向", systemImage: "plus")
                    }
                    .disabled(model.saving > 0)
                    .accessibilityIdentifier("environments.add_entry")
                    .listRowBackground(brand.surface)
                }
            } header: {
                Text(verbatim: active.name)
                    .brandChromeText()
            }
        }
    }

    private var picker: some View {
        Picker("当前环境", selection: Binding(
            get: { tunnel.environments.activeEnvironment?.id },
            set: { id in
                if id != tunnel.environments.activeEnvironment?.id {
                    model.change(tunnel, reconnect: true) { try $0.activating(id) }
                }
            }
        )) {
            Text("无").tag(UUID?.none)
            ForEach(tunnel.environments.environments) { environment in
                Text(verbatim: environment.name).tag(UUID?.some(environment.id))
            }
        }
        .disabled(model.saving > 0)
        .accessibilityIdentifier("environments.picker")
        .listRowBackground(brand.surface)
    }

    private func directToggle(_ environment: TestEnvironment) -> some View {
        Toggle(isOn: Binding(
            get: { environment.direct },
            set: { direct in
                model.change(tunnel) { try $0.settingDirect(environment.id, direct) }
            }
        )) {
            VStack(alignment: .leading, spacing: 4) {
                Text("直连")
                Text("匹配的连接不经节点与规则")
                    .font(.footnote)
                    .foregroundStyle(brand.text2)
            }
        }
        .toggleStyle(.switch)
        .disabled(model.saving > 0)
        .accessibilityIdentifier("environments.direct")
        .listRowBackground(brand.surface)
    }

    @ViewBuilder
    private func entries(_ environment: TestEnvironment) -> some View {
        if environment.entries.isEmpty {
            Text("暂无重定向")
                .foregroundStyle(brand.text2)
                .listRowBackground(brand.surface)
        }
        let shown = model.showsAllEntries ? environment.entries.count : Self.collapsedCount
        let status = tunnel.environments.status(standalone: tunnel.redirects, counted: model.counted ?? [])
        ForEach(environment.entries.prefix(shown)) { entry in
            row(entry, in: environment, counted: status[entry.id])
        }
        if environment.entries.count > Self.collapsedCount {
            Button {
                model.showsAllEntries.toggle()
            } label: {
                if model.showsAllEntries {
                    Text("收起")
                } else {
                    Text("显示全部 \(environment.entries.count) 条")
                }
            }
            .listRowBackground(brand.surface)
        }
    }

    private func row(
        _ entry: TrafficRedirects.Entry, in environment: TestEnvironment,
        counted: RuntimeControl.RedirectCounts.Line?
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button {
                    model.editing = RedirectEdit(original: entry)
                } label: {
                    label(entry)
                        .touchHeight()
                }
                .buttonStyle(.plain)
                Spacer()
                Toggle("", isOn: Binding(
                    get: { entry.enabled },
                    set: { enabled in
                        model.change(tunnel) { try $0.setting(entry.id, enabled: enabled, in: environment.id) }
                    }
                ))
                .toggleStyle(.switch)
                .disabled(model.saving > 0)
                .accessibilityLabel("启用")
            }
            if model.counted != nil {
                statusRow(entry, direct: environment.direct, counted: counted)
            }
        }
        .listRowBackground(brand.surface)
        #if os(iOS)
        .swipeActions(edge: .trailing) {
            Button(role: .destructive) {
                model.remove(entry, from: environment, tunnel: tunnel)
            } label: {
                Label("删除", systemImage: "trash")
            }
        }
        #else
        // The Delete key on the focused row, as the menu's 删除: both can be undone.
        .onDeleteCommand {
            model.remove(entry, from: environment, tunnel: tunnel)
        }
        .contextMenu {
            Button("编辑…") {
                model.editing = RedirectEdit(original: entry)
            }
            Divider()
            Button("删除", role: .destructive) {
                model.remove(entry, from: environment, tunnel: tunnel)
            }
        }
        #endif
    }

    private func label(_ entry: TrafficRedirects.Entry) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 4) {
                if !entry.isValid {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(brand.warning)
                        .accessibilityLabel(Text("无效，不会生效"))
                }
                Text(verbatim: entry.match)
                    .font(.footnote.monospaced())
                    .lineLimit(2)
                    .truncationMode(.middle)
            }
            Text(verbatim: "→ \(entry.target)")
                .lineLimit(2)
                .truncationMode(.middle)
                .font(.footnote.monospaced())
                .foregroundStyle(brand.text2)
        }
    }

    /// What the engine counted for the entry and what its latest test answered, with the test button.
    private func statusRow(
        _ entry: TrafficRedirects.Entry, direct: Bool, counted: RuntimeControl.RedirectCounts.Line?
    ) -> some View {
        HStack {
            Text(verbatim: statusText(entry, counted: counted))
                .font(.footnote.monospacedDigit())
                .foregroundStyle(brand.text2)
            Spacer(minLength: 8)
            if entry.probeTarget != nil {
                let testing = model.probing.contains(entry.id)
                Button {
                    model.probe(entry, direct: direct, tunnel: tunnel)
                } label: {
                    Group {
                        if model.probingShown[entry.id] != nil {
                            Text("正在测试…")
                        } else {
                            Text("测试连接")
                        }
                    }
                    .touchHeight()
                }
                .buttonStyle(.borderless)
                .disabled(testing)
            }
        }
    }

    private func statusText(_ entry: TrafficRedirects.Entry, counted: RuntimeControl.RedirectCounts.Line?) -> String {
        var parts: [String] = []
        if let counted {
            let hits = Int(clamping: counted.hits)
            let failures = Int(clamping: counted.failures)
            parts.append(String(localized: "命中 \(hits) 次，失败 \(failures) 次"))
            if counted.lastAtMs == nil {
                parts.append(String(localized: "尚无连接"))
            } else if let error = counted.lastError {
                parts.append(String(localized: "最近一次失败：\(error)"))
            } else {
                parts.append(String(localized: "最近一次成功"))
            }
        }
        if let result = model.probes[entry.id] {
            if let answer = result, answer.ok {
                let elapsed = Int(clamping: answer.elapsedMs ?? 0)
                parts.append(String(localized: "连接测试成功（\(elapsed) 毫秒）"))
            } else if let error = result?.error {
                parts.append(String(localized: "连接测试失败：\(error)"))
            } else {
                parts.append(String(localized: "连接测试失败"))
            }
        }
        if entry.probeTarget == nil {
            parts.append(entry.isUDPOnly
                ? String(localized: "仅 UDP，无法测试")
                : String(localized: "缺少主机或端口，无法测试"))
        }
        return parts.joined(separator: " · ")
    }
}

/// The section's dialogs and the reading of the engine's counts, on the page rather than on a row of the list.
private struct TestEnvironmentDialogs: ViewModifier {
    var tunnel: TunnelController
    @Bindable var model: TestEnvironmentsModel
    @Environment(\.brand) private var brand

    func body(content: Content) -> some View {
        content
            .task {
                model.unreadable = (try? TestEnvironments.load(from: TestEnvironments.defaultURL)) == nil
            }
            .task(id: tunnel.connection) {
                while !Task.isCancelled, tunnel.connection == .connected {
                    let answer = await tunnel.control(.redirects)
                    model.counted = RuntimeControl.decode(RuntimeControl.RedirectCounts.self, from: answer)?.redirects
                    try? await Task.sleep(for: .seconds(2))
                }
                model.counted = nil
                model.clearProbes()
            }
            .sheet(item: $model.editing) { edit in
                entrySheet(edit)
            }
            .alert(namingTitle, isPresented: $model.isNaming) {
                TextField("环境名称", text: $model.name)
                Button("取消", role: .cancel) {}
                Button(namingConfirm) {
                    saveName()
                }
            }
            .confirmationDialog(
                "删除环境“\(model.removingEnvironment?.name ?? "")”及其重定向？",
                isPresented: Binding(
                    get: { model.removingEnvironment != nil },
                    set: { if !$0 { model.removingEnvironment = nil } }
                ),
                titleVisibility: .visible,
                presenting: model.removingEnvironment
            ) { environment in
                Button("删除", role: .destructive) {
                    let done = TestEnvironmentNotice(text: String(localized: "已删除“\(environment.name)”"))
                    model.change(tunnel, notice: done) { try $0.deleting(environment.id) }
                }
            }
            .alert("无法保存", isPresented: Binding(
                get: { model.failure != nil },
                set: { if !$0 { model.failure = nil } }
            )) {
                Button("好", role: .cancel) {}
            } message: {
                Text(model.failure ?? "")
            }
            .overlay(alignment: .bottom) {
                noticeBar
            }
            .task(id: model.notice?.id) {
                guard let notice = model.notice else {
                    return
                }
                AccessibilityNotification.Announcement(notice.text).post()
                try? await Task.sleep(for: .seconds(6))
                if !Task.isCancelled {
                    model.notice = nil
                }
            }
    }

    @ViewBuilder
    private var noticeBar: some View {
        if let notice = model.notice {
            HStack(spacing: 12) {
                Text(verbatim: notice.text)
                    .font(.footnote)
                    .foregroundStyle(brand.text)
                    .lineLimit(2)
                if let undo = notice.undo {
                    Button("撤销", action: undo)
                        .font(.footnote.weight(.semibold))
                        .buttonStyle(.borderless)
                        .touchHeight()
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 4)
            .frame(minHeight: 44)
            .background(brand.raised, in: Capsule())
            .padding(16)
        }
    }

    @ViewBuilder
    private func entrySheet(_ edit: RedirectEdit) -> some View {
        if let active = tunnel.environments.activeEnvironment {
            RedirectSheet(edit: edit) { source, ports, network, target in
                let change: (TestEnvironments) throws -> TestEnvironments = {
                    try $0.adding(
                        to: active.id, source: source, ports: ports, network: network, target: target,
                        replacing: edit.original?.id
                    )
                }
                // Refused input is said in the sheet, before anything is saved.
                try change(tunnel.environments).checkRoom(standalone: tunnel.redirects)
                model.change(tunnel, change)
            }
            .formSheetFrame()
            .brandSheet()
            .environment(\.brand, brand)
        }
    }

    private var namingTitle: LocalizedStringKey {
        model.naming == .new ? "新建环境" : "重命名环境"
    }

    private var namingConfirm: LocalizedStringKey {
        model.naming == .new ? "新建" : "保存"
    }

    /// A new environment is put in use at once.
    private func saveName() {
        let name = model.name
        switch model.naming {
        case .new:
            model.change(tunnel, reconnect: true) { environments in
                let made = try environments.creating(name: name)
                return try made.environments.activating(made.id)
            }
        case let .rename(id):
            model.change(tunnel) { try $0.renaming(id, to: name) }
        }
    }
}

private struct FormSubmit: ViewModifier {
    let title: LocalizedStringKey
    let disabled: Bool
    let action: () -> Void
    @Environment(\.brand) private var brand

    func body(content: Content) -> some View {
        #if os(iOS)
        content.safeAreaInset(edge: .bottom, spacing: 0) {
            Button(action: action) {
                Text(title)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(BrandButtonStyle())
            .disabled(disabled)
            .keyboardShortcut(.defaultAction)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(brand.bg)
        }
        #else
        content.toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button(title, action: action)
                    .disabled(disabled)
            }
        }
        #endif
    }
}

extension View {
    /// At least the 44 pt a finger needs; the Mac keeps the control's own height.
    @ViewBuilder
    fileprivate func touchHeight() -> some View {
        #if os(iOS)
        frame(minHeight: 44).contentShape(Rectangle())
        #else
        self
        #endif
    }

    /// A form's submit: across the bottom on iOS, in thumb reach; in the toolbar on the Mac (platforms.md P3).
    func formSubmit(_ title: LocalizedStringKey, disabled: Bool, action: @escaping () -> Void) -> some View {
        modifier(FormSubmit(title: title, disabled: disabled, action: action))
    }

    /// The dialogs of `TestEnvironmentsSection`.
    func testEnvironmentDialogs(tunnel: TunnelController, model: TestEnvironmentsModel) -> some View {
        modifier(TestEnvironmentDialogs(tunnel: tunnel, model: model))
    }
}

/// 转到测试服务器: sends what a connection goes to elsewhere. The environment, chosen or new, and the new target are
/// saved together and that environment is put in use.
struct ConnectionRedirectSheet: View {
    var tunnel: TunnelController
    let match: ConnectionRedirectMatch
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    /// Nil makes a new environment.
    @State private var chosen: UUID?
    @State private var name = ""
    @State private var target = ""
    @State private var failure: String?
    @State private var saving = false
    @State private var discarding = false

    /// Something was typed: 取消 asks before it closes the sheet (actions.md C4).
    private var dirty: Bool {
        !name.isEmpty || !target.isEmpty
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(verbatim: match.summary)
                        .font(.footnote.monospaced())
                    Picker("测试环境", selection: $chosen) {
                        ForEach(tunnel.environments.environments) { environment in
                            Text(verbatim: environment.name).tag(UUID?.some(environment.id))
                        }
                        Text("新建环境").tag(UUID?.none)
                    }
                    if chosen == nil {
                        TextField("环境名称", text: $name)
                    }
                    TextField("新地址", text: $target, prompt: Text(verbatim: "10.8.0.5:7000"))
                        .plainTextEntry(url: true)
                } footer: {
                    Text("保存后启用所选环境，现有连接会断开。")
                        .brandChromeText()
                }
                .listRowBackground(brand.surface)
                if let failure {
                    Text(failure)
                        .foregroundStyle(brand.danger)
                        .listRowBackground(brand.surface)
                }
            }
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("转到测试服务器")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        if dirty {
                            discarding = true
                        } else {
                            dismiss()
                        }
                    }
                }
            }
            .formSubmit("保存", disabled: saving || target.isEmpty || (chosen == nil && name.isEmpty)) {
                save()
            }
            .interactiveDismissDisabled(dirty || saving)
            .confirmationDialog("放弃更改？", isPresented: $discarding, titleVisibility: .visible) {
                Button("放弃", role: .destructive) { dismiss() }
                Button("继续编辑", role: .cancel) {}
            }
            .onAppear {
                // The one in use is ready; without one, the first; with none saved, a new one.
                chosen = tunnel.environments.activeEnvironment?.id ?? tunnel.environments.environments.first?.id
            }
        }
    }

    private func save() {
        saving = true
        Task {
            defer { saving = false }
            do {
                try await tunnel.changeEnvironments(reconnect: true) { environments in
                    try environments.redirecting(
                        into: chosen, name: name, source: match.source, ports: match.ports, network: match.network,
                        target: target
                    )
                }
                dismiss()
            } catch {
                failure = TunnelController.redirectFailureText(error)
            }
        }
    }
}
