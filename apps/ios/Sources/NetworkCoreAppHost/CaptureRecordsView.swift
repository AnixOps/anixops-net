#if os(iOS)
import NetworkCoreBridge
import SwiftUI

/// What the capture entry and the records page show of the running tunnel. Read from the tunnel itself, not from a
/// saved session the lists may be showing.
struct CaptureLiveState: Equatable {
    var status: PacketCapture.Status?
    /// The app's copy of what is being captured now, once there is one.
    var run: PacketCapture.Session?
    /// The app's other copies, newest first.
    var records: [PacketCapture.Session] = []
    var decrypting = false

    var recording: Bool {
        status?.enabled == true
    }

    @MainActor
    static func read(_ tunnel: TunnelController, plugins: MitmPluginLibrary) async -> CaptureLiveState {
        var state = CaptureLiveState()
        if tunnel.connection == .connected {
            state.status = RuntimeControl.decode(PacketCapture.Status.self, from: await tunnel.tunnelControl(.captureStatus))
            state.decrypting = await tunnel.httpsDecryptionState()?.status == .on
        } else {
            let domains = DecryptionDomains(mappings: tunnel.debugMappings, plugins: plugins)
            state.decrypting = !domains.patterns.isEmpty
        }
        let sessions = await tunnel.savedCaptures()
        let runID = state.recording ? state.status?.runSession : nil
        state.run = sessions.first { $0.id == runID }
        state.records = sessions.filter { $0.id != runID }
        return state
    }
}

/// A record's name: when it was sealed, as `01-01 18:14`.
enum CaptureRecordTitle {
    static func text(_ date: Date) -> String {
        date.formatted(Date.VerbatimFormatStyle(
            format: "\(month: .twoDigits)-\(day: .twoDigits) \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits)",
            timeZone: .current,
            calendar: .current
        ))
    }
}

/// The overview's way to the capture records, saying so while capture is on.
struct CaptureRecordsCard: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var live = CaptureLiveState()

    var body: some View {
        NavigationLink {
            CaptureRecordsView(tunnel: tunnel)
        } label: {
            BrandCard(padding: 0) {
                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("抓包记录")
                            .foregroundStyle(brand.text)
                        if live.decrypting {
                            Text("HTTPS 解密已开启")
                                .font(.footnote)
                                .foregroundStyle(brand.text2)
                        }
                    }
                    Spacer(minLength: 8)
                    if live.recording {
                        // No number before the first copy of the run reaches the app.
                        Text(live.run.map { LocalizedStringKey("抓包中 · \($0.requests ?? 0)") } ?? "抓包中")
                            .monospacedDigit()
                            .foregroundStyle(brand.text2)
                    }
                    Image(systemName: "chevron.right")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(brand.text2)
                        .accessibilityHidden(true)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 6)
                .frame(minHeight: 48)
                .contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("capture.records_entry")
        .task(id: tunnel.connection) {
            let plugins = MitmPluginLibrary.loadInspected()
            while !Task.isCancelled {
                live = await CaptureLiveState.read(tunnel, plugins: plugins)
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }
}

/// The records' entry as a list row (the connection list and debug mode's request list).
struct CaptureRecordsLink: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand

    var body: some View {
        NavigationLink {
            CaptureRecordsView(tunnel: tunnel)
        } label: {
            Label("抓包记录", systemImage: "record.circle")
                .foregroundStyle(brand.text)
        }
        .accessibilityIdentifier("capture.records_entry")
    }
}

