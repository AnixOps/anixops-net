import SwiftUI

/// A minimal macOS app with none of the product's code, kept as evidence for the accessibility audit's "Parent/Child
/// mismatch" with no element (issue #377, docs/ui-ux.md, 无障碍审计门禁, rule 7). `-ReproPage form|table` picks the detail
/// page and `-ReproFlags <name>` turns on one construct. `AuditReproTests` audits each and asserts the counts.
enum Repro {
    static let flags = Set((UserDefaults.standard.string(forKey: "ReproFlags") ?? "").split(separator: ",").map(String.init))

    static func on(_ flag: String) -> Bool {
        flags.contains(flag)
    }
}

@main
struct AuditReproApp: App {
    var body: some Scene {
        WindowGroup {
            ReproRoot()
        }
    }
}

private struct ReproRow: Identifiable {
    let id: Int
    let name: String
    let value: String
}

private struct ReproRoot: View {
    @State private var selection: String? = "page"
    @State private var connected = true
    private let page = UserDefaults.standard.string(forKey: "ReproPage") ?? "form"

    var body: some View {
        NavigationSplitView {
            List(["page"], id: \.self, selection: $selection) { name in
                Text(name.capitalized)
            }
            .listStyle(.sidebar)
            .modifier(SwitchModifier(connected: $connected))
        } detail: {
            NavigationStack {
                if page == "table" {
                    Table([ReproRow(id: 1, name: "One", value: "a"), ReproRow(id: 2, name: "Two", value: "b")]) {
                        TableColumn("Name") { Text($0.name) }
                        TableColumn("Value") { Text($0.value) }
                    }
                    .navigationTitle("Table")
                } else {
                    ReproPage()
                        .navigationTitle("Form")
                }
            }
        }
    }
}

/// The switch variants, in the sidebar's bottom inset: the hidden-label form (positive) and an empty title with an
/// accessibility label (negative).
private struct SwitchModifier: ViewModifier {
    @Binding var connected: Bool

    func body(content: Content) -> some View {
        if Repro.on("toggleLabelsHiddenRef") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("Connection", isOn: $connected)
                    .labelsHidden()
                    .accessibilityLabel("Connection")
                    .toggleStyle(.switch)
                    .padding(10)
            }
        } else if Repro.on("toggleEmptyTitle") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("", isOn: $connected)
                    .accessibilityLabel("Connection")
                    .toggleStyle(.switch)
                    .padding(10)
            }
        } else {
            content
        }
    }
}

/// The detail page: one construct alone, or the bare form.
private struct ReproPage: View {
    @State private var text = ""
    @State private var first = true
    @FocusState private var focused: Bool

    @ViewBuilder
    var body: some View {
        if Repro.on("textFieldPlainStyleFocused") {
            VStack {
                TextField("Search", text: $text)
                    .textFieldStyle(.plain)
                    .focused($focused)
            }
            .onAppear {
                focused = true
            }
        } else if Repro.on("buttonFocused") {
            VStack {
                Button("Go") {}
                    .focused($focused)
            }
            .onAppear {
                focused = true
            }
        } else if Repro.on("progressLinearNoLabel") {
            VStack {
                ProgressView(value: 0.4)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .frame(width: 120)
            }
        } else if Repro.on("progressLinearHidden") {
            VStack {
                ProgressView(value: 0.4)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .frame(width: 120)
                    .accessibilityHidden(true)
            }
        } else if Repro.on("progressLinearCombined") {
            HStack {
                Text("40 / 100")
                ProgressView(value: 0.4)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .frame(width: 120)
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel("Used")
        } else {
            Form {
                Toggle("First setting", isOn: $first)
                LabeledContent("Name", value: "Value")
            }
            .formStyle(.grouped)
        }
    }
}
