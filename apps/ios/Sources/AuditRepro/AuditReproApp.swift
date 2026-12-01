import SwiftUI

/// A minimal macOS app for the accessibility audit's "Parent/Child mismatch" with no element (issue #377): plain
/// SwiftUI, none of the product's code. `-ReproPage form|table|toolbar` picks the detail page, `-ReproMenuBar YES`
/// adds a `MenuBarExtra`. `AuditReproTests` audits each combination.
@main
struct AuditReproApp: App {
    var body: some Scene {
        WindowGroup {
            ReproRoot()
        }
        MenuBarExtra(isInserted: .constant(UserDefaults.standard.bool(forKey: "ReproMenuBar"))) {
            Button("Quit") {
                NSApplication.shared.terminate(nil)
            }
        } label: {
            Image(systemName: "circle")
        }
    }
}

private enum ReproPage: String, CaseIterable, Identifiable {
    case form
    case table
    case toolbar

    var id: String { rawValue }
}

private struct ReproRow: Identifiable {
    let id: Int
    let name: String
    let value: String
}

private struct ReproRoot: View {
    @State private var selection: ReproPage? = ReproPage(rawValue: UserDefaults.standard.string(forKey: "ReproPage") ?? "") ?? .form
    @State private var first = true
    @State private var second = false
    private let rows = [
        ReproRow(id: 1, name: "One", value: "a"),
        ReproRow(id: 2, name: "Two", value: "b"),
        ReproRow(id: 3, name: "Three", value: "c"),
    ]

    var body: some View {
        NavigationSplitView {
            List(ReproPage.allCases, selection: $selection) { page in
                Text(page.rawValue.capitalized)
            }
        } detail: {
            switch selection ?? .form {
            case .form:
                formPage
                    .navigationTitle("Form")
            case .table:
                Table(rows) {
                    TableColumn("Name") { Text($0.name) }
                    TableColumn("Value") { Text($0.value) }
                }
                .inspector(isPresented: .constant(true)) {
                    Text("Inspector")
                }
                .navigationTitle("Table")
            case .toolbar:
                formPage
                    .toolbar {
                        ToolbarItem {
                            Button("First") {}
                        }
                        ToolbarItem {
                            Button("Second") {}
                        }
                    }
                    .navigationTitle("Toolbar")
            }
        }
    }

    private var formPage: some View {
        Form {
            Toggle("First setting", isOn: $first)
            Toggle("Second setting", isOn: $second)
            LabeledContent("Name", value: "Value")
        }
        .formStyle(.grouped)
    }
}
