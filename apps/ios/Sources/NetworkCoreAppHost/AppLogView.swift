import NetworkCoreBridge
import SwiftUI

/// 应用日志 (清单 A17): the app's own events and the packet tunnel's in one list, newest first, with the level and
/// module filters, a search, 复制 and 清空. On iOS a grouped list pushed from Settings; on macOS a table in a sheet.
struct AppLogView: View {
    var tunnel: TunnelController
    @AppStorage(DiagnosticFilterKeys.minimum) private var minimum = DiagnosticLevel.info
    @AppStorage(DiagnosticFilterKeys.module) private var module = ""
    @State private var search = ""
    @State private var copied = false
    @State private var confirmsClear = false

    private var events: [TunnelDiagnosticEvent] {
        tunnel.appLog.merged(
            with: tunnel.diagnostics?.events ?? [],
            minimum: minimum,
            modules: DiagnosticFilterKeys.modules(module),
            search: search
        )
    }

    var body: some View {
        let shown = events
        content(shown)
            .searchable(text: $search, prompt: Text("筛选日志"))
            .navigationTitle("应用日志")
            .toolbar {
                ToolbarItemGroup {
                    Button {
                        Pasteboard.copy(AppLogStore.text(of: shown))
                        copied = true
                        Task {
                            try? await Task.sleep(for: .seconds(1.5))
                            copied = false
                        }
                    } label: {
                        Label(copied ? "已复制" : "复制日志", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    .disabled(shown.isEmpty)
                    .help(Text("复制日志"))
                    Button {
                        confirmsClear = true
                    } label: {
                        Label("清空日志", systemImage: "trash")
                    }
                    .help(Text("清空日志"))
                    .accessibilityIdentifier("activity.logs_clear")
                }
            }
            .confirmationDialog("清空应用日志？", isPresented: $confirmsClear, titleVisibility: .visible) {
                Button("清空", role: .destructive) {
                    tunnel.clearAppLog()
                }
            } message: {
                Text("会清除应用日志，隧道日志也不再显示到现在为止的内容。")
            }
            .task {
                // The tunnel's lines come from the extension; ask again while the log is open.
                while !Task.isCancelled {
                    tunnel.refreshDiagnostics()
                    try? await Task.sleep(for: .seconds(2))
                }
            }
    }

    @ViewBuilder
    private func content(_ shown: [TunnelDiagnosticEvent]) -> some View {
        #if os(macOS)
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                DiagnosticFilterPickers(minimum: $minimum, module: $module)
                    .fixedSize()
                Spacer()
                Text("\(shown.count) 条")
                    .font(.footnote)
                    .brandSecondaryText()
                    .monospacedDigit()
            }
            .padding(12)
            Divider()
            if shown.isEmpty {
                Text("没有符合条件的日志")
                    .brandSecondaryText()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Table(Array(shown.enumerated()).map { AppLogRow(id: $0.offset, event: $0.element) }) {
                    TableColumn("时间") { (row: AppLogRow) in
                        TableCellContent {
                            Text(row.event.time, format: .dateTime.hour().minute().second())
                                .monospacedDigit()
                                .brandSecondaryText()
                        }
                    }
                    .width(min: 64, ideal: 76, max: 90)
                    TableColumn("级别") { (row: AppLogRow) in
                        TableCellContent {
                            Label(row.event.level.label, systemImage: row.event.level.symbol)
                                .lineLimit(1)
                        }
                    }
                    .width(min: 64, ideal: 76, max: 100)
                    TableColumn("模块") { (row: AppLogRow) in
                        TableCellContent {
                            Text(row.event.module.label)
                                .brandSecondaryText()
                                .lineLimit(1)
                        }
                    }
                    .width(min: 64, ideal: 90, max: 120)
                    TableColumn("内容") { (row: AppLogRow) in
                        TableCellContent {
                            Text(verbatim: row.event.message)
                                .font(.body.monospaced())
                                .lineLimit(1)
                                .truncationMode(.tail)
                                .textSelection(.enabled)
                        }
                    }
                }
                .tableStyle(.inset(alternatesRowBackgrounds: false))
                .accessibilityLabel("应用日志")
                .accessibilityIdentifier("activity.logs")
            }
        }
        #else
        List {
            Section {
                DiagnosticFilterPickers(minimum: $minimum, module: $module)
            }
            Section {
                if shown.isEmpty {
                    Text("没有符合条件的日志")
                        .brandSecondaryText()
                }
                ForEach(Array(shown.enumerated()), id: \.offset) { _, event in
                    DiagnosticEventRow(event: event)
                }
            } footer: {
                Text("\(shown.count) 条")
                    .brandChromeText()
            }
        }
        .accessibilityIdentifier("activity.logs")
        #endif
    }
}

#if os(macOS)
private struct AppLogRow: Identifiable {
    let id: Int
    let event: TunnelDiagnosticEvent
}
#endif
