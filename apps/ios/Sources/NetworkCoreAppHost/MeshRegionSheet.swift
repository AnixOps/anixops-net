import NetworkCoreBridge
import SwiftUI

// Regions of the mesh page (docs/mesh-ui.md, 地区 and 其他地区), kernel 0.4: the region row with its change request,
// the request sheet, and the summary row of another region. The answers are MeshView's (`view.mesh_region`, the
// groups' `summary`); these views only draw them, and draw nothing for a field the snapshot does not have.

extension MeshModel {
    /// The name of a region in the snapshot, its code when it lists none.
    func regionName(_ code: String?) -> String {
        guard let code else {
            return ""
        }
        let regions = MeshObject(status).objects("regions")
        let name = regions.first { $0.string("code") == code }?.string("name")
        return MeshText.region(name?.isEmpty == false ? name : code)
    }

    /// The 地区 value: the region, and why this one (到 fra-border 延迟最低), 待批准 or 已固定.
    func regionLine(_ own: MeshObject, code: String) -> String {
        let name = regionName(code)
        switch own.string("regionState") {
        case "pending":
            return String(localized: "\(name) · 待批准")
        case "pinned":
            return String(localized: "\(name) · 已固定")
        default:
            if let border = own.object("regionBasis")?.string("border") {
                return String(localized: "\(name) · 到 \(border) 延迟最低")
            }
            return name
        }
    }
}

