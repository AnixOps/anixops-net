import SwiftUI

// Column widths, order and visibility of the native tables are the user's to change and are remembered per table
// (AnixOps Design `guidelines/density.md` N17): dragging and the header's context menu come with `Table`'s
// `columnCustomization`; the same reset is in the page's 更多 menu and in the table's own context menu.

/// Screenshots (`-AnixOpsDemo YES`, DEBUG only): the column layout is neither read nor written. The self-hosted runner
/// keeps the app's defaults between runs and shots, and a table stores the widths it laid out on first draw, so a
/// stored layout from an earlier run made the next picture's columns (and the header dividers) differ. Without
/// storage every launch starts from the columns' own defaults.
let macColumnsAreVolatile: Bool = {
    #if DEBUG
    UserDefaults.standard.bool(forKey: "AnixOpsDemo")
    #else
    false
    #endif
}()

/// The stored column layout of one table, as `TableColumnCustomization` encoded in `UserDefaults` under the table's key.
/// Nothing stored means the defaults; a layout that no longer decodes falls back to them too.
func macColumnCustomization<Row: Identifiable>(_ stored: Binding<Data?>) -> Binding<TableColumnCustomization<Row>> {
    Binding(
        get: {
            if macColumnsAreVolatile { return TableColumnCustomization<Row>() }
            return stored.wrappedValue.flatMap { try? JSONDecoder().decode(TableColumnCustomization<Row>.self, from: $0) }
                ?? TableColumnCustomization<Row>()
        },
        set: { if !macColumnsAreVolatile { stored.wrappedValue = try? JSONEncoder().encode($0) } }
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
