import SwiftUI

/// The content of one table cell, as one accessibility element. A cell of a SwiftUI `Table` is hosted in a container
/// of its own; without this the audit finds that container with no description (issue #377). Text, or text and an icon,
/// is combined into one labelled element; a cell with a control (a switch, a button) is a labelled container that keeps
/// the control as its own element. Every column builder of every table wraps its content in this view.
struct TableCellContent<Content: View>: View {
    var label: LocalizedStringKey?
    /// The identifier of the cell as a whole (tests and the audit find the cell by it). It sits on the combined
    /// element: an identifier on a child is lost in the combination.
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
            identified(content().accessibilityElement(children: .combine))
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