/// 抓包记录: the capture switch, HTTPS decryption, and one record per capture from start to stop, newest first. The
/// records are the app's encrypted copies (`CaptureViewer`), so they open with the tunnel off too; opening one shows
/// it in the request list.
struct CaptureRecordsView: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    @State private var live = CaptureLiveState()
    @State private var loaded = false
    /// The switch's position while the engine is being told.
    @State private var switching: Bool?
    @State private var showsRequests = false
    /// The enabled plugins, read when the page appears.
    @State private var plugins = MitmPluginLibrary()
    @State private var deleting: PacketCapture.Session?
    @State private var confirmingClear = false
    @State private var failure: String?

    var body: some View {
        List {
            switchSection
            recordsSection
        }
        .scrollContentBackground(.hidden)
        .accessibilityIdentifier("capture.records")
        .background(brand.bg.ignoresSafeArea())
        .navigationTitle("抓包记录")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("清空") {
                    confirmingClear = true
                }
                .disabled(live.records.isEmpty)
                .accessibilityIdentifier("capture.records_clear")
            }
        }
        .navigationDestination(isPresented: requestsPresented) {
            CaptureRequestsView(tunnel: tunnel, recordPage: true)
        }
        .confirmationDialog("清空抓包记录？", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("清空", role: .destructive) {
                let all = live.records
                Task {
                    await delete(all)
                }
            }
        } message: {
            Text("删除后无法恢复。")
        }
        .confirmationDialog(
            "删除会话“\(deleting.map { CaptureRecordTitle.text($0.savedAt) } ?? "")”？",
            isPresented: deletingPresented,
            titleVisibility: .visible
        ) {
            Button("删除会话", role: .destructive) {
                if let session = deleting {
                    Task {
                        await delete([session])
                    }
                }
                deleting = nil
            }
        } message: {
            Text("删除后无法恢复。")
        }
        .task(id: tunnel.connection) {
            await refresh()
        }
    }

    private var requestsPresented: Binding<Bool> {
        Binding(get: { showsRequests }, set: { shown in
            showsRequests = shown
            if !shown {
                tunnel.leaveRecordPage()
            }
        })
    }

    private var deletingPresented: Binding<Bool> {
        Binding(get: { deleting != nil }, set: { shown in
            if !shown {
                deleting = nil
            }
        })
    }

    private var capturing: Binding<Bool> {
        Binding(get: { switching ?? live.recording }, set: { on in
            switching = on
            Task {
                await tunnel.setCaptureRecording(on)
                await load()
                switching = nil
            }
        })
    }

    private var switchSection: some View {
        Section {
            Toggle("开启抓包", isOn: capturing)
                .disabled(live.status == nil || switching != nil)
                .accessibilityIdentifier("capture.records_toggle")
                .listRowBackground(brand.surface)
            NavigationLink {
                ExtensionsView(tunnel: tunnel, embedded: true, pushed: true)
            } label: {
                LabeledContent {
                    Text(live.decrypting ? LocalizedStringKey("已开启") : LocalizedStringKey("未开启"))
                        .brandChromeText()
                } label: {
                    Text("HTTPS 解密")
                }
            }
            .listRowBackground(brand.surface)
            CaptureLimitPicker(tunnel: tunnel, enabled: live.recording) {
                await load()
            }
            .listRowBackground(brand.surface)
        } footer: {
            if tunnel.connection != .connected {
                Text("连接后，经过隧道的 HTTP 请求会逐条列在这里。")
                    .brandChromeText()
            }
        }
    }

    private var recordsSection: some View {
        Section {
            if live.recording {
                runningRow
            }
            if !live.recording, live.records.isEmpty {
                Text(loaded ? LocalizedStringKey("暂无已保存的会话。隧道断开时自动保存当次抓包，也可在请求列表右上角“更多”中保存。") : LocalizedStringKey("正在读取…"))
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
            }
            ForEach(live.records) { session in
                recordRow(session)
            }
        } header: {
            if let failure {
                Text(failure)
                    .foregroundStyle(brand.danger)
            }
        } footer: {
            Text("会话用仅保存在本机钥匙串中的密钥加密，保留 7 天后自动删除。隧道断开时自动保存当次抓包；打开会话后请求列表显示其内容，长按可打包导出。")
                .brandChromeText()
        }
    }

    /// The capture under way: its page is the live request list.
    private var runningRow: some View {
        Button {
            tunnel.showLiveCapture()
            tunnel.recordPageOpen = true
            showsRequests = true
        } label: {
            row(
                title: live.run.map { CaptureRecordTitle.text($0.savedAt) },
                note: String(localized: "进行中"),
                requests: live.run?.requests
            )
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("capture.records_running")
        .listRowBackground(brand.surface)
    }

    private func recordRow(_ session: PacketCapture.Session) -> some View {
        Button {
            Task {
                await open(session)
            }
        } label: {
            row(
                title: CaptureRecordTitle.text(session.savedAt),
                note: session.unreadable ? CaptureSessionsView.detail(session) : nil,
                requests: session.requests
            )
        }
        .buttonStyle(.plain)
        .disabled(session.unreadable)
        .listRowBackground(brand.surface)
        .swipeActions(edge: .trailing) {
            Button(role: .destructive) {
                deleting = session
            } label: {
                Label("删除", systemImage: "trash")
            }
        }
        .contextMenu {
            if !session.unreadable {
                let file = CaptureSessionExportFile(tunnel: tunnel, session: session)
                ShareLink(item: file, preview: SharePreview(file.title)) {
                    Label("打包导出 zip", systemImage: "doc.zipper")
                }
            }
            Button(role: .destructive) {
                deleting = session
            } label: {
                Label("删除会话", systemImage: "trash")
            }
        }
    }

    private func row(title: String?, note: String?, requests: Int?) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                if let title {
                    Text(verbatim: title)
                        .monospacedDigit()
                        .foregroundStyle(brand.text)
                }
                if let note {
                    Text(verbatim: note)
                        .font(title == nil ? .body : .footnote)
                        .foregroundStyle(brand.text2)
                }
            }
            Spacer(minLength: 8)
            if let requests {
                Text(verbatim: String(requests))
                    .monospacedDigit()
                    .foregroundStyle(brand.text2)
                    .accessibilityLabel(Text("\(requests) 个请求"))
            }
            Image(systemName: "chevron.right")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(brand.text2)
                .accessibilityHidden(true)
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }

    private func refresh() async {
        plugins = MitmPluginLibrary.loadInspected()
        await load()
        if tunnel.connection == .connected {
            // Records the tunnel sealed since the last look (a disconnect): copy them.
            await tunnel.syncSavedCaptures()
        }
        while !Task.isCancelled {
            await load()
            try? await Task.sleep(for: .seconds(2))
        }
    }

    private func load() async {
        live = await CaptureLiveState.read(tunnel, plugins: plugins)
        loaded = true
    }

    private func open(_ session: PacketCapture.Session) async {
        do {
            try await tunnel.openSavedCapture(session)
        } catch {
            failure = String(localized: "无法打开这个会话")
            return
        }
        failure = nil
        tunnel.recordPageOpen = true
        showsRequests = true
    }

    private func delete(_ sessions: [PacketCapture.Session]) async {
        failure = nil
        for session in sessions {
            do {
                try await tunnel.deleteSavedCapture(session)
            } catch {
                failure = String(localized: "无法删除这个会话")
            }
        }
        await load()
    }
}
#endif
