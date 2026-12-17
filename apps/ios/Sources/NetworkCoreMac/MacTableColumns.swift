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
