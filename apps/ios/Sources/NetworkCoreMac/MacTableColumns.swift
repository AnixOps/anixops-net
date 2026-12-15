import AppKit
import SwiftUI

// Column widths, order and visibility of the native tables are the user's to change and are remembered per table
// (AnixOps Design `guidelines/density.md` N17): dragging and the header's context menu come with `Table`'s
// `columnCustomization`; the same reset is in the page's 更多 menu and in the table's own context menu.

/// Whether the tables run in the demo (screenshots, UI tests). The demo flag exists only in debug builds
/// (`TunnelController.isDemo` is `#if DEBUG`); a release build always keeps the user's layout.
var macTablesInDemo: Bool {
    #if DEBUG
    TunnelController.isDemo
    #else
    false
    #endif
}

/// The stored column layout of one table, as `TableColumnCustomization` encoded in `UserDefaults` under the table's key.
/// Nothing stored means the defaults; a layout that no longer decodes falls back to them too.
func macColumnCustomization<Row: Identifiable>(_ stored: Binding<Data?>) -> Binding<TableColumnCustomization<Row>> {
    Binding(
        get: {
            // The demo (screenshots, UI tests) always starts from the default columns: what an earlier run stored
            // under the same bundle identifier must not decide a column's width by a pixel.
            if macTablesInDemo {
                return TableColumnCustomization<Row>()
            }
            return stored.wrappedValue.flatMap { try? JSONDecoder().decode(TableColumnCustomization<Row>.self, from: $0) }
                ?? TableColumnCustomization<Row>()
        },
        set: { value in
            // The demo writes nothing back: the layout the window settled on is not the next run's start.
            if !macTablesInDemo {
                stored.wrappedValue = try? JSONEncoder().encode(value)
            }
        }
    )
}

/// 恢复默认列: forgets the table's stored layout.
struct MacResetColumnsButton: View {
    @Binding var stored: Data?

    var body: some View {
        Button {
            stored = nil
        } label: {
            Label("恢复默认列", systemImage: "arrow.uturn.backward")
        }
        .disabled(stored == nil)
    }
}

/// Makes the table's first column the only one that absorbs a change of the table's width.
///
/// A SwiftUI `Table` is an `NSTableView` whose default `columnAutoresizingStyle` spreads every width change over all
/// resizable columns, so the widths a window ends up with depend on the resize history: after the sidebar collapsed and
/// came back, the columns did not return to where they started, and middle-truncated texts changed with them. With
/// `.firstColumnOnlyAutoresizingStyle` the first column stretches and the others keep their width; dragging a column
/// edge and the stored `columnCustomization` work as before. Apply it to every `Table` on the Mac.
extension View {
    func macFirstColumnStretches() -> some View {
        background(MacTableAutoresizingProbe().frame(width: 0, height: 0).accessibilityHidden(true))
    }
}

/// An invisible, zero-size view behind a `Table` that finds the `NSTableView` around it and sets its autoresizing style.
private struct MacTableAutoresizingProbe: NSViewRepresentable {
    func makeNSView(context: Context) -> ProbeView { ProbeView() }
    func updateNSView(_ view: ProbeView, context: Context) { view.schedule() }

    final class ProbeView: NSView {
        private weak var table: NSTableView?

        override func isAccessibilityElement() -> Bool { false }
        override func isAccessibilityHidden() -> Bool { true }
        override func accessibilityChildren() -> [Any]? { [] }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            NotificationCenter.default.removeObserver(self)
            table = nil
            schedule()
        }

        override func layout() {
            super.layout()
            apply()
        }

        /// SwiftUI may attach the table's view after this one, so look again on the next turn of the run loop.
        func schedule() {
            apply()
            DispatchQueue.main.async { [weak self] in self?.apply() }
        }

        /// Idempotent and cheap once the table is known: one comparison per call.
        private func apply() {
            guard window != nil else { return }
            if table == nil, let found = findTable() {
                table = found
                // The table reaches its real width after this view is attached; look again whenever it changes.
                NotificationCenter.default.addObserver(
                    self, selector: #selector(tableResized), name: NSTableView.columnDidResizeNotification, object: found
                )
                if let scroll = found.enclosingScrollView {
                    scroll.postsFrameChangedNotifications = true
                    NotificationCenter.default.addObserver(
                        self, selector: #selector(tableResized), name: NSView.frameDidChangeNotification, object: scroll
                    )
                }
            }
            guard let table, table.columnAutoresizingStyle != .firstColumnOnlyAutoresizingStyle else { return }
            // Only once the default style has fitted the columns to the table's real width: switching earlier, while the
            // table is still zero-wide, would leave every column but the first at its minimum.
            let visible = table.enclosingScrollView?.contentView.bounds.width ?? table.bounds.width
            let columns = table.tableColumns.filter { !$0.isHidden }
            let used = columns.reduce(0) { $0 + $1.width } + table.intercellSpacing.width * CGFloat(columns.count)
            guard visible > 0, !columns.isEmpty, used >= visible - 2 else { return }
            table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        }

        @objc private func tableResized(_ note: Notification) {
            apply()
        }

        deinit {
            NotificationCenter.default.removeObserver(self)
        }

        /// The smallest table, under the nearest ancestor that has one, whose frame contains this view's centre.
        private func findTable() -> NSTableView? {
            let point = convert(NSPoint(x: bounds.midX, y: bounds.midY), to: nil)
            var ancestor = superview
            while let node = ancestor {
                var found: [NSTableView] = []
                Self.collect(in: node, into: &found)
                let hits = found.filter { table in
                    table.convert(table.bounds, to: nil).contains(point)
                }
                if let best = hits.min(by: { $0.bounds.width * $0.bounds.height < $1.bounds.width * $1.bounds.height }) {
                    return best
                }
                ancestor = node.superview
            }
            return nil
        }

        private static func collect(in view: NSView, into found: inout [NSTableView]) {
            if let table = view as? NSTableView {
                found.append(table)
                return
            }
            for child in view.subviews {
                collect(in: child, into: &found)
            }
        }
    }
}
