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

/// Column width bounds. In the demo (screenshots, UI tests) a column is pinned to its ideal width: `NSTableView` hands the
/// slack of a resized table to every column that has room, in proportion to its current width and rounded per step, so
/// with several flexible columns the final split depends on the intermediate widths of the sidebar's animation and
/// moved a middle-truncated cell by a character between runs. With one flexible column left the split is a function of
/// the table width alone. A release build keeps the bounds, and so the user's drag-to-resize.
func macColumnWidths(min: CGFloat, ideal: CGFloat, max: CGFloat) -> (min: CGFloat, ideal: CGFloat, max: CGFloat) {
    macTablesInDemo ? (ideal, ideal, ideal) : (min, ideal, max)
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
/// came back, the columns did not return to where they started, and middle-truncated texts changed with them.
/// Setting `.firstColumnOnlyAutoresizingStyle` alone is not enough, because SwiftUI may reset the style during its own
/// updates. So once the default style has fitted the columns to the real width, the probe records the width of every
/// visible column but the first ("pinned widths"); whenever the table's width changes it puts those widths back and
/// gives the first column the remainder. A width a user drags (header resize in progress) replaces the pinned one, and
/// columns shown or hidden through the stored `columnCustomization` are pinned or dropped as they appear. Apply it to
/// every `Table` on the Mac.
extension View {
    func macFirstColumnStretches() -> some View {
        background(MacTableAutoresizingProbe().frame(width: 0, height: 0).accessibilityHidden(true))
    }
}

/// An invisible, zero-size view behind a `Table` that finds the `NSTableView` around it, sets its autoresizing style
/// and keeps every column but the first at its pinned width.
private struct MacTableAutoresizingProbe: NSViewRepresentable {
    func makeNSView(context: Context) -> ProbeView { ProbeView() }
    func updateNSView(_ view: ProbeView, context: Context) { view.schedule() }

    final class ProbeView: NSView {
        private weak var table: NSTableView?
        /// Widths of the visible columns but the first, recorded after the initial fit.
        private var pinned: [NSUserInterfaceItemIdentifier: CGFloat] = [:]
        private var initialized = false
        /// Setting a width posts `columnDidResize`; those posts are ours.
        private var restoring = false
        private var lastVisible: CGFloat = 0
        private var lastTableWidth: CGFloat = 0

        override func isAccessibilityElement() -> Bool { false }
        override func isAccessibilityHidden() -> Bool { true }
        override func accessibilityChildren() -> [Any]? { [] }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            NotificationCenter.default.removeObserver(self)
            table = nil
            pinned = [:]
            initialized = false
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

        /// Idempotent and cheap once the table is known.
        private func apply() {
            guard window != nil else { return }
            attachIfNeeded()
            guard let table else { return }
            if !initialized {
                // Only once the default style has fitted the columns to the table's real width: pinning earlier, while
                // the table is still zero-wide, would pin every column at its minimum.
                guard isFitted(table) else { return }
                initialized = true
                pinned = [:]
                for column in table.tableColumns.dropFirst() where !column.isHidden {
                    pinned[column.identifier] = column.width
                }
                recordSize(table)
            }
            if table.columnAutoresizingStyle != .firstColumnOnlyAutoresizingStyle {
                table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
            }
            if reconcileColumns(table) || sizeChanged(table) {
                restore(table)
            }
        }

        private func attachIfNeeded() {
            guard table == nil, let found = findTable() else { return }
            table = found
            // The table reaches its real width after this view is attached; look again whenever it changes.
            NotificationCenter.default.addObserver(
                self, selector: #selector(columnResized), name: NSTableView.columnDidResizeNotification, object: found
            )
            if let scroll = found.enclosingScrollView {
                scroll.postsFrameChangedNotifications = true
                NotificationCenter.default.addObserver(
                    self, selector: #selector(frameChanged), name: NSView.frameDidChangeNotification, object: scroll
                )
            }
        }

        /// The width available to the columns: the clip view's width minus its content insets (the scroll view may
        /// extend under the sidebar) and minus a legacy vertical scroller.
        private func visibleWidth(_ table: NSTableView) -> CGFloat {
            guard let scroll = table.enclosingScrollView else { return table.bounds.width }
            let clip = scroll.contentView
            var width = clip.bounds.width - clip.contentInsets.left - clip.contentInsets.right
            if scroll.scrollerStyle == .legacy, scroll.hasVerticalScroller, !(scroll.verticalScroller?.isHidden ?? true) {
                width -= NSScroller.scrollerWidth(
                    for: scroll.verticalScroller?.controlSize ?? .regular, scrollerStyle: .legacy)
            }
            return width
        }

        private func isFitted(_ table: NSTableView) -> Bool {
            let visible = visibleWidth(table)
            let columns = table.tableColumns.filter { !$0.isHidden }
            let used = columns.reduce(0) { $0 + $1.width } + table.intercellSpacing.width * CGFloat(columns.count)
            return visible > 0 && !columns.isEmpty && abs(used - visible) <= 2
        }

        private func sizeChanged(_ table: NSTableView) -> Bool {
            abs(visibleWidth(table) - lastVisible) > 0.5 || abs(table.frame.width - lastTableWidth) > 0.5
        }

        private func recordSize(_ table: NSTableView) {
            lastVisible = visibleWidth(table)
            lastTableWidth = table.frame.width
        }

        /// Pins columns that appeared (at their current width) and forgets those that are hidden or gone.
        /// Returns whether the set of pinned columns changed.
        private func reconcileColumns(_ table: NSTableView) -> Bool {
            let others = table.tableColumns.dropFirst().filter { !$0.isHidden }
            let ids = Set(others.map(\.identifier))
            var changed = false
            for column in others where pinned[column.identifier] == nil {
                pinned[column.identifier] = column.width
                changed = true
            }
            for id in pinned.keys where !ids.contains(id) {
                pinned[id] = nil
                changed = true
            }
            return changed
        }

        /// Puts every column but the first back at its pinned width; the first takes what is left.
        private func restore(_ table: NSTableView) {
            guard !restoring, initialized else { return }
            restoring = true
            defer {
                restoring = false
                recordSize(table)
            }
            let columns = table.tableColumns.filter { !$0.isHidden }
            guard let first = columns.first else { return }
            var rest: CGFloat = 0
            for column in columns.dropFirst() {
                let width = min(max(pinned[column.identifier] ?? column.width, column.minWidth), column.maxWidth)
                if abs(column.width - width) > 0.01 { column.width = width }
                rest += width
            }
            let spacing = table.intercellSpacing.width * CGFloat(columns.count)
            let remainder = visibleWidth(table) - rest - spacing
            let target = min(max(remainder, first.minWidth), first.maxWidth)
            if abs(first.width - target) > 0.01 { first.width = target }
        }

        @objc private func frameChanged(_ note: Notification) {
            apply()
        }

        @objc private func columnResized(_ note: Notification) {
            guard !restoring else { return }
            guard initialized, let table else {
                apply()
                return
            }
            let column = note.userInfo?["NSTableColumn"] as? NSTableColumn
            let resizing = (table.headerView?.resizedColumn ?? -1) >= 0
            // A window being dragged by its edge holds the button too, so the button counts only at an unchanged width.
            let dragging = resizing || (NSEvent.pressedMouseButtons & 1 != 0 && !sizeChanged(table))
            if dragging, let column, column !== table.tableColumns.first(where: { !$0.isHidden }) {
                pinned[column.identifier] = column.width
                return
            }
            if dragging { return }
            restore(table)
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