/// What goes under the 地区 row: the pending request, the refused one with the administrator's reason, or the
/// suggested move; the Mac adds 申请变更 / 撤回申请 buttons, on iOS the row itself opens the request page. Nothing without kernel 0.4 or while a request
/// cannot be made or withdrawn.
struct MeshRegionRows: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// Opens the request sheet on a target region (nil: the first one).
    let request: (String?) -> Void
    @Environment(\.brand) private var brand

    /// Whether there is a row to draw: a page that puts the rows in a section of their own leaves the section out
    /// when there are none.
    var hasRows: Bool {
        guard MeshSupport.showsV04 else {
            return false
        }
        let region = model.region
        let state = region.object("request")?.string("state")
        return state == "pending" || state == "rejected" || region.object("suggestion") != nil || region.bool("canRequest")
    }

    var body: some View {
        if MeshSupport.showsV04 {
            let region = model.region
            let state = region.object("request")?.string("state")
            let canRequest = region.bool("canRequest")
            let canWithdraw = region.bool("canWithdraw")
            let suggestion = region.object("suggestion")
            if hasRows {
                let statusBlock = VStack(alignment: .leading, spacing: statusSpacing) {
                    if state == "pending" {
                        line(MeshText.regionPending(region.object("request")?.string("regionName") ?? ""))
                    } else if state == "rejected" {
                        line(String(localized: "变更地区的申请已被拒绝。"))
                        if let reason = region.object("request")?.string("rejectReason") {
                            Text("原因：\(reason)")
                                .font(reasonFont)
                                .foregroundStyle(brand.text2)
                                .textSelection(.enabled)
                                .uiGeometry(role: .text, name: "reason", style: reasonStyle)
                        }
                    } else if let suggestion {
                        line(MeshText.regionSuggestion(suggestion.string("regionName") ?? ""))
                    }
                }
                #if os(macOS)
                layout(
                    tone: tone(state: state, suggestion: suggestion != nil),
                    status: statusBlock,
                    actions: HStack(spacing: actionSpacing) {
                        if canRequest, state != "pending" {
                            Button {
                                request(suggestion?.string("region") ?? region.object("request")?.string("region"))
                            } label: {
                                Text("申请变更").uiGeometry(role: .text, name: "action", style: .subheadline)
                            }
                            .disabled(model.busy)
                            .geometryButton()
                            .accessibilityIdentifier("mesh-region-request")
                        }
                        // One action that makes sense for the state, on every platform: a pending request can be
                        // withdrawn, a refused one only requested again (docs/mesh-ui.md, 地区).
                        if canWithdraw, state == "pending" {
                            Button {
                                Task {
                                    await model.withdrawRegionRequest(tunnel: tunnel)
                                }
                            } label: {
                                Text("撤回申请").uiGeometry(role: .text, name: "action", style: .subheadline)
                            }
                            .disabled(model.busy)
                            .geometryButton()
                            .accessibilityIdentifier("mesh-region-withdraw")
                        }
                    }
                    .modifier(MeshActionButtons())
                )
                .listRowBackground(brand.surface)
                #else
                // iOS: the status row is the action (docs/mesh-ui.md, 地区). A request that can be made opens the
                // request page; a pending one opens the same page, which carries 撤回申请.
                let opens = (canRequest && state != "pending") || (canWithdraw && state == "pending")
                let target = state == "pending"
                    ? region.object("request")?.string("region")
                    : suggestion?.string("region") ?? region.object("request")?.string("region")
                layout(
                    status: statusBlock,
                    label: statusSentence(state: state, region: region, suggestion: suggestion),
                    open: opens ? { request(target) } : nil,
                    pending: state == "pending"
                )
                #endif
            }
        }
    }

    /// The icon of the Mac's status row and its tone: the pending request is information, the refused one a
    /// warning, the suggestion information.
    private func tone(state: String?, suggestion: Bool) -> (symbol: String, color: Color) {
        if state == "rejected" {
            return ("xmark.circle.fill", brand.warning)
        }
        if state == "pending" {
            return ("clock.fill", brand.info)
        }
        return ("info.circle.fill", brand.info)
    }

    #if os(macOS)
    /// The Mac: one row, the icon centred on the status and the reason, the actions trailing and centred too, so
    /// the row lines up with the key-value rows around it.
    private func layout(
        tone: (symbol: String, color: Color), status: some View, actions: some View
    ) -> some View {
        HStack(alignment: .center, spacing: 8) {
            Image(systemName: tone.symbol)
                .font(.body)
                .foregroundStyle(tone.color)
                .accessibilityHidden(true)
            status
                .frame(maxWidth: .infinity, alignment: .leading)
            actions
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("row-region-status")
    }
    #else
    /// iOS: the status row is the action, one text block in one row. With `open` the whole row is a button (a
    /// pending request opens the same page as a new one, which carries 撤回申请) and ends in the disclosure
    /// chevron; without it the row is plain text.
    @ViewBuilder
    private func layout(status: some View, label: String, open: (() -> Void)?, pending: Bool) -> some View {
        if let open {
            Button(action: open) {
                HStack(spacing: 12) {
                    status
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Image(systemName: "chevron.right")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(brand.text2)
                        .accessibilityHidden(true)
                }
                .padding(.vertical, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(model.busy)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
            .accessibilityHint(Text("申请变更"))
            .accessibilityAddTraits(.isButton)
            .accessibilityIdentifier(pending ? "mesh-region-withdraw" : "mesh-region-request")
        } else {
            status
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 2)
        }
    }

    /// The status sentence and the reason, for the row's accessibility label.
    private func statusSentence(state: String?, region: MeshObject, suggestion: MeshObject?) -> String {
        if state == "pending" {
            return MeshText.regionPending(region.object("request")?.string("regionName") ?? "")
        }
        if state == "rejected" {
            let sentence = String(localized: "变更地区的申请已被拒绝。")
            if let reason = region.object("request")?.string("rejectReason") {
                return sentence + String(localized: "原因：\(reason)")
            }
            return sentence
        }
        return MeshText.regionSuggestion(suggestion?.string("regionName") ?? "")
    }
    #endif

    private func line(_ text: String) -> some View {
        Text(text)
            .font(lineFont)
            .foregroundStyle(brand.text)
            .frame(maxWidth: .infinity, alignment: .leading)
            .modifier(MeshStatusLineSelection())
            .uiGeometry(role: .text, name: "status", style: lineStyle)
            // Names the text for the registered audit issue (docs/ui-ux.md); the font is a text style and scales.
            .accessibilityIdentifier("mesh-region-status-text")
    }

    /// Between the status line and the reason: the Mac's is tighter; iOS keeps the 8 of the stack it sat in.
    private var statusSpacing: CGFloat {
        #if os(macOS)
        4
        #else
        8
        #endif
    }

    #if os(macOS)
    private var actionSpacing: CGFloat { 8 }
    #endif

    /// The refusal's reason: the Mac's is as large as the status line (the smallest text there is 12 pt, N6);
    /// iOS keeps its footnote.
    private var reasonFont: Font {
        #if os(macOS)
        .body
        #else
        .footnote
        #endif
    }

    private var reasonStyle: Font.TextStyle {
        #if os(macOS)
        .body
        #else
        .footnote
        #endif
    }

    private var lineStyle: Font.TextStyle {
        #if os(macOS)
        .body
        #else
        .subheadline
        #endif
    }

    /// The Mac's status line is as large as the key-value rows around it.
    private var lineFont: Font {
        #if os(macOS)
        .body
        #else
        .subheadline
        #endif
    }
}

/// 申请变更: the target region (the regions with a border member, each with its median latency where measured),
/// an optional reason, and 提交申请 under the line that says what the change does to the virtual address.
struct MeshRegionSheet: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// The region the sheet opens on, the suggested one; the first target when nil or not listed.
    let preselected: String?
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: String?
    @State private var reason = ""
    @State private var sending = false

    private var targets: [MeshObject] {
        model.region.objects("targets")
    }

    /// The target the sheet opens on: the preselected one while it is listed, else the first.
    private var initialTarget: String? {
        let codes = targets.compactMap { $0.string("code") }
        if let preselected, codes.contains(preselected) {
            return preselected
        }
        return codes.first
    }

    /// The chosen target while it is listed, else the one the sheet opens on.
    private var current: String? {
        let codes = targets.compactMap { $0.string("code") }
        if let chosen, codes.contains(chosen) {
            return chosen
        }
        return initialTarget
    }

    @ViewBuilder
    var body: some View {
        #if os(macOS)
        macBody
        #else
        phoneBody
        #endif
    }

    /// A request is waiting for the administrator: the page is 撤回申请 and nothing else (V1).
    private var pending: Bool {
        model.region.object("request")?.string("state") == "pending"
    }

    private var phoneBody: some View {
        NavigationStack {
            Form {
                if pending {
                    // V1: while a request is pending the page offers 撤回申请 only; no target, reason or 提交申请.
                    // T0: it withdraws at once, no confirmation, and can be requested again (docs/mesh-ui.md, 地区).
                    Section {
                        if model.region.bool("canWithdraw") {
                            Button {
                                withdraw()
                            } label: {
                                // V3: the progress is on the control itself while the withdrawal is sent.
                                HStack(spacing: 8) {
                                    Text("撤回申请")
                                    if sending {
                                        ProgressView()
                                            .accessibilityLabel("正在提交")
                                            .accessibilityIdentifier("mesh-sheet-progress")
                                    }
                                    Spacer(minLength: 0)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .disabled(sending || model.busy)
                            .accessibilityIdentifier("mesh-region-withdraw-button")
                            #if DEBUG && os(iOS)
                            .uiGeometry(role: .button, name: "mesh-region-withdraw-button")
                            #endif
                            .listRowBackground(brand.surface)
                        }
                    } footer: {
                        Text(MeshText.regionPending(model.region.object("request")?.string("regionName") ?? ""))
                            .brandChromeText()
                    }
                } else {
                    Section {
                        ForEach(Array(targets.enumerated()), id: \.offset) { _, target in
                            let code = target.string("code") ?? ""
                            Button {
                                chosen = code
                            } label: {
                                HStack(spacing: 8) {
                                    Text(MeshText.region(target.string("name") ?? code))
                                        .foregroundStyle(brand.text)
                                    Spacer(minLength: 8)
                                    if let latency = target.int("latencyMs") {
                                        Text(MeshText.latency(latency))
                                            .font(.footnote.monospacedDigit())
                                            .foregroundStyle(brand.text2)
                                    }
                                    Image(systemName: "checkmark")
                                        .font(.footnote.weight(.semibold))
                                        .foregroundStyle(brand.primary)
                                        .opacity(code == current ? 1 : 0)
                                        .accessibilityHidden(true)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(code == current ? .isSelected : [])
                            .listRowBackground(brand.surface)
                        }
                    } header: {
                        Text("目标地区")
                            .brandChromeText()
                    }
                    Section {
                        TextField("申请理由（可选）", text: $reason, axis: .vertical)
                            .lineLimit(3...6)
                            .labelsHidden()
                            .onChange(of: reason) { _, value in
                                if value.count > MeshRegionRequest.maximumReasonLength {
                                    reason = String(value.prefix(MeshRegionRequest.maximumReasonLength))
                                }
                            }
                            .accessibilityIdentifier("mesh-region-reason")
                            .listRowBackground(brand.surface)
                    } header: {
                        Text("申请理由（可选）")
                            .brandChromeText()
                    }
                }
                if let refusal = model.refusal {
                    Section {
                        MeshNoticeRow(text: MeshText.failure(refusal.code), detail: refusal.detail) {
                            model.clearRefusal()
                        }
                    }
                }
            }
            .groupedFormStyle()
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if !pending {
                    VStack(spacing: 8) {
                        Text("变更地区后虚拟地址改变，使用原地址的连接中断。")
                            .font(.footnote)
                            .foregroundStyle(brand.text2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Button {
                            submit()
                        } label: {
                            Text("提交申请")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(BrandButtonStyle())
                        .disabled(sending || model.busy || current == nil)
                        .accessibilityIdentifier("mesh-region-submit")
                        #if DEBUG && os(iOS)
                        .uiGeometry(role: .button, name: "mesh-region-submit")
                        #endif
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .background(brand.bg)
                }
            }
            .navigationTitle("申请变更")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
            }
            .onAppear {
                model.clearRefusal()
            }
        }
    }

    #if os(macOS)
    /// The Mac's sheet (docs/mesh-ui.md, 桌面 Mac 的侧栏子页): a grouped form at a fixed width, the target regions
    /// as rows with a checkmark, the reason as a labelled field, the note and a refusal as rows of the form, and
    /// the buttons at the trailing edge (取消, then the default action 提交申请).
    private var macBody: some View {
        MeshSheetFrame(
            title: "申请变更",
            confirm: "提交申请",
            confirmIdentifier: "mesh-region-submit",
            confirmDisabled: sending || model.busy || current == nil,
            dirty: !reason.isEmpty || (chosen != nil && chosen != initialTarget),
            busy: sending,
            height: 420,
            onConfirm: submit,
            onAppear: { model.clearRefusal() }
        ) {
            Section {
                ForEach(Array(targets.enumerated()), id: \.offset) { _, target in
                    targetRow(target)
                }
            } header: {
                Text("目标地区")
                    .brandChromeText()
            }
            .listRowBackground(brand.surface)
            Section {
                TextField("申请理由（可选）", text: $reason, axis: .vertical)
                    .lineLimit(3...6)
                    .multilineTextAlignment(.leading)
                    .onChange(of: reason) { _, value in
                        if value.count > MeshRegionRequest.maximumReasonLength {
                            reason = String(value.prefix(MeshRegionRequest.maximumReasonLength))
                        }
                    }
                    .accessibilityIdentifier("mesh-region-reason")
                Text("变更地区后虚拟地址改变，使用原地址的连接中断。")
                    .foregroundStyle(brand.text2)
                    .accessibilityIdentifier("row-region-note")
            }
            .listRowBackground(brand.surface)
            if let refusal = model.refusal {
                Section {
                    MeshNoticeRow(text: MeshText.failure(refusal.code), detail: refusal.detail) {
                        model.clearRefusal()
                    }
                }
            }
        }
    }

    /// One target region: its name, its latency where measured, and the checkmark of the chosen one. Every row is
    /// the height of the form's other rows; the checkmark keeps its place (hidden) so the latencies line up.
    private func targetRow(_ target: MeshObject) -> some View {
        let code = target.string("code") ?? ""
        return Button {
            chosen = code
        } label: {
            HStack(alignment: .center, spacing: 8) {
                Text(MeshText.region(target.string("name") ?? code))
                    .foregroundStyle(brand.text)
                Spacer(minLength: 8)
                if let latency = target.int("latencyMs") {
                    Text(MeshText.latency(latency))
                        .monospacedDigit()
                        .foregroundStyle(brand.text2)
                }
                Image(systemName: "checkmark")
                    .foregroundStyle(brand.primary)
                    .opacity(code == current ? 1 : 0)
                    .accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(code == current ? .isSelected : [])
        .accessibilityIdentifier("row-region-target-\(code)")
    }
    #endif

    /// 撤回申请 from the page a pending request opens: at once, no confirmation (T0, like the Mac). Success closes the page and the region row shows the new state; a refusal stays on the page as a notice.
    private func withdraw() {
        sending = true
        Task {
            await model.withdrawRegionRequest(tunnel: tunnel)
            sending = false
            if model.refusal == nil {
                dismiss()
            }
        }
    }

    private func submit() {
        guard let region = current else {
            return
        }
        sending = true
        Task {
            let taken = await model.requestRegion(region, reason: reason, tunnel: tunnel)
            sending = false
            if taken {
                dismiss()
            }
        }
    }
}

/// Another region as one row (docs/mesh-ui.md, 其他地区): the region, whether it can be reached (可达, 已绕行 via a
/// third region, 中断), the exit border member, latency and, where the link reports it, loss. Tapping it opens the
/// region's summary ranges.
struct MeshRegionSummaryRow: View {
    let name: String
    let summary: MeshObject
    let open: Bool
    let toggle: () -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        let state = summary.string("state")
        Button(action: toggle) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Image(systemName: open ? "chevron.down" : "chevron.right")
                        .font(.meshChevron(ios: .caption.weight(.bold), mac: .subheadline.weight(.bold)))
                        .foregroundStyle(brand.text2)
                        .frame(width: 10)
                        .accessibilityHidden(true)
                    MeshStateDot(state: dot(state))
                    Text(name)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(brand.text)
                        .lineLimit(1)
                    MeshTag(text: MeshText.regionLinkState(state), foreground: foreground(state), background: background(state))
                    if state == "detour", let via = summary.string("viaName").map(MeshText.region) {
                        Text("经\(via)")
                            .font(.caption)
                            .foregroundStyle(brand.text2)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    if let latency = summary.int("latencyMs") {
                        MeshLatency(milliseconds: latency)
                    }
                }
                if !secondLine.isEmpty {
                    Text(secondLine)
                        .font(.caption)
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                        .padding(.leading, 30)
                }
            }
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(.borderless)
        .padding(.vertical, 4)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(open ? Text("已展开") : Text("已折叠"))
    }

    private var secondLine: String {
        var parts: [String] = []
        if let border = summary.object("exitBorder")?.string("name") {
            parts.append("\(String(localized: "出口边界")) \(border)")
        }
        if let loss = summary.double("loss") {
            parts.append(String(localized: "丢包 \(MeshText.loss(loss))"))
        }
        return parts.joined(separator: " · ")
    }

    private func dot(_ state: String?) -> String {
        switch state {
        case "down":
            return "unreachable"
        case "detour":
            return "partial"
        default:
            return "online"
        }
    }

    private func foreground(_ state: String?) -> Color {
        switch state {
        case "down":
            return brand.danger
        case "detour":
            return brand.amberText
        default:
            return brand.primary
        }
    }

    private func background(_ state: String?) -> Color {
        switch state {
        case "down":
            return brand.dangerSoft
        case "detour":
            return brand.warningSoft
        default:
            return brand.soft
        }
    }
}

/// A summary range of another region under its row: the range, 汇总, and its latency; 不可达 while the region is down.
struct MeshSummaryRangeRow: View {
    let subnet: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(spacing: 6) {
            MeshStateDot(state: subnet.string("state") == "ok" ? "online" : "unreachable")
            Text(subnet.string("display") ?? subnet.string("cidr") ?? "")
                .font(.footnote.monospaced())
                .foregroundStyle(brand.text)
            if let label = MeshText.subnetKind(subnet.string("kind")) {
                MeshTag(text: label, foreground: brand.primary, background: brand.soft)
            }
            Spacer(minLength: 4)
            if subnet.string("state") == "unreachable" {
                Text("不可达")
                    .font(.footnote)
                    .foregroundStyle(brand.text2)
            } else if let latency = subnet.int("latencyMs") {
                MeshLatency(milliseconds: latency)
            }
        }
        .padding(.leading, 30)
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }
}

extension View {
    /// The elevated palette of a sheet in dark mode (docs/ui-ux.md, 深色模式的层级) for the Mac's mesh sheets; the
    /// iOS sheets are left as they are.
    @ViewBuilder
    func meshSheetPalette() -> some View {
        #if os(macOS)
        brandSheet()
        #else
        self
        #endif
    }
}

#if os(macOS)
/// The frame of the Mac's mesh sheets: the title, a grouped form, and the buttons at the trailing edge as a Mac
/// sheet has them: 取消 and the default action, in the system's own styles. The sheet has one fixed width and is as
/// tall as its form, up to `height`. It keeps the system's sheet background (no custom one), as the other sheets do.
struct MeshSheetFrame<Content: View>: View {
    /// The edit lock starts before submission. Progress and its text appear only after their respective delays.
    struct EditSave {
        let locked: Binding<Bool>
        let showsProgress: Bool
        let showsLabel: Bool
        let error: String?
    }

    let title: LocalizedStringKey
    let confirm: LocalizedStringKey
    var confirmIdentifier: String?
    var confirmDisabled = false
    /// Something was edited: 取消 and Esc then ask 放弃更改？ before they close the sheet (actions.md C4).
    var dirty = false
    /// The command is on its way: a progress indicator sits beside the buttons until the answer comes (V3).
    var busy = false
    var editSave: EditSave?
    var height: CGFloat
    let onConfirm: () -> Void
    var onAppear: () -> Void = {}
    private let content: Content
    @Environment(\.brand) private var brand
    @Environment(\.dismiss) private var dismiss
    @State private var discarding = false
    /// The form's content height, measured with the form laid out at its ideal height; 0 before the measurement.
    @State private var formHeight: CGFloat = 0

    init(
        title: LocalizedStringKey,
        confirm: LocalizedStringKey,
        confirmIdentifier: String? = nil,
        confirmDisabled: Bool = false,
        dirty: Bool = false,
        busy: Bool = false,
        editSave: EditSave? = nil,
        height: CGFloat,
        onConfirm: @escaping () -> Void,
        onAppear: @escaping () -> Void = {},
        @ViewBuilder content: () -> Content
    ) {
        self.title = title
        self.confirm = confirm
        self.confirmIdentifier = confirmIdentifier
        self.confirmDisabled = confirmDisabled
        self.dirty = dirty
        self.busy = busy
        self.editSave = editSave
        self.height = height
        self.onConfirm = onConfirm
        self.onAppear = onAppear
        self.content = content()
    }

    /// The width of every mesh sheet on the Mac.
    static var width: CGFloat { 480 }

    private var saveLocked: Bool { editSave?.locked.wrappedValue ?? false }
    private var progressLabel: LocalizedStringKey { editSave == nil ? "正在提交" : "正在保存" }

    var body: some View {
        // Reserve room for the fixed save error as well as the title and button bar.
        let maximumFormHeight = height - (editSave?.error == nil ? 110 : 182)
        VStack(spacing: 0) {
            Text(title)
                .font(.headline)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 20)
                .padding(.vertical, 16)
                .accessibilityAddTraits(.isHeader)
            ScrollView {
                Form {
                    content
                }
                .disabled(saveLocked)
                .groupedFormStyle()
                .scrollContentBackground(.hidden)
                .scrollDisabled(true)
                .fixedSize(horizontal: false, vertical: true)
                .background {
                    GeometryReader { proxy in
                        Color.clear.preference(key: MeshSheetFormHeightKey.self, value: proxy.size.height)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .onPreferenceChange(MeshSheetFormHeightKey.self) { height in
                if height > 0 {
                    formHeight = height
                }
            }
            .frame(height: formHeight > 0 ? min(formHeight, maximumFormHeight) : maximumFormHeight)
            Divider()
            if let error = editSave?.error {
                saveError(error)
            }
            buttonBar
        }
        .frame(width: Self.width)
        .onAppear(perform: onAppear)
        // Esc is the 取消 button's shortcut, so it asks as well; the sheet cannot be closed past the question.
        .interactiveDismissDisabled(dirty || saveLocked)
        .confirmationDialog("放弃更改？", isPresented: $discarding, titleVisibility: .visible) {
            Button("放弃", role: .destructive) {
                guard !saveLocked else { return }
                dismiss()
            }
            Button("继续编辑", role: .cancel) {}
                .keyboardShortcut(.defaultAction)
        }
    }

    private var buttonBar: some View {
        HStack(spacing: 8) {
            Spacer(minLength: 0)
            if editSave?.showsProgress ?? busy {
                ProgressView()
                    .controlSize(.small)
                    .accessibilityLabel(progressLabel)
                    .accessibilityIdentifier("mesh-sheet-progress")
            }
            if editSave?.showsLabel == true {
                Text("正在保存")
                    .foregroundStyle(brand.text2)
                    .accessibilityHidden(true)
            }
            Button("取消", role: .cancel) {
                guard !saveLocked else { return }
                if dirty {
                    discarding = true
                } else {
                    dismiss()
                }
            }
            .keyboardShortcut(.cancelAction)
            .foregroundStyle(.primary)
            .disabled(saveLocked)
            .accessibilityIdentifier("mesh-sheet-cancel")
            confirmButton
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 16)
    }

    @ViewBuilder
    private var confirmButton: some View {
        let button = Button(confirm) {
            guard !saveLocked, !confirmDisabled else { return }
            onConfirm()
        }
        .buttonStyle(.borderedProminent)
        .keyboardShortcut(.defaultAction)
        .disabled(confirmDisabled || saveLocked)
        .meshIdentifier(confirmIdentifier)
        if editSave != nil, let confirmIdentifier {
            button.uiGeometry(role: .button, name: confirmIdentifier)
        } else {
            button
        }
    }

    /// A failed save stays visible even if the form above the button bar is scrolled.
    private func saveError(_ message: String) -> some View {
        Label {
            Text(message)
                .foregroundStyle(brand.text2)
        } icon: {
            Image(systemName: "exclamationmark.circle.fill")
                .foregroundStyle(brand.danger)
        }
        .accessibilityIdentifier("mesh-edit-error")
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 20)
        .padding(.top, 12)
    }
}

private struct MeshSheetFormHeightKey: PreferenceKey {
    static let defaultValue: CGFloat = 0

    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}
#endif

/// The status line is a fixed sentence with nothing to copy. The Mac keeps it selectable like the rest of its text;
/// on iOS selection would make the one-line text a touch target far below 44 pt (the accessibility audit's hit-area
/// check), so it stays plain text there.
private struct MeshStatusLineSelection: ViewModifier {
    func body(content: Content) -> some View {
        #if os(macOS)
        content.textSelection(.enabled)
        #else
        content
        #endif
    }
}
