import SwiftUI

/// The content of one table cell. A cell of a SwiftUI `Table` is hosted in a container of AppKit's and SwiftUI's own
/// (`Outline > OutlineRow > Cell > Group`); the container is not the app's and `.accessibilityElement(children: .combine)`
/// does not remove it (run 46504278526), while combining gave the content an element without a role ("Unknown role"),
/// so a plain cell is passed through unchanged. A cell with a control (a switch, a button) is a labelled container that
/// keeps the control as its own element. Every column builder of every table wraps its content in this view, so a
/// column that gets a control is declared in one place.
struct TableCellContent<Content: View>: View {
    var label: LocalizedStringKey?
    /// The identifier of the cell's content (tests find the cell by it).
    var identifier: String?
    @ViewBuilder var content: () -> Content

    var body: some View {
        if let label {
            identified(
                content()
                    .accessibilityElement(children: .contain)
                    .accessibilityLabel(label)
            )
        } else {
            identified(content())
        }
    }

    @ViewBuilder
    private func identified<V: View>(_ view: V) -> some View {
        if let identifier {
            view.accessibilityIdentifier(identifier)
        } else {
            view
        }
    }
}
